#[verin::model]
#[verin::check(NonZeroLo, "lo > 0", exec = Self::valid)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct NamedValue {
    #[verin(0..=100)]
    lo: u16,
    #[verin(chars(1..=3))]
    name: String,
}

impl NamedValue {
    fn valid(lo: &u16, _name: &String) -> bool {
        *lo > 0
    }
}

fn main() {
    let _ = NamedValue::try_new(1, String::from("ok"));
}
