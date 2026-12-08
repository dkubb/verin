#[verin::domain(1..=10_000)]
#[derive(Debug, Clone, Copy)]
pub struct RateLimit(u32);

#[verin::domain(1..=20_000, widens_to(RateLimit))]
#[derive(Debug, Clone, Copy)]
pub struct BadBurstLimit(u32);

fn main() {
    let b = BadBurstLimit::const_new::<250>();
    let _ = b.widen();
}
