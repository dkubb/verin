#[verin::domain(1..=8)]
#[derive(Debug, Clone, Copy)]
pub struct WideA(u8);

#[verin::domain(1..=7)]
#[derive(Debug, Clone, Copy)]
pub struct WideB(u8);

#[verin::domain(1..=4, widens_to(WideA, WideB))]
#[derive(Debug, Clone, Copy)]
pub struct Amount(u8);

struct Other;

impl From<Amount> for Other {
    fn from(_: Amount) -> Self {
        Self
    }
}

fn main() {
    let _: Other = Amount::const_new::<2>().widen();
}
