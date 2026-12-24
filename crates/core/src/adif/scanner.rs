//! Low-level tag scanner over ADI text.
//!
//! Works in `char`s, which are Unicode scalars: that is what LENGTH counts.

use super::model::{Field, Warning, WarningKind, normalize};
use super::text::{is_data, is_space};

/// Enough to describe any real file's problems, and a bound on what a file that is not
/// ADIF at all can cost.
pub const WARNING_LIMIT: usize = 100;

pub(super) struct Scanner {
    chars: Vec<char>,
    index: usize,
    /// Byte offset of `index` into the original *file*, so a warning names a real place.
    byte_offset: usize,
    end_byte: usize,
    pub warnings: Vec<Warning>,
    pub suppressed: usize,
}

/// What was found up to a terminator such as `<EOR>` or `<EOH>`.
#[derive(Default)]
pub(super) struct ScanResult {
    pub fields: Vec<Field>,
    /// Text before the first field. Malformed input only, but its bytes must survive.
    pub leading_text: String,
    /// `EOR`, `eor`, `EOH`. `None` when the input ended first.
    pub terminator_spelling: Option<String>,
    pub trailing_text: String,
}

impl ScanResult {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.terminator_spelling.is_none()
    }

    /// Keeps stray text by attaching it to the field before it, or to the leading text.
    fn carry(&mut self, text: &str) {
        match self.fields.last_mut() {
            Some(field) => field.trailing_text.push_str(text),
            None => self.leading_text.push_str(text),
        }
    }
}

enum Length {
    /// No colon at all, which is what makes a tag a terminator.
    Absent,
    /// A colon, but not a usable number. Still a field.
    Unusable(String),
    Declared(usize, String),
}

struct Tag {
    spelling: String,
    length: Length,
    type_spelling: Option<String>,
    /// Index just past the closing `>`.
    end: usize,
}

/// ADIF names are ASCII letters, digits and underscore. Gates only the broken-LENGTH
/// recovery, so that `<a href="http://x">` in a failed download does not become a column.
fn is_plausible_field_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_terminator_name(name: &str) -> bool {
    matches!(normalize(name).as_str(), "EOR" | "EOH")
}

impl Scanner {
    /// `start_byte` is what the caller already consumed before this text began.
    pub fn new(text: &str, start_byte: usize) -> Self {
        Scanner {
            chars: text.chars().collect(),
            index: 0,
            byte_offset: start_byte,
            end_byte: start_byte + text.len(),
            warnings: Vec::new(),
            suppressed: 0,
        }
    }

    pub fn is_at_end(&self) -> bool {
        self.index >= self.chars.len()
    }

    fn advance(&mut self, to: usize) {
        debug_assert!(to >= self.index, "the scanner cursor only moves forward");
        self.byte_offset += self.chars[self.index..to].iter().map(|c| c.len_utf8()).sum::<usize>();
        self.index = to;
    }

    fn next_tag_start(&self, from: usize) -> Option<usize> {
        self.chars[from..].iter().position(|c| *c == '<').map(|i| from + i)
    }

    fn any_bracket_after(&self, from: usize) -> bool {
        self.chars[from..].iter().any(|c| matches!(c, '<' | '>'))
    }

    fn text(&self, from: usize, to: usize) -> String {
        self.chars[from..to].iter().collect()
    }

    fn all_space(&self, from: usize, to: usize) -> bool {
        self.chars[from..to].iter().all(|c| is_space(*c))
    }

    fn warn(&mut self, kind: WarningKind) {
        if self.warnings.len() < WARNING_LIMIT {
            self.warnings.push(Warning { kind, byte_offset: self.byte_offset });
        } else {
            self.suppressed += 1;
        }
    }

