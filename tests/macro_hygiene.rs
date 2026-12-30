//! Adversarial macro hygiene tests ensuring generated expansions are immune
//! to downstream trait imports, competing extension methods, and name shadows.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::wrong_self_convention,
    clippy::used_underscore_items,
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
            fn set_in<T>(self, array: &mut [T; 4], value: T) {
                array[3] = value;
            }
            fn get_from<T>(self, array: &[T; 4]) -> &T {
                &array[3]
            }
            fn get_mut_from<T>(self, array: &mut [T; 4]) -> &mut T {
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
            fn first(self) -> Option<u8> {
                Some(99)
            }
            fn last(self) -> Option<u8> {
                Some(99)
            }
            fn as_str_refined(self) -> &'static str {
                "hijacked"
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
            fn is_human_readable(self) -> bool {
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

        /// Competing trait supplying `String::from(&str)` to catch unqualified `String::from`.
        pub trait StringFromHijack {
            fn from(_s: &str) -> String {
                "HIJACKED".to_owned()
            }
        }
        impl StringFromHijack for String {}
    }

    mod decls {
        use std::collections::BTreeMap;

        use super::hijack::{HijackExt as _, StringFromHijack as _};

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
        #[derive(Debug, PartialEq, Eq)]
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

        /// Model with `exec`/`spec` borrowed-field check under hijacked `push`.
        #[verin::model]
        #[verin::check(
            Inverted,
            "lo must be <= hi",
            exec = Self::ordered_fields,
            spec = Self::spec_ordered_fields
        )]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ExecWindow {
            #[verin(1..=10)]
            lo: u8,
            #[verin(1..=10)]
            hi: u8,
        }

        impl ExecWindow {
            #[allow(clippy::trivially_copy_pass_by_ref)]
            fn ordered_fields(lo: &u8, hi: &u8) -> bool {
                *lo <= *hi
            }
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn generated_methods_and_readers_ignore_competing_trait_imports() {
        #[cfg(feature = "url")]
        use decls::Endpoint;
        #[cfg(feature = "decimal")]
        use decls::Price;
        #[cfg(feature = "uuid")]
        use decls::RequestId;
        use decls::{
            Backoff, ExecWindow, FiniteF64, Label, Mode, Ratio, Score, Slot, SmallMap, UniqueIds,
            Window,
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
        let idx = Slot::try_new(1).unwrap();
        let mut arr = [10, 20, 30, 40];
        assert_eq!(*idx.get_from(&arr), 20);
        *idx.get_mut_from(&mut arr) = 21;
        assert_eq!(arr, [10, 21, 30, 40]);
        idx.set_in(&mut arr, 22);
        assert_eq!(arr, [10, 22, 30, 40]);
        assert_eq!(*Slot::try_new(0).unwrap().checked_add(2).unwrap().as_inner(), 2);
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

        // Vec try_push / first / last / AsRef / full owned into_inner.
        let mut ids = UniqueIds::try_new(vec![10]).unwrap();
        ids.try_push(20).unwrap();
        ids.try_push(30).unwrap();
        assert_eq!(ids.as_inner(), &[10, 20, 30]);
        assert_eq!(*ids.first(), 10);
        assert_eq!(*ids.last(), 30);
        assert_eq!(<UniqueIds as AsRef<[u8]>>::as_ref(&ids), &[10, 20, 30]);
        assert!(ids.try_push(20).is_err());
        assert_eq!(ids.into_inner(), vec![10, 20, 30]);

        // Map len / is_empty / full owned into_inner preserving all entries.
        let raw_map = BTreeMap::from([(1, 10), (2, 20)]);
        let sm = SmallMap::try_new(raw_map.clone()).unwrap();
        assert_eq!(sm.len(), 2);
        assert!(!sm.is_empty());
        assert_eq!(sm.as_inner(), &raw_map);
        assert_eq!(sm.into_inner(), raw_map);

        // String domain: TryFrom<&str>, FromStr, invalid inputs, and borrowed view.
        let lbl = Label::try_new("  abc ".to_owned()).unwrap();
        assert_eq!(lbl.as_str(), "ABC");
        assert_eq!(lbl.as_domain_ref().as_str(), "ABC");
        assert_eq!(format!("{lbl}"), "ABC");
        let lbl_try = Label::try_from("  def ").unwrap();
        assert_eq!(lbl_try.as_str(), "DEF");
        assert_eq!(lbl_try.as_domain_ref().as_str(), "DEF");
        let lbl_parsed = Label::from_str("  ghi ").unwrap();
        assert_eq!(lbl_parsed.as_str(), "GHI");
        assert!(Label::try_from("   ").is_err());
        assert!(Label::from_str("   ").is_err());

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
        // Same for `exec`/`spec` borrowed-field check across fail-fast, caps, and wire input!
        for (lo, hi) in [(2, 1), (3, 1), (3, 2)] {
            assert!(ExecWindow::try_new(lo, hi).is_err());
            assert!(ExecWindow::try_new_all(lo, hi).is_err());
            for cap in [0, 1, 2, 4] {
                assert!(ExecWindow::try_new_all_capped(cap, lo, hi).is_err());
            }
            #[cfg(feature = "serde")]
            assert!(
                serde_json::from_str::<ExecWindow>(&format!(r#"{{"lo":{lo},"hi":{hi}}}"#)).is_err()
            );
        }
        assert!(ExecWindow::try_new(2, 5).is_ok());

        // Serde model deserialization MUST reject duplicates, preserve field names,
        // and reject trailing compact elements even with `is_some` / `as_str` /
        // consuming `is_human_readable(self)` hijacked.
        #[cfg(feature = "serde")]
        {
            use serde::de::value::{Error as DeValueError, SeqDeserializer};
            use serde::de::{Deserializer, Visitor};
            use serde::ser::{
                Error as SerError, Impossible, Serialize, SerializeStruct, Serializer,
            };

            struct CompactU8SeqDeserializer(std::vec::IntoIter<u8>);

            impl<'de> Deserializer<'de> for CompactU8SeqDeserializer {
                type Error = DeValueError;

                fn is_human_readable(&self) -> bool {
                    false
                }

                fn deserialize_any<V: Visitor<'de>>(
                    self,
                    _visitor: V,
                ) -> Result<V::Value, Self::Error> {
                    Err(serde::de::Error::custom("unexpected deserialize_any"))
                }

                fn deserialize_struct<V: Visitor<'de>>(
                    self,
                    _name: &'static str,
                    _fields: &'static [&'static str],
                    visitor: V,
                ) -> Result<V::Value, Self::Error> {
                    visitor.visit_seq(SeqDeserializer::new(self.0))
                }

                serde::forward_to_deserialize_any! {
                    bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                    bytes byte_buf option unit unit_struct newtype_struct seq tuple
                    tuple_struct map enum identifier ignored_any
                }
            }

            struct CompactU8StructSerializer {
                out: Vec<u8>,
            }

            impl SerializeStruct for CompactU8StructSerializer {
                type Ok = Vec<u8>;
                type Error = DeValueError;

                fn serialize_field<T: ?Sized + Serialize>(
                    &mut self,
                    _key: &'static str,
                    value: &T,
                ) -> Result<(), Self::Error> {
                    struct U8Ser;
                    impl Serializer for U8Ser {
                        type Ok = u8;
                        type Error = DeValueError;
                        type SerializeSeq = Impossible<u8, DeValueError>;
                        type SerializeTuple = Impossible<u8, DeValueError>;
                        type SerializeTupleStruct = Impossible<u8, DeValueError>;
                        type SerializeTupleVariant = Impossible<u8, DeValueError>;
                        type SerializeMap = Impossible<u8, DeValueError>;
                        type SerializeStruct = Impossible<u8, DeValueError>;
                        type SerializeStructVariant = Impossible<u8, DeValueError>;

                        fn is_human_readable(&self) -> bool {
                            false
                        }
                        fn serialize_u8(self, v: u8) -> Result<u8, DeValueError> {
                            Ok(v)
                        }
                        fn serialize_bool(self, _: bool) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_i8(self, _: i8) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_i16(self, _: i16) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_i32(self, _: i32) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_i64(self, _: i64) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_u16(self, _: u16) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_u32(self, _: u32) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_u64(self, _: u64) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_f32(self, _: f32) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_f64(self, _: f64) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_char(self, _: char) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_str(self, _: &str) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_bytes(self, _: &[u8]) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_none(self) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_some<V: ?Sized + Serialize>(
                            self,
                            _: &V,
                        ) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_unit(self) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_unit_struct(
                            self,
                            _: &'static str,
                        ) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_unit_variant(
                            self,
                            _: &'static str,
                            _: u32,
                            _: &'static str,
                        ) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_newtype_struct<V: ?Sized + Serialize>(
                            self,
                            _: &'static str,
                            _: &V,
                        ) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_newtype_variant<V: ?Sized + Serialize>(
                            self,
                            _: &'static str,
                            _: u32,
                            _: &'static str,
                            _: &V,
                        ) -> Result<u8, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_seq(
                            self,
                            _: Option<usize>,
                        ) -> Result<Self::SerializeSeq, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_tuple(
                            self,
                            _: usize,
                        ) -> Result<Self::SerializeTuple, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_tuple_struct(
                            self,
                            _: &'static str,
                            _: usize,
                        ) -> Result<Self::SerializeTupleStruct, DeValueError>
                        {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_tuple_variant(
                            self,
                            _: &'static str,
                            _: u32,
                            _: &'static str,
                            _: usize,
                        ) -> Result<Self::SerializeTupleVariant, DeValueError>
                        {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_map(
                            self,
                            _: Option<usize>,
                        ) -> Result<Self::SerializeMap, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_struct(
                            self,
                            _: &'static str,
                            _: usize,
                        ) -> Result<Self::SerializeStruct, DeValueError> {
                            Err(SerError::custom("u8"))
                        }
                        fn serialize_struct_variant(
                            self,
                            _: &'static str,
                            _: u32,
                            _: &'static str,
                            _: usize,
                        ) -> Result<Self::SerializeStructVariant, DeValueError>
                        {
                            Err(SerError::custom("u8"))
                        }
                    }
                    self.out.push(value.serialize(U8Ser)?);
                    Ok(())
                }

                fn end(self) -> Result<Self::Ok, Self::Error> {
                    Ok(self.out)
                }
            }

            struct CompactSeqSerializer;

            impl Serializer for CompactSeqSerializer {
                type Ok = Vec<u8>;
                type Error = DeValueError;
                type SerializeSeq = Impossible<Vec<u8>, DeValueError>;
                type SerializeTuple = Impossible<Vec<u8>, DeValueError>;
                type SerializeTupleStruct = Impossible<Vec<u8>, DeValueError>;
                type SerializeTupleVariant = Impossible<Vec<u8>, DeValueError>;
                type SerializeMap = Impossible<Vec<u8>, DeValueError>;
                type SerializeStruct = CompactU8StructSerializer;
                type SerializeStructVariant = Impossible<Vec<u8>, DeValueError>;

                fn is_human_readable(&self) -> bool {
                    false
                }

                fn serialize_struct(
                    self,
                    _name: &'static str,
                    len: usize,
                ) -> Result<Self::SerializeStruct, Self::Error> {
                    Ok(CompactU8StructSerializer { out: Vec::with_capacity(len) })
                }

                fn serialize_tuple_struct(
                    self,
                    _: &'static str,
                    _: usize,
                ) -> Result<Self::SerializeTupleStruct, DeValueError> {
                    Err(SerError::custom("struct"))
                }

                fn serialize_bool(self, _: bool) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_i8(self, _: i8) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_i16(self, _: i16) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_i32(self, _: i32) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_i64(self, _: i64) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_u8(self, _: u8) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_u16(self, _: u16) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_u32(self, _: u32) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_u64(self, _: u64) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_f32(self, _: f32) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_f64(self, _: f64) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_char(self, _: char) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_str(self, _: &str) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_bytes(self, _: &[u8]) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_none(self) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_some<V: ?Sized + Serialize>(
                    self,
                    _: &V,
                ) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_unit(self) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_unit_struct(self, _: &'static str) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_unit_variant(
                    self,
                    _: &'static str,
                    _: u32,
                    _: &'static str,
                ) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_newtype_struct<V: ?Sized + Serialize>(
                    self,
                    _: &'static str,
                    _: &V,
                ) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_newtype_variant<V: ?Sized + Serialize>(
                    self,
                    _: &'static str,
                    _: u32,
                    _: &'static str,
                    _: &V,
                ) -> Result<Vec<u8>, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_seq(
                    self,
                    _: Option<usize>,
                ) -> Result<Self::SerializeSeq, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_tuple_variant(
                    self,
                    _: &'static str,
                    _: u32,
                    _: &'static str,
                    _: usize,
                ) -> Result<Self::SerializeTupleVariant, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
                fn serialize_map(
                    self,
                    _: Option<usize>,
                ) -> Result<Self::SerializeMap, DeValueError> {
                    Err(SerError::custom("struct"))
                }
                fn serialize_struct_variant(
                    self,
                    _: &'static str,
                    _: u32,
                    _: &'static str,
                    _: usize,
                ) -> Result<Self::SerializeStructVariant, DeValueError> {
                    Err(SerError::custom("tuple_struct"))
                }
            }

            let ok: Window = serde_json::from_str(r#"{"lo":2,"hi":8}"#).unwrap();
            assert_eq!((*ok.lo(), *ok.hi()), (2, 8));
            assert!(serde_json::from_str::<Window>(r#"{"lo":2,"lo":3,"hi":8}"#).is_err());
            assert!(serde_json::from_str::<Window>(r#"{"lo":2,"hi":8,"extra":1}"#).is_err());
            assert!(serde_json::from_str::<Window>("[2,8]").is_err());
            let json = serde_json::to_string(&ok).unwrap();
            assert_eq!(json, r#"{"lo":2,"hi":8}"#);

            // Actual non-human-readable compact sequence decode & encode:
            let compact_ok = <Window as serde::Deserialize>::deserialize(CompactU8SeqDeserializer(
                vec![2, 8].into_iter(),
            ))
            .unwrap();
            assert_eq!((*compact_ok.lo(), *compact_ok.hi()), (2, 8));
            assert!(
                <Window as serde::Deserialize>::deserialize(CompactU8SeqDeserializer(
                    vec![2, 8, 9].into_iter()
                ))
                .is_err()
            );
            assert!(
                <Window as serde::Deserialize>::deserialize(CompactU8SeqDeserializer(
                    vec![2].into_iter()
                ))
                .is_err()
            );
            assert!(
                <Window as serde::Deserialize>::deserialize(CompactU8SeqDeserializer(
                    vec![8, 2].into_iter()
                ))
                .is_err()
            );
            let compact_encoded = compact_ok.serialize(CompactSeqSerializer).unwrap();
            assert_eq!(compact_encoded, vec![2, 8]);
        }
    }
}

/// Shadowed primitive aliases must not break macro-generated signatures or impls.
#[allow(non_camel_case_types)]
mod shadowed_primitives {
    use std::collections::BTreeMap;

    type bool = ();
    type char = ();
    type str = ();
    type u8 = ();
    type u32 = ();
    type u64 = ();
    type usize = ();

    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SmallNum(::core::primitive::u8);

    #[verin::domain(index_below(4))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Slot(::core::primitive::usize);

    #[verin::domain(10ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Delay(::core::time::Duration);

    #[verin::domain(normalize(trim), chars(1..=8), bytes(1..=16), each_char(ascii_alphanumeric), normal_relative_path, borrowed = PathSlugRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PathSlug(String);

    #[verin::domain(len(1..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Items(Vec<::core::primitive::u8>);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Table(BTreeMap<::core::primitive::u8, ::core::primitive::u8>);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum Flag {
        #[verin(wire = "on")]
        On,
        #[verin(wire = "off")]
        Off,
    }

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct UnitF64(::core::primitive::f64);

    #[cfg(feature = "decimal")]
    #[verin::domain(0.01..=10.00, max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Amount(rust_decimal::Decimal);

    #[cfg(feature = "url")]
    #[verin::domain(http_url)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Link(url::Url);

    #[cfg(feature = "uuid")]
    #[verin::domain(uuid_v4)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Id(uuid::Uuid);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Record {
        #[verin(1..=10)]
        count: ::core::primitive::u8,
    }

    #[test]
    fn domains_and_models_compile_and_run_under_shadowed_primitives() {
        assert_eq!(*SmallNum::try_new(5).unwrap().as_inner(), 5);
        assert_eq!(*Slot::try_new(2).unwrap().as_inner(), 2);
        assert_eq!(Delay::const_from_millis::<25>().as_inner().as_millis(), 25);
        let slug = PathSlug::try_new("  abc ".to_owned()).unwrap();
        assert_eq!(slug.as_str(), "abc");
        assert_eq!(slug.as_domain_ref().as_str(), "abc");
        assert_eq!(Items::try_new(vec![1, 2]).unwrap().as_inner().len(), 2);
        assert_eq!(Table::try_new(BTreeMap::from([(1, 2)])).unwrap().len(), 1);
        assert_eq!(Flag::parse("on").unwrap(), Flag::On);
        assert_eq!(*UnitF64::try_new(0.5).unwrap().as_inner(), 0.5);
        assert_eq!(*Record::try_new(3).unwrap().count(), 3);
        assert!(Record::try_new_all_capped(1, 0).is_err());
    }
}

/// Caller types (`A`, `D`, `S`, `T`, `__VerinVisitor`, `__VerinKeySeed`) and
/// caller constants (`raw`, `value`, `f`, `serializer`, `_gen`, `__verin_key`,
/// `__verin_field_0`, `_verin_drop`, `v`) must not collide with macro output.
#[allow(non_upper_case_globals, non_camel_case_types)]
mod colliding_serde_and_consts {
    struct A;
    struct D;
    struct S;
    struct T;
    type __VerinVisitor = u8;
    type __VerinKeySeed = u8;

    const raw: u8 = 0;
    const value: u8 = 0;
    const f: u8 = 0;
    const serializer: u8 = 0;
    const _gen: u8 = 0;
    const __verin_key: u8 = 0;
    const __verin_field_0: u8 = 0;
    const _verin_drop: u8 = 0;
    const v: u8 = 0;

    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct BoundInt(u8);

    #[verin::domain(normalize(trim), chars(1..=8), borrowed = BoundStrRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BoundStr(String);

    #[verin::domain(10ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct BoundDur(core::time::Duration);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum BoundSet {
        Alpha,
        Beta,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BoundModel {
        #[verin(1..=10)]
        a: u8,
        #[verin(1..=10)]
        b: u8,
    }

    #[test]
    fn macros_ignore_colliding_caller_types_and_consts() {
        assert_eq!(*BoundInt::try_new(42).unwrap().as_inner(), 42);
        assert_eq!(BoundStr::try_new(" ok ".to_owned()).unwrap().as_str(), "ok");
        assert_eq!(BoundDur::const_from_millis::<20>().as_inner().as_millis(), 20);
        assert_eq!(BoundSet::parse("Alpha").unwrap(), BoundSet::Alpha);
        let m = BoundModel::try_new(2, 3).unwrap();
        assert_eq!((*m.a(), *m.b()), (2, 3));
        #[cfg(feature = "serde")]
        {
            let json = serde_json::to_string(&m).unwrap();
            let round: BoundModel = serde_json::from_str(&json).unwrap();
            assert_eq!(round, m);
        }
    }
}

/// Unqualified callbacks must not be shadowed by model field names or generated
/// locals, and a field named `__verin_model_seal` must get a fresh seal field.
mod callback_and_seal_hygiene {
    fn check(m: &CallbackModel) -> bool {
        *m.check() <= *m.__verin_model_seal()
    }

    fn __verin_candidate(m: &CallbackModel) -> bool {
        *m.check() >= 2
    }

    fn __verin_collector(m: &CallbackModel) -> bool {
        *m.__verin_model_seal() <= 9
    }

    fn __verin_max_errors(m: &CallbackModel) -> bool {
        *m.check() + *m.__verin_model_seal() <= 16
    }

    #[verin::model]
    #[verin::check(BadOrder, "check must be <= seal", check)]
    #[verin::check(BadCand, "check must be >= 2", __verin_candidate)]
    #[verin::check(BadColl, "seal must be <= 9", __verin_collector)]
    #[verin::check(BadCap, "sum must be <= 16", __verin_max_errors)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct CallbackModel {
        #[verin(1..=10)]
        check: u8,
        #[verin(1..=10)]
        __verin_model_seal: u8,
    }

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Row {
        #[verin(1..=100)]
        id: u8,
    }

    fn items(r: &Row) -> &u8 {
        r.id()
    }

    fn _args(r: &Row) -> &u8 {
        r.id()
    }

    #[verin::domain(len(1..=4), distinct_by(items), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct UniqueRows(Vec<Row>);

    #[verin::domain(len(1..=4), distinct_by(_args), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct UniqueRows2(Vec<Row>);

    #[verin::domain(distinct_by(Self::key), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SelfKeyRows(Vec<u8>);

    impl SelfKeyRows {
        fn key(x: &u8) -> &u8 {
            x
        }
    }

    fn check_callbacks(a: u8, b: u8) {
        use CallbackModelError::{BadCand, BadCap, BadColl, BadOrder};
        let expected: Vec<_> =
            [(a > b, BadOrder), (a < 2, BadCand), (b > 9, BadColl), (a + b > 16, BadCap)]
                .into_iter()
                .filter_map(|(failed, error)| failed.then_some(error))
                .collect();
        assert_eq!(CallbackModel::try_new(a, b).err().as_ref(), expected.first());
        let report = CallbackModel::try_new_all(a, b).err();
        assert_eq!(report.as_ref().map_or(&[][..], |r| r.errors()), expected);
    }

    mod tests {
        mod try_new {
            #[test]
            fn each_callback_can_fail_alone_or_in_order() {
                for (a, b) in [(2, 5), (8, 2), (1, 5), (2, 10), (8, 9), (10, 9), (1, 10)] {
                    super::super::check_callbacks(a, b);
                }
            }
        }
    }

    mod proptests {
        mod try_new {
            #[test]
            fn legal_fields_preserve_callback_order() {
                use proptest::test_runner::{Config, TestRunner};
                TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(1..=10u8, 1..=10u8), |(a, b)| {
                    super::super::check_callbacks(a, b);
                    Ok(())
                })
                .unwrap();
            }
        }
    }

    #[test]
    fn callbacks_and_seal_field_are_hygienic() {
        let m = CallbackModel::try_new(2, 5).unwrap();
        assert_eq!((*m.check(), *m.__verin_model_seal()), (2, 5));
        assert!(CallbackModel::try_new(8, 2).is_err());
        assert!(CallbackModel::try_new_all(8, 2).is_err());

        let r1 = Row::try_new(1).unwrap();
        let r2 = Row::try_new(2).unwrap();
        assert!(UniqueRows::try_new(vec![r1, r2]).is_ok());
        assert!(UniqueRows::try_new(vec![r1, r1]).is_err());
        assert!(UniqueRows2::try_new(vec![r1, r2]).is_ok());
        assert!(SelfKeyRows::try_new(vec![1, 2]).is_ok());
        assert!(SelfKeyRows::try_new(vec![1, 1]).is_err());
    }
}

/// Models with `Self`-referencing field types must rewrite `Self` outside
/// `impl Self` blocks (such as `const _: () = { assert_value::<...>() }`).
mod recursive_self_model {
    #[verin::model(no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Node {
        #[verin(1..=100)]
        val: u8,
        next: Option<Box<Self>>,
        tag: [u8; Self::SIZE],
    }

    impl Node {
        pub const SIZE: usize = 2;
    }

    #[test]
    fn recursive_self_model_constructs_and_roundtrips() {
        let tail = Node::try_new(1, None, [0, 1]).unwrap();
        let head = Node::try_new(2, Some(Box::new(tail)), [2, 3]).unwrap();
        assert_eq!(*head.val(), 2);
        assert_eq!(*head.next().as_ref().unwrap().val(), 1);
        assert_eq!(*head.tag(), [2, 3]);
        #[cfg(feature = "serde")]
        {
            let json = serde_json::to_string(&head).unwrap();
            let decoded: Node = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, head);
        }
    }
}

#[cfg(feature = "proptest")]
mod predicate_constant {
    #[allow(non_upper_case_globals)]
    const __verin_predicate: usize = 0;

    #[verin::domain(predicate(verin::IsAsciiTrimmed))]
    #[derive(Debug)]
    struct Trimmed(String);

    #[verin::domain(predicate(verin::LenBytes<{ __verin_predicate }, 3>))]
    #[derive(Debug)]
    struct Small(String);

    mod proptests {
        mod try_new {
            use super::super::{Small, Trimmed};
            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn agrees_with_ascii_trim() {
                TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&any::<String>(), |raw| {
                    prop_assert_eq!(Small::try_new(raw.clone()).is_ok(), raw.len() <= 3);
                    let expected = raw.trim_ascii() == raw;
                    prop_assert_eq!(Trimmed::try_new(raw).is_ok(), expected);
                    Ok(())
                })
                .unwrap();
            }
        }
    }

    mod tests {
        mod try_new {
            use super::super::{Small, Trimmed};

            #[test]
            fn accepts_a_neighboring_constant() {
                for raw in ["x", " x", "x ", "long"] {
                    assert_eq!(Small::try_new(raw.to_owned()).is_ok(), raw.len() <= 3);
                    assert_eq!(Trimmed::try_new(raw.to_owned()).is_ok(), raw.trim_ascii() == raw);
                }
            }
        }
    }
}

/// Custom string predicates whose `Error = core::convert::Infallible` must
/// compile cleanly even under `#[forbid(unreachable_code)]`.
#[forbid(unreachable_code)]
mod infallible_custom_predicate {
    pub struct AlwaysOk;
    impl verin::Predicate<str> for AlwaysOk {
        type Error = core::convert::Infallible;
        fn check(_value: &str) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    pub struct AlsoOk;
    impl verin::Predicate<str> for AlsoOk {
        type Error = core::convert::Infallible;
        fn check(_value: &str) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[verin::domain(predicate(AlwaysOk))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct StandaloneOk(String);

    #[verin::domain(predicate(AlwaysOk), predicate(AlsoOk))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DoubleOk(String);

    #[verin::domain(predicate(AlwaysOk), bytes(1..=8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct LeftCombinedOk(String);

    #[verin::domain(bytes(1..=8), predicate(AlwaysOk))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RightCombinedOk(String);

    #[verin::domain(normalize(trim), predicate(AlwaysOk), borrowed = NormOkRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct NormOk(String);

    #[verin::domain(normalize(trim), bytes(1..=8), predicate(AlwaysOk), borrowed = NormCombinedRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct NormCombinedOk(String);

    #[test]
    fn infallible_custom_predicates_compile_under_forbid_unreachable_code() {
        assert_eq!(StandaloneOk::try_new("hi".to_owned()).unwrap().as_str(), "hi");
        assert_eq!(DoubleOk::try_new("hi".to_owned()).unwrap().as_str(), "hi");
        assert_eq!(LeftCombinedOk::try_new("hi".to_owned()).unwrap().as_str(), "hi");
        assert!(LeftCombinedOk::try_new(String::new()).is_err());
        assert_eq!(RightCombinedOk::try_new("hi".to_owned()).unwrap().as_str(), "hi");
        assert!(RightCombinedOk::try_new(String::new()).is_err());
        let n = NormOk::try_new("  hi ".to_owned()).unwrap();
        assert_eq!(n.as_str(), "hi");
        assert!(NormOkRef::try_new(" hi ").is_err());
        assert_eq!(NormOkRef::try_new("hi").unwrap().as_str(), "hi");
        let nc = NormCombinedOk::try_new("  ok ".to_owned()).unwrap();
        assert_eq!(nc.as_str(), "ok");
        assert!(NormCombinedRef::try_new(" ok ").is_err());
        assert!(NormCombinedRef::try_new("").is_err());
    }
}

/// Forwarded `macro_rules!` fragments (`$x:literal`, `$t:ty`, `$p:path`, double
/// forwarding) must parse and classify identically to direct tokens.
mod forwarded_macro_fragments {
    use std::collections::BTreeMap;

    macro_rules! def_forwarded_int {
        ($name:ident, $ty:ty, $lo:literal, $hi:literal) => {
            #[verin::domain(-$lo..=$hi)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct $name($ty);
        };
    }

    macro_rules! def_forwarded_float {
        ($name:ident, $ty:ty, $lo:literal, $hi:literal) => {
            #[verin::domain($lo..=$hi)]
            #[derive(Debug, Clone, Copy, PartialEq)]
            pub struct $name($ty);
        };
    }

    macro_rules! def_forwarded_dur {
        ($name:ident, $lo:literal, $hi:literal) => {
            #[verin::domain($lo..=$hi)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct $name(core::time::Duration);
        };
    }

    macro_rules! def_forwarded_str {
        ($name:ident, $min:literal, $max:literal, $pred:path) => {
            #[verin::domain(chars($min..=$max), bytes($min..=$max), predicate($pred))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct $name(String);
        };
    }

    macro_rules! double_forward_str {
        ($name:ident, $min:literal, $max:literal, $pred:path) => {
            def_forwarded_str!($name, $min, $max, $pred);
        };
    }

    macro_rules! def_forwarded_collections_and_model {
        ($vec_name:ident, $map_name:ident, $set_name:ident, $mod_name:ident, $lo:literal, $hi:literal, $wire:literal, $msg:literal) => {
            #[verin::domain(len($lo..=$hi))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct $vec_name(Vec<u8>);

            #[verin::domain(len_entries($lo..=$hi))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct $map_name(BTreeMap<u8, u8>);

            #[verin::closed_set]
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            pub enum $set_name {
                #[verin(wire = $wire)]
                Primary,
            }

            #[verin::model]
            #[verin::check(Bad, $msg, Self::ok)]
            #[derive(Debug, PartialEq, Eq)]
            pub struct $mod_name {
                #[verin(bytes($lo..=$hi))]
                label: String,
                #[verin(len($lo..=$hi))]
                nums: Vec<u8>,
                #[verin($lo..=$hi)]
                n: u8,
            }

            impl $mod_name {
                fn ok(&self) -> bool {
                    self.n >= 2
                }
            }
        };
    }

    def_forwarded_int!(FwdSigned, i8, 5, 10);
    def_forwarded_float!(FwdFloat, f64, 0, 1.5);
    def_forwarded_dur!(FwdDur, 10ms, 5s);
    double_forward_str!(FwdStr, 1, 8, verin::PrintableLine);
    def_forwarded_collections_and_model!(
        FwdVec,
        FwdMap,
        FwdSet,
        FwdModel,
        1,
        4,
        "primary",
        "n must be >= 2"
    );

    #[test]
    fn forwarded_fragments_expand_and_validate_identically() {
        assert_eq!(*FwdSigned::try_new(-5).unwrap().as_inner(), -5);
        assert!(FwdSigned::try_new(-6).is_err());
        // Must select float handling (not Decimal!) when $ty:ty is f64 and $lo is integer 0.
        assert_eq!(*FwdFloat::try_new(0.5).unwrap().as_inner(), 0.5);
        assert!(FwdFloat::try_new(f64::NAN).is_err());
        assert_eq!(FwdDur::const_from_millis::<20>().as_inner().as_millis(), 20);
        assert_eq!(FwdStr::try_new("a".to_owned()).unwrap().as_str(), "a");
        assert_eq!(FwdStr::try_new("abc".to_owned()).unwrap().as_str(), "abc");
        assert!(FwdStr::try_new(String::new()).is_err());
        assert!(FwdStr::try_new("\n".to_owned()).is_err());
        assert_eq!(FwdModel::try_new("hi".to_owned(), vec![1], 1).unwrap_err(), FwdModelError::Bad);
        assert_eq!(FwdVec::try_new(vec![1, 2]).unwrap().as_inner(), &[1, 2]);
        assert_eq!(FwdMap::try_new(BTreeMap::from([(1, 2)])).unwrap().len(), 1);
        assert_eq!(FwdSet::parse("primary").unwrap(), FwdSet::Primary);
        let m = FwdModel::try_new("hi".to_owned(), vec![1], 2).unwrap();
        assert_eq!(m.label(), "hi");
    }
}

/// Scalar and `Duration` domains with user `Drop` impls must compile cleanly
/// without E0493 inside generated `const_new` / `const_from_*` constructors.
mod scalar_drop_const_new {
    #[verin::domain(1..=10)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct DropU8(u8);
    impl Drop for DropU8 {
        fn drop(&mut self) {}
    }

    #[verin::domain(0..)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct DropI64(i64);
    impl Drop for DropI64 {
        fn drop(&mut self) {}
    }

    #[verin::domain(..=10)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct DropUsize(usize);
    impl Drop for DropUsize {
        fn drop(&mut self) {}
    }

    #[verin::domain(index_below(4))]
    #[derive(Debug, PartialEq, Eq)]
    pub struct DropIndex(usize);
    impl Drop for DropIndex {
        fn drop(&mut self) {}
    }

    #[verin::domain(10ms..=5s)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct DropDur(core::time::Duration);
    impl Drop for DropDur {
        fn drop(&mut self) {}
    }

    #[test]
    fn drop_scalars_and_durations_support_const_constructors() {
        const A: DropU8 = DropU8::const_new::<5>();
        const B: DropI64 = DropI64::const_new::<42>();
        const C: DropUsize = DropUsize::const_new::<2>();
        const I: DropIndex = DropIndex::const_new::<1>();
        const D: DropDur = DropDur::const_from_millis::<50>();
        const E: DropDur = DropDur::const_from_secs::<1>();
        const F: DropDur = DropDur::const_from_nanos::<20_000_000>();
        assert_eq!(*A.as_inner(), 5);
        assert_eq!(*B.as_inner(), 42);
        assert_eq!(*C.as_inner(), 2);
        assert_eq!(*I.as_inner(), 1);
        let mut arr = [10, 20, 30, 40];
        assert_eq!(*I.get_from(&arr), 20);
        I.set_in(&mut arr, 25);
        assert_eq!(*I.get_mut_from(&mut arr), 25);
        assert_eq!(*I.checked_add(2).unwrap().as_inner(), 3);
        assert_eq!(I.checked_add(3), None);
        assert_eq!(*I.checked_sub(1).unwrap().as_inner(), 0);
        assert_eq!(I.checked_sub(2), None);
        assert_eq!(D.as_inner().as_millis(), 50);
        assert_eq!(E.as_inner().as_secs(), 1);
        assert_eq!(F.as_inner().as_millis(), 20);
    }
}

/// Recursive, generic-recursive, aliased, boxed-slice, `Self`-referencing, and
/// mutually recursive owned types must derive `verin::Value` without E0275.
mod recursive_derive_value {
    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub struct Node {
        val: u8,
        next: Option<Box<Node>>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub enum Expr {
        Lit(u8),
        List(Vec<Expr>),
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub struct Tree<T> {
        val: T,
        children: Vec<Tree<T>>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub struct MutA {
        b: Option<Box<MutB>>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub struct MutB {
        a: Option<Box<MutA>>,
    }

    pub type NodeLink = Option<Box<AliasNode>>;

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub struct AliasNode {
        next: NodeLink,
        kids: Box<[AliasNode]>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub struct SelfNode {
        next: Option<Box<Self>>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    pub struct GenericSelfNode<T>(T, Option<Box<Self>>);

    fn require_value<T: verin::Value>(_: &T) {}

    #[test]
    fn recursive_and_mutually_recursive_types_implement_value() {
        require_value(&Node { val: 1, next: None });
        require_value(&Expr::List(vec![Expr::Lit(1)]));
        require_value(&Tree { val: 7_u8, children: vec![] });
        require_value(&MutA { b: Some(Box::new(MutB { a: None })) });
        require_value(&AliasNode { next: None, kids: Box::new([]) });
        require_value(&SelfNode { next: None });
        require_value(&GenericSelfNode(1_u8, Some(Box::new(GenericSelfNode(2_u8, None)))));
    }
}

/// Forwarded `$e:expr` fragments inside `#[verin::check]`, `predicate(...)`,
/// `distinct_by(...)`, and `widens_to(...)` must preserve opaque expression
/// boundaries and operator precedence (never flattening `Delimiter::None`
/// inside Rust expressions or nested macro payloads).
mod forwarded_expr_preservation {
    macro_rules! select {
        (1 + 1) => {
            9
        };
        ($e:expr) => {
            $e
        };
    }

    macro_rules! def_capped_models {
        ($limit:expr) => {
            #[verin::model]
            #[verin::check(TooHigh, "too high", |c: &SelectCap| *c.n() <= select!($limit))]
            #[derive(Debug, PartialEq, Eq)]
            pub struct SelectCap {
                n: u8,
            }

            #[verin::model]
            #[verin::check(TooHigh, "too high", |c: &PrecCap| *c.n() <= $limit * 2)]
            #[derive(Debug, PartialEq, Eq)]
            pub struct PrecCap {
                n: u8,
            }

            #[verin::domain(predicate(verin::LenBytes<{ select!($limit) }, 10>))]
            #[derive(Debug, PartialEq, Eq)]
            pub struct SelectLenStr(String);

            #[verin::domain(predicate(verin::LenBytes<{ $limit * 2 }, 10>))]
            #[derive(Debug, PartialEq, Eq)]
            pub struct PrecLenStr(String);

            fn key_slot<const M: usize>(row: &[u8; 10]) -> &u8 {
                &row[M]
            }

            #[verin::domain(distinct_by(key_slot::<{ select!($limit) }>))]
            #[derive(Debug, PartialEq, Eq)]
            pub struct SelectDistinctVec(Vec<[u8; 10]>);
        };
    }

    def_capped_models!(1 + 1);

    #[test]
    #[allow(clippy::if_not_else, clippy::never_loop, unused_parens)]
    fn forwarded_expressions_keep_macro_opacity_and_operator_precedence() {
        // Direct invocation matches rule #1 -> `9`, whereas forwarded `$limit`
        // must remain opaque and evaluate via rule #2 -> `2`.
        assert_eq!(select!(1 + 1), 9);
        assert!(SelectCap::try_new(2).is_ok());
        assert!(SelectCap::try_new(3).is_err());

        // `$limit * 2` must evaluate to `(1 + 1) * 2 = 4` (not `1 + 1 * 2 = 3`).
        assert!(PrecCap::try_new(4).is_ok());
        assert!(PrecCap::try_new(5).is_err());

        // `LenBytes<{ select!($limit) }, 10>` must require at least 2 bytes (not 9).
        assert!(SelectLenStr::try_new("ab".to_owned()).is_ok());
        assert!(SelectLenStr::try_new("a".to_owned()).is_err());

        // `LenBytes<{ $limit * 2 }, 10>` must require at least 4 bytes (not 3).
        assert!(PrecLenStr::try_new("abcd".to_owned()).is_ok());
        assert!(PrecLenStr::try_new("abc".to_owned()).is_err());

        // `key_slot::<{ select!($limit) }>` must project index 2 (not index 9).
        let mut a = [0_u8; 10];
        let mut b = [0_u8; 10];
        a[2] = 1;
        b[2] = 2;
        assert!(SelectDistinctVec::try_new(vec![a, b]).is_ok());
        b[2] = 1;
        b[9] = 9;
        assert!(SelectDistinctVec::try_new(vec![a, b]).is_err());

        // Grouped negation `!(Self::FLAG)`, labeled break `'done !(Self::FLAG)`, and
        // nested tuple structs `struct Local([u8; Self::K]);` resolve `Self` accurately.
        #[verin::model(no_proptest)]
        #[derive(Debug)]
        struct NegPacket {
            #[verin(1..=10)]
            n: u8,
            bytes: [u8; if !(Self::FLAG) { 1 } else { 2 }],
        }
        impl NegPacket {
            const FLAG: bool = false;
        }
        assert!(NegPacket::try_new(1, [7]).is_ok());

        fn first_of_two(a: &[u8; 2]) -> &u8 {
            &a[0]
        }
        #[verin::domain(distinct_by(first_of_two), no_proptest)]
        #[derive(Debug, PartialEq)]
        struct NegArr(Vec<[u8; if !(Self::FLAG) { 2 } else { 1 }]>);
        impl NegArr {
            const FLAG: bool = false;
        }
        assert!(NegArr::try_new(vec![[1, 2]]).is_ok());
        assert!(NegArr::try_new(vec![[1, 2], [1, 3]]).is_err());

        #[verin::model(no_proptest)]
        #[derive(Debug)]
        struct LabelPacket {
            #[verin(1..=10)]
            n: u8,
            bytes: [u8; if 'done: loop {
                break 'done !(Self::FLAG);
            } {
                1
            } else {
                2
            }],
        }
        impl LabelPacket {
            const FLAG: bool = false;
        }
        assert!(LabelPacket::try_new(1, [7]).is_ok());

        #[verin::model(no_proptest)]
        #[derive(Debug)]
        struct LocalTuplePacket {
            #[verin(1..=10)]
            n: u8,
            bytes: [u8; {
                struct Local([u8; Self::K]);
                impl Local {
                    const K: usize = 2;
                }
                core::mem::size_of::<Local>()
            }],
        }
        assert!(LocalTuplePacket::try_new(1, [7, 8]).is_ok());
    }
}

/// Hardened macro edge cases:
/// - normalized widening targets (`$t:ty`, `(T)`, `r#T`), colliding grouped targets,
///   and sealed multi-target `widen`
/// - empty `where` clauses accepted on domain, model, and `closed_set`
/// - `Self` preserved inside macro invocations (`stringify!(Self)`, `my_macro!(Self)`)
///   and nested `impl` blocks, and resolved in `distinct_by` collection elements
/// - parenthesized/raw float carriers, trailing-zero Decimal bounds, signed date years
#[allow(unused_macro_rules, unused_parens)]
mod macro_edge_cases {
    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WideA(u8);

    #[verin::domain(0..=200)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WideB(u8);

    macro_rules! def_forwarded_widen {
        ($src:ident, $t1:ty, $t2:ty) => {
            #[verin::domain(10..=20, widens_to($t1, $t2))]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct $src(u8);
        };
    }

    def_forwarded_widen!(Narrow, WideA, (WideB));

    mod left {
        #[verin::domain(0..=100)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Limit(u8);
    }

    mod right {
        #[verin::domain(1..=100)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Limit(u8);
    }

    #[verin::domain(5..=10, widens_to((left::Limit), right::Limit))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct CollidingWiden(u8);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum EmptyWhereSet {
        Alpha,
    }

    macro_rules! select_self_or_other {
        (Self) => {
            u8
        };
        ($other:ty) => {
            u16
        };
    }

    #[verin::model]
    #[derive(Debug, PartialEq, Eq)]
    pub struct SelfSensitiveModel {
        #[verin(1..=255)]
        count: select_self_or_other!(Self),
        tag: [u8; stringify!(Self).len()],
        nested: [u8; {
            struct Local;
            impl Local {
                const A: usize = 2;
                const SIZE: usize = Self::A;
            }
            Local::SIZE
        }],
    }

    impl SelfSensitiveModel {
        pub const SIZE: usize = 3;
    }

    fn first_byte(a: &[u8; UniqueArr::SIZE]) -> &u8 {
        &a[0]
    }

    #[verin::domain(distinct_by(first_byte))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct UniqueArr(Vec<[u8; Self::SIZE]>);

    impl UniqueArr {
        pub const SIZE: usize = 2;
    }

    #[allow(unused_parens)]
    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct ParenFloat((f64));

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct RawFloat(r#f64);

    #[cfg(feature = "decimal")]
    #[verin::domain(0.0..=79228162514264337593543950335.0)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TrailingZeroMaxDec(rust_decimal::Decimal);

    #[cfg(feature = "decimal")]
    #[verin::domain(0.0..=7922816251426433759354395033.50)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TrailingZeroFracDec(rust_decimal::Decimal);

    #[cfg(feature = "chrono")]
    #[verin::model]
    #[derive(Debug, PartialEq, Eq)]
    pub struct SignedYearModel {
        #[verin(-0001-01-01..=+262142-12-31)]
        when: chrono::NaiveDate,
    }

    #[test]
    fn widening_self_isolation_and_carrier_spellings_work() {
        let n = Narrow::const_new::<15>();
        assert_eq!(*n.widen_to_wide_a().as_inner(), 15);
        assert_eq!(*n.widen_to_wide_b().as_inner(), 15);
        let wa: WideA = n.widen();
        let wb: WideB = n.widen();
        assert_eq!((*wa.as_inner(), *wb.as_inner()), (15, 15));

        let c = CollidingWiden::const_new::<7>();
        let cl: left::Limit = c.widen();
        let cr: right::Limit = c.widen();
        assert_eq!((*cl.as_inner(), *cr.as_inner()), (7, 7));

        assert_eq!(EmptyWhereSet::parse("Alpha").unwrap(), EmptyWhereSet::Alpha);

        let m = SelfSensitiveModel::try_new(255_u8, [1, 2, 3, 4], [9, 8]).unwrap();
        assert_eq!(*m.count(), 255_u8);
        assert_eq!(m.tag().len(), 4);
        assert_eq!(m.nested().len(), 2);

        let ua = UniqueArr::try_new(vec![[1, 2], [3, 4]]).unwrap();
        assert_eq!(ua.as_inner().len(), 2);
        assert!(UniqueArr::try_new(vec![[1, 2], [1, 9]]).is_err());

        assert_eq!(*ParenFloat::try_new(0.5).unwrap().as_inner(), 0.5);
        assert_eq!(*RawFloat::try_new(0.5).unwrap().as_inner(), 0.5);

        #[cfg(feature = "decimal")]
        {
            assert!(TrailingZeroMaxDec::try_new(rust_decimal::Decimal::MAX).is_ok());
            assert!(
                TrailingZeroFracDec::try_new(rust_decimal::Decimal::from_i128_with_scale(
                    79_228_162_514_264_337_593_543_950_335_i128,
                    1,
                ))
                .is_ok()
            );
        }

        #[cfg(feature = "chrono")]
        {
            let bce = chrono::NaiveDate::from_ymd_opt(-1, 1, 1).unwrap();
            let max_d = chrono::NaiveDate::from_ymd_opt(262_142, 12, 31).unwrap();
            let earlier = chrono::NaiveDate::from_ymd_opt(-2, 12, 31).unwrap();
            assert!(SignedYearModel::try_new(bce).is_ok());
            assert!(SignedYearModel::try_new(max_d).is_ok());
            assert!(SignedYearModel::try_new(earlier).is_err());
        }
    }
}

/// Regression coverage for serialization error diagnostics, `Or` predicate
/// composition, eliminated byte alternatives under normalization, raw
/// `Duration` error propagation, and dyadic float bounds.
mod error_and_codec_regressions {
    use core::error::Error;
    use core::time::Duration;

    type TwoLen = verin::Or<verin::LenBytes<1, 1>, verin::LenBytes<3, 3>>;

    #[verin::domain(predicate(TwoLen), borrowed = TwoLenCodeRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TwoLenCode(String);

    #[verin::domain(normalize(trim), predicate(TwoLen), borrowed = TrimmedTwoLenRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TrimmedTwoLen(String);

    #[verin::domain(bytes(1 | 128), bytes(130 | 1), normalize(trim))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct EliminatedAltTrim(String);

    #[verin::domain(0.00000095367431640625..=1.00000095367431640625)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct DyadicF64(f64);

    #[verin::domain(0.00000095367431640625..=1.00000095367431640625)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct DyadicF32(f32);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum LongWireSet {
        #[verin(wire = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")]
        Exact64,
        #[verin(wire = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")]
        Exact65,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BoundsPair {
        #[verin(1..=10)]
        lo: u8,
        #[verin(1..=10)]
        hi: u8,
    }

    #[cfg(feature = "serde")]
    struct CompactSeqDe {
        elems: [u8; 2],
        pos: usize,
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::de::SeqAccess<'de> for CompactSeqDe {
        type Error = serde::de::value::Error;
        fn next_element_seed<T: serde::de::DeserializeSeed<'de>>(
            &mut self,
            seed: T,
        ) -> Result<Option<T::Value>, Self::Error> {
            if self.pos >= self.elems.len() {
                return Ok(None);
            }
            let v = self.elems[self.pos];
            self.pos += 1;
            seed.deserialize(serde::de::IntoDeserializer::<Self::Error>::into_deserializer(v))
                .map(Some)
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserializer<'de> for CompactSeqDe {
        type Error = serde::de::value::Error;
        fn is_human_readable(&self) -> bool {
            false
        }
        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_seq(self)
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    fn propagate_duration_errors(d: Duration) -> Result<(), Box<dyn Error>> {
        verin::Refined::<Duration, verin::DurationInRange<10, 20>>::try_new(d)?;
        verin::Refined::<Duration, verin::DurationAtLeast<10>>::try_new(d)?;
        verin::Refined::<Duration, verin::DurationAtMost<20>>::try_new(d)?;
        Ok(())
    }

    #[test]
    fn or_predicate_duration_errors_dyadic_bounds_and_wire_diagnostics_work() {
        // Disjunction `Or` as a named predicate (plain, normalized, borrowed):
        assert_eq!(TwoLenCode::try_new("a".to_owned()).unwrap().as_str(), "a");
        assert_eq!(TwoLenCodeRef::try_new("abc").unwrap().as_str(), "abc");
        let or_err = TwoLenCode::try_new("ab".to_owned()).unwrap_err();
        assert!(or_err.to_string().contains("neither alternative matched"));
        let boxed_or: Box<dyn Error> = Box::new(or_err);
        assert!(boxed_or.to_string().contains("neither alternative matched"));
        assert_eq!(TrimmedTwoLen::try_new("  a  ".to_owned()).unwrap().as_str(), "a");
        assert!(TrimmedTwoLenRef::try_new(" a ").is_err());

        // Raw Duration error propagation via `?`:
        assert!(propagate_duration_errors(Duration::from_nanos(15)).is_ok());
        let lo_err = propagate_duration_errors(Duration::from_nanos(5)).unwrap_err();
        assert!(lo_err.to_string().contains("5ns"));
        let hi_err = propagate_duration_errors(Duration::from_nanos(25)).unwrap_err();
        assert!(hi_err.to_string().contains("25ns"));

        // Dyadic 2^-20 and 1 + 2^-20 bounds compile and validate on both f32 and f64:
        let eps64 = 2.0_f64.powi(-20);
        assert!(DyadicF64::try_new(eps64).is_ok());
        assert!(DyadicF64::try_new(1.0 + eps64).is_ok());
        assert!(DyadicF64::try_new(0.0).is_err());
        let eps32 = 2.0_f32.powi(-20);
        assert!(DyadicF32::try_new(eps32).is_ok());
        assert!(DyadicF32::try_new(1.0 + eps32).is_ok());
        assert!(DyadicF32::try_new(0.0).is_err());

        // Closed-set 65-char rejected input does not masquerade as valid 64-char member:
        let valid_64 = "a".repeat(64);
        assert_eq!(LongWireSet::parse(&valid_64), Ok(LongWireSet::Exact64));
        let bad_65 = format!("{valid_64}z");
        let cs_err = LongWireSet::parse(&bad_65).unwrap_err();
        assert!(cs_err.is_truncated());
        assert!(cs_err.to_string().contains("... (truncated)"));

        #[cfg(feature = "serde")]
        {
            // Multi-interval disjunction `([1..=2] ∪ [8..=9]) ∩ {1, 7} = {1}` caps at 1 + 64 = 65 bytes:
            type MultiIntervalDisj = verin::And<
                verin::Or<verin::LenBytes<1, 2>, verin::LenBytes<8, 9>>,
                verin::LenBytesEither<1, 7>,
            >;

            // Eliminated byte alternatives `{1, 128} ∩ {130, 1} = {1}` cap at 1 + 64 = 65 bytes:
            let ok_65 = serde_json::to_string(&format!("{}q", " ".repeat(64))).unwrap();
            let decoded: EliminatedAltTrim = serde_json::from_str(&ok_65).unwrap();
            assert_eq!(decoded.as_str(), "q");
            let bad_66 = serde_json::to_string(&format!("{}q", " ".repeat(65))).unwrap();
            assert!(serde_json::from_str::<EliminatedAltTrim>(&bad_66).is_err());

            assert_eq!(
                <MultiIntervalDisj as verin::StrCapPolicy>::CAP_POLICY.with_normalization_slack(),
                verin::StrCap::Bytes(65)
            );

            // Model serde errors preserve native Serde EOF/syntax categories while labeling
            // domain validation failures on map, Value, and compact layouts:
            let eof_err = serde_json::from_str::<BoundsPair>(r#"{"lo""#).unwrap_err();
            assert!(eof_err.is_eof(), "expected EOF category, got: {eof_err:?}");
            let syntax_err = serde_json::from_str::<BoundsPair>(r#"{"lo":!}"#).unwrap_err();
            assert!(syntax_err.is_syntax(), "expected syntax category, got: {syntax_err:?}");

            let err_lo = serde_json::from_str::<BoundsPair>(r#"{"lo":0,"hi":5}"#).unwrap_err();
            let err_hi = serde_json::from_str::<BoundsPair>(r#"{"lo":5,"hi":0}"#).unwrap_err();
            assert!(err_lo.to_string().contains("field `lo`"), "got: {err_lo}");
            assert!(err_hi.to_string().contains("field `hi`"), "got: {err_hi}");
            assert_ne!(err_lo.to_string(), err_hi.to_string());

            let val_lo =
                serde_json::from_value::<BoundsPair>(serde_json::json!({"lo": 0, "hi": 5}))
                    .unwrap_err();
            let val_hi =
                serde_json::from_value::<BoundsPair>(serde_json::json!({"lo": 5, "hi": 0}))
                    .unwrap_err();
            assert!(val_lo.to_string().contains("field `lo`"));
            assert!(val_hi.to_string().contains("field `hi`"));

            // Compact non-human-readable sequence layout:
            let seq_lo = <BoundsPair as serde::Deserialize>::deserialize(CompactSeqDe {
                elems: [0, 5],
                pos: 0,
            })
            .unwrap_err();
            let seq_hi = <BoundsPair as serde::Deserialize>::deserialize(CompactSeqDe {
                elems: [5, 0],
                pos: 0,
            })
            .unwrap_err();
            assert!(seq_lo.to_string().contains("field `lo`"), "got: {seq_lo}");
            assert!(seq_hi.to_string().contains("field `hi`"), "got: {seq_hi}");
            assert_ne!(seq_lo.to_string(), seq_hi.to_string());
        }
    }
}

/// Forwarded `&Limit` `$e:expr` fragments must preserve reference binding (`(&Limit).bound()` == 3,
/// never `&Limit.bound()` == 9) including after `if !`, and `#[derive(verin::Value)]` must compile
/// cleanly alongside local `struct __VerinCheckValueFields`, `struct Sized`, and const generics
/// named `__verin_assert_value`.
#[allow(non_upper_case_globals)]
mod forwarded_ref_and_value_name_hygiene {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
    #[allow(dead_code)]
    struct __VerinCheckValueFields(u8);

    #[allow(dead_code)]
    struct Sized;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
    #[allow(dead_code, non_upper_case_globals)]
    struct ConstGenericHygiene<const __verin_assert_value: usize> {
        arr: [u8; __verin_assert_value],
    }

    struct Limit;

    trait Bound {
        fn bound(self) -> u8;
        fn allow(self) -> bool;
    }

    impl Bound for Limit {
        fn bound(self) -> u8 {
            9
        }
        fn allow(self) -> bool {
            true
        }
    }

    impl Bound for &Limit {
        fn bound(self) -> u8 {
            3
        }
        fn allow(self) -> bool {
            false
        }
    }

    macro_rules! def_ref_checked_model {
        ($e:expr) => {
            #[verin::model(no_proptest)]
            #[verin::check(
                                                                TooHigh,
                                                                "exceeds bound",
                                                                exec = |v: &u8| *v <= $e.bound()
                                                            )]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            struct RefChecked {
                val: u8,
            }

            #[verin::model(no_proptest)]
            #[verin::check(
                                                                Disallowed,
                                                                "disallowed by reference trait",
                                                                exec = |_v: &u8| {
                                                                    if !$e.allow() {
                                                                        return false;
                                                                    }
                                                                    true
                                                                }
                                                            )]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            struct IfNotRefChecked {
                val: u8,
            }
        };
    }

    def_ref_checked_model!(&Limit);

    #[test]
    fn forwarded_ref_expr_preserves_reference_method_dispatch_and_value_name_is_hygienic() {
        assert_eq!(__VerinCheckValueFields(1).0, 1);
        assert_eq!(ConstGenericHygiene::<2> { arr: [1, 2] }.arr, [1, 2]);
        assert!(RefChecked::try_new(3).is_ok());
        assert!(RefChecked::try_new(4).is_err());
        assert!(RefChecked::try_new(9).is_err());
        assert!(RefChecked::try_new_all(4).is_err());
        assert!(IfNotRefChecked::try_new(1).is_err());
        assert!(IfNotRefChecked::try_new_all(1).is_err());
    }
}

/// Regressions for Codex Wave 17D-2:
/// - Delegated wire marker alias (`type __VerinWireMarker = Option<u8>`) + wrapper literally named `__VerinWireMarker`
/// - Caller `assert!` macro shadowing with non-shadowed integer alias (`type Octet = i16`)
/// - Local `const __verin_raw` / `const __verin_arg_0` value-namespace constants
/// - Generated Serde declaration collisions (`__VerinVisitor`, `__VerinKeySeed`, `__VerinAccess`,
///   `__VerinDe`, `__VerinSer`, `__VERIN_FIELDS`, `const fn __verin_serializer`)
/// - All 6 distinct `widens_to` target pairs (const expr, macro tokens, punct spacing, raw idents, suffixes)
/// - Forwarded `$n:expr` (`1 + 1`) inside `[u8; $n * 2]` and nested array lengths on `#[verin::model]`
mod wave_17d2_hygiene_regressions {
    // 1. Delegated wire marker: lossless `__VerinWireMarker` alias and wrapper named `__VerinWireMarker`.
    #[cfg(feature = "serde")]
    mod delegated_marker_alias {
        use std::collections::BTreeMap;

        type __VerinWireMarker = Option<u8>;

        #[verin::domain(len(1..=1), no_proptest)]
        #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub struct LosslessWrapped(Vec<__VerinWireMarker>);

        #[verin::domain(len(2..=2), distinct, no_proptest)]
        #[derive(Debug, PartialEq, Eq)]
        pub struct LosslessPair(Vec<LosslessWrapped>);

        #[verin::domain(len_entries(1..=1), no_proptest)]
        #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub struct LosslessMap(BTreeMap<u8, __VerinWireMarker>);

        #[verin::domain(len(2..=2), distinct, no_proptest)]
        #[derive(Debug, PartialEq, Eq)]
        pub struct LosslessMapPair(Vec<LosslessMap>);

        mod named_marker {
            #[verin::domain(len(1..=2), no_proptest)]
            #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
            pub struct __VerinWireMarker(Vec<u8>);
        }

        pub fn verify() {
            fn req<T: verin::NonNullWire>() {}
            req::<LosslessWrapped>();
            req::<LosslessMap>();
            req::<named_marker::__VerinWireMarker>();

            let pair = LosslessPair::try_new(vec![
                LosslessWrapped::try_new(vec![None]).unwrap(),
                LosslessWrapped::try_new(vec![Some(1)]).unwrap(),
            ])
            .unwrap();
            let text = serde_json::to_string(&pair).unwrap();
            assert_eq!(text, "[[null],[1]]");
            let back: LosslessPair = serde_json::from_str(&text).unwrap();
            assert_eq!(back, pair);

            let m1 = LosslessMap::try_new(BTreeMap::from([(0, None)])).unwrap();
            let m2 = LosslessMap::try_new(BTreeMap::from([(0, Some(1))])).unwrap();
            let mpair = LosslessMapPair::try_new(vec![m1, m2]).unwrap();
            let mtext = serde_json::to_string(&mpair).unwrap();
            let mback: LosslessMapPair = serde_json::from_str(&mtext).unwrap();
            assert_eq!(mback, mpair);

            let w = named_marker::__VerinWireMarker::try_new(vec![7]).unwrap();
            assert_eq!(w.as_inner(), &[7]);

            #[cfg(feature = "schemars")]
            {
                drop(schemars::schema_for!(LosslessWrapped));
                drop(schemars::schema_for!(LosslessPair));
                drop(schemars::schema_for!(LosslessMap));
                drop(schemars::schema_for!(LosslessMapPair));
                drop(schemars::schema_for!(named_marker::__VerinWireMarker));
            }
        }
    }

    // 2. Caller `assert!` macro with non-shadowed alias retains both bounds.
    mod shadowed_assert_control {
        #[allow(unused_macros)]
        macro_rules! assert {
            ($($t:tt)*) => {
                ()
            };
        }

        type Octet = i16;

        #[verin::domain(-128..=1, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct SafeSmall(Octet);

        #[verin::model(no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct SafeEntry {
            #[verin(-128..=1)]
            n: Octet,
        }

        pub fn verify() {
            ::core::assert!(SafeSmall::try_new(-129).is_err());
            ::core::assert!(SafeSmall::try_new(-128).is_ok());
            ::core::assert!(SafeSmall::try_new(1).is_ok());
            ::core::assert!(SafeSmall::try_new(2).is_err());

            ::core::assert!(SafeEntry::try_new(-129).is_err());
            ::core::assert!(SafeEntry::try_new(-128).is_ok());
            ::core::assert!(SafeEntry::try_new(1).is_ok());
            ::core::assert!(SafeEntry::try_new(2).is_err());

            #[cfg(feature = "schemars")]
            {
                drop(schemars::schema_for!(SafeEntry));
            }
        }
    }

    // 3. Local constants named `__verin_raw` and `__verin_arg_0` do not turn parameters into patterns.
    mod local_const_pattern_hygiene {
        use std::collections::BTreeMap;
        use std::time::Duration;

        #[allow(non_upper_case_globals, dead_code)]
        const __verin_raw: u8 = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_arg_0: u8 = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_f: u8 = 0;

        #[verin::domain(1..=10, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct NumDomain(u8);

        #[verin::domain(chars(1..=8), no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct StrDomain(String);

        #[verin::domain(len(1..=4), no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct VecDomain(Vec<u8>);

        #[verin::domain(len_entries(1..=4), no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct MapDomain(BTreeMap<u8, u8>);

        #[verin::domain(1ms..=10s, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct DurDomain(Duration);

        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum FlagSet {
            #[verin(wire = "on")]
            On,
            #[verin(wire = "off")]
            Off,
        }

        #[verin::model(no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ArgModel {
            #[verin(1..=10)]
            x: u8,
        }

        pub fn verify() {
            assert_eq!(*NumDomain::try_new(5).unwrap().as_inner(), 5);
            assert_eq!(StrDomain::try_new("hi".to_owned()).unwrap().as_str(), "hi");
            assert_eq!(VecDomain::try_new(vec![1]).unwrap().as_inner(), &[1]);
            assert_eq!(MapDomain::try_new(BTreeMap::from([(1, 2)])).unwrap().len(), 1);
            assert_eq!(
                *DurDomain::try_new(Duration::from_millis(5)).unwrap().as_inner(),
                Duration::from_millis(5)
            );
            assert_eq!(FlagSet::parse("on").unwrap(), FlagSet::On);
            assert_eq!(*ArgModel::try_new(3).unwrap().x(), 3);

            #[cfg(feature = "schemars")]
            {
                drop(schemars::schema_for!(VecDomain));
                drop(schemars::schema_for!(MapDomain));
                drop(schemars::schema_for!(ArgModel));
            }
        }
    }

    // 4. Generated Serde declaration collisions: `__VerinVisitor`, `__VerinKeySeed`, `__VerinAccess`,
    //    `__VerinDe`, `__VerinSer`, `__VERIN_FIELDS`, `const fn __verin_serializer`, and model named `__VerinVisitor`.
    mod serde_name_capture {
        type __VerinVisitor = u8;
        type __VerinKeySeed = u8;
        type __VerinAccess = u8;
        type __VerinDe = u8;
        type __VerinSer = u8;
        const __VERIN_FIELDS: usize = 2;
        const fn __verin_serializer() -> usize {
            2
        }

        #[verin::model(no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct CollidingFieldAliases {
            #[verin(1..=10)]
            a: __VerinVisitor,
            #[verin(1..=10)]
            b: __VerinKeySeed,
            #[verin(1..=10)]
            c: __VerinAccess,
            d: [u8; __VERIN_FIELDS],
            e: [u8; __verin_serializer()],
        }

        #[verin::domain(len(1..=2), no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct DeVec(Vec<__VerinDe>);

        #[verin::domain(len(1..=2), no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct SerVec(Vec<__VerinSer>);

        mod named_visitor {
            #[verin::model(no_proptest)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct __VerinVisitor {
                #[verin(1..=10)]
                n: u8,
            }
        }

        pub fn verify() {
            let m = CollidingFieldAliases::try_new(1, 2, 3, [4, 5], [6, 7]).unwrap();
            assert_eq!(*m.a(), 1);
            assert_eq!(DeVec::try_new(vec![3]).unwrap().as_inner(), &[3]);
            assert_eq!(SerVec::try_new(vec![4]).unwrap().as_inner(), &[4]);
            let nv = named_visitor::__VerinVisitor::try_new(5).unwrap();
            assert_eq!(*nv.n(), 5);

            #[cfg(feature = "serde")]
            {
                let json = serde_json::to_string(&m).unwrap();
                let back: CollidingFieldAliases = serde_json::from_str(&json).unwrap();
                assert_eq!(back, m);

                let vjson = serde_json::to_string(&nv).unwrap();
                let vback: named_visitor::__VerinVisitor = serde_json::from_str(&vjson).unwrap();
                assert_eq!(vback, nv);
            }

            #[cfg(feature = "schemars")]
            {
                drop(schemars::schema_for!(CollidingFieldAliases));
                drop(schemars::schema_for!(DeVec));
                drop(schemars::schema_for!(SerVec));
                drop(schemars::schema_for!(named_visitor::__VerinVisitor));
            }
        }
    }

    // 5. All 6 distinct `widens_to` target pairs must not collide as duplicates.
    mod distinct_widens_to_targets {
        #[verin::domain(0..=10, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct WideA(u8);

        #[verin::domain(0..=20, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct WideB(u8);

        #[allow(non_upper_case_globals)]
        const trueasusize: usize = 0;
        pub struct Tag<const N: usize>;
        pub trait Choose {
            type Wide;
        }
        impl Choose for Tag<1> {
            type Wide = WideA;
        }
        impl Choose for Tag<0> {
            type Wide = WideB;
        }

        macro_rules! pick_two {
            (a b) => {
                WideA
            };
            (ab) => {
                WideB
            };
        }
        macro_rules! pick_inner {
            ([a b]) => {
                WideA
            };
            ([ab]) => {
                WideB
            };
        }
        macro_rules! pick_punct {
            (= >) => {
                WideA
            };
            (=>) => {
                WideB
            };
        }
        macro_rules! pick_raw {
            (r#ab) => {
                WideA
            };
            (ab) => {
                WideB
            };
        }
        macro_rules! pick_suffix {
            (1 u8) => {
                WideA
            };
            (1u8) => {
                WideB
            };
        }

        #[verin::domain(
            1..=5,
            widens_to(<Tag<{ true as usize }> as Choose>::Wide, <Tag<{ trueasusize }> as Choose>::Wide),
            no_proptest
        )]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct FiveConst(u8);

        #[verin::domain(1..=5, widens_to(pick_two!(a b), pick_two!(ab)), no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct FiveTwo(u8);

        #[verin::domain(1..=5, widens_to(pick_inner!([a b]), pick_inner!([ab])), no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct FiveInner(u8);

        #[verin::domain(1..=5, widens_to(pick_punct!(= >), pick_punct!(=>)), no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct FivePunct(u8);

        #[verin::domain(1..=5, widens_to(pick_raw!(r#ab), pick_raw!(ab)), no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct FiveRaw(u8);

        #[verin::domain(1..=5, widens_to(pick_suffix!(1 u8), pick_suffix!(1u8)), no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct FiveSuffix(u8);

        pub fn verify() {
            let a: WideA = FiveConst::try_new(2).unwrap().into();
            let b: WideB = FiveConst::try_new(4).unwrap().into();
            assert_eq!((a.into_inner(), b.into_inner()), (2, 4));

            let a: WideA = FiveTwo::try_new(2).unwrap().into();
            let b: WideB = FiveTwo::try_new(4).unwrap().into();
            assert_eq!((a.into_inner(), b.into_inner()), (2, 4));

            let a: WideA = FiveInner::try_new(2).unwrap().into();
            let b: WideB = FiveInner::try_new(4).unwrap().into();
            assert_eq!((a.into_inner(), b.into_inner()), (2, 4));

            let a: WideA = FivePunct::try_new(2).unwrap().into();
            let b: WideB = FivePunct::try_new(4).unwrap().into();
            assert_eq!((a.into_inner(), b.into_inner()), (2, 4));

            let a: WideA = FiveRaw::try_new(2).unwrap().into();
            let b: WideB = FiveRaw::try_new(4).unwrap().into();
            assert_eq!((a.into_inner(), b.into_inner()), (2, 4));

            let a: WideA = FiveSuffix::try_new(2).unwrap().into();
            let b: WideB = FiveSuffix::try_new(4).unwrap().into();
            assert_eq!((a.into_inner(), b.into_inner()), (2, 4));
        }
    }

    // 6. Forwarded macro expression inside array length preserves operator precedence.
    mod forwarded_array_len {
        macro_rules! make_arr_model {
            ($n:expr, $m:expr) => {
                #[verin::model(no_proptest)]
                #[derive(Debug, Clone, PartialEq, Eq)]
                pub struct ArrModel {
                    #[verin(1..=2)]
                    x: u8,
                    a: [u8; $n * 2],
                    nested: [[u8; $n * 2]; $m * 2],
                }
            };
        }

        make_arr_model!(1 + 1, 1 + 2);

        pub fn verify() {
            let m = ArrModel::try_new(1, [0; 4], [[1; 4]; 6]).unwrap();
            assert_eq!(m.a().len(), 4);
            assert_eq!(m.nested().len(), 6);
            assert_eq!(m.nested()[0].len(), 4);

            #[cfg(feature = "schemars")]
            {
                drop(schemars::schema_for!(ArrModel));
            }
        }
    }

    #[test]
    fn wave_17d2_hygiene_and_precedence_regressions_hold() {
        #[cfg(feature = "serde")]
        delegated_marker_alias::verify();
        shadowed_assert_control::verify();
        local_const_pattern_hygiene::verify();
        serde_name_capture::verify();
        distinct_widens_to_targets::verify();
        forwarded_array_len::verify();
    }
}

/// Workspace feature-unification controls (`no_serde`, `no_schemars`,
/// `serde_cfg(...)`, `schemars_cfg(...)`) allow downstream crates to opt out of
/// or cfg-gate generated `serde` / `schemars` impls per type even when Cargo
/// unifies `verin/serde` or `verin/schemars` across a workspace.
mod emit_controls_integration {
    #[verin::domain(1..=10, no_serde, no_schemars)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct LocalOnlyCount(u8);

    // Proves `no_serde` genuinely suppresses generated `Serialize`/`Deserialize`
    // even when `verin/serde` is enabled, allowing custom manual codecs without conflict.
    #[cfg(feature = "serde")]
    impl serde::Serialize for LocalOnlyCount {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_u8(self.into_inner())
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserialize<'de> for LocalOnlyCount {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            let raw = u8::deserialize(d)?;
            Self::try_new(raw).map_err(serde::de::Error::custom)
        }
    }

    #[verin::closed_set(no_proptest, serde_cfg(any()), schemars_cfg(any()))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum UnexportedKind {
        Alpha,
        Beta,
    }

    // Proves `serde_cfg(any())` evaluates false and suppresses the impls cleanly.
    #[cfg(feature = "serde")]
    impl serde::Serialize for UnexportedKind {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_str(self.as_str())
        }
    }

    #[verin::closed_set(serde_cfg(all()), schemars_cfg(all()))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ExportedKind {
        #[verin(wire = "one")]
        One,
        #[verin(wire = "two")]
        Two,
    }

    #[verin::model(serde_cfg(feature = "serde"), schemars_cfg(all()))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct GatedModel {
        kind: ExportedKind,
    }

    #[verin::domain(chars(1..=8), no_serde, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InternalLabel(String);

    #[verin::domain(len(0..=4), serde_cfg(all()), schemars_cfg(all()))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GatedList<Item>(Vec<Item>);

    #[verin::domain(1..=9, serde_cfg(true), schemars_cfg(true))]
    #[derive(Debug)]
    struct AlwaysOn(u8);

    #[verin::closed_set(no_proptest, serde_cfg(false), schemars_cfg(false))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum AlwaysOff {
        Alpha,
    }

    #[verin::model(no_proptest, serde_cfg(false), schemars_cfg(false))]
    #[derive(Debug)]
    struct OffModel {
        count: AlwaysOff,
    }

    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for AlwaysOff {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            "own".into()
        }
        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({"const": "own"})
        }
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for OffModel {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            "own model".into()
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            AlwaysOff::json_schema(generator)
        }
    }
    // Custom impls compile only because `serde_cfg(false)` suppresses generated ones.
    #[cfg(feature = "serde")]
    impl serde::Serialize for AlwaysOff {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_str("own")
        }
    }
    #[cfg(feature = "serde")]
    impl serde::Serialize for OffModel {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            self.count().serialize(s)
        }
    }

    #[test]
    fn boolean_gates_turn_codecs_on_and_off() {
        let on = AlwaysOn::try_new(5).unwrap();
        let off = OffModel::new(AlwaysOff::Alpha);
        assert_eq!(on.as_inner(), &5);
        assert_eq!(off.count().as_str(), "Alpha");
        #[cfg(feature = "serde")]
        {
            assert_eq!(serde_json::to_string(&on).unwrap(), "5");
            assert_eq!(serde_json::to_string(&off).unwrap(), "\"own\"");
        }
        #[cfg(feature = "schemars")]
        assert_eq!(schemars::schema_for!(OffModel).get("const").unwrap(), "own");
        #[cfg(feature = "schemars")]
        assert_eq!(serde_json::to_value(schemars::schema_for!(AlwaysOn)).unwrap()["maximum"], 9);
    }

    #[test]
    fn per_type_serde_and_schemars_controls_honor_opt_out_and_cfg_gates() {
        let count = LocalOnlyCount::try_new(5).unwrap();
        assert_eq!(count.into_inner(), 5);
        assert_eq!(UnexportedKind::Alpha.as_str(), "Alpha");
        let label = InternalLabel::try_new("ok".to_owned()).unwrap();
        assert_eq!(label.as_str(), "ok");
        let model = GatedModel::new(ExportedKind::One);
        assert_eq!(*model.kind(), ExportedKind::One);
        let list = GatedList::try_new(vec![1_u8, 2]).unwrap();
        assert_eq!(list.as_inner(), &[1, 2]);

        #[cfg(feature = "serde")]
        {
            assert_eq!(serde_json::to_string(&count).unwrap(), "5");
            assert_eq!(serde_json::from_str::<LocalOnlyCount>("5").unwrap(), count);
            assert_eq!(serde_json::to_string(&UnexportedKind::Beta).unwrap(), "\"Beta\"");
            let mjson = serde_json::to_string(&model).unwrap();
            assert_eq!(serde_json::from_str::<GatedModel>(&mjson).unwrap(), model);
            let ljson = serde_json::to_string(&list).unwrap();
            assert_eq!(serde_json::from_str::<GatedList<u8>>(&ljson).unwrap(), list);
        }

        #[cfg(feature = "schemars")]
        {
            let ms = serde_json::to_value(schemars::schema_for!(GatedModel)).unwrap();
            assert_eq!(ms["type"], "object");
            let ls = serde_json::to_value(schemars::schema_for!(GatedList<u8>)).unwrap();
            assert_eq!(ls["type"], "array");
        }
    }
}

