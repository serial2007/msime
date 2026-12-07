//! Cantonese input in toneless Jyutping, read against `msime-cantonese.db` (`language_dictionary`) and the Cantonese rows of the user journal (`UserWords`): the words the user added to the personal dictionary, and what typing learned. Output is Traditional as stored. 选词按拼音的学习开关调频、造词，规则见 [`learning`]；发布的 `msime-cantonese.db` 只读，学到的都写在日志里。

pub mod learning;
pub mod scheme;
pub mod shuangpin;
pub mod syllable;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use scheme::{CantoneseCandidate, CantoneseScheme};
pub use syllable::Inventory;

use crate::error::Result;
use crate::language_dictionary::{self, LanguageDictionary, LanguageEntry};
use crate::types::PersonalDictionaryKind;
use crate::user_dictionary::journal_words::JournalWords;

/// The non-letter keys the scheme spells with while composing: `'` is an explicit syllable boundary.
pub const SPELLING_SYMBOLS_COMPOSING: &str = "'";

/// `msime-cantonese.db` opened for one activation of the scheme, with its syllable inventory read once.
pub struct CantoneseDictionary {
    dictionary: LanguageDictionary,
    inventory: Arc<Inventory>,
}

impl CantoneseDictionary {
    /// Opens `path` read-only; fails as `language_dictionary::open_read_only` does, which the caller reports as the scheme being unavailable.
    pub fn open(path: &Path) -> Result<Self> {
        let dictionary = language_dictionary::open_read_only(path)?;
        let inventory = Arc::new(Inventory::load(&dictionary)?);
        Ok(Self {
            dictionary,
            inventory,
        })
    }

    pub fn dictionary(&self) -> &LanguageDictionary {
        &self.dictionary
    }

    /// The inventory a `CantoneseScheme` segments against.
    pub fn inventory(&self) -> Arc<Inventory> {
        Arc::clone(&self.inventory)
    }
}

pub struct UserWords(JournalWords);

impl UserWords {
    pub fn new(journal: PathBuf) -> Self {
        Self(JournalWords::new(
            journal,
            PersonalDictionaryKind::Cantonese,
        ))
    }

    pub fn refresh(&mut self) {
        self.0.refresh();
    }
}

/// 粤语方案查词的来源：发布的 `msime-cantonese.db`，加上用户的粤语词（可能没有）。两边同一个键下的同一个词合成一行，取较大的权重；合并后仍按权重从重到轻、同权重按文字排，至多 `limit` 行，与只查发布词库时的顺序规则相同。
#[derive(Clone, Copy)]
pub struct CantoneseLexicon<'a> {
    dictionary: &'a LanguageDictionary,
    user: Option<&'a UserWords>,
    /// `UserWords::generation`，在空词表被滤成 `None` 之前取：用户把词删光也算一次变化。
    user_generation: u64,
}

impl<'a> CantoneseLexicon<'a> {
    pub fn new(dictionary: &'a LanguageDictionary, user: Option<&'a UserWords>) -> Self {
        Self {
            dictionary,
            user_generation: user.map_or(0, |user| user.0.generation),
            user: user.filter(|user| !user.0.words.is_empty()),
        }
    }

    /// 用户粤语词的内容版本（`UserWords::generation`）；不带用户词时是 0。发布词库在会话内只读，查词结果只会随它变。
    pub(crate) fn user_generation(&self) -> u64 {
        self.user_generation
    }

    /// `key` 下有没有 `text` 这一行（发布词库或用户的粤语行），不分配。
    pub(crate) fn contains(&self, key: &str, text: &str) -> Result<bool> {
        if self
            .user
            .is_some_and(|user| user.0.exact(key).iter().any(|entry| entry.text == text))
        {
            return Ok(true);
        }
        self.dictionary.contains(key, text)
    }