    /// Parses the tag at `start`, which must be a `<`.
    ///
    /// `None` when it cannot be a tag: unterminated, empty, or with a second `<` before
    /// any `>`. That last one matters: scanning past it turned `<<MODE:3>FT8` into a
    /// field named `<MODE`, silently. An unusable LENGTH is *not* `None`; that is a field
    /// with a broken length, and dropping it would lose data (§11).
    fn parse_tag(&self, start: usize) -> Option<Tag> {
        let close =
            start + 1 + self.chars[start + 1..].iter().position(|c| matches!(c, '<' | '>'))?;
        if self.chars[close] == '<' {
            return None;
        }
        let body = self.text(start + 1, close);
        let mut parts = body.splitn(3, ':');
        let spelling = parts.next().filter(|s| !s.is_empty())?.to_string();
        let length_spelling = parts.next().map(str::to_string);
        let type_spelling = parts.next().map(str::to_string);

        let length = match length_spelling {
            None => Length::Absent,
            Some(text) => match text.parse::<i64>().ok().and_then(|n| usize::try_from(n).ok()) {
                Some(n) => Length::Declared(n, text),
                None if is_plausible_field_name(&spelling) => Length::Unusable(text),
                None => return None,
            },
        };
        Some(Tag { spelling, length, type_spelling, end: close + 1 })
    }

    /// Takes `from..to` as the value and `to..next` as its separator, and moves past both.
    fn accept(&mut self, from: usize, to: usize, next: usize) -> (String, String) {
        let taken = (self.text(from, to), self.text(to, next));
        self.advance(next);
        taken
    }

    /// Where exactly `count` UTF-8 bytes end, or `None` if that is not a boundary.
    fn index_after_bytes(&self, count: usize, from: usize) -> Option<usize> {
        // The cursor is already at `from`, so the bytes left are known. Asking first
        // keeps a file full of absurd lengths from being walked to its end each time.
        if count > self.end_byte - self.byte_offset {
            return None;
        }
        let (mut bytes, mut i) = (0, from);
        while i < self.chars.len() && bytes < count {
            bytes += self.chars[i].len_utf8();
            i += 1;
        }
        (bytes == count).then_some(i)
    }

    /// Reads a value by decision 5's recovery ladder. The cursor is at the value.
    fn read_value(&mut self, tag: &Tag) -> (String, String) {
        let start = tag.end;
        let len = self.chars.len();
        let field = || tag.spelling.clone();

        let declared = match &tag.length {
            Length::Declared(n, _) => *n,
            Length::Unusable(text) => {
                let declared = text.clone();
                return self.recover(start, |recovered| WarningKind::UnparseableLength {
                    field: field(),
                    declared,
                    recovered,
                });
            }
            Length::Absent => unreachable!("a terminator has no value"),
        };

        // Compared against what remains, never added first: LENGTH can be i64::MAX.
        let as_chars = (declared <= len - start).then(|| start + declared);

        // 1. LENGTH as characters, with only whitespace before the next tag.
        if let Some(end) = as_chars {
            let next = self.next_tag_start(end).unwrap_or(len);
            if self.all_space(end, next) {
                return self.accept(start, end, next);
            }
        }

        // 2. LENGTH as UTF-8 bytes, which some writers emit.
        if let Some(end) = self.index_after_bytes(declared, start) {
            let next = self.next_tag_start(end).unwrap_or(len);
            // A length that runs past the end of the file and only fits as bytes proves
            // nothing, so rung 4 has it.
            if end != as_chars.unwrap_or(len) && self.all_space(end, next) {
                self.warn(WarningKind::LengthInterpretedAsBytes {
                    field: field(),
                    declared,
                    actual: end - start,
                });
                return self.accept(start, end, next);
            }
        }

        // 3. The length was honest and the run after it is a separator. A run holding
        //    letters or digits is the rest of the value instead: `<CALL:3>W1ABC<MODE:3>`.
        if let Some(end) = as_chars.filter(|end| *end < len) {
            let next = self.next_tag_start(end).unwrap_or(len);
            let is_separator = next < len
                && self.parse_tag(next).is_some()
                && !self.chars[end..next].iter().any(|c| is_data(*c));
            if is_separator || is_space(self.chars[end]) {
                let text = self.text(end, next);
                self.warn(WarningKind::UnexpectedTextBetweenFields { text });
                return self.accept(start, end, next);
            }
        }

        // 4. The length was wrong. Resynchronize from the *start* of the value; from the
        //    end of the declared length would swallow the next field on an overrun.
        self.recover(start, |recovered| WarningKind::LengthMismatch {
            field: field(),
            declared,
            recovered,
        })
    }

