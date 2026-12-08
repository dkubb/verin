use verin::{And, Normalize, Predicate, Refined};

struct Positive;
impl Predicate<i32> for Positive {
    type Error = ();
    fn check(v: &i32) -> Result<(), ()> {
        if *v > 0 { Ok(()) } else { Err(()) }
    }
}

struct Abs;
impl Normalize<i32> for Abs {
    fn normalize(v: i32) -> i32 {
        v.saturating_abs()
    }
}

fn main() {
    // Placing a `Normalize` type inside pure `And<...>` must fail to compile.
    let _ = Refined::<i32, And<Positive, Abs>>::try_new(-1);
}
