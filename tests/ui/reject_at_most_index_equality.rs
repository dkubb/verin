#[verin::domain(index_below(5))]
#[derive(Debug, Clone, Copy)]
pub struct Five(usize);

#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy)]
pub struct Four(usize);

#[verin::domain(0..=4, widens_to(Five, Four))]
#[derive(Debug, Clone, Copy)]
pub struct Source(usize);

fn main() {}
