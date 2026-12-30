//! Standalone `#![no_std]` + `alloc` downstream consumer proving zero `std::`
//! leakage across `verin-core` and all `verin` procedural macro expansions.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use core::time::Duration;

use verin::{IsNfc, Normalize, NormalizeNfc, Refined, StrRule, TotalMap, Value};

/// Bounded percentage domain in `#![no_std]`.
#[verin::domain(0..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Percent(u8);

/// Bounded index domain in `#![no_std]`.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(usize);

/// Bounded duration domain with compile-time-only constructors in `#![no_std]`.
#[verin::domain(100ms..=5s)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Backoff(Duration);

/// Normalized and character-checked string domain with borrowed view in `#![no_std]`.
#[verin::domain(normalize(trim, ascii_uppercase), bytes(2..=4), each_char(ascii_alphanumeric), borrowed = CodeRef)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Code(String);

/// Canonical dot-free relative path domain in `#![no_std]`.
#[verin::domain(normal_relative_path)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelPath(String);

/// Finite floating-point domain in `#![no_std]`.
#[verin::domain(finite)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ratio(f64);

/// Bounded floating-point range domain in `#![no_std]`.
#[verin::domain(0.0..=1.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitInterval(f64);

/// Bounded distinct `Vec` domain in `#![no_std]`.
#[verin::domain(len(1..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallIds(Vec<u16>);

/// Bounded distinct IP list in `#![no_std]`.
#[verin::domain(len(1..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerIps(Vec<IpAddr>);

/// Network endpoint model carrying all `core::net` address types in `#![no_std]`.
#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerTarget {
    ip: IpAddr,
    v4: Ipv4Addr,
    v6: Ipv6Addr,
    sock_v4: SocketAddrV4,
    sock_v6: SocketAddrV6,
    sock: SocketAddr,
    peers: PeerIps,
}

/// Bounded `BTreeMap` domain in `#![no_std]`.
#[verin::domain(len_entries(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallHeaders(BTreeMap<String, String>);

/// RFC 9562 `UUIDv7` domain in `#![no_std]` with `uuid` + `serde`.
#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId(uuid::Uuid);

/// Canonical HTTP/HTTPS URL domain in `#![no_std]` with `url` + `serde`.
#[verin::domain(http_url)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WebhookUrl(url::Url);

/// Closed set of modes in `#![no_std]`.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Fast mode.
    #[verin(wire = "fast")]
    Fast,
    /// Safe mode.
    #[verin(wire = "safe")]
    Safe,
}

/// Multi-field product model with cross-field check in `#![no_std]`.
#[verin::model]
#[verin::check(Inverted, "lo must be <= hi", exec = Self::ordered)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    #[verin(0..=100)]
    lo: u64,
    #[verin(0..=100)]
    hi: u64,
}

impl Window {
    #[allow(clippy::trivially_copy_pass_by_ref)]
    const fn ordered(lo: &u64, hi: &u64) -> bool {
        *lo <= *hi
    }
}

/// Decimal domain in `#![no_std]` with `decimal` + `serde`.
#[verin::domain(0.00..=99.99)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price(rust_decimal::Decimal);

/// Date domain in `#![no_std]` with `chrono` + `serde`.
#[verin::domain(2025-01-01..=2030-12-31)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchDay(chrono::NaiveDate);

/// Date-range model in `#![no_std]` with `chrono` + `serde`.
#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    #[verin(2025-01-01..=2030-12-31)]
    on: chrono::NaiveDate,
}

/// Derived immutable value carrier in `#![no_std]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Value)]
pub struct Config {
    /// Percentage cap.
    pub pct: Percent,
    /// Slot index.
    pub slot: Slot,
}

verin::verus! {
    /// Verified pure helper usable in `#![no_std]` with zero `vstd` dependency.
    #[must_use]
    pub const fn clamp_add(a: Percent, b: u8) -> (result: u16)
        ensures
            result <= 355,
    {
        (*a.as_inner() as u16) + (b as u16)
    }
}

const fn assert_serde<T: serde::Serialize + for<'de> serde::Deserialize<'de>>() {}

/// Exercise every domain type, model, closed set, and `TotalMap` in `#![no_std]`.
///
/// # Panics
///
/// Panics only if a known-valid compile-time fixture unexpectedly fails.
#[must_use]
pub fn smoke_no_std() -> bool {
    assert_serde::<Percent>();
    assert_serde::<Code>();
    assert_serde::<Mode>();
    assert_serde::<Window>();
    assert_serde::<EventId>();
    assert_serde::<WebhookUrl>();
    assert_serde::<Price>();
    assert_serde::<LaunchDay>();
    assert_serde::<Arrival>();
    assert_serde::<PeerIps>();
    assert_serde::<PeerTarget>();

    let pct = Percent::const_new::<25>();
    let slot = Slot::const_new::<2>();
    let backoff = Backoff::const_from_millis::<250>();
    let code = Code::try_new(String::from(" ab1 "));
    let rel = RelPath::try_new(String::from("src/lib.rs"));
    let ratio = Ratio::try_new(0.5);
    let unit = UnitInterval::try_new(0.25);
    let ids = SmallIds::try_new(alloc::vec![1, 2]);
    let peer_ips = PeerIps::try_new(alloc::vec![
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST)
    ]);
    let peer_target = peer_ips.as_ref().ok().map(|peers| {
        PeerTarget::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            Ipv4Addr::LOCALHOST,
            Ipv6Addr::LOCALHOST,
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8080),
            SocketAddrV6::new(Ipv6Addr::LOCALHOST, 8080, 0, 0),
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8080)),
            peers.clone(),
        )
    });
    let mut map = BTreeMap::new();
    let _ = map.insert(String::from("k"), String::from("v"));
    let headers = SmallHeaders::try_new(map);
    let event_id = EventId::try_new(uuid::Uuid::from_bytes([
        0x01, 0x94, 0xf3, 0xa0, 0x12, 0x34, 0x70, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x01,
    ]));
    let bad_event_id = EventId::try_new(uuid::Uuid::nil());
    let nfc_ok = Refined::<String, StrRule<IsNfc>>::try_new(String::from("\u{00e9}"));
    let nfc_norm = NormalizeNfc::normalize(String::from("e\u{0301}"));
    let win = Window::try_new(10, 20);
    let total = TotalMap::try_new([(Mode::Fast, 1_u8), (Mode::Safe, 2_u8)]);
    let cfg = Config { pct, slot };

    let price = Price::try_new(rust_decimal::Decimal::new(1250, 2));
    let webhook = "https://example.com/hook".parse::<WebhookUrl>();
    let launch_day = LaunchDay::try_new(chrono::NaiveDate::MIN);
    let arrival = Arrival::try_new(chrono::NaiveDate::MIN);

    clamp_add(cfg.pct, 5) == 30
        && *backoff.as_inner() == Duration::from_millis(250)
        && code.is_ok()
        && rel.is_ok()
        && ratio.is_ok()
        && unit.is_ok()
        && ids.is_ok()
        && peer_ips.is_ok()
        && peer_target.is_some()
        && headers.is_ok()
        && event_id.is_ok()
        && bad_event_id.is_err()
        && nfc_ok.is_ok()
        && nfc_norm == "\u{00e9}"
        && win.is_ok()
        && total.is_ok()
        && price.is_ok()
        && webhook.is_ok()
        && launch_day.is_err()
        && arrival.is_err()
}

#[cfg(test)]
mod tests {
    use super::smoke_no_std;

    #[test]
    fn exercises_all_no_std_domains() {
        assert!(smoke_no_std());
    }
}
