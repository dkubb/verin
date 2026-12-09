//! Formally verified byte-slice equality helper.

/// Compare two byte slices for exact equality.
///
/// Under `cargo-verus` (with the `verus` feature enabled), this function is
/// Z3-verified to satisfy `out == (lhs@ == rhs@)` with zero TCB assumptions,
/// allowing downstream `#[verin::model]` invariants to compare `&[u8]` or
/// `Vec<u8>` fields without manual loops or `clippy::restriction` escapes.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
#[must_use]
pub fn bytes_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    lhs == rhs
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

#[cfg(all(feature = "verus", verus_keep_ghost))]
verus! {
    /// Compare two byte slices for exact equality, formally verified to
    /// satisfy `out == (lhs@ == rhs@)`.
    #[inline]
    #[must_use]
    pub fn bytes_eq(lhs: &[u8], rhs: &[u8]) -> (out: bool)
        ensures
            out == (lhs@ == rhs@),
    {
        if lhs.len() != rhs.len() {
            return false;
        }
        let len = lhs.len();
        let mut i: usize = 0;
        while i < len
            invariant
                len == lhs.len(),
                len == rhs.len(),
                i <= len,
                forall|j: int| 0 <= j < i ==> #[trigger] lhs@[j] == rhs@[j],
            decreases len - i,
        {
            if lhs[i] != rhs[i] {
                return false;
            }
            i += 1;
        }
        proof {
            assert(lhs@ =~= rhs@);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    mod bytes_eq {
        use super::super::bytes_eq;

        #[test]
        fn equal_empty_and_nonempty_slices_return_true() {
            assert!(bytes_eq(b"", b""));
            assert!(bytes_eq(b"verin", b"verin"));
        }

        #[test]
        fn different_lengths_return_false() {
            assert!(!bytes_eq(b"ab", b"abc"));
            assert!(!bytes_eq(b"abc", b"ab"));
        }

        #[test]
        fn same_length_different_bytes_return_false() {
            assert!(!bytes_eq(b"abc", b"abd"));
            assert!(!bytes_eq(b"xbc", b"abc"));
        }
    }
}

#[cfg(test)]
mod proptests {
    mod bytes_eq {
        use super::super::bytes_eq;

        #[test]
        fn equivalence_relation_and_length_sensitivity() {
            let samples: &[&[u8]] = &[b"", b"\x00", b"\xff", b"a", b"ab", b"ac", b"abc"];
            for &lhs in samples {
                assert!(bytes_eq(lhs, lhs));
                for &rhs in samples {
                    let expected = lhs == rhs;
                    assert_eq!(bytes_eq(lhs, rhs), expected);
                    assert_eq!(bytes_eq(rhs, lhs), expected);
                }
            }
        }

        proptest::proptest! {
            #![proptest_config(proptest::test_runner::Config {
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]
            #[test]
            fn agrees_with_slice_equality(
                lhs in proptest::prelude::any::<alloc::vec::Vec<u8>>(),
                rhs in proptest::prelude::any::<alloc::vec::Vec<u8>>(),
            ) {
                proptest::prop_assert_eq!(bytes_eq(&lhs, &rhs), lhs == rhs);
                proptest::prop_assert!(bytes_eq(&lhs, &lhs));
            }
        }
    }
}
