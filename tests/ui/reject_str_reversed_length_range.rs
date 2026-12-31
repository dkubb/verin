//! Compile-fail UI test: reversed literal `chars` and `bytes` ranges must fail
//! at the attribute macro rather than in `verin-core` const evaluation.

#[verin::domain(chars(5..=1))]
#[derive(Debug)]
pub struct ReversedChars(String);

#[verin::domain(bytes(5..=1))]
#[derive(Debug)]
pub struct ReversedBytes(String);

fn main() {}