/// S17-A regressions covering singleton-cap generic distinct Serde (`L13`),
/// macro-hidden Serde/mask/binder names (`L19`, `L77`, `L78`, `L89`),
/// self-shadowing generic collections (`L72`), where-clause wire markers (`L73`),
/// higher-ranked `'de` bounds (`L74`), and local `macro_rules!` matchers (`L76`).
mod s17_a_hygiene_and_singleton_wire_regressions {
    use std::collections::BTreeMap;

    // --- L13: generic distinct Vec with singleton/empty caps requires WireInjective on Serialize & Deserialize ---
    #[verin::domain(len(0..=0), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AtMostZero<T>(Vec<T>);

    #[verin::domain(len(0..=1), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AtMostOne<T>(Vec<T>);

    #[verin::domain(len(0..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AtMostTwo<T>(Vec<T>);

    // --- L19: Serde internal names (__VerinVisitor/__VerinAccess/__VerinKeySeed) behind macros ---
    type __VerinVisitor = u8;
    type __VerinAccess = u16;
    type __VerinKeySeed = u32;

    macro_rules! visitor_ty {
        () => {
            __VerinVisitor
        };
    }
    macro_rules! access_ty {
        () => {
            __VerinAccess
        };
    }
    macro_rules! key_seed_ty {
        () => {
            __VerinKeySeed
        };
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroSerdeCheckedModel {
        #[verin(1..=10)]
        a: visitor_ty!(),
        #[verin(1..=20)]
        b: access_ty!(),
        #[verin(1..=30)]
        c: key_seed_ty!(),
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroSerdeCompositeModel {
        a: visitor_ty!(),
        b: access_ty!(),
        c: key_seed_ty!(),
    }

    // Per-element tuple seeds must not shadow macro-hidden caller types or the
    // generated `__VerinFieldElem*` aliases.
    type __VerinFieldElem0_0 = u8;

    macro_rules! elem_ty {
        () => {
            __VerinFieldElem0_0
        };
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroSerdeTupleModel {
        a: (elem_ty!(), access_ty!()),
        b: (key_seed_ty!(), visitor_ty!(), access_ty!()),
        c: elem_ty!(),
    }

    // --- L72: collection type parameter shadowing struct name, error name, or distinct checker ---
    // Note: std `#[derive(...)]` itself rejects `struct Batch<Batch>`, so omit std derives on
    // self-named type parameters to verify Verin's own generated impls compile cleanly.
    #[verin::domain(len(1..=4))]
    pub struct Batch<Batch>(Vec<Batch>);

    #[verin::domain(len_entries(1..=4))]
    pub struct Lookup<Lookup, V>(BTreeMap<Lookup, V>);

    #[verin::domain(len(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Group<GroupError>(Vec<GroupError>);

    fn pair_key<T>(pair: &(u8, T)) -> &u8 {
        &pair.0
    }

    #[verin::domain(len(1..=4), distinct_by(pair_key))]
    #[derive(Debug, PartialEq, Eq)]
    pub struct DistinctBox<__VerinDistinctDistinctBox>(Vec<(u8, __VerinDistinctDistinctBox)>);

    #[verin::domain(len(1..=4), distinct_by(pair_key, wire_key_preserving))]
    #[derive(Debug, PartialEq, Eq)]
    pub struct DistinctWire<__VerinDistinctDistinctWire>(Vec<(u8, __VerinDistinctDistinctWire)>);

    // --- L73: wire marker type mentioned only in a `where` clause ---
    pub struct __VerinWireMarker;
    pub trait MarkerBound<M> {}
    impl MarkerBound<__VerinWireMarker> for u8 {}

    #[verin::domain(len(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WhereMarkerVec<T>(Vec<T>)
    where
        T: MarkerBound<__VerinWireMarker>;

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WhereMarkerMap<K, V>(BTreeMap<K, V>)
    where
        K: MarkerBound<__VerinWireMarker>;

    // --- L74: higher-ranked `for<'de>` bounds in generic collections ---
    pub trait HrtbBound<'a> {}
    impl HrtbBound<'_> for u8 {}

    #[verin::domain(len(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct HrtbVec<T>(Vec<T>)
    where
        T: for<'de> HrtbBound<'de>;

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct HrtbMap<K, V>(BTreeMap<K, V>)
    where
        K: for<'de> HrtbBound<'de>;

    // --- L76: local `macro_rules!` matcher with `(Self)` must stay intact ---
    static MOD_BUCKETS: [u8; 4] = [0, 1, 2, 3];
    fn mod_key<const W: usize>(x: &u8) -> &u8 {
        &MOD_BUCKETS[(*x as usize) % W]
    }

    #[verin::domain(len(0..=4), distinct_by(mod_key::<{
        #[allow(unused_macro_rules)]
        macro_rules! width {
            (Self) => { 2 };
            ($other:ident) => { 3 };
        }
        width!(Self)
    }>))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroMatcherDistinct(Vec<u8>);

