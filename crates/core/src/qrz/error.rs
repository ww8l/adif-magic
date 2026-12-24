use std::fmt;

/// What can go wrong talking to QRZ.
///
/// No case carries a URL. QRZ takes the password as a query parameter, so an error that
/// quoted its request would put the password in an alert or a log (§6.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No credentials entered: the resting state of a fresh install.
    NotConfigured,
    /// Never retried. Repeated bad attempts are how an account gets locked.
    BadCredentials(String),
    SubscriptionRequired(String),
    /// Recovered from once, inside the session. Seen here only if that failed too.
    SessionExpired(String),
    /// Ordinary: a special event call or a busted decode.
    CallsignNotFound(String),
    RateLimited(String),
    /// QRZ's own words, for anything not recognised.
    ServiceError(String),
    MalformedResponse(String),
    /// No network, DNS, timeout, TLS. A description only, never the failing URL.
    TransportFailure(String),
}

impl Error {
    /// Whether every remaining callsign would fail the same way.
    pub fn stops_batch(&self) -> bool {
        !matches!(
            self,
            Error::CallsignNotFound(_) | Error::ServiceError(_) | Error::MalformedResponse(_)
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotConfigured => write!(f, "No QRZ credentials have been entered."),
            Error::BadCredentials(m) => write!(f, "QRZ rejected the username or password: {m}"),
            Error::SubscriptionRequired(m) => {
                write!(f, "This lookup needs an active QRZ XML subscription: {m}")
            }
            Error::SessionExpired(m) => {
                write!(f, "The QRZ session expired and could not be renewed: {m}")
            }
            Error::RateLimited(m) => write!(f, "QRZ is limiting lookups from this account: {m}"),
            Error::CallsignNotFound(call) => write!(f, "QRZ has no record of {call}."),
            Error::ServiceError(m) => write!(f, "QRZ reported: {m}"),
            Error::MalformedResponse(m) => write!(f, "QRZ's response could not be read: {m}"),
            Error::TransportFailure(m) => write!(f, "Could not reach QRZ: {m}"),
        }
    }
}

impl std::error::Error for Error {}
