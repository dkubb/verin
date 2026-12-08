#[verin::model]
pub struct BadDates {
    #[verin(2030-01-01..=2025-01-01)]
    depart: u8,
}

fn main() {}
