#[verin::domain(index_below(0))]
#[derive(Debug, Clone, Copy)]
pub struct EmptyIndex(usize);

fn main() {
    let _ = EmptyIndex::try_new(0);
}
