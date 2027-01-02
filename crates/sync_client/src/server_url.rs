use language::tr;
use std::{fmt, str::FromStr};

use thiserror::Error;
use url::Url;

/// The address of a sync server, without a trailing slash.
///
/// The host of the official server is not known here, because the app gets it from its
/// configuration.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ServerUrl(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum InvalidServerUrl {
    #[error("{}", tr!("the server address is not a URL"))]
    NotAUrl,
    #[error("{}", tr!("the server address must start with https:// or http://"))]
    Scheme,
    #[error("{}", tr!("the server address must not contain a user, a password, a query or a \
                       fragment"))]
    Extra,
}

impl ServerUrl {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ServerUrl {
    type Err = InvalidServerUrl;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let url = Url::parse(text.trim()).map_err(|_| InvalidServerUrl::NotAUrl)?;
        if !matches!(url.scheme(), "https" | "http") {
            return Err(InvalidServerUrl::Scheme);
        }
        let has_user = !url.username().is_empty() || url.password().is_some();
        if has_user || url.query().is_some() || url.fragment().is_some() {
            return Err(InvalidServerUrl::Extra);
        }
        Ok(Self(url.as_str().trim_end_matches('/').to_owned()))
    }
}

impl fmt::Display for ServerUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Debug for ServerUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_server_are_equal() {
        let parse = |text: &str| text.parse::<ServerUrl>().unwrap();
        assert_eq!(
            parse(" HTTPS://Sync.Example/ ").as_str(),
            "https://sync.example"
        );
        assert_eq!(
            parse("https://sync.example:443//"),
            parse("https://sync.example")
        );
        assert_eq!(
            parse("http://localhost:8080").as_str(),
            "http://localhost:8080"
        );
        assert_eq!(
            parse("https://example.org/sync/").as_str(),
            "https://example.org/sync"
        );
    }

    #[test]
    fn refuses_addresses_that_could_leak_or_mislead() {
        for (text, error) in [
            ("sync.example", InvalidServerUrl::NotAUrl),
            ("ftp://sync.example", InvalidServerUrl::Scheme),
            ("https://user:secret@sync.example", InvalidServerUrl::Extra),
            ("https://sync.example/?a=b", InvalidServerUrl::Extra),
        ] {
            assert_eq!(text.parse::<ServerUrl>(), Err(error), "{text}");
        }
    }
}
