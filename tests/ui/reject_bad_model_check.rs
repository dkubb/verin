#[verin::model]
#[verin::check(MissingMessageAndPredicate)]
pub struct BadCheck {
    #[verin(1..=10)]
    x: u8,
}

fn main() {}
