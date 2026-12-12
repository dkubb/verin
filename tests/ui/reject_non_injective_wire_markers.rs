use std::net::{SocketAddr, SocketAddrV6};

use rust_decimal::Decimal;
use verin::WireInjective;

#[verin::domain(0.0..=100.0, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Price(Decimal);

#[verin::domain(len(1..=4), no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LossyVec(Vec<Option<()>>);

fn assert_wire_injective<T: WireInjective>() {}

fn main() {
    assert_wire_injective::<SocketAddrV6>();
    assert_wire_injective::<SocketAddr>();
    assert_wire_injective::<Decimal>();
    assert_wire_injective::<Price>();
    assert_wire_injective::<LossyVec>();
}
