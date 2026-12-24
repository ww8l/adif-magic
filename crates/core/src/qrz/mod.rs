//! The QRZ callsign lookup (§10.4), everything but the socket.
//!
//! This crate cannot open a connection. The app supplies a [`Transport`]; the tests
//! supply a script. So "fills empty cells, never overwrites" is provable offline.

mod batch;
mod error;
mod lookup;
mod response;
mod session;

pub use batch::{BatchResult, DEFAULT_PAUSE, look_up_all};
pub use error::Error;
pub use lookup::{
    FIELDS, ProposedFill, callsigns, mapped_values, proposed_fills, records_applying,
};
pub use response::{Callsign, Response, parse_response};
pub use session::{BASE_URL, Credentials, Session, Transport, classify, request_url};
