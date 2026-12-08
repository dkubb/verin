verin::verus! {
    fn id(x: u64) -> (out: u64)
        ensures out == x,
    {
        x
    }
}

fn main() {
    assert_eq!(id(7), 7);
}
