//! Windows Japanese ranking weights evaluated on the Linux lattice.

use std::sync::LazyLock;

use super::decoder::{JapaneseDictionary, JapaneseLemmaRef};

mod data {
    include!("data/rank-coefficients.rs");
    include!("data/rank-context.rs");
}
use data::*;

type Weights = Vec<((&'static str, &'static str), i16)>;

fn weights(source: &'static str) -> Weights {
    source
        .lines()
        .map(|row| {
            let (context, rest) = row.split_once('\t').expect("ranking context");
            let (word, score) = rest.split_once('\t').expect("ranking score");
            ((context, word), score.parse().expect("ranking coefficient"))
        })
        .collect()
}

static READINGS: LazyLock<Weights> =
    LazyLock::new(|| weights(include_str!("data/rank-readings.tsv")));
static PAIRS: LazyLock<Weights> = LazyLock::new(|| weights(include_str!("data/rank-pairs.tsv")));
static POS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    include_str!("data/rank-pos-classes.txt")
        .split_ascii_whitespace()
        .map(|id| id.parse().expect("ranking POS group"))
        .collect()
});

pub(super) fn supports(dictionary: &JapaneseDictionary) -> bool {
    dictionary.pos_count() == POS.len()
}

fn scale(value: i64, weight: i64) -> i64 {
    value * weight / 1024
}

fn bonus(weights: &Weights, context: &str, word: &str) -> i64 {
    weights
        .binary_search_by(|row| row.0.cmp(&(context, word)))
        .map_or(0, |index| i64::from(weights[index].1))
}

fn hash(mut value: u64, text: &str) -> u64 {
    for byte in text.bytes() {
        value = (value ^ u64::from(byte)).wrapping_mul(1099511628211);
    }
    value
}

pub(super) fn reading_hash(reading: &str) -> u64 {
    (hash(14695981039346656037, reading) ^ 255).wrapping_mul(1099511628211)
}

pub(super) fn spelling(reading_hash: u64, word: &str) -> i64 {
    let key = hash(reading_hash, word);
    SPELLINGS
        .binary_search_by_key(&key, |row| row.0)
        .map_or(0, |index| i64::from(SPELLINGS[index].1))
}

fn bmp(ch: char) -> u32 {
    let value = u32::from(ch);
    if (0x800..=0xffff).contains(&value) {
        value
    } else {
        0
    }
}

fn adjacent(left: u32, right: u32) -> i64 {
    if left == 0 || right == 0 {
        return 0;
    }
    let key = (left << 16) | right;
    CHARACTER_PAIRS
        .binary_search_by_key(&key, |row| row.0)
        .map_or(0, |index| i64::from(CHARACTER_PAIRS[index].1))
}

fn group(id: u16) -> usize {
    POS.get(usize::from(id))
        .map_or(BOUNDARY_GROUP, |id| usize::from(*id))
}

pub(super) fn lexical_cost(
    lemma: JapaneseLemmaRef<'_>,
    surface: &str,
    spelling_difference: i64,
    whole: bool,
) -> i64 {
    let mut current = 0;
    let mut adjustment = 0;
    let mut internal = 0;
    for ch in surface.chars() {
        let next = bmp(ch);
        adjustment += match ch {
            '\u{4e00}'..='\u{9fff}' => KANJI_OFFSET,
            '\u{30a0}'..='\u{30ff}' => KATAKANA_OFFSET,
            ch if ch.is_ascii() => ASCII_OFFSET,
            _ => 0,
        };
        internal += adjacent(current, next);
        current = next;
    }
    i64::from(lemma.word_cost)
        + POS_OFFSET
            .get(group(lemma.right_id))
            .map_or(0, |offset| i64::from(*offset))
        + WORD_OFFSET
        + if lemma.reading.len() == 3 {
            SINGLE_MORA_OFFSET
        } else {
            0
        }
        + adjustment
        - scale(internal, PAIR_SCALE)
        + scale(spelling_difference, SPELLING_SCALE)
        + if whole {
            WHOLE_WORD_OFFSET
                - scale(
                    bonus(&READINGS, lemma.reading, surface) / 2,
                    OBSERVED_WORD_SCALE,
                )
        } else {
            0
        }
}

pub(super) fn connection(
    dictionary: &JapaneseDictionary,
    previous: u16,
    previous_word: &str,
    previous_text: &str,
    expected: Option<&str>,
    lemma: JapaneseLemmaRef<'_>,
    surface: &str,
) -> i64 {
    let group_before = if previous_text.is_empty() {
        BOUNDARY_GROUP
    } else {
        group(previous)
    };
    scale(
        i64::from(dictionary.connection_cost(previous, lemma.left_id)),
        TRANSITION_SCALE,
    ) + i64::from(POS_TRANSITION[group_before][group(lemma.right_id)])
        - scale(
            bonus(&PAIRS, previous_word, surface) / 2,
            OBSERVED_WORD_SCALE,
        )
        - surface_pair(previous_text, surface)
        - if expected == Some(surface) {
            TRANSITION_SCALE
        } else {
            0
        }
}

pub(super) fn surface_pair(left: &str, right: &str) -> i64 {
    scale(
        adjacent(
            left.chars().next_back().map_or(0, bmp),
            right.chars().next().map_or(0, bmp),
        ),
        PAIR_SCALE,
    )
}

pub(super) fn ending(dictionary: &JapaneseDictionary, previous: u16) -> i64 {
    scale(
        i64::from(dictionary.connection_cost(previous, 0)),
        TRANSITION_SCALE,
    ) + i64::from(POS_TRANSITION[group(previous)][BOUNDARY_GROUP])
}
