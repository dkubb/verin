const THREE: usize = 3;
const FOUR: usize = 4;
const FIVE: usize = 5;

#[verin::domain(chars(1..=3), chars(4..=5))]
#[derive(Debug, Clone)]
pub struct DisjointChars(String);

#[verin::domain(bytes(1..=3), bytes(4..=5))]
#[derive(Debug, Clone)]
pub struct DisjointBytes(String);

#[verin::domain(chars(5..=6), bytes(1..=4))]
#[derive(Debug, Clone)]
pub struct CharsExceedBytes(String);

#[verin::domain(chars(1..=2), bytes(9..=10))]
#[derive(Debug, Clone)]
pub struct BytesExceedFourChars(String);

#[verin::domain(bytes(2 | 4), bytes(3 | 5))]
#[derive(Debug, Clone)]
pub struct DisjointBytesEither(String);

#[verin::domain(chars(0..=0), non_empty)]
#[derive(Debug, Clone)]
pub struct ZeroCharsNonEmpty(String);

#[verin::domain(each_char(ascii_lowercase), chars(1..=2), bytes(3..=4))]
#[derive(Debug, Clone)]
pub struct AsciiBytesExceedChars(String);

#[verin::domain(each_char('é'), chars(1), bytes(3))]
#[derive(Debug, Clone)]
pub struct TwoByteLiteralThreeBytes(String);

#[verin::domain(each_char('é'), chars(1), bytes(3 | 4))]
#[derive(Debug, Clone)]
pub struct TwoByteLiteralDiscrete(String);

#[verin::domain(each_char('é'), chars(1), bytes(THREE))]
#[derive(Debug, Clone)]
pub struct TwoByteLiteralNamedConst(String);

#[verin::domain(each_char('a' | '猫'), chars(1), bytes(2))]
#[derive(Debug, Clone)]
pub struct OneOrThreeByteLiteralTwoBytes(String);

#[verin::domain(normalize(trim), each_char(' '), chars(1))]
#[derive(Debug, Clone)]
pub struct TrimAllWhitespace(String);

#[verin::domain(normalize(trim_ascii), each_char('\t'), non_empty)]
#[derive(Debug, Clone)]
pub struct TrimAsciiAllWhitespace(String);

#[verin::domain(normalize(trim), normal_relative_path, each_char(' ' | '\\'))]
#[derive(Debug, Clone)]
pub struct TrimPathBackslashAndSpace(String);

#[verin::domain(normal_relative_path, each_char('.'), chars(1..=2))]
#[derive(Debug, Clone)]
pub struct PathDotTooShort(String);

#[verin::domain(chars(1..=2), chars(FOUR..=5))]
#[derive(Debug, Clone)]
pub struct NamedConstDisjoint(String);

#[verin::domain(chars(FIVE..=3), bytes(1..=9))]
#[derive(Debug, Clone)]
pub struct SingleInvertedNamedConst(String);

fn main() {}
