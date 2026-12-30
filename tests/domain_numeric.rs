//! Integration tests for S2 numeric/index `#[verin::domain]` and
//! `#[derive(verin::Value)]`.

use core::borrow::Borrow;
use core::str::FromStr;

use verin::{DomainType, ParseError, Value};

#[verin::domain(0..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct AutoCanonicalPercent(u8);

#[verin::domain(-10..=10)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SignedOffset(i8);

#[verin::domain(5..)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MinPort(u16);

#[verin::domain(1..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WideBand(u16);

#[verin::domain(10..=20, widens_to(WideBand, MinPort))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TightBand(u16);

#[verin::domain(index_below(3))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TriIndex(usize);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
struct ImmutableOrder {
    percent: AutoCanonicalPercent,
    offset: SignedOffset,
}

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
enum ImmutableState {
    Empty,
    Active(MinPort),
    Indexed { slot: TriIndex },
}

#[test]
fn unsigned_zero_to_max_auto_canonicalizes_to_at_most() {
    let ok = AutoCanonicalPercent::const_new::<100>();
    assert_eq!(*ok.as_inner(), 100);
    assert_eq!(ok.into_inner(), 100);
    assert_eq!(*ok.as_ref(), 100);
    assert_eq!(*<AutoCanonicalPercent as Borrow<u8>>::borrow(&ok), 100);
    assert_eq!(ok.to_string(), "100");
    assert_eq!(AutoCanonicalPercent::try_from(42), Ok(AutoCanonicalPercent::const_new::<42>()));

    // Only `AboveMax` exists because `0..=100` on `u8` canonicalized to `AtMost<100>`:
    let err = AutoCanonicalPercent::try_new(101).unwrap_err();
    assert_eq!(err, AutoCanonicalPercentError::AboveMax { value: 101 });
    assert_eq!(err.to_string(), "value 101 exceeds the allowed maximum");

    // `FromStr` distinguishes syntax errors from domain errors:
    assert!(matches!(AutoCanonicalPercent::from_str("abc"), Err(ParseError::Parse(_))));
    assert_eq!(
        AutoCanonicalPercent::from_str("200"),
        Err(ParseError::Domain(AutoCanonicalPercentError::AboveMax { value: 200 }))
    );
    assert_eq!(AutoCanonicalPercent::from_str("25"), Ok(AutoCanonicalPercent::const_new::<25>()));
}

