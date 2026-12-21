#[verin::model]
pub struct BadMonth {
    #[verin(2025-13-01..=2030-12-31)]
    arrival: u8,
}

#[verin::model]
pub struct BadDay {
    #[verin(2025-01-01..=2025-02-29)]
    arrival: u8,
}

fn main() {}
