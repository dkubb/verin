#![no_main]

use std::collections::BTreeMap;

use libfuzzer_sys::fuzz_target;
use verin::{And, AsciiAlphanumeric, EachChar, LenBytes, LenItems, Refined, StrRule};

type BoundedCode = Refined<String, StrRule<And<LenBytes<1, 32>, EachChar<AsciiAlphanumeric>>>>;
type BoundedList = Refined<Vec<u8>, LenItems<1, 16>>;

#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FuzzUuidV7(uuid::Uuid);

#[verin::domain(len_entries(1..=8))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzMap(BTreeMap<String, u16>);

#[verin::domain(
    normalize(trim_ascii, ascii_uppercase),
    bytes(1..=16),
    each_char(ascii_uppercase | ascii_digit)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzNormCode(String);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzOrder {
    #[verin(1..=100)]
    qty: u16,
    #[verin(bytes(1..=16))]
    sku: String,
}

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = core::str::from_utf8(data) {
        if let Ok(code) = serde_json::from_str::<BoundedCode>(s) {
            assert!(!code.as_inner().is_empty() && code.as_inner().len() <= 32);
            assert!(code.as_inner().bytes().all(|b| b.is_ascii_alphanumeric()));
            let reencoded = serde_json::to_string(&code).expect("roundtrip serialize");
            let decoded: BoundedCode = serde_json::from_str(&reencoded).expect("roundtrip parse");
            assert_eq!(code, decoded);
        }
        if let Ok(list) = serde_json::from_str::<BoundedList>(s) {
            assert!(!list.as_inner().is_empty() && list.as_inner().len() <= 16);
        }
        if let Ok(id) = serde_json::from_str::<FuzzUuidV7>(s) {
            assert_eq!(id.as_inner().get_variant(), uuid::Variant::RFC4122);
            assert_eq!(id.as_inner().get_version_num(), 7);
            let reencoded = serde_json::to_string(&id).expect("roundtrip uuid serialize");
            let decoded: FuzzUuidV7 =
                serde_json::from_str(&reencoded).expect("roundtrip uuid parse");
            assert_eq!(id, decoded);
        }
        if let Ok(map) = serde_json::from_str::<FuzzMap>(s) {
            assert!(!map.as_inner().is_empty() && map.as_inner().len() <= 8);
            let reencoded = serde_json::to_string(&map).expect("roundtrip map serialize");
            let decoded: FuzzMap = serde_json::from_str(&reencoded).expect("roundtrip map parse");
            assert_eq!(map, decoded);
        }
        if let Ok(norm) = serde_json::from_str::<FuzzNormCode>(s) {
            let inner = norm.as_ref();
            assert!(!inner.is_empty() && inner.len() <= 16);
            assert!(inner.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()));
            let reencoded = serde_json::to_string(&norm).expect("roundtrip norm serialize");
            let decoded: FuzzNormCode =
                serde_json::from_str(&reencoded).expect("roundtrip norm parse");
            assert_eq!(norm, decoded);
        }
        if let Ok(order) = serde_json::from_str::<FuzzOrder>(s) {
            assert!((1..=100).contains(order.qty()));
            assert!(!order.sku().is_empty() && order.sku().len() <= 16);
            let reencoded = serde_json::to_string(&order).expect("roundtrip model serialize");
            let decoded: FuzzOrder =
                serde_json::from_str(&reencoded).expect("roundtrip model parse");
            assert_eq!(order, decoded);
        }
    }
});
