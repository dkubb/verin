//! Downstream plain-Rust consumer fixture for `verin`.
//!
//! Declares `warnings = "deny"`, `missing_docs = "deny"`, `unsafe_code = "forbid"`,
//! and `unexpected_cfgs = "deny"` with ZERO `check-cfg` exemptions and ZERO
//! `vstd` / `verus` dependencies.

#![forbid(unsafe_code)]

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use core::time::Duration;

/// Percentage discount in `0..=100`.
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

/// TCP port in `1..=65535`.
#[verin::domain(1..=65535)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Port(u16);

/// Unprivileged port in `1024..=65535` widening cleanly into [`Port`].
#[verin::domain(1024..=65535, widens_to(Port))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPort(u16);

/// Fixed bucket index in `0..4`.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BucketIdx(usize);

/// Canonical uppercase airline code with zero-`unsafe` borrowed view.
#[verin::domain(
    normalize(trim, ascii_uppercase),
    chars(2..=3),
    each_char(ascii_uppercase | ascii_digit),
    borrowed = CarrierCodeRef
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarrierCode(String);

/// Retry backoff duration between `250ms` and `30s`.
#[verin::domain(250ms..=30s)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryDelay(Duration);

/// Closed set of fare tiers.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FareTier {
    /// Business cabin.
    #[verin(wire = "business")]
    Business,
    /// Economy cabin.
    #[verin(wire = "economy")]
    Economy,
}

/// Relative upload path.
#[verin::domain(normal_relative_path)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadPath(String);

/// Git SHA-1 (40) or SHA-256 (64) lowercase hex object ID.
#[verin::domain(bytes(40 | 64), each_char(ascii_hexdigit_lower))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GitOid(String);

/// HTTP or HTTPS webhook URL.
#[verin::domain(http_url)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookUrl(url::Url);

/// Non-negative monetary amount.
#[verin::domain(0.00..=1_000_000.00, max_scale = 2)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Money(rust_decimal::Decimal);

/// RFC 9562 `UUIDv7` event identifier.
#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId(uuid::Uuid);

/// Settlement date in `2020-01-01..=2099-12-31`.
#[verin::domain(2020-01-01..=2099-12-31)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SettlementDate(chrono::NaiveDate);

/// Strict multi-boundary settlement payload exercising `chrono-serde`,
/// `decimal-serde`, `url-serde`, and `uuid-serde`.
#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementEvent {
    /// Settlement amount.
    amount: Money,
    /// Delivery callback URL.
    callback: WebhookUrl,
    /// Event identifier.
    event_id: EventId,
    /// Settlement date in `2020-01-01..=2099-12-31`.
    #[verin(2020-01-01..=2099-12-31)]
    settled_on: chrono::NaiveDate,
}

/// Finite unit-interval confidence score.
#[verin::domain(0.0..=1.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Confidence(f64);

/// Non-empty bounded list of distinct ports.
#[verin::domain(len(1..=8), distinct_by(Port::as_inner))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortList(Vec<Port>);

/// Bounded distinct IP address list.
#[verin::domain(len(1..=4), distinct, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedIps(Vec<IpAddr>);

/// Network endpoint model holding all `core::net` address carriers.
#[verin::model(no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkTarget {
    /// Allowed peer IP addresses.
    allowed: AllowedIps,
    /// Target IP address.
    ip: IpAddr,
    /// Target socket address.
    sock: SocketAddr,
    /// Target IPv4 socket address.
    sock_v4: SocketAddrV4,
    /// Target IPv6 socket address.
    sock_v6: SocketAddrV6,
    /// Target IPv4 address.
    v4: Ipv4Addr,
    /// Target IPv6 address.
    v6: Ipv6Addr,
}

/// Derived value struct checking `#[derive(verin::Value)]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
#[non_exhaustive]
pub struct ValueMarker {
    /// Port value.
    pub port: Port,
}

/// Crate-internal string domain checking `#vis` method generation.
#[verin::domain(non_empty)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InternalTag(String);

/// Crate-internal closed set checking `#vis` method generation.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InternalState {
    /// Active state.
    #[verin(wire = "active")]
    Active,
    /// Idle state.
    #[verin(wire = "idle")]
    Idle,
}

