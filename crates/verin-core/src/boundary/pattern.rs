//! Quarantined `regex` predicate adapter (`MatchesRegex`).

use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::marker::PhantomData;

use regex::Regex;

use crate::kernel::Predicate;

/// User-supplied compiled regular expression provider for [`MatchesRegex`].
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

/// Predicate requiring a `&str` to match `P::regex()`.
pub struct MatchesRegex<P>(PhantomData<fn() -> P>);

impl<P: RegexPattern> Predicate<str> for MatchesRegex<P> {
    type Error = PatternMismatch;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if P::regex().is_match(value) { Ok(()) } else { Err(PatternMismatch) }
    }
}

#[cfg(test)]
mod test_support {
    extern crate std;

    use std::sync::LazyLock;

    use regex::Regex;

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
                    use crate::boundary::pattern::test_support::DigitsOnly;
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

                    use crate::boundary::pattern::test_support::DigitsOnly;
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
                    }
                }
            }
        }
    }
}
