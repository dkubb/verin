//! Built-in ingress string normalizers (`Trim`, `ToAsciiUppercase`,
//! `ToAsciiLowercase`).
//!
//! Normalizers implement [`Normalize`] and intentionally do **not** implement
//! [`crate::Predicate`], keeping ingress canonicalization strictly separated
//! from pure carried invariants.

use alloc::string::String;

use crate::kernel::Normalize;

/// Strip leading and trailing Unicode whitespace (`str::trim`).
pub struct Trim;

impl Normalize<String> for Trim {
    #[inline]
    fn normalize(raw: String) -> String {
        let trimmed = raw.trim();
        if trimmed.len() == raw.len() { raw } else { String::from(trimmed) }
    }
}

/// Convert ASCII letters to uppercase (`str::make_ascii_uppercase`).
pub struct ToAsciiUppercase;

impl Normalize<String> for ToAsciiUppercase {
    #[inline]
    fn normalize(mut raw: String) -> String {
        raw.make_ascii_uppercase();
        raw
    }
}

/// Convert ASCII letters to lowercase (`str::make_ascii_lowercase`).
pub struct ToAsciiLowercase;

impl Normalize<String> for ToAsciiLowercase {
    #[inline]
    fn normalize(mut raw: String) -> String {
        raw.make_ascii_lowercase();
        raw
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::string::String;

    use super::*;

    mod to_ascii_lowercase {
        mod normalize {
            mod string {
                use super::super::super::{Normalize, String, ToAsciiLowercase};

                #[test]
                fn lowercases_ascii_and_preserves_other_chars() {
                    assert_eq!(ToAsciiLowercase::normalize(String::new()), "");
                    assert_eq!(ToAsciiLowercase::normalize(String::from("AbC-123_É")), "abc-123_É");
                }
            }
        }
    }

    mod to_ascii_uppercase {
        mod normalize {
            mod string {
                use super::super::super::{Normalize, String, ToAsciiUppercase};

                #[test]
                fn uppercases_ascii_and_preserves_other_chars() {
                    assert_eq!(ToAsciiUppercase::normalize(String::new()), "");
                    assert_eq!(ToAsciiUppercase::normalize(String::from("aBc-123_é")), "ABC-123_é");
                }
            }
        }
    }

    mod trim {
        mod normalize {
            mod string {
                use super::super::super::{Normalize, String, Trim};

                #[test]
                fn handles_already_trimmed_and_padded_strings() {
                    assert_eq!(Trim::normalize(String::new()), "");
                    assert_eq!(Trim::normalize(String::from("clean")), "clean");
                    assert_eq!(Trim::normalize(String::from("  \t hello \n ")), "hello");
                    assert_eq!(Trim::normalize(String::from("   ")), "");
                }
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

    mod to_ascii_lowercase {
        mod normalize {
            mod string {
                use proptest::prelude::*;

                use super::super::super::{Normalize, ToAsciiLowercase};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_str_to_ascii_lowercase_and_is_idempotent(raw in ".*") {
                        let expected = raw.to_ascii_lowercase();
                        let once = ToAsciiLowercase::normalize(raw);
                        prop_assert_eq!(&once, &expected);
                        prop_assert_eq!(ToAsciiLowercase::normalize(once.clone()), once);
                    }
                }
            }
        }
    }

    mod to_ascii_uppercase {
        mod normalize {
            mod string {
                use proptest::prelude::*;

                use super::super::super::{Normalize, ToAsciiUppercase};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_str_to_ascii_uppercase_and_is_idempotent(raw in ".*") {
                        let expected = raw.to_ascii_uppercase();
                        let once = ToAsciiUppercase::normalize(raw);
                        prop_assert_eq!(&once, &expected);
                        prop_assert_eq!(ToAsciiUppercase::normalize(once.clone()), once);
                    }
                }
            }
        }
    }

    mod trim {
        mod normalize {
            mod string {
                use proptest::prelude::*;

                use super::super::super::{Normalize, String, Trim, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_str_trim_on_both_fast_and_trimming_paths(raw in ".*") {
                        let expected = String::from(raw.trim());
                        let trimmed = Trim::normalize(raw);
                        prop_assert_eq!(&trimmed, &expected);
                        // Fast path (already trimmed -> trimmed.len() == raw.len()):
                        prop_assert_eq!(Trim::normalize(trimmed.clone()), trimmed.clone());
                        // Slow path (padded with whitespace -> trimmed.len() != raw.len()):
                        let padded = format!(" \t{trimmed}\n ");
                        prop_assert_eq!(Trim::normalize(padded), trimmed);
                    }
                }
            }
        }
    }
}