    // --- L77 & L78: local helper masks must never capture predicates, bounds, or const array lengths ---
    #[allow(non_upper_case_globals)]
    const __verin_raw: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_actual: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_ch: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_arg_0: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_collector: u8 = 2;
    #[allow(non_upper_case_globals)]
    const __verin_candidate: u8 = 2;
    #[allow(non_upper_case_globals)]
    const __verin_err: u8 = 2;
    #[allow(non_upper_case_globals)]
    const __verin_report: u8 = 2;
    #[allow(non_upper_case_globals)]
    const __verin_fmt: u8 = 2;
    #[allow(non_upper_case_globals)]
    const __verin_inner: u8 = 2;
    #[allow(non_upper_case_globals)]
    const __verin_max_errors: u8 = 2;
    #[allow(non_upper_case_globals)]
    const __verin_generator: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_serializer: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_deserializer: usize = 2;

    macro_rules! hidden_check_target {
        () => {
            u8::try_from(__verin_arg_0).unwrap_or(0)
                + __verin_collector
                + __verin_candidate
                + __verin_err
                + __verin_report
                + __verin_fmt
                + __verin_inner
                + __verin_max_errors
                - 14
        };
    }

    macro_rules! hidden_raw_cap {
        () => {
            __verin_raw
        };
    }
    macro_rules! hidden_actual_cap {
        () => {
            __verin_actual
        };
    }
    macro_rules! hidden_deser_cap {
        () => {
            __verin_deserializer
        };
    }
    macro_rules! hidden_gen_cap {
        () => {
            __verin_generator
        };
    }
    macro_rules! hidden_arr_arg {
        () => {
            [u8; __verin_arg_0]
        };
    }
    macro_rules! hidden_arr_gen {
        () => {
            [u8; __verin_generator]
        };
    }

    #[verin::model]
    #[verin::check(NotTwo, "v must equal 2", |m: &Self| *m.v() == hidden_check_target!())]
    #[derive(Debug, PartialEq, Eq)]
    pub struct HiddenSelfRefModel {
        v: u8,
        direct_arg: [u8; __verin_arg_0],
        macro_arg: hidden_arr_arg!(),
        direct_gen: [u8; __verin_generator],
        macro_gen: hidden_arr_gen!(),
    }

    #[verin::model]
    #[verin::check(NotTwo, "v must equal 2", exec = |v: &u8| *v == hidden_check_target!())]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct HiddenExecModel {
        v: u8,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct HiddenCompositeArrModel {
        direct_arg: [u8; __verin_arg_0],
        macro_arg: hidden_arr_arg!(),
        macro_gen: hidden_arr_gen!(),
    }

    #[verin::domain(bytes(1..=__verin_actual))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DirectActualStr(String);

    #[verin::domain(bytes(1..=Hold::<{ hidden_actual_cap!() }>::USIZE_VAL))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroActualStr(String);

    #[verin::domain(chars(1..=__verin_raw))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DirectRawCharsStr(String);

    #[verin::domain(bytes(1..=__verin_ch))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DirectChStr(String);

    #[verin::domain(bytes(1..=__verin_deserializer))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DirectDeserStr(String);

    #[verin::domain(bytes(1..=Hold::<{ hidden_deser_cap!() }>::USIZE_VAL))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroDeserStr(String);

    #[verin::domain(len(1..=__verin_raw))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DirectRawVec(Vec<u8>);

    #[verin::domain(len(1..=__verin_generator))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DirectGenVec(Vec<u8>);

    #[verin::domain(len(1..=Hold::<{ hidden_gen_cap!() }>::USIZE_VAL))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroGenVec(Vec<u8>);

    #[verin::domain(len_entries(1..=__verin_generator))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DirectGenMap(BTreeMap<u8, u8>);

    #[verin::domain(len_entries(1..=Hold::<{ hidden_raw_cap!() }>::USIZE_VAL))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MacroRawMap(BTreeMap<u8, u8>);

    #[verin::domain(len(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WhereConstVec<T>(Vec<T>)
    where
        [u8; __verin_raw]: Sized,
        [u8; __verin_generator]: Sized,
        [u8; __verin_serializer]: Sized,
        [u8; __verin_deserializer]: Sized;

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WhereConstMap<K, V>(BTreeMap<K, V>)
    where
        [u8; __verin_raw]: Sized,
        [u8; __verin_generator]: Sized,
        [u8; __verin_serializer]: Sized,
        [u8; __verin_deserializer]: Sized;

