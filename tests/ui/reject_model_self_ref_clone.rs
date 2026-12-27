#[verin::model]
#[verin::check(Sum, "a + b <= 50", Self::sum_ok)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pair {
    #[verin(0..=40)]
    a: u8,
    #[verin(0..=40)]
    b: u8,
}

impl Pair {
    const fn sum_ok(&self) -> bool {
        (self.a as u16) + (self.b as u16) <= 50
    }
}

fn main() {
    let _ = Pair::try_new(10, 20);
}
