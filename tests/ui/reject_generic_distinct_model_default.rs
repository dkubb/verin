#[verin::domain(len(0..=3), distinct)]
#[derive(Debug, Clone, PartialEq)]
pub struct GenDistinct<T>(Vec<T>);

#[verin::model]
#[derive(Debug, Clone, PartialEq)]
pub struct ModelWithGenericDistinct {
    f: GenDistinct<Option<Option<u8>>>,
}

fn main() {}