/// Strict multi-field API payload with cross-field invariant.
#[verin::model]
#[verin::check(MaxBelowMin, "max_port must be >= min_port", Self::ports_ordered)]
#[derive(Debug, PartialEq, Eq)]
pub struct PortRangeRequest {
    /// Carrier identifier.
    carrier: CarrierCode,
    /// Maximum port.
    max_port: UserPort,
    /// Minimum port.
    min_port: UserPort,
}

impl PortRangeRequest {
    /// Checks that `max_port >= min_port`.
    const fn ports_ordered(&self) -> bool {
        *self.max_port.as_inner() >= *self.min_port.as_inner()
    }
}

/// Private model exercising `#vis` method generation on `#[verin::model]`.
#[verin::model]
#[verin::check(NotOrdered, "second must be >= first", exec = Self::ordered)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct InternalPair {
    /// First port.
    first: Port,
    /// Second port.
    second: Port,
}

impl InternalPair {
    /// Checks ordering.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "borrowed-field check signature takes &Field"
    )]
    const fn ordered(first: &Port, second: &Port) -> bool {
        *second.as_inner() >= *first.as_inner()
    }
}

/// Verified byte patch exercising `verin::bytes_eq` under `clippy::restriction = "deny"`.
#[verin::model]
#[verin::check(
    Unchanged,
    "patch replacement must differ from original",
    exec = Self::check_changed,
    spec = Self::spec_changed
)]
#[derive(Debug, PartialEq, Eq)]
pub struct BytePatch {
    /// Original bytes.
    original: Vec<u8>,
    /// Replacement bytes.
    replacement: Vec<u8>,
}

verin::verus! {
    impl BytePatch {
        /// Spec predicate stripped cleanly under plain Cargo.
        pub open spec fn spec_changed(original: Vec<u8>, replacement: Vec<u8>) -> bool {
            original@ != replacement@
        }

        /// Exec predicate enforcing `original != replacement` via [`verin::bytes_eq`].
        #[inline]
        fn check_changed(original: &[u8], replacement: &[u8]) -> (out: bool)
            ensures
                out == (original@ != replacement@),
        {
            !verin::bytes_eq(original, replacement)
        }
    }
}

/// Verified half-open span exercising `exec = ..., spec = ...` under plain Cargo (zero `vstd`).
#[verin::model]
#[verin::check(
    EmptyOrInverted,
    "span must satisfy begin < end",
    exec = Self::check_nonempty,
    spec = Self::spec_nonempty
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedSpan {
    /// Start offset.
    begin: usize,
    /// End offset.
    end: usize,
}

verin::verus! {
    impl VerifiedSpan {
        /// Spec predicate stripped cleanly under plain Cargo.
        pub open spec fn spec_nonempty(begin: usize, end: usize) -> bool {
            begin < end
        }

        /// Exec predicate enforcing `begin < end`.
        #[inline]
        #[expect(
            clippy::trivially_copy_pass_by_ref,
            reason = "model check hooks receive field references"
        )]
        const fn check_nonempty(begin: &usize, end: &usize) -> (out: bool)
            ensures
                out == Self::spec_nonempty(*begin, *end),
        {
            *begin < *end
        }
    }
}

/// Touch private fixtures so dead-code analysis passes without warnings.
#[inline]
#[must_use]
pub fn exercise_private_fixtures() -> bool {
    let tag = InternalTag::try_new("ok".to_owned()).is_ok();
    let state = InternalState::parse("active") == Ok(InternalState::Active)
        && InternalState::Active.as_str() == "active"
        && InternalState::members().len() == 2;
    let pair = InternalPair::try_new(Port::const_new::<80>(), Port::const_new::<443>()).is_ok();
    tag && state && pair
}

