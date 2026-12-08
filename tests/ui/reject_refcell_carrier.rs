use core::cell::RefCell;
use verin::{Predicate, Refined};

struct Any;
impl Predicate<RefCell<u8>> for Any {
    type Error = ();
    fn check(_: &RefCell<u8>) -> Result<(), ()> {
        Ok(())
    }
}

fn main() {
    let _ = Refined::<RefCell<u8>, Any>::try_new(RefCell::new(1));
}
