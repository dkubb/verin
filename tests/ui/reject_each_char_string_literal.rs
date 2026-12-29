#[verin::domain(chars(1), each_char("-" ascii_digit))]
#[derive(Debug)]
struct StringThenClass(String);

#[verin::domain(chars(1), each_char("-"))]
#[derive(Debug)]
struct StringOnly(String);

#[verin::domain(chars(1), each_char(7 ascii_digit))]
#[derive(Debug)]
struct IntThenClass(String);

fn main() {}
