#[verin::domain(0.0..=9223372036854775808.0)]
struct Numerator(f64);

#[verin::domain(0.0000000000000000000001..=1.0)]
struct Denominator(f64);

#[verin::domain(0.0..=79228162514264337593543950336.0)]
struct Mantissa(rust_decimal::Decimal);

fn main() {}
