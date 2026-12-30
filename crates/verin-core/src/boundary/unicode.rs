//! Quarantined Unicode NFC normalizer and predicate adapter.

use alloc::string::String;
use core::error::Error;
use core::fmt::{self, Display, Formatter};

use unicode_normalization::UnicodeNormalization;

use crate::composition::IdempotentChain;
use crate::kernel::{Normalize, Predicate};
use crate::primitive::{Trim, TrimAscii};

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

// Unicode NFC canonical normalization preserves leading/trailing whitespace
// boundaries (every whitespace scalar has canonical combining class 0 and never
// participates in canonical composition), whereas NFC + ASCII case-folding is
// intentionally omitted because `"H\u{0331}"`, `"i\u{0307}"`, and `"\u{212a}"`
// change on a second pass.
impl IdempotentChain<String, NormalizeNfc> for NormalizeNfc {}
impl IdempotentChain<String, NormalizeNfc> for Trim {}
impl IdempotentChain<String, Trim> for NormalizeNfc {}
impl IdempotentChain<String, NormalizeNfc> for TrimAscii {}
impl IdempotentChain<String, TrimAscii> for NormalizeNfc {}

/// Pure predicate requiring a `&str` to already be in Unicode NFC form.
pub struct IsNfc;

impl Predicate<str> for IsNfc {
    type Error = NotNfcError;
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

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

                #[test]
                fn certified_nfc_trim_chains_are_idempotent_across_all_unicode_scalars() {
                    use crate::composition::Chain;
                    use crate::primitive::{ToAsciiLowercase, ToAsciiUppercase, Trim, TrimAscii};

                    // Fixed witnesses showing why NFC + ASCII case-folding are intentionally excluded
                    // from `IdempotentChain`:
                    let w1 = String::from("H\u{0331}");
                    let p1 = ToAsciiLowercase::normalize(NormalizeNfc::normalize(w1));
                    assert_ne!(
                        ToAsciiLowercase::normalize(NormalizeNfc::normalize(p1.clone())),
                        p1
                    );
                    let w2 = String::from("i\u{0307}");
                    let p2 = ToAsciiUppercase::normalize(NormalizeNfc::normalize(w2));
                    assert_ne!(
                        ToAsciiUppercase::normalize(NormalizeNfc::normalize(p2.clone())),
                        p2
                    );
                    let w3 = String::from("\u{212a}");
                    let p3 = NormalizeNfc::normalize(ToAsciiLowercase::normalize(w3));
                    assert_ne!(
                        NormalizeNfc::normalize(ToAsciiLowercase::normalize(p3.clone())),
                        p3
                    );

                    // Exhaustive scalar check proving NFC never changes leading/trailing
                    // whitespace classification (so `Trim` / `TrimAscii` + `NormalizeNfc` are
                    // idempotent in both orders).
                    let mut buf = String::with_capacity(8);
                    for ch in '\u{0}'..='\u{10FFFF}' {
                        buf.clear();
                        buf.push(ch);
                        buf = NormalizeNfc::normalize(buf);
                        let nfc = &buf;
                        assert_eq!(
                            nfc.chars().next().is_some_and(char::is_whitespace),
                            ch.is_whitespace()
                        );
                        assert_eq!(
                            nfc.chars().next_back().is_some_and(char::is_whitespace),
                            ch.is_whitespace()
                        );
                        assert_eq!(
                            nfc.as_bytes().first().is_some_and(u8::is_ascii_whitespace),
                            ch.is_ascii_whitespace()
                        );
                        assert_eq!(
                            nfc.as_bytes().last().is_some_and(u8::is_ascii_whitespace),
                            ch.is_ascii_whitespace()
                        );
                    }

                    // Spot-check combined whitespace + combining-mark sequences across all 4 chains.
                    for sample in [
                        " e\u{0301} ",
                        "\u{00a0}e\u{0301}\u{00a0}",
                        " \u{0301} ",
                        "\u{2000}H\u{0331}\u{2001}",
                    ] {
                        let a = Chain::<Trim, NormalizeNfc>::normalize(String::from(sample));
                        assert_eq!(Chain::<Trim, NormalizeNfc>::normalize(a.clone()), a);
                        let b = Chain::<NormalizeNfc, Trim>::normalize(String::from(sample));
                        assert_eq!(Chain::<NormalizeNfc, Trim>::normalize(b.clone()), b);
                        let c = Chain::<TrimAscii, NormalizeNfc>::normalize(String::from(sample));
                        assert_eq!(Chain::<TrimAscii, NormalizeNfc>::normalize(c.clone()), c);
                        let d = Chain::<NormalizeNfc, TrimAscii>::normalize(String::from(sample));
                        assert_eq!(Chain::<NormalizeNfc, TrimAscii>::normalize(d.clone()), d);
                    }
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

                    #[test]
                    fn certified_trim_nfc_chains_are_idempotent_for_arbitrary_scalar_pairs(
                        a in any::<char>(),
                        b in any::<char>(),
                    ) {
                        use crate::composition::Chain;
                        use crate::primitive::{Trim, TrimAscii};

                        let mut s = alloc::string::String::with_capacity(8);
                        s.push(a);
                        s.push(b);

                        let r1 = Chain::<Trim, NormalizeNfc>::normalize(s.clone());
                        prop_assert_eq!(Chain::<Trim, NormalizeNfc>::normalize(r1.clone()), r1);
                        let r2 = Chain::<NormalizeNfc, Trim>::normalize(s.clone());
                        prop_assert_eq!(Chain::<NormalizeNfc, Trim>::normalize(r2.clone()), r2);
                        let r3 = Chain::<TrimAscii, NormalizeNfc>::normalize(s.clone());
                        prop_assert_eq!(Chain::<TrimAscii, NormalizeNfc>::normalize(r3.clone()), r3);
                        let r4 = Chain::<NormalizeNfc, TrimAscii>::normalize(s);
                        prop_assert_eq!(Chain::<NormalizeNfc, TrimAscii>::normalize(r4.clone()), r4);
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
