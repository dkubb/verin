//! Quarantined `regex` predicate adapter (`MatchesRegex`).

use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::marker::PhantomData;

use regex::Regex;

use crate::kernel::Predicate;

/// User-supplied compiled regular expression provider for [`MatchesRegex`].
///
/// [`MatchesRegex`] requires the leftmost match of `P::regex()` to span the
/// entire input string (`0..value.len()`), so unanchored patterns fail closed
/// on partial matches. Anchor every pattern with `\A(?:...)\z` (preserving any
/// `RegexBuilder` flags) so overlapping alternations (`a|ab`) and lazy
/// quantifiers (`a+?`) match the entire input rather than stopping at a shorter
/// prefix.
pub trait RegexPattern {
    /// Return a reference to the compiled [`Regex`].
    fn regex() -> &'static Regex;
}

/// Error returned when a string does not match the required regular expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PatternMismatch;

impl Display for PatternMismatch {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("string does not match required pattern")
    }
}

impl Error for PatternMismatch {}

/// Predicate requiring the leftmost match of `P::regex()` to span the entire
/// `&str` (`0..value.len()`).
///
/// Unanchored patterns fail closed on partial substring matches rather than
/// accepting inputs that merely contain a match. Anchor every compiled
/// [`Regex`] with `\A(?:...)\z` (preserving all `RegexBuilder` flags) so
/// overlapping alternations (`a|ab`) and lazy quantifiers (`a+?`) cannot stop
/// at a shorter prefix.
pub struct MatchesRegex<P>(PhantomData<fn() -> P>);

impl<P: RegexPattern> Predicate<str> for MatchesRegex<P> {
    type Error = PatternMismatch;
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if P::regex().find(value).is_some_and(|m| m.start() == 0 && m.end() == value.len()) {
            Ok(())
        } else {
            Err(PatternMismatch)
        }
    }
}

#[cfg(test)]
mod test_support {
    extern crate std;

    use std::sync::LazyLock;

    use regex::{Regex, RegexBuilder};

    use super::RegexPattern;

    pub(super) struct DigitsOnly;

    impl RegexPattern for DigitsOnly {
        #[allow(clippy::expect_used)]
        fn regex() -> &'static Regex {
            static DIGITS: LazyLock<Regex> =
                LazyLock::new(|| Regex::new("^[0-9]+$").expect("valid digit pattern"));
            &DIGITS
        }
    }

    fn must_compile(res: Result<Regex, regex::Error>) -> Regex {
        res.expect("test regex must compile")
    }

    pub(super) struct UnanchoredSku;

    impl RegexPattern for UnanchoredSku {
        fn regex() -> &'static Regex {
            static SKU: LazyLock<Regex> =
                LazyLock::new(|| must_compile(Regex::new(r"[A-Z]{3}-\d{4}")));
            &SKU
        }
    }

    pub(super) struct UnanchoredPrefixAlt;

    impl RegexPattern for UnanchoredPrefixAlt {
        fn regex() -> &'static Regex {
            static ALT: LazyLock<Regex> = LazyLock::new(|| must_compile(Regex::new("a|ab")));
            &ALT
        }
    }

    pub(super) struct AnchoredPrefixAlt;

    impl RegexPattern for AnchoredPrefixAlt {
        fn regex() -> &'static Regex {
            static ALT: LazyLock<Regex> =
                LazyLock::new(|| must_compile(Regex::new(r"\A(?:a|ab)\z")));
            &ALT
        }
    }

    pub(super) struct LongestFirstAlt;

    impl RegexPattern for LongestFirstAlt {
        fn regex() -> &'static Regex {
            static ALT: LazyLock<Regex> = LazyLock::new(|| must_compile(Regex::new("ab|a")));
            &ALT
        }
    }

    pub(super) struct AsciiDigitsOnly;

    impl RegexPattern for AsciiDigitsOnly {
        fn regex() -> &'static Regex {
            static ASCII_DIGITS: LazyLock<Regex> =
                LazyLock::new(|| must_compile(RegexBuilder::new(r"\d+").unicode(false).build()));
            &ASCII_DIGITS
        }
    }

    pub(super) struct CaseInsensitiveNegatedA;

    impl RegexPattern for CaseInsensitiveNegatedA {
        fn regex() -> &'static Regex {
            static NEG_A: LazyLock<Regex> = LazyLock::new(|| {
                must_compile(RegexBuilder::new("[^a]+").case_insensitive(true).build())
            });
            &NEG_A
        }
    }

    pub(super) struct CrlfDotPlus;

    impl RegexPattern for CrlfDotPlus {
        fn regex() -> &'static Regex {
            static CRLF: LazyLock<Regex> =
                LazyLock::new(|| must_compile(RegexBuilder::new(".+").crlf(true).build()));
            &CRLF
        }
    }

    pub(super) struct CaseInsensitiveAnchoredAlt;

    impl RegexPattern for CaseInsensitiveAnchoredAlt {
        fn regex() -> &'static Regex {
            static CI_ALT: LazyLock<Regex> = LazyLock::new(|| {
                must_compile(RegexBuilder::new(r"\A(?:a|ab)\z").case_insensitive(true).build())
            });
            &CI_ALT
        }
    }

    pub(super) struct DotAllAnchoredAlt;

    impl RegexPattern for DotAllAnchoredAlt {
        fn regex() -> &'static Regex {
            static DOT_ALL: LazyLock<Regex> = LazyLock::new(|| {
                must_compile(RegexBuilder::new(r"\A(?:a|a.b)\z").dot_matches_new_line(true).build())
            });
            &DOT_ALL
        }
    }

    pub(super) struct IgnoreWhitespaceAnchoredAlt;

    impl RegexPattern for IgnoreWhitespaceAnchoredAlt {
        fn regex() -> &'static Regex {
            static EXT: LazyLock<Regex> = LazyLock::new(|| {
                must_compile(
                    RegexBuilder::new("\\A(?:a | ab # c\n)\\z").ignore_whitespace(true).build(),
                )
            });
            &EXT
        }
    }
}

