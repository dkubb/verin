//! RFC 9562 versioned `uuid::Uuid` ingress predicates (`UuidVersion<V>`)
//! enforcing both the RFC 4122 / RFC 9562 variant (`10xx`) and exact version
//! nibble (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).

use core::error::Error;
use core::fmt::{self, Display, Formatter};

pub use uuid::Uuid;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Refined, Value, force_gate};

impl crate::kernel::ValueSeal for Uuid {}
impl Value for Uuid {
    const __VERIN_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_RAW_CARRIER;
    const __VERIN_JSON_UNIQUE: bool = true;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = true;
    const __VERIN_JSON_KEY_UNIQUE: bool = true;
}

/// Exact byte length of a canonical hyphenated RFC 9562 UUID string
/// (`xxxxxxxx-xxxx-Vxxx-[89ab]xxx-xxxxxxxxxxxx`).
pub const UUID_STR_LEN: usize = 36;

/// Compile-time witness proving `V` is a valid RFC 9562 UUID version
/// (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct UuidVersionGate<const V: u8>;

impl<const V: u8> Sealed for UuidVersionGate<V> {}

impl<const V: u8> Gate for UuidVersionGate<V> {
    const VALID: () = {
        assert!(
            matches!(V, 1 | 3 | 4 | 5 | 6 | 7 | 8),
            "verin: UuidVersion<V> requires an RFC 9562 version (1, 3, 4, 5, 6, 7, or 8)"
        );
    };
}

/// Error returned when parsing or validating a [`UuidVersion<V>`].
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UuidVersionError {
    /// Input string was not a canonical 36-byte hyphenated UUID.
    InvalidFormat,
    /// UUID variant bits were not RFC 4122 / RFC 9562 (`10xx`).
    InvalidVariant,
    /// UUID version nibble did not match the required RFC 9562 version.
    WrongVersion {
        /// Required RFC 9562 version (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).
        expected: u8,
        /// Observed 4-bit version nibble (`0..=15`).
        actual: u8,
    },
}

