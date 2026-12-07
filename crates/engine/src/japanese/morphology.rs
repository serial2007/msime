//! Productive word forms inferred from Japanese corpus statistics.
//! The generated data and attribution are kept in `data/`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use super::decoder::{JapaneseDictionary, JapaneseLemmaRef};

#[derive(Clone, Copy)]
struct Rule {
    class: u16,
    reading_suffix: &'static str,
    reading_replacement: &'static str,
    surface_suffix: &'static str,
    surface_replacement: &'static str,
    evidence: i64,
    terminal_start: usize,
    finishes_predicate: bool,
}

#[derive(Default)]
struct Forms {
    classes: Vec<u16>,
    by_suffix: HashMap<&'static str, Vec<Rule>>,
}

static FORMS: LazyLock<Forms> = LazyLock::new(|| {
    let mut forms = Forms {
        classes: include_str!("data/mozc-pos-classes.txt")
            .split_ascii_whitespace()
            .filter_map(|class| class.parse().ok())
            .collect(),
        ..Forms::default()
    };
    for (source, finishes_predicate) in [
        (include_str!("data/predicates.tsv"), true),
        (include_str!("data/morphology.tsv"), false),
    ] {
        for line in source.lines() {
            let fields: Vec<_> = line.split('\t').collect();
            let [class, reading_suffix, reading_replacement, surface_suffix, surface_replacement, evidence, terminal_start] =
                fields.as_slice()
            else {
                continue;
            };
            let rule = Rule {
                class: class.parse().expect("generated POS class"),
                reading_suffix,
                reading_replacement,
                surface_suffix,
                surface_replacement,
                evidence: evidence.parse().expect("generated frequency"),
                terminal_start: terminal_start.parse().expect("generated ending boundary"),
                finishes_predicate,
            };
            if rule.evidence < 900 {
                continue;
            }
            for length in (6..=rule.reading_replacement.len()).step_by(3) {
                forms
                    .by_suffix
                    .entry(&rule.reading_replacement[..length])
                    .or_default()
                    .push(rule);
            }
        }
    }
    forms
});

pub(super) struct WordForm<'a> {
    pub lemma: JapaneseLemmaRef<'a>,
    pub surface: String,
    pub reading: String,
    pub adjustment: i64,
    pub supported_end: bool,
}

pub(super) fn forms<'a>(
    dictionary: &'a JapaneseDictionary,
    reading: &str,
    next_kana: &[&str],
    mut emit: impl FnMut(WordForm<'a>),
) {
    let typed_kana = reading.len() / 3;
    if !(2..=14).contains(&typed_kana)
        || dictionary.pos_count() != FORMS.classes.len()
        || reading.len() != typed_kana * 3
        || !reading.chars().all(|ch| matches!(ch, 'ぁ'..='ゖ' | 'ー'))
    {
        return;
    }
    let mut bases: HashMap<String, Vec<JapaneseLemmaRef<'_>>> = HashMap::new();
    let mut visited = HashSet::new();
    let possible_next = if next_kana.is_empty() {
        &[""][..]
    } else {
        next_kana
    };
    let mut observed = String::with_capacity(reading.len() + 6);
    for next in possible_next {
        observed.clear();
        observed.push_str(reading);
        observed.push_str(next);
        let last_cut = reading.len().saturating_sub(3);
        for cut in (0..=last_cut).rev().step_by(3) {
            let Some(rules) = FORMS.by_suffix.get(&observed[cut..]) else {
                continue;
            };
            for rule in rules {
                let matched = observed.len() - cut;
                let extra = (rule.reading_replacement.len() - matched) / 3;
                let terminal = rule.terminal_start * 3;
                if extra > 3 || (next.is_empty() && extra != 0 && matched < terminal + 6) {
                    continue;
                }
                let stem = &reading[..cut];
                let base = [stem, rule.reading_suffix].concat();
                let base_words = bases.entry(base.clone()).or_insert_with(|| {
                    let mut words = Vec::new();
                    dictionary.for_each_exact_lemma_view(&base, 24, |word| words.push(word));
                    words
                });
                for &lemma in base_words.iter() {
                    let Some(surface) = lemma.surface.strip_suffix(rule.surface_suffix) else {
                        continue;
                    };
                    if FORMS.classes.get(usize::from(lemma.right_id)) != Some(&rule.class) {
                        continue;
                    }
                    let surface = [surface, rule.surface_replacement].concat();
                    let predicted_reading = [stem, rule.reading_replacement].concat();
                    if !visited.insert((lemma.token_id, surface.clone(), predicted_reading.clone()))
                    {
                        continue;
                    }
                    let supported_end = rule.finishes_predicate
                        && (matched >= terminal + 6
                            || (!next.is_empty() && cut >= 6 && matched > terminal));
                    let adjustment =
                        180 * extra as i64 - rule.evidence + if supported_end { -900 } else { 900 };
                    emit(WordForm {
                        lemma,
                        surface,
                        reading: predicted_reading,
                        adjustment,
                        supported_end,
                    });
                }
            }
        }
    }
}
