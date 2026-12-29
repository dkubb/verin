#[verin::domain(1u8..=2.0)]
struct IntSuffixLow(f64);

#[verin::domain(-1u8..=2.0)]
struct NegIntSuffixLow(f64);

#[verin::domain(1.0..=5usize)]
struct IntSuffixHigh(f64);

fn main() {}
