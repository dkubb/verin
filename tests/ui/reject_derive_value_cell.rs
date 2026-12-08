use core::cell::Cell;

#[derive(verin::Value)]
struct MutableStruct {
    cell: Cell<u8>,
}

fn main() {
    let _ = MutableStruct { cell: Cell::new(1) };
}