verin::verus! {
    /// Executes cleanly under plain Cargo with ZERO Verus dependency.
    #[inline]
    #[must_use]
    pub const fn bucket_lookup(totals: &[u64; 4], idx: BucketIdx) -> (out: u64)
        ensures
            out == totals[idx@],
    {
        *idx.get_from(totals)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use verin::prelude::TotalMap;

    use super::*;

    #[test]
    fn plain_consumer_end_to_end() {
        let up = UserPort::const_new::<8080>();
        let widened: Port = up.widen();
        assert_eq!(*widened.as_inner(), 8080);

        let code = CarrierCode::try_from(" lh ").expect("valid carrier");
        assert_eq!(code.as_ref(), "LH");
        let borrowed: CarrierCodeRef<'_> = code.as_domain_ref();
        assert_eq!(borrowed.as_str(), "LH");

        let delay = RetryDelay::const_from_secs::<1>();
        assert_eq!(*delay.as_inner(), Duration::from_secs(1));
        assert_eq!(*RetryDelay::const_from_millis::<250>().as_inner(), Duration::from_millis(250));
        assert_eq!(
            *RetryDelay::const_from_nanos::<250_000_000>().as_inner(),
            Duration::from_millis(250)
        );

        let table = TotalMap::try_new([(FareTier::Economy, 100u32), (FareTier::Business, 400)])
            .expect("total table");
        assert_eq!(table[FareTier::Business], 400);

        let payload: PortRangeRequest =
            serde_json::from_str(r#"{"carrier":"ba","min_port":8000,"max_port":9000}"#)
                .expect("valid json");
        assert_eq!(payload.carrier().as_ref(), "BA");
        assert!(
            serde_json::from_str::<PortRangeRequest>(
                r#"{"carrier":"ba","min_port":9000,"max_port":8000}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<PortRangeRequest>(
                r#"{"carrier":"ba","min_port":8000,"max_port":9000,"extra":1}"#
            )
            .is_err()
        );

        let schema = schemars::schema_for!(UserPort);
        let json = serde_json::to_value(&schema).expect("schema json");
        assert_eq!(json["minimum"].as_i64(), Some(1024));
        assert_eq!(json["maximum"].as_i64(), Some(65535));

        verin::testing::assert_boundaries::<UserPort>();
        verin::testing::assert_boundaries::<DiscountRate>();

        let bucket = BucketIdx::const_new::<2>();
        assert_eq!(bucket_lookup(&[10, 20, 30, 40], bucket), 30);
        let span = VerifiedSpan::try_new(2, 5).expect("valid span");
        assert_eq!(span.into_parts(), (2, 5));
        assert!(VerifiedSpan::try_new(5, 2).is_err());
        assert!(VerifiedSpan::try_new_all(5, 2).is_err());
        let patch = BytePatch::try_new(b"old".to_vec(), b"new".to_vec()).expect("valid patch");
        assert_eq!(patch.original().as_slice(), b"old");
        assert_eq!(patch.replacement().as_slice(), b"new");
        assert!(BytePatch::try_new(b"same".to_vec(), b"same".to_vec()).is_err());

        let allowed = AllowedIps::try_new(vec![
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ])
        .expect("valid ips");
        let target = NetworkTarget::new(
            allowed,
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8080)),
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8080),
            SocketAddrV6::new(Ipv6Addr::LOCALHOST, 8080, 0, 0),
            Ipv4Addr::LOCALHOST,
            Ipv6Addr::LOCALHOST,
        );
        let target_json = serde_json::to_string(&target).expect("serialize target");
        assert_eq!(
            serde_json::from_str::<NetworkTarget>(&target_json).expect("roundtrip target"),
            target
        );
        assert!(exercise_private_fixtures());
    }

    #[test]
    fn plain_consumer_boundary_adapters_and_serde() {
        use std::sync::LazyLock;

        use verin::{IsNfc, MatchesRegex, Normalize, NormalizeNfc, Refined, RegexPattern, StrRule};

        let event_json = concat!(
            r#"{"event_id":"0194f3a0-1234-7000-8000-000000000001","#,
            r#""settled_on":"2026-06-15","#,
            r#""amount":"125.50","#,
            r#""callback":"https://hooks.example.com/settle"}"#
        );
        let event: SettlementEvent =
            serde_json::from_str(event_json).expect("valid settlement event");
        assert_eq!(event.event_id().as_inner().get_version_num(), 7);
        assert_eq!(event.settled_on().to_string(), "2026-06-15");
        assert_eq!(event.amount().as_inner().to_string(), "125.50");
        assert_eq!(event.callback().as_inner().as_str(), "https://hooks.example.com/settle");

        let roundtrip: SettlementEvent =
            serde_json::from_str(&serde_json::to_string(&event).expect("serialize event"))
                .expect("roundtrip settlement event");
        assert_eq!(roundtrip, event);

        // Wrong UUID version rejected by uuid-serde.
        assert!(
            serde_json::from_str::<EventId>("\"0194f3a0-1234-4000-8000-000000000001\"").is_err()
        );
        // Out-of-range date rejected by chrono-serde.
        let bad_date = event_json.replace("2026-06-15", "2019-12-31");
        assert!(serde_json::from_str::<SettlementEvent>(&bad_date).is_err());
        // Excess scale rejected by decimal-serde.
        let bad_scale = event_json.replace("125.50", "125.505");
        assert!(serde_json::from_str::<SettlementEvent>(&bad_scale).is_err());
        // Non-HTTP URL rejected by url-serde.
        let bad_url = event_json.replace("https://hooks.example.com/settle", "ftp://example.com");
        assert!(serde_json::from_str::<SettlementEvent>(&bad_url).is_err());

        let event_schema = serde_json::to_value(schemars::schema_for!(SettlementEvent))
            .expect("settlement schema json");
        assert_eq!(event_schema["type"].as_str(), Some("object"));
        assert_eq!(event_schema["additionalProperties"].as_bool(), Some(false));
        let id_schema =
            serde_json::to_value(schemars::schema_for!(EventId)).expect("event id schema json");
        assert_eq!(id_schema["format"].as_str(), Some("uuid"));

        let date: SettlementDate = "2026-06-15".parse().expect("valid settlement date");
        let date_json = serde_json::to_string(&date).expect("serialize settlement date");
        assert_eq!(date_json, "\"2026-06-15\"");
        assert_eq!(
            serde_json::from_str::<SettlementDate>(&date_json).expect("roundtrip settlement date"),
            date
        );
        assert!(serde_json::from_str::<SettlementDate>("\"2019-12-31\"").is_err());
        assert!(serde_json::from_str::<SettlementDate>("\"2026-6-15\"").is_err());
        let date_schema = serde_json::to_value(schemars::schema_for!(SettlementDate))
            .expect("settlement date schema json");
        assert_eq!(date_schema["format"].as_str(), Some("date"));

        struct SkuPattern;
        impl RegexPattern for SkuPattern {
            fn regex() -> &'static regex::Regex {
                static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
                    regex::Regex::new("^[A-Z]{2}-[0-9]{4}$").expect("valid regex")
                });
                &RE
            }
        }
        assert!(
            Refined::<String, StrRule<MatchesRegex<SkuPattern>>>::try_new("AB-1234".to_owned())
                .is_ok()
        );
        assert!(
            Refined::<String, StrRule<MatchesRegex<SkuPattern>>>::try_new("ab-1234".to_owned())
                .is_err()
        );

        assert!(Refined::<String, StrRule<IsNfc>>::try_new("\u{00e9}".to_owned()).is_ok());
        assert!(Refined::<String, StrRule<IsNfc>>::try_new("e\u{0301}".to_owned()).is_err());
        assert_eq!(NormalizeNfc::normalize("e\u{0301}".to_owned()), "\u{00e9}");

        // Singleton f64 domains require `serde_json/float_roundtrip` in downstream consumers
        // so valid singletons never drift by 1 ULP during JSON deserialization.
        #[verin::domain(1.0000000000000007..=1.0000000000000007, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct HighSingleton(f64);

        #[verin::domain(0.9007199254740993..=0.9007199254740993, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct LowSingleton(f64);

        #[verin::domain(1.0..=1.0, no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct UnitSingleton(f64);

        let hi = HighSingleton::try_new(1.000_000_000_000_000_7_f64).expect("valid high singleton");
        let hi_json = serde_json::to_string(&hi).expect("serialize high singleton");
        assert_eq!(serde_json::from_str::<HighSingleton>(&hi_json).expect("roundtrip high"), hi);

        let lo = LowSingleton::try_new(0.900_719_925_474_099_3_f64).expect("valid low singleton");
        let lo_json = serde_json::to_string(&lo).expect("serialize low singleton");
        assert_eq!(serde_json::from_str::<LowSingleton>(&lo_json).expect("roundtrip low"), lo);

        let one = UnitSingleton::try_new(1.0_f64).expect("valid unit singleton");
        let one_json = serde_json::to_string(&one).expect("serialize unit singleton");
        assert_eq!(serde_json::from_str::<UnitSingleton>(&one_json).expect("roundtrip unit"), one);
    }
}
