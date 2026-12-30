//! Versioned UUIDs decoded through Serde's content buffer (untagged, tagged,
//! and flattened containers) compared against direct binary and JSON reads.
#![cfg(all(feature = "serde", feature = "uuid"))]

use serde::de::value::{BytesDeserializer, Error, MapDeserializer, SeqDeserializer};
use serde::de::{DeserializeOwned, IntoDeserializer, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt::Display;
use uuid::Uuid;
use verin::{Refined, UuidVersion};

#[verin::domain(uuid_v4, no_proptest)]
#[derive(Debug, Clone, Copy)]
struct Id(Uuid);

type RefinedId = Refined<Uuid, UuidVersion<4>>;

/// Self-describing wire value that can carry raw bytes (like `MessagePack`).
#[derive(Clone)]
enum Wire {
    Bytes(Vec<u8>),
    Text(String),
    Number(u32),
    Seq(Vec<Wire>),
    Map(Vec<(&'static str, Wire)>),
}

impl Wire {
    fn bytes(uuid: Uuid) -> Self {
        Self::Bytes(uuid.as_bytes().to_vec())
    }

    fn text(uuid: Uuid) -> Self {
        Self::Text(uuid.to_string())
    }

    fn json(&self) -> String {
        let list = |items: Vec<String>| items.join(",");
        match self {
            Self::Bytes(bytes) => format!("{bytes:?}"),
            Self::Text(text) => format!("{text:?}"),
            Self::Number(number) => number.to_string(),
            Self::Seq(items) => format!("[{}]", list(items.iter().map(Self::json).collect())),
            Self::Map(fields) => format!(
                "{{{}}}",
                list(
                    fields.iter().map(|(key, value)| format!("{key:?}:{}", value.json())).collect()
                )
            ),
        }
    }
}

#[derive(Clone)]
struct Reader {
    wire: Wire,
    human_readable: bool,
}

impl<'de> Deserializer<'de> for Reader {
    type Error = Error;

    fn is_human_readable(&self) -> bool {
        self.human_readable
    }

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let human_readable = self.human_readable;
        let nest = |wire| Self { wire, human_readable };
        match self.wire {
            Wire::Bytes(bytes) => visitor.visit_bytes(&bytes),
            Wire::Text(text) => visitor.visit_string(text),
            Wire::Number(number) => visitor.visit_u32(number),
            Wire::Seq(items) => {
                visitor.visit_seq(SeqDeserializer::new(items.into_iter().map(nest)))
            }
            Wire::Map(fields) => visitor.visit_map(MapDeserializer::new(
                fields.into_iter().map(|(key, value)| (key, nest(value))),
            )),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        match self.wire {
            Wire::Text(text) => {
                visitor.visit_enum(IntoDeserializer::<Error>::into_deserializer(text))
            }
            _ => self.deserialize_any(visitor),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

impl IntoDeserializer<'_, Error> for Reader {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

fn read<T: DeserializeOwned>(wire: &Wire, human_readable: bool) -> Result<T, Error> {
    T::deserialize(Reader { wire: wire.clone(), human_readable })
}

#[derive(Deserialize)]
struct Row<T> {
    id: T,
}

#[derive(Deserialize)]
struct Invoice<I, N> {
    id: I,
    units: N,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Only<T> {
    Only(T),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Choice<A, B> {
    Current(A),
    Other(B),
}

#[derive(Deserialize)]
#[serde(tag = "kind")]
enum Tagged<T> {
    Row { id: T },
    Count { count: u8 },
}

#[derive(Deserialize)]
#[serde(tag = "kind", content = "payload")]
enum Envelope<T> {
    Row(T),
    Count(u8),
}

#[derive(Deserialize)]
struct Flat<T> {
    row: u8,
    #[serde(flatten)]
    record: Row<T>,
}

#[verin::model(no_proptest)]
struct Model {
    #[verin(1..=2)]
    row: u8,
    id: Id,
}

trait Seen {
    fn seen(&self) -> (&'static str, String);
}

impl Seen for Uuid {
    fn seen(&self) -> (&'static str, String) {
        ("Uuid", self.to_string())
    }
}

impl Seen for Id {
    fn seen(&self) -> (&'static str, String) {
        ("Id", self.as_inner().to_string())
    }
}

impl Seen for RefinedId {
    fn seen(&self) -> (&'static str, String) {
        ("Refined", self.as_inner().to_string())
    }
}

impl<T: Seen> Seen for Row<T> {
    fn seen(&self) -> (&'static str, String) {
        self.id.seen()
    }
}

impl<I: Seen, N: Display> Seen for Invoice<I, N> {
    fn seen(&self) -> (&'static str, String) {
        let (reader, id) = self.id.seen();
        (reader, format!("{id} {}", self.units))
    }
}

impl<T: Seen> Seen for Only<T> {
    fn seen(&self) -> (&'static str, String) {
        let Self::Only(value) = self;
        ("Only", value.seen().1)
    }
}

impl<A: Seen, B: Seen> Seen for Choice<A, B> {
    fn seen(&self) -> (&'static str, String) {
        match self {
            Self::Current(value) => ("Current", value.seen().1),
            Self::Other(value) => ("Other", value.seen().1),
        }
    }
}

impl<T: Seen> Seen for Tagged<T> {
    fn seen(&self) -> (&'static str, String) {
        match self {
            Self::Row { id } => ("Row", id.seen().1),
            Self::Count { count } => ("Count", count.to_string()),
        }
    }
}

impl<T: Seen> Seen for Envelope<T> {
    fn seen(&self) -> (&'static str, String) {
        match self {
            Self::Row(id) => ("Row", id.seen().1),
            Self::Count(count) => ("Count", count.to_string()),
        }
    }
}

impl<T: Seen> Seen for Flat<T> {
    fn seen(&self) -> (&'static str, String) {
        ("Flat", format!("{} {}", self.row, self.record.id.seen().1))
    }
}

impl Seen for Model {
    fn seen(&self) -> (&'static str, String) {
        ("Model", format!("{} {}", self.row, self.id.as_inner()))
    }
}

fn row(id: Wire) -> Wire {
    Wire::Map(vec![("id", id)])
}

fn flat(id: Wire) -> Wire {
    Wire::Map(vec![("row", Wire::Number(1)), ("id", id)])
}

fn tagged(id: Wire) -> Wire {
    Wire::Map(vec![("kind", Wire::Text("Row".to_owned())), ("id", id)])
}

fn tag_first(payload: Wire) -> Wire {
    Wire::Map(vec![("kind", Wire::Text("Row".to_owned())), ("payload", payload)])
}

fn payload_first(payload: Wire) -> Wire {
    Wire::Map(vec![("payload", payload), ("kind", Wire::Text("Row".to_owned()))])
}

fn attempts<T: DeserializeOwned + Seen>(
    shape: impl Fn(Wire) -> Wire,
    uuid: Uuid,
) -> [(&'static str, Option<(&'static str, String)>); 4] {
    let (bytes, text) = (shape(Wire::bytes(uuid)), shape(Wire::text(uuid)));
    let seen = |value: T| value.seen();
    [
        ("binary bytes", read(&bytes, false).ok().map(seen)),
        ("human-readable bytes", read(&bytes, true).ok().map(seen)),
        ("human-readable text", read(&text, true).ok().map(seen)),
        ("JSON", serde_json::from_str(&text.json()).ok().map(seen)),
    ]
}

fn check<T: DeserializeOwned + Seen>(
    shape: impl Fn(Wire) -> Wire,
    uuid: Uuid,
    variant: &str,
    payload: &str,
) {
    for (route, seen) in attempts::<T>(shape, uuid) {
        let (found, held) = seen.unwrap_or(("rejected", String::new()));
        assert_eq!(found, variant, "variant: {route}");
        assert_eq!(held, payload, "payload: {route}");
    }
}

fn refuse<T: DeserializeOwned + Seen>(shape: impl Fn(Wire) -> Wire, uuid: Uuid) {
    for (route, seen) in attempts::<T>(shape, uuid) {
        assert_eq!(seen, None, "{route}");
    }
}

fn containers(uuid: Uuid) {
    let id = uuid.to_string();
    check::<Row<Id>>(row, uuid, "Id", &id);
    check::<Only<Row<Id>>>(row, uuid, "Only", &id);
    check::<Only<Row<RefinedId>>>(row, uuid, "Only", &id);
    check::<Choice<Row<Id>, Row<Uuid>>>(row, uuid, "Current", &id);
    check::<Choice<Row<Uuid>, Row<Id>>>(row, uuid, "Current", &id);
    check::<Tagged<Id>>(tagged, uuid, "Row", &id);
    check::<Tagged<RefinedId>>(tagged, uuid, "Row", &id);
    check::<Flat<Id>>(flat, uuid, "Flat", &format!("1 {id}"));
    check::<Model>(flat, uuid, "Model", &format!("1 {id}"));
    check::<Only<Model>>(flat, uuid, "Only", &format!("1 {id}"));
}

fn adjacent(uuid: Uuid) {
    let id = uuid.to_string();
    check::<Envelope<Id>>(tag_first, uuid, "Row", &id);
    check::<Envelope<Id>>(payload_first, uuid, "Row", &id);
    check::<Envelope<Uuid>>(payload_first, uuid, "Row", &id);
}

fn counts(count: u8) {
    let (kind, number) = (Wire::Text("Count".to_owned()), Wire::Number(count.into()));
    let wire = Wire::Map(vec![("kind", kind.clone()), ("count", number.clone())]);
    let tagged = read::<Tagged<Id>>(&wire, false).unwrap().seen();
    assert_eq!(tagged.0, "Count");
    assert_eq!(tagged.1, count.to_string());
    for fields in [
        vec![("kind", kind.clone()), ("payload", number.clone())],
        vec![("payload", number), ("kind", kind)],
    ] {
        let envelope = read::<Envelope<Id>>(&Wire::Map(fields), false).unwrap().seen();
        assert_eq!(envelope.0, "Count");
        assert_eq!(envelope.1, count.to_string());
    }
}

fn invoice(uuid: Uuid, units: u32) {
    type Rounding = Choice<Invoice<Id, u32>, Invoice<Uuid, f32>>;
    let shape = |id| Wire::Map(vec![("id", id), ("units", Wire::Number(units))]);
    for (route, seen) in attempts::<Rounding>(shape, uuid) {
        let (variant, payload) = seen.unwrap_or_default();
        let (id, quantity) = payload.split_once(' ').unwrap_or_default();
        assert_eq!(quantity, units.to_string(), "quantity: {route}");
        assert_eq!(id, uuid.to_string(), "id: {route}");
        assert_eq!(variant, "Current", "variant: {route}");
    }
}

fn wrong_version(uuid: Uuid) {
    let id = uuid.to_string();
    check::<Choice<Row<Id>, Row<Uuid>>>(row, uuid, "Other", &id);
    check::<Choice<Row<RefinedId>, Row<Uuid>>>(row, uuid, "Other", &id);
    refuse::<Row<Id>>(row, uuid);
    refuse::<Only<Row<RefinedId>>>(row, uuid);
    refuse::<Tagged<Id>>(tagged, uuid);
    refuse::<Flat<Id>>(flat, uuid);
    refuse::<Only<Model>>(flat, uuid);
    refuse::<Envelope<Id>>(tag_first, uuid);
    refuse::<Envelope<Id>>(payload_first, uuid);
}

fn accepts<T: DeserializeOwned>(wire: &Wire) -> [bool; 5] {
    [
        read::<T>(wire, false).is_ok(),
        read::<Only<T>>(wire, false).is_ok(),
        read::<T>(wire, true).is_ok(),
        read::<Only<T>>(wire, true).is_ok(),
        serde_json::from_str::<T>(&wire.json()).is_ok(),
    ]
}

fn encodings(uuid: Uuid, len: usize) {
    let sized = |len| Wire::Bytes(uuid.as_bytes().iter().copied().cycle().take(len).collect());
    let integers = uuid.as_bytes().iter().map(|byte| Wire::Number((*byte).into())).collect();
    let bytes = [true, true, true, true, false];
    let never = [false; 5];
    for (name, wire, expected) in [
        ("16 bytes", sized(16), bytes),
        ("hyphenated text", Wire::text(uuid), [false, true, true, true, true]),
        ("simple text", Wire::Text(uuid.simple().to_string()), never),
        ("braced text", Wire::Text(uuid.braced().to_string()), never),
        ("long text", Wire::Text(format!("{uuid}0")), never),
        ("16 integers", Wire::Seq(integers), never),
        ("15 bytes", sized(15), never),
        ("17 bytes", sized(17), never),
        ("drawn length", sized(len), if len == 16 { bytes } else { never }),
    ] {
        assert_eq!(accepts::<Id>(&wire), expected, "{name}, length {len}");
        assert_eq!(accepts::<RefinedId>(&wire), expected, "{name}, length {len}");
    }
}

mod tests {
    mod deserialize {
        use super::super::*;

        const ID: Uuid = Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_00ab);

        #[test]
        fn buffered_bytes_select_current_variant() {
            let fields = [("id", BytesDeserializer::<Error>::new(ID.as_bytes()))];
            let read =
                Choice::<Row<Id>, Row<Uuid>>::deserialize(MapDeserializer::new(fields.into_iter()))
                    .unwrap();
            let (variant, payload) = read.seen();
            assert_eq!(variant, "Current");
            assert_eq!(payload, "00000000-0000-4000-8000-0000000000ab");
        }

        #[test]
        fn containers_keep_variant_and_payload() {
            containers(ID);
        }

        #[test]
        fn adjacent_tag_in_either_order() {
            adjacent(ID);
        }

        #[test]
        fn variants_without_uuid() {
            counts(9);
        }

        #[test]
        fn rounding_boundary_keeps_last_unit() {
            invoice(ID, 16_777_217);
        }

        #[test]
        fn exact_numbers_stay_in_current_variant() {
            for units in [0, 16_777_216, 16_777_218] {
                invoice(ID, units);
            }
        }

        #[test]
        fn wrong_version_or_variant_falls_through() {
            wrong_version(Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_0001));
            wrong_version(Uuid::from_u128(0x0000_0000_0000_4000_c000_0000_0000_0001));
            wrong_version(Uuid::nil());
            wrong_version(Uuid::max());
        }

        #[test]
        fn accepted_encodings() {
            encodings(ID, 0);
        }
    }
}

#[cfg(feature = "proptest")]
mod proptests {
    mod deserialize {
        use super::super::*;
        use proptest::prelude::any;
        use proptest::strategy::Strategy;
        use proptest::test_runner::{Config, TestRunner};

        fn run<S: Strategy>(strategy: &S, check: impl Fn(S::Value)) {
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(strategy, |value| {
                check(value);
                Ok(())
            })
            .unwrap();
        }

        fn v4(mut bytes: [u8; 16]) -> Uuid {
            bytes[6] = 0x40 | (bytes[6] & 0x0f);
            bytes[8] = 0x80 | (bytes[8] & 0x3f);
            Uuid::from_bytes(bytes)
        }

        #[test]
        fn valid_ids_keep_variant_and_payload() {
            run(&(any::<[u8; 16]>(), any::<u8>()), |(bytes, count)| {
                let uuid = v4(bytes);
                containers(uuid);
                adjacent(uuid);
                counts(count);
            });
        }

        #[test]
        fn numbers_keep_every_unit() {
            run(&(any::<[u8; 16]>(), any::<u32>()), |(bytes, units)| invoice(v4(bytes), units));
        }

        #[test]
        fn wrong_version_or_variant_falls_through() {
            run(&(any::<[u8; 16]>(), 1_u8..16, 1_u8..4), |(bytes, version, variant)| {
                let right = *v4(bytes).as_bytes();
                let mut wrong = right;
                wrong[6] ^= version << 4;
                wrong_version(Uuid::from_bytes(wrong));
                let mut wrong = right;
                wrong[8] ^= variant << 6;
                wrong_version(Uuid::from_bytes(wrong));
            });
        }

        #[test]
        fn accepted_encodings() {
            run(&(any::<[u8; 16]>(), 0_usize..40), |(bytes, len)| encodings(v4(bytes), len));
        }
    }
}
