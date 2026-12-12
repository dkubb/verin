#[verin::domain(each_char(printable_line))]
#[derive(Debug, Clone)]
pub struct BadLine(String);

fn main() {}
