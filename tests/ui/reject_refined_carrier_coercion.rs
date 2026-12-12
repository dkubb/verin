use core::any::TypeId;
use core::marker::PhantomData;
use verin::{Predicate, Refined, Value};

#[derive(Clone, Copy)]
struct Tag<F>(PhantomData<fn() -> F>);

impl<F: 'static> Value for Tag<F> {}

struct OnlyForAll;
impl<F: 'static> Predicate<Tag<F>> for OnlyForAll {
    type Error = ();
    fn check(_: &Tag<F>) -> Result<(), ()> {
        if TypeId::of::<F>() == TypeId::of::<fn(&str)>() { Ok(()) } else { Err(()) }
    }
}

fn coerce(v: Refined<Tag<fn(&str)>, OnlyForAll>) -> Refined<Tag<fn(&'static str)>, OnlyForAll> {
    v
}

fn main() {
    let ok = Refined::<Tag<fn(&str)>, OnlyForAll>::try_new(Tag(PhantomData)).unwrap();
    let _bad = coerce(ok);
}
