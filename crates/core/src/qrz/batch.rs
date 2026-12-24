use super::{Callsign, Error, Session, Transport};
use std::collections::HashMap;
use std::time::Duration;

/// One request at a time with a pause between, which is what QRZ's terms ask for.
pub const DEFAULT_PAUSE: Duration = Duration::from_millis(100);

/// Everything a batch produced, including a partial one.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BatchResult {
    /// Keyed by callsign as asked for.
    pub found: HashMap<String, Callsign>,
    pub failures: Vec<(String, Error)>,
    /// Set when the batch gave up because every remaining callsign would fail alike.
    pub stopped_early: Option<Error>,
    pub not_attempted: Vec<String>,
    pub was_cancelled: bool,
}

/// Looks each callsign up in turn. Never fails as a whole: what was already fetched comes
/// back along with the reason it stopped.
///
/// `cancelled` is also checked after an error, because cancelling mid-request can look
/// like a network failure and the operator should not be told their network is down.
pub fn look_up_all<T: Transport>(
    callsigns: &[String],
    session: &mut Session<T>,
    pause: Duration,
    cancelled: impl Fn() -> bool,
    mut progress: impl FnMut(usize, usize),
) -> BatchResult {
    let mut result = BatchResult::default();
    for (index, callsign) in callsigns.iter().enumerate() {
        if index > 0 && !pause.is_zero() {
            std::thread::sleep(pause);
        }
        let answer = if cancelled() { Err(None) } else { session.lookup(callsign).map_err(Some) };
        let stopped = match answer {
            Ok(found) => {
                result.found.insert(callsign.clone(), found);
                false
            }
            Err(error) if error.is_none() || cancelled() => {
                result.was_cancelled = true;
                true
            }
            Err(Some(error)) if !error.stops_batch() => {
                result.failures.push((callsign.clone(), error));
                false
            }
            Err(error) => {
                result.stopped_early = error;
                true
            }
        };
        if stopped {
            result.not_attempted = callsigns[index..].to_vec();
            return result;
        }
        progress(index + 1, callsigns.len());
    }
    result
}
