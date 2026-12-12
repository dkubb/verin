#[verin::model]
#[verin::check(
    SmallCap,
    "buffer must reserve at least 4 bytes",
    exec = Self::check_cap,
    spec = Self::spec_cap
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ReservedBuf {
    buf: Vec<u8>,
}

verin::verus! {
    impl ReservedBuf {
        pub open spec fn spec_cap(buf: Vec<u8>) -> bool {
            buf@.len() == 0
        }

        fn check_cap(buf: &Vec<u8>) -> bool {
            buf.capacity() >= 4
        }
    }
}

fn main() {
    let _ = ReservedBuf::try_new(Vec::with_capacity(4));
}
