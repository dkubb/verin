//! Zero-cost proof-preserving widening (`widens_to`) and finite array indexing
//! (`index_below`).
//!
//! Least-power choice: declare widening explicitly between related nominal types
//! so unrelated types (`UserId` vs `OrderId`) can never coerce into each other,
//! while valid widenings (`BurstLimit` -> `RateLimit`) compile away to a no-op
//! checked at compile time and proved in Verus.

/// Tenant-wide API rate limit in requests per second (`1..=10_000`).
#[verin::domain(1..=10_000)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RateLimit(u32);

/// Stricter burst allowance (`1..=500`) that widens to `RateLimit` with zero runtime check.
///
/// If `BurstLimit` were ever changed to `1..=20_000`, `widens_to(RateLimit)`
/// would fail to compile immediately.
#[verin::domain(1..=500, widens_to(RateLimit))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BurstLimit(u32);

/// Fixed shard slot index in `0..4` for panic-free array indexing.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShardSlot(usize);

fn configure_limiter(limit: RateLimit) -> u32 {
    *limit.as_inner()
}

fn shard_quota(quotas: &[RateLimit; 4], slot: ShardSlot) -> RateLimit {
    // Panic-free and Verus-proved in-bounds via `IndexBelow<4>`.
    *slot.get_from(quotas)
}

fn main() {
    let burst = BurstLimit::const_new::<250>();

    // Zero-cost widening — does NOT re-validate at runtime:
    let limit: RateLimit = burst.widen();
    assert_eq!(configure_limiter(limit), 250);

    let quotas = [
        RateLimit::const_new::<100>(),
        RateLimit::const_new::<250>(),
        RateLimit::const_new::<500>(),
        RateLimit::const_new::<1_000>(),
    ];
    let slot = ShardSlot::const_new::<1>();
    assert_eq!(shard_quota(&quotas, slot), limit);

    assert_eq!(
        ShardSlot::try_new(4).unwrap_err(),
        ShardSlotError::OutOfRange { value: 4 }
    );
}
