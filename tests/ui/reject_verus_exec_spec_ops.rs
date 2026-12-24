//! Rejects Verus `matches`, `&&&`, and `|||` operators in exec code inside `verin::verus!`.

verin::verus! {
    pub fn bad_matches(o: Option<u8>) -> u8 {
        if o matches Some(v) { v } else { 0 }
    }
}

verin::verus! {
    pub fn bad_bigand(a: bool) -> bool {
        &&& a &&& true
    }
}

verin::verus! {
    pub fn bad_bigor(a: bool) -> bool {
        ||| a ||| false
    }
}

fn main() {}
