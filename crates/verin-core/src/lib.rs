//! `verin-core` — `#![no_std]` + `alloc` refinement kernel and verified primitives.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod algebra;
pub mod boundary;
pub mod composition;
pub mod implies;
pub mod kernel;
pub mod primitive;
#[cfg(all(feature = "verus", verus_keep_ghost))]
#[allow(missing_docs)]
pub mod verus_proofs;

#[cfg(all(verus_keep_ghost, not(feature = "verus")))]
compile_error!(
    "verin-core is being compiled under `cargo-verus`, which requires enabling the `verus` feature on `verin` (e.g. `verin = { ..., features = [\"verus\"] }`)."
);

#[cfg(feature = "verus")]
pub use vstd;

/// Internal macro-level Verus dispatcher evaluated when compiling `verin-core`,
/// so downstream crates never see `#[cfg(verus_keep_ghost)]` or trigger
/// `unexpected_cfgs` warnings.
#[cfg(all(feature = "verus", verus_keep_ghost))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_verus {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Internal macro-level Verus dispatcher (no-op under plain `cargo`).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_verus {
    ($($tt:tt)*) => {};
}

/// Internal macro-level plain-Rust dispatcher (active under plain `cargo`).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_not_verus {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Internal macro-level plain-Rust dispatcher (no-op under Verus).
#[cfg(all(feature = "verus", verus_keep_ghost))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_not_verus {
    ($($tt:tt)*) => {};
}

