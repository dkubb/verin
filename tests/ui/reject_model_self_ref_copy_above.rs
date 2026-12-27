#[derive(Debug, Copy, PartialEq, Eq)]
#[verin::model]
#[verin::check(Sum, "a + b <= 50", Self::sum_ok)]
struct PairAbove {
    #[verin(0..=40)]
    a: u8,
    #[verin(0..=40)]
    b: u8,
}

impl Clone for PairAbove {
    fn clone(&self) -> Self {
        *self
    }
}

impl PairAbove {
    const fn sum_ok(&self) -> bool {
        (self.a as u16) + (self.b as u16) <= 50
    }
}

fn main() {
    let _ = PairAbove::try_new(10, 20);
}