#[test]
fn signed_range_at_least_and_multi_widens_to() {
    assert_eq!(*SignedOffset::const_new::<-10>().as_inner(), -10);
    assert_eq!(SignedOffset::try_new(-11).unwrap_err(), SignedOffsetError::BelowMin { value: -11 });
    assert_eq!(SignedOffset::try_new(11).unwrap_err(), SignedOffsetError::AboveMax { value: 11 });

    assert_eq!(*MinPort::const_new::<5>().as_inner(), 5);
    assert_eq!(MinPort::try_new(4).unwrap_err(), MinPortError::BelowMin { value: 4 });

    let tight = TightBand::const_new::<15>();
    let wide: WideBand = tight.widen();
    let min: MinPort = tight.widen();
    assert_eq!(tight.widen_to_wide_band(), wide);
    assert_eq!(tight.widen_to_min_port(), min);
    assert_eq!(*wide.as_inner(), 15);
    assert_eq!(*min.as_inner(), 15);

    // Exercise DomainType trait methods cleanly:
    assert_eq!(*<WideBand as DomainType>::as_inner(&wide), 15);
    assert_eq!(<WideBand as DomainType>::into_inner(wide), 15);
    assert_eq!(*<WideBand as DomainType>::as_refined(&wide).as_inner(), 15);
    assert_eq!(
        <WideBand as DomainType>::from_refined(<WideBand as DomainType>::into_refined(wide)),
        wide
    );
    assert_eq!(<WideBand as DomainType>::try_new(15), Ok(wide));
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TestTier {
    /// Basic tier.
    #[verin(wire = "basic")]
    Basic,
    /// Pro tier.
    #[verin(wire = "pro")]
    Pro,
}

#[test]
fn closed_set_macro_roundtrip() {
    assert_eq!(TestTier::parse("basic"), Ok(TestTier::Basic));
    assert_eq!(TestTier::Pro.to_string(), "pro");
    assert_eq!(TestTier::Pro.as_ref(), "pro");
    assert_eq!(TestTier::try_from("pro"), Ok(TestTier::Pro));
    assert_eq!(TestTier::from_str("basic"), Ok(TestTier::Basic));
    assert_eq!(TestTier::Basic.verus_index(), 0);
    assert_eq!(TestTier::verus_from_index(1), Some(TestTier::Pro));
    assert_eq!(TestTier::verus_from_index(2), None);
    assert_eq!(TestTier::Pro.verus_as_bytes(), b"pro");
    assert_eq!(TestTier::members().len(), 2);
}

#[test]
fn value_impls_cover_std_immutable_carriers() {
    use std::borrow::Cow;
    use std::collections::{BTreeMap, BTreeSet};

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
    assert_value::<verin::Refined<i32, verin::Within<0, 10>>>();
}

#[test]
fn index_below_domain_and_derive_value() {
    fn assert_value<T: Value>() {}
    const NEXT: Option<TriIndex> = TriIndex::const_new::<1>().checked_add(1);
    const PREV: Option<TriIndex> = TriIndex::const_new::<1>().checked_sub(1);

    let idx = TriIndex::const_new::<1>();
    let mut arr = [10, 20, 30];
    assert_eq!(*idx.get_from(&arr), 20);
    idx.set_in(&mut arr, 42);
    assert_eq!(arr[1], 42);
    *idx.get_mut_from(&mut arr) = 22;
    assert_eq!(arr[1], 22);
    assert_eq!(NEXT, Some(TriIndex::const_new::<2>()));
    assert_eq!(PREV, Some(TriIndex::const_new::<0>()));
    assert_eq!(idx.checked_add(1), Some(TriIndex::const_new::<2>()));
    assert_eq!(idx.checked_add(2), None);
    assert_eq!(idx.checked_sub(1), Some(TriIndex::const_new::<0>()));
    assert_eq!(idx.checked_sub(2), None);
    assert_eq!(TriIndex::try_new(3).unwrap_err(), TriIndexError::OutOfRange { value: 3 });

    assert_value::<ImmutableOrder>();
    assert_value::<ImmutableState>();
    let _ = (
        ImmutableOrder {
            percent: AutoCanonicalPercent::const_new::<10>(),
            offset: SignedOffset::const_new::<0>(),
        },
        ImmutableState::Empty,
        ImmutableState::Active(MinPort::const_new::<10>()),
        ImmutableState::Indexed { slot: idx },
    );
}

#[verin::domain(0..=10)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SmallUsize(usize);

#[verin::domain(0..)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AnyUsize(usize);

#[verin::domain(index_below(4), widens_to(SmallUsize, AnyUsize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QuadIndex(usize);

#[verin::domain(0..=3, widens_to(QuadIndex))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ZeroToThree(usize);

#[verin::domain(1..=3, widens_to(QuadIndex))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OneToThree(usize);

#[verin::domain(0..)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NonNegByte(u8);

#[verin::domain(0..=50, widens_to(NonNegByte))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HalfCentury(u8);

#[verin::domain(..=255)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AnyByteAtMost(u8);

#[verin::domain(10.., widens_to(AnyByteAtMost))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AtLeastTenByte(u8);

#[test]
fn complete_numeric_implies_widening_lattice() {
    use verin::{AtLeast, AtMost, IndexBelow, Refined, Within};

    // IndexBelow<4> -> AtMost<10>, AtLeast<0>, Within<0, 10>
    let q = QuadIndex::const_new::<3>();
    let small: SmallUsize = q.widen();
    let any: AnyUsize = q.widen();
    assert_eq!(*small.as_inner(), 3);
    assert_eq!(*any.as_inner(), 3);
    let q_within: Refined<usize, Within<0, 10>> =
        Refined::<usize, IndexBelow<4>>::try_new(3).unwrap().weaken();
    assert_eq!(*q_within.as_inner(), 3);

    // AtMost<3> -> IndexBelow<4> and Within<1, 3> -> IndexBelow<4>
    let z = ZeroToThree::const_new::<3>();
    let z_idx: QuadIndex = z.widen();
    assert_eq!(*z_idx.as_inner(), 3);
    let o = OneToThree::const_new::<2>();
    let o_idx: QuadIndex = o.widen();
    assert_eq!(*o_idx.as_inner(), 2);

    // AtMost<50> -> AtLeast<0> and AtMost<50> -> Within<0, 100>
    let hc = HalfCentury::const_new::<42>();
    let nn: NonNegByte = hc.widen();
    assert_eq!(*nn.as_inner(), 42);
    let hc_within: Refined<u8, Within<0, 100>> =
        Refined::<u8, AtMost<50>>::try_new(42).unwrap().weaken();
    assert_eq!(*hc_within.as_inner(), 42);

    // AtLeast<10> -> AtMost<255> and AtLeast<10> -> Within<0, 255>
    let ten = AtLeastTenByte::const_new::<200>();
    let any_b: AnyByteAtMost = ten.widen();
    assert_eq!(*any_b.as_inner(), 200);
    let ten_within: Refined<u8, Within<0, 255>> =
        Refined::<u8, AtLeast<10>>::try_new(200).unwrap().weaken();
    assert_eq!(*ten_within.as_inner(), 200);
}

#[test]
fn signed_at_most_weakening_matches_direct_construction() {
    use verin::{AtLeast, AtMost, Refined, Within};

    for raw in i8::MIN..=i8::MAX {
        let src = Refined::<i8, AtMost<3>>::try_new(raw);
        assert_eq!(src.is_ok(), raw <= 3, "{raw}");
        if let Ok(val) = src {
            let lower: Refined<i8, AtLeast<-128>> = val.weaken();
            let bounded: Refined<i8, Within<-128, 3>> = val.weaken();
            assert_eq!(lower, Refined::try_new(raw).unwrap());
            assert_eq!(bounded, Refined::try_new(raw).unwrap());
        }
    }
}

#[test]
fn closed_set_error_and_err_variants_and_multi_widens_to_collisions() {
    use core::str::FromStr;

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    enum Severity {
        #[verin(wire = "warn")]
        Warn,
        #[verin(wire = "error")]
        Error,
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    enum Outcome {
        #[verin(wire = "ok")]
        Ok,
        #[verin(wire = "err")]
        Err,
    }

    mod left {
        #[verin::domain(1..=100)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Limit(u16);
    }
    mod right {
        #[verin::domain(0..=200)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Limit(u16);
    }

    #[verin::domain(0..=300)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[allow(non_camel_case_types)]
    struct r#type(u16);

    #[verin::domain(10..=20, widens_to(left::Limit, right::Limit, r#type))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Narrow(u16);

    for (val, wire) in [(Severity::Warn, "warn"), (Severity::Error, "error")] {
        // data -> string -> data and string -> data -> string
        let printed = val.to_string();
        assert_eq!(printed, wire);
        assert_eq!(Severity::try_from(printed.as_str()).unwrap(), val);
        assert_eq!(Severity::from_str(&printed).unwrap().to_string(), wire);
    }
    for (val, wire) in [(Outcome::Ok, "ok"), (Outcome::Err, "err")] {
        let printed = val.to_string();
        assert_eq!(printed, wire);
        assert_eq!(Outcome::try_from(printed.as_str()).unwrap(), val);
        assert_eq!(Outcome::from_str(&printed).unwrap().to_string(), wire);
    }

    for raw in 10_u16..=20 {
        let n = Narrow::try_new(raw).unwrap();
        let l: left::Limit = n.widen();
        let r: right::Limit = right::Limit::from(n);
        let t: r#type = n.widen_to_type();
        assert_eq!(*l.as_inner(), raw);
        assert_eq!(*r.as_inner(), raw);
        assert_eq!(*t.as_inner(), raw);
    }
}

#[test]
fn non_excluding_bounds_retain_their_error_variants() {
    #[verin::domain(0..=255)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Octet(u8);

    for raw in 0_u8..=255 {
        assert_eq!(*Octet::try_new(raw).unwrap().as_inner(), raw);
        assert_eq!(*NonNegByte::try_new(raw).unwrap().as_inner(), raw);
        assert_eq!(*AnyByteAtMost::try_new(raw).unwrap().as_inner(), raw);
    }
    let _ = |error: OctetError| match error {
        OctetError::BelowMin { value } | OctetError::AboveMax { value } => value,
    };
    let _ = |NonNegByteError::BelowMin { value }: NonNegByteError| value;
    let _ = |AnyByteAtMostError::AboveMax { value }: AnyByteAtMostError| value;
}

#[test]
fn canonical_error_enums_omit_unreachable_arms_across_carriers() {
    #[verin::domain(1..=255)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Channel(u8);

    #[verin::domain(-128..=0)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NonPositiveI8(i8);

    #[verin::domain(0..=127)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NonNegativeI8(i8);

    #[verin::domain(0ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct WaitBudget(core::time::Duration);

    #[verin::domain(chars(1..=2), non_empty)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Short(String);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PinnedModel {
        #[verin(0..=100)]
        pct: u8,
        #[verin(1..=255)]
        ch: u8,
    }

    // Exhaustive matches prove no unreachable AboveMax / BelowMin / Empty variants exist.
    for raw in 0_u8..=255 {
        match Channel::try_new(raw) {
            Ok(v) => assert_eq!(*v.as_inner(), raw),
            Err(ChannelError::BelowMin { value }) => assert_eq!(value, 0),
        }
    }
    for raw in i8::MIN..=i8::MAX {
        match NonPositiveI8::try_new(raw) {
            Ok(v) => assert!(*v.as_inner() <= 0),
            Err(NonPositiveI8Error::AboveMax { value }) => assert!(value > 0),
        }
        match NonNegativeI8::try_new(raw) {
            Ok(v) => assert!(*v.as_inner() >= 0),
            Err(NonNegativeI8Error::BelowMin { value }) => assert!(value < 0),
        }
    }
    match WaitBudget::try_new(core::time::Duration::from_secs(6)).unwrap_err() {
        WaitBudgetError::AboveMax { value } => {
            assert_eq!(value, core::time::Duration::from_secs(6));
        }
    }
    assert!(WaitBudget::try_new(core::time::Duration::ZERO).is_ok());

    for raw in ["", "a", "é🦀", "abc"] {
        match Short::try_from(raw) {
            Ok(v) => assert!((1..=2).contains(&v.as_str().chars().count())),
            Err(ShortError::CharLen { actual }) => assert!(actual == 0 || actual > 2),
        }
    }

    let pct_err = PinnedModel::try_new(101, 1).unwrap_err();
    let pct_tag = match pct_err {
        PinnedModelError::Pct(verin::AboveMax { value }) => ("pct", value),
        PinnedModelError::Ch(verin::BelowMin { value }) => ("ch", value),
    };
    assert_eq!(pct_tag, ("pct", 101));

    let ch_err = PinnedModel::try_new(50, 0).unwrap_err();
    let ch_tag = match ch_err {
        PinnedModelError::Pct(verin::AboveMax { value }) => ("pct", value),
        PinnedModelError::Ch(verin::BelowMin { value }) => ("ch", value),
    };
    assert_eq!(ch_tag, ("ch", 0));
}

#[test]
fn total_map_preserves_value_covariance_and_try_map_revalidates_carrier() {
    use core::any::TypeId;
    use core::marker::PhantomData;

    use verin::{Predicate, Refined, TotalMap};

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum Side {
        #[verin(wire = "left")]
        Left,
        #[verin(wire = "right")]
        Right,
    }

    fn shorten_values<'a>(m: TotalMap<Side, &'static str>) -> TotalMap<Side, &'a str> {
        m
    }

    #[derive(Clone, Copy, Value)]
    struct Tag<F>(PhantomData<fn() -> F>);

    struct OnlyForAll;
    impl<F: 'static> Predicate<Tag<F>> for OnlyForAll {
        type Error = ();
        fn check(_: &Tag<F>) -> Result<(), ()> {
            if TypeId::of::<F>() == TypeId::of::<fn(&str)>() { Ok(()) } else { Err(()) }
        }
    }

    type TargetRefined = Refined<Tag<fn(&'static str)>, OnlyForAll>;

    let static_map = TotalMap::<Side, &'static str>::from_fn(Side::as_str);
    let local = String::from("probe");
    let shortened: TotalMap<Side, &str> = shorten_values(static_map);
    assert_eq!(*shortened.get(Side::Left), "left");
    assert_eq!(*shortened.get(Side::Right), "right");
    assert_ne!(local, "");

    let ok = Refined::<Tag<fn(&str)>, OnlyForAll>::try_new(Tag(PhantomData)).unwrap();
    let same: Refined<Tag<fn(&str)>, OnlyForAll> = ok;
    let rechecked: Result<TargetRefined, ()> = same.try_map(|_| Tag(PhantomData));
    assert!(rechecked.is_err());
}

