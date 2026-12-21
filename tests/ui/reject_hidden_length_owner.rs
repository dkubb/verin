struct Limits<const N: usize>;
impl<const N: usize> Limits<N> {
    const N: usize = N;
}

struct Other;
impl Other {
    const N: usize = 1;
}

#[verin::domain(len(0..=Limits::<{ type Rows = Other; Self::N }>::N))]
#[derive(Debug)]
struct Rows(Vec<u8>);

trait Width {
    const N: usize = 2;
}

impl<T> Width for T {}

fn main() {}
