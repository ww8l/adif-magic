use super::Error;
use crate::adif::trim;
use std::collections::HashMap;
use std::fmt;

/// One station's details, kept as QRZ's raw elements so that anything they add is not
/// silently dropped.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Callsign {
    /// Lowercased element name to text.
    pub elements: HashMap<String, String>,
}

impl Callsign {
    /// An element's trimmed text. Blank is `None`: QRZ sends empty elements for data it
    /// does not have.
    pub fn get(&self, element: &str) -> Option<&str> {
        let value = trim(self.elements.get(&element.to_lowercase())?);
        (!value.is_empty()).then_some(value)
    }

    /// QRZ's own formatted name if there is one, else first and last joined.
    pub fn full_name(&self) -> Option<String> {
        if let Some(name) = self.get("name_fmt") {
            return Some(name.into());
        }
        let parts: Vec<&str> = ["fname", "name"].iter().filter_map(|e| self.get(e)).collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// ADIF's `CNTY` is `MA,Hampden`, so a county without a state is no use.
    pub fn county(&self) -> Option<String> {
        Some(format!("{},{}", self.get("state")?, self.get("county")?))
    }

    /// `land` is the DXCC entity, which is what COUNTRY means; `country` is only the
    /// mailing address.
    pub fn country(&self) -> Option<&str> {
        self.get("land").or_else(|| self.get("country"))
    }
}

/// One answer from QRZ. Sign-in and lookup share a shape.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Response {
    pub callsign: Option<Callsign>,
    pub session_key: Option<String>,
    pub error: Option<String>,
    pub message: Option<String>,
}

/// Hides the session key, which works like a password until it expires.
impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("callsign", &self.callsign.as_ref().and_then(|c| c.get("call")))
            .field("session_key", &self.session_key.as_ref().map(|_| "••••••"))
            .field("error", &self.error)
            .field("message", &self.message)
            .finish()
    }
}

/// Reads QRZ's XML. A proxy's HTML, a captive portal or a cut-off body is an error, not
/// an empty success.
pub fn parse_response(body: &[u8]) -> Result<Response, Error> {
    if body.is_empty() {
        return Err(Error::MalformedResponse("the response was empty".into()));
    }
    let text = std::str::from_utf8(body)
        .map_err(|_| Error::MalformedResponse("the response was not UTF-8 text".into()))?;
    let xml = roxmltree::Document::parse(text)
        .map_err(|error| Error::MalformedResponse(error.to_string()))?;

    let named = |node: &roxmltree::Node, name: &str| {
        node.is_element() && node.tag_name().name().eq_ignore_ascii_case(name)
    };
    if !xml.descendants().any(|node| named(&node, "qrzdatabase")) {
        return Err(Error::MalformedResponse("the response was XML, but not from QRZ".into()));
    }

    // Element names are matched whatever their case; QRZ mixes `<Key>` and `<call>`.
    let block = |name: &str| -> HashMap<String, String> {
        xml.descendants()
            .filter(|node| named(node, name))
            .flat_map(|node| node.children().filter(|child| child.is_element()))
            .map(|child| {
                let text = child.descendants().filter(|n| n.is_text()).filter_map(|n| n.text());
                (child.tag_name().name().to_lowercase(), text.collect())
            })
            .collect()
    };

    let elements = block("callsign");
    let session = Callsign { elements: block("session") };
    Ok(Response {
        callsign: (!elements.is_empty()).then_some(Callsign { elements }),
        session_key: session.get("key").map(Into::into),
        error: session.get("error").map(Into::into),
        message: session.get("message").map(Into::into),
    })
}
