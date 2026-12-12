//! Adversarial macro hygiene tests ensuring generated expansions are immune
//! to downstream trait imports, competing extension methods, and name shadows.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::wrong_self_convention,
    dead_code,
    unused_imports
)]

mod trait_import_hijacking {
    use std::borrow::Borrow;
    use std::collections::BTreeMap;
    use std::str::FromStr;

    mod hijack {
        /// Blanket extension trait whose methods deliberately collide with every
        /// inherent or trait method invoked by `verin` macro expansions.
        pub trait HijackExt: Sized {
            fn push<E>(&self, _err: E) {}
            fn is_empty(self) -> bool {
                false
            }
            fn is_some(self) -> bool {
                false
            }
            fn as_str(self) -> &'static str {
                "hi"
            }
            fn as_inner(self) -> &'static u8 {
                &1
            }
            fn as_ref(self) -> &'static u8 {
                &1
            }
            fn borrow(self) -> &'static u8 {
                &1
            }
            fn into_inner(self) -> u8 {
                1
            }
            fn set_in<T>(&self, array: &mut [T; 4], value: T) {
                array[3] = value;
            }
            fn get_from<'a, T>(&self, array: &'a [T; 4]) -> &'a T {
                &array[3]
            }
            fn get_mut_from<'a, T>(&self, array: &'a mut [T; 4]) -> &'a mut T {
                &mut array[3]
            }
            fn checked_add(self, _rhs: usize) -> Option<Self> {
                None
            }
            fn checked_sub(self, _rhs: usize) -> Option<Self> {
                None
            }
            fn try_push<T>(&self, _item: T) -> Result<(), verin::LenError> {
                Ok(())
            }
            fn first(&self) -> &'static u8 {
                &99
            }
            fn last(&self) -> &'static u8 {
                &99
            }
            fn len(&self) -> usize {
                999
            }
            fn as_slice(&self) -> &'static [u8] {
                &[]
            }
            fn as_bytes(&self) -> &'static [u8] {
                &[]
            }
            fn write_str(&self, _s: &str) -> core::fmt::Result {
                Ok(())
            }
            fn map<U, F>(self, _f: F) -> Result<U, ()> {
                Err(())
            }
            fn map_err<U, F>(self, _f: F) -> Result<(), U> {
                Ok(())
            }
            fn ok(self) -> Option<()> {
                None
            }
            fn ok_or_else<E, F>(self, _f: F) -> Result<(), E> {
                Ok(())
            }
            fn parse<T>(&self) -> Result<T, ()> {
                Err(())
            }
            fn unwrap_or<T>(self, other: T) -> T {
                other
            }
            fn is_human_readable(&self) -> bool {
                false
            }
            #[cfg(feature = "serde")]
            fn with_normalization_slack(self) -> verin::StrCap {
                verin::StrCap::Uncapped
            }
            fn intersect(&self, _other: &verin::Schema) -> verin::Schema {
                verin::Schema::Opaque
            }
        }

        impl<T> HijackExt for T {}
    }

    mod decls {
        use std::collections::BTreeMap;

        use super::hijack::HijackExt as _;

        #[verin::domain(1..=100, widens_to(WideScore))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct Score(u8);

        #[verin::domain(0..=200)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct WideScore(u8);

        #[verin::domain(index_below(4))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct Slot(usize);

        #[verin::domain(10ms..=5s)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct Backoff(core::time::Duration);

        #[verin::domain(len(1..=3), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct UniqueIds(Vec<u8>);

        #[verin::domain(len_entries(1..=3))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct SmallMap(BTreeMap<u8, u8>);

        #[verin::domain(normalize(trim, ascii_uppercase), chars(1..=8), borrowed = LabelRef)]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct Label(String);

        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Mode {
            #[verin(wire = "fast")]
            Fast,
            #[verin(wire = "safe")]
            Safe,
        }

        /// Closed-set variants named `Parameters` and `Strategy` must not
        /// collide with `Arbitrary::Parameters` / `Arbitrary::Strategy`.
        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum ArbNames {
            Parameters,
            Strategy,
        }

        #[verin::domain(0.0..=1.0)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Ratio(f64);

        #[verin::domain(finite)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct FiniteF64(f64);

        #[cfg(feature = "decimal")]
        #[verin::domain(0.01..=100.00, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Price(rust_decimal::Decimal);

        #[cfg(feature = "url")]
        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct Endpoint(url::Url);

        #[cfg(feature = "uuid")]
        #[verin::domain(uuid_v4)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct RequestId(uuid::Uuid);

        #[verin::model]
        #[verin::check(Inverted, "lo must be <= hi", Self::ordered)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct Window {
            #[verin(1..=10)]
            lo: u8,
            #[verin(1..=10)]
            hi: u8,
        }

        impl Window {
            fn ordered(&self) -> bool {
                self.lo <= self.hi
            }
        }
    }

    #[test]
    fn generated_methods_and_readers_ignore_competing_trait_imports() {
        #[cfg(feature = "url")]
        use decls::Endpoint;
        #[cfg(feature = "decimal")]
        use decls::Price;
        #[cfg(feature = "uuid")]
        use decls::RequestId;
        use decls::{
            Backoff, FiniteF64, Label, Mode, Ratio, Score, Slot, SmallMap, UniqueIds, Window,
        };
        // Borrow / AsRef / widen on numeric domains.
        let s = Score::try_new(7).unwrap();
        assert_eq!(*<Score as Borrow<u8>>::borrow(&s), 7);
        assert_eq!(*<Score as AsRef<u8>>::as_ref(&s), 7);
        let mut map = BTreeMap::new();
        map.insert(s, "ok");
        assert_eq!(map.get(&7_u8), Some(&"ok"));
        assert_eq!(map.get(&1_u8), None);
        assert_eq!(*s.widen().as_inner(), 7);
        assert_eq!(*Score::from_str("42").unwrap().as_inner(), 42);

        // IndexBelow get_from / get_mut_from / set_in / checked_add / checked_sub.
        let idx = Slot::try_new(0).unwrap();
        let mut arr = [10, 20, 30, 40];
        assert_eq!(*idx.get_from(&arr), 10);
        *idx.get_mut_from(&mut arr) = 11;
        assert_eq!(arr[0], 11);
        idx.set_in(&mut arr, 12);
        assert_eq!(arr, [12, 20, 30, 40]);
        assert_eq!(*idx.checked_add(2).unwrap().as_inner(), 2);
        assert_eq!(*Slot::try_new(2).unwrap().checked_sub(1).unwrap().as_inner(), 1);

        // Duration Borrow / AsRef.
        let d = Backoff::const_from_millis::<50>();
        assert_eq!(
            *<Backoff as Borrow<core::time::Duration>>::borrow(&d),
            core::time::Duration::from_millis(50)
        );
        assert_eq!(
            *<Backoff as AsRef<core::time::Duration>>::as_ref(&d),
            core::time::Duration::from_millis(50)
        );

        // Vec try_push / first / last / AsRef.
        let mut ids = UniqueIds::try_new(vec![1]).unwrap();
        ids.try_push(2).unwrap();
        assert_eq!(ids.as_inner(), &[1, 2]);
        assert_eq!(*ids.first(), 1);
        assert_eq!(*ids.last(), 2);
        assert_eq!(<UniqueIds as AsRef<[u8]>>::as_ref(&ids), &[1, 2]);
        assert!(ids.try_push(2).is_err());

        // Map len / is_empty.
        let sm = SmallMap::try_new(BTreeMap::from([(1, 10)])).unwrap();
        assert_eq!(sm.len(), 1);
        assert!(!sm.is_empty());

        // String domain + borrowed view.
        let lbl = Label::try_new("  abc ".to_owned()).unwrap();
        assert_eq!(lbl.as_str(), "ABC");
        assert_eq!(lbl.as_domain_ref().as_str(), "ABC");
        assert_eq!(format!("{lbl}"), "ABC");

        // ClosedSet Display / AsRef / verus_as_bytes.
        assert_eq!(format!("{}", Mode::Fast), "fast");
        assert_eq!(Mode::Fast.verus_as_bytes(), b"fast");

        // Float / Decimal / URL / UUID.
        assert_eq!(*Ratio::from_str("0.5").unwrap().as_inner(), 0.5);
        assert_eq!(*FiniteF64::from_str("2.5").unwrap().as_inner(), 2.5);
        #[cfg(feature = "decimal")]
        assert_eq!(Price::from_str("12.34").unwrap().as_inner().to_string(), "12.34");
        #[cfg(feature = "url")]
        {
            let ep = Endpoint::from_str("https://example.com/a").unwrap();
            assert_eq!(ep.host_str(), "example.com");
            assert_eq!(<Endpoint as AsRef<str>>::as_ref(&ep), "https://example.com/a");
        }
        #[cfg(feature = "uuid")]
        {
            let id = RequestId::from_str("550e8400-e29b-41d4-a716-446655440000").unwrap();
            assert_eq!(id.as_inner().get_version_num(), 4);
        }

        // Model try_new_all MUST NOT return Ok on invalid input when `push` is hijacked!
        assert!(Window::try_new_all(0, 99).is_err());
        assert!(Window::try_new_all(8, 2).is_err());
        assert!(Window::try_new_all_capped(1, 0, 99).is_err());

        // Serde model deserialization MUST reject duplicates, preserve field names,
        // and reject trailing compact elements even with `is_some` / `as_str` hijacked.
        #[cfg(feature = "serde")]
        {
            let ok: Window = serde_json::from_str(r#"{"lo":2,"hi":8}"#).unwrap();
            assert_eq!((*ok.lo(), *ok.hi()), (2, 8));
            assert!(serde_json::from_str::<Window>(r#"{"lo":2,"lo":3,"hi":8}"#).is_err());
            assert!(serde_json::from_str::<Window>(r#"{"lo":2,"hi":8,"extra":1}"#).is_err());
            let json = serde_json::to_string(&ok).unwrap();
            assert_eq!(json, r#"{"lo":2,"hi":8}"#);
        }
    }
}