/// Pure `const fn` byte-level validator for RFC 9562 variant (`10xx` in octet 8)
/// and version nibble `V` (high nibble of octet 6).
///
/// Automatically rejects `Uuid::nil()` (all zeroes) and `Uuid::max()` (all `0xff`).
///
/// # Errors
///
/// Returns [`UuidVersionError::InvalidVariant`] or [`UuidVersionError::WrongVersion`].
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
pub const fn check_uuid_version_bytes<const V: u8>(
    bytes: &[u8; 16],
) -> Result<(), UuidVersionError> {
    force_gate::<UuidVersionGate<V>>();
    if (bytes[8] & 0b1100_0000) != 0b1000_0000 {
        return Err(UuidVersionError::InvalidVariant);
    }
    let actual = bytes[6] >> 4;
    if actual != V {
        return Err(UuidVersionError::WrongVersion { expected: V, actual });
    }
    Ok(())
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
#[allow(missing_docs)]
mod verus_uuid {
    use vstd::prelude::*;

    use crate::kernel::force_gate;

    verus! {
        /// Compile-time witness proving `V` is a valid RFC 9562 UUID version
        /// (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).
        pub struct UuidVersionGate<const V: u8>;

        /// Error returned when parsing or validating a [`super::UuidVersion<V>`].
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum UuidVersionError {
            /// Input string was not a canonical 36-byte hyphenated UUID.
            InvalidFormat,
            /// UUID variant bits were not RFC 4122 / RFC 9562 (`10xx`).
            InvalidVariant,
            /// UUID version nibble did not match the required RFC 9562 version.
            WrongVersion {
                /// Required RFC 9562 version (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).
                expected: u8,
                /// Observed 4-bit version nibble (`0..=15`).
                actual: u8,
            },
        }

        /// Mathematical specification of the RFC 4122 / RFC 9562 variant (`10xx` in octet 8).
        pub open spec fn spec_uuid_is_rfc9562_variant(b8: u8) -> bool {
            (b8 & 0b1100_0000u8) == 0b1000_0000u8
        }

        /// Mathematical specification of the RFC 9562 4-bit version nibble (high nibble of octet 6).
        pub open spec fn spec_uuid_version_nibble(b6: u8) -> u8 {
            b6 >> 4u8
        }

        /// Proof (`by(bit_vector)`) that the RFC 9562 variant mask characterizes
        /// `0x80..=0xBF` exactly, excluding both `0x00` (nil) and `0xFF` (max).
        pub proof fn lemma_uuid_rfc9562_variant_range(b8: u8)
            ensures
                spec_uuid_is_rfc9562_variant(b8) <==> (0x80u8 <= b8 && b8 <= 0xBFu8),
                spec_uuid_is_rfc9562_variant(b8) ==> (b8 != 0x00u8 && b8 != 0xFFu8),
        {
            assert(((b8 & 0b1100_0000u8) == 0b1000_0000u8) <==> (0x80u8 <= b8 && b8 <= 0xBFu8))
                by (bit_vector);
        }

        /// Pure Verus-verified `const fn` byte-level validator for RFC 9562 variant
        /// (`10xx` in octet 8) and version nibble `V` (high nibble of octet 6).
        ///
        /// Automatically proves exclusion of `Uuid::nil()` (`0x00`) and `Uuid::max()` (`0xFF`).
        #[inline]
        pub const fn check_uuid_version_bytes<const V: u8>(
            bytes: &[u8; 16],
        ) -> (out: Result<(), UuidVersionError>)
            ensures
                out matches Ok(()) <==> (
                    spec_uuid_is_rfc9562_variant(bytes[8])
                    && spec_uuid_version_nibble(bytes[6]) == V
                ),
                out matches Ok(()) ==> (
                    0x80u8 <= bytes[8] && bytes[8] <= 0xBFu8
                    && bytes[8] != 0x00u8
                    && bytes[8] != 0xFFu8
                    && (bytes[6] >> 4u8) == V
                ),
                out matches Err(UuidVersionError::InvalidVariant)
                    <==> !spec_uuid_is_rfc9562_variant(bytes[8]),
                out matches Err(UuidVersionError::WrongVersion { expected, actual }) ==> (
                    spec_uuid_is_rfc9562_variant(bytes[8])
                    && expected == V
                    && actual == spec_uuid_version_nibble(bytes[6])
                    && actual != V
                ),
                (spec_uuid_is_rfc9562_variant(bytes[8]) && spec_uuid_version_nibble(bytes[6]) != V)
                    ==> out == Err(UuidVersionError::WrongVersion {
                        expected: V,
                        actual: spec_uuid_version_nibble(bytes[6]),
                    }),
                !(out matches Err(UuidVersionError::InvalidFormat)),
        {
            force_gate::<UuidVersionGate<V>>();
            proof {
                lemma_uuid_rfc9562_variant_range(bytes[8]);
            }
            if (bytes[8] & 0b1100_0000) != 0b1000_0000 {
                return Err(UuidVersionError::InvalidVariant);
            }
            let actual = bytes[6] >> 4;
            if actual != V {
                return Err(UuidVersionError::WrongVersion { expected: V, actual });
            }
            Ok(())
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use verus_uuid::{
    UuidVersionError, UuidVersionGate, check_uuid_version_bytes, lemma_uuid_rfc9562_variant_range,
    spec_uuid_is_rfc9562_variant, spec_uuid_version_nibble,
};

impl Display for UuidVersionError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat => f.write_str("input is not a canonical 36-byte hyphenated UUID"),
            Self::InvalidVariant => f.write_str("UUID variant must be RFC 4122 / RFC 9562"),
            Self::WrongVersion { expected, actual } => {
                write!(f, "expected UUID version {expected}, found version {actual}")
            }
        }
    }
}

impl Error for UuidVersionError {}

/// Predicate enforcing an RFC 4122 / RFC 9562 UUID of exact version `V`
/// (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).
pub struct UuidVersion<const V: u8>;

impl<const V: u8> Predicate<Uuid> for UuidVersion<V> {
    type Error = UuidVersionError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &Uuid) -> Result<(), Self::Error> {
        check_uuid_version_bytes::<V>(value.as_bytes())
    }
}

