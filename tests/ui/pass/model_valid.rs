#[verin::model]
#[verin::check(BadOrder, "b must be >= a", exec = Self::ordered)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    #[verin(1..=10)]
    a: u8,
    #[verin(1..=10)]
    b: u8,
}

impl Pair {
    fn ordered(a: &u8, b: &u8) -> bool {
        b >= a
    }
}

fn main() {
    let p = Pair::try_new(2, 5).unwrap();
    assert_eq!((*p.a(), *p.b()), (2, 5));
}
