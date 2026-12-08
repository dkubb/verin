#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy)]
pub struct DiscountRate(u8);

const BAD: DiscountRate = DiscountRate::const_new::<101>();

fn main() {
    let _ = BAD;
}