#[test]
fn named_const_bounds_work_across_numeric_and_index_domains() {
    const MIN_PLACES: u16 = 2;
    const MAX_PLACES: u16 = 12;
    const MAX_SLOTS: usize = 4;

    #[verin::domain(1..=MAX_PLACES)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PlaceId(u16);

    #[verin::domain(MIN_PLACES..=MAX_PLACES)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct BandedPlace(u16);

    #[verin::domain(..=MAX_PLACES)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AtMostPlace(u16);

    #[verin::domain(MIN_PLACES..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AtLeastPlace(u16);

    #[verin::domain(index_below(MAX_SLOTS))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SlotIdx(usize);

    assert_eq!(PlaceId::const_new::<1>().into_inner(), 1);
    assert_eq!(PlaceId::const_new::<MAX_PLACES>().into_inner(), MAX_PLACES);
    assert!(PlaceId::try_new(0).is_err());
    assert!(PlaceId::try_new(MAX_PLACES + 1).is_err());

    assert_eq!(BandedPlace::const_new::<MIN_PLACES>().into_inner(), MIN_PLACES);
    assert!(BandedPlace::try_new(1).is_err());
    assert!(BandedPlace::try_new(13).is_err());

    assert_eq!(AtMostPlace::try_new(0).unwrap().into_inner(), 0);
    assert!(AtMostPlace::try_new(13).is_err());
    assert!(AtLeastPlace::try_new(1).is_err());
    assert_eq!(AtLeastPlace::try_new(2).unwrap().into_inner(), 2);

    let arr = [10_u8, 20, 30, 40];
    let slot = SlotIdx::const_new::<3>();
    assert_eq!(*slot.get_from(&arr), 40);
    assert!(SlotIdx::try_new(MAX_SLOTS).is_err());

    #[cfg(feature = "serde")]
    {
        let p = PlaceId::const_new::<5>();
        assert_eq!(serde_json::from_str::<PlaceId>("5").unwrap(), p);
        assert!(serde_json::from_str::<PlaceId>("13").is_err());
    }

    #[cfg(feature = "schemars")]
    {
        let s = serde_json::to_value(schemars::schema_for!(PlaceId)).unwrap();
        assert_eq!(s["minimum"], 1);
        assert_eq!(s["maximum"], 12);
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

        let make_runner = || {
            TestRunner::new_with_rng(
                Config {
                    cases: 32,
                    max_local_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                },
                TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]),
            )
        };
        let place_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<PlaceId>(), |p| {
                place_calls.set(place_calls.get() + 1);
                prop_assert!((1..=MAX_PLACES).contains(p.as_inner()));
                Ok(())
            })
            .unwrap();
        assert_eq!(place_calls.get(), 32);
        let slot_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<SlotIdx>(), |s| {
                slot_calls.set(slot_calls.get() + 1);
                prop_assert!(*s.as_inner() < MAX_SLOTS);
                Ok(())
            })
            .unwrap();
        assert_eq!(slot_calls.get(), 32);
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn nonzero_carriers_preserve_niche_and_exclude_zero_across_all_surfaces() {
    use core::num::{NonZero, NonZeroI8, NonZeroI32, NonZeroU8};

    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NonZeroPercent(NonZeroU8);

    #[verin::domain(1024..=65_535)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NonZeroPort(NonZero<u16>);

    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NonZeroDelta(NonZeroI8);

    #[verin::domain(..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NonZeroSignedAtMost(NonZero<i16>);

    #[verin::domain(-10..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NonZeroSignedAtLeast(NonZeroI32);

    const HALF: NonZeroPercent = NonZeroPercent::const_new::<50>();
    const HTTP_ALT: NonZeroPort = NonZeroPort::const_new::<8080>();
    const NEG_STEP: NonZeroDelta = NonZeroDelta::const_new::<-5>();
    const POS_STEP: NonZeroDelta = NonZeroDelta::const_new::<5>();

    // Niche layout preservation: Option<Domain> stays the exact size of the carrier.
    assert_eq!(core::mem::size_of::<Option<NonZeroPercent>>(), core::mem::size_of::<NonZeroU8>());
    assert_eq!(core::mem::size_of::<Option<NonZeroPort>>(), core::mem::size_of::<NonZero<u16>>());
    assert_eq!(core::mem::size_of::<Option<NonZeroDelta>>(), core::mem::size_of::<NonZeroI8>());

    // Auto-canonicalization: 1..=100 on NonZeroU8 omits BelowMin; 1024..=65535 omits AboveMax.
    let pct_err = NonZeroPercent::try_new(NonZeroU8::new(101).unwrap()).unwrap_err();
    let NonZeroPercentError::AboveMax { value } = pct_err;
    assert_eq!(value.get(), 101);

    let port_err = NonZeroPort::try_new(NonZero::<u16>::new(80).unwrap()).unwrap_err();
    let NonZeroPortError::BelowMin { value } = port_err;
    assert_eq!(value.get(), 80);

    // Compile-time const_new takes the underlying primitive integer and checks bounds + non-zero.
    assert_eq!(HALF.into_inner().get(), 50);
    assert_eq!(HTTP_ALT.as_inner().get(), 8080);
    assert_eq!(NEG_STEP.into_inner().get(), -5);
    assert_eq!(POS_STEP.into_inner().get(), 5);

    // FromStr and Display round-trip and reject "0" at parse stage.
    assert_eq!(HALF.to_string(), "50");
    assert_eq!("50".parse::<NonZeroPercent>().unwrap(), HALF);
    assert!(matches!("0".parse::<NonZeroPercent>(), Err(verin::ParseError::Parse(_))));
    assert!(matches!("101".parse::<NonZeroPercent>(), Err(verin::ParseError::Domain(_))));
    assert!(matches!("0".parse::<NonZeroDelta>(), Err(verin::ParseError::Parse(_))));
    assert_eq!("-5".parse::<NonZeroDelta>().unwrap(), NEG_STEP);

    assert!(NonZeroSignedAtMost::try_new(NonZero::<i16>::new(-1).unwrap()).is_ok());
    assert!(NonZeroSignedAtMost::try_new(NonZero::<i16>::new(11).unwrap()).is_err());
    assert!(NonZeroSignedAtLeast::try_new(NonZeroI32::new(-10).unwrap()).is_ok());
    assert!(NonZeroSignedAtLeast::try_new(NonZeroI32::new(-11).unwrap()).is_err());

    // Schema algebra: NonZeroU8 -> IntInterval { 1, 100 }; NonZeroI8 spanning 0 -> NonZeroIntInterval.
    assert_eq!(NonZeroPercent::schema(), verin::Schema::IntInterval { min: 1, max: 100 });
    assert_eq!(NonZeroDelta::schema(), verin::Schema::NonZeroIntInterval { min: -5, max: 5 });

    #[cfg(feature = "serde")]
    {
        assert_eq!(serde_json::to_string(&HALF).unwrap(), "50");
        assert_eq!(serde_json::from_str::<NonZeroPercent>("50").unwrap(), HALF);
        assert!(serde_json::from_str::<NonZeroPercent>("0").is_err());
        assert!(serde_json::from_str::<NonZeroPercent>("101").is_err());

        assert_eq!(serde_json::to_string(&NEG_STEP).unwrap(), "-5");
        assert_eq!(serde_json::from_str::<NonZeroDelta>("-5").unwrap(), NEG_STEP);
        assert!(serde_json::from_str::<NonZeroDelta>("0").is_err());
        assert!(serde_json::from_str::<NonZeroDelta>("6").is_err());
    }

    #[cfg(feature = "schemars")]
    {
        use std::collections::BTreeMap;

        #[verin::domain(len_entries(0..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DeltaMap(BTreeMap<NonZeroDelta, u8>);

        let pct_schema = serde_json::to_value(schemars::schema_for!(NonZeroPercent)).unwrap();
        assert_eq!(pct_schema["type"], "integer");
        assert_eq!(pct_schema["minimum"], 1);
        assert_eq!(pct_schema["maximum"], 100);
        assert!(pct_schema.get("not").is_none());

        let delta_schema = serde_json::to_value(schemars::schema_for!(NonZeroDelta)).unwrap();
        assert_eq!(delta_schema["type"], "integer");
        assert_eq!(delta_schema["minimum"], -5);
        assert_eq!(delta_schema["maximum"], 5);
        assert_eq!(delta_schema["not"]["const"], 0);

        let compiled = jsonschema::validator_for(&delta_schema).unwrap();
        for v in [-5_i64, -1, 1, 5] {
            assert!(compiled.is_valid(&serde_json::json!(v)), "expected valid: {v}");
        }
        for bad in [-6_i64, 0, 6] {
            assert!(!compiled.is_valid(&serde_json::json!(bad)), "expected invalid: {bad}");
        }

        let map_schema = serde_json::to_value(schemars::schema_for!(DeltaMap)).unwrap();
        let map_validator = jsonschema::validator_for(&map_schema).unwrap();
        assert!(map_validator.is_valid(&serde_json::json!({"-1": 1, "1": 2})));
        assert!(!map_validator.is_valid(&serde_json::json!({"0": 1})));
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

        verin::testing::assert_boundaries::<NonZeroPercent>();
        verin::testing::assert_boundaries::<NonZeroPort>();
        verin::testing::assert_boundaries::<NonZeroDelta>();
        verin::testing::assert_boundaries::<NonZeroSignedAtMost>();
        verin::testing::assert_boundaries::<NonZeroSignedAtLeast>();

        let make_runner = || {
            TestRunner::new_with_rng(
                Config {
                    cases: 64,
                    max_local_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                },
                TestRng::from_seed(RngAlgorithm::ChaCha, &[13; 32]),
            )
        };
        let pct_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<NonZeroPercent>(), |p| {
                pct_calls.set(pct_calls.get() + 1);
                prop_assert!((1..=100).contains(&p.as_inner().get()));
                Ok(())
            })
            .unwrap();
        assert_eq!(pct_calls.get(), 64);
        let delta_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<NonZeroDelta>(), |d| {
                delta_calls.set(delta_calls.get() + 1);
                let v = d.as_inner().get();
                prop_assert!((-5..=5).contains(&v) && v != 0);
                Ok(())
            })
            .unwrap();
        assert_eq!(delta_calls.get(), 64);
        let at_most_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<NonZeroSignedAtMost>(), |v| {
                at_most_calls.set(at_most_calls.get() + 1);
                let n = v.as_inner().get();
                prop_assert!(n <= 10 && n != 0);
                Ok(())
            })
            .unwrap();
        assert_eq!(at_most_calls.get(), 64);
    }
}

