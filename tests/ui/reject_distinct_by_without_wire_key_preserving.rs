use serde::Serialize;

fn full(v: &Vec<u8>) -> &bool {
    if v.len() == v.capacity() { &true } else { &false }
}

#[verin::domain(len(2..=2), distinct_by(full), no_proptest)]
#[derive(Debug)]
struct Pool(Vec<Vec<u8>>);

fn assert_serialize<T: Serialize>() {}

fn main() {
    let _ = Pool::try_new(vec![vec![1], Vec::with_capacity(2)]);
    assert_serialize::<Pool>();
}
