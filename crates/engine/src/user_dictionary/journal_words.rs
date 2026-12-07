//! Journal-only word cache for schemes with a read-only base dictionary.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OpenFlags, Transaction, TransactionBehavior};

use super::journal::{open_database, open_journal, MISSING_ROW};
use super::ranking::{
    clamp_managed_weight, ranking_target, COUNT_SELECTION_SQL, RESET_SELECTION_SQL,
};
use crate::error::{EngineError, Result};
use crate::language_dictionary::LanguageEntry;
use crate::types::{FrequencyAdjustmentMode, FrequencyAdjustmentOptions, PersonalDictionaryKind};

pub(crate) struct JournalWords {
    journal: PathBuf,
    kind: PersonalDictionaryKind,
    connection: Option<Connection>,
    /// 上次读词时的 `PRAGMA data_version`；`None` 表示还没成功读过。
    version: Option<i64>,
    /// 以各方案的规范读音作键，值按权重从重到轻、同权重按文字排好。
    pub(crate) words: BTreeMap<String, Vec<LanguageEntry>>,
    /// `words` 的内容每变一次加一（重读到的词与原来相同时不变）。按读音缓存查词结果的地方（组句的 `CantoneseQueryBuffer::best`）凭它判断缓存是否还对得上。
    pub(crate) generation: u64,
}

impl JournalWords {
    /// `journal` 是用户日志的位置（`RuntimePaths::user(assets::USER_JOURNAL)`）；这里不打开它。
    pub(crate) fn new(journal: PathBuf, kind: PersonalDictionaryKind) -> Self {
        Self {
            journal,
            kind,
            connection: None,
            version: None,
            words: BTreeMap::new(),
            generation: 0,
        }
    }

    /// 日志被别的连接改过（或还没读过）时重读这个词库的用户词。
    pub(crate) fn refresh(&mut self) {
        if self.connection.is_none() {
            if !self.journal.is_file() {
                return;
            }
            let Ok(connection) = open_database(&self.journal, OpenFlags::SQLITE_OPEN_READ_ONLY)
            else {
                return;
            };
            if connection.busy_timeout(std::time::Duration::ZERO).is_err() {
                return;
            }
            self.connection = Some(connection);
        }
        let Some(connection) = &self.connection else {
            return;
        };
        let Ok(version) = connection
            .prepare_cached("PRAGMA data_version")
            .and_then(|mut statement| statement.query_row([], |row| row.get::<_, i64>(0)))
        else {
            return;
        };
        if self.version == Some(version) {
            return;
        }
        if let Ok(words) = read_user_words(connection, self.kind) {
            if words != self.words {
                self.words = words;
                self.generation = self.generation.wrapping_add(1);
            }
            self.version = Some(version);
        }
    }

    pub(crate) fn exact(&self, key: &str) -> &[LanguageEntry] {
        self.words.get(key).map_or(&[], Vec::as_slice)
    }

    /// 查找前缀匹配且其余部分没有空格分隔的词。
    pub(crate) fn completions<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a String, &'a LanguageEntry)> + 'a {
        self.words
            .range::<str, _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(move |(key, _)| key.starts_with(prefix))
            .filter(move |(key, _)| !key[prefix.len()..].contains(' '))
            .flat_map(|(key, entries)| entries.iter().map(move |entry| (key, entry)))
    }
}

fn read_user_words(
    connection: &Connection,
    kind: PersonalDictionaryKind,
) -> rusqlite::Result<BTreeMap<String, Vec<LanguageEntry>>> {
    let mut statement = connection.prepare(
        "SELECT key,value,weight FROM user_dictionary_operations WHERE dictionary=?1 AND operation='upsert'",
    )?;
    let mut rows = statement.query([kind.journal_name()])?;
    let mut words = BTreeMap::<String, Vec<LanguageEntry>>::new();
    while let Some(row) = rows.next()? {
        words.entry(row.get(0)?).or_default().push(LanguageEntry {
            text: row.get(1)?,
            weight: row.get(2)?,
        });
    }
    for entries in words.values_mut() {
        entries.sort_by(|left, right| {
            right
                .weight
                .cmp(&left.weight)
                .then_with(|| left.text.cmp(&right.text))
        });
    }
    Ok(words)
}

const LEARNED_WEIGHT_SQL: &str = "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,display) VALUES(?1,?2,?3,'upsert',?4,'') ON CONFLICT(dictionary,key,value) DO UPDATE SET operation='upsert',weight=excluded.weight,display='',user_inserted=CASE WHEN operation='delete' THEN 0 ELSE user_inserted END,updated_at=unixepoch()";

/// 调频的一行：候选文字和它现在的权重。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RankedRow {
    pub text: String,
    pub weight: i64,
}

/// 选中 `key` 下的 `value` 一次。`rows` 是候选里与它覆盖同一段输入的那几行（含它自己），按权重比名次，与拼音调频按权重而不按显示顺序比的道理相同（`adjust_candidate_ranking`）。计数够了 `trigger_count` 次、它又不是权重最重的那一行时，按调频方式算出目标名次，把它的权重写成目标名次那一行的权重加一。返回是否写了权重。调频方式为「关闭」时什么也不写。用户删过的词再被调频时写成 `user_inserted=0`，不回到「我的词条」（`LEARNED_WEIGHT_SQL`）。
pub(crate) fn adjust_frequency(
    journal: &Path,
    kind: PersonalDictionaryKind,
    rows: &[RankedRow],
    key: &str,
    value: &str,
    options: FrequencyAdjustmentOptions,
) -> Result<bool> {
    if options.mode == FrequencyAdjustmentMode::Disabled {
        return Ok(false);
    }
    if key.is_empty() || value.is_empty() {
        return Err(EngineError::invalid(MISSING_ROW));
    }
    let mut weights: Vec<&RankedRow> = rows.iter().collect();
    weights.sort_by_key(|row| std::cmp::Reverse(row.weight));
    let rank = weights
        .iter()
        .position(|row| row.text == value)
        .ok_or_else(|| EngineError::failed(MISSING_ROW))?;
    let context = format!("{}:{key}", kind.journal_name());
    let connection = open_journal(journal)?;
    let transaction = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate)?;
    let trigger_count = i64::from(options.trigger_count.clamp(1, 10));
    let count: i64 = transaction
        .prepare_cached(COUNT_SELECTION_SQL)?
        .query_row(params![context, key, value], |row| row.get(0))?;
    if count < trigger_count {
        transaction.commit()?;
        return Ok(false);
    }
    transaction
        .prepare_cached(RESET_SELECTION_SQL)?
        .execute(params![context, key, value])?;
    if rank == 0 && kind != PersonalDictionaryKind::Japanese {
        transaction.commit()?;
        return Ok(false);
    }
    let target = if rank == 0 {
        0
    } else {
        ranking_target(rank, options.mode, options.linear_step, false)
    };
    if rank == 0 {
        let already_learned: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM user_dictionary_operations WHERE dictionary=?1 AND key=?2 AND value=?3 AND operation='upsert')",
            params![kind.journal_name(), key, value],
            |row| row.get(0),
        )?;
        if already_learned {
            transaction.commit()?;
            return Ok(false);
        }
    }
    let weight = clamp_managed_weight(weights[target].weight.saturating_add(1));
    transaction
        .prepare_cached(LEARNED_WEIGHT_SQL)?
        .execute(params![kind.journal_name(), key, value, weight])?;
    transaction.commit()?;
    Ok(true)
}
