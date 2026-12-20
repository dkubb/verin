//! Hardened `url::Url` ingress predicate (`HttpUrl`) with pre- and post-parse
//! 2,048-byte caps, scheme allowlist, host requirement, and userinfo/fragment
//! rejection.

use core::error::Error;
use core::fmt::{self, Display, Formatter};

#[doc(hidden)]
pub use url::Url;

use crate::kernel::{Predicate, Refined, Value};
use crate::primitive::bytes_eq;

impl Value for Url {}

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
        check_http_url_parts(
            value.as_str().len(),
            value.scheme().as_bytes(),
            value.username().is_empty(),
            value.password().is_some(),
            value.fragment().is_some(),
        )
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod http_url_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrlError};

                #[test]
                fn formats_all_five_error_variants() {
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
                    fn renders_all_five_variants_accurately(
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
                }
            }
        }
    }

    mod parse_http_url {
        use alloc::format;

        use proptest::prelude::*;

        use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrlError, parse_http_url};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn enforces_pre_parse_cap_url_syntax_and_post_parse_policy(
                path in proptest::string::string_regex("[a-z0-9]{1,16}").expect("valid pattern"),
                extra in 1_usize..=64_usize,
                spaces in 700_usize..=800_usize,
                bad_raw in proptest::string::string_regex("[a-z ]{1,12}").expect("valid pattern"),
            ) {
                let valid = format!("https://example.com/{path}");
                let parsed = parse_http_url(&valid).unwrap();
                prop_assert_eq!(parsed.as_inner().as_str(), valid.as_str());

                let prefix = "https://example.com/";
                let exact_max = format!("{prefix}{}", "a".repeat(HTTP_URL_MAX_LEN - prefix.len()));
                prop_assert_eq!(exact_max.len(), HTTP_URL_MAX_LEN);
                prop_assert!(parse_http_url(&exact_max).is_ok());

                let pre_long = format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN + extra));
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
            }
        }
    }
}
