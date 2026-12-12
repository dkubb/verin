use core::sync::atomic::AtomicU8;
use verin::{Predicate, Refined};

struct Any;
impl Predicate<AtomicU8> for Any {
    type Error = ();
    fn check(_: &AtomicU8) -> Result<(), ()> {
        Ok(())
    }
}

fn main() {
    let _ = Refined::<AtomicU8, Any>::try_new(AtomicU8::new(1));
}