/// Regression test (`L116`): aliased `NonZero*` carriers and shadowed `NonZero*`
/// integer type names both compile and support `try_new` and `const_new`.
#[test]
fn aliased_and_shadowed_nonzero_const_new_and_runtime() {
    use core::num::{
        NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
        NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize,
    };

    type NzU8 = NonZeroU8;
    type NzU16 = NonZeroU16;
    type NzU32 = NonZeroU32;
    type NzU64 = NonZeroU64;
    type NzUsize = NonZeroUsize;
    type NzI8 = NonZeroI8;
    type NzI16 = NonZeroI16;
    type NzI32 = NonZeroI32;
    type NzI64 = NonZeroI64;
    type NzI128 = NonZeroI128;
    type NzIsize = NonZeroIsize;

    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzU8(NzU8);
    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzU16(NzU16);
    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzU32(NzU32);
    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzU64(NzU64);
    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzUsize(NzUsize);
    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzI8(NzI8);
    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzI16(NzI16);
    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzI32(NzI32);
    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzI64(NzI64);
    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzI128(NzI128);
    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomNzIsize(NzIsize);

    mod shadowed {
        type NonZeroI8 = i8;
        type NonZeroU8 = u8;

        #[verin::domain(-5..=5)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ShadowSigned(NonZeroI8);

        #[verin::domain(2..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ShadowUnsigned(NonZeroU8);
    }

    assert_eq!(DomNzU8::const_new::<42>().as_inner().get(), 42);
    assert_eq!(DomNzU16::const_new::<42>().as_inner().get(), 42);
    assert_eq!(DomNzU32::const_new::<42>().as_inner().get(), 42);
    assert_eq!(DomNzU64::const_new::<42>().as_inner().get(), 42);
    assert_eq!(DomNzUsize::const_new::<42>().as_inner().get(), 42);
    assert_eq!(DomNzI8::const_new::<-3>().as_inner().get(), -3);
    assert_eq!(DomNzI16::const_new::<-3>().as_inner().get(), -3);
    assert_eq!(DomNzI32::const_new::<-3>().as_inner().get(), -3);
    assert_eq!(DomNzI64::const_new::<-3>().as_inner().get(), -3);
    assert_eq!(DomNzI128::const_new::<-3>().as_inner().get(), -3);
    assert_eq!(DomNzIsize::const_new::<-3>().as_inner().get(), -3);

    assert_eq!(DomNzU8::try_new(NonZeroU8::new(7).unwrap()).unwrap().as_inner().get(), 7);
    assert_eq!(DomNzI8::try_new(NonZeroI8::new(-2).unwrap()).unwrap().as_inner().get(), -2);

    assert_eq!(*shadowed::ShadowSigned::const_new::<0>().as_inner(), 0);
    assert_eq!(*shadowed::ShadowSigned::const_new::<-5>().as_inner(), -5);
    assert_eq!(*shadowed::ShadowSigned::try_new(0).unwrap().as_inner(), 0);
    assert!(shadowed::ShadowSigned::try_new(6).is_err());

    assert_eq!(*shadowed::ShadowUnsigned::const_new::<5>().as_inner(), 5);
    assert_eq!(*shadowed::ShadowUnsigned::try_new(2).unwrap().as_inner(), 2);
    assert!(shadowed::ShadowUnsigned::try_new(0).is_err());
}

