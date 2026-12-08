use std::sync::Mutex;
use verin::{Predicate, Refined};

struct Any;
impl Predicate<Mutex<u8>> for Any {
    type Error = ();
    fn check(_: &Mutex<u8>) -> Result<(), ()> {
        Ok(())
    }
}

fn main() {
    let _ = Refined::<Mutex<u8>, Any>::try_new(Mutex::new(1));
}
