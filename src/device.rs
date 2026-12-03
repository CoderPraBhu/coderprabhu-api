//! User-Agent parsing: the Rust counterpart of `uap-java` in `VisitorService.getDeviceDetails`.

use std::error::Error;

use serde::Deserialize;
use ua_parser::{os, user_agent};

/// uap-core's `regexes.yaml`, compiled into the binary so the container needs no data files.
const REGEXES_YAML: &str = include_str!("../regexes.yaml");

/// Only the two sections we use. Skipping `device_parsers` keeps startup time and memory down.
#[derive(Deserialize)]
struct Regexes {
    user_agent_parsers: Vec<user_agent::Parser<'static>>,
    os_parsers: Vec<os::Parser<'static>>,
}

pub struct DeviceParser {
    ua: user_agent::Extractor<'static>,
    os: os::Extractor<'static>,
}

impl DeviceParser {
    pub fn new() -> Result<Self, Box<dyn Error + Send + Sync>> {
        let regexes: Regexes = serde_yaml_ng::from_str(REGEXES_YAML)?;
        let ua = user_agent::Builder::new()
            .push_all(regexes.user_agent_parsers)?
            .build()?;
        let os = os::Builder::new().push_all(regexes.os_parsers)?.build()?;
        Ok(Self { ua, os })
    }

    /// Formats like the Java app: `"<browser> <major>.<minor> - <os> <major>.<minor>"`,
    /// e.g. `Chrome 120.0 - Mac OS X 10.15`. Unknown parts are `Other` and missing
    /// versions print as `null`, exactly as Java's string concatenation of a null did.
    pub fn describe(&self, user_agent: &str) -> String {
        let (browser, b_major, b_minor) = match self.ua.extract(user_agent) {
            Some(v) => (v.family.into_owned(), v.major, v.minor),
            None => ("Other".to_owned(), None, None),
        };
        let (os_name, o_major, o_minor) = match self.os.extract(user_agent) {
            Some(v) => (v.os.into_owned(), v.major, v.minor),
            None => ("Other".to_owned(), None, None),
        };
        format!(
            "{browser} {}.{} - {os_name} {}.{}",
            b_major.unwrap_or("null"),
            b_minor.unwrap_or("null"),
            o_major.as_deref().unwrap_or("null"),
            o_minor.as_deref().unwrap_or("null"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                              (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    #[test]
    fn chrome_on_mac_matches_java_output() {
        let parser = DeviceParser::new().unwrap();
        assert_eq!(parser.describe(CHROME_MAC), "Chrome 120.0 - Mac OS X 10.15");
    }

    #[test]
    fn curl_has_no_os_like_java() {
        let parser = DeviceParser::new().unwrap();
        assert_eq!(
            parser.describe("curl/8.18.0"),
            "curl 8.18 - Other null.null"
        );
    }

    #[test]
    fn empty_user_agent_is_other() {
        // The Java app answered 500 here; the port returns a value instead.
        let parser = DeviceParser::new().unwrap();
        assert_eq!(parser.describe(""), "Other null.null - Other null.null");
    }
}
