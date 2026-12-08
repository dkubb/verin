//! Downstream plain-Rust consumer fixture for `verin`.
//!
//! Declares `warnings = "deny"`, `missing_docs = "deny"`, `unsafe_code = "forbid"`,
//! and `unexpected_cfgs = "deny"` with ZERO `check-cfg` exemptions and ZERO
//! `vstd` / `verus` dependencies.

#![forbid(unsafe_code)]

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
    /// Economy cabin.
    #[verin(wire = "economy")]
    Economy,
    /// Business cabin.
    #[verin(wire = "business")]
    Business,
}

/// Strict multi-field API payload with cross-field invariant.
#[verin::model]
#[verin::check(MaxBelowMin, "max_port must be >= min_port", Self::ports_ordered)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortRangeRequest {
    /// Carrier identifier.
    carrier: CarrierCode,
    /// Minimum port.
    min_port: UserPort,
    /// Maximum port.
    max_port: UserPort,
}

impl PortRangeRequest {
    const fn ports_ordered(&self) -> bool {
        *self.max_port.as_inner() >= *self.min_port.as_inner()
    }
}

verin::verus! {
    /// Executes cleanly under plain Cargo with ZERO Verus dependency.
    #[must_use]
    pub fn bucket_lookup(totals: &[u64; 4], idx: BucketIdx) -> (out: u64)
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

        let delay = RetryDelay::const_new(Duration::from_secs(1));
        assert_eq!(*delay.as_inner(), Duration::from_secs(1));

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
        assert_eq!(json["minimum"].as_f64(), Some(1024.0));
        assert_eq!(json["maximum"].as_f64(), Some(65535.0));

        verin::testing::assert_boundaries::<UserPort>();
        verin::testing::assert_boundaries::<DiscountRate>();

        let bucket = BucketIdx::const_new::<2>();
        assert_eq!(bucket_lookup(&[10, 20, 30, 40], bucket), 30);
    }
}
