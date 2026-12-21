const ZERO: usize = 0;
const ONE: usize = 1;

#[verin::domain(chars(ZERO..=2), each_char('x'), each_char('y'))]
#[derive(Debug)]
struct Letters(String);

#[verin::domain(normalize(ascii_uppercase), each_char(ascii_lowercase), bytes(ZERO..=2))]
#[derive(Debug)]
struct Code(String);

#[verin::domain(normalize(ascii_uppercase), each_char(ascii_uppercase), bytes(ONE..=2))]
#[derive(Debug)]
struct Upper(String);

fn main() {
    assert!(Letters::try_new(String::new()).is_ok());
    assert!(Code::try_new(String::new()).is_ok());
    assert_eq!(Upper::try_new("a".into()).unwrap().into_inner(), "A");
}
