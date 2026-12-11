//! Quarantined Unicode NFC normalizer and predicate adapter.

use alloc::string::String;
use core::error::Error;
use core::fmt::{self, Display, Formatter};

use unicode_normalization::UnicodeNormalization;

use crate::kernel::{Normalize, Predicate};

/// Error returned when a string is not in Unicode Normalization Form C (NFC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotNfcError;

impl Display for NotNfcError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("string must be in Unicode NFC form")
    }
}

impl Error for NotNfcError {}

/// Ingress normalizer converting a [`String`] to Unicode NFC form.
pub struct NormalizeNfc;

impl Normalize<String> for NormalizeNfc {
    #[inline]
    fn normalize(raw: String) -> String {
        if unicode_normalization::is_nfc(&raw) { raw } else { raw.nfc().collect() }
    }
}

/// Pure predicate requiring a `&str` to already be in Unicode NFC form.
pub struct IsNfc;

impl Predicate<str> for IsNfc {
    type Error = NotNfcError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if unicode_normalization::is_nfc(value) { Ok(()) } else { Err(NotNfcError) }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod not_nfc_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::unicode::NotNfcError;

                #[test]
                fn formats_not_nfc_error_message() {
                    assert_eq!(format!("{NotNfcError}"), "string must be in Unicode NFC form");
                }
            }
        }
    }

    mod normalize_nfc {
        pub(super) mod normalize {
            pub(super) mod string {
                use alloc::string::String;

                use crate::boundary::unicode::NormalizeNfc;
                use crate::kernel::Normalize;

                #[test]
                fn preserves_nfc_fast_path_and_composes_decomposed_input() {
                    let composed = String::from("\u{00e9}");
                    let decomposed = String::from("e\u{0301}");
                    assert_eq!(NormalizeNfc::normalize(composed.clone()), composed);
                    assert_eq!(NormalizeNfc::normalize(decomposed), composed);
                }
            }
        }
    }

    mod is_nfc {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod str {
                    use crate::boundary::unicode::{IsNfc, NotNfcError};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_nfc_and_rejects_decomposed_nfd() {
                        assert!(IsNfc::check("").is_ok());
                        assert!(IsNfc::check("ascii").is_ok());
                        assert!(IsNfc::check("\u{00e9}").is_ok());
                        assert_eq!(IsNfc::check("e\u{0301}"), Err(NotNfcError));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod not_nfc_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::unicode::NotNfcError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_formats_canonical_message(_seed in any::<u8>()) {
                        prop_assert_eq!(
                            format!("{NotNfcError}"),
                            "string must be in Unicode NFC form"
                        );
                    }
                }
            }
        }
    }

    mod normalize_nfc {
        pub(super) mod normalize {
            pub(super) mod string {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::unicode::{IsNfc, NormalizeNfc};
                use crate::composition::And;
                use crate::kernel::{Normalize, Predicate, Refined};
                use crate::primitive::{AsciiAlphanumeric, EachChar, LenChars, StrRule};

                type AlnumPad = Refined<
                    alloc::string::String,
                    StrRule<And<LenChars<0, 8>, EachChar<AsciiAlphanumeric>>>,
                >;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn is_idempotent_and_handles_both_nfc_and_nfd_inputs(
                        prefix in any::<AlnumPad>(),
                        suffix in any::<AlnumPad>(),
                    ) {
                        let prefix = prefix.as_inner();
                        let suffix = suffix.as_inner();
                        let already_nfc = format!("{prefix}\u{00e9}{suffix}");
                        let decomposed = format!("{prefix}e\u{0301}{suffix}");

                        let norm_nfc = NormalizeNfc::normalize(already_nfc.clone());
                        let norm_nfd = NormalizeNfc::normalize(decomposed);

                        prop_assert_eq!(&norm_nfc, &already_nfc);
                        prop_assert_eq!(&norm_nfd, &already_nfc);
                        prop_assert!(IsNfc::check(&norm_nfd).is_ok());
                        prop_assert_eq!(NormalizeNfc::normalize(norm_nfd.clone()), norm_nfd);
                    }
                }
            }
        }
    }

    mod is_nfc {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod str {
                    use alloc::format;

                    use proptest::prelude::*;

                    use crate::boundary::unicode::{IsNfc, NotNfcError};
                    use crate::composition::And;
                    use crate::kernel::{Predicate, Refined};
                    use crate::primitive::{AsciiAlphanumeric, EachChar, LenChars, StrRule};

                    type AlnumPad = Refined<
                        alloc::string::String,
                        StrRule<And<LenChars<0, 8>, EachChar<AsciiAlphanumeric>>>,
                    >;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_composed_and_rejects_decomposed_sequences(
                            prefix in any::<AlnumPad>(),
                            suffix in any::<AlnumPad>(),
                        ) {
                            let prefix = prefix.as_inner();
                            let suffix = suffix.as_inner();
                            let composed = format!("{prefix}\u{00e9}{suffix}");
                            let decomposed = format!("{prefix}e\u{0301}{suffix}");
                            prop_assert!(IsNfc::check(&composed).is_ok());
                            prop_assert_eq!(IsNfc::check(&decomposed), Err(NotNfcError));
                        }
                    }
                }
            }
        }
    }
}
