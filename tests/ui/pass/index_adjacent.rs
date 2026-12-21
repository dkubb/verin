#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy)]
pub struct Four(usize);

#[verin::domain(1..=3, widens_to(Four))]
#[derive(Debug, Clone, Copy)]
pub struct Positive(usize);

#[verin::domain(0..=3, widens_to(Four))]
#[derive(Debug, Clone, Copy)]
pub struct Small(usize);

fn main() {
    let a: Four = Positive::const_new::<3>().widen();
    let b: Four = Small::const_new::<3>().widen();
    assert_eq!((*a.as_inner(), *b.as_inner()), (3, 3));
}
