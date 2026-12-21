#[verin::domain(index_below(6))]
#[derive(Debug, Clone, Copy)]
pub struct Six(usize);

#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy)]
pub struct Four(usize);

#[verin::domain(0..=5, widens_to(Six, Four))]
#[derive(Debug, Clone, Copy)]
pub struct Source(usize);

fn main() {}
