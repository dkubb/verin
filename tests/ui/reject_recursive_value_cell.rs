use core::cell::Cell;

trait Family {
    type Key;
}
impl Family for u8 {
    type Key = Cell<u8>;
}

#[derive(verin::Value)]
struct Keys<F: Family>(Option<Box<(F::Key, Self)>>);

#[derive(verin::Value)]
struct PhantomData<T>(T);

#[derive(verin::Value)]
struct Chain<T>(Option<Box<(PhantomData<T>, Self)>>);

#[derive(verin::Value)]
struct Split<T>(T, Vec<self::Split<T>>);

fn main() {
    fn needs_value<T: verin::Value>() {}
    needs_value::<Keys<u8>>();
    needs_value::<Chain<Cell<u8>>>();
    needs_value::<Split<Cell<u8>>>();
}
