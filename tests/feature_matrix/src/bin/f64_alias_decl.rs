#![forbid(unsafe_code)]

type Real = f64;

#[verin::domain(0.0..=1.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ratio(Real);

fn main() {
    let _ = Ratio::try_new(0.5);
}
