#![forbid(unsafe_code)]

type Real = f64;

#[verin::domain(0.0..=1.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ratio(Real);

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<Ratio>();
}
