//! Compile-fail UI test: `Option<T>` over derived `#[derive(verin::Value)]`
//! unit structs, single-field tuple structs wrapping nullable payloads (with
//! or without `#[serde(transparent)]`), and recursive nullable newtypes must
//! be rejected at compile time.

#[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
pub struct Unit;

#[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
pub struct UnitNewtype(());

#[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
pub struct OptionNewtype(Option<u8>);

#[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TransparentOption(Option<u8>);

#[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
pub struct RecursiveNullNewtype(Option<Box<Self>>);

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, PartialEq)]
pub struct Collapsing {
    unit: Option<Unit>,
    unit_newtype: Option<UnitNewtype>,
    option_newtype: Option<OptionNewtype>,
    transparent: Option<TransparentOption>,
    recursive: RecursiveNullNewtype,
}

fn main() {}