    /// Takes everything up to the next `<`, less trailing whitespace, as the value.
    fn recover(
        &mut self,
        start: usize,
        warning: impl FnOnce(usize) -> WarningKind,
    ) -> (String, String) {
        let next = self.next_tag_start(start).unwrap_or(self.chars.len());
        let mut end = next;
        while end > start && is_space(self.chars[end - 1]) {
            end -= 1;
        }
        self.warn(warning(end - start));
        self.accept(start, end, next)
    }

    /// Scans fields until `<EOR>`, `<EOH>` or the end of input.
    pub fn scan_to_terminator(&mut self) -> ScanResult {
        let mut result = ScanResult::default();
        let len = self.chars.len();

        loop {
            let Some(tag_start) = self.next_tag_start(self.index) else {
                // Leftover text goes *after* the terminator the writer will supply.
                // Before it, the two could fuse into a tag that never existed.
                let rest = self.text(self.index, len);
                if result.fields.is_empty() {
                    result.leading_text.push_str(&rest);
                } else {
                    result.trailing_text.push_str(&rest);
                }
                self.advance(len);
                if !result.fields.is_empty() {
                    let field_count = result.fields.len();
                    self.warn(WarningKind::TruncatedFinalRecord { field_count });
                }
                return result;
            };

            result.carry(&self.text(self.index, tag_start));
            self.advance(tag_start);

            let Some(tag) = self.parse_tag(tag_start) else {
                if !self.any_bracket_after(tag_start + 1) {
                    self.finish_inside_tag(tag_start, &mut result);
                    return result;
                }
                self.skip_to_next_tag(tag_start, &mut result);
                continue;
            };

            let length_spelling = match &tag.length {
                Length::Absent if is_terminator_name(&tag.spelling) => {
                    self.advance(tag.end);
                    let next = self.next_tag_start(tag.end).unwrap_or(len);
                    result.trailing_text = self.text(tag.end, next);
                    result.terminator_spelling = Some(tag.spelling);
                    self.advance(next);
                    return result;
                }
                Length::Absent => {
                    // ADIF has exactly two terminators. Taking `<b>` for one would show
                    // a QSO the file does not contain, so it is stray text.
                    let text = self.text(tag_start, tag.end);
                    result.carry(&text);
                    self.warn(WarningKind::UnexpectedTextBetweenFields { text });
                    self.advance(tag.end);
                    continue;
                }
                Length::Unusable(text) | Length::Declared(_, text) => text.clone(),
            };

            self.advance(tag.end);
            let (value, trailing_text) = self.read_value(&tag);

            let name = normalize(&tag.spelling);
            if result.fields.iter().any(|f| f.is_named(&name)) {
                self.warn(WarningKind::DuplicateFieldInRecord { field: name });
            }
            result.fields.push(Field {
                spelling: tag.spelling,
                value,
                length_spelling: Some(length_spelling),
                type_spelling: tag.type_spelling,
                trailing_text,
            });
        }
    }

    /// The file ended partway through the tag at `start`.
    fn finish_inside_tag(&mut self, start: usize, result: &mut ScanResult) {
        let len = self.chars.len();
        let partial = self.text(start, len.min(start + 40));
        self.warn(WarningKind::TruncatedTag { partial });

        // `<EOR` is a terminator missing one byte. Complete it; carrying it forward as
        // text *and* supplying an `<EOR>` wrote the file back ending `<EOR><EOR`.
        let spelling = self.text(start + 1, len);
        if is_terminator_name(&spelling) {
            result.terminator_spelling = Some(spelling);
        } else {
            let rest = self.text(start, len);
            if result.fields.is_empty() {
                result.leading_text.push_str(&rest);
            } else {
                result.trailing_text.push_str(&rest);
            }
        }
        self.advance(len);
    }

    /// Carries everything up to the next `<` that parses, as one warning for the run.
    fn skip_to_next_tag(&mut self, start: usize, result: &mut ScanResult) {
        let mut resume = self.chars.len();
        let mut probe = start + 1;
        while let Some(candidate) = self.next_tag_start(probe) {
            // Stop at a tag the file ends inside too: that has its own diagnostic.
            if self.parse_tag(candidate).is_some() || !self.any_bracket_after(candidate + 1) {
                resume = candidate;
                break;
            }
            probe = candidate + 1;
        }
        self.warn(WarningKind::Resynchronized { skipped: resume - start });
        result.carry(&self.text(start, resume));
        self.advance(resume);
    }
}
