//! Everything WW8L ADIF Magic knows about logs, with no user interface attached.
//!
//! A port of the Swift ADIFKit, POTAKit and QRZKit (decision 20). The split is the same
//! and for the same reason: what an edit *means* to a file lives here, where tests can
//! reach it, and the app is left with windows, dialogs and wording.
//!
//! The governing invariant is DESIGN.md §6.2a: an unedited file written back out is
//! byte-identical to what came in.

pub mod adif;
pub mod files;
pub mod log;
pub mod pota;
pub mod qrz;
