#[verin::domain(chars(1..=4), error_copy, error_copy)]
#[derive(Debug, Clone)]
pub struct DuplicateErrorCopy(String);

fn main() {}
