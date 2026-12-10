//! Finite wire vocabulary trait [`ClosedSet`] and bounded diagnostic error
//! [`ClosedSetError`].

use alloc::string::String;
use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};
use core::marker::PhantomData;

use crate::kernel::{Refined, Value};
use crate::primitive::string::{LenChars, StrRule};

/// Maximum Unicode scalar characters retained in [`ClosedSetError::received`].
pub const CLOSED_SET_ERROR_MAX_CHARS: usize = 64;

/// Bounded error returned when parsing an unrecognized [`ClosedSet`] wire string.
///
/// Retains at most [`CLOSED_SET_ERROR_MAX_CHARS`] characters of the rejected
/// input so untrusted payloads cannot inflate error memory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClosedSetError<K> {
    received: Refined<String, StrRule<LenChars<0, CLOSED_SET_ERROR_MAX_CHARS>>>,
    _key: PhantomData<fn() -> K>,
}

impl<K> ClosedSetError<K> {
    /// Create a bounded error retaining at most 64 chars of `raw`.
    #[must_use]
    pub fn new(raw: &str) -> Self {
        Self { received: crate::kernel::refined_truncated_chars(raw), _key: PhantomData }
    }

    /// Borrow the bounded snippet of the rejected wire string.
    #[inline]
    #[must_use]
    pub fn received(&self) -> &str {
        self.received.as_inner().as_str()
    }
}

impl<K> Display for ClosedSetError<K> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "unrecognized closed-set wire value {:?}", self.received.as_inner())
    }
}

impl<K: Debug> Error for ClosedSetError<K> {}

