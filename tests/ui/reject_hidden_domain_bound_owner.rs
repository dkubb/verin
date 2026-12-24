mod defaults {
    pub struct Floor;
    impl Floor {
        pub const MIN: u8 = 0;
    }
}

struct Other;
impl Other {
    const MAX: u8 = 30;
    const LEN: usize = 30;
}

struct Limit<const N: u8>;
impl<const N: u8> Limit<N> {
    const MAX: u8 = N;
}

struct LenLimit<const N: usize>;
impl<const N: usize> LenLimit<N> {
    const LEN: usize = N;
}

#[verin::domain(1..=Limit::<{ use Other as Band; Self::MAX }>::MAX)]
#[derive(Debug)]
struct Band(u8);
impl Band {
    const MAX: u8 = 10;
}

#[verin::domain(..=Limit::<{ type Ceiling = Other; Self::MAX }>::MAX)]
#[derive(Debug)]
struct Ceiling(u8);
impl Ceiling {
    const MAX: u8 = 10;
}

#[verin::domain(Limit::<{ use defaults::*; Self::MIN }>::MAX..)]
#[derive(Debug)]
struct Floor(u8);
impl Floor {
    const MIN: u8 = 5;
}

#[verin::domain(index_below(LenLimit::<{ use Other as Idx; Self::LEN }>::LEN))]
#[derive(Debug)]
struct Idx(usize);
impl Idx {
    const LEN: usize = 10;
}

#[verin::domain(bytes(1..=LenLimit::<{ type Tag = Other; Self::LEN }>::LEN))]
#[derive(Debug)]
struct Tag(String);
impl Tag {
    const LEN: usize = 10;
}

#[verin::domain(chars(1..=LenLimit::<{ use Other as Label; Self::LEN }>::LEN))]
#[derive(Debug)]
struct Label(String);
impl Label {
    const LEN: usize = 10;
}

fn main() {}