/// Widening under a caller lint that generated code cannot relax.
#[forbid(unreachable_pub)]
#[allow(non_camel_case_types)]
pub mod widening {
    mod __verin_widen_seal_amount {}

    /// First declared target.
    #[verin::domain(1..=8)]
    #[derive(Debug, Clone, Copy)]
    pub struct WideA(u8);

    /// Second declared target.
    #[verin::domain(1..=7)]
    #[derive(Debug, Clone, Copy)]
    pub struct WideB(u8);

    /// Public owner sharing a folded name with a private owner.
    #[verin::domain(1..=4, widens_to(WideA, WideB))]
    #[derive(Debug, Clone, Copy)]
    pub struct Amount(u8);

    #[verin::domain(1..=4, widens_to(WideA, WideB))]
    #[derive(Debug, Clone, Copy)]
    struct amount(u8);

    #[test]
    fn widen() {
        #[verin::domain(1..=4, widens_to(WideA))]
        #[derive(Debug, Clone, Copy)]
        struct Single(u8);

        #[verin::domain(1..=4, widens_to(WideA, WideB))]
        #[derive(Debug, Clone, Copy)]
        struct UserId(u8);

        #[verin::domain(1..=4, widens_to(WideA, WideB))]
        #[derive(Debug, Clone, Copy)]
        struct User_id(u8);

        #[verin::domain(1..=8)]
        #[derive(Debug, Clone, Copy)]
        struct __VerinWidenTargetForOdd(u8);

        #[verin::domain(1..=4, widens_to(WideA, __VerinWidenTargetForOdd))]
        #[derive(Debug, Clone, Copy)]
        struct Odd(u8);

        assert_eq!(Single::const_new::<1>().widen().into_inner(), 1);
        macro_rules! check {
            ($owner:ident) => {{
                let value = $owner::const_new::<3>();
                assert_eq!(value.widen::<WideA>().into_inner(), 3);
                assert_eq!(value.widen::<WideB>().into_inner(), 3);
            }};
        }
        check!(Amount);
        check!(amount);
        check!(UserId);
        check!(User_id);
        let odd = Odd::const_new::<3>();
        assert_eq!(odd.widen::<__VerinWidenTargetForOdd>().into_inner(), 3);
    }
}

#[deny(unreachable_pub)]
#[test]
fn widen_under_deny() {
    use widening::{WideA, WideB};

    #[verin::domain(1..=4, widens_to(WideA))]
    #[derive(Debug, Clone, Copy)]
    struct Single(u8);

    #[verin::domain(1..=4, widens_to(WideA, WideB))]
    #[derive(Debug, Clone, Copy)]
    struct Multi(u8);

    assert_eq!(Single::const_new::<1>().widen().into_inner(), 1);
    assert_eq!(Multi::const_new::<2>().widen::<WideB>().into_inner(), 2);
}

mod carrier_limits {
    use core::time::Duration;

    #[verin::domain(0ms..)]
    #[derive(Debug)]
    struct Wait(Duration);

    #[verin::domain(..=18446744073709551615999999999ns)]
    #[derive(Debug)]
    struct Ceiling(Duration);

    #[verin::domain(1ns..=18446744073709551615999999999ns)]
    #[derive(Debug)]
    struct Positive(Duration);

    #[verin::domain(0ms..=18446744073709551615999999999ns)]
    #[derive(Debug)]
    struct Whole(Duration);

    #[verin::domain(..=18446744073709551615999999998ns)]
    #[derive(Debug)]
    struct Short(Duration);

