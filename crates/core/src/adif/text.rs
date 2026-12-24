//! Text comparison, matching what the Swift app gets from Foundation.
//!
//! Written out because Rust's defaults differ in ways that reach the user's file: what
//! counts as whitespace decides where a value ends, and what counts as the same text
//! decides which QSOs Replace changes.

use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Foundation's `whitespacesAndNewlines`: Unicode whitespace plus the zero-width space,
/// which Rust does not count.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{200B}'
}

/// Text without surrounding whitespace.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Letters, digits and the marks that attach to them: somebody's data, as opposed to
/// the punctuation a logger might put between fields.
pub fn is_data(c: char) -> bool {
    c.is_alphanumeric() || is_combining_mark(c)
}

/// Full case folding, near enough: `ß` becomes `ss` and `ς` becomes `σ`. The dotless
/// `ı` is left alone, because upper-casing it would turn it into an ordinary `i`.
fn fold_case(c: char) -> impl Iterator<Item = char> {
    let keep = (c == 'ı').then_some(c);
    let folded = (c != 'ı').then(|| c.to_uppercase().flat_map(char::to_lowercase));
    keep.into_iter().chain(folded.into_iter().flatten())
}

/// Accents an operator may not be able to type: the combining marks of Latin, Greek and
/// Cyrillic. Marks that change the letter in other scripts, such as the Japanese voicing
/// mark, are not in here, so `か` does not find `が`.
fn is_accent(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{1AB0}'..='\u{1AFF}'
              | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}'
              | '\u{FE20}'..='\u{FE2F}')
}

/// The key a column sorts by: case-insensitive, with `é` next to `e` rather than after
/// `z`.
pub fn sort_key(text: &str) -> String {
    text.nfd().flat_map(fold_case).nfd().collect()
}

/// One folded character, and the bytes of the original it came from.
struct Unit {
    folded: char,
    source: Range<usize>,
    first: bool,
    last: bool,
}

fn units(text: &str) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::with_capacity(text.len());
    for (start, c) in text.char_indices() {
        let source = start..start + c.len_utf8();
        let before = out.len();
        for folded in fold_case(c).nfd().filter(|c| !is_accent(*c)) {
            let first = out.len() == before;
            out.push(Unit { folded, source: source.clone(), first, last: false });
        }
        if out.len() > before {
            out.last_mut().unwrap().last = true;
        } else if let Some(previous) = out.last_mut() {
            // A free-standing accent belongs to the letter it sits on, so replacing that
            // letter takes the accent with it.
            previous.source.end = source.end;
        }
    }
    out
}

/// A search term, folded once so a whole log can be searched with it.
pub struct Needle(Vec<char>);

impl Needle {
    pub fn new(text: &str) -> Self {
        Needle(units(text).into_iter().map(|unit| unit.folded).collect())
    }

    /// Byte ranges of `text` that match, ignoring case and accents, left to right and
    /// never overlapping. A match covers whole characters: `s` does not find half a `ß`.
    pub fn matches(&self, text: &str) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        if self.0.is_empty() {
            return found;
        }
        let units = units(text);
        let mut i = 0;
        while i + self.0.len() <= units.len() {
            let end = i + self.0.len();
            let run = &units[i..end];
            let hit = run[0].first
                && run[run.len() - 1].last
                && run.iter().zip(&self.0).all(|(unit, c)| unit.folded == *c)
                && !units.get(end).is_some_and(|next| is_combining_mark(next.folded));
            if hit {
                found.push(run[0].source.start..run[run.len() - 1].source.end);
                i = end;
            } else {
                i += 1;
            }
        }
        found
    }
}
