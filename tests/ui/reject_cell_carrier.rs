use core::cell::Cell;
use verin::{Predicate, Refined};

struct Any;
impl Predicate<Cell<u8>> for Any {
    type Error = ();
    fn check(_: &Cell<u8>) -> Result<(), ()> {
        Ok(())
    }
}

fn main() {
    let _ = Refined::<Cell<u8>, Any>::try_new(Cell::new(1));
}
