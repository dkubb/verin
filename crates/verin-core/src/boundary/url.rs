//! Hardened `url::Url` ingress predicate (`HttpUrl`) with pre- and post-parse
//! 2,048-byte caps, scheme allowlist, host requirement, userinfo/fragment
//! rejection, and canonical round-trip verification.

use core::error::Error;
use core::fmt::{self, Display, Formatter};

#[doc(hidden)]
pub use url::Url;

use crate::kernel::{Predicate, Refined, Value};
use crate::primitive::bytes_eq;

impl crate::kernel::ValueSeal for Url {}
impl Value for Url {
    const __VERIN_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_RAW_CARRIER;
}

/// Maximum allowed byte length for both raw input and canonical serialized
/// HTTP/HTTPS URLs.
pub use crate::HTTP_URL_MAX_LEN;

/// Error returned when parsing or validating an [`HttpUrl`].
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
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
    /// URL was not in canonical `http://`/`https://` wire form or changed when
    /// its own text was re-parsed.
    NotCanonical,
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
fn check_http_url_parts(
    len: usize,
    scheme_bytes: &[u8],
    username_empty: bool,
    has_password: bool,
    has_fragment: bool,
) -> Result<(), HttpUrlError> {
    if len > HTTP_URL_MAX_LEN {
        return Err(HttpUrlError::TooLong { actual: len });
    }
    if !(bytes_eq(scheme_bytes, b"http") || bytes_eq(scheme_bytes, b"https")) {
        return Err(HttpUrlError::UnsupportedScheme);
    }
    if !username_empty || has_password {
        return Err(HttpUrlError::HasUserinfo);
    }
    if has_fragment {
        return Err(HttpUrlError::HasFragment);
    }
    Ok(())
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
#[allow(missing_docs)]
mod verus_url {
    use vstd::prelude::*;

    use crate::primitive::bytes_eq;

    const _: () = assert!(VERUS_HTTP_URL_MAX_LEN == super::HTTP_URL_MAX_LEN);

    verus! {
        pub(super) const VERUS_HTTP_URL_MAX_LEN: usize = 2_048;

        /// Error returned when parsing or validating an [`super::HttpUrl`].
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum HttpUrlError {
            /// Raw or canonical URL exceeded [`super::HTTP_URL_MAX_LEN`] bytes.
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
            /// URL was not in canonical `http://`/`https://` wire form or changed
            /// when its own text was re-parsed.
            NotCanonical,
        }

        /// Mathematical specification of the `http` / `https` scheme allowlist.
        pub open spec fn spec_is_http_scheme(scheme: Seq<u8>) -> bool {
            scheme == b"http"@ || scheme == b"https"@
        }

        /// Pure Verus-verified policy checker for parsed [`super::HttpUrl`] parts.
        #[inline]
        pub(super) fn check_http_url_parts(
            len: usize,
            scheme_bytes: &[u8],
            username_empty: bool,
            has_password: bool,
            has_fragment: bool,
        ) -> (out: Result<(), HttpUrlError>)
            ensures
                (out == Err(HttpUrlError::TooLong { actual: len }))
                    <==> (len > VERUS_HTTP_URL_MAX_LEN),
                out matches Err(HttpUrlError::UnsupportedScheme)
                    <==> (len <= VERUS_HTTP_URL_MAX_LEN && !spec_is_http_scheme(scheme_bytes@)),
                out matches Err(HttpUrlError::HasUserinfo)
                    <==> (len <= VERUS_HTTP_URL_MAX_LEN
                        && spec_is_http_scheme(scheme_bytes@)
                        && (!username_empty || has_password)),
                out matches Err(HttpUrlError::HasFragment)
                    <==> (len <= VERUS_HTTP_URL_MAX_LEN
                        && spec_is_http_scheme(scheme_bytes@)
                        && username_empty
                        && !has_password
                        && has_fragment),
                out matches Ok(())
                    <==> (len <= VERUS_HTTP_URL_MAX_LEN
                        && spec_is_http_scheme(scheme_bytes@)
                        && username_empty
                        && !has_password
                        && !has_fragment),
                !(out matches Err(HttpUrlError::InvalidUrl)),
        {
            if len > VERUS_HTTP_URL_MAX_LEN {
                return Err(HttpUrlError::TooLong { actual: len });
            }
            if !(bytes_eq(scheme_bytes, b"http") || bytes_eq(scheme_bytes, b"https")) {
                return Err(HttpUrlError::UnsupportedScheme);
            }
            if !username_empty || has_password {
                return Err(HttpUrlError::HasUserinfo);
            }
            if has_fragment {
                return Err(HttpUrlError::HasFragment);
            }
            Ok(())
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
use verus_url::check_http_url_parts;
#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use verus_url::{HttpUrlError, spec_is_http_scheme};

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
            Self::NotCanonical => f.write_str(
                "URL must use canonical http/https wire form and round-trip when re-parsed",
            ),
        }
    }
}

impl Error for HttpUrlError {}

/// Predicate enforcing hardened `http`/`https` URLs (`<= 2,048` bytes, host
/// required by `http`/`https` parsing, no userinfo, no fragment) that parse
/// back identically from their own serialized text.
///
/// A [`Url`] mutated in memory can hold text that re-parsing changes (for
/// example, removing the host of `file://server/example.org/b` and changing
/// the scheme to `http` leaves `http:///example.org/b`, which parses back as
/// `http://example.org/b`). Parse [`Url::as_str`] to normalize first.
///
/// Raw-wire lexical enforcement (lowercase `http://`/`https://` prefix, no
/// trailing ASCII space, and no ASCII control bytes) runs when `HttpUrl`'s own
/// `DeserializeRule` is selected; in a composed `And<L, R>`, the tighter
/// declared cap wins (equal caps select the left reader) and only the selected
/// reader performs raw decoding.
pub struct HttpUrl;

#[inline]
pub(crate) fn check_parts(url: &Url) -> Result<(), HttpUrlError> {
    check_http_url_parts(
        url.as_str().len(),
        url.scheme().as_bytes(),
        url.username().is_empty(),
        url.password().is_some(),
        url.fragment().is_some(),
    )
}

impl Predicate<Url> for HttpUrl {
    type Error = HttpUrlError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &Url) -> Result<(), Self::Error> {
        check_parts(value)?;
        // Run after the 2,048-byte cap so re-parsing is bounded.
        let read = Url::parse(value.as_str()).ok().filter(|read| read == value);
        // `Url::eq` compares only serialization text, so also re-check parsed parts.
        check_parts(&read.ok_or(HttpUrlError::NotCanonical)?)
    }
}