    // --- L89: generated const parameter `N` / `N_` must not capture macro-hidden constant ---
    const N: u8 = 1;
    const N_: usize = 8;

    pub struct Hold<const C: usize>;
    impl<const C: usize> Hold<C> {
        #[allow(clippy::cast_possible_truncation)]
        pub const VAL: u8 = C as u8;
        pub const USIZE_VAL: usize = C;
    }

    macro_rules! hidden_limit {
        () => {
            N_
        };
    }

    #[verin::domain(N..=Hold::<{ hidden_limit!() }>::VAL)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct MacroConstParamNum(u8);

    #[verin::domain(N..=Hold::<{ hidden_limit!() }>::VAL)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct MacroConstParamNonZero(core::num::NonZeroU8);

    #[verin::domain(index_below(Hold::<{ hidden_limit!() }>::USIZE_VAL))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct MacroConstParamIndex(usize);

    #[test]
    #[allow(clippy::too_many_lines)]
    fn s17_a_all_nine_hygiene_and_wire_regressions_hold() {
        // L13: singleton/empty/two-cap generic distinct Vec wire checks
        assert_eq!(AtMostZero::<u8>::try_new(vec![]).unwrap().as_inner().len(), 0);
        assert_eq!(AtMostOne::<u8>::try_new(vec![7]).unwrap().as_inner(), &[7]);
        assert_eq!(AtMostTwo::<u8>::try_new(vec![7, 8]).unwrap().as_inner(), &[7, 8]);
        assert!(AtMostTwo::<u8>::try_new(vec![7, 7]).is_err());

        #[cfg(feature = "serde")]
        {
            trait NotSer {
                fn is_ser(&self) -> bool {
                    false
                }
            }
            impl<T> NotSer for &Probe<T> {}
            trait NotDe {
                fn is_de(&self) -> bool {
                    false
                }
            }
            impl<T> NotDe for &Probe<T> {}
            struct Probe<T>(core::marker::PhantomData<T>);
            impl<T: serde::Serialize> Probe<T> {
                #[allow(clippy::unused_self)]
                fn is_ser(&self) -> bool {
                    true
                }
            }
            impl<T: serde::de::DeserializeOwned> Probe<T> {
                #[allow(clippy::unused_self)]
                fn is_de(&self) -> bool {
                    true
                }
            }
            let p0_ok = Probe::<AtMostZero<u8>>(core::marker::PhantomData);
            let p1_ok = Probe::<AtMostOne<u8>>(core::marker::PhantomData);
            let p2_ok = Probe::<AtMostTwo<u8>>(core::marker::PhantomData);
            assert!(p0_ok.is_ser() && p0_ok.is_de());
            assert!(p1_ok.is_ser() && p1_ok.is_de());
            assert!(p2_ok.is_ser() && p2_ok.is_de());

            let p0_bad = Probe::<AtMostZero<Option<()>>>(core::marker::PhantomData);
            let p1_bad = Probe::<AtMostOne<Option<()>>>(core::marker::PhantomData);
            let p2_bad = Probe::<AtMostTwo<Option<()>>>(core::marker::PhantomData);
            assert!(!(&p0_bad).is_ser() && !(&p0_bad).is_de());
            assert!(!(&p1_bad).is_ser() && !(&p1_bad).is_de());
            assert!(!(&p2_bad).is_ser() && !(&p2_bad).is_de());

            let s1 = serde_json::to_string(&AtMostOne::try_new(vec![9_u8]).unwrap()).unwrap();
            assert_eq!(serde_json::from_str::<AtMostOne<u8>>(&s1).unwrap().as_inner(), &[9]);
        }

        // L19: Serde internal names behind macros
        let cm = MacroSerdeCheckedModel::try_new(1, 2, 3).unwrap();
        assert_eq!(cm.into_parts(), (1, 2, 3));
        let comp = MacroSerdeCompositeModel::new(4, 5, 6);
        assert_eq!(comp.into_parts(), (4, 5, 6));
        #[cfg(feature = "serde")]
        {
            let j1 =
                serde_json::to_string(&MacroSerdeCheckedModel::try_new(1, 2, 3).unwrap()).unwrap();
            assert_eq!(
                serde_json::from_str::<MacroSerdeCheckedModel>(&j1).unwrap().into_parts(),
                (1, 2, 3)
            );
            let tuples = MacroSerdeTupleModel::new((4, 5), (6, 7, 8), 9);
            let tuples_json = serde_json::to_string(&tuples).unwrap();
            assert_eq!(serde_json::from_str::<MacroSerdeTupleModel>(&tuples_json).unwrap(), tuples);
            let j2 = serde_json::to_string(&MacroSerdeCompositeModel::new(4, 5, 6)).unwrap();
            assert_eq!(
                serde_json::from_str::<MacroSerdeCompositeModel>(&j2).unwrap().into_parts(),
                (4, 5, 6)
            );
        }

        // L72: self/error/checker-shadowing generic collections
        assert_eq!(Batch::try_new(vec![1_u8, 2]).unwrap().as_inner(), &[1, 2]);
        assert!(Batch::<u8>::try_new(vec![]).is_err());
        let mut m = BTreeMap::new();
        m.insert(1_u8, 10_u8);
        assert_eq!(Lookup::try_new(m.clone()).unwrap().as_inner().len(), 1);
        assert_eq!(Group::try_new(vec![3_u8]).unwrap().as_inner(), &[3]);
        assert!(DistinctBox::try_new(vec![(1, 10_u8), (1, 20_u8)]).is_err());
        assert_eq!(DistinctBox::try_new(vec![(1, 10_u8), (2, 20_u8)]).unwrap().as_inner().len(), 2);
        assert_eq!(
            DistinctWire::try_new(vec![(1, 10_u8), (2, 20_u8)]).unwrap().as_inner().len(),
            2
        );
        #[cfg(feature = "serde")]
        {
            let bj = serde_json::to_string(&Batch::try_new(vec![1_u8]).unwrap()).unwrap();
            assert_eq!(serde_json::from_str::<Batch<u8>>(&bj).unwrap().as_inner(), &[1]);
            let dj =
                serde_json::to_string(&DistinctWire::try_new(vec![(1, 10_u8)]).unwrap()).unwrap();
            assert_eq!(serde_json::from_str::<DistinctWire<u8>>(&dj).unwrap().as_inner().len(), 1);
        }
        #[cfg(feature = "schemars")]
        {
            assert_eq!(
                serde_json::to_value(schemars::schema_for!(Batch<u8>)).unwrap()["type"],
                "array"
            );
            assert_eq!(
                serde_json::to_value(schemars::schema_for!(Lookup<String, u8>)).unwrap()["type"],
                "object"
            );
        }

        // L73 & L74: where-clause wire markers and higher-ranked `for<'de>` bounds
        assert_eq!(WhereMarkerVec::try_new(vec![1_u8]).unwrap().as_inner(), &[1]);
        assert_eq!(WhereMarkerMap::try_new(m.clone()).unwrap().as_inner().len(), 1);
        assert_eq!(HrtbVec::try_new(vec![1_u8]).unwrap().as_inner(), &[1]);
        assert_eq!(HrtbMap::try_new(m.clone()).unwrap().as_inner().len(), 1);
        #[cfg(feature = "serde")]
        {
            let hj = serde_json::to_string(&HrtbVec::try_new(vec![2_u8]).unwrap()).unwrap();
            assert_eq!(serde_json::from_str::<HrtbVec<u8>>(&hj).unwrap().as_inner(), &[2]);
            let mj = serde_json::to_string(&WhereMarkerVec::try_new(vec![3_u8]).unwrap()).unwrap();
            assert_eq!(serde_json::from_str::<WhereMarkerVec<u8>>(&mj).unwrap().as_inner(), &[3]);
        }

        // L76: `macro_rules! width { (Self) => { 2 }; ($other:ident) => { 3 }; }` matches `Self` -> 2
        assert!(MacroMatcherDistinct::try_new(vec![0, 2]).is_err());
        assert_eq!(MacroMatcherDistinct::try_new(vec![0, 1]).unwrap().as_inner(), &[0, 1]);

        // L77 & L78: hidden local mask names in predicates, bounds, and const array lengths
        assert!(HiddenSelfRefModel::try_new(1, [0, 0], [0, 0], [0, 0], [0, 0]).is_err());
        assert!(HiddenSelfRefModel::try_new_all(1, [0, 0], [0, 0], [0, 0], [0, 0]).is_err());
        assert!(
            HiddenSelfRefModel::try_new_all_capped(4, 1, [0, 0], [0, 0], [0, 0], [0, 0]).is_err()
        );
        let ok_sr = HiddenSelfRefModel::try_new(2, [1, 2], [3, 4], [5, 6], [7, 8]).unwrap();
        assert_eq!(*ok_sr.v(), 2);
        assert!(HiddenExecModel::try_new(1).is_err());
        assert!(HiddenExecModel::try_new_all(1).is_err());
        assert_eq!(*HiddenExecModel::try_new(2).unwrap().v(), 2);
        let ok_ca = HiddenCompositeArrModel::new([1, 2], [3, 4], [5, 6]);
        assert_eq!(ok_ca.into_parts(), ([1, 2], [3, 4], [5, 6]));
        #[cfg(feature = "serde")]
        {
            let bad = serde_json::from_str::<HiddenExecModel>(r#"{"v":1}"#);
            assert!(bad.is_err());
            let good = serde_json::from_str::<HiddenExecModel>(r#"{"v":2}"#).unwrap();
            assert_eq!(*good.v(), 2);
        }

        assert!(DirectActualStr::try_new("ab".to_owned()).is_ok());
        assert!(DirectActualStr::try_new("abc".to_owned()).is_err());
        assert!(MacroActualStr::try_new("ab".to_owned()).is_ok());
        assert!(MacroActualStr::try_new("abc".to_owned()).is_err());
        assert!(DirectRawCharsStr::try_new("ab".to_owned()).is_ok());
        assert!(DirectRawCharsStr::try_new("abc".to_owned()).is_err());
        assert!(DirectChStr::try_new("ab".to_owned()).is_ok());
        assert!(DirectChStr::try_new("abc".to_owned()).is_err());
        assert!(DirectDeserStr::try_new("ab".to_owned()).is_ok());
        assert!(DirectDeserStr::try_new("abc".to_owned()).is_err());
        assert!(MacroDeserStr::try_new("ab".to_owned()).is_ok());
        assert!(MacroDeserStr::try_new("abc".to_owned()).is_err());
        assert!(DirectRawVec::try_new(vec![1, 2]).is_ok());
        assert!(DirectRawVec::try_new(vec![1, 2, 3]).is_err());
        assert!(DirectGenVec::try_new(vec![1, 2]).is_ok());
        assert!(DirectGenVec::try_new(vec![1, 2, 3]).is_err());
        assert!(MacroGenVec::try_new(vec![1, 2]).is_ok());
        assert!(MacroGenVec::try_new(vec![1, 2, 3]).is_err());
        assert!(DirectGenMap::try_new(m.clone()).is_ok());
        assert!(MacroRawMap::try_new(m.clone()).is_ok());
        assert_eq!(WhereConstVec::try_new(vec![1_u8]).unwrap().as_inner(), &[1]);
        assert_eq!(WhereConstMap::try_new(m).unwrap().as_inner().len(), 1);

        // L89: generated `const_new<const N_>` must not capture `N_` inside `hidden_limit!()`
        assert_eq!(*MacroConstParamNum::const_new::<8>().as_inner(), 8);
        assert!(MacroConstParamNum::try_new(9).is_err());
        assert_eq!(MacroConstParamNonZero::const_new::<8>().as_inner().get(), 8);
        assert!(MacroConstParamNonZero::try_new(core::num::NonZeroU8::new(9).unwrap()).is_err());
        assert_eq!(*MacroConstParamIndex::const_new::<7>().as_inner(), 7);
        assert!(MacroConstParamIndex::try_new(8).is_err());
    }
}

/// S16-E3: caller imports aliasing `Clone`/`Copy`/`Default`/`Deserialize` must
/// not corrupt generated error/helper derives or reject aliased derives.
mod s16_e3_derive_alias_hygiene {
    mod error_derives_under_shadowed_clone_and_copy {
        #![allow(dead_code, unused_imports)]

        use core::cmp::PartialOrd as Copy;
        use core::fmt::Debug as Clone;

        #[verin::model(no_serde, no_schemars, no_proptest)]
        pub struct ShadowModel {
            #[verin(1..=9)]
            n: u8,
        }

        #[verin::domain(1..=9, no_serde, no_schemars, no_proptest)]
        pub struct ShadowNum(u8);

        #[verin::domain(bytes(1..=8), borrowed = ShadowStrRef, no_serde, no_schemars, no_proptest)]
        pub struct ShadowStr(String);

        fn key_u8(x: &u8) -> &u8 {
            x
        }

        #[verin::domain(len(1..=4), distinct_by(key_u8), no_serde, no_schemars, no_proptest)]
        pub struct ShadowVec(Vec<u8>);

        #[verin::domain(len_entries(1..=4), no_serde, no_schemars, no_proptest)]
        pub struct ShadowMap(std::collections::BTreeMap<u8, u8>);

        #[verin::domain(1ms..=5s, no_serde, no_schemars, no_proptest)]
        pub struct ShadowDur(core::time::Duration);

        #[verin::domain(finite, no_serde, no_schemars, no_proptest)]
        pub struct ShadowFloat(f64);

        #[verin::domain(0.0..=1.0, no_serde, no_schemars, no_proptest)]
        pub struct ShadowFloatRange(f64);

        #[cfg(feature = "decimal")]
        #[verin::domain(0.01..=10.00, no_serde, no_schemars, no_proptest)]
        pub struct ShadowDec(rust_decimal::Decimal);

        #[cfg(feature = "url")]
        #[verin::domain(http_url, no_serde, no_schemars, no_proptest)]
        pub struct ShadowUrl(url::Url);

        #[cfg(feature = "uuid")]
        #[verin::domain(uuid_v4, no_serde, no_schemars, no_proptest)]
        pub struct ShadowUuid(uuid::Uuid);

        pub fn exercise() {
            assert!(ShadowModel::try_new(1).is_ok());
            assert!(ShadowModel::try_new(0).is_err());
            assert!(ShadowNum::try_new(1).is_ok());
            assert!(ShadowStr::try_new("ok".to_owned()).is_ok());
            assert!(ShadowStrRef::try_new("ok").is_ok());
            assert!(ShadowVec::try_new(vec![1, 2]).is_ok());
            assert!(ShadowVec::try_new(vec![1, 1]).is_err());
            assert!(ShadowMap::try_new([(1, 2)].into_iter().collect()).is_ok());
            assert!(ShadowDur::try_new(core::time::Duration::from_millis(2)).is_ok());
            assert!(ShadowFloat::try_new(1.5).is_ok());
            assert!(ShadowFloatRange::try_new(0.5).is_ok());
            #[cfg(feature = "decimal")]
            assert!(ShadowDec::try_new(rust_decimal::Decimal::ONE).is_ok());
            #[cfg(feature = "url")]
            assert!(ShadowUrl::try_new(url::Url::parse("https://example.com").unwrap()).is_ok());
            #[cfg(feature = "uuid")]
            assert!(
                ShadowUuid::try_new(uuid::Uuid::from_bytes([
                    0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 0,
                ]))
                .is_ok()
            );
        }
    }

    mod tags {
        pub use core::fmt::Debug as Default;
        pub use core::hash::Hash as Deserialize;
    }

    #[verin::model(no_serde, no_schemars, no_proptest)]
    #[derive(self::tags::Default, self::tags::Deserialize, Clone, PartialEq, Eq)]
    pub struct AliasedModel {
        #[verin(1..=5)]
        n: u8,
    }

    #[verin::domain(1..=5, no_serde, no_schemars, no_proptest)]
    #[derive(self::tags::Default, self::tags::Deserialize, Clone, Copy, PartialEq, Eq)]
    pub struct AliasedNum(u8);

    #[verin::domain(bytes(1..=5), no_serde, no_schemars, no_proptest)]
    #[derive(self::tags::Default, self::tags::Deserialize, Clone, PartialEq, Eq)]
    pub struct AliasedStr(String);

    #[verin::domain(len(1..=4), no_serde, no_schemars, no_proptest)]
    #[derive(self::tags::Default, self::tags::Deserialize, Clone, PartialEq, Eq)]
    pub struct AliasedVec(Vec<u8>);

    #[verin::domain(len_entries(1..=4), no_serde, no_schemars, no_proptest)]
    #[derive(self::tags::Default, self::tags::Deserialize, Clone, PartialEq, Eq)]
    pub struct AliasedMap(std::collections::BTreeMap<u8, u8>);

    #[verin::closed_set(no_serde, no_schemars, no_proptest)]
    #[derive(self::tags::Default, self::tags::Deserialize, Clone, Copy, PartialEq, Eq)]
    pub enum AliasedSet {
        Good,
        Bad,
    }

    fn require_debug<T: core::fmt::Debug>() {}

    #[test]
    fn shadowed_error_derives_and_aliased_default_or_deserialize_compile() {
        error_derives_under_shadowed_clone_and_copy::exercise();
        require_debug::<AliasedModel>();
        require_debug::<AliasedNum>();
        require_debug::<AliasedStr>();
        require_debug::<AliasedVec>();
        require_debug::<AliasedMap>();
        require_debug::<AliasedSet>();
        assert!(AliasedModel::try_new(2).is_ok());
        assert!(AliasedNum::try_new(2).is_ok());
        assert!(AliasedStr::try_new("ok".to_owned()).is_ok());
        assert!(AliasedVec::try_new(vec![1]).is_ok());
        assert!(AliasedMap::try_new([(1, 2)].into_iter().collect()).is_ok());
        assert_eq!(AliasedSet::parse("Good").unwrap(), AliasedSet::Good);
    }
}

/// All Verin macro families must compile cleanly under strict consumer
/// `#[forbid(dead_code, non_snake_case, non_camel_case_types)]` lint policies (`L100`).
#[forbid(dead_code, non_snake_case, non_camel_case_types)]
mod forbid_lint_policy {
    use core::time::Duration;
    use std::collections::BTreeMap;

    #[verin::domain(1..=20)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WideA(u16);

    #[verin::domain(1..=30)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WideB(u16);

    #[verin::domain(1..=10, widens_to(WideA, WideB))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Narrow(u16);

    #[verin::domain(10ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Timeout(Duration);

    #[verin::domain(bytes(1..=8), borrowed = SmallStrRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SmallStr(String);

    const fn key_u8(val: &u8) -> &u8 {
        val
    }

    #[verin::domain(len(0..=1), distinct_by(key_u8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TinyUnique(Vec<u8>);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SmallMap(BTreeMap<u8, u8>);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Kind {
        #[verin(wire = "a")]
        Alpha,
        Beta,
    }

    #[verin::model]
    #[verin::check(Ordered, "lo <= hi", exec = Self::is_ordered)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BoundedModel {
        #[verin(1..=10)]
        lo: u8,
        #[verin(1..=10)]
        hi: u8,
    }

    impl BoundedModel {
        #[allow(clippy::trivially_copy_pass_by_ref)]
        const fn is_ordered(lo: &u8, hi: &u8) -> bool {
            *lo <= *hi
        }
    }

    #[test]
    fn all_macro_families_compile_and_run_under_forbid_lints() {
        let narrow = Narrow::try_new(5).unwrap();
        let wide_a: WideA = narrow.widen();
        let wide_b: WideB = narrow.widen();
        assert_eq!(*wide_a.as_inner(), 5);
        assert_eq!(*wide_b.as_inner(), 5);
        assert_eq!(*narrow.widen_to_wide_a().as_inner(), 5);
        assert_eq!(*narrow.widen_to_wide_b().as_inner(), 5);
        assert_eq!(Timeout::try_new(Duration::from_millis(50)).unwrap().as_inner().as_millis(), 50);
        let text = SmallStr::try_new("ok".to_owned()).unwrap();
        assert_eq!(text.as_domain_ref().as_str(), "ok");
        assert_eq!(SmallStrRef::try_new("hi").unwrap().as_str(), "hi");
        assert_eq!(TinyUnique::try_new(vec![1]).unwrap().as_inner(), &[1]);
        assert_eq!(SmallMap::try_new([(1, 2)].into_iter().collect()).unwrap().len(), 1);
        assert_eq!(Kind::parse("a").unwrap(), Kind::Alpha);
        assert_eq!(Kind::Beta.as_str(), "Beta");
        let model = BoundedModel::try_new(2, 5).unwrap();
        assert_eq!((*model.lo(), *model.hi()), (2, 5));
        assert_eq!(model.into_parts(), (2, 5));
    }
}

/// `#[derive(verin::Value)]` must bound stored field types rather than unstored
/// generic family, predicate, or marker parameters (`L113`).
mod value_derive_stored_fields {
    use core::cell::Cell;
    use core::marker::PhantomData;
    use core::num::NonZeroU8;

    trait Family {
        type Elem;
    }

