#[verin::domain(normalize(trim), normalize(ascii_lowercase), chars(1..=4))]
#[derive(Debug, Clone)]
pub struct DuplicateNormalize(String);

fn main() {}
