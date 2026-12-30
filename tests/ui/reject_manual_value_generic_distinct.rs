//! Generic `distinct` `Vec` domains must pair `ValueSeal` bounds with `Value`
//! so a non-`WireInjective` element satisfies neither `ValueSeal` nor a
//! hand-written `impl verin::Value`.

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
struct Lossy(u8);

#[verin::domain(len(0..=3), distinct, no_proptest, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenDistinct<T>(Vec<T>);

impl verin::Value for GenDistinct<Lossy> {}

fn assert_value_seal<T: verin::__private::ValueSeal>() {}

fn main() {
    assert_value_seal::<GenDistinct<Lossy>>();
}
