#[verin::domain(each_char('é'), each_char('猫'), chars(0..=2))]
#[derive(Debug)]
struct DisjointNonAsciiAllowsEmpty(String);

fn main() {
    let empty = DisjointNonAsciiAllowsEmpty::try_new(String::new()).expect("empty string is valid");
    assert_eq!(empty.as_str(), "");
}