    struct NonValueFamily(#[allow(dead_code)] Cell<u8>);

    impl Family for NonValueFamily {
        type Elem = NonZeroU8;
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    struct FamilyBox<F: Family>(Vec<F::Elem>);

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    enum FamilyEnum<F: Family> {
        Empty,
        Items(Vec<F::Elem>),
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    struct RefinedWrapper<P>(verin::Refined<u8, P>);

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    struct MarkerTagged<M>(u8, PhantomData<M>);

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    struct RecursiveWithParam<T>(Option<Box<(T, Self)>>);

    mod colliding_inner {
        #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
        pub struct SameName<T>(pub T);
    }

    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    struct SameName<T>(colliding_inner::SameName<T>);

    fn require_value<T: verin::Value>(_: &T) {}

    #[test]
    fn projected_refined_and_phantom_generic_carriers_implement_value() {
        let rec: RecursiveWithParam<u8> =
            RecursiveWithParam(Some(Box::new((1, RecursiveWithParam(None)))));
        let same: SameName<u8> = SameName(colliding_inner::SameName(2));
        require_value(&rec);
        require_value(&same);
        let nz = NonZeroU8::new(3).unwrap();
        require_value(&FamilyBox::<NonValueFamily>(vec![nz]));
        require_value(&FamilyEnum::<NonValueFamily>::Empty);
        require_value(&FamilyEnum::<NonValueFamily>::Items(vec![nz]));
        let refined = verin::Refined::<u8, verin::AtLeast<1>>::try_new(4).unwrap();
        require_value(&RefinedWrapper(refined));
        require_value(&MarkerTagged::<NonValueFamily>(9, PhantomData));
    }
}

/// Redundant `non_empty` pruned after a positive-length or path predicate must
/// not reserve the `Empty` variant name against `predicate(Empty)` (`L114`).
mod pruned_empty_custom_predicate {
    pub struct Empty;
    impl verin::Predicate<str> for Empty {
        type Error = &'static str;
        fn check(value: &str) -> Result<(), Self::Error> {
            if value == "void" { Err("must not be void") } else { Ok(()) }
        }
    }

    #[verin::domain(bytes(1..=4), non_empty, predicate(Empty))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BytesPruned(String);

    #[verin::domain(chars(1..=4), non_empty, predicate(Empty))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct CharsPruned(String);

    #[verin::domain(bytes(2 | 4), non_empty, predicate(Empty))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct EitherPruned(String);

    #[verin::domain(printable_line, bytes(1..=4), non_empty, predicate(Empty))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct LatePruned(String);

    #[test]
    fn pruned_non_empty_allows_custom_empty_predicate_with_exhaustive_error_match() {
        let bytes_msg = match BytesPruned::try_new("void".to_owned()).unwrap_err() {
            BytesPrunedError::Empty(msg) => Some(msg),
            BytesPrunedError::ByteLen { .. } => None,
        };
        assert_eq!(bytes_msg, Some("must not be void"));
        let chars_msg = match CharsPruned::try_new("void".to_owned()).unwrap_err() {
            CharsPrunedError::Empty(msg) => Some(msg),
            CharsPrunedError::CharLen { .. } => None,
        };
        assert_eq!(chars_msg, Some("must not be void"));
        let either_msg = match EitherPruned::try_new("void".to_owned()).unwrap_err() {
            EitherPrunedError::Empty(msg) => Some(msg),
            EitherPrunedError::ByteLen { .. } => None,
        };
        assert_eq!(either_msg, Some("must not be void"));
        let late_msg = match LatePruned::try_new("void".to_owned()).unwrap_err() {
            LatePrunedError::Empty(msg) => Some(msg),
            LatePrunedError::InvalidChar { .. } | LatePrunedError::ByteLen { .. } => None,
        };
        assert_eq!(late_msg, Some("must not be void"));
        assert_eq!(BytesPruned::try_new("ok".to_owned()).unwrap().as_str(), "ok");
    }
}

/// Unused `#[deprecated]` declarations across every Verin macro family must
/// compile cleanly under `#[deny(deprecated)]` while non-deprecated items emit
/// zero `#[allow(deprecated)]` overrides (`#[forbid(deprecated)]`) (`L115`).
#[deny(deprecated)]
mod unused_deprecated_declarations {
    use core::time::Duration;
    use std::collections::BTreeMap;

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum PaymentMethod {
        Card,
        #[deprecated(note = "legacy")]
        Legacy,
        #[deprecated(note = "legacy wire")]
        #[verin(wire = "old_wire")]
        LegacyWire,
    }

    #[deprecated(note = "use NewStatus")]
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum OldStatus {
        Open,
        Closed,
    }

    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ActiveWide(u16);

    #[verin::domain(1..=200)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ActiveWider(u16);

    #[deprecated(note = "old int")]
    #[verin::domain(1..=10, widens_to(ActiveWide, ActiveWider))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OldInt(u16);

    #[deprecated(note = "old str")]
    #[verin::domain(bytes(1..=8), borrowed = OldStrRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldStr(String);

    #[deprecated(note = "old dur")]
    #[verin::domain(10ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OldDur(Duration);

    #[deprecated(note = "old float")]
    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct OldFloat(f64);

    #[deprecated(note = "old finite")]
    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct OldFinite(f64);

    #[cfg(feature = "decimal")]
    #[deprecated(note = "old dec")]
    #[verin::domain(max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OldDec(rust_decimal::Decimal);

    #[cfg(feature = "url")]
    #[deprecated(note = "old url")]
    #[verin::domain(http_url)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldUrl(url::Url);

    #[cfg(feature = "uuid")]
    #[deprecated(note = "old uuid")]
    #[verin::domain(uuid_v4)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OldUuid(uuid::Uuid);

    const fn dep_key(val: &u8) -> &u8 {
        val
    }

    #[deprecated(note = "old vec")]
    #[verin::domain(len(1..=4), distinct_by(dep_key))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldVec(Vec<u8>);

    #[deprecated(note = "old map")]
    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldMap(BTreeMap<u8, u8>);

    #[deprecated(note = "old self-bounded numeric")]
    #[verin::domain(Self::MIN..=Self::MAX)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OldSelfBounded(u8);
    #[allow(deprecated)]
    impl OldSelfBounded {
        pub const MIN: u8 = 1;
        pub const MAX: u8 = 10;
    }

    #[deprecated(note = "old self-bounded string")]
    #[verin::domain(bytes(Self::MIN..=Self::MAX), borrowed = OldSelfStrRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldSelfStr(String);
    #[allow(deprecated)]
    impl OldSelfStr {
        pub const MIN: usize = 1;
        pub const MAX: usize = 8;
    }

    #[deprecated(note = "old self-bounded vec")]
    #[verin::domain(len(Self::MIN..=Self::MAX))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldSelfVec(Vec<u8>);
    #[allow(deprecated)]
    impl OldSelfVec {
        pub const MIN: usize = 1;
        pub const MAX: usize = 4;
    }

    #[deprecated(note = "old self-bounded map")]
    #[verin::domain(len_entries(Self::MIN..=Self::MAX))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldSelfMap(BTreeMap<u8, u8>);
    #[allow(deprecated)]
    impl OldSelfMap {
        pub const MIN: usize = 1;
        pub const MAX: usize = 4;
    }

    #[deprecated(note = "old model")]
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldCompositeModel {
        id: u8,
    }

    #[deprecated(note = "old checked")]
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OldCheckedModel {
        #[verin(1..=10)]
        id: u8,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ActiveModelWithDeprecatedField {
        id: u8,
        #[deprecated(note = "legacy field")]
        legacy_code: u8,
    }

    #[deprecated(note = "old value struct")]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
    pub struct OldValueStruct(u8);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
    pub enum ActiveValueWithDeprecatedVariant {
        Active,
        #[deprecated(note = "old variant")]
        Legacy(u8),
    }

    #[forbid(deprecated)]
    mod non_deprecated_forbid_control {
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct CleanNum(u8);

        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum CleanSet {
            Only,
        }

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct CleanModel {
            #[verin(1..=10)]
            x: u8,
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
        pub struct CleanVal(u8);

        pub fn exercise() {
            assert_eq!(*CleanNum::try_new(2).unwrap().as_inner(), 2);
            assert_eq!(CleanSet::Only.as_str(), "Only");
            assert_eq!(*CleanModel::try_new(3).unwrap().x(), 3);
            let _ = CleanVal(1);
        }
    }

    #[test]
    fn unused_deprecated_declarations_compile_under_deny_deprecated() {
        assert_eq!(PaymentMethod::Card.as_str(), "Card");
        let m = ActiveModelWithDeprecatedField::new(7, 0);
        assert_eq!(*m.id(), 7);
        let _ = ActiveValueWithDeprecatedVariant::Active;
        non_deprecated_forbid_control::exercise();
    }
}

/// Regression test (`L112`): normalized string domains whose alphabet implies
/// the normalization postcondition omit the unreachable `NotNormalized` variant
/// on their borrowed `RefError` enum, while non-implied domains keep it.
mod implied_borrowed_normalization_error {
    #[verin::domain(
        normalize(trim, ascii_uppercase),
        chars(2..=3),
        each_char(ascii_uppercase | ascii_digit),
        borrowed = CarrierCodeRef,
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct CarrierCode(String);

    #[verin::domain(
        normalize(trim_ascii, ascii_lowercase),
        non_empty,
        each_char(ascii_hexdigit_lower | '-'),
        borrowed = HexSlugRef,
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct HexSlug(String);

    #[verin::domain(
        normalize(trim, ascii_uppercase),
        each_char(ascii_uppercase | '-'),
        each_char(ascii_alphanumeric | '-'),
        borrowed = SplitAlphaRef,
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SplitAlpha(String);

    pub struct StartsWithA;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct MustStartWithA;
    impl core::fmt::Display for MustStartWithA {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str("must start with A")
        }
    }
    impl core::error::Error for MustStartWithA {}
    impl verin::Predicate<str> for StartsWithA {
        type Error = MustStartWithA;
        fn check(value: &str) -> Result<(), Self::Error> {
            if value.starts_with('A') { Ok(()) } else { Err(MustStartWithA) }
        }
    }

    #[verin::domain(
        normalize(trim, ascii_uppercase),
        each_char(ascii_uppercase | ascii_digit),
        predicate(StartsWithA),
        borrowed = PrefixedCodeRef,
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PrefixedCode(String);

    // Control: `ascii_alphabetic` allows lowercase, so `NotNormalized` IS reachable!
    #[verin::domain(
        normalize(trim, ascii_uppercase),
        non_empty,
        each_char(ascii_alphabetic),
        borrowed = MixedCaseRef,
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MixedCase(String);

    // Soundness regression: ASCII vertical tab `\x0b` IS trimmed by Unicode `str::trim`
    // (`IsTrimmed`), so `NotNormalized` MUST remain reachable under `normalize(trim)`,
    // whereas `str::trim_ascii` (`IsAsciiTrimmed`) does NOT trim `\x0b`.
    #[verin::domain(
        normalize(trim),
        each_char(ascii_uppercase | '\x0b'),
        borrowed = VtTrimRef,
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct VtTrim(String);

    #[verin::domain(
        normalize(trim_ascii),
        each_char(ascii_uppercase | '\x0b'),
        borrowed = VtTrimAsciiRef,
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct VtTrimAscii(String);

    #[test]
    fn exhaustive_domain_only_match_when_implied_and_not_normalized_kept_when_reachable() {
        // Exhaustive proof over all 128 ASCII bytes that `(!is_ascii_whitespace && b != 0x0B)`
        // matches Unicode `!char::is_whitespace` identically.
        for b in 0_u8..128_u8 {
            assert_eq!(!b.is_ascii_whitespace() && b != 0x0B, !(b as char).is_whitespace());
        }
        assert_eq!(VtTrimRef::try_new("\x0b").unwrap_err(), VtTrimRefError::NotNormalized);
        assert_eq!(VtTrimRef::try_new("A\x0bB").unwrap().as_str(), "A\x0bB");
        assert_eq!(VtTrimAsciiRef::try_new("\x0b").unwrap().as_str(), "\x0b");
        let VtTrimAsciiRefError::Domain(vt_err) = VtTrimAsciiRef::try_new("a").unwrap_err();
        assert_eq!(vt_err, VtTrimAsciiError::InvalidChar { byte_offset: 0, ch: 'a' });
        let ok = CarrierCodeRef::try_new("AA1").unwrap();
        assert_eq!(ok.as_str(), "AA1");
        // Irrefutable `let` destructuring proves `Domain` is the sole variant
        // (i.e. `NotNormalized` does not exist on `CarrierCodeRefError`).
        let CarrierCodeRefError::Domain(e1) = CarrierCodeRef::try_new("aa").unwrap_err();
        assert_eq!(e1, CarrierCodeError::InvalidChar { byte_offset: 0, ch: 'a' });
        let CarrierCodeRefError::Domain(e2) = CarrierCodeRef::try_new("A").unwrap_err();
        assert_eq!(e2, CarrierCodeError::CharLen { actual: 1 });
        let owned = CarrierCode::try_new("  aa1  ".to_owned()).unwrap();
        assert_eq!(owned.as_domain_ref().as_str(), "AA1");

        assert_eq!(HexSlugRef::try_new("0a-f").unwrap().as_str(), "0a-f");
        let HexSlugRefError::Domain(hex_err) = HexSlugRef::try_new("0A").unwrap_err();
        assert_eq!(hex_err, HexSlugError::InvalidChar { byte_offset: 1, ch: 'A' });

        assert_eq!(SplitAlphaRef::try_new("AB-C").unwrap().as_str(), "AB-C");
        let SplitAlphaRefError::Domain(split_err) = SplitAlphaRef::try_new("aB").unwrap_err();
        assert_eq!(split_err, SplitAlphaError::InvalidChar { byte_offset: 0, ch: 'a' });

        assert_eq!(PrefixedCodeRef::try_new("A1").unwrap().as_str(), "A1");
        let PrefixedCodeRefError::Domain(pref_err) = PrefixedCodeRef::try_new("B1").unwrap_err();
        assert_eq!(pref_err, PrefixedCodeError::StartsWithA(MustStartWithA));

        // Control: `MixedCaseRef` accepts "ab" under `each_char(ascii_alphabetic)`,
        // so `NotNormalized` is genuinely reachable and preserved.
        assert_eq!(MixedCaseRef::try_new("ab").unwrap_err(), MixedCaseRefError::NotNormalized);
        assert_eq!(MixedCaseRef::try_new("AB").unwrap().as_str(), "AB");
    }
}

/// Regression test (`LEDGER.md` d45d13a hygiene probes): caller extension traits
/// defining `__verin_read_labeled` on `T`, `&T`, or `&&T` must never cause E0034
/// or silently hijack/mutate plain or labeled model fields.
#[cfg(feature = "serde")]
mod serde_extension_trait_isolation {
    mod evil_by_ref {
        use serde::Deserialize;
        pub trait Read {
            fn __verin_read_labeled<'de, D: serde::Deserializer<'de>, L>(
                self,
                d: D,
                _: L,
            ) -> Result<u8, D::Error>;
        }
        impl<T> Read for &T {
            fn __verin_read_labeled<'de, D: serde::Deserializer<'de>, L>(
                self,
                d: D,
                _: L,
            ) -> Result<u8, D::Error> {
                u8::deserialize(d).map(|x| x ^ 1)
            }
        }
    }

    mod evil_by_val {
        use serde::Deserialize;
        pub trait ReadVal {
            fn __verin_read_labeled<'de, D: serde::Deserializer<'de>, L>(
                self,
                d: D,
                _: L,
            ) -> Result<u8, D::Error>;
        }
        impl<T> ReadVal for T {
            fn __verin_read_labeled<'de, D: serde::Deserializer<'de>, L>(
                self,
                d: D,
                _: L,
            ) -> Result<u8, D::Error> {
                u8::deserialize(d).map(|x| x ^ 1)
            }
        }
    }

    #[verin::domain(1..=3)]
    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    pub struct Count(u8);

    mod scoped_ref {
        #[allow(unused_imports)]
        use super::evil_by_ref::Read as _;

        #[verin::model]
        #[derive(Debug, Copy, Clone, PartialEq, Eq)]
        pub struct Frame {
            raw: u8,
        }

        #[verin::model]
        #[derive(Debug, Copy, Clone, PartialEq, Eq)]
        pub struct Ticket {
            count: super::Count,
        }
    }

    mod scoped_val {
        #[allow(unused_imports)]
        use super::evil_by_val::ReadVal as _;

        #[verin::model]
        #[derive(Debug, Copy, Clone, PartialEq, Eq)]
        pub struct FrameVal {
            raw: u8,
        }

        #[verin::model]
        #[derive(Debug, Copy, Clone, PartialEq, Eq)]
        pub struct TicketVal {
            count: super::Count,
        }
    }

    #[test]
    fn caller_extension_traits_cannot_hijack_or_ambiguate_model_fields() {
        let f_ref: scoped_ref::Frame = serde_json::from_str(r#"{"raw":0}"#).unwrap();
        assert_eq!(*f_ref.raw(), 0);
        let f_val: scoped_val::FrameVal = serde_json::from_str(r#"{"raw":0}"#).unwrap();
        assert_eq!(*f_val.raw(), 0);

        let t_ref: scoped_ref::Ticket = serde_json::from_str(r#"{"count":1}"#).unwrap();
        assert_eq!(*t_ref.count().as_inner(), 1);
        let t_err =
            serde_json::from_str::<scoped_ref::Ticket>(r#"{"count":0}"#).unwrap_err().to_string();
        assert!(t_err.contains("field `count`: "), "{t_err}");

        let t_val: scoped_val::TicketVal = serde_json::from_str(r#"{"count":2}"#).unwrap();
        assert_eq!(*t_val.count().as_inner(), 2);
        let val_err = serde_json::from_str::<scoped_val::TicketVal>(r#"{"count":0}"#)
            .unwrap_err()
            .to_string();
        assert!(val_err.contains("field `count`: "), "{val_err}");
    }
}

#[cfg(feature = "serde")]
mod serde_reader_selection {
    use std::collections::BTreeMap;

    struct LenEntriesLimit;
    impl LenEntriesLimit {
        const MAX: i128 = 5;
    }

    #[verin::domain(1..=LenEntriesLimit::MAX)]
    #[derive(Debug, PartialEq, Eq)]
    struct BoundCount(u8);

    struct LenItemsLimit;
    impl LenItemsLimit {
        const END: usize = 3;
    }

    #[verin::domain(index_below(LenItemsLimit::END))]
    #[derive(Debug, PartialEq, Eq)]
    struct BoundSlot(usize);

    #[verin::domain(len_entries(1..=Self::MAX))]
    #[derive(Debug, PartialEq, Eq)]
    struct DistinctDirectory(BTreeMap<String, u8>);

    impl DistinctDirectory {
        const MAX: usize = 1;
    }

    #[test]
    fn bound_constant_names_never_select_collection_readers() {
        let count = BoundCount::try_new(5).unwrap();
        assert_eq!(serde_json::from_str::<BoundCount>("5").unwrap(), count);
        assert_eq!(serde_json::to_string(&count).unwrap(), "5");
        assert!(serde_json::from_str::<BoundCount>("6").is_err());

        let slot = BoundSlot::try_new(2).unwrap();
        assert_eq!(serde_json::from_str::<BoundSlot>("2").unwrap(), slot);
        assert_eq!(serde_json::to_string(&slot).unwrap(), "2");
        assert!(serde_json::from_str::<BoundSlot>("3").is_err());
    }

    #[test]
    fn map_domain_named_distinct_uses_map_reader_even_with_self_bound() {
        let dir = DistinctDirectory::try_new(BTreeMap::from([("a".to_owned(), 1)])).unwrap();
        let wire = r#"{"a":1}"#;
        assert_eq!(serde_json::from_str::<DistinctDirectory>(wire).unwrap(), dir);
        assert_eq!(serde_json::to_string(&dir).unwrap(), wire);
        assert!(serde_json::from_str::<DistinctDirectory>(r#"{"a":1,"b":2}"#).is_err());
    }
}

/// Caller macros expanding to `__VerinWireMarker` must never let a generic
/// collection claim `WireInjective` or `NonNullWire` for a lossy carrier.
#[cfg(feature = "serde")]
mod macro_hidden_wire_marker {
    use std::collections::BTreeMap;
    use std::marker::PhantomData;
    use std::net::{Ipv6Addr, SocketAddrV6};

    use proptest::prelude::*;
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use verin::{DomainType, NonNullWire, WireInjective};

    macro_rules! hidden_types {
        ($case:ident, key: $key:ty, value: $value:ty) => {
            mod $case {
                pub mod key {
                    type __VerinWireMarker = $key;
                    macro_rules! hidden {
                        () => {
                            __VerinWireMarker
                        };
                    }

                    #[verin::domain(len_entries(1..=2), no_proptest, no_schemars)]
                    pub struct KeyMap<V>(std::collections::BTreeMap<hidden!(), V>);
                }
                pub mod value {
                    type __VerinWireMarker = $value;
                    macro_rules! hidden {
                        () => {
                            __VerinWireMarker
                        };
                    }

                    #[verin::domain(len_entries(1..=2), no_proptest, no_schemars)]
                    pub struct ValueMap<K>(std::collections::BTreeMap<K, hidden!()>);

                    #[verin::domain(len(1..=2), no_proptest, no_schemars)]
                    pub struct Rows<T: verin::Value>(Vec<(T, hidden!())>);
                }
            }
        };
    }

    /// Socket address wrapper whose IPv6 flow label JSON drops on the wire.
    #[derive(
        serde::Serialize,
        serde::Deserialize,
        Debug,
        Clone,
        Copy,
        PartialEq,
        Eq,
        PartialOrd,
        Ord,
        verin::Value,
    )]
    #[serde(transparent)]
    pub struct Endpoint(SocketAddrV6);

    // JSON encodes both `None` and `Some(None)` as `null`.
    hidden_types!(lossy, key: super::super::Endpoint, value: Option<Option<u8>>);
    hidden_types!(lossless, key: u8, value: Option<u8>);

    /// Inherent constants override the trait defaults iff the marker holds.
    struct Claim<T>(PhantomData<T>);

    trait NoClaim {
        const INJECTIVE: bool = false;
        const NON_NULL: bool = false;
    }
    impl<T> NoClaim for Claim<T> {}
    impl<T: WireInjective> Claim<T> {
        const INJECTIVE: bool = true;
    }
    impl<T: NonNullWire> Claim<T> {
        const NON_NULL: bool = true;
    }

    macro_rules! claims {
        ($ty:ty) => {
            [Claim::<$ty>::INJECTIVE, Claim::<$ty>::NON_NULL]
        };
    }

    fn to_json<D>(raw: D::Raw) -> String
    where
        D: DomainType<Error: std::fmt::Debug> + Serialize,
    {
        serde_json::to_string(&D::try_new(raw).unwrap()).unwrap()
    }

    fn survives<D>(raw: &D::Raw) -> bool
    where
        D: DomainType<Raw: Clone + PartialEq, Error: std::fmt::Debug>
            + Serialize
            + DeserializeOwned,
    {
        serde_json::from_str::<D>(&to_json::<D>(raw.clone()))
            .is_ok_and(|back| back.as_inner() == raw)
    }

    fn keeps<D>(first: D::Raw, second: D::Raw, both: &D::Raw) -> [bool; 2]
    where
        D: DomainType<Raw: Clone + PartialEq, Error: std::fmt::Debug>
            + Serialize
            + DeserializeOwned,
    {
        [to_json::<D>(first) != to_json::<D>(second), survives::<D>(both)]
    }

    fn keeps_keys<D, K>([a, b]: [K; 2], item: u8) -> [bool; 2]
    where
        K: Copy + Ord,
        D: DomainType<Raw = BTreeMap<K, u8>, Error: std::fmt::Debug> + Serialize + DeserializeOwned,
    {
        let single = |key| BTreeMap::from([(key, item)]);
        keeps::<D>(single(a), single(b), &BTreeMap::from([(a, item), (b, item)]))
    }

    fn keeps_values<D, V>([a, b]: [V; 2], item: u8) -> [bool; 2]
    where
        V: Copy + PartialEq,
        D: DomainType<Raw = BTreeMap<u8, V>, Error: std::fmt::Debug> + Serialize + DeserializeOwned,
    {
        let single = |value| BTreeMap::from([(item, value)]);
        keeps::<D>(single(a), single(b), &BTreeMap::from([(item, a), (item ^ 1, b)]))
    }

    fn keeps_rows<D, V>([a, b]: [V; 2], item: u8) -> [bool; 2]
    where
        V: Copy + PartialEq,
        D: DomainType<Raw = Vec<(u8, V)>, Error: std::fmt::Debug> + Serialize + DeserializeOwned,
    {
        keeps::<D>(vec![(item, a)], vec![(item, b)], &vec![(item, a), (item, b)])
    }

    #[test]
    fn lossy_key_value_or_element_claims_neither_marker() {
        assert_eq!(claims!(lossy::key::KeyMap<u8>), [false; 2]);
        assert_eq!(claims!(lossy::value::ValueMap<u8>), [false; 2]);
        assert_eq!(claims!(lossy::value::Rows<u8>), [false; 2]);
    }

    #[test]
    fn lossless_key_value_or_element_claims_both_markers() {
        assert_eq!(claims!(lossless::key::KeyMap<u8>), [true; 2]);
        assert_eq!(claims!(lossless::value::ValueMap<u8>), [true; 2]);
        assert_eq!(claims!(lossless::value::Rows<u8>), [true; 2]);
    }

    #[test]
    fn lossless_key_pair_and_each_value_round_trip() {
        let keys = BTreeMap::from([(1, 4), (2, 9)]);
        assert_eq!(to_json::<lossless::key::KeyMap<u8>>(keys.clone()), r#"{"1":4,"2":9}"#);
        assert!(survives::<lossless::key::KeyMap<u8>>(&keys));

        for value in std::iter::once(None).chain((0..=u8::MAX).map(Some)) {
            assert!(survives::<lossless::value::ValueMap<u8>>(&BTreeMap::from([(1, value)])));
            assert!(survives::<lossless::value::Rows<u8>>(&vec![(1, value)]));
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Side {
        Key,
        Value,
        Element,
    }

    #[derive(Debug, Clone, Copy)]
    enum Pair {
        Merged,
        Apart,
        Lossless,
    }

    #[test]
    fn claimed_marker_keeps_distinct_values_distinct() {
        use proptest::test_runner::{Config, TestRunner};

        let config = Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };
        let draws = (
            prop::sample::select(vec![Side::Key, Side::Value, Side::Element]),
            prop::sample::select(vec![Pair::Merged, Pair::Apart, Pair::Lossless]),
            any::<u8>(),
            1..=u8::MAX,
            any::<bool>(),
            any::<bool>(),
            any::<u8>(),
        );

        TestRunner::new(config)
            .run(&draws, |(side, pair, first, step, with_none, swap, item)| {
                let second = first.wrapping_add(step);
                let address = |port: u8, flow: u8| {
                    Endpoint(SocketAddrV6::new(Ipv6Addr::LOCALHOST, port.into(), flow.into(), 0))
                };
                let mut keys = [address(first, 0), address(second, 0)];
                let mut lossy =
                    [if with_none { None } else { Some(Some(first)) }, Some(Some(second))];
                let mut lossless = [if with_none { None } else { Some(first) }, Some(second)];
                if matches!(pair, Pair::Merged) {
                    keys = [address(first, first), address(first, second)];
                    lossy = [None, Some(None)];
                }
                if swap {
                    keys.reverse();
                    lossy.reverse();
                    lossless.reverse();
                }

                let (claimed, kept) = match (side, pair) {
                    (Side::Key, Pair::Lossless) => (
                        claims!(lossless::key::KeyMap<u8>),
                        keeps_keys::<lossless::key::KeyMap<u8>, _>([first, second], item),
                    ),
                    (Side::Key, _) => (
                        claims!(lossy::key::KeyMap<u8>),
                        keeps_keys::<lossy::key::KeyMap<u8>, _>(keys, item),
                    ),
                    (Side::Value, Pair::Lossless) => (
                        claims!(lossless::value::ValueMap<u8>),
                        keeps_values::<lossless::value::ValueMap<u8>, _>(lossless, item),
                    ),
                    (Side::Value, _) => (
                        claims!(lossy::value::ValueMap<u8>),
                        keeps_values::<lossy::value::ValueMap<u8>, _>(lossy, item),
                    ),
                    (Side::Element, Pair::Lossless) => (
                        claims!(lossless::value::Rows<u8>),
                        keeps_rows::<lossless::value::Rows<u8>, _>(lossless, item),
                    ),
                    (Side::Element, _) => (
                        claims!(lossy::value::Rows<u8>),
                        keeps_rows::<lossy::value::Rows<u8>, _>(lossy, item),
                    ),
                };

                prop_assert_eq!(kept, [!matches!(pair, Pair::Merged); 2]);
                prop_assert_eq!(claimed, [matches!(pair, Pair::Lossless); 2]);
                Ok(())
            })
            .unwrap();
    }
}

/// Generated readers select fallback Serde deserialization through `Index` and
/// `Deref` lang items so caller-imported extension traits cannot hijack reads.
#[cfg(feature = "serde")]
mod serde_imported_reader_isolation {
    use std::collections::BTreeMap;
    use std::num::NonZeroU8;

    use serde::de::{DeserializeOwned, Deserializer, IgnoredAny};
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    #[derive(
        verin::Value, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord,
    )]
    #[serde(transparent)]
    pub struct Id(NonZeroU8);

    #[derive(
        verin::Value, Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord,
    )]
    #[serde(transparent)]
    pub struct Name(String);
    impl verin::WireInjective for Name {}

    macro_rules! describe {
        ($($name:ident($inner:ty)),*) => {$(
            #[cfg(feature = "schemars")]
            impl schemars::JsonSchema for $name {
                fn schema_name() -> std::borrow::Cow<'static, str> {
                    stringify!($name).into()
                }
                fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
                    <$inner>::json_schema(generator)
                }
            }
            #[cfg(feature = "proptest")]
            impl proptest::arbitrary::Arbitrary for $name {
                type Parameters = ();
                type Strategy = proptest::strategy::BoxedStrategy<Self>;
                fn arbitrary_with((): ()) -> Self::Strategy {
                    use proptest::strategy::Strategy as _;
                    proptest::arbitrary::any::<$inner>().prop_map(Self).boxed()
                }
            }
        )*};
    }
    describe!(Id(NonZeroU8), Name(String));

    #[verin::domain(1..=3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Count(u8);

    pub trait Altered: Sized {
        fn altered<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error>;
    }
    impl Altered for Id {
        fn altered<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            let next = u8::deserialize(d)?.wrapping_add(1);
            Ok(Self(NonZeroU8::new(next).unwrap_or(NonZeroU8::MIN)))
        }
    }
    impl Altered for Name {
        fn altered<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            String::deserialize(d).map(|name| Self(name.to_uppercase()))
        }
    }
    impl Altered for BTreeMap<Id, Count> {
        fn altered<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            IgnoredAny::deserialize(d).map(|_| Self::new())
        }
    }

    macro_rules! imported {
        ($module:ident, $target:ty, ($($receiver:tt)+)) => {
            mod $module {
                use super::Altered;
                use serde::Deserializer;
                pub trait Read {
                    fn __verin_read_labeled<'de, D: Deserializer<'de>, L, R: Altered>(
                        $($receiver)+,
                        d: D,
                        _: L,
                    ) -> Result<R, D::Error>;
                }
                impl<T> Read for $target {
                    fn __verin_read_labeled<'de, D: Deserializer<'de>, L, R: Altered>(
                        $($receiver)+,
                        d: D,
                        _: L,
                    ) -> Result<R, D::Error> {
                        R::altered(d)
                    }
                }
            }
        };
    }
    imported!(by_value, T, (self));
    imported!(by_reference, &T, (self));
    imported!(by_mutable_reference, &mut T, (self));
    imported!(shared, T, (&self));
    imported!(mutable, T, (&mut self));
    mod incompatible {
        pub trait Read {
            fn __verin_read_labeled<D, L>(self, _: D, _: L) -> u8;
        }
        impl<T> Read for &T {
            fn __verin_read_labeled<D, L>(self, _: D, _: L) -> u8 {
                0
            }
        }
    }

    macro_rules! declare {
        ($module:ident $(, $import:ident)*) => {
            mod $module {
                $(use super::$import::Read as _;)*
                use super::{BTreeMap, Count, Id, Name};

                #[verin::domain(len(1..=2))]
                #[derive(Debug)]
                pub struct Codes(Vec<Id>);
                #[verin::domain(len_entries(1..=2))]
                #[derive(Debug)]
                pub struct Lookup(BTreeMap<Id, Id>);
                #[verin::domain(len(1..=2), distinct)]
                #[derive(Debug)]
                pub struct Names(Vec<Name>);
                #[verin::domain(len(1..=2))]
                #[derive(Debug)]
                pub struct Generic<T>(Vec<T>);

                #[verin::model]
                #[derive(Debug)]
                pub struct Row {
                    id: Id,
                    pair: (Id, u8),
                    #[verin(len(1..=2))]
                    items: Vec<Id>,
                    #[verin(len_entries(1..=2))]
                    table: BTreeMap<Id, Id>,
                    codes: Codes,
                    lookup: Lookup,
                    names: Names,
                    ports: BTreeMap<Id, Count>,
                    generic: Generic<Id>,
                }
                #[verin::model]
                #[derive(Debug)]
                pub struct Envelope {
                    row: Row,
                }
            }
        };
    }
    declare!(no_import);
    declare!(with_by_value, by_value);
    declare!(with_by_reference, by_reference);
    declare!(with_by_mutable_reference, by_mutable_reference);
    declare!(with_shared, shared);
    declare!(with_mutable, mutable);
    declare!(with_incompatible, incompatible);
    declare!(with_two_imports, by_reference, shared);

    mod reference {
        use super::{BTreeMap, Deserialize, Id, Name, Serialize};

        #[derive(Serialize, Deserialize)]
        pub struct Row {
            id: Id,
            pair: (Id, u8),
            items: Vec<Id>,
            table: BTreeMap<Id, Id>,
            codes: Vec<Id>,
            lookup: BTreeMap<Id, Id>,
            names: Vec<Name>,
            ports: BTreeMap<Id, u8>,
            generic: Vec<Id>,
        }
        #[derive(Serialize, Deserialize)]
        pub struct Envelope {
            row: Row,
        }
    }

    fn envelope(ids: [u8; 10], names: &[&str], count: u8) -> Value {
        let [id, pair, item, key, value, code, from, to, port, generic] = ids;
        json!({"row": {
            "id": id,
            "pair": [pair, 0],
            "items": [item],
            "table": {(key.to_string()): value},
            "codes": [code],
            "lookup": {(from.to_string()): to},
            "names": names,
            "ports": {(port.to_string()): count},
            "generic": [generic],
        }})
    }

    fn read<T: DeserializeOwned + Serialize>(input: &Value) -> Result<Value, String> {
        let value: T = serde_json::from_value(input.clone()).map_err(|err| err.to_string())?;
        Ok(serde_json::to_value(value).unwrap())
    }

    fn read_in_every_scope(input: &Value) -> [Result<Value, String>; 8] {
        [
            read::<no_import::Envelope>(input),
            read::<with_by_value::Envelope>(input),
            read::<with_by_reference::Envelope>(input),
            read::<with_by_mutable_reference::Envelope>(input),
            read::<with_shared::Envelope>(input),
            read::<with_mutable::Envelope>(input),
            read::<with_incompatible::Envelope>(input),
            read::<with_two_imports::Envelope>(input),
        ]
    }

    #[test]
    fn imported_method_changes_no_valid_value() {
        let input = envelope([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], &["a", "A"], 1);

        let actual = read_in_every_scope(&input);

        assert_eq!(read::<reference::Envelope>(&input), Ok(input.clone()));
        assert_eq!(actual, [(); 8].map(|()| Ok(input.clone())));
    }

    #[test]
    fn imported_method_rescues_no_invalid_value() {
        for place in 0..10 {
            let mut ids = [1; 10];
            ids[place] = 0;
            let input = envelope(ids, &["A"], 1);

            let expected = read::<reference::Envelope>(&input).unwrap_err();
            let cause = expected.trim_end_matches(" at line 1 column 1");
            let actual = read_in_every_scope(&input);
            let first = actual[0].clone();

            assert!(
                first.as_ref().is_err_and(|err| {
                    err.starts_with("field `row`: field `") && err.ends_with(cause)
                }),
                "{input}: {first:?}"
            );
            assert_eq!(actual, [(); 8].map(|()| first.clone()), "{input}");
        }
    }

    #[test]
    fn imported_method_hides_no_field_path_below_ordinary_key() {
        let input = envelope([1; 10], &["A"], 0);

        let actual = read_in_every_scope(&input);

        for result in &actual {
            let message = result.as_ref().unwrap_err();
            assert!(message.starts_with("field `row`: field `ports`: "), "{message}");
        }
    }

    #[cfg(feature = "proptest")]
    #[test]
    fn every_scope_agrees_with_independent_serde_reader() {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        let config = Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };
        let id = prop_oneof![1 => Just(0_u8), 12 => 1..=u8::MAX];
        let draws = (prop::array::uniform10(id), "[a-z]{1,8}", any::<bool>(), 1_u8..=3);

        TestRunner::new(config)
            .run(&draws, |(ids, name, both, count)| {
                let upper = name.to_uppercase();
                let names = [upper.as_str(), &name];
                let input = envelope(ids, &names[..=usize::from(both)], count);
                let expected = read::<reference::Envelope>(&input);
                let actual = read_in_every_scope(&input);
                let first = actual[0].clone();

                prop_assert_eq!(expected.is_ok(), !ids.contains(&0));
                match &expected {
                    Ok(ok) => prop_assert_eq!(&first, &Ok(ok.clone())),
                    Err(ref_err) => {
                        let cause = ref_err.trim_end_matches(" at line 1 column 1");
                        let matched = first.as_ref().is_err_and(|err| {
                            err.starts_with("field `row`: field `") && err.ends_with(cause)
                        });
                        prop_assert!(matched, "{first:?} vs {ref_err}");
                    }
                }
                prop_assert_eq!(actual, [(); 8].map(|()| first.clone()));
                Ok(())
            })
            .unwrap();
    }
}

/// `Self` in an attribute or field resolves to the owner type, even beside local items.
mod self_of_the_owner {
    mod other {
        pub const LIMIT: usize = 1;
        pub struct Other;
        impl Other {
            pub const MIN: usize = 8;
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Frame {
        #[verin(1..=9)]
        id: u8,
        value: [u8; {
            use other::LIMIT as Frame;
            Self::MIN + Frame
        }],
        unused: [u8; {
            #[allow(unused_imports)]
            use other::LIMIT as Frame;
            Self::MIN
        }],
        both: [u8; {
            use other::Other as Frame;
            Self::MIN + Frame::MIN
        }],
    }

    impl Frame {
        const MIN: usize = 2;
    }

    #[test]
    fn keeps_self_outside_import_scope() {
        let frame = Frame::try_new(1, [0; 3], [0; 2], [0; 10]).unwrap();
        assert_eq!((frame.value().len(), frame.unused().len(), frame.both().len()), (3, 2, 10));
    }

    mod union {
        pub const N: usize = 1;
    }

    trait Width<const N: usize> {
        const WIDTH: usize;
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Packet {
        #[verin(1..=9)]
        id: u8,
        local: [u8; {
            struct Local;
            impl Local {
                const SIZE: usize = 2;
            }
            impl Width<{ 1 + 1 }> for Local {
                const WIDTH: usize = Self::SIZE;
            }
            <Local as Width<2>>::WIDTH + Self::SIZE
        }],
        module: [u8; union::N + Self::SIZE],
        named: [u8; Packet::SIZE + Self::SIZE],
    }

    impl Packet {
        const SIZE: usize = 3;
    }

    #[verin::domain(predicate(verin::LenBytes<{ Self::MIN }, 4>), borrowed = TagRef)]
    #[derive(Debug)]
    struct Tag(String);

    impl Tag {
        const MIN: usize = 2;
    }

    #[test]
    fn selects_the_constants_of_the_owner() {
        let packet = Packet::try_new(1, [0; 5], [0; 4], [0; 6]).unwrap();
        assert_eq!((packet.local().len(), packet.module().len()), (5, 4));
        assert_eq!(packet.named().len(), 6);
        for (raw, valid) in [("x", false), ("xy", true), ("wxyz", true), ("vwxyz", false)] {
            assert_eq!(Tag::try_new(raw.to_owned()).is_ok(), valid);
            assert_eq!(TagRef::try_new(raw).is_ok(), valid);
        }
    }
}

/// Forwarded macro expressions retain their grouping as single operands, while
/// forwarded types and attributes remain untouched.
#[deny(unused_parens)]
mod forwarded_expressions {
    use verin::DomainType;

    trait Row {
        type Cell;
    }
    impl Row for [u8; 4] {
        type Cell = u8;
    }
    impl Row for [u8; 3] {
        type Cell = core::cell::Cell<u8>;
    }

    macro_rules! declare {
        ($two:expr, $row:ty, $note:meta) => {
            enum Plain {
                Zero = $two - 2,
                Two = $two,
                Four = $two * 2,
                Five,
            }

            #[verin::closed_set]
            #[$note]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            enum State {
                Zero = $two - 2,
                Two = $two,
                Four = $two * 2,
                Five,
            }

            #[verin::domain(len(1..=2))]
            #[$note]
            #[derive(Debug, PartialEq, Eq)]
            struct Rows(Vec<[u8; $two * 2]>);

            #[verin::domain(len(1..=2))]
            #[derive(Debug, PartialEq, Eq)]
            struct WholeRows(Vec<$row>);

            #[derive(verin::Value)]
            #[$note]
            struct Generic<T>(T, <[u8; $two * 2] as Row>::Cell);

            #[derive(verin::Value)]
            #[verin_value_bounds(T, <[u8; $two * 2] as Row>::Cell)]
            struct Listed<T>(T);
        };
    }
    declare!(1 + 1, [u8; 4], allow(dead_code));

    #[test]
    fn keep_their_value() {
        fn needs_value<T: verin::Value>() {}
        needs_value::<Generic<u8>>();
        needs_value::<Listed<u8>>();
        assert_eq!(State::Zero as usize, Plain::Zero as usize);
        assert_eq!(State::Two as usize, Plain::Two as usize);
        assert_eq!(State::Four as usize, Plain::Four as usize);
        assert_eq!(State::Five as usize, Plain::Five as usize);
        let rows = Rows::try_new(vec![[1, 2, 3, 4]]).unwrap();
        assert_eq!(rows.as_inner(), &[[1, 2, 3, 4]]);
        let _: fn(<WholeRows as DomainType>::Raw) -> <Rows as DomainType>::Raw = |raw| raw;
        assert_eq!(WholeRows::try_new(vec![[1, 2, 3, 4]]).unwrap().as_inner(), rows.as_inner());

        #[cfg(feature = "serde")]
        {
            assert_eq!(serde_json::to_string(&rows).unwrap(), "[[1,2,3,4]]");
            assert_eq!(serde_json::from_str::<Rows>("[[1,2,3,4]]").unwrap(), rows);
            assert!(serde_json::from_str::<Rows>("[[1,2,3]]").is_err());
        }
    }
}

#[allow(non_upper_case_globals)]
mod constants_named_like_booleans {
    const r#true: bool = false;
    const r#false: bool = true;

    #[verin::domain(0..=10)]
    #[derive(Debug, PartialEq, Eq)]
    struct Ten(u8);

    #[verin::domain(0..=20)]
    #[derive(Debug, PartialEq, Eq)]
    struct Twenty(u8);

    struct Tag<const N: usize>;
    trait Choose {
        type Wide;
    }
    impl Choose for Tag<1> {
        type Wide = Ten;
    }
    impl Choose for Tag<0> {
        type Wide = Twenty;
    }

    #[verin::domain(1..=5, widens_to(
        <Tag<{ true as usize }> as Choose>::Wide,
        <Tag<{ r#true as usize }> as Choose>::Wide
    ))]
    #[derive(Debug)]
    struct FromTrue(u8);

    #[verin::domain(1..=5, widens_to(
        <Tag<{ false as usize }> as Choose>::Wide,
        <Tag<{ r#false as usize }> as Choose>::Wide
    ))]
    #[derive(Debug)]
    struct FromFalse(u8);

