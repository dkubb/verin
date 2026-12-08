#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassTier {
    #[verin(wire = "free")]
    Free,
    #[verin(wire = "paid")]
    Paid,
}

fn main() {
    let _ = PassTier::parse("free");
}