pub use algebra::{CharSet, CharSetOf, PredicateSchema, Schema, StrSchemaOf};
#[cfg(feature = "chrono")]
pub use boundary::date::{DateAtLeast, DateAtMost, DateInRange, DateRangeGate, ymd_to_ce_days};
#[cfg(feature = "decimal")]
pub use boundary::decimal::{
    DECIMAL_MAX_SCALE, DecimalInRange, DecimalMaxScale, DecimalRangeGate, DecimalScaleError,
    DecimalScaleGate,
};
pub use boundary::float::{
    Finite, FiniteError, FloatCarrier, FloatInRange, FloatRangeError, FloatRangeGate,
};
#[cfg(feature = "regex")]
pub use boundary::pattern::{MatchesRegex, PatternMismatch, RegexPattern};
#[cfg(feature = "schemars")]
pub use boundary::schemars::schema_to_schemars;
#[cfg(feature = "serde")]
pub use boundary::serde::{
    CapPolicy, DeserializeRule, RefinedFieldSeed, StrCapPolicy, deserialize_capped_map,
    deserialize_capped_string, deserialize_capped_vec, deserialize_normalized_str,
};
#[cfg(feature = "proptest")]
pub use boundary::testing::{
    BoundaryProbe, assert_boundaries, closed_set_strategy, int_domain_strategy,
    normal_relative_path_strategy, prop_total, str_domain_strategy, str_domain_strategy_with_lens,
};
#[cfg(feature = "unicode")]
pub use boundary::unicode::{IsNfc, NormalizeNfc, NotNfcError};
#[cfg(feature = "url")]
pub use boundary::url::{HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError, parse_http_url};
pub use composition::{And, Chain, Either, Or};
pub use kernel::{
    AlwaysValidGate, DomainType, Gate, Implies, Normalize, Predicate, Refined, Value, force_gate,
};
pub use primitive::{
    AboveMax, AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiHexDigit, AsciiHexLower,
    AsciiHexUpper, AsciiLowercase, AsciiUppercase, AtLeast, AtMost, BelowMin, ByteLenError,
    CLOSED_SET_ERROR_MAX_CHARS, CharLenError, CharLiteral, CharOr, CharPredicate, ClosedSet,
    ClosedSetError, DEFAULT_MAX_REPORT_ERRORS, DURATION_MAX_NANOS, Distinct, DistinctBy,
    DistinctChecker, DuplicateError, DurationAtLeast, DurationAtMost, DurationInRange, EachChar,
    EmptyError, IndexBelow, IndexOutOfRange, InvalidCharError, LenBytes, LenBytesEither, LenChars,
    LenEitherGate, LenEntries, LenError, LenItems, NonEmpty, NonEmptyGate, NonEmptyVec,
    NormalRelativePath, Numeric, ParseError, PathError, PrintableLine, PrintableLineChar,
    RangeError, StrCarrier, StrRule, ToAsciiLowercase, ToAsciiUppercase, TotalMap, TotalMapError,
    Trim, ValidationCollector, ValidationReport, Within, bytes_eq, check_distinct_by,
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

    #[test]
    fn numeric_predicates_errors_and_const_ctors() {
        type Band = Refined<i32, Within<5, 10>>;
        type Min10 = Refined<i32, AtLeast<10>>;
        type Max50 = Refined<u16, AtMost<50>>;

        assert_eq!(*Band::try_new(5).unwrap().as_inner(), 5);
        assert_eq!(*Band::try_new(10).unwrap().as_inner(), 10);
        let low = Band::try_new(4).unwrap_err();
        assert_eq!(low, RangeError::BelowMin { value: 4 });
        assert_eq!(format!("{low}"), "value 4 is below the allowed minimum");
        let high = Band::try_new(11).unwrap_err();
        assert_eq!(high, RangeError::AboveMax { value: 11 });
        assert_eq!(format!("{high}"), "value 11 exceeds the allowed maximum");

        assert_eq!(*Min10::try_new(10).unwrap().as_inner(), 10);
        let below = Min10::try_new(9).unwrap_err();
        assert_eq!(below, BelowMin { value: 9 });
        assert_eq!(format!("{below}"), "value 9 is below the allowed minimum");

        assert_eq!(*Max50::try_new(50).unwrap().as_inner(), 50);
        let above = Max50::try_new(51).unwrap_err();
        assert_eq!(above, AboveMax { value: 51 });
        assert_eq!(format!("{above}"), "value 51 exceeds the allowed maximum");

        // Const constructors across all branches:
        assert_eq!(*Refined::<i32, Within<5, 10>>::const_try_new(7).unwrap().as_inner(), 7);
        assert_eq!(
            Refined::<i32, Within<5, 10>>::const_try_new(4),
            Err(RangeError::BelowMin { value: 4 })
        );
        assert_eq!(
            Refined::<i32, Within<5, 10>>::const_try_new(11),
            Err(RangeError::AboveMax { value: 11 })
        );
        assert_eq!(*Refined::<i32, AtLeast<5>>::const_try_new(5).unwrap().as_inner(), 5);
        assert_eq!(Refined::<i32, AtLeast<5>>::const_try_new(4), Err(BelowMin { value: 4 }));
        assert_eq!(*Refined::<u8, AtMost<100>>::const_try_new(100).unwrap().as_inner(), 100);
        assert_eq!(Refined::<u8, AtMost<100>>::const_try_new(101), Err(AboveMax { value: 101 }));

        // Exercise Numeric::to_i128 across all supported integer widths:
        assert_eq!(1_i8.to_i128(), 1);
        assert_eq!(1_i16.to_i128(), 1);
        assert_eq!(1_i32.to_i128(), 1);
        assert_eq!(1_i64.to_i128(), 1);
        assert_eq!(1_i128.to_i128(), 1);
        assert_eq!(1_isize.to_i128(), 1);
        assert_eq!(1_u8.to_i128(), 1);
        assert_eq!(1_u16.to_i128(), 1);
        assert_eq!(1_u32.to_i128(), 1);
        assert_eq!(1_u64.to_i128(), 1);
        assert_eq!(1_usize.to_i128(), 1);

        // ParseError Display + Error::source:
        let parse_err: ParseError<OddError, TooLargeError> = ParseError::Parse(OddError);
        assert_eq!(format!("{parse_err}"), "value must be even");
        assert!(parse_err.source().is_some());
        let dom_err: ParseError<OddError, TooLargeError> = ParseError::Domain(TooLargeError);
        assert_eq!(format!("{dom_err}"), "value exceeds maximum");
        assert!(dom_err.source().is_some());
    }

    #[test]
    fn index_below_and_implies_widening() {
        type Idx4 = Refined<usize, IndexBelow<4>>;

        let idx = Idx4::try_new(1).unwrap();
        let mut table = [10, 20, 30, 40];
        assert_eq!(*idx.get_from(&table), 20);
        *idx.get_mut_from(&mut table) = 25;
        assert_eq!(table[1], 25);

        assert_eq!(*idx.checked_add(2).unwrap().as_inner(), 3);
        assert_eq!(idx.checked_add(3), None);
        assert_eq!(idx.checked_add(usize::MAX), None);
        assert_eq!(*idx.checked_sub(1).unwrap().as_inner(), 0);
        assert_eq!(idx.checked_sub(2), None);

        let oob = Idx4::try_new(4).unwrap_err();
        assert_eq!(oob, IndexOutOfRange { value: 4 });
        assert_eq!(format!("{oob}"), "index 4 is out of range");

        // Sealed Implies weakening edges:
        let wide_idx: Refined<usize, IndexBelow<8>> = idx.weaken();
        assert_eq!(*wide_idx.as_inner(), 1);

        let tight = Refined::<u32, Within<1, 500>>::try_new(250).unwrap();
        let wide: Refined<u32, Within<1, 10_000>> = tight.weaken();
        let ge: Refined<u32, AtLeast<1>> = wide.weaken();
        let ge0: Refined<u32, AtLeast<0>> = ge.weaken();
        assert_eq!(*ge0.as_inner(), 250);

        let le: Refined<u32, AtMost<500>> = tight.weaken();
        let le_wide: Refined<u32, AtMost<1_000>> = le.weaken();
        assert_eq!(*le_wide.as_inner(), 250);
    }

    #[test]
    fn string_predicates_normalizers_and_str_carrier_views() {
        type CodePred = And<LenChars<3, 8>, EachChar<CharOr<AsciiUppercase, AsciiDigit>>>;
        type Code = Refined<String, StrRule<CodePred>>;

        let code =
            Code::try_new_normalized::<Chain<Trim, ToAsciiUppercase>>(String::from("  ba2490 \n"))
                .unwrap();
        assert_eq!(<Code as AsRef<str>>::as_ref(&code), "BA2490");
        assert_eq!(<Code as Borrow<str>>::borrow(&code), "BA2490");
        let view: Refined<&str, StrRule<CodePred>> = code.as_str_refined();
        assert_eq!(*view.as_inner(), "BA2490");

        // Trim fast path (no whitespace to trim) and ToAsciiLowercase:
        assert_eq!(Trim::normalize(String::from("clean")), "clean");
        assert_eq!(ToAsciiLowercase::normalize(String::from("AbC")), "abc");

        // All StrCarrier impls (`&str`, `Box<str>`, `Cow<str>`):
        assert_eq!(<&str as StrCarrier>::as_str(&"hi"), "hi");
        assert_eq!(<Box<str> as StrCarrier>::as_str(&Box::<str>::from("hi")), "hi");
        assert_eq!(<Cow<'_, str> as StrCarrier>::as_str(&Cow::Borrowed("hi")), "hi");

        // LenChars, LenBytes, NonEmpty, PrintableLine, CharPredicate variants:
        assert_eq!(LenChars::<3, 8>::check("ab"), Err(CharLenError { actual: 2 }));
        assert_eq!(LenChars::<3, 8>::check("123456789"), Err(CharLenError { actual: 9 }));
        assert_eq!(
            format!("{}", CharLenError { actual: 2 }),
            "character count 2 is out of allowed range"
        );

        assert!(LenBytes::<1, 4>::check("ok").is_ok());
        assert_eq!(LenBytes::<1, 4>::check(""), Err(ByteLenError { actual: 0 }));
        assert_eq!(LenBytes::<1, 4>::check("12345"), Err(ByteLenError { actual: 5 }));
        assert_eq!(
            format!("{}", ByteLenError { actual: 5 }),
            "byte length 5 is out of allowed range"
        );

        assert!(NonEmpty::check("x").is_ok());
        assert_eq!(NonEmpty::check(""), Err(EmptyError));
        assert_eq!(format!("{EmptyError}"), "string must not be empty");

        assert!(PrintableLine::check("Hello 123!").is_ok());
        let bad_char = PrintableLine::check("a\nb").unwrap_err();
        assert_eq!(bad_char, InvalidCharError { byte_offset: 1, ch: '\n' });
        assert_eq!(format!("{bad_char}"), "invalid character '\\n' at byte offset 1");

        assert!(AsciiLowercase::test('z'));
        assert!(!AsciiLowercase::test('Z'));
        assert!(AsciiAlphabetic::test('A'));
        assert!(!AsciiAlphabetic::test('9'));
        assert!(AsciiAlphanumeric::test('9'));
        assert!(!AsciiAlphanumeric::test('-'));
        assert!(CharLiteral::<'-'>::test('-'));
        assert!(!CharLiteral::<'-'>::test('+'));
        assert!(EachChar::<AsciiUppercase>::check("AB").is_ok());
        assert_eq!(
            EachChar::<AsciiUppercase>::check("A-"),
            Err(InvalidCharError { byte_offset: 1, ch: '-' })
        );
    }

    #[test]
    fn normal_relative_path_checks_all_rejection_classes() {
        assert!(NormalRelativePath::check("a").is_ok());
        assert!(NormalRelativePath::check("my folder/file.txt").is_ok());
        assert!(NormalRelativePath::check("invoices/2026/receipt.pdf").is_ok());
        assert_eq!(NormalRelativePath::check(""), Err(PathError::Empty));
        assert_eq!(
            NormalRelativePath::check("C:\\foo"),
            Err(PathError::ForbiddenByte { byte_offset: 2, byte: b'\\' })
        );
        assert_eq!(
            NormalRelativePath::check("a\0b"),
            Err(PathError::ForbiddenByte { byte_offset: 1, byte: 0 })
        );
        assert_eq!(
            NormalRelativePath::check("a\x7fb"),
            Err(PathError::ForbiddenByte { byte_offset: 1, byte: 0x7f })
        );
        assert_eq!(NormalRelativePath::check("/etc/passwd"), Err(PathError::AbsoluteRoot));
        assert_eq!(NormalRelativePath::check("C:foo"), Err(PathError::AbsoluteRoot));
        assert_eq!(NormalRelativePath::check("a//b"), Err(PathError::EmptySegment));
        assert_eq!(NormalRelativePath::check("a/"), Err(PathError::EmptySegment));
        assert_eq!(NormalRelativePath::check("./a"), Err(PathError::CurrentSegment));
        assert_eq!(NormalRelativePath::check("../a"), Err(PathError::ParentSegment));

        for (err, expected) in [
            (PathError::Empty, "path must not be empty"),
            (
                PathError::ForbiddenByte { byte_offset: 1, byte: 0 },
                "forbidden path byte 0x00 at offset 1",
            ),
            (PathError::AbsoluteRoot, "path must be relative, not absolute"),
            (PathError::EmptySegment, "path must not contain empty segments"),
            (PathError::CurrentSegment, "normalized path must not contain `.` segments"),
            (PathError::ParentSegment, "path must not contain `..` parent segments"),
        ] {
            assert_eq!(format!("{err}"), expected);
        }
    }

    #[test]
    fn duration_predicates_and_const_ctors() {
        use core::time::Duration;

        type Backoff = Refined<Duration, DurationInRange<250_000_000, 30_000_000_000>>;
        type SubSecWindow = Refined<Duration, DurationInRange<1_500_000_000, 1_500_000_000>>;
        type MinDelay = Refined<Duration, DurationAtLeast<1_000_000_000>>;
        type MaxDelay = Refined<Duration, DurationAtMost<5_000_000_000>>;

        let d_min = Duration::from_millis(250);
        let d_max = Duration::from_secs(30);
        let d_sub = Duration::new(1, 500_000_000);
        let d1 = Duration::from_secs(1);
        let d0 = Duration::from_millis(10);
        let d60 = Duration::from_secs(60);

        assert_eq!(*Backoff::try_new(d_min).unwrap().as_inner(), d_min);
        assert_eq!(*Backoff::try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(*Backoff::try_new(d_max).unwrap().as_inner(), d_max);
        assert_eq!(Backoff::try_new(d0), Err(RangeError::BelowMin { value: d0 }));
        assert_eq!(Backoff::try_new(d60), Err(RangeError::AboveMax { value: d60 }));

        assert_eq!(*Backoff::const_try_new(d_min).unwrap().as_inner(), d_min);
        assert_eq!(*Backoff::const_try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(*Backoff::const_try_new(d_max).unwrap().as_inner(), d_max);
        assert_eq!(Backoff::const_try_new(d0), Err(RangeError::BelowMin { value: d0 }));
        assert_eq!(Backoff::const_try_new(d60), Err(RangeError::AboveMax { value: d60 }));

        // Exact seconds + subsec_nanos arithmetic check and DURATION_MAX_NANOS identity:
        assert_eq!(DURATION_MAX_NANOS, Duration::MAX.as_nanos());
        assert_eq!(*SubSecWindow::try_new(d_sub).unwrap().as_inner(), d_sub);
        assert_eq!(*SubSecWindow::const_try_new(d_sub).unwrap().as_inner(), d_sub);
        assert!(SubSecWindow::try_new(Duration::new(1, 499_999_999)).is_err());
        assert!(SubSecWindow::try_new(Duration::new(1, 500_000_001)).is_err());

        assert_eq!(*MinDelay::try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(MinDelay::try_new(d0), Err(BelowMin { value: d0 }));
        assert_eq!(*MinDelay::const_try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(MinDelay::const_try_new(d0), Err(BelowMin { value: d0 }));

        let d5 = Duration::from_secs(5);
        assert_eq!(*MaxDelay::try_new(d5).unwrap().as_inner(), d5);
        assert_eq!(*MaxDelay::try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(MaxDelay::try_new(d60), Err(AboveMax { value: d60 }));
        assert_eq!(*MaxDelay::const_try_new(d5).unwrap().as_inner(), d5);
        assert_eq!(*MaxDelay::const_try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(MaxDelay::const_try_new(d60), Err(AboveMax { value: d60 }));
    }

    #[test]
    fn closed_set_and_total_map() {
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

        assert_eq!(Color::parse("red"), Ok(Color::Red));
        let long_bad = "x".repeat(100);
        let err = Color::parse(&long_bad).unwrap_err();
        assert_eq!(err.received().len(), CLOSED_SET_ERROR_MAX_CHARS);
        assert!(format!("{err}").contains("unrecognized closed-set wire value"));

        let map = TotalMap::try_new([(Color::Blue, 20), (Color::Red, 10)]).unwrap();
        assert_eq!(map[Color::Red], 10);
        assert_eq!(map[Color::Blue], 20);
        let doubled = map.map(|v| v * 2);
        assert_eq!(doubled[Color::Red], 20);
        assert_eq!(doubled[Color::Blue], 40);

        let from_fn = TotalMap::from_fn(|c: Color| c.index() + 1);
        assert_eq!(from_fn[Color::Red], 1);
        assert_eq!(from_fn[Color::Blue], 2);

        let dup = TotalMap::try_new([(Color::Red, 1), (Color::Red, 2)]).unwrap_err();
        assert_eq!(dup, TotalMapError::DuplicateKey(Color::Red));
        assert_eq!(format!("{dup}"), "duplicate closed-set key Red");

        let miss = TotalMap::try_new([(Color::Red, 1)]).unwrap_err();
        assert_eq!(miss, TotalMapError::MissingKey(Color::Blue));
        assert_eq!(format!("{miss}"), "missing closed-set key Blue");
        assert_ne!(dup, miss);

        // Also cover the empty-iterator path through TotalMap::try_new:
        let empty = TotalMap::<Color, i32>::try_new([]).unwrap_err();
        assert_eq!(empty, TotalMapError::MissingKey(Color::Red));
    }

    #[test]
    fn collection_predicates_non_empty_and_try_push() {
        use alloc::vec;

        struct IdKey;
        impl DistinctChecker<(u8, u8)> for IdKey {
            fn check_distinct(items: &[(u8, u8)]) -> Result<(), DuplicateError> {
                check_distinct_by(items, |pair| &pair.0)
            }
        }

        type Items = Refined<Vec<(u8, u8)>, And<LenItems<1, 2>, DistinctBy<IdKey>>>;

        let mut items = Items::try_new(vec![(1, 10)]).unwrap();
        assert_eq!(*items.first(), (1, 10));
        assert_eq!(*items.last(), (1, 10));
        assert_eq!(<Items as AsRef<[(u8, u8)]>>::as_ref(&items), &[(1, 10)]);

        items.try_push((2, 20)).unwrap();
        assert_eq!(*items.last(), (2, 20));

        // Length overflow rolls back:
        assert_eq!(items.try_push((3, 30)), Err(Either::Left(LenError { actual: 3 })));
        assert_eq!(items.as_inner().len(), 2);

        // Duplicate key rolls back:
        let mut one = Items::try_new(vec![(1, 10)]).unwrap();
        assert_eq!(one.try_push((1, 99)), Err(Either::Right(DuplicateError { index: 1 })));
        assert_eq!(one.as_inner().len(), 1);

        // Empty rejected:
        let empty_err = Items::try_new(vec![]).unwrap_err();
        assert_eq!(empty_err, Either::Left(LenError { actual: 0 }));
        assert_eq!(
            format!("{}", LenError { actual: 0 }),
            "collection length 0 is out of allowed range"
        );
        assert_eq!(format!("{}", DuplicateError { index: 1 }), "duplicate entry at index 1");

        // Distinct on Ord items:
        assert!(Distinct::check(&vec![1_u8, 2, 3]).is_ok());
        assert_eq!(Distinct::check(&vec![1_u8, 2, 1]), Err(DuplicateError { index: 2 }));

        // LenEntries on BTreeMap:
        let mut map = BTreeMap::new();
        assert_eq!(LenEntries::<1, 2>::check(&map), Err(LenError { actual: 0 }));
        map.insert(1_u8, 10_u8);
        assert!(LenEntries::<1, 2>::check(&map).is_ok());
        map.insert(2, 20);
        map.insert(3, 30);
        assert_eq!(LenEntries::<1, 2>::check(&map), Err(LenError { actual: 3 }));
    }

    #[test]
    fn validation_report_and_collector_bounds() {
        struct FailAt(usize);
        impl fmt::Write for FailAt {
            fn write_str(&mut self, _s: &str) -> fmt::Result {
                if self.0 == 0 {
                    Err(fmt::Error)
                } else {
                    self.0 -= 1;
                    Ok(())
                }
            }
        }

        let empty = ValidationCollector::<OddError>::with_limit(2);
        assert!(empty.is_empty());
        assert!(empty.into_report().is_none());

        let mut col = ValidationCollector::<OddError>::with_limit(2);
        col.push(OddError);
        assert!(!col.is_empty());
        col.push(OddError);
        let non_trunc = col.into_report().unwrap();
        assert!(!non_trunc.is_truncated());
        assert_eq!(non_trunc.errors().len(), 2);
        assert_eq!(
            format!("{non_trunc}"),
            "validation failed with 2 error(s): value must be even; value must be even"
        );
        assert_eq!(non_trunc.into_errors().len(), 2);

        let mut trunc_col = ValidationCollector::<OddError>::with_limit(1);
        trunc_col.push(OddError);
        trunc_col.push(OddError);
        let trunc = trunc_col.into_report().unwrap();
        assert!(trunc.is_truncated());
        assert_eq!(trunc.errors().len(), 1);
        assert_eq!(
            format!("{trunc}"),
            "validation failed with 1 error(s): value must be even (truncated)"
        );

        // Exercise Display write-error propagation at every write boundary:
        let mut two_trunc = ValidationCollector::<OddError>::with_limit(2);
        two_trunc.push(OddError);
        two_trunc.push(OddError);
        two_trunc.push(OddError);
        let rep = two_trunc.into_report().unwrap();
        for fail_step in 0..8 {
            let mut writer = FailAt(fail_step);
            let _ = fmt::Write::write_fmt(&mut writer, format_args!("{rep}"));
        }
    }

    #[cfg(feature = "chrono")]
    #[test]
    fn chrono_date_predicates_and_ymd_conversion() {
        use chrono::{Datelike, NaiveDate};

        const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();
        const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

        for (y, m, d) in [
            (1, 1, 1),
            (1970, 1, 1),
            (2000, 2, 29),
            (2024, 2, 29),
            (2025, 1, 1),
            (2025, 2, 28),
            (2025, 4, 30),
            (2035, 12, 31),
            (-100, 3, 15),
        ] {
            let expected = NaiveDate::from_ymd_opt(y, m, d).unwrap().num_days_from_ce();
            assert_eq!(ymd_to_ce_days(y, m, d), Some(expected));
        }
        assert_eq!(ymd_to_ce_days(-5_879_610, 6, 22), Some(i32::MIN));
        assert_eq!(ymd_to_ce_days(-5_879_610, 6, 21), None);
        assert_eq!(ymd_to_ce_days(5_879_611, 7, 11), Some(i32::MAX));
        assert_eq!(ymd_to_ce_days(5_879_611, 7, 12), None);
        assert_eq!(ymd_to_ce_days(2025, 0, 1), None);
        assert_eq!(ymd_to_ce_days(2025, 13, 1), None);
        assert_eq!(ymd_to_ce_days(2025, 1, 0), None);
        assert_eq!(ymd_to_ce_days(2025, 2, 29), None);
        assert_eq!(ymd_to_ce_days(1900, 2, 29), None);
        assert_eq!(ymd_to_ce_days(i32::MAX, 1, 1), None);
        assert_eq!(ymd_to_ce_days(i32::MIN, 1, 1), None);

        let min_date = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let max_date = NaiveDate::from_ymd_opt(2035, 12, 31).unwrap();
        let ok = NaiveDate::from_ymd_opt(2026, 6, 10).unwrap();
        let low = NaiveDate::from_ymd_opt(2024, 12, 31).unwrap();
        let high = NaiveDate::from_ymd_opt(2036, 1, 1).unwrap();

        assert!(DateInRange::<MIN, MAX>::check(&min_date).is_ok());
        assert!(DateInRange::<MIN, MAX>::check(&ok).is_ok());
        assert!(DateInRange::<MIN, MAX>::check(&max_date).is_ok());
        assert_eq!(DateInRange::<MIN, MAX>::check(&low), Err(RangeError::BelowMin { value: low }));
        assert_eq!(
            DateInRange::<MIN, MAX>::check(&high),
            Err(RangeError::AboveMax { value: high })
        );

        assert!(DateAtLeast::<MIN>::check(&min_date).is_ok());
        assert!(DateAtLeast::<MIN>::check(&ok).is_ok());
        assert_eq!(DateAtLeast::<MIN>::check(&low), Err(BelowMin { value: low }));

        assert!(DateAtMost::<MAX>::check(&max_date).is_ok());
        assert!(DateAtMost::<MAX>::check(&ok).is_ok());
        assert_eq!(DateAtMost::<MAX>::check(&high), Err(AboveMax { value: high }));
    }

    #[test]
    fn float_predicates_reject_nan_inf_and_out_of_range() {
        type UnitInterval = FloatInRange<0, 1, 1, 1>;
        type QuarterToThreeQuarters = FloatInRange<1, 4, 3, 4>;

        assert!(Finite::check(&0.5_f32).is_ok());
        assert_eq!(Finite::check(&f32::NAN), Err(FiniteError::IsNan));
        assert_eq!(Finite::check(&f32::INFINITY), Err(FiniteError::IsInfinite));
        assert_eq!(format!("{}", FiniteError::IsNan), "floating-point value must not be NaN");
        assert_eq!(format!("{}", FiniteError::IsInfinite), "floating-point value must be finite");

        assert!(UnitInterval::check(&0.0_f64).is_ok());
        assert!(UnitInterval::check(&0.5_f64).is_ok());
        assert!(UnitInterval::check(&1.0_f64).is_ok());
        assert!(UnitInterval::check(&0.0_f32).is_ok());
        assert!(UnitInterval::check(&0.5_f32).is_ok());
        assert!(UnitInterval::check(&1.0_f32).is_ok());
        assert_eq!(
            UnitInterval::check(&-0.1_f32),
            Err(FloatRangeError::BelowMin { value: -0.1_f32 })
        );
        assert_eq!(
            UnitInterval::check(&1.1_f32),
            Err(FloatRangeError::AboveMax { value: 1.1_f32 })
        );
        assert_eq!(UnitInterval::check(&f64::NAN), Err(FloatRangeError::IsNan));
        assert_eq!(UnitInterval::check(&f64::NEG_INFINITY), Err(FloatRangeError::IsInfinite));
        assert_eq!(UnitInterval::check(&-0.1_f64), Err(FloatRangeError::BelowMin { value: -0.1 }));
        assert_eq!(UnitInterval::check(&1.1_f64), Err(FloatRangeError::AboveMax { value: 1.1 }));

        assert!(QuarterToThreeQuarters::check(&0.25_f64).is_ok());
        assert!(QuarterToThreeQuarters::check(&0.75_f64).is_ok());
        assert_eq!(
            QuarterToThreeQuarters::check(&0.24_f64),
            Err(FloatRangeError::BelowMin { value: 0.24 })
        );
        assert_eq!(
            QuarterToThreeQuarters::check(&0.76_f64),
            Err(FloatRangeError::AboveMax { value: 0.76 })
        );

        assert_eq!(
            format!("{}", FloatRangeError::<f64>::IsNan),
            "floating-point value must not be NaN"
        );
        assert_eq!(
            format!("{}", FloatRangeError::<f64>::IsInfinite),
            "floating-point value must be finite"
        );
        assert_eq!(
            format!("{}", FloatRangeError::BelowMin { value: -1.0_f64 }),
            "value -1 is below the allowed minimum"
        );
        assert_eq!(
            format!("{}", FloatRangeError::AboveMax { value: 2.0_f64 }),
            "value 2 exceeds the allowed maximum"
        );
    }

    #[cfg(feature = "decimal")]
    #[test]
    fn decimal_range_and_scale_predicates() {
        use rust_decimal::Decimal;

        type PriceRange = DecimalInRange<1, 2, 99_999_999, 2>;
        assert!(PriceRange::check(&Decimal::new(1, 2)).is_ok());
        assert!(PriceRange::check(&Decimal::new(1999, 2)).is_ok());
        assert!(PriceRange::check(&Decimal::new(99_999_999, 2)).is_ok());
        assert_eq!(
            PriceRange::check(&Decimal::ZERO),
            Err(RangeError::BelowMin { value: Decimal::ZERO })
        );
        let too_big = Decimal::new(100_000_000, 2);
        assert_eq!(PriceRange::check(&too_big), Err(RangeError::AboveMax { value: too_big }));

        // Exercise pow10 and cross-scale comparison directly:
        assert_eq!(boundary::decimal::pow10(0), 1);
        assert_eq!(boundary::decimal::pow10(2), 100);
        assert!(DecimalInRange::<1, 1, 5, 1>::check(&Decimal::new(3, 1)).is_ok());
        assert!(boundary::decimal::decimal_le(1, 2, 10, 2));
        assert!(boundary::decimal::decimal_le(1, 0, 2, 0));
        assert!(boundary::decimal::decimal_le(15, 1, 150, 2));
        assert!(boundary::decimal::decimal_le(150, 2, 15, 1));
        assert!(!boundary::decimal::decimal_le(151, 2, 15, 1));
        assert!(!boundary::decimal::decimal_le(15, 1, 149, 2));
        assert!(boundary::decimal::decimal_le(99, 2, 1, 0));
        assert!(!boundary::decimal::decimal_le(1, 0, 99, 2));
        assert!(boundary::decimal::decimal_le(100, 2, 1, 0));
        assert!(!boundary::decimal::decimal_le(101, 2, 1, 0));
        assert!(!boundary::decimal::decimal_le(5, 1, 1, 1));
        assert!(!boundary::decimal::decimal_le(2, 0, 1, 0));

        assert!(DecimalMaxScale::<2>::check(&Decimal::new(1999, 2)).is_ok());
        let scale_err = DecimalMaxScale::<2>::check(&Decimal::new(19_995, 3)).unwrap_err();
        assert_eq!(scale_err, DecimalScaleError { actual: 3 });
        assert_eq!(format!("{scale_err}"), "decimal scale 3 exceeds allowed maximum");
    }

    #[cfg(feature = "url")]
    #[test]
    fn http_url_enforces_pre_and_post_parse_caps_and_policy() {
        let ok = parse_http_url("https://hooks.example.com/v1/orders").unwrap();
        assert_eq!(ok.as_inner().host_str(), Some("hooks.example.com"));

        // Exact HTTP_URL_MAX_LEN boundary (2048 bytes) must be accepted:
        let exact_max = format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN - 20));
        assert_eq!(exact_max.len(), HTTP_URL_MAX_LEN);
        assert!(parse_http_url(&exact_max).is_ok());

        // Pre-parse cap:
        let raw_long = format!("https://example.com/{}", "a".repeat(HTTP_URL_MAX_LEN));
        let pre_err = parse_http_url(&raw_long).unwrap_err();
        assert_eq!(pre_err, HttpUrlError::TooLong { actual: raw_long.len() });
        assert!(format!("{pre_err}").contains("exceeds"));

        // Post-parse cap via percent-encoding expansion (interior spaces become `%20`, 3x expansion):
        let expanding = format!("https://example.com/{}x", " ".repeat(800));
        assert!(expanding.len() <= HTTP_URL_MAX_LEN);
        let post_err = parse_http_url(&expanding).unwrap_err();
        assert_eq!(post_err, HttpUrlError::TooLong { actual: 2421 });

        assert_eq!(parse_http_url("not a url"), Err(HttpUrlError::InvalidUrl));
        assert_eq!(format!("{}", HttpUrlError::InvalidUrl), "input is not a valid URL");
        assert_eq!(parse_http_url("javascript:alert(1)"), Err(HttpUrlError::UnsupportedScheme));
        assert_eq!(
            format!("{}", HttpUrlError::UnsupportedScheme),
            "URL scheme must be `http` or `https`"
        );
        assert_eq!(
            parse_http_url("https://admin:secret@example.com/hook"),
            Err(HttpUrlError::HasUserinfo)
        );
        assert_eq!(
            parse_http_url("https://:secret@example.com/hook"),
            Err(HttpUrlError::HasUserinfo)
        );
        assert_eq!(
            format!("{}", HttpUrlError::HasUserinfo),
            "URL must not contain embedded credentials"
        );
        assert_eq!(parse_http_url("https://example.com/hook#frag"), Err(HttpUrlError::HasFragment));
        assert_eq!(format!("{}", HttpUrlError::HasFragment), "URL must not contain a `#fragment`");
    }

    #[cfg(feature = "regex")]
    #[test]
    fn regex_pattern_predicate() {
        extern crate std;
        use std::sync::OnceLock;

        struct DigitsOnly;
        impl RegexPattern for DigitsOnly {
            fn regex() -> &'static regex::Regex {
                static RE: OnceLock<regex::Regex> = OnceLock::new();
                RE.get_or_init(|| regex::Regex::new("^[0-9]+$").unwrap())
            }
        }

        assert!(MatchesRegex::<DigitsOnly>::check("12345").is_ok());
        assert_eq!(MatchesRegex::<DigitsOnly>::check("12a45"), Err(PatternMismatch));
        assert_eq!(format!("{PatternMismatch}"), "string does not match required pattern");
    }

    #[cfg(feature = "unicode")]
    #[test]
    fn unicode_nfc_normalizer_and_predicate() {
        let decomposed = String::from("e\u{0301}");
        let composed = String::from("\u{00e9}");

        assert_eq!(IsNfc::check(&decomposed), Err(NotNfcError));
        assert_eq!(format!("{NotNfcError}"), "string must be in Unicode NFC form");
        assert!(IsNfc::check(&composed).is_ok());

        assert_eq!(NormalizeNfc::normalize(decomposed), composed);
        assert_eq!(NormalizeNfc::normalize(composed.clone()), composed);
    }

    #[test]
    fn charset_mask_range_runtime_helper() {
        assert_eq!(algebra::schema::mask_range(b'0', b'9'), CharSet::ASCII_DIGIT.ascii_mask);
    }

    #[test]
    fn hex_char_predicates_and_discrete_byte_lengths() {
        assert!(AsciiHexDigit::test('0'));
        assert!(AsciiHexDigit::test('a'));
        assert!(AsciiHexDigit::test('F'));
        assert!(!AsciiHexDigit::test('g'));

        assert!(AsciiHexLower::test('9'));
        assert!(AsciiHexLower::test('f'));
        assert!(!AsciiHexLower::test('A'));
        assert!(!AsciiHexLower::test('g'));

        assert!(AsciiHexUpper::test('9'));
        assert!(AsciiHexUpper::test('F'));
        assert!(!AsciiHexUpper::test('a'));
        assert!(!AsciiHexUpper::test('G'));

        assert!(CharSet::ASCII_HEX_LOWER.contains('a'));
        assert!(!CharSet::ASCII_HEX_LOWER.contains('A'));
        assert!(CharSet::ASCII_HEX_UPPER.contains('F'));
        assert!(!CharSet::ASCII_HEX_UPPER.contains('f'));
        assert!(CharSet::ASCII_HEX_DIGIT.contains('a'));
        assert!(CharSet::ASCII_HEX_DIGIT.contains('F'));
        assert!(!CharSet::ASCII_HEX_DIGIT.contains('g'));

        assert_eq!(<AsciiHexDigit as CharSetOf>::CHAR_SET, CharSet::ASCII_HEX_DIGIT);
        assert_eq!(<AsciiHexLower as CharSetOf>::CHAR_SET, CharSet::ASCII_HEX_LOWER);
        assert_eq!(<AsciiHexUpper as CharSetOf>::CHAR_SET, CharSet::ASCII_HEX_UPPER);

        assert!(LenBytesEither::<4, 8>::check("abcd").is_ok());
        assert!(LenBytesEither::<4, 8>::check("abcdefgh").is_ok());
        assert_eq!(LenBytesEither::<4, 8>::check("abcde"), Err(ByteLenError { actual: 5 }));

        let schema = <LenBytesEither<8, 4> as StrSchemaOf>::str_schema();
        assert_eq!(
            schema,
            Schema::Str {
                min_chars: 0,
                max_chars: None,
                min_bytes: 4,
                max_bytes: Some(8),
                charset: CharSet::ANY,
                opaque: true,
            }
        );
        #[cfg(feature = "serde")]
        {
            assert_eq!(
                <LenBytesEither<40, 64> as StrCapPolicy>::CAP_POLICY,
                CapPolicy::StrBytes(64)
            );
            assert_eq!(
                <LenBytesEither<64, 40> as StrCapPolicy>::CAP_POLICY,
                CapPolicy::StrBytes(64)
            );
        }
    }
}
