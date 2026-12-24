//! Parsing, editing and writing ADIF `.adi` text. Bytes in, bytes out; no filesystem.

mod duplicates;
mod editing;
mod find;
mod model;
mod parser;
mod scanner;
mod text;
mod writer;

pub use duplicates::DuplicateGroup;
pub use find::FindMatches;
pub use model::{Document, Field, ParseError, Record, Warning, WarningKind, normalize};
pub use parser::parse;
pub use scanner::WARNING_LIMIT;
pub(crate) use text::trim;
pub use writer::write;