    #[test]
    fn duration_full_carrier_bounds_keep_error_variants() {
        let _ = WaitError::BelowMin { value: Duration::ZERO };
        let _ = CeilingError::AboveMax { value: Duration::MAX };
        let _ = WholeError::BelowMin { value: Duration::ZERO };
        let _ = WholeError::AboveMax { value: Duration::MAX };
        let tick = Duration::from_nanos(1);
        for raw in [Duration::ZERO, tick, Duration::MAX.checked_sub(tick).unwrap(), Duration::MAX] {
            assert_eq!(Wait::try_new(raw).unwrap().into_inner(), raw);
            assert_eq!(Ceiling::try_new(raw).unwrap().into_inner(), raw);
            assert_eq!(Whole::try_new(raw).unwrap().into_inner(), raw);
            assert_eq!(Positive::try_new(raw).is_ok(), raw >= tick);
            assert_eq!(Short::try_new(raw).is_ok(), raw < Duration::MAX);
        }
        let PositiveError::BelowMin { value } = Positive::try_new(Duration::ZERO).unwrap_err();
        assert_eq!(value, Duration::ZERO);
        let ShortError::AboveMax { value } = Short::try_new(Duration::MAX).unwrap_err();
        assert_eq!(value, Duration::MAX);
    }

    #[test]
    fn duration_domains_report_exact_max_cardinality() {
        use verin::Value;

        #[verin::domain(1ns..=2ns)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct TwoNanos(Duration);

        #[verin::domain(0ns..=0ns)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct ZeroOnly(Duration);

        #[verin::domain(..=2ns)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct AtMostTwoNanos(Duration);

        #[verin::domain(18446744073709551615999999998ns..)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct TopTwoNanos(Duration);

        let full = Duration::MAX.as_nanos() + 1;
        assert_eq!(<Duration as Value>::__VERIN_MAX_CARDINALITY, Some(full));
        assert_eq!(<Wait as Value>::__VERIN_MAX_CARDINALITY, Some(full));
        assert_eq!(<Ceiling as Value>::__VERIN_MAX_CARDINALITY, Some(full));
        assert_eq!(<Whole as Value>::__VERIN_MAX_CARDINALITY, Some(full));
        assert_eq!(<Positive as Value>::__VERIN_MAX_CARDINALITY, Some(Duration::MAX.as_nanos()));
        assert_eq!(<Short as Value>::__VERIN_MAX_CARDINALITY, Some(Duration::MAX.as_nanos()));
        assert_eq!(<TwoNanos as Value>::__VERIN_MAX_CARDINALITY, Some(2));
        assert_eq!(<ZeroOnly as Value>::__VERIN_MAX_CARDINALITY, Some(1));
        assert_eq!(<AtMostTwoNanos as Value>::__VERIN_MAX_CARDINALITY, Some(3));
        assert_eq!(<TopTwoNanos as Value>::__VERIN_MAX_CARDINALITY, Some(2));
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn pointer_sized_ranges_only_drop_unsigned_literal_floor() {
        use verin::{AtMost, DomainType, RangeError, Within};

        #[verin::domain(0..=18446744073709551615)]
        #[derive(Debug)]
        struct Full(usize);
        #[verin::domain(1..=18446744073709551615)]
        #[derive(Debug)]
        struct Count(usize);
        #[verin::domain(-9223372036854775808..=0)]
        #[derive(Debug)]
        struct NonPositive(isize);
        #[verin::domain(0..=9223372036854775807)]
        #[derive(Debug)]
        struct NonNegative(isize);

        #[verin::model]
        #[derive(Debug)]
        struct Limits {
            #[verin(0..=18446744073709551615)]
            all: usize,
            #[verin(1..=18446744073709551615)]
            count: usize,
            #[verin(-9223372036854775808..=0)]
            offset: isize,
        }

        const CAP: usize = 100;
        #[verin::domain(0..=CAP)]
        #[derive(Debug)]
        struct Named(usize);
        #[verin::domain(0..=100)]
        #[derive(Debug)]
        struct Written(usize);

        fn assert_predicate<P, D: DomainType<Predicate = P>>() {}
        assert_predicate::<AtMost<{ usize::MAX as i128 }>, Full>();
        assert_predicate::<Within<0, 100>, Named>();
        assert_predicate::<AtMost<100>, Written>();
        assert_predicate::<Within<1, { usize::MAX as i128 }>, Count>();
        assert_predicate::<Within<{ isize::MIN as i128 }, 0>, NonPositive>();
        assert_predicate::<Within<0, { isize::MAX as i128 }>, NonNegative>();
        let _ = LimitsError::All(verin::AboveMax { value: usize::MAX });
        for n in [0, 1, usize::MAX] {
            assert!(Full::try_new(n).is_ok());
            assert_eq!(Count::try_new(n).is_ok(), n > 0);
        }
        for n in [isize::MIN, -1, 0, 1, isize::MAX] {
            assert_eq!(NonPositive::try_new(n).is_ok(), n <= 0);
            assert_eq!(NonNegative::try_new(n).is_ok(), n >= 0);
        }
        let limits = Limits::try_new(usize::MAX, usize::MAX, isize::MIN).unwrap();
        assert_eq!(*limits.all(), usize::MAX);
        assert_eq!(*limits.count(), usize::MAX);
        assert_eq!(*limits.offset(), isize::MIN);
        assert!(matches!(
            Limits::try_new(0, 0, 0),
            Err(LimitsError::Count(RangeError::BelowMin { value: 0 }))
        ));
        assert!(matches!(
            Limits::try_new(0, 1, 1),
            Err(LimitsError::Offset(RangeError::AboveMax { value: 1 }))
        ));
    }

    #[cfg(feature = "proptest")]
    #[test]
    fn duration_bounds_match_rust_comparisons() {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
        .run(&(any::<u64>(), 0..1_000_000_000u32), |(seconds, nanos)| {
            let raw = Duration::new(seconds, nanos);
            prop_assert_eq!(Wait::try_new(raw).unwrap().into_inner(), raw);
            prop_assert_eq!(Ceiling::try_new(raw).unwrap().into_inner(), raw);
            prop_assert_eq!(Positive::try_new(raw).is_ok(), !raw.is_zero());
            prop_assert_eq!(Short::try_new(raw).is_ok(), raw != Duration::MAX);
            Ok(())
        })
        .unwrap();
    }
}

mod verus_try_from_pairs {
    use super::TestTier::{Basic, Pro};
    use verin::{TotalMap, TotalMapError};

    #[test]
    fn first_duplicate_in_input_order() {
        for (a, b) in [(Basic, Pro), (Pro, Basic)] {
            for (third, last) in [(a, b), (b, a)] {
                let pairs = vec![(a, 1), (b, 2), (third, 3), (last, 4)];
                let expected = Err(TotalMapError::DuplicateKey(third));
                assert_eq!(TotalMap::try_new(pairs.clone()), expected);
                assert_eq!(TotalMap::verus_try_from_pairs(pairs), expected);
            }
            assert_eq!(TotalMap::verus_try_from_pairs(vec![(b, 2), (a, 1)]).unwrap()[a], 1);
        }
    }
}

mod typed_constants {
    type Byte = u8;
    type Port = core::num::NonZeroU8;
    type Offset = i16;
    type Index = usize;

