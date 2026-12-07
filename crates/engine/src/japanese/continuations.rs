//! Short continuation tables derived from Japanese-GSD. See data/NOTICE.txt.

use std::collections::HashMap;
use std::sync::LazyLock;

type Table = HashMap<&'static str, &'static str>;

fn table(source: &'static str) -> Table {
    source
        .lines()
        .map(|line| line.split_once('\t').unwrap_or((line, "")))
        .collect()
}

static WORDS: LazyLock<Table> = LazyLock::new(|| table(include_str!("data/loanword-prefixes.tsv")));
static ENDINGS: LazyLock<Table> =
    LazyLock::new(|| table(include_str!("data/loanword-endings.tsv")));
static NEXT: LazyLock<Table> =
    LazyLock::new(|| table(include_str!("data/sentence-transitions.tsv")));

fn follow(model: &Table, text: &str, min: usize, max: usize) -> Option<&'static str> {
    text.char_indices()
        .map(|(start, _)| &text[start..])
        .filter(|suffix| (min..=max).contains(&suffix.len()))
        .find_map(|suffix| model.get(suffix).copied())
}

pub(super) fn loanword(reading: &str, productive: bool) -> Option<String> {
    WORDS
        .get(reading)
        .copied()
        .or_else(|| {
            productive
                .then(|| follow(&ENDINGS, reading, 6, 15))
                .flatten()
        })
        .filter(|continuation| !continuation.is_empty())
        .map(|continuation| [reading, continuation].concat())
}

pub(super) fn expected_next(surface: &str) -> Option<&'static str> {
    follow(&NEXT, surface, 6, 40)
}

pub(super) fn finish_sentence(surface: &str) -> Option<String> {
    let mut sentence = surface.to_owned();
    for step in 0..12 {
        let next = follow(&NEXT, &sentence, if step == 0 { 6 } else { 3 }, 40)?;
        sentence.push_str(next);
        if matches!(next, "。" | "？" | "！") {
            return (step > 0).then_some(sentence);
        }
    }
    None
}
