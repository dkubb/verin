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

    let idx = TriIndex::const_new::<1>();
    let mut arr = [10, 20, 30];
    assert_eq!(*idx.get_from(&arr), 20);
    idx.set_in(&mut arr, 42);
    assert_eq!(arr[1], 42);
    *idx.get_mut_from(&mut arr) = 22;
    assert_eq!(arr[1], 22);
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
