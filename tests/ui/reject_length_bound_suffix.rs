//! Length and index clauses expect `usize` (or unsuffixed) integer literals.

#[verin::domain(chars(1u8..=4))]
struct BadChars(String);

#[verin::domain(bytes(2u8 | 4))]
struct BadBytesEither(String);

#[verin::domain(len(1u16..=3))]
struct BadLen(Vec<u8>);

#[verin::domain(len_entries(1u8..=3))]
struct BadEntries(std::collections::BTreeMap<String, u8>);

#[verin::domain(index_below(4u8))]
struct BadIndexBelow(usize);

#[verin::model]
struct BadModelChars {
    #[verin(chars(1u8..=4))]
    name: String,
}

fn main() {}