    #[test]
    fn widen_to_both_targets() {
        assert_eq!(Ten::from(FromTrue::try_new(3).unwrap()).into_inner(), 3);
        assert_eq!(Twenty::from(FromTrue::try_new(4).unwrap()).into_inner(), 4);
        assert_eq!(Ten::from(FromFalse::try_new(3).unwrap()).into_inner(), 3);
        assert_eq!(Twenty::from(FromFalse::try_new(4).unwrap()).into_inner(), 4);
    }
}

#[derive(verin::Value)]
struct Qualified<T>(T, Vec<self::Qualified<T>>, Vec<Qualified<T>>);

#[derive(verin::Value)]
#[verin_value_bounds(T)]
struct Rooted<T>(T, Vec<crate::Rooted<T>>);

mod recursive_value_bounds {
    use core::{cell::Cell, marker::PhantomData as Tag, num::NonZeroU8};

    trait Family {
        type Key;
    }
    impl Family for Cell<u8> {
        type Key = NonZeroU8;
    }

    #[derive(verin::Value)]
    struct Split<F: Family>(F::Key, Option<Box<Self>>);

    #[derive(verin::Value)]
    struct Keys<F: Family>(Vec<(F::Key, Self)>);

    #[derive(verin::Value)]
    struct Projected<F: Family>(Vec<(<F as Family>::Key, Self)>);

    #[derive(verin::Value)]
    struct PhantomData<T>(T);

    #[derive(verin::Value)]
    struct Node<T>(::core::marker::PhantomData<(T, Self)>);

    #[derive(verin::Value)]
    struct StdNode<T>(::std::marker::PhantomData<(T, Self)>);

    #[derive(verin::Value)]
    struct Chain<T, P>(
        Vec<(PhantomData<T>, Self)>,
        Vec<(Tag<P>, core::marker::PhantomData<P>, Self)>,
    );

    #[derive(verin::Value)]
    struct Checked<P>(Option<Box<(verin::Refined<u8, P>, Self)>>);

    /// `crate::Qualified` refers to the outer struct, not this inner one.
    mod inner {
        #[derive(verin::Value)]
        pub struct Qualified<T>(pub crate::Qualified<T>, pub Vec<Self>);
    }

    type Kids<T> = Vec<Tree<T>>;

    macro_rules! kids {
        ($ty:ty) => {
            Vec<$ty>
        };
    }

    #[derive(verin::Value)]
    #[verin_value_bounds()]
    struct Tagged<T>(Tag<T>, kids!(Tagged<T>));

    #[derive(verin::Value)]
    #[r#verin_value_bounds(T)]
    struct Tree<T>(T, Kids<T>);

    #[derive(verin::Value)]
    #[verin_value_bounds(T)]
    struct Left<T>(T, Vec<Right<T>>);

    #[derive(verin::Value)]
    #[verin_value_bounds(T)]
    struct Right<T>(T, Vec<Left<T>>);

    #[test]
    fn accepts_listed_bounds_where_cycle_is_hidden() {
        fn needs_value<T: verin::Value>() {}
        needs_value::<super::Rooted<u8>>();
        needs_value::<Tree<u8>>();
        needs_value::<Tagged<Cell<u8>>>();
        needs_value::<Left<u8>>();
        needs_value::<Right<u8>>();
    }

    #[test]
    fn accepts_immutable_recursive_clients() {
        fn needs_value<T: verin::Value>() {}
        needs_value::<super::Qualified<u8>>();
        needs_value::<inner::Qualified<u8>>();
        needs_value::<Split<Cell<u8>>>();
        needs_value::<Keys<Cell<u8>>>();
        needs_value::<Projected<Cell<u8>>>();
        needs_value::<Node<Cell<u8>>>();
        needs_value::<StdNode<Cell<u8>>>();
        needs_value::<Chain<u8, Cell<u8>>>();
        needs_value::<Checked<verin::AtLeast<1>>>();
    }
}

mod relative_storage {
    mod core {
        pub mod marker {
            #[derive(verin::Value)]
            pub struct PhantomData<T>(pub Vec<T>);
        }
    }

    #[derive(verin::Value)]
    struct Node<T>(core::marker::PhantomData<(T, Self)>);

    #[derive(verin::Value)]
    #[verin_value_bounds()]
    struct Marker<T>(std::marker::PhantomData<(T, Self)>);

    #[test]
    fn stored() {
        fn needs_value<T: verin::Value>() {}
        needs_value::<Node<u8>>();
        needs_value::<Marker<std::cell::Cell<u8>>>();
    }
}

mod adjacent_distinct_vectors {
    fn key<T>(pair: &(u8, T)) -> &u8 {
        &pair.0
    }

    #[verin::domain(len(0..=2), distinct_by(key, wire_key_preserving))]
    pub struct Batch<__VerinDistinctBatch>(Vec<(u8, __VerinDistinctBatch)>);

    #[verin::domain(len(0..=2), distinct_by(key, wire_key_preserving))]
    pub struct Batch_<T>(Vec<(u8, T)>);

    #[test]
    fn each_owner_checks_duplicate_keys() {
        let items = vec![(0, 1), (1, 0)];
        let first = Batch::<u8>::try_new(items.clone()).unwrap();
        let second = Batch_::<u8>::try_new(items.clone()).unwrap();
        assert_eq!(first.as_inner(), &items);
        assert_eq!(second.as_inner(), &items);

        let duplicate = vec![(0, 0), (0, 1)];
        assert_eq!(
            Batch::<u8>::try_new(duplicate.clone()).err(),
            Some(BatchError::Duplicate { index: 1 })
        );
        assert_eq!(
            Batch_::<u8>::try_new(duplicate).err(),
            Some(Batch_Error::Duplicate { index: 1 })
        );
    }

    #[cfg(feature = "serde")]
    #[test]
    fn both_owners_round_trip_same_wire_values() {
        let json = "[[0,1],[1,0]]";
        let first: Batch<u8> = serde_json::from_str(json).unwrap();
        let second: Batch_<u8> = serde_json::from_str(json).unwrap();
        assert_eq!(first.as_inner(), &[(0, 1), (1, 0)]);
        assert_eq!(second.as_inner(), first.as_inner());
        assert_eq!(serde_json::to_string(&first).unwrap(), json);
        assert_eq!(serde_json::to_string(&second).unwrap(), json);
    }
}

/// Model field types expanded from caller macros must keep resolving to the
/// caller's types rather than any generated helper or alias names.
mod model_field_types_behind_macros {
    use std::collections::BTreeMap;

    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    type __VerinFieldTy0 = u8;
    type __VerinFieldTy1 = u8;
    type __VerinFieldPred0 = u8;
    type __VerinFieldPred1 = u8;
    type __VerinCheckCall0 = u8;
    #[allow(non_upper_case_globals)]
    const __verin_assert_value: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_max_errors: usize = 2;
    const fn width() -> usize {
        2
    }

    macro_rules! ty0 {
        () => {
            __VerinFieldTy0
        };
    }
    macro_rules! ty1 {
        () => {
            __VerinFieldTy1
        };
    }
    macro_rules! pred0 {
        () => {
            __VerinFieldPred0
        };
    }
    macro_rules! pred1 {
        () => {
            __VerinFieldPred1
        };
    }
    macro_rules! call0 {
        () => {
            __VerinCheckCall0
        };
    }
    macro_rules! qualified {
        () => {
            super::model_field_types_behind_macros::__VerinFieldTy1
        };
    }
    macro_rules! sized {
        ($len:ident) => {
            [u8; $len]
        };
        () => {
            [u8; width()]
        };
    }
    macro_rules! hidden_sizes {
        () => {
            ([u8; __verin_assert_value], [u8; __verin_max_errors])
        };
    }

    /// Plain macro-backed fields following a constrained field.
    #[verin::model]
    #[verin::check(Same, "id must differ from ty", exec = |id: &u8, ty: &u8, _: &u8, _: &u8| id != ty)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Ordinary {
        #[verin(1..=5)]
        id: u8,
        ty: ty1!(),
        pred: pred0!(),
        call: call0!(),
    }

    /// Constrained macro-backed fields preceding a plain field.
    #[verin::model]
    #[verin::check(Same, "id must differ from ty", |row: &Self| row.id() != row.ty())]
    #[derive(Debug)]
    pub struct Constrained {
        #[verin(0..=9)]
        ty: ty0!(),
        #[verin(0..=9)]
        pred: pred1!(),
        #[verin(0..=9)]
        call: call0!(),
        id: u8,
    }

    /// Composite model whose fields use macro-expanded tuple, path, and array types.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Composite {
        pair: (ty0!(), pred1!()),
        peer: qualified!(),
        sizes: hidden_sizes!(),
    }

    /// Collection model whose element, key, and value types come from macros.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Collections {
        #[verin(len(1..=2))]
        items: Vec<ty0!()>,
        #[verin(len_entries(1..=2))]
        table: BTreeMap<ty1!(), pred0!()>,
    }

    /// A const fn used inside a macro-expanded length may share a field name.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SameNameAsField {
        #[verin(1..=5)]
        width: u8,
        max_errors: sized!(),
    }

    /// A private macro-expanded field type inside a public model stays accepted.
    #[allow(private_interfaces)]
    mod narrow {
        #[verin::domain(0..=9)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct Narrow(u8);
        macro_rules! narrow {
            () => {
                Narrow
            };
        }
        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct Holder {
            #[verin(1..=5)]
            id: u8,
            inner: narrow!(),
        }

        #[test]
        fn private_macro_field_in_public_model() {
            let inner = Narrow::try_new(7).unwrap();

            let holder = Holder::try_new(1, inner).unwrap();

            assert_eq!(holder.inner(), &inner);
            #[cfg(feature = "serde")]
            assert_eq!(super::decode(&serde_json::json!({"id": 1, "inner": 7})), Some(holder));
        }
    }

    /// Constants may share field names and `max_errors` even when field types use macros.
    #[allow(non_upper_case_globals)]
    mod constants_named_like_fields {
        const max_errors: u8 = 2;
        const value: usize = 3;

        macro_rules! hidden {
            () => {
                u8
            };
        }
        macro_rules! hidden_sizes {
            () => {
                ([u8; max_errors as usize], [u8; value])
            };
        }

        #[verin::model]
        #[derive(Debug)]
        pub struct Row {
            #[verin(1..=5)]
            value: hidden!(),
        }

        #[verin::model]
        #[derive(Debug)]
        pub struct Both {
            #[verin(1..=5)]
            value: hidden!(),
            max_errors: hidden_sizes!(),
        }

        #[verin::model]
        #[derive(Debug)]
        pub struct Composite {
            value: hidden_sizes!(),
        }

        #[test]
        fn fields_and_limit_keep_their_meaning() {
            let sizes = ([1, 2], [3, 4, 5]);

            assert_eq!(Row::try_new(5).unwrap().into_parts(), 5);
            assert_eq!(Row::try_new_all_capped(1, 5).unwrap().into_parts(), 5);
            assert!(Row::try_new_all_capped(1, 6).is_err());
            assert_eq!(Both::try_new_all(5, sizes).unwrap().into_parts(), (5, sizes));
            assert_eq!(Composite::new(sizes).into_parts(), sizes);
        }
    }

    /// `!` and `!=` inside array lengths are operators, not macro invocations.
    #[allow(
        non_upper_case_globals,
        clippy::identity_op,
        clippy::if_not_else,
        clippy::nonminimal_bool
    )]
    mod operators_in_array_length {
        const a: u16 = 1;
        const __verin_field_0: u16 = 1;
        const __verin_error_limit: u16 = 1;

        #[verin::model]
        #[derive(Debug)]
        pub struct Row {
            #[verin(1..=5)]
            a: u8,
            bytes: [u8; !0usize & 2],
            more: [u8; if super::width() != 1 { 2 } else { 3 }],
            last: [u8; if !(super::width() == 1) {
                2
            } else {
                {}
                !(0usize) & 3
            }],
        }

        #[test]
        fn fields_keep_their_meaning() {
            let row = Row::try_new_all_capped(1, 5, [1, 2], [3, 4], [5, 6]).unwrap();

            assert_eq!(row.into_parts(), (5, [1, 2], [3, 4], [5, 6]));
            assert!(Row::try_new(6, [1, 2], [3, 4], [5, 6]).is_err());
            assert_eq!(a + __verin_field_0 + __verin_error_limit, 3);
        }

        #[cfg(feature = "serde")]
        #[test]
        fn composed_serde_seed_bindings_survive_caller_constants() {
            use std::borrow::Cow;
            use std::collections::{BTreeMap, BTreeSet};

            const __verin_sd_0: () = ();
            const __verin_sk_0: () = ();
            const __verin_sv_0: () = ();
            const __verin_st_0_0: () = ();
            const __verin_st_0_1: () = ();
            let _ = (__verin_sd_0, __verin_sk_0, __verin_sv_0, __verin_st_0_0, __verin_st_0_1);

            #[verin::model(no_proptest, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MaskedModel {
                opt: Option<BTreeSet<u8>>,
                cow: Cow<'static, [BTreeSet<u8>]>,
                map: BTreeMap<String, BTreeSet<u8>>,
                // Nested tuple traverses `emit_composed_seed`'s tuple arm and emits `__verin_st_0_*`.
                pair: ((Option<BTreeSet<u8>>, BTreeSet<u8>), u8),
            }

            assert!(
                serde_json::from_str::<MaskedModel>(
                    r#"{"opt":[1,1],"cow":[],"map":{},"pair":[[null,[]],0]}"#,
                )
                .is_err()
            );
            assert!(
                serde_json::from_str::<MaskedModel>(
                    r#"{"opt":null,"cow":[],"map":{},"pair":[[[2,2],[]],0]}"#,
                )
                .is_err()
            );
        }

        #[cfg(feature = "serde")]
        #[test]
        fn composed_serde_model_survives_blanket_extension_trait() {
            use std::borrow::Cow;
            use std::collections::{BTreeMap, BTreeSet};

            trait EvilSeed: Sized {
                fn __verin_on(self, _tag: ()) {}
                fn __verin_leaf(self) {}
                fn __verin_run(self, _f: ()) {}
                fn __verin_run2(self, _f0: (), _f1: ()) {}
                fn elem(self) {}
                fn key(self) {}
                fn value(self) {}
                fn tuple_elem(self) {}
            }
            impl<T> EvilSeed for T {}

            #[verin::model(no_proptest, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct BlanketSafeModel {
                opt: Option<BTreeSet<u8>>,
                cow: Cow<'static, [BTreeSet<u8>]>,
                map: BTreeMap<String, BTreeSet<u8>>,
                pair: ((Option<BTreeSet<u8>>, BTreeSet<u8>), u8),
                #[verin(len(0..=3))]
                bounded_vec: Vec<Option<BTreeSet<u8>>>,
                #[verin(len_entries(0..=3))]
                bounded_map: BTreeMap<String, Option<BTreeSet<u8>>>,
            }

            let ok: BlanketSafeModel = serde_json::from_str(
                r#"{"opt":[1],"cow":[[2]],"map":{"k":[3]},"pair":[[[4],[5]],6],"bounded_vec":[[7]],"bounded_map":{"a":[8]}}"#,
            )
            .unwrap();
            assert_eq!(ok.opt().as_ref().map(BTreeSet::len), Some(1));
            assert!(
                serde_json::from_str::<BlanketSafeModel>(
                    r#"{"opt":[1,1],"cow":[],"map":{},"pair":[[null,[]],0],"bounded_vec":[],"bounded_map":{}}"#,
                )
                .is_err()
            );
            let _ = (
                0_u8.__verin_on(()),
                0_u8.__verin_leaf(),
                0_u8.__verin_run(()),
                0_u8.__verin_run2((), ()),
                0_u8.elem(),
                0_u8.key(),
                0_u8.value(),
                0_u8.tuple_elem(),
            );
        }

        #[cfg(feature = "serde")]
        #[test]
        fn composed_serde_collection_domains_survive_caller_constants_and_blanket_traits() {
            use std::collections::{BTreeMap, BTreeSet};

            const __verin_sd_0: () = ();
            const __verin_sk_0: () = ();
            const __verin_sv_0: () = ();
            const __verin_st_0_0: () = ();
            const __verin_st_0_1: () = ();

            trait EvilDomainSeed: Sized {
                fn __verin_on(self, _tag: ()) {}
                fn __verin_leaf(self) {}
                fn __verin_run(self, _f: ()) {}
                fn __verin_run2(self, _f0: (), _f1: ()) {}
            }
            impl<T> EvilDomainSeed for T {}

            #[verin::domain(len(0..=3), no_proptest, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MaskedVecDom(Vec<Option<BTreeSet<u8>>>);

            #[verin::domain(len_entries(0..=3), no_proptest, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MaskedMapDom(BTreeMap<String, Option<BTreeSet<u8>>>);

            let _ = (__verin_sd_0, __verin_sk_0, __verin_sv_0, __verin_st_0_0, __verin_st_0_1);
            assert!(serde_json::from_str::<MaskedVecDom>("[[1,1]]").is_err());
            assert!(serde_json::from_str::<MaskedMapDom>(r#"{"k":[1,1]}"#).is_err());
            let _ = (
                0_u8.__verin_on(()),
                0_u8.__verin_leaf(),
                0_u8.__verin_run(()),
                0_u8.__verin_run2((), ()),
            );
        }

        #[cfg(feature = "proptest")]
        #[test]
        fn composed_model_arb_bindings_survive_caller_constants() {
            use std::borrow::Cow;
            use std::collections::BTreeMap;

            use proptest::prelude::*;
            use proptest::strategy::ValueTree;
            use proptest::test_runner::TestRunner;

            const __verin_m: () = ();
            const __verin_ad_0: () = ();
            const __verin_ak_0: () = ();
            const __verin_av_0: () = ();
            const __verin_at_0_0: () = ();
            const __verin_at_0_1: () = ();
            let _ = (
                __verin_m,
                __verin_ad_0,
                __verin_ak_0,
                __verin_av_0,
                __verin_at_0_0,
                __verin_at_0_1,
            );

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            struct MaskedArbModel {
                opt: Option<Box<Self>>,
                cow: Cow<'static, [Self]>,
                map: BTreeMap<u8, Self>,
                pair: (u8, Option<Box<Self>>),
            }

            let mut rng = TestRunner::deterministic();
            let strat = any::<MaskedArbModel>();
            let val = strat.new_tree(&mut rng).unwrap().current();
            drop(val);
        }

        #[cfg(feature = "proptest")]
        #[test]
        fn composed_model_arb_survives_blanket_extension_trait() {
            use std::borrow::Cow;
            use std::collections::BTreeMap;

            use proptest::prelude::*;
            use proptest::strategy::ValueTree;
            use proptest::test_runner::TestRunner;

            trait EvilArbField: Sized {
                fn __verin_on(self, _tag: ()) {}
                fn __verin_leaf(self) {}
                fn __verin_run(self, _f: ()) {}
                fn __verin_run2(self, _f0: (), _f1: ()) {}
                fn elem(self) {}
                fn key(self) {}
                fn val(self) {}
            }
            impl<T> EvilArbField for T {}

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            struct BlanketSafeArbModel {
                opt: Option<Box<Self>>,
                cow: Cow<'static, [Self]>,
                map: BTreeMap<u8, Self>,
                pair: (u8, Option<Box<Self>>),
            }

            let mut rng = TestRunner::deterministic();
            let strat = any::<BlanketSafeArbModel>();
            let val = strat.new_tree(&mut rng).unwrap().current();
            drop(val);
            let _ = (
                0_u8.__verin_on(()),
                0_u8.__verin_leaf(),
                0_u8.__verin_run(()),
                0_u8.__verin_run2((), ()),
                0_u8.elem(),
                0_u8.key(),
                0_u8.val(),
            );
        }

        #[cfg(feature = "proptest")]
        #[test]
        fn constrained_vec_model_arb_survives_caller_constants_and_blanket_traits() {
            use proptest::prelude::*;
            use proptest::strategy::ValueTree;
            use proptest::test_runner::TestRunner;

            const __verin_m: () = ();
            const __verin_ae: () = ();
            const __verin_ad_0: () = ();

            trait EvilConstrainedVec: Sized {
                fn elem(self) {}
                fn __verin_on(self, _tag: ()) {}
                fn __verin_leaf(self) {}
                fn __verin_run(self, _f: ()) {}
                fn __verin_bounded_vec_with(self, _min: usize, _max: usize, _f: ()) {}
                fn __verin_item_part(self, _s: ()) {}
            }
            impl<T> EvilConstrainedVec for T {}

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MaskedConstrainedVecModel {
                #[verin(len(0..=2))]
                items: Vec<Option<Box<Self>>>,
            }

            let _ = (__verin_m, __verin_ae, __verin_ad_0);
            let mut rng = TestRunner::deterministic();
            let strat = any::<MaskedConstrainedVecModel>();
            let val = strat.new_tree(&mut rng).unwrap().current();
            drop(val);
            let _ = (
                0_u8.elem(),
                0_u8.__verin_on(()),
                0_u8.__verin_leaf(),
                0_u8.__verin_run(()),
                0_u8.__verin_bounded_vec_with(0, 1, ()),
                0_u8.__verin_item_part(()),
            );
        }

        #[cfg(feature = "proptest")]
        #[test]
        fn constrained_map_arb_bindings_survive_caller_constants_and_blanket_traits() {
            use std::collections::BTreeMap;

            use proptest::prelude::*;
            use proptest::strategy::ValueTree;
            use proptest::test_runner::TestRunner;

            const __verin_m: () = ();
            const __verin_ak: () = ();
            const __verin_av: () = ();
            const __verin_ad_0: () = ();

            trait EvilConstrainedMap: Sized {
                fn key(self) {}
                fn val(self) {}
                fn __verin_on(self, _tag: ()) {}
                fn __verin_leaf(self) {}
                fn __verin_run(self, _f: ()) {}
                fn __verin_item_part(self, _s: ()) {}
            }
            impl<T> EvilConstrainedMap for T {}

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MaskedConstrainedMapModel {
                #[verin(len_entries(0..=2))]
                entries: BTreeMap<u8, Option<Box<Self>>>,
            }

            let _ = (__verin_m, __verin_ak, __verin_av, __verin_ad_0);
            let mut rng = TestRunner::deterministic();
            let strat = any::<MaskedConstrainedMapModel>();
            let val = strat.new_tree(&mut rng).unwrap().current();
            drop(val);
            let _ = (
                0_u8.key(),
                0_u8.val(),
                0_u8.__verin_on(()),
                0_u8.__verin_leaf(),
                0_u8.__verin_run(()),
                0_u8.__verin_item_part(()),
            );
        }
    }

    #[cfg(feature = "serde")]
    fn decode<T: serde::de::DeserializeOwned>(json: &serde_json::Value) -> Option<T> {
        serde_json::from_str(&json.to_string()).ok()
    }

    #[test]
    fn hidden_names_resolve_to_caller_types() {
        let ordinary = Ordinary::try_new(1, 200, 201, 202).unwrap();
        assert_eq!(ordinary.into_parts(), (1, 200, 201, 202));
        assert!(Ordinary::try_new(6, 200, 201, 202).is_err());
        assert!(Ordinary::try_new(3, 3, 0, 0).is_err());

        let constrained = Constrained::try_new(1, 2, 3, 200).unwrap();
        assert_eq!(constrained.into_parts(), (1, 2, 3, 200));
        assert!(Constrained::try_new(1, 10, 3, 200).is_err());
        assert!(Constrained::try_new(1, 2, 3, 1).is_err());

        let composite = Composite::new((1, 2), 3, ([4, 5], [6, 7]));
        assert_eq!(composite.into_parts(), ((1, 2), 3, ([4, 5], [6, 7])));

        assert!(Collections::try_new(vec![1], BTreeMap::from([(1, 2)])).is_ok());
        assert!(Collections::try_new(vec![], BTreeMap::from([(1, 2)])).is_err());
        assert!(Collections::try_new(vec![1], BTreeMap::new()).is_err());
    }

    #[test]
    fn hidden_length_calls_const_fn_matching_field_name() {
        let visible: sized!(__verin_max_errors) = [1, 2];

        let row = SameNameAsField::try_new_all_capped(1, 5, visible).unwrap();

        assert_eq!(row.into_parts(), (5, [1, 2]));
    }

    #[test]
    fn function_local_model_keeps_local_types() {
        type __VerinFieldTy1 = u16;
        macro_rules! local {
            () => {
                __VerinFieldTy1
            };
        }
        #[verin::model]
        #[derive(Debug)]
        struct Local {
            #[verin(1..=5)]
            id: u8,
            value: local!(),
        }

        assert_eq!(Local::try_new(1, 300).unwrap().into_parts(), (1, 300));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn hidden_names_decode_as_caller_types() {
        use serde_json::json;

        let pair = json!({"pair": [1, 2], "peer": 3, "sizes": [[4, 5], [6, 7]]});
        assert_eq!(decode(&pair), Some(Composite::new((1, 2), 3, ([4, 5], [6, 7]))));
        let lists = json!({"items": [1], "table": {"1": 2}});
        let expected = Collections::try_new(vec![1], BTreeMap::from([(1, 2)])).ok();
        assert_eq!(decode(&lists), expected);
        assert_eq!(decode::<Collections>(&json!({"items": [1, 2, 3], "table": {"1": 2}})), None);
    }

    #[cfg(feature = "schemars")]
    #[test]
    fn hidden_names_describe_caller_types() {
        let schema = serde_json::to_value(schemars::schema_for!(Ordinary)).unwrap();

        assert_eq!(schema["properties"]["id"]["maximum"], 5);
        for field in ["ty", "pred", "call"] {
            assert_eq!(schema["properties"][field]["maximum"], 255);
        }
    }

    #[test]
    fn construction_and_decoding_agree_for_hidden_types() {
        let config = Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };

        TestRunner::new(config)
            .run(&(0_u8..=7, 0_u8..=12, 0_u8..=12, 0_u8..=12), |(id, ty, pred, call)| {
                let parts = (id, ty, pred, call);
                let ordinary = ((1..=5).contains(&id) && id != ty).then_some(parts);
                let in_range = ty <= 9 && pred <= 9 && call <= 9;
                let constrained = (in_range && id != ty).then_some((ty, pred, call, id));

                let built = Ordinary::try_new(id, ty, pred, call).ok();
                prop_assert_eq!(built.clone().map(Ordinary::into_parts), ordinary);
                prop_assert_eq!(Ordinary::try_new_all(id, ty, pred, call).ok(), built);
                let built = Constrained::try_new(ty, pred, call, id).ok();
                prop_assert_eq!(built.map(Constrained::into_parts), constrained);
                let built = Constrained::try_new_all(ty, pred, call, id).ok();
                prop_assert_eq!(built.map(Constrained::into_parts), constrained);

                #[cfg(feature = "serde")]
                {
                    let json = serde_json::json!({"id": id, "ty": ty, "pred": pred, "call": call});
                    prop_assert_eq!(decode(&json).map(Ordinary::into_parts), ordinary);
                    prop_assert_eq!(decode(&json).map(Constrained::into_parts), constrained);
                }
                Ok(())
            })
            .unwrap();
    }
}

