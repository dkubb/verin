//! `verin-core` — `#![no_std]` + `alloc` refinement kernel and verified primitives.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod composition;
pub mod kernel;

pub use composition::{And, Chain, Either, Or};
pub use kernel::{
    AlwaysValidGate, DomainType, Gate, Implies, Normalize, Predicate, Refined, Value, force_gate,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::borrow::Cow;
    use alloc::boxed::Box;
    use alloc::collections::{BTreeMap, BTreeSet};
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::borrow::Borrow;
    use core::cmp::Ordering;
    use core::error::Error;
    use core::fmt::{self, Display, Formatter};
    use core::hash::{Hash, Hasher};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct OddError;

    impl Display for OddError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("value must be even")
        }
    }

    impl Error for OddError {}

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct TooLargeError;

    impl Display for TooLargeError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("value exceeds maximum")
        }
    }

    impl Error for TooLargeError {}

    struct Even;
    impl Predicate<i32> for Even {
        type Error = OddError;

        fn check(value: &i32) -> Result<(), Self::Error> {
            if value % 2 == 0 { Ok(()) } else { Err(OddError) }
        }
    }

    struct Small;
    impl Predicate<i32> for Small {
        type Error = TooLargeError;

        fn check(value: &i32) -> Result<(), Self::Error> {
            if *value <= 10 { Ok(()) } else { Err(TooLargeError) }
        }
    }

    struct AbsNorm;
    impl Normalize<i32> for AbsNorm {
        fn normalize(raw: i32) -> i32 {
            raw.saturating_abs()
        }
    }

    struct ClampEvenNorm;
    impl Normalize<i32> for ClampEvenNorm {
        fn normalize(raw: i32) -> i32 {
            raw - (raw % 2)
        }
    }

    struct SumHasher(u64);
    impl Hasher for SumHasher {
        fn finish(&self) -> u64 {
            self.0
        }

        fn write(&mut self, bytes: &[u8]) {
            for &b in bytes {
                self.0 = self.0.wrapping_add(u64::from(b));
            }
        }
    }

    impl kernel::sealed::Sealed for Even {}
    impl Implies<i32, Even> for Even {
        type EdgeGate = AlwaysValidGate;
    }

    struct NonEmptyStr;
    impl Predicate<String> for NonEmptyStr {
        type Error = OddError;

        fn check(value: &String) -> Result<(), Self::Error> {
            if value.is_empty() { Err(OddError) } else { Ok(()) }
        }
    }

    #[test]
    fn refined_try_new_accessors_and_std_traits() {
        let a = Refined::<i32, Even>::try_new(4).unwrap();
        let b = a;
        assert_eq!(*a.as_inner(), 4);
        assert_eq!(*a.as_ref(), 4);
        assert_eq!(*<Refined<i32, Even> as Borrow<i32>>::borrow(&a), 4);
        assert_eq!(a, b);
        assert_eq!(a.cmp(&b), Ordering::Equal);
        assert_eq!(a.partial_cmp(&b), Some(Ordering::Equal));
        assert_eq!(format!("{a:?}"), "4");
        assert_eq!(format!("{a}"), "4");

        let s = Refined::<String, NonEmptyStr>::try_new(String::from("ok")).unwrap();
        let s_clone = s.clone();
        assert_eq!(s, s_clone);
        assert_eq!(Refined::<String, NonEmptyStr>::try_new(String::new()), Err(OddError));

        let mut h1 = SumHasher(0);
        let mut h2 = SumHasher(0);
        a.hash(&mut h1);
        4_i32.hash(&mut h2);
        assert_eq!(h1.finish(), h2.finish());

        assert_eq!(a.into_inner(), 4);
        assert_eq!(Refined::<i32, Even>::try_new(3), Err(OddError));
    }

    #[test]
    fn refined_weaken_try_weaken_and_try_map() {
        let even = Refined::<i32, Even>::try_new(6).unwrap();
        let same: Refined<i32, Even> = even.weaken();
        assert_eq!(*same.as_inner(), 6);

        let small: Refined<i32, Small> = same.try_weaken().unwrap();
        assert_eq!(*small.as_inner(), 6);

        let big_even = Refined::<i32, Even>::try_new(20).unwrap();
        assert_eq!(big_even.try_weaken::<Small>(), Err(TooLargeError));

        let mapped: Refined<i32, Small> = small.try_map(|v| v + 2).unwrap();
        assert_eq!(*mapped.as_inner(), 8);
        assert_eq!(mapped.try_map::<i32, Small, _>(|v| v + 10), Err(TooLargeError));
    }

    #[test]
    fn composition_and_or_normalized_and_either_traits() {
        type EvenSmall = Refined<i32, And<Even, Small>>;
        type EvenOrSmall = Refined<i32, Or<Even, Small>>;

        let ok = EvenSmall::try_new(8).unwrap();
        assert_eq!(*ok.as_inner(), 8);

        let left_err = EvenSmall::try_new(3).unwrap_err();
        assert_eq!(left_err, Either::Left(OddError));
        assert_eq!(format!("{left_err}"), "value must be even");
        assert!(left_err.source().is_some());

        let right_err = EvenSmall::try_new(12).unwrap_err();
        assert_eq!(right_err, Either::Right(TooLargeError));
        assert_eq!(format!("{right_err}"), "value exceeds maximum");
        assert!(right_err.source().is_some());

        assert_eq!(*EvenOrSmall::try_new(12).unwrap().as_inner(), 12);
        assert_eq!(*EvenOrSmall::try_new(3).unwrap().as_inner(), 3);
        assert_eq!(EvenOrSmall::try_new(13), Err((OddError, TooLargeError)));

        let norm = EvenSmall::try_new_normalized::<Chain<AbsNorm, ClampEvenNorm>>(-7).unwrap();
        assert_eq!(*norm.as_inner(), 6);
        assert_eq!(
            EvenSmall::try_new_normalized::<Chain<AbsNorm, ClampEvenNorm>>(-21),
            Err(Either::Right(TooLargeError))
        );
    }

    #[test]
    fn value_impls_cover_std_immutable_carriers() {
        fn assert_value<T: Value + ?Sized>() {}
        assert_value::<u8>();
        assert_value::<String>();
        assert_value::<str>();
        assert_value::<&str>();
        assert_value::<Box<str>>();
        assert_value::<Cow<'_, str>>();
        assert_value::<Vec<u8>>();
        assert_value::<[u8; 4]>();
        assert_value::<BTreeMap<u8, String>>();
        assert_value::<BTreeSet<u8>>();
        assert_value::<Option<u8>>();
        assert_value::<Result<u8, u16>>();
        assert_value::<(u8, u16)>();
        assert_value::<Refined<i32, Even>>();
    }
}
