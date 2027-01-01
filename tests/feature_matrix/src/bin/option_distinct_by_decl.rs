#![forbid(unsafe_code)]

fn key_str(s: &String) -> &str {
    s.as_str()
}

#[verin::domain(len(1..=4), distinct_by(key_str))]
#[derive(Debug, PartialEq, Eq)]
struct Names(Vec<String>);

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct OptionNamesModel {
    names: Option<Names>,
}

fn main() {
    let _ = core::any::type_name::<OptionNamesModel>();
}