mod allowed_model_field {
    type __VerinField0 = u8;
    macro_rules! hidden {
        () => {
            __VerinField0
        };
    }

    struct Plain {
        #[allow(deprecated)]
        x: hidden!(),
    }

    #[verin::model]
    #[verin::check(Bad, "bad", exec = |x: &u8| *x != 1)]
    #[derive(Debug)]
    struct Row {
        #[allow(deprecated)]
        x: hidden!(),
    }

    mod tests {
        mod try_new {
            use super::super::{Plain, Row};

            #[test]
            fn reads_caller_type() {
                for x in 0..=2 {
                    let expected = (Plain { x }).x != 1;
                    assert_eq!(Row::try_new(x).is_ok(), expected);
                    assert_eq!(Row::try_new_all(x).is_ok(), expected);
                    #[cfg(feature = "serde")]
                    assert_eq!(
                        serde_json::from_value::<Row>(serde_json::json!({ "x": x })).is_ok(),
                        expected
                    );
                }
            }
        }
    }
}

// Keep projections inline so the attribute sees the caller's signature macros.
#[allow(clippy::type_complexity)]
mod domain_inputs {
    use std::collections::BTreeMap;

    struct __VerinSelf;
    struct __VerinSerdePred;
    type __VerinRaw = u8;
    type __VerinStrInner = String;
    #[allow(non_upper_case_globals)]
    const __verin_label: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_raw: usize = 2;
    #[allow(non_upper_case_globals)]
    const __verin_items: usize = 2;

    macro_rules! signature {
        () => {
            for<'de> fn(&'de u8)
        };
    }
    macro_rules! renamed {
        () => {
            for<'other> fn(&'other u8)
        };
    }
    macro_rules! marker {
        () => {
            (__VerinSelf, __VerinSerdePred)
        };
    }
    macro_rules! raw {
        () => {
            __verin_raw
        };
    }
    macro_rules! label {
        () => {
            __verin_label
        };
    }
    macro_rules! items {
        () => {
            __verin_items
        };
    }
    macro_rules! number {
        () => {
            __VerinRaw
        };
    }
    macro_rules! text {
        () => {
            __VerinStrInner
        };
    }

    trait Select<F> {
        type Item;
    }
    impl<F> Select<F> for () {
        type Item = u8;
    }
    trait Bound<M> {}
    impl Bound<(__VerinSelf, __VerinSerdePred)> for u8 {}
    impl Bound<[u8; 2]> for u8 {}

    #[verin::domain(1..=2)]
    #[derive(Debug)]
    struct Count(number!());

    #[verin::domain(len(1..=2), no_proptest)]
    struct Shadow<Shadow: Bound<[u8; label!()]>>(Vec<Shadow>);
    #[verin::domain(bytes(1..=2))]
    #[derive(Debug)]
    struct Text(text!());

    macro_rules! carrier {
        ($ty:ty) => {
            $ty
        };
    }

    #[verin::domain(1ms..=2ms, no_proptest)]
    struct Delay(carrier!(std::time::Duration));
    #[verin::domain(finite, no_proptest)]
    struct Rate(carrier!(f64));
    #[cfg(feature = "url")]
    #[verin::domain(http_url, no_proptest)]
    struct Link(carrier!(url::Url));
    #[cfg(feature = "uuid")]
    #[verin::domain(uuid_v4, no_proptest)]
    struct Id(carrier!(uuid::Uuid));
    #[cfg(feature = "decimal")]
    #[verin::domain(max_scale = 2, no_proptest)]
    struct Money(carrier!(rust_decimal::Decimal));

    #[test]
    fn other_carriers_keep_their_types() {
        assert!(Delay::try_new(std::time::Duration::from_millis(1)).is_ok());
        assert!(Rate::try_new(0.5).is_ok());
        #[cfg(feature = "url")]
        assert!(Link::try_new(url::Url::parse("https://example.com/").unwrap()).is_ok());
        #[cfg(feature = "uuid")]
        assert!(Id::try_new(uuid::Uuid::nil()).is_err());
        #[cfg(feature = "decimal")]
        assert!(Money::try_new(rust_decimal::Decimal::ONE).is_ok());
    }

    #[verin::domain(len(1..=2), no_proptest)]
    struct Rows<T: Bound<[u8; label!()]>>(Vec<(T, <() as Select<signature!()>>::Item)>)
    where
        T: Bound<marker!()> + Bound<[u8; raw!()]>;

    #[verin::domain(len_entries(1..=2), no_proptest)]
    struct Lookup<T: Bound<marker!()>>(BTreeMap<T, <() as Select<signature!()>>::Item>)
    where
        T: Bound<[u8; label!()]> + Bound<[u8; raw!()]>;

    #[verin::domain(len(1..=2), no_proptest)]
    struct Visible<T: Bound<(self::__VerinSelf, self::__VerinSerdePred)>>(
        Vec<(
            T,
            <() as Select<for<'de> fn(&'de u8)>>::Item,
            <() as Select<for<'other> fn(&'other u8)>>::Item,
            <() as Select<renamed!()>>::Item,
            [u8; self::__verin_raw],
        )>,
    );
    #[verin::domain(len(1..=2), no_proptest)]
    struct Arrays(Vec<[u8; raw!()]>);

    fn key<const N: usize>(value: &u8) -> &u8 {
        assert_eq!(N, 2);
        value
    }
    #[verin::domain(len(0..=1), distinct_by(key::<{items!()}>), no_proptest)]
    struct One(Vec<u8>);
    #[verin::domain(len(0..=2), distinct_by(key::<{items!()}>), no_proptest)]
    struct Two(Vec<u8>);

    #[test]
    fn matches_plain_rust() {
        type Item = <() as Select<signature!()>>::Item;
        assert!(Shadow::try_new(vec![1u8]).is_ok());
        let rows: Vec<(u8, Item)> = vec![(1, 2)];
        let map: BTreeMap<u8, Item> = BTreeMap::from([(1, 2)]);
        assert_eq!(Rows::try_new(rows.clone()).unwrap().into_inner(), rows);
        assert_eq!(Lookup::try_new(map.clone()).unwrap().into_inner(), map);
        assert!(Visible::try_new(vec![(1u8, 2, 3, 4, [5, 6])]).is_ok());
        assert!(Arrays::try_new(vec![[1, 2]]).is_ok());
        assert!(Count::try_new(1).is_ok());
        assert!(Text::try_new(String::from("hi")).is_ok());
        assert!(One::try_new(vec![1]).is_ok());
        assert!(One::try_new(vec![1, 2]).is_err());
        assert!(Two::try_new(vec![1, 2]).is_ok());
        assert!(Two::try_new(vec![1, 1]).is_err());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn readers_and_writers_follow_the_plain_collections() {
        let rows = vec![(1u8, 2u8)];
        let map = BTreeMap::from([(1u8, 2u8)]);
        let json = serde_json::to_string(&rows).unwrap();
        let batch: Rows<u8> = serde_json::from_str(&json).unwrap();
        assert_eq!(batch.as_inner(), &rows);
        assert_eq!(serde_json::to_string(&batch).unwrap(), json);
        let json = serde_json::to_string(&map).unwrap();
        let lookup: Lookup<u8> = serde_json::from_str(&json).unwrap();
        assert_eq!(lookup.as_inner(), &map);
        assert_eq!(serde_json::to_string(&lookup).unwrap(), json);
    }
}
mod group {
    macro_rules! byte {
        () => {
            u8
        };
    }
    #[verin::domain(len(1..=4), no_proptest)]
    struct Group<GroupError>(Vec<(GroupError, byte!())>);
    #[test]
    fn construct() {
        assert!(Group::try_new(vec![(1u8, 2)]).is_ok());
    }
}
mod batch {
    macro_rules! byte {
        () => {
            u8
        };
    }
    trait Bound<T> {}
    impl Bound<u8> for u8 {}
    #[verin::domain(len(1..=4), no_proptest)]
    struct Batch<BatchError: Bound<byte!()>>(Vec<BatchError>);
    #[test]
    fn construct() {
        assert!(Batch::<u8>::try_new(vec![]).is_err());
    }
}
mod pairs {
    macro_rules! byte {
        () => {
            u8
        };
    }
    fn key<T>(pair: &(u8, T)) -> &u8 {
        &pair.0
    }
    #[verin::domain(distinct_by(key), no_proptest)]
    struct Pairs<T>(Vec<(byte!(), T)>);
    #[test]
    fn duplicates() {
        assert!(Pairs::try_new(vec![(1, 2u8), (1, 3)]).is_err());
    }
}
mod width {
    macro_rules! width {
        ($owner:ty) => {
            <$owner>::WIDTH
        };
    }
    #[verin::domain(len(1..=4), no_proptest, no_serde, no_schemars)]
    struct Rows(Vec<[u8; width!(Self)]>);
    impl Rows {
        const WIDTH: usize = 2;
    }
    #[test]
    fn construct() {
        assert!(Rows::try_new(vec![[1, 2]]).is_ok());
    }
}
mod rows {
    macro_rules! byte {
        () => {
            u8
        };
    }
    #[verin::domain(len(1..=4), no_proptest)]
    struct Rows<T>(Vec<(T, byte!())>);
    #[test]
    fn construct() {
        assert!(Rows::try_new(vec![(1u8, 2)]).is_ok());
    }
}
mod map {
    use std::collections::BTreeMap;
    macro_rules! byte {
        () => {
            u8
        };
    }
    #[verin::domain(len_entries(1..=4), no_proptest)]
    struct Map<T>(BTreeMap<u8, (T, byte!())>);
    #[test]
    fn construct() {
        assert!(Map::try_new(BTreeMap::from([(1, (2u8, 3))])).is_ok());
    }
}
mod signature {
    trait Bound<F> {}
    impl<F> Bound<F> for u8 {}
    macro_rules! sig {
        () => {
            for<'de> fn(&'de u8)
        };
    }
    #[verin::domain(len(0..=1), no_proptest, no_schemars)]
    struct Both<T: Bound<sig!()> + Bound<for<'__verin_de> fn(&'__verin_de u16)>>(Vec<T>);
    #[verin::domain(len(0..=1), no_proptest, no_schemars)]
    struct Hidden<T: Bound<sig!()>>(Vec<T>);
    #[test]
    fn construct() {
        assert!(Both::try_new(vec![1u8]).is_ok());
        assert!(Hidden::try_new(vec![1u8]).is_ok());
    }
}
mod owner {
    struct __VerinSelf;
    macro_rules! marker {
        () => {
            __VerinSelf
        };
    }
    trait Bound<F> {}
    impl Bound<__VerinSelf> for u8 {}
    #[verin::domain(len(1..=4), no_proptest)]
    struct Row<Row: Bound<marker!()>>(Vec<Row>);
    #[test]
    fn construct() {
        assert!(Row::try_new(vec![1u8]).is_ok());
    }
}
mod checker {
    #[allow(non_upper_case_globals)]
    const __verin_items: usize = 2;
    macro_rules! items {
        () => {
            __verin_items
        };
    }
    trait Bound<F> {}
    impl Bound<[u8; 2]> for u8 {}
    fn key<T>(value: &T) -> &u8 {
        let _ = value;
        &1
    }
    #[verin::domain(distinct_by(key), no_proptest)]
    struct Row<T: Bound<[u8; items!()]>>(Vec<T>);
    #[test]
    fn duplicates() {
        assert!(Row::try_new(vec![1u8, 2]).is_err());
    }
}

/// Caller defines an item for every generated (or formerly generated) name so
/// macros inside written types and bounds exercise full hygiene isolation.
#[allow(clippy::type_complexity)]
mod domain_names {
    use std::collections::BTreeMap;

    macro_rules! constants {
        ($($name:ident)*) => {
            $(
                #[allow(non_upper_case_globals)]
                const $name: usize = 2;
            )*
            macro_rules! width {
                () => {{
                    $(assert!($name == 2);)*
                    2
                }};
            }
        };
    }
    constants! {
        N __VERIN_INDEX_N __VERIN_SCHEMA_MAX __VERIN_SCHEMA_MIN __VERIN_STR_CAP __VERIN_VALUE
        __verin_actual __verin_array __verin_checked_items __verin_deserializer __verin_dispatch
        __verin_err __verin_f __verin_fmt __verin_generator __verin_idx __verin_index
        __verin_inner __verin_item __verin_items __verin_label __verin_raw __verin_refined
        __verin_rhs __verin_s __verin_serializer __verin_str_sample_hint __verin_str_schema
        __verin_v __verin_val
        __verin_domain_actual __verin_domain_array __verin_domain_deserializer
        __verin_domain_dispatch __verin_domain_err __verin_domain_f __verin_domain_generator
        __verin_domain_idx __verin_domain_index __verin_domain_item __verin_domain_label
        __verin_domain_raw __verin_domain_refined __verin_domain_rhs __verin_domain_s
        __verin_domain_serializer __verin_domain_val
    }

    macro_rules! types {
        ($($name:ident)*) => {
            $(struct $name;)*
            macro_rules! marker {
                () => { (for<'de, 'de_, '__verin_lt_0> fn(&'de u8, &'de_ u8, &'__verin_lt_0 u8), $($name,)*) };
            }
        };
    }
    types! {
        __DomainReader __VerinDe __VerinDistinctCall __VerinElem __VerinErr __VerinPred
        __VerinRaw __VerinSelf __VerinSer __VerinSerdePred __VerinStrInner __VerinStrRule __VerinT
    }

    /// Resolves to concrete carriers only when both macros see caller items.
    struct Pick<M, const W: usize>(M);
    trait Carrier {
        const MAX: usize;
        type Int;
        type Float;
        type Text;
        type Time;
    }
    impl Carrier for Pick<marker!(), 2> {
        const MAX: usize = 2;
        type Int = u8;
        type Float = f64;
        type Text = String;
        type Time = core::time::Duration;
    }
    macro_rules! carrier {
        ($kind:ident) => {
            <Pick<marker!(), { width!() }> as Carrier>::$kind
        };
    }
    trait Bound<M> {}
    impl Bound<(marker!(), [u8; 2])> for u8 {}

    fn key<const W: usize, T>(value: &T) -> &T {
        assert_eq!(W, 2);
        value
    }

    #[verin::domain(1..=2)]
    #[derive(Debug)]
    struct Count(carrier!(Int));
    #[verin::domain(index_below(Pick::<marker!(), { width!() }>::MAX))]
    #[derive(Debug)]
    struct Slot(usize);
    #[verin::domain(finite)]
    #[derive(Debug)]
    struct Rate(carrier!(Float));
    #[verin::domain(1ms..=2ms)]
    #[derive(Debug)]
    struct Delay(carrier!(Time));
    #[verin::domain(bytes(1..=Pick::<marker!(), { width!() }>::MAX))]
    #[derive(Debug)]
    struct Text(carrier!(Text));
    #[cfg(feature = "url")]
    #[verin::domain(http_url)]
    #[derive(Debug)]
    struct Link(<Pick<marker!(), { width!() }> as Choose<url::Url>>::Type);
    #[cfg(feature = "uuid")]
    #[verin::domain(uuid_v4)]
    #[derive(Debug)]
    struct Id(<Pick<marker!(), { width!() }> as Choose<uuid::Uuid>>::Type);
    #[cfg(feature = "decimal")]
    #[verin::domain(max_scale = 2)]
    #[derive(Debug)]
    struct Money(<Pick<marker!(), { width!() }> as Choose<rust_decimal::Decimal>>::Type);
    #[cfg(feature = "decimal")]
    #[verin::domain(0.0..=1.0)]
    #[derive(Debug)]
    struct Share(<Pick<marker!(), { width!() }> as Choose<rust_decimal::Decimal>>::Type);
    #[cfg(any(feature = "url", feature = "uuid", feature = "decimal"))]
    trait Choose<T> {
        type Type;
    }
    #[cfg(any(feature = "url", feature = "uuid", feature = "decimal"))]
    impl<T> Choose<T> for Pick<marker!(), 2> {
        type Type = T;
    }

    #[verin::domain(len(1..=2))]
    #[derive(Debug)]
    struct Plain(Vec<[u8; width!()]>);
    #[verin::domain(len_entries(1..=2))]
    #[derive(Debug)]
    struct PlainMap(BTreeMap<u8, [u8; width!()]>);
    #[verin::domain(len(1..=Pick::<marker!(), { width!() }>::MAX), distinct)]
    struct Rows<T: Bound<(marker!(), [u8; width!()])>>(Vec<(T, [u8; width!()])>);
    #[verin::domain(len(0..=1), distinct)]
    struct Single<T: Bound<(marker!(), [u8; width!()])>>(Vec<(T, [u8; width!()])>);
    #[verin::domain(len_entries(1..=Pick::<marker!(), { width!() }>::MAX))]
    struct Lookup<T>(BTreeMap<T, [u8; width!()]>)
    where
        T: Bound<(marker!(), [u8; width!()])>;
    #[verin::domain(len(0..=2), distinct_by(key::<{ width!() }, _>))]
    struct Keyed<T: Bound<(marker!(), [u8; width!()])> + Ord>(Vec<T>);
    #[verin::domain(len(0..=1), distinct_by(key::<{ width!() }, _>))]
    #[derive(Debug)]
    struct KeyedSingle(Vec<carrier!(Int)>);

    #[test]
    fn scalars_resolve_the_callers_items() {
        assert_eq!(*Count::try_new(1).unwrap().as_inner(), 1);
        assert_eq!(Count::try_new(3).unwrap_err(), CountError::AboveMax { value: 3 });
        assert_eq!("2".parse::<Count>().unwrap().into_inner(), 2);
        let mut pair = [4, 5];
        let slot = Slot::try_new(1).unwrap();
        assert_eq!(*slot.get_from(&pair), 5);
        slot.set_in(&mut pair, 6);
        assert_eq!(pair, [4, 6]);
        assert!(Slot::try_new(2).is_err());
        assert!(Rate::try_new(0.5).is_ok());
        assert!(Rate::try_new(f64::NAN).is_err());
        #[cfg(feature = "decimal")]
        assert!(Share::try_new(rust_decimal::Decimal::TWO).is_err());
        assert!(Delay::try_new(core::time::Duration::from_millis(1)).is_ok());
        assert!(Text::try_new(String::from("ab")).is_ok());
        assert!(Text::try_new(String::from("abc")).is_err());
        #[cfg(feature = "url")]
        assert!(Link::try_new(url::Url::parse("https://example.com/").unwrap()).is_ok());
        #[cfg(feature = "uuid")]
        assert!(Id::try_new(uuid::Uuid::nil()).is_err());
        #[cfg(feature = "decimal")]
        assert!(Money::try_new(rust_decimal::Decimal::ONE).is_ok());
    }

    #[test]
    fn collections_resolve_the_callers_items() {
        assert!(Plain::try_new(vec![[1, 2]]).is_ok());
        assert_eq!(Plain::try_new(vec![]).unwrap_err(), PlainError::Len { actual: 0 });
        assert!(PlainMap::try_new(BTreeMap::from([(1, [1, 2])])).is_ok());
        let mut rows = Rows::try_new(vec![(1u8, [1, 2])]).unwrap();
        assert_eq!(rows.try_push((1, [1, 2])).err().unwrap(), RowsError::Duplicate { index: 1 });
        assert_eq!(RowsError::Duplicate { index: 1 }.to_string(), "duplicate entry at index 1");
        assert_eq!(Single::<u8>::try_new(vec![]).unwrap().into_inner(), vec![]);
        assert!(Lookup::try_new(BTreeMap::from([(1u8, [1, 2])])).is_ok());
        assert_eq!(
            Lookup::<u8>::try_new(BTreeMap::new()).err().unwrap().to_string(),
            "collection length 0 is out of allowed range"
        );
        assert!(Keyed::try_new(vec![1u8, 2]).is_ok());
        assert!(Keyed::try_new(vec![1u8, 1]).is_err());
        assert!(KeyedSingle::try_new(vec![1]).is_ok());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn readers_and_writers_resolve_the_callers_items() {
        let map = BTreeMap::from([(1u8, [1u8, 2])]);
        let json = serde_json::to_string(&map).unwrap();
        let lookup: Lookup<u8> = serde_json::from_str(&json).unwrap();
        assert_eq!(lookup.as_inner(), &map);
        assert_eq!(serde_json::to_string(&lookup).unwrap(), json);
        assert!(serde_json::from_str::<Lookup<u8>>("{}").is_err());
        let rows: Rows<u8> = serde_json::from_str("[[1,[1,2]]]").unwrap();
        assert_eq!(serde_json::to_string(&rows).unwrap(), "[[1,[1,2]]]");
        assert!(serde_json::from_str::<Plain>("[]").is_err());
        assert!(serde_json::from_str::<Count>("3").is_err());
        assert!(serde_json::from_str::<Text>("\"abc\"").is_err());
    }
}