/// Returns `true` when raw wire text starts with exact lowercase `http://` or
/// `https://`, has no trailing ASCII space, and contains no ASCII control bytes
/// (`0x00..=0x1F`, `0x7F`).
#[inline]
pub(crate) fn is_valid_http_url_wire(raw: &str) -> bool {
    let has_prefix = raw.starts_with("http://") || raw.starts_with("https://");
    let bytes = raw.as_bytes();
    has_prefix && bytes[bytes.len() - 1] != b' ' && !bytes.iter().any(|&b| b <= 0x1F || b == 0x7F)
}

/// Parse and validate a raw `&str` as an [`HttpUrl`], enforcing the
/// [`HTTP_URL_MAX_LEN`] cap **both before and after** `Url::parse` so
/// percent-encoding or punycode expansion cannot bypass the cap, and
/// requiring an exact lowercase `http://` or `https://` prefix with no
/// trailing ASCII space or ASCII control bytes (`0x00..=0x1F`, `0x7F`).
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
    let refined = Refined::<Url, HttpUrl>::try_new(parsed)?;
    if !is_valid_http_url_wire(raw) {
        return Err(HttpUrlError::NotCanonical);
    }
    Ok(refined)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod http_url_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrlError};

                #[test]
                fn formats_all_six_error_variants() {
                    assert_eq!(
                        format!("{}", HttpUrlError::TooLong { actual: 2_500 }),
                        format!("URL byte length 2500 exceeds {HTTP_URL_MAX_LEN}-byte limit")
                    );
                    assert_eq!(format!("{}", HttpUrlError::InvalidUrl), "input is not a valid URL");
                    assert_eq!(
                        format!("{}", HttpUrlError::UnsupportedScheme),
                        "URL scheme must be `http` or `https`"
                    );
                    assert_eq!(
                        format!("{}", HttpUrlError::HasUserinfo),
                        "URL must not contain embedded credentials"
                    );
                    assert_eq!(
                        format!("{}", HttpUrlError::HasFragment),
                        "URL must not contain a `#fragment`"
                    );
                    assert_eq!(
                        format!("{}", HttpUrlError::NotCanonical),
                        "URL must use canonical http/https wire form and round-trip when re-parsed"
                    );
                }
            }
        }
    }

    mod http_url {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod url {
                    use alloc::format;

                    use url::Url;

                    use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_http_and_https_and_rejects_every_policy_violation() {
                        let plain_http = Url::parse("http://example.com/v1").unwrap();
                        let secure_https =
                            Url::parse("https://hooks.example.com/v1/orders").unwrap();
                        let exact_max_str =
                            format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN - 20));
                        assert_eq!(exact_max_str.len(), HTTP_URL_MAX_LEN);
                        let exact_max = Url::parse(&exact_max_str).unwrap();

                        assert!(HttpUrl::check(&plain_http).is_ok());
                        assert!(HttpUrl::check(&secure_https).is_ok());
                        assert!(HttpUrl::check(&exact_max).is_ok());

                        let too_long_str =
                            format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN));
                        let too_long = Url::parse(&too_long_str).unwrap();
                        assert_eq!(
                            HttpUrl::check(&too_long),
                            Err(HttpUrlError::TooLong { actual: too_long.as_str().len() })
                        );

                        let bad_scheme = Url::parse("ftp://example.com/file").unwrap();
                        assert_eq!(
                            HttpUrl::check(&bad_scheme),
                            Err(HttpUrlError::UnsupportedScheme)
                        );

                        let with_user = Url::parse("https://admin@example.com/hook").unwrap();
                        assert_eq!(HttpUrl::check(&with_user), Err(HttpUrlError::HasUserinfo));

                        let with_pass_only =
                            Url::parse("https://:secret@example.com/hook").unwrap();
                        assert_eq!(HttpUrl::check(&with_pass_only), Err(HttpUrlError::HasUserinfo));

                        let with_frag = Url::parse("https://example.com/hook#section").unwrap();
                        assert_eq!(HttpUrl::check(&with_frag), Err(HttpUrlError::HasFragment));
                    }

                    #[cfg(unix)]
                    #[test]
                    fn rejects_changing_file_path_urls_after_cheaper_rules() {
                        let from_path = |path: &str| {
                            let mut url = Url::from_file_path(path).unwrap();
                            url.set_host(Some("example.org")).unwrap();
                            url.set_scheme("http").unwrap();
                            url
                        };
                        let dotted = from_path("/a/../b");
                        assert_eq!(dotted.as_str(), "http://example.org/a/../b");
                        assert_eq!(HttpUrl::check(&dotted), Err(HttpUrlError::NotCanonical));
                        assert_eq!(
                            HttpUrl::check(&from_path("/..")),
                            Err(HttpUrlError::NotCanonical)
                        );
                        let resolved = Url::parse(dotted.as_str()).unwrap();
                        assert_eq!(resolved.as_str(), "http://example.org/b");
                        assert_eq!(HttpUrl::check(&resolved), Ok(()));
                        for path in ["/a/b", "/a b", "/a/..b", "/a/%2e%2e/b", "/C|/x"] {
                            assert_eq!(HttpUrl::check(&from_path(path)), Ok(()));
                        }

                        let long = from_path(&format!("/../{}", "a".repeat(HTTP_URL_MAX_LEN)));
                        assert_eq!(
                            HttpUrl::check(&long),
                            Err(HttpUrlError::TooLong { actual: long.as_str().len() })
                        );
                        let mut other = dotted.clone();
                        other.set_scheme("ftp").unwrap();
                        assert_eq!(HttpUrl::check(&other), Err(HttpUrlError::UnsupportedScheme));
                        let mut other = dotted.clone();
                        other.set_username("user").unwrap();
                        assert_eq!(HttpUrl::check(&other), Err(HttpUrlError::HasUserinfo));
                        let mut other = dotted;
                        other.set_fragment(Some("part"));
                        assert_eq!(HttpUrl::check(&other), Err(HttpUrlError::HasFragment));
                    }

                    #[test]
                    fn rejects_urls_without_host_after_cheaper_rules() {
                        let from_file = |path: &str, scheme: &str| {
                            let mut url = Url::parse(&format!("file://server{path}")).unwrap();
                            url.set_host(None).unwrap();
                            url.set_scheme(scheme).unwrap();
                            url
                        };
                        for (scheme, text, read) in [
                            ("http", "http:///example.org/b", "http://example.org/b"),
                            ("https", "https:///example.org/b", "https://example.org/b"),
                        ] {
                            let url = from_file("/example.org/b", scheme);
                            assert_eq!(url.as_str(), text);
                            assert_eq!(HttpUrl::check(&url), Err(HttpUrlError::NotCanonical));
                            let parsed = Url::parse(text).unwrap();
                            assert_eq!(parsed.as_str(), read);
                            assert_eq!(HttpUrl::check(&parsed), Ok(()));
                        }

                        let url = from_file("/a b/c", "http");
                        assert_eq!(url.as_str(), "http:///a%20b/c");
                        assert!(Url::parse(url.as_str()).is_err());
                        assert_eq!(HttpUrl::check(&url), Err(HttpUrlError::NotCanonical));

                        let long = from_file(&format!("/{}", "a".repeat(HTTP_URL_MAX_LEN)), "http");
                        assert_eq!(
                            HttpUrl::check(&long),
                            Err(HttpUrlError::TooLong { actual: long.as_str().len() })
                        );
                        assert_eq!(
                            HttpUrl::check(&from_file("/example.org/b", "ftp")),
                            Err(HttpUrlError::UnsupportedScheme)
                        );
                        let mut url = from_file("/example.org/b", "http");
                        url.set_fragment(Some("part"));
                        assert_eq!(HttpUrl::check(&url), Err(HttpUrlError::HasFragment));
                    }

                    #[cfg(all(feature = "serde", not(debug_assertions)))]
                    #[test]
                    fn rejects_urls_whose_offsets_hide_fragment_or_userinfo() {
                        for (text, field, offset, expected) in [
                            ("https://example.org/#x", 9, None, HttpUrlError::HasFragment),
                            ("https://u@example.org/", 2, Some(7), HttpUrlError::HasUserinfo),
                            ("https://u:p@example.org/", 2, Some(7), HttpUrlError::HasUserinfo),
                            ("https://:p@example.org/", 2, Some(7), HttpUrlError::HasUserinfo),
                        ] {
                            let honest = Url::parse(text).unwrap();
                            let mut fields =
                                honest.serialize_internal(serde_json::value::Serializer).unwrap();
                            fields[field] = offset.into();
                            let url = Url::deserialize_internal(fields).unwrap();
                            assert_eq!(url, honest);
                            assert_eq!(
                                (url.username(), url.password(), url.fragment()),
                                ("", None, None)
                            );
                            assert_eq!(HttpUrl::check(&honest), Err(expected));
                            assert_eq!(HttpUrl::check(&url), Err(expected));
                        }
                    }
                }
            }
        }
    }

    mod parse_http_url {
        use alloc::format;

        use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrlError, parse_http_url};

        #[test]
        fn enforces_pre_and_post_parse_caps_parsing_and_policy() {
            let ok = parse_http_url("https://hooks.example.com/v1/orders").unwrap();
            assert_eq!(ok.as_inner().host_str(), Some("hooks.example.com"));
            assert!(parse_http_url("http://example.com/ok").is_ok());

            let exact_max = format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN - 20));
            assert_eq!(exact_max.len(), HTTP_URL_MAX_LEN);
            assert!(parse_http_url(&exact_max).is_ok());
            let padded = format!("{exact_max} ");
            assert_eq!(url::Url::parse(&padded).unwrap().as_str(), exact_max);
            assert_eq!(
                parse_http_url(&padded),
                Err(HttpUrlError::TooLong { actual: padded.len() })
            );

            let raw_long = format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN));
            assert_eq!(
                parse_http_url(&raw_long),
                Err(HttpUrlError::TooLong { actual: raw_long.len() })
            );

            // Post-parse percent-encoding expansion exceeds HTTP_URL_MAX_LEN:
            let expanding = format!("https://example.com/{}x", " ".repeat(800));
            assert!(expanding.len() <= HTTP_URL_MAX_LEN);
            assert_eq!(parse_http_url(&expanding), Err(HttpUrlError::TooLong { actual: 2_421 }));

            assert_eq!(parse_http_url("not a url"), Err(HttpUrlError::InvalidUrl));
            assert_eq!(parse_http_url("javascript:alert(1)"), Err(HttpUrlError::UnsupportedScheme));
            assert_eq!(
                parse_http_url("https://admin:secret@example.com/hook"),
                Err(HttpUrlError::HasUserinfo)
            );
            assert_eq!(
                parse_http_url("https://:secret@example.com/hook"),
                Err(HttpUrlError::HasUserinfo)
            );
            assert_eq!(
                parse_http_url("https://example.com/hook#frag"),
                Err(HttpUrlError::HasFragment)
            );
            // Boundary checks around ASCII control/space thresholds:
            // interior 0x20 (space), 0x7E ('~'), and non-ASCII UTF-8 bytes
            // (>= 0x80) are accepted; 0x00, 0x1F, trailing 0x20, and 0x7F
            // (DEL) are rejected.
            assert!(parse_http_url("http://example.com/a b").is_ok());
            assert!(parse_http_url("http://example.com/a~b").is_ok());
            assert!(parse_http_url("https://example.com/café").is_ok());
            for non_canonical in [
                "HTTP://A",
                "Https://h/",
                "http:h",
                "http:/h",
                "http:\\\\h",
                "  http://h",
                "\thttp://h",
                "http://h ",
                "http://h  ",
                "\u{1}http://h",
                "http://a\tb/",
                "http://a\nb/",
                "http://a\rb/",
                "http://example.com/a\0b",
                "http://example.com/a\u{1f}b",
                "http://example.com/a\x7fb",
            ] {
                assert_eq!(
                    parse_http_url(non_canonical),
                    Err(HttpUrlError::NotCanonical),
                    "expected NotCanonical for {non_canonical:?}"
                );
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod http_url_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrlError};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn renders_all_six_variants_accurately(
                        actual in (HTTP_URL_MAX_LEN + 1)..=(HTTP_URL_MAX_LEN + 2_000),
                    ) {
                        prop_assert_eq!(
                            format!("{}", HttpUrlError::TooLong { actual }),
                            format!("URL byte length {actual} exceeds {HTTP_URL_MAX_LEN}-byte limit")
                        );
                        prop_assert_eq!(
                            format!("{}", HttpUrlError::InvalidUrl),
                            "input is not a valid URL"
                        );
                        prop_assert_eq!(
                            format!("{}", HttpUrlError::UnsupportedScheme),
                            "URL scheme must be `http` or `https`"
                        );
                        prop_assert_eq!(
                            format!("{}", HttpUrlError::HasUserinfo),
                            "URL must not contain embedded credentials"
                        );
                        prop_assert_eq!(
                            format!("{}", HttpUrlError::HasFragment),
                            "URL must not contain a `#fragment`"
                        );
                        prop_assert_eq!(
                            format!("{}", HttpUrlError::NotCanonical),
                            "URL must use canonical http/https wire form and round-trip when re-parsed"
                        );
                    }
                }
            }
        }
    }

    mod http_url {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod url {
                    use alloc::format;

                    use proptest::prelude::*;
                    use url::Url;

                    use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError};
                    use crate::composition::And;
                    use crate::kernel::{Predicate, Refined};
                    use crate::primitive::{
                        AsciiDigit, AsciiLowercase, CharOr, EachChar, LenChars, StrRule,
                    };

                    type LowerCred = Refined<
                        alloc::string::String,
                        StrRule<And<LenChars<1, 8>, EachChar<AsciiLowercase>>>,
                    >;
                    type LowerAlnumFrag = Refined<
                        alloc::string::String,
                        StrRule<And<LenChars<1, 8>, EachChar<CharOr<AsciiLowercase, AsciiDigit>>>>,
                    >;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn enforces_length_scheme_userinfo_and_fragment_policy(
                            path in proptest::string::string_regex("[a-z0-9/_-]{1,24}")
                                .expect("valid pattern"),
                            user in any::<LowerCred>(),
                            pass in any::<LowerCred>(),
                            frag in any::<LowerAlnumFrag>(),
                            extra in 1_usize..=64_usize,
                        ) {
                            let user = user.into_inner();
                            let pass = pass.into_inner();
                            let frag = frag.into_inner();
                            let plain_http =
                                Url::parse(&format!("http://example.com/{path}")).unwrap();
                            let secure_https =
                                Url::parse(&format!("https://example.com/{path}")).unwrap();
                            prop_assert!(HttpUrl::check(&plain_http).is_ok());
                            prop_assert!(HttpUrl::check(&secure_https).is_ok());

                            let prefix = "https://example.com/";
                            let exact_max = Url::parse(&format!(
                                "{prefix}{}",
                                "a".repeat(HTTP_URL_MAX_LEN - prefix.len())
                            ))
                            .unwrap();
                            prop_assert_eq!(exact_max.as_str().len(), HTTP_URL_MAX_LEN);
                            prop_assert!(HttpUrl::check(&exact_max).is_ok());

                            let long_url = Url::parse(&format!(
                                "https://example.com/{}",
                                "a".repeat(HTTP_URL_MAX_LEN + extra)
                            ))
                            .unwrap();
                            prop_assert_eq!(
                                HttpUrl::check(&long_url),
                                Err(HttpUrlError::TooLong { actual: long_url.as_str().len() })
                            );

                            let bad_scheme =
                                Url::parse(&format!("ftp://example.com/{path}")).unwrap();
                            prop_assert_eq!(
                                HttpUrl::check(&bad_scheme),
                                Err(HttpUrlError::UnsupportedScheme)
                            );

                            let with_user =
                                Url::parse(&format!("https://{user}@example.com/{path}")).unwrap();
                            prop_assert_eq!(
                                HttpUrl::check(&with_user),
                                Err(HttpUrlError::HasUserinfo)
                            );

                            let with_pass =
                                Url::parse(&format!("https://:{pass}@example.com/{path}")).unwrap();
                            prop_assert_eq!(
                                HttpUrl::check(&with_pass),
                                Err(HttpUrlError::HasUserinfo)
                            );

                            let with_frag =
                                Url::parse(&format!("https://example.com/{path}#{frag}")).unwrap();
                            prop_assert_eq!(
                                HttpUrl::check(&with_frag),
                                Err(HttpUrlError::HasFragment)
                            );
                        }
                    }

                    #[cfg(unix)]
                    #[test]
                    fn rejects_file_path_urls_exactly_when_segment_is_dot_dot() {
                        use alloc::string::String;
                        use alloc::vec::Vec;

                        use proptest::test_runner::{Config, TestRunner};

                        let mut runner = TestRunner::new(Config {
                            cases: 256,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        });
                        let segment = prop_oneof![
                            2 => Just(String::from("..")),
                            1 => proptest::sample::select(alloc::vec![".", "...", "..a", "a.."])
                                .prop_map(String::from),
                            3 => "[a-z0-9]{1,6}",
                        ];
                        let input = (
                            proptest::collection::vec(segment, 1..=6),
                            any::<bool>(),
                            proptest::sample::select(alloc::vec!["http", "https"]),
                        );
                        runner
                            .run(&input, |(segments, directory, scheme)| {
                                let path = format!("/{}", segments.join("/"));
                                let mut url = if directory {
                                    Url::from_directory_path(path)
                                } else {
                                    Url::from_file_path(path)
                                }
                                .unwrap();
                                url.set_host(Some("example.org")).unwrap();
                                url.set_scheme(scheme).unwrap();

                                let dotted = segments.iter().any(|segment| segment == "..");
                                let expected =
                                    if dotted { Err(HttpUrlError::NotCanonical) } else { Ok(()) };
                                prop_assert_eq!(HttpUrl::check(&url), expected);

                                let mut kept = Vec::new();
                                for segment in &segments {
                                    match segment.as_str() {
                                        ".." => {
                                            kept.pop();
                                        }
                                        "." => {}
                                        name => kept.push(name),
                                    }
                                }
                                let read = Url::parse(url.as_str()).unwrap();
                                prop_assert_eq!(HttpUrl::check(&read), Ok(()));
                                let names: Vec<_> = read
                                    .path_segments()
                                    .unwrap()
                                    .filter(|name| !name.is_empty())
                                    .collect();
                                prop_assert_eq!(names, kept);
                                Ok(())
                            })
                            .unwrap();
                    }

                    #[test]
                    fn rejects_web_urls_exactly_when_host_was_removed() {
                        use proptest::test_runner::{Config, TestRunner};

                        let mut runner = TestRunner::new(Config {
                            cases: 256,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        });
                        let input = (
                            "[a-z]{1,8}",
                            "[a-z0-9]{1,6}",
                            any::<bool>(),
                            proptest::sample::select(alloc::vec!["http", "https"]),
                            0_u8..6,
                        );
                        runner
                            .run(&input, |(host, name, removed, scheme, fault)| {
                                let name = if fault == 0 { name.repeat(2_048) } else { name };
                                let scheme = if fault == 1 { "ftp" } else { scheme };
                                let text = format!("file://server/{host}.org/{name}");
                                let mut url = Url::parse(&text).unwrap();
                                if removed {
                                    url.set_host(None).unwrap();
                                }
                                url.set_scheme(scheme).unwrap();
                                if fault == 2 {
                                    url.set_fragment(Some(&name));
                                }

                                let expected = match fault {
                                    0 => Err(HttpUrlError::TooLong { actual: url.as_str().len() }),
                                    1 => Err(HttpUrlError::UnsupportedScheme),
                                    2 => Err(HttpUrlError::HasFragment),
                                    _ if removed => Err(HttpUrlError::NotCanonical),
                                    _ => Ok(()),
                                };
                                prop_assert_eq!(HttpUrl::check(&url), expected);

                                let read = Url::parse(url.as_str()).unwrap();
                                let (read_host, path) = if removed {
                                    (format!("{host}.org"), format!("/{name}"))
                                } else {
                                    ("server".into(), format!("/{host}.org/{name}"))
                                };
                                prop_assert_eq!(read.host_str(), Some(read_host.as_str()));
                                prop_assert_eq!(read.path(), path);
                                Ok(())
                            })
                            .unwrap();
                    }
                }
            }
        }
    }

    mod parse_http_url {
        use alloc::format;

        use proptest::prelude::*;

        use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrlError, parse_http_url};

        #[test]
        fn enforces_pre_parse_cap_url_syntax_and_post_parse_policy() {
            use proptest::test_runner::{Config, TestRunner};

            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(
                &(
                    proptest::string::string_regex("[a-z0-9]{1,16}").expect("valid pattern"),
                    1_usize..=64_usize,
                    700_usize..=800_usize,
                    proptest::string::string_regex("[a-z ]{1,12}").expect("valid pattern"),
                ),
                |(path, extra, spaces, bad_raw)| {
                    let valid = format!("https://example.com/{path}");
                    let parsed = parse_http_url(&valid).unwrap();
                    prop_assert_eq!(parsed.as_inner().as_str(), valid.as_str());

                    let prefix = "https://example.com/";
                    let exact_max =
                        format!("{prefix}{}", "a".repeat(HTTP_URL_MAX_LEN - prefix.len()));
                    prop_assert_eq!(exact_max.len(), HTTP_URL_MAX_LEN);
                    prop_assert!(parse_http_url(&exact_max).is_ok());
                    let padded = format!("{exact_max}{}", " ".repeat(extra));
                    prop_assert_eq!(
                        parse_http_url(&padded),
                        Err(HttpUrlError::TooLong { actual: padded.len() })
                    );

                    let pre_long =
                        format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN + extra));
                    prop_assert_eq!(
                        parse_http_url(&pre_long),
                        Err(HttpUrlError::TooLong { actual: pre_long.len() })
                    );
                    let over_two = format!("{exact_max}ab");
                    prop_assert_eq!(
                        parse_http_url(&over_two),
                        Err(HttpUrlError::TooLong { actual: HTTP_URL_MAX_LEN + 2 })
                    );

                    let post_long = format!("https://example.com/{}x", " ".repeat(spaces));
                    prop_assert!(post_long.len() <= HTTP_URL_MAX_LEN);
                    prop_assert_eq!(
                        parse_http_url(&post_long),
                        Err(HttpUrlError::TooLong { actual: 20 + spaces * 3 + 1 })
                    );

                    prop_assert_eq!(parse_http_url(&bad_raw), Err(HttpUrlError::InvalidUrl));
                    prop_assert_eq!(
                        parse_http_url(&format!("ftp://example.com/{path}")),
                        Err(HttpUrlError::UnsupportedScheme)
                    );
                    prop_assert_eq!(
                        parse_http_url(&format!("https://example.com/{path}#f")),
                        Err(HttpUrlError::HasFragment)
                    );
                    for non_canonical in [
                        format!("HTTP://example.com/{path}"),
                        format!("Https://example.com/{path}"),
                        format!("http:example.com/{path}"),
                        format!("http:/example.com/{path}"),
                        format!("http:\\\\example.com/{path}"),
                        format!("  http://example.com/{path}"),
                        format!("http://example.com/{path} "),
                        format!("\u{1}http://example.com/{path}"),
                        format!("http://example.com/{path}\t"),
                        format!("http://example.com/{path}\n"),
                        format!("http://example.com/{path}\0"),
                        format!("http://example.com/{path}\u{1f}"),
                        format!("http://example.com/{path}\x7f"),
                    ] {
                        prop_assert_eq!(
                            parse_http_url(&non_canonical),
                            Err(HttpUrlError::NotCanonical)
                        );
                    }
                    Ok(())
                },
            )
            .unwrap();
        }
    }
}
