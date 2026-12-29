const TWO: usize = 2;
const FOUR: usize = 4;

#[verin::domain(chars(2..=3), bytes(1..=4))]
#[derive(Debug, Clone)]
pub struct StackedCharsBytes(String);

#[verin::domain(chars(1..=3), chars(2..=5))]
#[derive(Debug, Clone)]
pub struct OverlappingChars(String);

#[verin::domain(bytes(2 | 4), bytes(4 | 6))]
#[derive(Debug, Clone)]
pub struct OverlappingBytesEither(String);

#[verin::domain(each_char('é'), chars(1), bytes(2))]
#[derive(Debug, Clone)]
pub struct TwoByteLiteralSatisfiable(String);

#[verin::domain(each_char('é'), chars(1..=2), bytes(3 | 4))]
#[derive(Debug, Clone)]
pub struct TwoByteLiteralDiscreteSatisfiable(String);

#[verin::domain(each_char('a' | '猫'), chars(1..=2), bytes(2))]
#[derive(Debug, Clone)]
pub struct OneOrThreeByteLiteralSatisfiable(String);

#[verin::domain(normalize(trim), each_char(' '), chars(0..=2))]
#[derive(Debug, Clone)]
pub struct TrimWhitespaceAllowsEmpty(String);

#[verin::domain(normal_relative_path, each_char('.'), chars(3))]
#[derive(Debug, Clone)]
pub struct PathThreeDotsSatisfiable(String);

#[verin::domain(chars(1..=TWO), bytes(2..=FOUR))]
#[derive(Debug, Clone)]
pub struct NamedConstSatisfiable(String);

fn main() {
    let _ = StackedCharsBytes::try_new("ab".into()).unwrap();
    let _ = OverlappingChars::try_new("ab".into()).unwrap();
    let _ = OverlappingBytesEither::try_new("abcd".into()).unwrap();
    let _ = TwoByteLiteralSatisfiable::try_new("é".into()).unwrap();
    let _ = TwoByteLiteralDiscreteSatisfiable::try_new("éé".into()).unwrap();
    let _ = OneOrThreeByteLiteralSatisfiable::try_new("aa".into()).unwrap();
    let _ = TrimWhitespaceAllowsEmpty::try_new("  ".into()).unwrap();
    let _ = PathThreeDotsSatisfiable::try_new("...".into()).unwrap();
    let _ = NamedConstSatisfiable::try_new("ab".into()).unwrap();
}