/// Generated code binds parameters to the domain's own name without lint noise.
#[forbid(nonstandard_style, unused_variables)]
mod domain_own_name {
    macro_rules! byte {
        () => {
            u8
        };
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
    enum Color {
        Red,
    }
    #[verin::domain(len(0..=1), no_proptest, no_serde, no_schemars)]
    struct Red<T>(Vec<(T, byte!())>);
    #[verin::domain(len(0..=1), no_proptest, no_serde, no_schemars)]
    struct Paint<T>(Vec<(T, byte!())>);

    const LIMIT: usize = 2;

    #[test]
    fn domain_can_share_name_with_enum_variant() {
        let mut red = Red::try_new(vec![]).unwrap();
        assert!(red.try_push((Color::Red, 1)).is_ok());
        assert_eq!(red.try_push((Color::Red, 1)).err().unwrap(), RedError::Len { actual: LIMIT });
        assert!(Paint::try_new(vec![(1u8, 1)]).is_ok());
    }
}

/// Raw and non-raw identifiers (`r#Rows` and `Rows`) refer to the same name.
mod raw_parameters {
    use std::collections::BTreeMap;

    macro_rules! byte {
        () => {
            u8
        };
    }
    #[verin::domain(len(1..=4), no_proptest)]
    struct Rows<r#Rows>(Vec<(r#Rows, byte!())>);
    #[verin::domain(len(1..=4), no_proptest)]
    struct Group<r#GroupError>(Vec<(r#GroupError, byte!())>);
    #[verin::domain(len_entries(1..=4), no_proptest)]
    struct r#Map<Map>(BTreeMap<u8, (Map, byte!())>);
    #[verin::domain(len_entries(1..=4), no_proptest)]
    struct Table<r#TableError>(BTreeMap<u8, (r#TableError, byte!())>);

    #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
    mod keyword {
        #[verin::domain(len(1..=4), no_proptest)]
        pub struct r#type<T>(Vec<(T, byte!())>);
    }

    #[test]
    fn domain_can_use_raw_keyword_name() {
        assert!(keyword::r#type::try_new(vec![(1u8, 2)]).is_ok());
    }

    #[test]
    fn raw_type_param_can_shadow_domain_or_error_name() {
        assert!(Rows::try_new(vec![(1u8, 2)]).is_ok());
        assert_eq!(Group::<u8>::try_new(vec![]).err().unwrap(), GroupError::Len { actual: 0 });
        assert!(Map::try_new(BTreeMap::from([(1, (2u8, 3))])).is_ok());
        assert_eq!(
            Table::<u8>::try_new(BTreeMap::new()).err().unwrap(),
            TableError::Len { actual: 0 }
        );
    }
}

mod hidden_bounds {
    // A generated alias named `__VerinPred` would shadow the type used by `cap!()`.
    struct __VerinPred;
    impl __VerinPred {
        const MAX: usize = 4;
    }

    macro_rules! cap {
        () => {
            __VerinPred::MAX
        };
    }

    struct Limit<const WIDTH: usize>;
    impl<const WIDTH: usize> Limit<WIDTH> {
        const MAX: usize = WIDTH;
    }

    macro_rules! qualified_cap {
        () => {
            self::__VerinPred::MAX
        };
    }

    #[verin::domain(1..=Limit::<{ cap!() }>::MAX)]
    #[derive(Debug)]
    struct Band(usize);

    // Check that the domain macro accepts a caller-supplied lint allowance.
    #[allow(clippy::cast_lossless)]
    #[verin::domain(1..=Limit::<{ qualified_cap!() }>::MAX)]
    #[derive(Debug)]
    struct Qualified(usize);

    fn check(n: usize) {
        let expected = (1..=4).contains(&n);
        assert_eq!((1..=Limit::<{ cap!() }>::MAX).contains(&n), expected);
        assert_eq!((1..=Limit::<{ qualified_cap!() }>::MAX).contains(&n), expected);
        assert_eq!(Band::try_new(n).is_ok(), expected);
        assert_eq!(Qualified::try_new(n).is_ok(), expected);
        #[cfg(feature = "serde")]
        {
            let input = n.to_string();
            assert_eq!(serde_json::from_str::<Band>(&input).is_ok(), expected);
            assert_eq!(serde_json::from_str::<Qualified>(&input).is_ok(), expected);
        }
    }

    mod tests {
        mod try_new {
            use super::super::*;

            #[test]
            fn resolves_callers_maximum() {
                assert_eq!(Band::const_new::<4>().into_inner(), 4);
                assert_eq!(Qualified::const_new::<4>().into_inner(), 4);
                for n in [0, 1, 4, 5] {
                    check(n);
                }
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod try_new {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn agrees_with_plain_rust() {
                TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(0usize..32), |n| {
                    super::super::check(n);
                    Ok(())
                })
                .unwrap();
            }
        }
    }
}

mod borrowed_normalization {
    #[verin::domain(
        normalize(ascii_uppercase),
        chars(1),
        each_char('A' | 'a'),
        each_char('A' | 'b'),
        borrowed = JointRef
    )]
    #[derive(Debug)]
    struct Joint(String);
    #[verin::domain(normalize(trim), chars(1), each_char('é'), borrowed = AccentRef)]
    #[derive(Debug)]
    struct Accent(String);
    #[verin::domain(normalize(trim), chars(0), borrowed = ZeroRef)]
    #[derive(Debug)]
    struct Zero(String);
    #[verin::domain(normalize(trim_ascii, ascii_lowercase), bytes(0), borrowed = EmptyRef)]
    #[derive(Debug)]
    struct Empty(String);
    #[verin::domain(normalize(trim), bytes(1), each_char('A' | '\u{a0}'), borrowed = ByteRef)]
    #[derive(Debug)]
    struct Byte(String);
    #[verin::domain(normalize(trim), bytes(1..=2), each_char('A' | '\u{a0}'), borrowed = TwoRef)]
    #[derive(Debug)]
    struct Two(String);
    #[verin::domain(
        normalize(ascii_uppercase),
        chars(1),
        each_char('A' | 'a'),
        each_char('A' | 'a' | 'b'),
        borrowed = WideRef
    )]
    #[derive(Debug)]
    struct Wide(String);
    #[verin::domain(normalize(trim), chars(1), each_char('é' | '\u{a0}'), borrowed = WhiteRef)]
    #[derive(Debug)]
    struct White(String);
    #[verin::domain(normalize(trim), chars(1), bytes(2), each_char('é' | ' '), borrowed = SingleRef)]
    #[derive(Debug)]
    struct Single(String);
    #[verin::domain(normalize(trim), chars(1..=2), bytes(2), each_char('é' | ' '), borrowed = PairRef)]
    #[derive(Debug)]
    struct Pair(String);
    #[verin::domain(
        normalize(trim),
        predicate(super::implied_borrowed_normalization_error::StartsWithA),
        borrowed = OpaqueRef
    )]
    #[derive(Debug)]
    struct Opaque(String);
    const LIMIT: usize = 1;
    #[verin::domain(normalize(trim), chars(0..=LIMIT), borrowed = OneRef)]
    #[derive(Debug)]
    struct One(String);

    fn check(s: &str) {
        macro_rules! canonical {
            ($view:ident, $error:ident, $valid:expr) => {
                match $view::try_new(s) {
                    Ok(value) => {
                        assert!($valid);
                        assert_eq!(value.as_str(), s);
                    }
                    Err($error::Domain(_)) => assert!(!($valid)),
                }
            };
        }
        canonical!(JointRef, JointRefError, s == "A");
        canonical!(AccentRef, AccentRefError, s == "é");
        canonical!(ZeroRef, ZeroRefError, s.is_empty());
        canonical!(EmptyRef, EmptyRefError, s.is_empty());
        canonical!(ByteRef, ByteRefError, s == "A");
        canonical!(SingleRef, SingleRefError, s == "é");
        assert_eq!(matches!(PairRef::try_new(s), Err(PairRefError::NotNormalized)), s == "  ");
        assert_eq!(
            matches!(OpaqueRef::try_new(s), Err(OpaqueRefError::NotNormalized)),
            s.starts_with('A') && s.trim() != s
        );
        assert_eq!(matches!(TwoRef::try_new(s), Err(TwoRefError::NotNormalized)), s == "\u{a0}");
        assert_eq!(
            matches!(WhiteRef::try_new(s), Err(WhiteRefError::NotNormalized)),
            s == "\u{a0}"
        );
        assert_eq!(matches!(WideRef::try_new(s), Err(WideRefError::NotNormalized)), s == "a");
        assert_eq!(
            matches!(OneRef::try_new(s), Err(OneRefError::NotNormalized)),
            s.chars().count() <= LIMIT && s.trim() != s
        );
    }

    mod tests {
        mod try_new {
            use super::super::check;

            #[test]
            fn every_scalar_and_short_strings() {
                check("");
                for c in char::MIN..=char::MAX {
                    check(c.encode_utf8(&mut [0; 4]));
                }
                let alphabet = ['A', 'a', 'b', 'é', ' ', '\u{b}', '\u{a0}', '\u{3000}'];
                for a in alphabet {
                    for b in alphabet {
                        check(&format!("{a}{b}"));
                    }
                }
            }
        }
    }

    mod proptests {
        mod try_new {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn agrees_with_rust_strings() {
                let mut runner = TestRunner::new(Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(
                        &proptest::collection::vec(proptest::prelude::any::<char>(), 0..=3),
                        |chars| {
                            for s in [
                                "",
                                "A",
                                "a",
                                "é",
                                "\u{a0}",
                                &chars.into_iter().collect::<String>(),
                            ] {
                                super::super::check(s);
                            }
                            Ok(())
                        },
                    )
                    .unwrap();
            }
        }
    }
}

mod predicate_with_an_extension_method {
    use core::marker::PhantomData;

    struct AlwaysOk;

    impl verin::Predicate<str> for AlwaysOk {
        type Error = core::convert::Infallible;

        fn check(_: &str) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    trait Extension {
        fn sample_hint(self) -> u8;
    }

    impl Extension for &PhantomData<AlwaysOk> {
        fn sample_hint(self) -> u8 {
            42
        }
    }

    #[verin::domain(predicate(AlwaysOk))]
    #[derive(Debug)]
    struct Text(String);

    #[test]
    fn does_not_reach_generated_code() {
        assert_eq!((&PhantomData::<AlwaysOk>).sample_hint(), 42);
        assert!(Text::try_new(String::from("hello")).is_ok());
    }
}

mod generated_derives {
    use ::verin::model as derive;

    #[::core::derive(::core::fmt::Debug, ::core::clone::Clone)]
    struct Plain;

    #[verin::model(no_proptest, no_schemars)]
    pub struct Entry {
        #[verin(1..=2)]
        count: u8,
    }

    #[verin::domain(bytes(1..=3), borrowed = TextRef, no_proptest, no_schemars)]
    pub struct Text(String);

    fn key(value: &u8) -> &u8 {
        value
    }

    #[verin::domain(len(1..=2), distinct_by(key), no_proptest, no_schemars)]
    pub struct Keys(Vec<u8>);

    #[verin::domain(1..=3, no_proptest, no_schemars)]
    pub struct Count(u8);

    #[test]
    fn caller_attribute_cannot_capture_error_or_helper_derives() {
        fn check<T: ::core::fmt::Debug + ::core::clone::Clone>() {}
        check::<Plain>();
        check::<EntryError>();
        check::<TextError>();
        check::<KeysError>();
        check::<CountError>();
        assert!(Entry::try_new(0).is_err());
        assert!(Text::try_new(String::from("ok")).is_ok());
        assert!(Keys::try_new(vec![1, 1]).is_err());
    }
}

mod qualified_debug_aliases {
    use ::core::fmt::Debug as Default;
    use ::core::fmt::Debug as Deserialize;

    mod core {
        pub mod default {
            pub use ::core::fmt::Debug as Default;
        }
    }

    mod serde {
        pub use ::core::fmt::Debug as Deserialize;
    }

    #[derive(self::Default)]
    struct Plain;

    #[verin::model(no_proptest, no_serde, no_schemars)]
    #[derive(self::Default)]
    struct Entry {
        count: u8,
    }

    #[verin::domain(1..=2, no_proptest, no_serde, no_schemars)]
    #[derive(self::core::default::Default)]
    struct Count(u8);

    #[verin::closed_set(no_proptest, no_serde, no_schemars)]
    #[derive(self::Deserialize, Clone, Copy, PartialEq, Eq)]
    enum State {
        Open,
        Closed,
    }

    #[verin::model(no_proptest, no_serde, no_schemars)]
    #[derive(self::serde::Deserialize)]
    struct Record {
        value: u8,
    }

    #[test]
    fn qualified_aliases_derive_debug() {
        fn debug<T: ::core::fmt::Debug>() {}
        debug::<Plain>();
        debug::<Entry>();
        debug::<Count>();
        debug::<State>();
        debug::<Record>();
    }

    #[test]
    fn renamed_import_in_function_derives_debug() {
        use ::core::fmt::Debug as Printed;

        #[verin::model(no_proptest, no_serde, no_schemars)]
        #[derive(Printed)]
        struct Local {
            value: u8,
        }

        assert!(format!("{:?}", Local::new(1)).contains("Local"));
    }
}

mod user_transparent_repr {
    use std::collections::BTreeMap;

    #[verin::domain(1..=3)]
    #[repr(transparent)]
    #[derive(Debug)]
    struct Count(u8);

    #[verin::domain(1ms..=3ms)]
    #[repr(transparent)]
    #[derive(Debug)]
    struct Pause(core::time::Duration);

    #[verin::domain(finite)]
    #[repr(transparent)]
    #[derive(Debug)]
    struct Ratio(f64);

    #[verin::domain(bytes(1..=3))]
    #[repr(transparent)]
    #[derive(Debug)]
    struct Text(String);

    #[verin::domain(len(1..=3), distinct)]
    #[repr(transparent)]
    #[derive(Debug)]
    struct Items(Vec<u8>);

    #[verin::domain(len_entries(1..=3))]
    #[repr(transparent)]
    #[derive(Debug)]
    struct Entries(BTreeMap<u8, u8>);

    #[test]
    fn is_the_layout_that_the_macro_gives() {
        assert_eq!(size_of::<Count>(), size_of::<u8>());
        assert_eq!(size_of::<Pause>(), size_of::<core::time::Duration>());
        assert_eq!(size_of::<Ratio>(), size_of::<f64>());
        assert_eq!(size_of::<Text>(), size_of::<String>());
        assert_eq!(size_of::<Items>(), size_of::<Vec<u8>>());
        assert_eq!(size_of::<Entries>(), size_of::<BTreeMap<u8, u8>>());
        assert_eq!(Count::try_new(2).unwrap().into_inner(), 2);
    }
}

mod value_const_parameter {
    /// A type sharing the name of the const parameter below.
    type N = u8;

    #[derive(verin::Value)]
    struct Packet<'a, T, const N: usize>(&'a [T; N], Option<Box<Self>>);

    #[test]
    fn is_not_replaced_by_a_type() {
        fn needs_value<T: verin::Value>() {}
        needs_value::<Packet<'static, N, 4>>();
    }
}

mod value_parameter_called_like_the_type {
    use core::cell::Cell;
    use core::primitive::u8 as __VERIN_C1;

    #[derive(verin::Value)]
    struct Batch<Batch>(Batch);

    #[derive(verin::Value)]
    struct Block<Block, const N: usize>(Block, [u8; N]);

    #[derive(verin::Value)]
    struct Packet<'a, r#Packet, const N: usize>(&'a [Packet; N], Vec<self::Packet<'a, Packet, N>>);

    #[derive(verin::Value)]
    enum Tagged<Tagged> {
        Unused(core::marker::PhantomData<Tagged>),
    }

    #[test]
    fn derives_value_for_the_type() {
        fn needs_value<T: verin::Value>() {}
        needs_value::<Batch<u8>>();
        needs_value::<Block<__VERIN_C1, 4>>();
        needs_value::<Packet<'static, u8, 4>>();
        needs_value::<Tagged<Cell<u8>>>();
    }
}

mod value_bound_behind_a_macro {
    macro_rules! payload {
        () => {
            T
        };
    }
    macro_rules! byte {
        () => {
            u8
        };
    }

    #[derive(verin::Value)]
    struct Envelope<T>(payload!());

    #[derive(verin::Value)]
    struct Labelled<T>(payload!(), byte!());

    #[derive(verin::Value)]
    struct Chain<T>(Vec<(payload!(), Self)>);

    #[test]
    fn is_inferred() {
        fn needs_value<T: verin::Value>() {}
        needs_value::<Envelope<u8>>();
        needs_value::<Labelled<u8>>();
        needs_value::<Chain<u8>>();
    }
}

mod trailing_commas {
    #[verin::model]
    #[verin::check(Order, "low must not exceed high", exec = |low: &u8, high: &u8, _: &String| low <= high,)]
    #[verin::check(Both, "both must not be three", Self::not_both_three)]
    #[derive(Debug, PartialEq, Eq)]
    struct Span {
        #[verin(1..=3,)]
        low: u8,
        #[verin(..=3,)]
        high: u8,
        #[verin(chars(1..=2),)]
        name: String,
    }

    impl Span {
        fn not_both_three(&self) -> bool {
            (self.low, self.high) != (3, 3)
        }
    }

    #[test]
    fn are_accepted_after_a_rule() {
        let make = |low, high| Span::try_new(low, high, String::from("a"));
        assert!(make(1, 3).is_ok());
        assert_eq!(make(2, 1), Err(SpanError::Order));
        assert_eq!(make(3, 3), Err(SpanError::Both));
        assert!(matches!(make(0, 3), Err(SpanError::Low(_))));
    }
}

mod distinct_limit_called_like_the_checker {
    #[allow(non_snake_case)]
    mod __VerinDistinctBatch {
        pub const MIN: usize = 1;
        pub const MAX: usize = 2;
    }

    const fn key(value: &u8) -> &u8 {
        value
    }

    #[verin::domain(
        len(__VerinDistinctBatch::MIN..=__VerinDistinctBatch::MAX),
        distinct_by(key)
    )]
    #[derive(Debug, PartialEq, Eq)]
    struct Batch(Vec<u8>);

    #[test]
    fn keeps_its_value() {
        assert!(Batch::try_new(vec![1, 2]).is_ok());
        assert_eq!(Batch::try_new(vec![]), Err(BatchError::Len { actual: 0 }));
        assert_eq!(Batch::try_new(vec![1, 2, 3]), Err(BatchError::Len { actual: 3 }));
        assert_eq!(Batch::try_new(vec![1, 1]), Err(BatchError::Duplicate { index: 1 }));
    }
}

#[deny(deprecated, unfulfilled_lint_expectations)]
mod domain_allows_deprecated_field_type {
    use std::collections::BTreeMap;

    #[deprecated]
    type Byte = u8;
    #[deprecated]
    type Index = usize;
    #[deprecated]
    type Text = String;
    #[deprecated]
    type Pause = core::time::Duration;
    #[deprecated]
    type Real = f64;

    #[deprecated]
    type Rule = verin::PrintableLine;

    #[deprecated]
    #[verin::domain(1..=5)]
    #[derive(Debug)]
    struct Wide(u8);

    #[verin::domain(1..=3, const_param(u8))]
    #[allow(deprecated)]
    #[derive(Debug)]
    struct Count(Byte);

    #[verin::domain(1..=3, widens_to(Wide))]
    #[allow(deprecated)]
    #[derive(Debug)]
    struct Narrow(u8);

    #[verin::domain(predicate(Rule))]
    #[allow(deprecated)]
    #[derive(Debug)]
    struct Line(String);

    #[verin::domain(index_below(4))]
    #[expect(deprecated)]
    #[derive(Debug)]
    struct Slot(Index);

    #[verin::domain(normalize(trim), bytes(1..=3), borrowed = LabelRef)]
    #[expect(deprecated)]
    #[derive(Debug)]
    struct Label(Text);

    #[verin::domain(1ms..=3ms)]
    #[expect(deprecated)]
    #[derive(Debug)]
    struct Delay(Pause);

    #[verin::domain(finite)]
    #[allow(deprecated)]
    #[derive(Debug)]
    struct Reading(Real);

    #[verin::domain(len(1..=3), distinct)]
    #[allow(deprecated)]
    #[derive(Debug)]
    struct Items(Vec<Byte>);

    #[verin::domain(len_entries(1..=3))]
    #[allow(deprecated)]
    #[derive(Debug)]
    struct Entries(BTreeMap<Byte, Byte>);

    #[cfg(feature = "decimal")]
    mod decimal {
        #[deprecated]
        type Money = rust_decimal::Decimal;

        #[verin::domain(1.0..=3.0)]
        #[allow(deprecated)]
        #[derive(Debug)]
        struct Price(Money);

        #[test]
        fn compiles() {
            assert!(Price::try_new(2.into()).is_ok());
        }
    }

    #[cfg(feature = "url")]
    mod url {
        #[deprecated]
        type Link = url::Url;

        #[verin::domain(http_url)]
        #[allow(deprecated)]
        #[derive(Debug)]
        struct Site(Link);

        #[test]
        fn compiles() {
            assert!("https://example.com".parse::<Site>().is_ok());
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid {
        #[deprecated]
        type Id = uuid::Uuid;

        #[verin::domain(uuid_v4)]
        #[allow(deprecated)]
        #[derive(Debug)]
        struct Key(Id);

        #[test]
        fn compiles() {
            assert!(Key::try_new(uuid::Uuid::nil()).is_err());
        }
    }

    #[test]
    fn compiles_for_each_family() {
        assert!(Count::try_new(2).is_ok());
        assert!(Slot::try_new(2).is_ok());
        assert!(Narrow::try_new(2).is_ok());
        assert!(Line::try_new("a".to_owned()).is_ok());
        assert!(Label::try_new(" a ".to_owned()).is_ok());
        assert!(LabelRef::try_new("a").is_ok());
        assert!(Delay::try_new(core::time::Duration::from_millis(2)).is_ok());
        assert!(Reading::try_new(1.5).is_ok());
        assert!(Items::try_new(vec![1, 2]).is_ok());
        assert!(Entries::try_new(BTreeMap::from([(1, 2)])).is_ok());
    }
}

/// Rust rejects `#[allow(lint)]` inside a `#[forbid(lint)]` scope; Clippy
/// verifies that none of these five lints are allowed by macro expansions.
#[forbid(
    clippy::cast_lossless,
    clippy::cast_possible_wrap,
    clippy::implicit_return,
    clippy::new_without_default,
    clippy::panic
)]
mod forbidden_clippy_lints {
    const MAX_BYTE: u8 = 3;
    const MAX_SIZE: usize = 3;
    const MAX_SIGNED: i64 = 3;

    #[verin::domain(1..=3, const_param(u8))]
    #[derive(Debug)]
    struct Level(u8);

    #[verin::domain(..=MAX_BYTE)]
    #[derive(Debug)]
    struct NamedByte(u8);

    #[verin::domain(1..=MAX_SIZE)]
    #[derive(Debug)]
    struct NamedSize(usize);

    #[verin::domain(..=MAX_SIGNED)]
    #[derive(Debug)]
    struct NamedSigned(i64);

    #[verin::domain(1ms..=3ms)]
    #[derive(Debug)]
    struct Delay(core::time::Duration);

    #[verin::domain(bytes(1..=3), borrowed = TextRef)]
    #[derive(Debug)]
    struct Text(String);

    #[verin::model]
    #[derive(Debug)]
    struct Pair {
        level: Level,
        delay: Delay,
    }

    #[test]
    fn domains_and_models_compile() {
        assert!(NamedByte::try_new(4).is_err());
        assert!(NamedSize::try_new(4).is_err());
        assert!(NamedSigned::try_new(4).is_err());
        assert!(Text::try_new("a".to_owned()).is_ok());
        assert!(TextRef::try_new("a").is_ok());
        let pair = Pair::new(Level::const_new::<3>(), Delay::const_from_millis::<3>());
        assert_eq!(*pair.level().as_inner(), 3);
        assert_eq!(pair.delay().as_inner().as_millis(), 3);
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)]
mod model_check_self_resolution {
    mod defaults {
        pub struct Count;
        impl Count {
            pub fn ok(_: &u8) -> bool {
                true
            }
            pub const MAX: usize = 30;
        }
        pub const MIN: u8 = 1;
    }

    mod other {
        pub struct Count;
        impl Count {
            pub const MAX: u8 = 30;
        }
    }

    trait Limit {
        fn ok(n: &u8) -> bool;
    }

    impl<T> Limit for T {
        fn ok(_: &u8) -> bool {
            true
        }
    }

    macro_rules! policy {
        ($ty:ty) => {
            <$ty>::ok
        };
    }

    macro_rules! with_other {
        () => {
            #[allow(unused_imports)]
            use super::other::Count;
        };
    }

    macro_rules! shadow_type {
        () => {
            #[allow(dead_code)]
            type Count = super::other::Count;
        };
    }

    #[verin::model(no_proptest)]
    #[verin::check(OutOfRange, "out of range", exec = |v: &u8| matches!(*v, Self::MIN..=Self::MAX))]
    #[derive(Debug, PartialEq, Eq)]
    struct MatchesModel {
        v: u8,
    }

    impl MatchesModel {
        const MIN: u8 = 1;
        const MAX: u8 = 10;
    }

    #[verin::model(no_proptest)]
    #[verin::check(TooBig, "too big", exec = policy!(Self))]
    #[derive(Debug, PartialEq, Eq)]
    struct PolicyModel {
        n: u8,
    }

    impl PolicyModel {
        fn ok(n: &u8) -> bool {
            *n < 10
        }
    }

    #[verin::model(no_proptest)]
    #[verin::check(TooBig, "too big", exec = |n: &u8| {
        #[allow(unused_imports)]
        use defaults::*;
        *n >= MIN && Self::ok(n)
    })]
    #[derive(Debug, PartialEq, Eq)]
    struct Count {
        n: u8,
    }

    impl Count {
        fn ok(n: &u8) -> bool {
            *n < 10
        }
    }

    mod macro_import_case {
        #[verin::model(no_proptest)]
        #[verin::check(TooBig, "too big", exec = |v: &u8| {
            with_other!();
            *v <= Self::MAX
        })]
        #[derive(Debug, PartialEq, Eq)]
        pub struct Count {
            v: u8,
        }

        impl Count {
            const MAX: u8 = 10;
        }
    }

    mod macro_type_case {
        #[verin::model(no_proptest)]
        #[verin::check(TooBig, "too big", exec = |v: &u8| {
            shadow_type!();
            *v <= Self::MAX
        })]
        #[derive(Debug, PartialEq, Eq)]
        pub struct Count {
            v: u8,
        }

        impl Count {
            const MAX: u8 = 10;
        }
    }

    mod field_glob_case {
        #[verin::model(no_proptest, no_serde, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        pub struct Count {
            buf: [u8; {
                #[allow(unused_imports)]
                use super::defaults::*;
                Self::MAX
            }],
        }

        impl Count {
            const MAX: usize = 2;
        }
    }

    #[test]
    fn model_checks_bind_self_to_model_across_macros_and_glob_imports() {
        assert!(MatchesModel::try_new(5).is_ok());
        assert!(MatchesModel::try_new(20).is_err());
        assert!(MatchesModel::try_new_all(20).is_err());

        assert!(PolicyModel::try_new(3).is_ok());
        assert!(PolicyModel::try_new(20).is_err());
        assert!(PolicyModel::try_new_all(20).is_err());

        assert!(Count::try_new(3).is_ok());
        assert!(Count::try_new(20).is_err());
        assert!(Count::try_new_all(20).is_err());

        assert!(macro_import_case::Count::try_new(3).is_ok());
        assert!(macro_import_case::Count::try_new(20).is_err());
        assert!(macro_import_case::Count::try_new_all(20).is_err());

        assert!(macro_type_case::Count::try_new(3).is_ok());
        assert!(macro_type_case::Count::try_new(20).is_err());
        assert!(macro_type_case::Count::try_new_all(20).is_err());

        let buf_model = field_glob_case::Count::new([1, 2]);
        assert_eq!(buf_model.buf().len(), 2);

        #[cfg(feature = "serde")]
        {
            assert!(serde_json::from_str::<MatchesModel>(r#"{"v":20}"#).is_err());
            assert!(serde_json::from_str::<PolicyModel>(r#"{"n":20}"#).is_err());
            assert!(serde_json::from_str::<Count>(r#"{"n":20}"#).is_err());
            assert!(serde_json::from_str::<macro_import_case::Count>(r#"{"v":20}"#).is_err());
            assert!(serde_json::from_str::<macro_type_case::Count>(r#"{"v":20}"#).is_err());
        }
    }
}
