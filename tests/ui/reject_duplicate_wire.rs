#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupWire {
    #[verin(wire = "same")]
    A,
    #[verin(wire = "same")]
    B,
}

fn main() {}
