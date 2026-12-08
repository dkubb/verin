#![no_main]

use libfuzzer_sys::fuzz_target;
use verin::{And, AsciiAlphanumeric, EachChar, LenBytes, LenItems, Refined, StrRule};

type BoundedCode = Refined<String, StrRule<And<LenBytes<1, 32>, EachChar<AsciiAlphanumeric>>>>;
type BoundedList = Refined<Vec<u8>, LenItems<1, 16>>;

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
    }
});