#[cfg(test)]
mod tests {
    mod digits_only {
        mod regex_pattern {
            mod regex {
                use crate::boundary::pattern::RegexPattern;
                use crate::boundary::pattern::test_support::DigitsOnly;

                #[test]
                fn reuses_compiled_expression() {
                    assert!(core::ptr::eq(DigitsOnly::regex(), DigitsOnly::regex()));
                }
            }
        }
    }
    mod pattern_mismatch {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::pattern::PatternMismatch;

                #[test]
                fn formats_pattern_mismatch_message() {
                    assert_eq!(
                        format!("{PatternMismatch}"),
                        "string does not match required pattern"
                    );
                }
            }
        }
    }

    mod matches_regex {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod str {
                    use crate::boundary::pattern::test_support::{
                        AnchoredPrefixAlt, AsciiDigitsOnly, CaseInsensitiveAnchoredAlt,
                        CaseInsensitiveNegatedA, CrlfDotPlus, DigitsOnly, DotAllAnchoredAlt,
                        IgnoreWhitespaceAnchoredAlt, LongestFirstAlt, UnanchoredPrefixAlt,
                        UnanchoredSku,
                    };
                    use crate::boundary::pattern::{MatchesRegex, PatternMismatch};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_matching_and_rejects_non_matching_strings() {
                        assert!(MatchesRegex::<DigitsOnly>::check("0").is_ok());
                        assert!(MatchesRegex::<DigitsOnly>::check("12345").is_ok());
                        assert_eq!(MatchesRegex::<DigitsOnly>::check(""), Err(PatternMismatch));
                        assert_eq!(
                            MatchesRegex::<DigitsOnly>::check("12a45"),
                            Err(PatternMismatch)
                        );
                        assert_eq!(
                            MatchesRegex::<DigitsOnly>::check("12345\n"),
                            Err(PatternMismatch)
                        );
                    }

                    #[test]
                    fn rejects_partial_substring_matches_for_unanchored_patterns() {
                        assert!(MatchesRegex::<UnanchoredSku>::check("ABC-1234").is_ok());
                        for bad in [
                            "",
                            "xxABC-1234yy",
                            "ABC-12345",
                            "ABC-1234\n",
                            "\nABC-1234",
                            "../ABC-1234/../../etc",
                            "not-a-sku",
                        ] {
                            assert_eq!(
                                MatchesRegex::<UnanchoredSku>::check(bad),
                                Err(PatternMismatch),
                                "expected rejection for {bad:?}"
                            );
                        }
                    }

                    #[test]
                    fn fails_closed_on_unanchored_prefix_alt_and_accepts_anchored_or_ordered() {
                        assert!(MatchesRegex::<UnanchoredPrefixAlt>::check("a").is_ok());
                        assert_eq!(
                            MatchesRegex::<UnanchoredPrefixAlt>::check("ab"),
                            Err(PatternMismatch)
                        );
                        assert_eq!(
                            MatchesRegex::<UnanchoredPrefixAlt>::check(""),
                            Err(PatternMismatch)
                        );

                        for ok in ["a", "ab"] {
                            assert!(MatchesRegex::<AnchoredPrefixAlt>::check(ok).is_ok());
                            assert!(MatchesRegex::<LongestFirstAlt>::check(ok).is_ok());
                        }
                        for bad in ["", "abc", "bab"] {
                            assert_eq!(
                                MatchesRegex::<AnchoredPrefixAlt>::check(bad),
                                Err(PatternMismatch)
                            );
                            assert_eq!(
                                MatchesRegex::<LongestFirstAlt>::check(bad),
                                Err(PatternMismatch)
                            );
                        }
                    }

                    #[test]
                    fn preserves_all_regex_builder_flags_without_recompilation() {
                        assert!(MatchesRegex::<AsciiDigitsOnly>::check("123").is_ok());
                        assert_eq!(
                            MatchesRegex::<AsciiDigitsOnly>::check("1\u{0663}"),
                            Err(PatternMismatch)
                        );
                        assert_eq!(
                            MatchesRegex::<AsciiDigitsOnly>::check("1\u{0660}"),
                            Err(PatternMismatch)
                        );

                        assert!(MatchesRegex::<CaseInsensitiveNegatedA>::check("bc").is_ok());
                        assert!(MatchesRegex::<CaseInsensitiveNegatedA>::check("é").is_ok());
                        assert_eq!(
                            MatchesRegex::<CaseInsensitiveNegatedA>::check("bA"),
                            Err(PatternMismatch)
                        );
                        assert_eq!(
                            MatchesRegex::<CaseInsensitiveNegatedA>::check("éa"),
                            Err(PatternMismatch)
                        );

                        assert!(MatchesRegex::<CrlfDotPlus>::check("ab").is_ok());
                        assert_eq!(
                            MatchesRegex::<CrlfDotPlus>::check("a\rb"),
                            Err(PatternMismatch)
                        );

                        assert!(MatchesRegex::<CaseInsensitiveAnchoredAlt>::check("A").is_ok());
                        assert!(MatchesRegex::<CaseInsensitiveAnchoredAlt>::check("AB").is_ok());
                        assert_eq!(
                            MatchesRegex::<CaseInsensitiveAnchoredAlt>::check("ABC"),
                            Err(PatternMismatch)
                        );

                        assert!(MatchesRegex::<DotAllAnchoredAlt>::check("a").is_ok());
                        assert!(MatchesRegex::<DotAllAnchoredAlt>::check("a\nb").is_ok());
                        assert_eq!(
                            MatchesRegex::<DotAllAnchoredAlt>::check("a\nbc"),
                            Err(PatternMismatch)
                        );

                        assert!(MatchesRegex::<IgnoreWhitespaceAnchoredAlt>::check("a").is_ok());
                        assert!(MatchesRegex::<IgnoreWhitespaceAnchoredAlt>::check("ab").is_ok());
                        assert_eq!(
                            MatchesRegex::<IgnoreWhitespaceAnchoredAlt>::check("abc"),
                            Err(PatternMismatch)
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    mod pattern_mismatch {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::pattern::PatternMismatch;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_formats_canonical_message(_seed in any::<u8>()) {
                        prop_assert_eq!(
                            format!("{PatternMismatch}"),
                            "string does not match required pattern"
                        );
                    }
                }
            }
        }
    }

    mod matches_regex {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod str {
                    use alloc::format;

                    use proptest::prelude::*;

                    use crate::boundary::pattern::test_support::{DigitsOnly, UnanchoredSku};
                    use crate::boundary::pattern::{MatchesRegex, PatternMismatch};
                    use crate::kernel::Predicate;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_digit_strings_and_rejects_non_digit_strings(
                            digits in any::<
                                crate::kernel::Refined<
                                    alloc::string::String,
                                    crate::primitive::StrRule<
                                        crate::composition::And<
                                            crate::primitive::LenChars<1, 12>,
                                            crate::primitive::EachChar<crate::primitive::AsciiDigit>,
                                        >,
                                    >,
                                >,
                            >(),
                            non_digit in proptest::string::string_regex("[a-zA-Z_-]{1,6}")
                                .expect("valid suffix pattern"),
                        ) {
                            let digits = digits.into_inner();
                            prop_assert!(MatchesRegex::<DigitsOnly>::check(&digits).is_ok());
                            let mixed = format!("{digits}{non_digit}");
                            prop_assert_eq!(
                                MatchesRegex::<DigitsOnly>::check(&mixed),
                                Err(PatternMismatch)
                            );
                        }

                        #[test]
                        fn rejects_any_non_empty_prefix_or_suffix_around_unanchored_sku(
                            prefix in proptest::string::string_regex("[a-z0-9/._\\n]{1,4}")
                                .expect("valid prefix pattern"),
                            letters in proptest::string::string_regex("[A-Z]{3}")
                                .expect("valid sku letters"),
                            digits in proptest::string::string_regex("[0-9]{4}")
                                .expect("valid sku digits"),
                            suffix in proptest::string::string_regex("[a-z0-9/._\\n]{1,4}")
                                .expect("valid suffix pattern"),
                        ) {
                            let sku = format!("{letters}-{digits}");
                            prop_assert!(MatchesRegex::<UnanchoredSku>::check(&sku).is_ok());
                            for wrapped in [
                                format!("{prefix}{sku}"),
                                format!("{sku}{suffix}"),
                                format!("{prefix}{sku}{suffix}"),
                            ] {
                                prop_assert_eq!(
                                    MatchesRegex::<UnanchoredSku>::check(&wrapped),
                                    Err(PatternMismatch)
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
