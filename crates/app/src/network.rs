//! The only code in the app that opens a connection (DESIGN.md §6.5).
//!
//! Kept short so that "what does this app send, and where" can be answered by reading it.
//! The web view cannot connect to anything; see `security` in tauri.conf.json.

use adifmagic_core::qrz::{BASE_URL, Error, Transport};
use std::time::Duration;
use ureq::Agent;

pub struct Https(Agent);

impl Https {
    pub fn new() -> Https {
        Https(
            Agent::config_builder()
                .https_only(true)
                // A redirect would send the password in the address on to another host.
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(15)))
                .build()
                .into(),
        )
    }

    fn fetch(&self, url: &str) -> Result<Vec<u8>, Error> {
        let mut response = self.0.get(url).call().map_err(describe)?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::TransportFailure(format!("the server answered {status}")));
        }
        response.body_mut().read_to_vec().map_err(describe)
    }
}

impl Transport for Https {
    fn get(&self, url: &str) -> Result<Vec<u8>, Error> {
        if !url.starts_with(BASE_URL) {
            return Err(Error::TransportFailure("that address is not QRZ's".into()));
        }
        self.fetch(url)
    }
}

/// In words, and never with the address: the password is in it. So the kinds that quote
/// what they were given are not quoted here.
fn describe(error: ureq::Error) -> Error {
    use ureq::Error as E;
    Error::TransportFailure(match error {
        E::Timeout(_) => "it took too long to answer".into(),
        E::HostNotFound => "its address could not be found. Is this computer online?".into(),
        E::ConnectionFailed => "the connection was refused".into(),
        E::Io(cause) => cause.to_string(),
        E::Tls(why) => format!("the secure connection failed ({why})"),
        E::Rustls(cause) => format!("the secure connection failed ({cause})"),
        _ => "the request failed".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_but_qrz_is_ever_asked() {
        // The host with something on the end, the right host without TLS, and nothing.
        let lookalike = BASE_URL.replacen(".com/", ".com.example/", 1);
        let plain = BASE_URL.replacen("https", "http", 1);
        for url in [lookalike, plain, String::new()] {
            let answer = Https::new().get(&url);
            assert_eq!(answer, Err(Error::TransportFailure("that address is not QRZ's".into())));
        }
    }

    /// Loopback only; nothing leaves the machine.
    #[test]
    fn a_failure_never_repeats_the_address() {
        let agent = Https::new();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        // Answers, but not with TLS, so the handshake is tried and fails.
        let rude = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let answers = rude.local_addr().unwrap();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = rude.accept().unwrap().0.write_all(b"HTTP/1.1 200 OK\r\n\r\nhello");
        });
        let at = |host: &str| BASE_URL.replace("xmldata.qrz.com", host) + "?password=hunter2";
        let (answers, closed) = (at(&answers.to_string()), at(&closed.to_string()));
        for url in [closed.replacen("https", "http", 1), answers, closed, at("bad host")] {
            let message = agent.fetch(&url).unwrap_err().to_string();
            assert!(!message.contains("hunter2"), "{message}");
        }
    }
}
