//! Hardened `url::Url` ingress predicate (`HttpUrl`) with pre- and post-parse
//! 2,048-byte caps, scheme allowlist, host requirement, and userinfo/fragment
//! rejection.

use core::error::Error;
use core::fmt::{self, Display, Formatter};

use url::Url;

use crate::kernel::{Predicate, Refined, Value};

impl Value for Url {}

/// Maximum allowed byte length for both raw input and canonical serialized
/// HTTP/HTTPS URLs.
pub const HTTP_URL_MAX_LEN: usize = 2_048;

/// Error returned when parsing or validating an [`HttpUrl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HttpUrlError {
    /// Raw or canonical URL exceeded [`HTTP_URL_MAX_LEN`] bytes.
    TooLong {
        /// Observed byte length.
        actual: usize,
    },
    /// Input could not be parsed as a valid URL.
    InvalidUrl,
    /// Scheme was neither `http` nor `https`.
    UnsupportedScheme,
    /// URL contained embedded credentials (`user:pass@`).
    HasUserinfo,
    /// URL contained a fragment (`#...`).
    HasFragment,
}

impl Display for HttpUrlError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { actual } => {
                write!(f, "URL byte length {actual} exceeds {HTTP_URL_MAX_LEN}-byte limit")
            }
            Self::InvalidUrl => f.write_str("input is not a valid URL"),
            Self::UnsupportedScheme => f.write_str("URL scheme must be `http` or `https`"),
            Self::HasUserinfo => f.write_str("URL must not contain embedded credentials"),
            Self::HasFragment => f.write_str("URL must not contain a `#fragment`"),
        }
    }
}

impl Error for HttpUrlError {}

/// Predicate enforcing hardened `http`/`https` URLs (`<= 2,048` bytes, host
/// required by `http`/`https` parsing, no userinfo, no fragment).
pub struct HttpUrl;

impl Predicate<Url> for HttpUrl {
    type Error = HttpUrlError;

    #[inline]
    fn check(value: &Url) -> Result<(), Self::Error> {
        let len = value.as_str().len();
        if len > HTTP_URL_MAX_LEN {
            return Err(HttpUrlError::TooLong { actual: len });
        }
        if !matches!(value.scheme(), "http" | "https") {
            return Err(HttpUrlError::UnsupportedScheme);
        }
        if !value.username().is_empty() || value.password().is_some() {
            return Err(HttpUrlError::HasUserinfo);
        }
        if value.fragment().is_some() {
            return Err(HttpUrlError::HasFragment);
        }
        Ok(())
    }
}

/// Parse and validate a raw `&str` as an [`HttpUrl`], enforcing the
/// [`HTTP_URL_MAX_LEN`] cap **both before and after** `Url::parse` so
/// percent-encoding or punycode expansion cannot bypass the cap.
///
/// # Errors
///
/// Returns [`HttpUrlError`] if the input exceeds 2,048 bytes, fails URL
/// parsing, or violates any [`HttpUrl`] policy rule.
#[inline]
pub fn parse_http_url(raw: &str) -> Result<Refined<Url, HttpUrl>, HttpUrlError> {
    if raw.len() > HTTP_URL_MAX_LEN {
        return Err(HttpUrlError::TooLong { actual: raw.len() });
    }
    let parsed = Url::parse(raw).map_err(|_| HttpUrlError::InvalidUrl)?;
    Refined::<Url, HttpUrl>::try_new(parsed)
}
