//! Rejects deprecated `ghost` and `tracked` field modifiers on exec structs and enums inside `verin::verus!`.

verin::verus! {
    pub struct ShiftedTuple(pub ghost u8, pub u8);
}

verin::verus! {
    pub struct NamedTracked {
        pub x: u8,
        pub tracked g: (),
    }
}

fn main() {}
