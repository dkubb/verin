#![forbid(unsafe_code)]

fn key_str(s: &String) -> &str {
    s.as_str()
}

#[verin::domain(len(1..=4), distinct_by(key_str))]
#[derive(Debug, PartialEq, Eq)]
struct Names(Vec<String>);

#[derive(Debug, PartialEq, Eq, verin::Value)]
struct Wrapped(Names);

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct WrappedModel {
    w: Wrapped,
}

fn main() {
    let _ = core::any::type_name::<WrappedModel>();
}