    #[verin::domain(1..=100, const_param(u8))]
    #[derive(Debug)]
    struct Percent(Byte);
    #[verin::domain(1..=100, const_param(u8))]
    #[derive(Debug)]
    struct Service(Port);
    #[verin::domain(-10..=10, const_param(i16))]
    #[derive(Debug)]
    struct Shift(Offset);
    #[verin::domain(index_below(3), const_param(usize))]
    #[derive(Debug)]
    struct Slot(Index);
    #[verin::domain(1..=100)]
    #[derive(Debug)]
    struct Wide(Byte);
    #[verin::domain(1..=100, const_param(u16))]
    #[derive(Debug)]
    struct Override(u8);
    #[verin::domain(1..=4, const_param(i16))]
    #[derive(Debug)]
    struct Narrow(i8);
    #[verin::domain(-4..=4, const_param(i8))]
    #[derive(Debug)]
    struct NonZero(core::num::NonZeroI8);

    mod tests {
        mod const_new {
            use super::super::*;

            #[test]
            fn accepts_typed_constants_and_literals() {
                const N: Byte = 50;
                const INPUT: u16 = 50;
                const HALF: Percent = Percent::const_new::<N>();
                const NEG: Offset = -10;
                const LAST: Index = 2;
                const BIG: i128 = 50;
                assert_eq!(HALF.into_inner(), N);
                assert_eq!(
                    Override::const_new::<INPUT>().into_inner(),
                    u8::try_from(INPUT).unwrap()
                );
                assert_eq!(Narrow::const_new::<1i16>().into_inner(), 1);
                assert_eq!(
                    NonZero::const_new::<1i8>().into_inner(),
                    core::num::NonZeroI8::new(1).unwrap()
                );
                assert_eq!(Service::const_new::<N>().into_inner(), Port::new(N).unwrap());
                assert_eq!(Shift::const_new::<NEG>().into_inner(), NEG);
                assert_eq!(Slot::const_new::<LAST>().into_inner(), LAST);
                assert_eq!(Wide::const_new::<BIG>().into_inner(), N);
                assert_eq!(Percent::const_new::<100>().into_inner(), 100);
                assert_eq!(
                    super::super::super::AutoCanonicalPercent::const_new::<N>().into_inner(),
                    N
                );
                assert!(Percent::try_new(101).is_err());
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod const_new {
            use super::super::*;
            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn agrees_with_primitive_bounds() {
                const LOW: Byte = 1;
                const HIGH: Byte = 100;
                TestRunner::new(Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&any::<u8>(), |n| {
                    let expected = (1..=100).contains(&n);
                    prop_assert_eq!(Percent::try_new(n).is_ok(), expected);
                    let lo = Percent::const_new::<LOW>().into_inner();
                    let hi = Service::const_new::<HIGH>().into_inner().get();
                    prop_assert_eq!((lo..=hi).contains(&n), expected);
                    Ok(())
                })
                .unwrap();
            }
        }
    }
}

mod hash {
    use std::hash::{Hash, Hasher};
    use verin::{AtLeast, Refined};

    #[derive(Default)]
    struct Recorder(Vec<Vec<u8>>);

    impl Hasher for Recorder {
        fn finish(&self) -> u64 {
            0
        }

        fn write(&mut self, bytes: &[u8]) {
            self.0.push(bytes.to_vec());
        }
    }

    fn writes(value: &impl Hash) -> Vec<Vec<u8>> {
        let mut recorder = Recorder::default();
        value.hash(&mut recorder);
        recorder.0
    }

    fn runner() -> proptest::test_runner::TestRunner {
        use proptest::test_runner::{Config, TestRunner};
        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    fn refined(value: u8) {
        let wrapped = Refined::<u8, AtLeast<0>>::try_new(value).unwrap();
        assert_eq!(writes(&wrapped), writes(&value));
    }

    #[test]
    fn refined_hashes_only_the_value() {
        refined(17);
    }

    #[test]
    fn refined_matches_raw_hash_input() {
        runner()
            .run(&(0..=u8::MAX), |value| {
                refined(value);
                Ok(())
            })
            .unwrap();
    }

    fn map([a, b]: [u8; 2]) {
        use super::TestTier::{Basic, Pro};
        let map = verin::TotalMap::try_new([(Pro, b), (Basic, a)]).unwrap();
        assert_eq!(writes(&map), writes(&[a, b]));
    }

    #[test]
    fn map_hashes_both_values_in_declaration_order() {
        map([17, 231]);
    }

    #[test]
    fn map_matches_slice_hash_input() {
        runner()
            .run(&proptest::prelude::any::<[u8; 2]>(), |values| {
                map(values);
                Ok(())
            })
            .unwrap();
    }
}

mod nonzero {
    use core::num::NonZeroI8;
    use verin::{AtLeast, AtMost, Refined, Within};

    #[verin::domain(-4..=-1)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Target(NonZeroI8);

    #[verin::domain(-3..=0, widens_to(Target))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Source(NonZeroI8);

    fn check(raw: i8) {
        let Some(value) = NonZeroI8::new(raw) else { return };
        let source = Source::try_new(value);
        assert_eq!(source.is_ok(), (-3..=-1).contains(&raw));
        if let Ok(source) = source {
            assert_eq!(source.widen(), Target::try_new(value).unwrap());
        }

        macro_rules! check_edge {
            ($from:ty, $to:ty, $accepts:expr) => {{
                let source = Refined::<NonZeroI8, $from>::try_new(value);
                assert_eq!(source.is_ok(), $accepts);
                if let Ok(source) = source {
                    let wide: Refined<NonZeroI8, $to> = source.weaken();
                    assert_eq!(wide.into_inner(), value);
                    assert!(Refined::<NonZeroI8, $to>::try_new(value).is_ok());
                }
            }};
        }
        check_edge!(Within<0, 2>, Within<1, 3>, (1..=2).contains(&raw));
        check_edge!(Within<-2, 0>, Within<-3, -1>, (-2..=-1).contains(&raw));
        check_edge!(Within<0, 2>, AtLeast<1>, (1..=2).contains(&raw));
        check_edge!(Within<-2, 0>, AtMost<-1>, (-2..=-1).contains(&raw));
        check_edge!(AtLeast<0>, AtLeast<1>, raw > 0);
        check_edge!(AtMost<0>, AtMost<-1>, raw < 0);
        check_edge!(AtLeast<0>, Within<1, 127>, raw > 0);
        check_edge!(AtMost<0>, Within<-128, -1>, raw < 0);
    }

