#![forbid(unsafe_code)]

#[verin::domain(1..=10, manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ManualPort(u8);

fn main() {
    let _ = ManualPort::try_new(5);
}
