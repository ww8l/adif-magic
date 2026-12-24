use super::{Callsign, Error, Response, parse_response};
use crate::adif::trim;
use std::fmt;

/// The only place QRZ lives, and the only host the app may contact (§6.5).
pub const BASE_URL: &str = "https://xmldata.qrz.com/xml/current/";

/// QRZ asks clients to identify themselves.
const AGENT: &str = "ADIFMagic1.0";

/// The seam between this crate and the network. An implementation must not put the URL in
/// its error: the password is in it.
pub trait Transport {
    fn get(&self, url: &str) -> Result<Vec<u8>, Error>;
}

#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl Credentials {
    /// Whether these are worth a request at all.
    pub fn is_usable(&self) -> bool {
        !trim(&self.username).is_empty() && !self.password.is_empty()
    }
}

/// Never prints the password (§6.5).
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"••••••")
            .finish()
    }
}

/// An authenticated conversation with QRZ. The key is held in memory only.
pub struct Session<T> {
    credentials: Credentials,
    transport: T,
    key: Option<String>,
}

impl<T: Transport> Session<T> {
    pub fn new(credentials: Credentials, transport: T) -> Self {
        Session { credentials, transport, key: None }
    }

    /// Looks one callsign up, signing in first if needed. An expired session is renewed
    /// and retried exactly once.
    pub fn lookup(&mut self, callsign: &str) -> Result<Callsign, Error> {
        let wanted = trim(callsign);
        if wanted.is_empty() {
            return Err(Error::CallsignNotFound("(blank)".into()));
        }
        match self.try_lookup(wanted) {
            Err(Error::SessionExpired(_)) => {
                self.key = None;
                self.try_lookup(wanted)
            }
            result => result,
        }
    }

    pub fn sign_out(&mut self) {
        self.key = None;
    }

    fn try_lookup(&mut self, callsign: &str) -> Result<Callsign, Error> {
        let key = self.current_key()?;
        let response = self.send(&[("callsign", callsign), ("s", &key)], Some(callsign))?;
        if let Some(refreshed) = response.session_key {
            self.key = Some(refreshed);
        }
        response.callsign.ok_or_else(|| {
            Error::ServiceError(format!(
                "no record was returned for {callsign}, and no reason was given"
            ))
        })
    }

    fn current_key(&mut self) -> Result<String, Error> {
        if let Some(key) = &self.key {
            return Ok(key.clone());
        }
        if !self.credentials.is_usable() {
            return Err(Error::NotConfigured);
        }
        let Credentials { username, password } = &self.credentials;
        let parameters = [("agent", AGENT), ("password", password), ("username", username)];
        let key = self.send(&parameters, None)?.session_key.ok_or_else(|| {
            Error::MalformedResponse("no session key came back from sign-in".into())
        })?;
        self.key = Some(key.clone());
        Ok(key)
    }

    fn send(&self, parameters: &[(&str, &str)], callsign: Option<&str>) -> Result<Response, Error> {
        let response = parse_response(&self.transport.get(&request_url(parameters))?)?;
        match &response.error {
            Some(message) => Err(classify(message, callsign)),
            None => Ok(response),
        }
    }
}

/// QRZ separates parameters with `;`. Everything outside RFC 3986's unreserved set is
/// escaped, so a password holding `;` or `&` arrives whole; getting that wrong would look
/// exactly like a wrong password.
pub fn request_url(parameters: &[(&str, &str)]) -> String {
    let escape = |value: &str| -> String {
        value
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(b).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    let query: Vec<String> =
        parameters.iter().map(|(name, value)| format!("{name}={}", escape(value))).collect();
    format!("{BASE_URL}?{}", query.join(";"))
}

/// QRZ reports failures as English sentences with no code, so this matches substrings.
/// Anything unrecognised passes through in QRZ's own words.
pub fn classify(message: &str, callsign: Option<&str>) -> Error {
    let text = message.to_lowercase();
    let mentions = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    let message = message.to_string();

    if mentions(&["not found", "no record"]) {
        Error::CallsignNotFound(callsign.map_or(message, Into::into))
    } else if mentions(&[
        "session timeout",
        "invalid session key",
        "session does not exist",
        "invalid session",
    ]) {
        Error::SessionExpired(message)
    } else if mentions(&[
        "username/password",
        "user name or password",
        "password incorrect",
        "incorrect password",
        "invalid user",
    ]) {
        Error::BadCredentials(message)
    } else if mentions(&[
        "subscription",
        "not authorized",
        "not permitted",
        "does not have permission",
    ]) {
        Error::SubscriptionRequired(message)
    } else if mentions(&[
        "exceeded",
        "excessive",
        "rate limit",
        "too many",
        "query limit",
        "daily limit",
        "quota",
    ]) {
        Error::RateLimited(message)
    } else {
        Error::ServiceError(message)
    }
}