    mod tests {
        mod weaken {
            #[test]
            fn excludes_only_zero() {
                (i8::MIN..=i8::MAX).for_each(super::super::check);
            }
        }
    }

    mod proptests {
        mod weaken {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn preserves_value() {
                let mut runner = TestRunner::new(Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(1i8..=127), |raw| {
                        for value in [raw, -raw, 1, -1] {
                            super::super::check(value);
                        }
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[test]
fn refused_path_roots_are_described_as_a_slash_or_drive_prefix() {
    #[verin::domain(normal_relative_path, no_proptest)]
    #[derive(Debug)]
    struct UploadPath(String);

    for raw in ["/notes.txt", "C:/notes.txt", "C:notes.txt"] {
        let error = UploadPath::try_new(raw.to_owned()).unwrap_err();

        assert_eq!(error.to_string(), "path must not start with `/` or a Windows drive prefix");
        assert_eq!(error.to_string(), verin::PathError::AbsoluteRoot.to_string());
    }
}

#[test]
fn integer_alias_named_decimal_supports_closed_and_one_sided_ranges() {
    type Decimal = u8;

    #[verin::domain(0..=9)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Digit(Decimal);

    #[verin::domain(..=9)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MaxDigit(Decimal);

    #[verin::domain(1..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PosDigit(Decimal);

    #[verin::domain(0..=9, const_param(u8))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ConstDigit(Decimal);

    assert_eq!(*Digit::try_new(0).unwrap().as_inner(), 0);
    assert_eq!(*Digit::try_new(9).unwrap().as_inner(), 9);
    assert_eq!(Digit::try_new(10), Err(DigitError::AboveMax { value: 10 }));
    assert_eq!("7".parse::<Digit>().unwrap().into_inner(), 7);
    assert_eq!(*MaxDigit::try_new(9).unwrap().as_inner(), 9);
    assert!(MaxDigit::try_new(10).is_err());
    assert!(PosDigit::try_new(0).is_err());
    assert_eq!(*PosDigit::try_new(1).unwrap().as_inner(), 1);
    assert_eq!(ConstDigit::const_new::<5>().into_inner(), 5);

    #[cfg(feature = "schemars")]
    {
        let schema = schemars::schema_for!(Digit);
        let val = schema.as_value();
        assert_eq!(val["type"], "integer");
        assert_eq!(val["minimum"], 0);
        assert_eq!(val["maximum"], 9);
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        for _ in 0..16 {
            let d = any::<Digit>().new_tree(&mut runner).unwrap().current();
            assert!(*d.as_inner() <= 9);
        }
    }

    #[cfg(feature = "serde")]
    {
        let d: Digit = serde_json::from_str("4").unwrap();
        assert_eq!(d.into_inner(), 4);
        assert!(serde_json::from_str::<Digit>("10").is_err());
    }
}

#[test]
fn suffixed_integer_bounds_support_matching_carriers_shadowed_aliases_and_deprecated_decimal() {
    type AliasI32 = i32;
    type NonZeroU8 = u16;

    #[verin::domain(1u8..=5u8)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MatchingU8(u8);

    #[verin::domain(2u16..=10u16)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MatchingNzU16(core::num::NonZeroU16);

    #[verin::domain(-5i32..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MatchingAlias(AliasI32);

    // Shadowed `type NonZeroU8 = u16` resolves via `IntSuffixCarrier`, not syntactic name.
    #[verin::domain(2u16..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ShadowedCount(NonZeroU8);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SuffixedModel {
        #[verin(2u16..=10)]
        shadowed: NonZeroU8,
        #[verin(-5i32..=5i32)]
        aliased: AliasI32,
    }

    assert_eq!(*MatchingU8::try_new(3).unwrap().as_inner(), 3);
    assert_eq!(
        MatchingNzU16::try_new(core::num::NonZeroU16::new(4).unwrap()).unwrap().as_inner().get(),
        4
    );
    assert_eq!(*MatchingAlias::try_new(-2).unwrap().as_inner(), -2);
    assert_eq!(*ShadowedCount::try_new(5).unwrap().as_inner(), 5);
    let model = SuffixedModel::try_new(5, -2).unwrap();
    assert_eq!(*model.shadowed(), 5);
    assert_eq!(*model.aliased(), -2);

    #[deny(deprecated)]
    {
        #[deprecated]
        type Decimal = u8;

        #[allow(deprecated)]
        #[verin::domain(1u8..=5u8)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct DepDecimalInt(Decimal);

        assert_eq!(*DepDecimalInt::try_new(3).unwrap().as_inner(), 3);
    }
}

#[test]
fn closed_set_domains_report_exact_max_cardinality() {
    assert_eq!(<TestTier as Value>::__VERIN_MAX_CARDINALITY, Some(2));
}

#[test]
fn numeric_domains_report_exact_max_cardinality() {
    use core::num::{NonZeroI8, NonZeroU8};

    const LO: u8 = 2;
    const HI: u8 = 5;
    const LIMIT: usize = 7;

    #[verin::domain(1..=3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Three(u8);

    #[verin::domain(253..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct TopThree(u8);

    #[verin::domain(-2..=2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NonZeroSpan(NonZeroI8);

    #[verin::domain(..=3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SmallNonZero(NonZeroU8);

    #[verin::domain(LO..=HI)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ConstRange(u8);

    #[verin::domain(index_below(LIMIT))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ConstIndex(usize);

    type Decimal = u8;

    #[verin::domain(1..=4)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AliasedDecimalInt(Decimal);

    assert_eq!(<AutoCanonicalPercent as Value>::__VERIN_MAX_CARDINALITY, Some(101));
    assert_eq!(<SignedOffset as Value>::__VERIN_MAX_CARDINALITY, Some(21));
    assert_eq!(<MinPort as Value>::__VERIN_MAX_CARDINALITY, Some(65_531));
    assert_eq!(<TightBand as Value>::__VERIN_MAX_CARDINALITY, Some(11));
    assert_eq!(<TriIndex as Value>::__VERIN_MAX_CARDINALITY, Some(3));
    assert_eq!(<Three as Value>::__VERIN_MAX_CARDINALITY, Some(3));
    assert_eq!(<TopThree as Value>::__VERIN_MAX_CARDINALITY, Some(3));
    assert_eq!(<NonZeroSpan as Value>::__VERIN_MAX_CARDINALITY, Some(4));
    assert_eq!(<SmallNonZero as Value>::__VERIN_MAX_CARDINALITY, Some(3));
    assert_eq!(<ConstRange as Value>::__VERIN_MAX_CARDINALITY, Some(4));
    assert_eq!(<ConstIndex as Value>::__VERIN_MAX_CARDINALITY, Some(7));
    assert_eq!(<AliasedDecimalInt as Value>::__VERIN_MAX_CARDINALITY, Some(4));
    assert_eq!(<ImmutableOrder as Value>::__VERIN_MAX_CARDINALITY, None);
    assert_eq!(<ImmutableState as Value>::__VERIN_MAX_CARDINALITY, None);
}