/// Parse and validate a raw `&str` as a canonical 36-byte hyphenated RFC 9562
/// UUID of version `V`.
///
/// Rejects non-hyphenated, braced, URN, and oversized inputs before invoking
/// `Uuid::try_parse`, guaranteeing 1-to-1 parity with JSON Schema `"format": "uuid"`
/// and 36-byte pre-allocation `serde` caps.
///
/// # Errors
///
/// Returns [`UuidVersionError`] when `raw` is not a canonical 36-byte hyphenated
/// UUID or violates the RFC 4122 / RFC 9562 variant or version `V` constraint.
#[inline]
pub fn parse_uuid_version<const V: u8>(
    raw: &str,
) -> Result<Refined<Uuid, UuidVersion<V>>, UuidVersionError> {
    force_gate::<UuidVersionGate<V>>();
    let bytes: &[u8; UUID_STR_LEN] =
        raw.as_bytes().try_into().map_err(|_| UuidVersionError::InvalidFormat)?;
    if bytes[8] != b'-' || bytes[13] != b'-' || bytes[18] != b'-' || bytes[23] != b'-' {
        return Err(UuidVersionError::InvalidFormat);
    }
    let parsed = Uuid::try_parse(raw).map_err(|_| UuidVersionError::InvalidFormat)?;
    Refined::<Uuid, UuidVersion<V>>::try_new(parsed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod uuid_version_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::uuid::UuidVersionError;

                #[test]
                fn formats_all_three_error_variants() {
                    assert_eq!(
                        format!("{}", UuidVersionError::InvalidFormat),
                        "input is not a canonical 36-byte hyphenated UUID"
                    );
                    assert_eq!(
                        format!("{}", UuidVersionError::InvalidVariant),
                        "UUID variant must be RFC 4122 / RFC 9562"
                    );
                    assert_eq!(
                        format!("{}", UuidVersionError::WrongVersion { expected: 7, actual: 4 }),
                        "expected UUID version 7, found version 4"
                    );
                }
            }
        }
    }

    mod check_uuid_version_bytes {
        use crate::boundary::uuid::{UuidVersionError, check_uuid_version_bytes};

        fn stamp(mut bytes: [u8; 16], version: u8) -> [u8; 16] {
            bytes[6] = (bytes[6] & 0x0f) | (version << 4);
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            bytes
        }

        #[test]
        fn validates_all_seven_rfc9562_versions_and_rejects_nil_max_variant_and_mismatch() {
            let base = [0x12_u8; 16];
            assert!(check_uuid_version_bytes::<1>(&stamp(base, 1)).is_ok());
            assert!(check_uuid_version_bytes::<3>(&stamp(base, 3)).is_ok());
            assert!(check_uuid_version_bytes::<4>(&stamp(base, 4)).is_ok());
            assert!(check_uuid_version_bytes::<5>(&stamp(base, 5)).is_ok());
            assert!(check_uuid_version_bytes::<6>(&stamp(base, 6)).is_ok());
            assert!(check_uuid_version_bytes::<7>(&stamp(base, 7)).is_ok());
            assert!(check_uuid_version_bytes::<8>(&stamp(base, 8)).is_ok());

            assert_eq!(
                check_uuid_version_bytes::<4>(&[0_u8; 16]),
                Err(UuidVersionError::InvalidVariant)
            );
            assert_eq!(
                check_uuid_version_bytes::<7>(&[0xff_u8; 16]),
                Err(UuidVersionError::InvalidVariant)
            );
            let mut bad_variant = stamp(base, 4);
            bad_variant[8] = 0xc0;
            assert_eq!(
                check_uuid_version_bytes::<4>(&bad_variant),
                Err(UuidVersionError::InvalidVariant)
            );
            assert_eq!(
                check_uuid_version_bytes::<7>(&stamp(base, 4)),
                Err(UuidVersionError::WrongVersion { expected: 7, actual: 4 })
            );
        }
    }

    mod uuid_version {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod uuid {
                    use uuid::Uuid;

                    use crate::boundary::uuid::{UuidVersion, UuidVersionError};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_matching_version_and_rejects_nil_max_and_wrong_version() {
                        let v4 = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000").unwrap();
                        let v7 = Uuid::parse_str("018f6b18-9c44-7e3a-8b11-123456789abc").unwrap();

                        assert!(UuidVersion::<4>::check(&v4).is_ok());
                        assert!(UuidVersion::<7>::check(&v7).is_ok());
                        assert_eq!(
                            UuidVersion::<7>::check(&v4),
                            Err(UuidVersionError::WrongVersion { expected: 7, actual: 4 })
                        );
                        assert_eq!(
                            UuidVersion::<4>::check(&Uuid::nil()),
                            Err(UuidVersionError::InvalidVariant)
                        );
                        assert_eq!(
                            UuidVersion::<7>::check(&Uuid::max()),
                            Err(UuidVersionError::InvalidVariant)
                        );
                    }
                }
            }
        }
    }

    mod parse_uuid_version {
        use crate::boundary::uuid::{UuidVersionError, parse_uuid_version};

        #[test]
        fn parses_canonical_hyphenated_uuids_and_rejects_non_canonical_or_wrong_version() {
            let v4 = parse_uuid_version::<4>("550e8400-e29b-41d4-a716-446655440000").unwrap();
            assert_eq!(v4.as_inner().get_version_num(), 4);

            let v7_upper = parse_uuid_version::<7>("018F6B18-9C44-7E3A-8B11-123456789ABC").unwrap();
            assert_eq!(v7_upper.as_inner().get_version_num(), 7);

            for malformed in [
                "",
                "550e8400e29b41d4a716446655440000",
                "{550e8400-e29b-41d4-a716-446655440000}",
                "urn:uuid:550e8400-e29b-41d4-a716-446655440000",
                "550e8400Xe29b-41d4-a716-446655440000",
                "550e8400-e29bX41d4-a716-446655440000",
                "550e8400-e29b-41d4Xa716-446655440000",
                "550e8400-e29b-41d4-a716X446655440000",
                "550e8400-e29b-41d4-a716-44665544000g",
            ] {
                assert_eq!(
                    parse_uuid_version::<4>(malformed),
                    Err(UuidVersionError::InvalidFormat),
                    "expected InvalidFormat for {malformed:?}"
                );
            }

            assert_eq!(
                parse_uuid_version::<4>("00000000-0000-0000-0000-000000000000"),
                Err(UuidVersionError::InvalidVariant)
            );
            assert_eq!(
                parse_uuid_version::<7>("550e8400-e29b-41d4-a716-446655440000"),
                Err(UuidVersionError::WrongVersion { expected: 7, actual: 4 })
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod uuid_version_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;
                use proptest::prelude::*;

                use crate::boundary::uuid::UuidVersionError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_all_error_variants(expected in 1_u8..=8, actual in 0_u8..=15) {
                        let fmt_msg = format!("{}", UuidVersionError::InvalidFormat);
                        let var_msg = format!("{}", UuidVersionError::InvalidVariant);
                        prop_assert!(fmt_msg.contains("36-byte"));
                        prop_assert!(var_msg.contains("RFC 9562"));
                        let msg = format!("{}", UuidVersionError::WrongVersion { expected, actual });
                        prop_assert_eq!(msg, format!("expected UUID version {expected}, found version {actual}"));
                    }
                }
            }
        }
    }

    mod check_uuid_version_bytes {
        use proptest::prelude::*;
        use uuid::{Uuid, Variant};

        use crate::boundary::uuid::{UuidVersionError, check_uuid_version_bytes};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_uuid_crate_variant_and_version_on_all_bytes(bytes in any::<[u8; 16]>()) {
                let u = Uuid::from_bytes(bytes);
                let res = check_uuid_version_bytes::<4>(&bytes);
                let expected_ok = u.get_variant() == Variant::RFC4122 && u.get_version_num() == 4;
                prop_assert_eq!(res.is_ok(), expected_ok);

                let mut valid = bytes;
                valid[6] = (valid[6] & 0x0f) | (4 << 4);
                valid[8] = (valid[8] & 0x3f) | 0x80;
                prop_assert!(check_uuid_version_bytes::<4>(&valid).is_ok());

                let mut wrong_ver = valid;
                wrong_ver[6] = (wrong_ver[6] & 0x0f) | (7 << 4);
                prop_assert_eq!(
                    check_uuid_version_bytes::<4>(&wrong_ver),
                    Err(UuidVersionError::WrongVersion { expected: 4, actual: 7 })
                );

                let mut wrong_var = valid;
                wrong_var[8] &= 0x3f;
                prop_assert_eq!(
                    check_uuid_version_bytes::<4>(&wrong_var),
                    Err(UuidVersionError::InvalidVariant)
                );
            }
        }
    }

    mod uuid_version {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod uuid {
                    use proptest::prelude::*;
                    use uuid::{Uuid, Variant};

                    use crate::boundary::uuid::{UuidVersion, UuidVersionError};
                    use crate::kernel::Predicate;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 64,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_variant_and_version_bits(mut bytes in any::<[u8; 16]>()) {
                            let raw = Uuid::from_bytes(bytes);
                            let expected_ok = raw.get_variant() == Variant::RFC4122
                                && raw.get_version_num() == 7;
                            prop_assert_eq!(UuidVersion::<7>::check(&raw).is_ok(), expected_ok);

                            bytes[6] = (bytes[6] & 0x0f) | (7 << 4);
                            bytes[8] = (bytes[8] & 0x3f) | 0x80;
                            let v7 = Uuid::from_bytes(bytes);
                            prop_assert!(UuidVersion::<7>::check(&v7).is_ok());
                            prop_assert_eq!(
                                UuidVersion::<4>::check(&v7),
                                Err(UuidVersionError::WrongVersion { expected: 4, actual: 7 })
                            );
                        }
                    }
                }
            }
        }
    }

    mod parse_uuid_version {
        use alloc::format;
        use proptest::prelude::*;
        use uuid::Uuid;

        use crate::boundary::uuid::{UuidVersionError, parse_uuid_version};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn roundtrips_canonical_and_rejects_broken_hyphens_and_non_hex(
                mut bytes in any::<[u8; 16]>(),
            ) {
                bytes[6] = (bytes[6] & 0x0f) | (7 << 4);
                bytes[8] = (bytes[8] & 0x3f) | 0x80;
                let u = Uuid::from_bytes(bytes);
                let canon = format!("{u}");
                let parsed = parse_uuid_version::<7>(&canon).unwrap();
                prop_assert_eq!(*parsed.as_inner(), u);

                prop_assert_eq!(
                    parse_uuid_version::<7>(&canon[..35]),
                    Err(UuidVersionError::InvalidFormat)
                );
                for pos in [8_usize, 13, 18, 23] {
                    let mut broken = canon.clone().into_bytes();
                    broken[pos] = b'_';
                    let broken_s = alloc::string::String::from_utf8(broken).unwrap();
                    prop_assert_eq!(
                        parse_uuid_version::<7>(&broken_s),
                        Err(UuidVersionError::InvalidFormat)
                    );
                }
                let mut bad_hex = canon.into_bytes();
                bad_hex[0] = b'z';
                let bad_hex_s = alloc::string::String::from_utf8(bad_hex).unwrap();
                prop_assert_eq!(
                    parse_uuid_version::<7>(&bad_hex_s),
                    Err(UuidVersionError::InvalidFormat)
                );
            }
        }
    }
}
