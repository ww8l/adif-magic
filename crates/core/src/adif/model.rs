use std::borrow::Cow;
use std::fmt;

/// Normalizes a field name for lookup. Never locale-aware: a Turkish system must still
/// find `TIME_ON`.
pub fn normalize(name: &str) -> String {
    name.to_uppercase()
}

/// A single `<NAME:LENGTH>value` or `<NAME:LENGTH:TYPE>value` field.
///
/// It remembers how the file wrote it, not just what it means. Drop any of these
/// spellings and an unedited file no longer round-trips (§6.2a).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Field {
    /// The name exactly as the file spelled it: `call`, `CALL` or `Call`.
    pub spelling: String,

    /// The value. `<COMMENT:0>` has an empty value and is still a field (decision 2).
    pub value: String,

    /// LENGTH as the file spelled it: `5`, but also `005` and `+5`. `None` for a field
    /// this app created. The writer honours it only while it still describes the value.
    pub length_spelling: Option<String>,

    /// Everything after the second colon, verbatim. `None` means there was no second
    /// colon; `Some("")` means there was one with nothing after it. Different bytes.
    pub type_spelling: Option<String>,

    /// Literal text between this value and the next `<`. Usually "" or " ".
    pub trailing_text: String,
}

impl Field {
    /// The uppercased name, which is what lookups and columns key on.
    pub fn name(&self) -> String {
        normalize(&self.spelling)
    }

    /// Whether this field has the given name, already normalized. Avoids allocating for
    /// the ASCII names every real file uses.
    pub(crate) fn is_named(&self, normalized: &str) -> bool {
        if self.spelling.is_ascii() && normalized.is_ascii() {
            self.spelling.eq_ignore_ascii_case(normalized)
        } else {
            self.name() == normalized
        }
    }

    pub fn type_indicator(&self) -> Option<char> {
        self.type_spelling.as_ref()?.chars().next()
    }
}

/// A single QSO: an ordered list of fields ended by `<EOR>`. The order is the record's
/// own; three records that disagree about it all come back out as they went in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub fields: Vec<Field>,

    /// `EOR`, `eor` or `Eor`, as the file had it.
    pub terminator_spelling: String,

    /// Text between `<EOR>` and the next record. Usually a newline.
    pub trailing_text: String,

    /// The file ended before this record's `<EOR>`. Kept, not discarded (decision 7).
    pub is_truncated: bool,
}

impl Default for Record {
    fn default() -> Self {
        Record {
            fields: Vec::new(),
            terminator_spelling: "EOR".into(),
            trailing_text: "\n".into(),
            is_truncated: false,
        }
    }
}

impl Record {
    /// The value of a field, case-insensitively. `None` when absent, `Some("")` when
    /// present and empty; the grid shows both as blank but only one writes bytes.
    pub fn get(&self, name: &str) -> Option<&str> {
        let key = normalize(name);
        self.fields.iter().find(|f| f.is_named(&key)).map(|f| f.value.as_str())
    }

    pub fn has_field(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Whether the grid would show an empty cell. This is the test §6.3 means by "fills
    /// empty cells". A cell holding a space is not empty.
    pub fn is_blank(&self, name: &str) -> bool {
        self.get(name).is_none_or(str::is_empty)
    }

    pub fn append_field(&mut self, name: &str, value: &str) {
        self.insert_field(name, value, self.fields.len());
    }

    /// Inserts a field, copying the separator style of its neighbour so an added field
    /// does not butt against `<eor>` in a file that puts a space there.
    pub fn insert_field(&mut self, name: &str, value: &str, at: usize) {
        let position = at.min(self.fields.len());
        let neighbour = self.fields.get(position.saturating_sub(1));
        let trailing_text = neighbour.map(|f| f.trailing_text.clone()).unwrap_or_default();
        self.fields.insert(
            position,
            Field { spelling: name.into(), value: value.into(), trailing_text, ..Field::default() },
        );
    }
}

/// A parsed ADIF file.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Document {
    /// Everything up to and including `<EOH>` and the text after it, verbatim. `None`
    /// for a file with no header, which stays that way (decision 4).
    pub header: Option<String>,

    pub records: Vec<Record>,

    /// The file opened with a UTF-8 BOM. Preserved, not stripped (decision 4).
    pub byte_order_mark: bool,

    /// The file ended right after its last `<EOR>`. Held here and not on the last record,
    /// so that a sort cannot carry it into the middle and fuse two QSOs onto one line.
    pub ends_without_final_separator: bool,

    /// Problems recovered from, capped at `WARNING_LIMIT`.
    pub warnings: Vec<Warning>,

    /// How many more there were. A failed download can hold a hundred thousand.
    pub suppressed_warnings: usize,
}

impl Document {
    /// Every field name in the file, uppercase, merged from all the records (decision 14).
    ///
    /// A field takes the place it holds in the first record that carries it, straight
    /// after whichever known field precedes it there. Columns already placed never move,
    /// so clearing a cell in row 1 cannot send its column to the far right.
    pub fn column_names(&self) -> Vec<String> {
        let mut order: Vec<String> = Vec::new();
        for record in &self.records {
            let mut insertion_point = 0;
            for field in &record.fields {
                // Records nearly always agree, so the next column is the likely match.
                let known = if order.get(insertion_point).is_some_and(|n| field.is_named(n)) {
                    Some(insertion_point)
                } else {
                    order.iter().position(|name| field.is_named(name))
                };
                let at = known.unwrap_or_else(|| {
                    order.insert(insertion_point, field.name());
                    insertion_point
                });
                insertion_point = at + 1;
            }
        }
        order
    }

    /// The header's fields, for reading `USERDEF` or `PROGRAMID`. What gets written is
    /// always `header`, the raw text.
    pub fn header_fields(&self) -> Vec<Field> {
        let header = self.header.as_deref().unwrap_or_default();
        super::scanner::Scanner::new(header, 0).scan_to_terminator().fields
    }
}

/// A non-fatal problem found while parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub kind: WarningKind,
    /// Byte offset into the file as it is on disk, BOM included.
    pub byte_offset: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WarningKind {
    /// LENGTH was a byte count, not a character count (§8).
    LengthInterpretedAsBytes { field: String, declared: usize, actual: usize },
    /// LENGTH matched neither reading; the value was recovered up to the next tag.
    LengthMismatch { field: String, declared: usize, recovered: usize },
    /// LENGTH was not a non-negative number: `<CALL:x>`, `<CALL:>`, `<CALL:-1>`.
    UnparseableLength { field: String, declared: String, recovered: usize },
    /// Text between two fields. Carried through to the output.
    UnexpectedTextBetweenFields { text: String },
    /// Nothing parseable where a tag was expected; this many characters were skipped
    /// over, and kept.
    Resynchronized { skipped: usize },
    /// The file ended before the final `<EOR>`. The record is kept.
    TruncatedFinalRecord { field_count: usize },
    /// The file ended in the middle of a tag.
    TruncatedTag { partial: String },
    /// One record carries a field twice. Both are written back; only the first shows.
    DuplicateFieldInRecord { field: String },
}

/// The one condition that refuses to open a file (decision 6). Decoding leniently would
/// silently alter the user's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub byte_offset: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The file is not valid UTF-8 text. The first invalid byte is at offset {}.",
            self.byte_offset
        )
    }
}

impl std::error::Error for ParseError {}

/// `value`, or "" for an absent field: how the grid, sort and dedupe all see a cell.
pub(super) fn cell<'a>(record: &'a Record, column: &str) -> Cow<'a, str> {
    Cow::Borrowed(record.get(column).unwrap_or_default())
}
