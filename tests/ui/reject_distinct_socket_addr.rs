use core::net::{SocketAddr, SocketAddrV6};

#[verin::domain(len(0..=4), distinct, no_proptest, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct DistinctSocketAddrV6(Vec<SocketAddrV6>);

#[verin::domain(len(0..=4), distinct, no_proptest, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct DistinctSocketAddr(Vec<SocketAddr>);

fn main() {}
