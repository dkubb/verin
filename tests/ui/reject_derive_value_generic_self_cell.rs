use core::cell::Cell;

trait Store {
    type Field;
}

#[derive(verin::Value)]
struct X<T = u8>
where
    X<T>: Store,
{
    tag: T,
    data: <Self as Store>::Field,
}

impl Store for X<u8> {
    type Field = u8;
}

impl Store for X<u16> {
    type Field = Cell<u8>;
}

fn main() {
    let _ = X::<u16> { tag: 1, data: Cell::new(0) };
}