/// Finite, bijective set of unit enum variants backed by canonical wire strings.
pub trait ClosedSet: Sized + Copy + Eq + Debug + Value + 'static {
    /// Total number of variants in the closed set (`>= 1`).
    const COUNT: usize;

    /// Zero-based declaration index in `0..Self::COUNT`.
    fn index(self) -> usize;

    /// Canonical wire string for `self`.
    fn as_str(self) -> &'static str;

    /// All variants in declaration order (`len() == Self::COUNT`).
    fn members() -> &'static [Self];

    /// Parse a canonical wire string into a member of `Self`.
    ///
    /// # Errors
    ///
    /// Returns [`ClosedSetError`] when `raw` does not match any variant's wire string.
    fn parse(raw: &str) -> Result<Self, ClosedSetError<Self>> {
        for &member in Self::members() {
            if member.as_str() == raw {
                return Ok(member);
            }
        }
        Err(ClosedSetError::new(raw))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::format;
    use alloc::string::String;

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DummyKey;

    mod closed_set {
        mod parse {
            use super::super::ClosedSet;
            use crate::kernel::Value;

            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            enum Color {
                Red,
                Blue,
            }

            impl Value for Color {}

            impl ClosedSet for Color {
                const COUNT: usize = 2;

                fn index(self) -> usize {
                    match self {
                        Self::Red => 0,
                        Self::Blue => 1,
                    }
                }

                fn as_str(self) -> &'static str {
                    match self {
                        Self::Red => "red",
                        Self::Blue => "blue",
                    }
                }

                fn members() -> &'static [Self] {
                    &[Self::Red, Self::Blue]
                }
            }

            #[test]
            fn parses_exact_members_and_rejects_unknown_strings() {
                assert_eq!(Color::Red.index(), 0);
                assert_eq!(Color::Blue.index(), 1);
                assert_eq!(Color::parse("red"), Ok(Color::Red));
                assert_eq!(Color::parse("blue"), Ok(Color::Blue));
                assert_eq!(Color::parse("green").unwrap_err().received(), "green");
            }
        }
    }

    mod closed_set_error {
        mod display {
            mod fmt {
                use super::super::super::{ClosedSetError, DummyKey, format};

                #[test]
                fn formats_received_wire_value_with_debug_quotes() {
                    let empty = ClosedSetError::<DummyKey>::new("");
                    assert_eq!(format!("{empty}"), "unrecognized closed-set wire value \"\"");

                    let err = ClosedSetError::<DummyKey>::new("bad_wire");
                    assert_eq!(format!("{err}"), "unrecognized closed-set wire value \"bad_wire\"");
                }
            }
        }

        mod new {
            use super::super::{CLOSED_SET_ERROR_MAX_CHARS, ClosedSetError, DummyKey, String};

            #[test]
            fn retains_short_and_truncates_overlong_inputs() {
                let empty = ClosedSetError::<DummyKey>::new("");
                assert_eq!(empty.received(), "");

                let exact: String = "a".repeat(CLOSED_SET_ERROR_MAX_CHARS);
                let exact_err = ClosedSetError::<DummyKey>::new(&exact);
                assert_eq!(exact_err.received(), exact.as_str());

                let long: String = "é".repeat(CLOSED_SET_ERROR_MAX_CHARS + 10);
                let long_err = ClosedSetError::<DummyKey>::new(&long);
                assert_eq!(long_err.received().chars().count(), CLOSED_SET_ERROR_MAX_CHARS);
            }
        }

        mod received {
            use super::super::{CLOSED_SET_ERROR_MAX_CHARS, ClosedSetError, DummyKey, String};

            #[test]
            fn returns_stored_snippet() {
                let short = ClosedSetError::<DummyKey>::new("alpha");
                assert_eq!(short.received(), "alpha");

                let overlong: String = "z".repeat(CLOSED_SET_ERROR_MAX_CHARS + 5);
                let truncated = ClosedSetError::<DummyKey>::new(&overlong);
                assert_eq!(truncated.received().chars().count(), CLOSED_SET_ERROR_MAX_CHARS);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use alloc::format;
    use alloc::string::String;

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DummyKey;

    mod closed_set {
        mod parse {
            use proptest::prelude::*;

            use super::super::ClosedSet;
            use crate::kernel::Value;

            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            enum Tier {
                Free,
                Pro,
            }

            impl Value for Tier {}

            impl ClosedSet for Tier {
                const COUNT: usize = 2;

                fn index(self) -> usize {
                    match self {
                        Self::Free => 0,
                        Self::Pro => 1,
                    }
                }

                fn as_str(self) -> &'static str {
                    match self {
                        Self::Free => "free",
                        Self::Pro => "pro",
                    }
                }

                fn members() -> &'static [Self] {
                    &[Self::Free, Self::Pro]
                }
            }

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn round_trips_members_and_rejects_other_strings(raw in "[a-z]{0,16}") {
                    for &member in Tier::members() {
                        prop_assert_eq!(Tier::parse(member.as_str()), Ok(member));
                        prop_assert!(member.index() < Tier::COUNT);
                    }
                    let expected = match raw.as_str() {
                        "free" => Some(Tier::Free),
                        "pro" => Some(Tier::Pro),
                        _ => None,
                    };
                    prop_assert_eq!(Tier::parse(&raw).ok(), expected);
                }
            }
        }
    }

    mod closed_set_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{ClosedSetError, DummyKey, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_expected_format_template(raw in ".*") {
                        let err = ClosedSetError::<DummyKey>::new(&raw);
                        let expected =
                            format!("unrecognized closed-set wire value {:?}", err.received());
                        prop_assert_eq!(format!("{err}"), expected);
                    }
                }
            }
        }

        mod new {
            use proptest::prelude::*;

            use super::super::{CLOSED_SET_ERROR_MAX_CHARS, ClosedSetError, DummyKey, String};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn truncates_to_at_most_max_chars(raw in ".{0,100}") {
                    let err = ClosedSetError::<DummyKey>::new(&raw);
                    let expected: String = raw.chars().take(CLOSED_SET_ERROR_MAX_CHARS).collect();
                    prop_assert_eq!(err.received(), expected.as_str());
                    prop_assert!(err.received().chars().count() <= CLOSED_SET_ERROR_MAX_CHARS);

                    let empty = ClosedSetError::<DummyKey>::new("");
                    prop_assert_eq!(empty.received(), "");
                }
            }
        }

        mod received {
            use proptest::prelude::*;

            use super::super::{CLOSED_SET_ERROR_MAX_CHARS, ClosedSetError, DummyKey, String};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn equals_bounded_prefix_of_input(raw in ".{0,100}") {
                    let err = ClosedSetError::<DummyKey>::new(&raw);
                    let expected: String = raw.chars().take(CLOSED_SET_ERROR_MAX_CHARS).collect();
                    prop_assert_eq!(err.received(), expected.as_str());
                }
            }
        }
    }
}
