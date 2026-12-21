const ONE: usize = 1;

#[verin::domain(chars(ONE..=2), each_char('x'), each_char('y'))]
#[derive(Debug)]
struct Letters(String);

#[verin::domain(normalize(ascii_uppercase), each_char(ascii_lowercase), bytes(ONE..=2))]
#[derive(Debug)]
struct Code(String);

fn main() {}
