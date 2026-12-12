use core::fmt::{self, Debug, Formatter};
use core::marker::PhantomData;
use verin::{ClosedSet, ClosedSetError, TotalMap, Value};

struct Key<F>(bool, PhantomData<fn() -> F>);

impl<F> Copy for Key<F> {}
impl<F> Clone for Key<F> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<F> PartialEq for Key<F> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<F> Eq for Key<F> {}
impl<F> Debug for Key<F> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0 { "b" } else { "a" })
    }
}
impl<F: 'static> Value for Key<F> {}

impl<F: 'static> ClosedSet for Key<F> {
    const COUNT: usize = 2;

    fn members() -> &'static [Self] {
        if core::any::TypeId::of::<F>() == core::any::TypeId::of::<fn(&str)>() {
            &[Self(false, PhantomData), Self(true, PhantomData)]
        } else {
            &[Self(true, PhantomData), Self(false, PhantomData)]
        }
    }

    fn index(self) -> usize {
        let flip = core::any::TypeId::of::<F>() != core::any::TypeId::of::<fn(&str)>();
        usize::from(self.0 ^ flip)
    }

    fn as_str(self) -> &'static str {
        if self.0 { "b" } else { "a" }
    }

    fn parse(raw: &str) -> Result<Self, ClosedSetError<Self>> {
        match raw {
            "a" => Ok(Self(false, PhantomData)),
            "b" => Ok(Self(true, PhantomData)),
            other => Err(ClosedSetError::new(other)),
        }
    }
}

fn coerce(map: TotalMap<Key<fn(&str)>, &'static str>) -> TotalMap<Key<fn(&'static str)>, &'static str> {
    map
}

fn main() {
    let map = TotalMap::<Key<fn(&str)>, &'static str>::from_fn(|k| k.as_str());
    let _bad = coerce(map);
}