    /// `LanguageDictionary::lookup_readings(positions, 1)`，并入用户的词：键按位置逐段取自 `positions[i]` 的词条里最重的一条，两边按同一规则比较（权重从重到轻，再按文字、键）。同一个键下的同一个词两边都有时取较大的权重，与 `lookup_into` 的合并规则一致。
    pub(crate) fn lookup_best_reading(
        &self,
        positions: &[&[String]],
    ) -> Result<Option<(String, LanguageEntry)>> {
        let mut best = self
            .dictionary
            .lookup_readings(positions, 1)?
            .into_iter()
            .next();
        let Some(user) = self.user else {
            return Ok(best);
        };
        let Some((first, rest)) = positions.split_first() else {
            return Ok(best);
        };
        let mut consider = |key: &String, entries: &Vec<LanguageEntry>| {
            // 每个键下的词已按权重从重到轻、同权重按文字排好，第一条就是这个键最重的。
            let Some(entry) = entries.first() else {
                return;
            };
            let heavier = best.as_ref().is_none_or(|(best_key, best_entry)| {
                entry
                    .weight
                    .cmp(&best_entry.weight)
                    .then_with(|| best_entry.text.cmp(&entry.text))
                    .then_with(|| best_key.cmp(key))
                    .is_gt()
            });
            if heavier {
                best = Some((key.clone(), entry.clone()));
            }
        };
        for reading in first.iter() {
            if rest.is_empty() {
                if let Some((key, entries)) = user.0.words.get_key_value(reading.as_str()) {
                    consider(key, entries);
                }
                continue;
            }
            // 以 `reading` 加空格开头的键都落在 [`reading `, `reading!`) 里（`!` 紧跟空格），同发布库的范围查询。
            let lower = format!("{reading} ");
            let upper = format!("{reading}!");
            for (key, entries) in user.0.words.range::<str, _>((
                std::ops::Bound::Included(lower.as_str()),
                std::ops::Bound::Excluded(upper.as_str()),
            )) {
                if language_dictionary::key_matches(key, positions) {
                    consider(key, entries);
                }
            }
        }
        Ok(best)
    }

    /// `LanguageDictionary::lookup_into`，并入用户在 `key` 下的词。
    pub(crate) fn lookup_into(
        &self,
        key: &str,
        limit: usize,
        result: &mut Vec<LanguageEntry>,
    ) -> Result<()> {
        self.dictionary.lookup_into(key, limit, result)?;
        let Some(user) = self.user else {
            return Ok(());
        };
        let added = user.0.exact(key);
        if added.is_empty() {
            return Ok(());
        }
        for entry in added {
            match result
                .iter_mut()
                .find(|existing| existing.text == entry.text)
            {
                Some(existing) => existing.weight = existing.weight.max(entry.weight),
                None => result.push(entry.clone()),
            }
        }
        result.sort_by(|left, right| {
            right
                .weight
                .cmp(&left.weight)
                .then_with(|| left.text.cmp(&right.text))
        });
        result.truncate(limit);
        Ok(())
    }

    /// `LanguageDictionary::lookup_completions_into`，并入用户补全 `prefix` 的词。
    pub(crate) fn lookup_completions_into(
        &self,
        prefix: &str,
        limit: usize,
        result: &mut Vec<(String, LanguageEntry)>,
    ) -> Result<()> {
        self.dictionary
            .lookup_completions_into(prefix, limit, result)?;
        let Some(user) = self.user else {
            return Ok(());
        };
        let mut merged = false;
        for (key, entry) in user.0.completions(prefix) {
            merged = true;
            match result
                .iter_mut()
                .find(|(existing_key, existing)| existing_key == key && existing.text == entry.text)
            {
                Some((_, existing)) => existing.weight = existing.weight.max(entry.weight),
                None => result.push((key.clone(), entry.clone())),
            }
        }
        if merged {
            result.sort_by(|(left_key, left), (right_key, right)| {
                right
                    .weight
                    .cmp(&left.weight)
                    .then_with(|| left.text.cmp(&right.text))
                    .then_with(|| left_key.cmp(right_key))
            });
            result.truncate(limit);
        }
        Ok(())
    }
}

impl<'a> From<&'a LanguageDictionary> for CantoneseLexicon<'a> {
    fn from(dictionary: &'a LanguageDictionary) -> Self {
        Self::new(dictionary, None)
    }
}
