//! `verin-core` — `#![no_std]` + `alloc` refinement kernel and verified primitives.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod composition;
pub mod implies;
pub mod kernel;
pub mod primitive;

pub use composition::{And, Chain, Either, Or};
pub use kernel::{
    AlwaysValidGate, DomainType, Gate, Implies, Normalize, Predicate, Refined, Value, force_gate,
};
pub use primitive::{
    AboveMax, AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiLowercase, AsciiUppercase,
    AtLeast, AtMost, BelowMin, ByteLenError, CLOSED_SET_ERROR_MAX_CHARS, CharLenError, CharLiteral,
    CharOr, CharPredicate, ClosedSet, ClosedSetError, DURATION_MAX_NANOS, DurationAtLeast,
    DurationAtMost, DurationInRange, EachChar, EmptyError, IndexBelow, IndexOutOfRange,
    InvalidCharError, LenBytes, LenChars, NonEmpty, NormalRelativePath, Numeric, ParseError,
    PathError, PrintableLine, PrintableLineChar, RangeError, StrCarrier, StrRule, ToAsciiLowercase,
    ToAsciiUppercase, TotalMap, TotalMapError, Trim, Within,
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

        assert!(AsciiLowercase::test('z') && !AsciiLowercase::test('Z'));
        assert!(AsciiAlphabetic::test('A') && !AsciiAlphabetic::test('9'));
        assert!(AsciiAlphanumeric::test('9') && !AsciiAlphanumeric::test('-'));
        assert!(CharLiteral::<'-'>::test('-') && !CharLiteral::<'-'>::test('+'));
        assert!(EachChar::<AsciiUppercase>::check("AB").is_ok());
        assert_eq!(
            EachChar::<AsciiUppercase>::check("A-"),
            Err(InvalidCharError { byte_offset: 1, ch: '-' })
        );
    }

    #[test]
    fn normal_relative_path_checks_all_rejection_classes() {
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
        type MinDelay = Refined<Duration, DurationAtLeast<1_000_000_000>>;
        type MaxDelay = Refined<Duration, DurationAtMost<5_000_000_000>>;

        let d1 = Duration::from_secs(1);
        let d0 = Duration::from_millis(10);
        let d60 = Duration::from_secs(60);

        assert_eq!(*Backoff::try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(Backoff::try_new(d0), Err(RangeError::BelowMin { value: d0 }));
        assert_eq!(Backoff::try_new(d60), Err(RangeError::AboveMax { value: d60 }));

        assert_eq!(*Backoff::const_try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(Backoff::const_try_new(d0), Err(RangeError::BelowMin { value: d0 }));
        assert_eq!(Backoff::const_try_new(d60), Err(RangeError::AboveMax { value: d60 }));

        assert_eq!(*MinDelay::try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(MinDelay::try_new(d0), Err(BelowMin { value: d0 }));
        assert_eq!(*MinDelay::const_try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(MinDelay::const_try_new(d0), Err(BelowMin { value: d0 }));

        assert_eq!(*MaxDelay::try_new(d1).unwrap().as_inner(), d1);
        assert_eq!(MaxDelay::try_new(d60), Err(AboveMax { value: d60 }));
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
}
