//! Constructive `proptest` generators, one-line boundary test matrices
//! (`assert_boundaries`), and totality runner (`prop_total`).
//!
//! Because ingress normalization is separated from the pure carried invariant,
//! built-in scalar and string strategies—and collection or plain-model
//! strategies whose child strategies do not filter or reject—sample
//! constructively from [`Schema`] with zero `proptest` local rejects
//! (`distinct` and `distinct_by` collections retry colliding elements
//! internally without `proptest` local rejects, with higher generation cost
//! near saturation). By contrast, `#[verin::model]` types with
//! `#[verin::check]` filter generated candidate tuples (and outer plain models
//! or collections containing them share the same runner's local-reject
//! budget): under `proptest`'s default 256-case configuration, the
//! local-reject budget aborts at roughly a 1-in-256 acceptance rate, and
//! filtering can stall shrinking or concentrate values near field edges when
//! checks are rare, so use `manual_proptest` for rare cross-field checks.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize,
};
use core::ops::RangeInclusive;
use core::time::Duration;

pub use ::proptest;
use proptest::arbitrary::Arbitrary;
use proptest::prelude::{BoxedStrategy, Strategy};
use proptest::strategy::{NewTree, ValueTree};
use proptest::test_runner::{Config, Reason, TestRunner};

use crate::algebra::schema::{StrSampleHint, StrTrimMode};
use crate::algebra::{CharSet, PredicateSchema, Schema};
use crate::boundary::float::{FloatCarrier, f32_inward_bounds};
use crate::kernel::sealed::Sealed;
use crate::kernel::{DomainType, Predicate, Refined, Value};
use crate::primitive::{ClosedSet, DURATION_MAX_NANOS, Numeric, TotalMap};

const MAX_COLLECTION_SAMPLE_SPAN: usize = 16;
const MAX_COLLECTION_EXACT_UPPER: usize = 64;
const MAX_STR_SAMPLE_SPAN: usize = 64;
const MAX_STR_EXACT_UPPER: usize = 256;
/// Greatest length drawn past the dense window; the dense window itself may pass it.
const MAX_STR_TAIL_LEN: usize = 1 << 16;
/// Greatest least character count accepted by the UTF-8 string planner.
const MAX_STR_FORCED_LEN: usize = 1 << 20;

enum CollectionLenPlan {
    Reject,
    Zero,
    Fixed(usize),
    Bounded(BoxedStrategy<usize>),
}

enum DistinctLenPlan {
    Reject,
    Zero,
    Len(BoxedStrategy<usize>),
}

/// Strategy whose every draw yields a clone of the single shrink tree it holds.
///
/// Weighted unions govern where a draw starts, but shrinking across union arms
/// can replace a smaller failure already seen. Pairing `prop_ind_flat_map` from
/// the union into `FromTree` keeps the starting draw and drops the union so
/// shrinking proceeds along one ordered tree.
#[derive(Clone, Debug)]
struct FromTree<T>(T);

impl<T> Strategy for FromTree<T>
where
    T: ValueTree + Clone + core::fmt::Debug,
{
    type Tree = T;
    type Value = T::Value;

    fn new_tree(&self, _runner: &mut TestRunner) -> NewTree<Self> {
        Ok(self.0.clone())
    }
}

/// Lengths or ranks drawn from `starts` that shrink monotonically toward `least`.
fn ranks_in_order(
    least: usize,
    starts: impl Strategy<Value = usize> + 'static,
) -> BoxedStrategy<usize> {
    starts
        .prop_ind_flat_map(move |start| {
            FromTree(proptest::num::usize::BinarySearch::new_above(least, start))
        })
        .boxed()
}

/// Integers drawn from `starts` that shrink monotonically toward `nearest(start)`,
/// the admissible integer closest to zero on the same side.
fn ints_in_order(
    starts: impl Strategy<Value = i128> + 'static,
    nearest: impl Fn(i128) -> i128 + 'static,
) -> BoxedStrategy<i128> {
    starts
        .prop_ind_flat_map(move |start| {
            let least = nearest(start);
            FromTree(proptest::num::i128::BinarySearch::new(start - least))
                .prop_map(move |distance| least + distance)
        })
        .boxed()
}

fn collection_len_plan(min_len: usize, max_len: usize) -> CollectionLenPlan {
    if min_len > max_len {
        return CollectionLenPlan::Reject;
    }
    if max_len == 0 {
        return CollectionLenPlan::Zero;
    }
    if min_len == max_len {
        return CollectionLenPlan::Fixed(min_len);
    }
    let span_hi = max_len.min(min_len.saturating_add(MAX_COLLECTION_SAMPLE_SPAN));
    let mid = min_len.midpoint(span_hi);
    let mut edges = alloc::vec![min_len, span_hi, mid];
    if max_len > span_hi && max_len <= MAX_COLLECTION_EXACT_UPPER {
        edges.push(max_len);
        // Keep nested collections small. Sample the missing interior
        // occasionally, preserving the usual 1:3 edge to window ratio.
        return CollectionLenPlan::Bounded(ranks_in_order(
            min_len,
            proptest::prop_oneof![
                32 => proptest::sample::select(edges),
                96 => min_len..=span_hi,
                1 => min_len..=max_len,
            ],
        ));
    }
    CollectionLenPlan::Bounded(ranks_in_order(
        min_len,
        proptest::prop_oneof![
            2 => proptest::sample::select(edges),
            6 => min_len..=span_hi,
        ],
    ))
}

fn is_bool<T: 'static>() -> bool {
    core::any::TypeId::of::<T>() == core::any::TypeId::of::<bool>()
}

const CARRIER_EXHAUSTED: &str = "carrier exhausted before reaching minimum distinct cardinality";

fn distinct_len_plan(min_len: usize, max_len: usize, boolean: bool) -> DistinctLenPlan {
    if boolean && min_len > 2 && min_len <= max_len {
        return DistinctLenPlan::Len(rejecting_strategy(CARRIER_EXHAUSTED));
    }
    if min_len <= max_len
        && core::alloc::Layout::array::<Box<dyn ValueTree<Value = ()>>>(min_len).is_err()
    {
        return DistinctLenPlan::Len(rejecting_strategy("vec length too great to draw"));
    }
    let max_len = if boolean { max_len.min(2) } else { max_len };
    match collection_len_plan(min_len, max_len) {
        CollectionLenPlan::Reject => DistinctLenPlan::Reject,
        CollectionLenPlan::Zero => DistinctLenPlan::Zero,
        CollectionLenPlan::Fixed(len) => {
            DistinctLenPlan::Len(proptest::strategy::Just(len).boxed())
        }
        CollectionLenPlan::Bounded(len_strat) => DistinctLenPlan::Len(len_strat),
    }
}

fn nanos_to_duration(nanos: u128) -> Duration {
    #[allow(clippy::cast_possible_truncation)]
    let secs = (nanos / 1_000_000_000) as u64;
    #[allow(clippy::cast_possible_truncation)]
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    Duration::new(secs, subsec_nanos)
}

fn int_bounds_from_schema(
    schema: &Schema,
    carrier_min: i128,
    carrier_max: i128,
) -> Option<(i128, i128)> {
    match *schema {
        Schema::IntInterval { min, max } | Schema::NonZeroIntInterval { min, max } => {
            Some((min, max))
        }
        Schema::Empty => None,
        _ => Some((carrier_min, carrier_max)),
    }
}

#[derive(Debug)]
struct EmptyPlanStrategy<T> {
    reason: &'static str,
    _marker: core::marker::PhantomData<fn() -> T>,
}

impl<T: core::fmt::Debug + 'static> Strategy for EmptyPlanStrategy<T> {
    type Tree = proptest::strategy::Map<proptest::strategy::Just<()>, fn(()) -> T>;
    type Value = T;

    fn new_tree(&self, _runner: &mut TestRunner) -> NewTree<Self> {
        Err(Reason::from(self.reason))
    }
}

fn rejecting_strategy<T: core::fmt::Debug + 'static>(reason: &'static str) -> BoxedStrategy<T> {
    EmptyPlanStrategy { reason, _marker: core::marker::PhantomData }.boxed()
}

#[derive(Debug)]
struct Utf8Pools {
    mid_pools: [Vec<char>; 4],
    edge_pools: [Vec<char>; 4],
    mid_mask: u8,
    edge_mask: u8,
    allow_slash: bool,
    is_path: bool,
    #[cfg(feature = "unicode")]
    runs: Option<(Vec<char>, Vec<char>)>,
}

fn pools_mask(pools: &[Vec<char>; 4]) -> u8 {
    let mut mask = 0_u8;
    for (idx, pool) in pools.iter().enumerate() {
        if !pool.is_empty() {
            mask |= 1_u8 << idx;
        }
    }
    mask
}

fn is_trimmed_char(ch: char, mode: StrTrimMode) -> bool {
    match mode {
        StrTrimMode::None => false,
        StrTrimMode::Unicode => ch.is_whitespace(),
        StrTrimMode::Ascii => ch.is_ascii_whitespace(),
    }
}

fn utf8_pools(
    charset: CharSet,
    non_ascii_literals: Option<&[char]>,
    is_path: bool,
    trim_mode: StrTrimMode,
) -> Utf8Pools {
    const W2: [char; 4] = ['é', 'ü', 'ñ', 'Ω'];
    const W3: [char; 4] = ['中', '文', '日', '€'];
    const W4: [char; 4] = ['🦀', '🚀', '🎉', '𝄞'];
    let allow_slash = is_path && charset.contains('/');
    let w1: Vec<char> = if is_path {
        charset
            .ascii_chars()
            .into_iter()
            .filter(|&c| c != '/' && c != '\\' && (c as u32) >= 0x20 && (c as u32) != 0x7F)
            .collect()
    } else {
        charset.ascii_chars()
    };
    let mut mid_pools = [w1, Vec::new(), Vec::new(), Vec::new()];
    if charset.allow_non_ascii {
        if let Some(lits) = non_ascii_literals {
            for &ch in lits {
                mid_pools[ch.len_utf8() - 1].push(ch);
            }
        } else {
            mid_pools[1].extend_from_slice(&W2);
            mid_pools[2].extend_from_slice(&W3);
            mid_pools[3].extend_from_slice(&W4);
        }
    }
    let edge_pools: [Vec<char>; 4] = core::array::from_fn(|idx| {
        mid_pools[idx].iter().copied().filter(|&c| !is_trimmed_char(c, trim_mode)).collect()
    });
    let mid_mask = pools_mask(&mid_pools);
    let edge_mask = pools_mask(&edge_pools);
    Utf8Pools {
        mid_pools,
        edge_pools,
        mid_mask,
        edge_mask,
        allow_slash,
        is_path,
        #[cfg(feature = "unicode")]
        runs: None,
    }
}

fn has_valid_two_byte_path(edge_w1: &[char]) -> bool {
    edge_w1.iter().any(|&c0| {
        edge_w1.iter().any(|&c1| !(c0 == '.' && c1 == '.' || c0.is_ascii_alphabetic() && c1 == ':'))
    })
}

/// Returns whether `count` characters drawn from the UTF-8 widths in `mask` can
/// sum to `extra` bytes above `count` copies of the narrowest width.
fn widths_reach(mask: u8, count: usize, extra: usize) -> bool {
    match mask >> mask.trailing_zeros() {
        0b0001 => extra == 0,
        0b0011 => extra <= count,
        0b0101 => extra <= count * 2 && extra.is_multiple_of(2),
        0b0111 => extra <= count * 2,
        0b1001 => extra <= count * 3 && extra.is_multiple_of(3),
        0b1011 => extra <= count * 3 && extra + 1 != count * 3,
        0b1101 => extra <= count * 3 && extra != 1,
        _ => extra <= count * 3,
    }
}

impl Utf8Pools {
    fn byte_widths(&self) -> (usize, usize) {
        let any_mask = self.mid_mask | u8::from(self.allow_slash);
        ((any_mask.trailing_zeros() as usize) + 1, 8 - (any_mask.leading_zeros() as usize))
    }

    fn byte_range(&self, nc: usize) -> (usize, usize) {
        let narrowest = self.mid_mask.trailing_zeros() as usize + 1;
        let slashes = if self.allow_slash { nc.saturating_sub(1) / 2 } else { 0 };
        (nc * narrowest - slashes * (narrowest - 1), nc * self.byte_widths().1)
    }

    fn middle_spans(&self, count: usize, bytes: usize, slashes: usize) -> bool {
        let narrowest = self.mid_mask.trailing_zeros() as usize + 1;
        let excess = (count * narrowest).saturating_sub(bytes);
        let fewest = excess.div_ceil((narrowest - 1).max(1));
        (fewest..=slashes).take(2).any(|used| {
            bytes
                .checked_sub(used + (count - used) * narrowest)
                .is_some_and(|extra| widths_reach(self.mid_mask, count - used, extra))
        })
    }

    fn suffix_spans(&self, rem_c: usize, rem_b: usize, after_slash: bool) -> bool {
        if rem_c == 0 {
            return rem_b == 0;
        }
        let names_segment = |pool: &[char]| pool.iter().any(|&c| !self.is_path || c != '.');
        if after_slash
            && rem_b == rem_c
            && (rem_c == 1 && !names_segment(&self.edge_pools[0])
                || rem_c == 2 && !names_segment(&self.mid_pools[0]))
        {
            return false;
        }
        let slashes = if self.allow_slash { (rem_c - usize::from(after_slash)) / 2 } else { 0 };
        (1_usize..=4).any(|w| {
            (self.edge_mask & (1_u8 << (w - 1))) != 0
                && rem_b >= w
                && self.middle_spans(rem_c - 1, rem_b - w, slashes)
        })
    }

    fn spans(&self, nc: usize, nb: usize) -> bool {
        if nc < 2 {
            return self.suffix_spans(nc, nb, true);
        }
        if self.is_path && nc == 2 && nb == 2 && !has_valid_two_byte_path(&self.edge_pools[0]) {
            return false;
        }
        (1_usize..=4).any(|w| {
            (self.edge_mask & (1_u8 << (w - 1))) != 0
                && nb >= w
                && self.suffix_spans(nc - 1, nb - w, false)
        })
    }
}

/// Checks whether the text after the last `'/'` in `out` equals `segment`
/// without scanning earlier bytes of `out`.
fn last_segment_is(out: &str, segment: &str) -> bool {
    out.strip_suffix(segment).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'))
}

fn is_path_bad_char(ch: char, nc: usize, idx: usize, out: &str, next_forced_dot: bool) -> bool {
    if ch == '.' {
        return nc == 1
            || (idx + 1 == nc && ["", "."].iter().any(|segment| last_segment_is(out, segment)))
            || (next_forced_dot && out.ends_with('/'));
    }
    ch == ':' && idx == 1 && out.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
}

fn pick_pool_char_clamped(
    pool: &[char],
    ch_idx: usize,
    is_path: bool,
    nc: usize,
    idx: usize,
    out: &str,
    next_forced_dot: bool,
) -> (char, usize) {
    if !is_path {
        let len = pool.len();
        return (pool[ch_idx.min(len - 1)], len);
    }
    let mut count = 0_usize;
    let mut chosen = pool[ch_idx.min(pool.len() - 1)];
    for &ch in pool {
        if !is_path_bad_char(ch, nc, idx, out, next_forced_dot) {
            if count <= ch_idx {
                chosen = ch;
            }
            count += 1;
        }
    }
    (chosen, count.max(1))
}

// The dp helpers and DpString types query suffix reachability directly via
// `Utf8Pools::suffix_spans` instead of materializing an `O(nc * nb)` table.
fn collect_dp_transitions(
    plan: &Utf8Pools,
    is_edge: bool,
    rem: (usize, usize),
    prev_was_slash: bool,
    out: &str,
) -> ([(bool, usize); 5], usize) {
    let (rem_c, rem_b) = rem;
    let mask = if is_edge { plan.edge_mask } else { plan.mid_mask };
    let mut all = [(false, 0_usize); 5];
    let mut all_len = 0_usize;
    for w in 1_usize..=4 {
        if (mask & (1_u8 << (w - 1))) != 0
            && rem_b >= w
            && plan.suffix_spans(rem_c, rem_b - w, false)
        {
            all[all_len] = (false, w);
            all_len += 1;
        }
    }
    if !is_edge
        && plan.allow_slash
        && !prev_was_slash
        && plan.suffix_spans(rem_c, rem_b - 1, true)
        && ![".", ".."].iter().any(|segment| last_segment_is(out, segment))
    {
        all[all_len] = (true, 1);
        all_len += 1;
    }
    (all, all_len)
}

fn try_unique_dp_string(nc: usize, nb: usize, plan: &Utf8Pools) -> Option<String> {
    let mut out = String::with_capacity(nb);
    let mut rem_c = nc;
    let mut rem_b = nb;
    let mut prev_was_slash = false;
    let edge_w1_only_dot = !plan.edge_pools[0].iter().any(|&c| c != '.');
    for idx in 0..nc {
        rem_c -= 1;
        let is_edge = idx == 0 || idx + 1 == nc;
        let (all, all_len) =
            collect_dp_transitions(plan, is_edge, (rem_c, rem_b), prev_was_slash, &out);
        if all_len != 1 {
            return None;
        }
        let (is_slash, w) = all[0];
        if is_slash {
            out.push('/');
            prev_was_slash = true;
        } else {
            let pool = if is_edge { &plan.edge_pools[w - 1] } else { &plan.mid_pools[w - 1] };
            let next_forced_dot = rem_c == 1 && rem_b == w + 1 && edge_w1_only_dot;
            let mut count = 0_usize;
            let mut chosen = '\0';
            for &ch in pool {
                if !plan.is_path || !is_path_bad_char(ch, nc, idx, &out, next_forced_dot) {
                    count += 1;
                    if count > 1 {
                        return None;
                    }
                    chosen = ch;
                }
            }
            out.push(chosen);
            prev_was_slash = false;
        }
        rem_b -= w;
    }
    Some(out)
}

fn draw_bounded_index(runner: &mut TestRunner, len: usize) -> proptest::num::usize::BinarySearch {
    let zero = proptest::num::usize::BinarySearch::new(0);
    (0..len).new_tree(runner).unwrap_or(zero)
}

struct DpStringStrategy {
    nc: usize,
    nb: usize,
    plan: Arc<Utf8Pools>,
}

impl core::fmt::Debug for DpStringStrategy {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DpStringStrategy")
    }
}

// A prefix change can shorten either menu. Keep the original ranks for
// rollback until the cursor reaches them, then shrink from what is visible.
#[derive(Default)]
struct Ranks {
    drawn: [usize; 2],
    visible: [usize; 2],
}

struct DpStringTree {
    plan: Arc<Utf8Pools>,
    ranks: Vec<Ranks>,
    word: String,
    cursor: usize,
    offset: usize,
    search: Option<proptest::num::usize::BinarySearch>,
}

impl Strategy for DpStringStrategy {
    type Tree = DpStringTree;
    type Value = String;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        let mut out = String::with_capacity(self.nb);
        let mut rem_c = self.nc;
        let mut rem_b = self.nb;
        let mut prev_was_slash = false;
        let edge_w1_only_dot = !self.plan.edge_pools[0].iter().any(|&c| c != '.');
        let mut ranks = Vec::with_capacity(self.nc);
        for idx in 0..self.nc {
            rem_c -= 1;
            let is_edge = idx == 0 || idx + 1 == self.nc;
            let (all, all_len) =
                collect_dp_transitions(&self.plan, is_edge, (rem_c, rem_b), prev_was_slash, &out);
            // With two interchangeable widths the byte total determines
            // how many wide slots remain. Draw a slot without replacement.
            let t_tree = if all_len == 2
                && self.plan.mid_mask.count_ones() == 2
                && self.plan.edge_mask == self.plan.mid_mask
                && !self.plan.is_path
            {
                let narrow = all[0].1;
                let wide = (rem_b - (rem_c + 1) * narrow) / (all[1].1 - narrow);
                let slot = draw_bounded_index(runner, rem_c + 1).current();
                proptest::num::usize::BinarySearch::new(usize::from(slot < wide))
            } else {
                draw_bounded_index(runner, all_len)
            };
            let (is_slash, w) = all[t_tree.current()];
            let c_tree = if is_slash {
                out.push('/');
                prev_was_slash = true;
                proptest::num::usize::BinarySearch::new(0)
            } else {
                let pool = if is_edge {
                    &self.plan.edge_pools[w - 1]
                } else {
                    &self.plan.mid_pools[w - 1]
                };
                let next_forced_dot = rem_c == 1 && rem_b == w + 1 && edge_w1_only_dot;
                let (_, pool_len) = pick_pool_char_clamped(
                    pool,
                    0,
                    self.plan.is_path,
                    self.nc,
                    idx,
                    &out,
                    next_forced_dot,
                );
                let ct = draw_bounded_index(runner, pool_len);
                let (ch, _) = pick_pool_char_clamped(
                    pool,
                    ct.current(),
                    self.plan.is_path,
                    self.nc,
                    idx,
                    &out,
                    next_forced_dot,
                );
                out.push(ch);
                prev_was_slash = false;
                ct
            };
            let drawn = [t_tree.current(), c_tree.current()];
            ranks.push(Ranks { drawn, visible: drawn });
            rem_b -= w;
        }
        Ok(DpStringTree {
            plan: self.plan.clone(),
            ranks,
            word: out,
            cursor: 0,
            offset: 0,
            search: None,
        })
    }
}

fn render_suffix(
    out: &mut String,
    plan: &Utf8Pools,
    nc: usize,
    nb: usize,
    start: usize,
    ranks: &mut [Ranks],
) {
    let mut rem_b = nb - out.len();
    let mut prev_was_slash = out.ends_with('/');
    let edge_w1_only_dot = !plan.edge_pools[0].iter().any(|&c| c != '.');
    for idx in start..nc {
        let mut least = Ranks::default();
        let rank = ranks.get_mut(idx).unwrap_or(&mut least);
        let [transition, character] = rank.drawn;
        let rem_c = nc - idx - 1;
        let is_edge = idx == 0 || idx + 1 == nc;
        let (all, all_len) =
            collect_dp_transitions(plan, is_edge, (rem_c, rem_b), prev_was_slash, out);
        rank.visible = [transition.min(all_len - 1), 0];
        let (is_slash, w) = all[rank.visible[0]];
        if is_slash {
            out.push('/');
            prev_was_slash = true;
        } else {
            let pool = if is_edge { &plan.edge_pools[w - 1] } else { &plan.mid_pools[w - 1] };
            let next_forced_dot = rem_c == 1 && rem_b == w + 1 && edge_w1_only_dot;
            let (ch, count) = pick_pool_char_clamped(
                pool,
                character,
                plan.is_path,
                nc,
                idx,
                out,
                next_forced_dot,
            );
            rank.visible[1] = character.min(count - 1);
            out.push(ch);
            prev_was_slash = false;
        }
        rem_b -= w;
    }
}

impl DpStringTree {
    fn apply_rank(&mut self, rank: usize) {
        let idx = self.cursor / 2;
        self.ranks[idx].drawn[self.cursor % 2] = rank;
        let nb = self.word.len();
        self.word.truncate(self.offset);
        render_suffix(&mut self.word, &self.plan, self.ranks.len(), nb, idx, &mut self.ranks);
    }
}

impl ValueTree for DpStringTree {
    type Value = String;

    fn current(&self) -> String {
        self.word.clone()
    }

    fn simplify(&mut self) -> bool {
        while let Some(ranks) = self.ranks.get(self.cursor / 2) {
            let visible = ranks.visible[self.cursor % 2];
            let search =
                self.search.get_or_insert_with(|| proptest::num::usize::BinarySearch::new(visible));
            if search.simplify() {
                let rank = search.current();
                self.apply_rank(rank);
                return true;
            }
            self.search = None;
            self.cursor += 1;
            if self.cursor.is_multiple_of(2) {
                self.offset += self.word[self.offset..].chars().next().map_or(0, char::len_utf8);
            }
        }
        false
    }

    fn complicate(&mut self) -> bool {
        let Some(search) = &mut self.search else {
            return false;
        };
        if !search.complicate() {
            return false;
        }
        let rank = search.current();
        self.apply_rank(rank);
        true
    }
}

/// Returns `(span_hi, hi)` for `lo..=hi`: the end of the dense window and the
/// greatest sampled length.
fn len_window(lo: usize, hi: usize) -> (usize, usize) {
    let window_hi = lo.saturating_add(MAX_STR_SAMPLE_SPAN);
    (hi.min(window_hi), hi.min(window_hi.max(MAX_STR_TAIL_LEN)))
}

/// Exponentially growing tail ranges above `span_hi` up to `hi`, keeping long
/// strings rarer than short ones while covering the full range.
fn tail_choices(span_hi: usize, hi: usize) -> Vec<RangeInclusive<usize>> {
    (0..=(hi - span_hi).next_power_of_two().trailing_zeros())
        .map(|bits| span_hi + 1..=hi.min(span_hi + (1 << bits)))
        .collect()
}

/// Nine equally weighted start sources: eight from `window` and one from the tail.
fn start_choices(
    window: &BoxedStrategy<usize>,
    span_hi: usize,
    hi: usize,
) -> Vec<BoxedStrategy<usize>> {
    let tail = proptest::sample::select(tail_choices(span_hi, hi)).prop_ind_flat_map(|reach| reach);
    let mut choices = alloc::vec![window.clone(); 8];
    choices.push(tail.boxed());
    choices
}

/// Starting lengths from `window`, plus a light tail up to `hi` when `hi > span_hi`.
fn len_starts(window: BoxedStrategy<usize>, span_hi: usize, hi: usize) -> BoxedStrategy<usize> {
    if hi == span_hi {
        return window;
    }
    proptest::sample::select(start_choices(&window, span_hi, hi))
        .prop_ind_flat_map(|starts| starts)
        .boxed()
}

/// Feasible character counts for byte lengths in `min_b..=max_b`.
#[derive(Debug)]
struct CountPlan {
    plan: Arc<Utf8Pools>,
    min_b: usize,
    max_b: Option<usize>,
    window: Vec<usize>,
    span_hi: usize,
    hi: usize,
}

impl CountPlan {
    fn new(
        plan: &Arc<Utf8Pools>,
        (lo, hi): (usize, usize),
        (min_b, max_b): (usize, Option<usize>),
    ) -> Option<Arc<Self>> {
        if lo > MAX_STR_FORCED_LEN {
            return None;
        }
        let (span_hi, hi) = len_window(lo, hi);
        let mut counts = Self { plan: plan.clone(), min_b, max_b, window: Vec::new(), span_hi, hi };
        let edge = (hi > span_hi && hi <= MAX_STR_EXACT_UPPER).then_some(hi);
        counts.window = (lo..=span_hi)
            .chain(edge)
            .filter(|&nc| counts.byte_lens(nc).next().is_some())
            .collect();
        counts.window.first().is_some_and(|&nc| nc <= MAX_STR_FORCED_LEN).then(|| Arc::new(counts))
    }

    fn byte_lens(&self, nc: usize) -> impl Iterator<Item = usize> {
        let (least, greatest) = self.plan.byte_range(nc);
        let greatest = self.max_b.map_or(greatest, |mb| mb.min(greatest));
        (self.min_b.max(least)..=greatest).filter(move |&nb| self.plan.spans(nc, nb))
    }

    fn resolve(&self, nc: usize) -> usize {
        let least = self.window[0];
        (least..=nc).rev().find(|&count| self.byte_lens(count).next().is_some()).unwrap_or(least)
    }

    /// Resolves each starting draw to a feasible count; `WordTree` handles shrinking.
    fn counts_from(self: Arc<Self>, starts: BoxedStrategy<usize>) -> BoxedStrategy<usize> {
        starts.prop_map(move |nc| self.resolve(nc)).boxed()
    }

    fn counts(self: Arc<Self>) -> BoxedStrategy<usize> {
        let window = select_with_edges(self.window.clone());
        let starts = len_starts(window, self.span_hi, self.hi);
        self.counts_from(starts)
    }

    /// Shrinks the word contents first, then steps down through shorter feasible byte lengths.
    fn strings(&self, nc: usize) -> BoxedStrategy<String> {
        // The count is already feasible; an exact byte bound leaves no
        // alternative byte lengths to sample or shrink for this count.
        if self.max_b == Some(self.min_b) {
            return dp_fixed_len_strategy(nc, self.min_b, self.plan.clone());
        }
        let lengths: Arc<[usize]> = self.byte_lens(nc).collect();
        let plan = self.plan.clone();
        select_with_edges((0..lengths.len()).collect())
            .no_shrink()
            .prop_flat_map(move |index| ShorterWords {
                words: dp_fixed_len_strategy(nc, lengths[index], plan.clone()),
                plan: plan.clone(),
                choices: Sizes::Bytes { nc, lengths: lengths.clone(), index },
            })
            .boxed()
    }

    fn strategy(self: Arc<Self>) -> BoxedStrategy<String> {
        if self.hi == self.span_hi && self.window.len() == 1 {
            return self.strings(self.window[0]);
        }
        self.clone()
            .counts()
            .no_shrink()
            .prop_flat_map(move |nc| ShorterWords {
                words: self.strings(nc),
                plan: self.plan.clone(),
                choices: Sizes::Counts(self.clone()),
            })
            .boxed()
    }
}

/// Candidate `(chars, bytes)` sizes strictly smaller than the last content-shrunk
/// failure, monotonic in both character count and byte length.
#[derive(Clone, Debug)]
enum Sizes {
    Bytes { nc: usize, lengths: Arc<[usize]>, index: usize },
    Counts(Arc<CountPlan>),
    Groups { groups: Arc<Vec<Arc<CountPlan>>>, index: usize },
}

impl Sizes {
    fn candidates(&self, word: &str) -> Vec<(usize, usize)> {
        let mut sizes = Vec::new();
        match self {
            Self::Bytes { nc, lengths, index } => {
                sizes.extend(lengths[..*index].iter().map(|&nb| (*nc, nb)));
            }
            Self::Counts(counts) => {
                let mut bytes = word.len();
                for nc in (counts.window[0]..word.chars().count()).rev() {
                    if let Some(nb) = counts.byte_lens(nc).next().filter(|&nb| nb <= bytes) {
                        sizes.push((nc, nb));
                        bytes = nb;
                    }
                }
                sizes.reverse();
            }
            Self::Groups { groups, index } => {
                let mut chars = word.chars().count();
                for group in groups[..*index].iter().rev() {
                    if group.window[0] <= chars {
                        chars = group.window[0];
                        sizes.push((chars, group.min_b));
                    }
                }
                sizes.reverse();
            }
        }
        sizes
    }
}

#[derive(Debug)]
struct ShorterWords {
    words: BoxedStrategy<String>,
    plan: Arc<Utf8Pools>,
    choices: Sizes,
}

impl Strategy for ShorterWords {
    type Tree = WordTree;
    type Value = String;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.words
            .new_tree(runner)
            .map(|tree| WordTree::Contents(tree, self.plan.clone(), self.choices.clone()))
    }
}

enum WordTree {
    Contents(<BoxedStrategy<String> as Strategy>::Tree, Arc<Utf8Pools>, Sizes),
    Lengths {
        plan: Arc<Utf8Pools>,
        original: String,
        sizes: Vec<(usize, usize)>,
        rank: proptest::num::usize::BinarySearch,
    },
}

impl ValueTree for WordTree {
    type Value = String;

    fn current(&self) -> String {
        match self {
            Self::Contents(tree, _, _) => tree.current(),
            Self::Lengths { plan, original, sizes, rank } => match sizes.get(rank.current()) {
                Some(&(nc, nb)) => {
                    let mut word = String::with_capacity(nb);
                    render_suffix(&mut word, plan, nc, nb, 0, &mut []);
                    word
                }
                None => original.clone(),
            },
        }
    }

    fn simplify(&mut self) -> bool {
        match self {
            Self::Contents(tree, plan, choices) => {
                if tree.simplify() {
                    return true;
                }
                let original = tree.current();
                let sizes = choices.candidates(&original);
                let rank = proptest::num::usize::BinarySearch::new(sizes.len());
                *self = Self::Lengths { plan: plan.clone(), original, sizes, rank };
                self.simplify()
            }
            Self::Lengths { rank, .. } => rank.simplify(),
        }
    }

    fn complicate(&mut self) -> bool {
        match self {
            Self::Contents(tree, _, _) => tree.complicate(),
            Self::Lengths { rank, .. } => rank.complicate(),
        }
    }
}

fn discrete_count_plans(
    min_c: usize,
    max_c: Option<usize>,
    min_b: usize,
    max_b: Option<usize>,
    lens: &[usize],
    plan: &Arc<Utf8Pools>,
) -> Vec<Arc<CountPlan>> {
    let (min_w, max_w) = plan.byte_widths();
    let mut sorted = lens.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    sorted
        .into_iter()
        .filter(|&nb| nb >= min_b && max_b.is_none_or(|mb| nb <= mb))
        .filter_map(|nb| {
            let lo_c = min_c.max(nb.div_ceil(max_w));
            let hi_c = max_c.map_or(nb / min_w, |mc| mc.min(nb / min_w));
            CountPlan::new(plan, (lo_c, hi_c), (nb, Some(nb)))
        })
        .collect()
}

fn str_count_plan(
    min_c: usize,
    max_c: Option<usize>,
    min_b: usize,
    max_b: Option<usize>,
    plan: &Arc<Utf8Pools>,
) -> Option<Arc<CountPlan>> {
    let (min_w, max_w) = plan.byte_widths();
    let lo_c = min_c.max(min_b.div_ceil(max_w));
    let default_span = if plan.is_path { 31 } else { 16 };
    let hi_c = crate::algebra::schema::min_opt(max_c, max_b.map(|mb| mb / min_w))
        .unwrap_or_else(|| lo_c.saturating_add(default_span));
    CountPlan::new(plan, (lo_c, hi_c), (min_b, max_b))
}

fn select_with_edges<T: Clone + core::fmt::Debug + 'static>(items: Vec<T>) -> BoxedStrategy<T> {
    if items.len() == 1 {
        return proptest::strategy::Just(items[0].clone()).boxed();
    }
    if items.len() <= 3 {
        return proptest::sample::select(items).boxed();
    }
    let first = items[0].clone();
    let last = items[items.len() - 1].clone();
    let mid = items[items.len() / 2].clone();
    proptest::prop_oneof![
        2 => proptest::sample::select(alloc::vec![first, last, mid]),
        6 => proptest::sample::select(items),
    ]
    .boxed()
}

fn dp_fixed_len_strategy(nc: usize, nb: usize, plan: Arc<Utf8Pools>) -> BoxedStrategy<String> {
    #[cfg(feature = "unicode")]
    if let Some((first, last)) = plan.runs.clone() {
        return (0..=nc)
            .prop_flat_map(move |split| {
                (
                    proptest::collection::vec(proptest::sample::select(first.clone()), split),
                    proptest::collection::vec(proptest::sample::select(last.clone()), nc - split),
                )
                    .prop_map(|(head, tail)| head.into_iter().chain(tail).collect())
            })
            .boxed();
    }
    if let Some(unique) = try_unique_dp_string(nc, nb, &plan) {
        return proptest::strategy::Just(unique).boxed();
    }
    DpStringStrategy { nc, nb, plan }.boxed()
}

fn dp_str_strategy(
    min_c: usize,
    max_c: Option<usize>,
    min_b: usize,
    max_b: Option<usize>,
    discrete_lens: Option<&[usize]>,
    plan: Utf8Pools,
) -> BoxedStrategy<String> {
    if plan.edge_mask == 0 {
        let zero_ok =
            min_c == 0 && min_b == 0 && discrete_lens.is_none_or(|lens| lens.contains(&0));
        return if zero_ok {
            proptest::strategy::Just(String::new()).boxed()
        } else {
            rejecting_strategy("no admissible characters for string strategy")
        };
    }

    let plan = Arc::new(plan);
    if let Some(lens) = discrete_lens {
        let groups = discrete_count_plans(min_c, max_c, min_b, max_b, lens, &plan);
        return match groups.len() {
            0 => rejecting_strategy("empty string length plan"),
            1 => groups[0].clone().strategy(),
            count => {
                let groups = Arc::new(groups);
                (0..count)
                    .no_shrink()
                    .prop_flat_map(move |idx| ShorterWords {
                        words: groups[idx].clone().strategy(),
                        plan: groups[idx].plan.clone(),
                        choices: Sizes::Groups { groups: groups.clone(), index: idx },
                    })
                    .boxed()
            }
        };
    }

    str_count_plan(min_c, max_c, min_b, max_b, &plan)
        .map_or_else(|| rejecting_strategy("empty string length plan"), CountPlan::strategy)
}

#[cfg(feature = "unicode")]
fn is_nfc_single_scalar(ch: char) -> bool {
    let mut buf = [0_u8; 4];
    unicode_normalization::is_nfc(ch.encode_utf8(&mut buf))
}

fn filter_non_ascii_literals(hint: &StrSampleHint) -> Option<Vec<char>> {
    #[cfg(feature = "unicode")]
    if hint.require_nfc {
        return hint
            .non_ascii_literals
            .as_ref()
            .map(|lits| lits.iter().copied().filter(|&ch| is_nfc_single_scalar(ch)).collect());
    }
    hint.non_ascii_literals.clone()
}

#[cfg(feature = "unicode")]
fn nfc_starter_runs_with(
    letters: &[char],
    composes: fn(char, char) -> bool,
) -> Option<(Vec<char>, Vec<char>)> {
    let mut head = Vec::new();
    let mut tail = Vec::new();
    for &ch in letters {
        if letters.iter().any(|&next| composes(ch, next)) {
            tail.push(ch);
        } else {
            head.push(ch);
        }
    }
    if head.is_empty()
        || tail.is_empty()
        || tail.iter().any(|&a| tail.iter().any(|&b| composes(a, b)))
    {
        return None;
    }
    Some((head, tail))
}

fn raw_str_strategy_with_hint(schema: &Schema, hint: &StrSampleHint) -> BoxedStrategy<String> {
    let (min_c, max_c, min_b, max_b, charset) = match schema {
        Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, .. } => {
            let min_c = if hint.is_normal_relative_path { (*min_chars).max(1) } else { *min_chars };
            let min_b = if hint.is_normal_relative_path { (*min_bytes).max(1) } else { *min_bytes };
            (min_c, *max_chars, min_b, *max_bytes, *charset)
        }
        Schema::Empty => return rejecting_strategy("empty string schema"),
        _ => {
            if hint.is_normal_relative_path {
                (1, Some(32), 1, Some(32), CharSet::PATH_SEGMENT_SAFE.union(CharSet::literal('/')))
            } else {
                (1, Some(8), 1, Some(8), CharSet::ASCII_LOWERCASE)
            }
        }
    };
    let filtered_lits = filter_non_ascii_literals(hint);
    // A representative pool needlessly caps the cardinality of a single
    // unrestricted scalar. The range strategy skips the surrogate gap.
    if min_c == 1
        && max_c == Some(1)
        && max_b == Some(min_b)
        && charset.allow_non_ascii
        && hint.discrete_byte_lens.as_ref().is_none_or(|lens| lens.contains(&min_b))
        && *hint
            == (StrSampleHint {
                trim_mode: hint.trim_mode,
                discrete_byte_lens: hint.discrete_byte_lens.clone(),
                is_normal_relative_path: hint.is_normal_relative_path,
                ..StrSampleHint::default()
            })
    {
        let limits = match min_b {
            2 => Some(('\u{80}', '\u{7ff}')),
            3 => Some(('\u{800}', '\u{ffff}')),
            4 => Some(('\u{10000}', char::MAX)),
            _ => None,
        };
        if let Some((lo, hi)) = limits {
            let range = proptest::char::range(lo, hi);
            let starts = if matches!(schema, Schema::Str { opaque: true, .. }) {
                let pools = utf8_pools(charset, None, false, StrTrimMode::None);
                let examples = proptest::sample::select(pools.mid_pools[min_b - 1].clone());
                proptest::prop_oneof![3 => examples, 1 => range].boxed()
            } else {
                range.boxed()
            };
            // A lone space has no trimmed form. No space is above U+3000.
            let mut spaces = Vec::new();
            if hint.trim_mode == StrTrimMode::Unicode {
                let ranked = (lo..='\u{3000}').enumerate();
                spaces.extend(ranked.filter(|(_, ch)| ch.is_whitespace()).map(|(rank, _)| rank));
            }
            // Rank the other scalars so shrinking skips spaces and surrogates.
            let skipped = spaces.clone();
            let ranks = starts.prop_map(move |ch| {
                let rank = (lo..ch).count();
                rank - skipped.iter().filter(|&&space| space < rank).count()
            });
            return ranks_in_order(0, ranks)
                .prop_map(move |rank| {
                    let rank = spaces.iter().fold(rank, |n, &space| n + usize::from(space <= n));
                    String::from((lo..=hi).nth(rank).unwrap_or(lo))
                })
                .boxed();
        }
    }
    let plan =
        utf8_pools(charset, filtered_lits.as_deref(), hint.is_normal_relative_path, hint.trim_mode);
    #[cfg(feature = "unicode")]
    let mut plan = plan;
    #[cfg(feature = "unicode")]
    if hint.require_nfc {
        use unicode_normalization::char::{canonical_combining_class, compose};

        // Partition equal-width starters into non-composing prefix letters and
        // mutually non-composing suffix letters so every `head* tail*` word is NFC.
        let letters: Vec<_> = plan.mid_pools.iter().flatten().copied().collect();
        if letters.len() >= 2
            && !plan.allow_slash
            && plan.mid_pools == plan.edge_pools
            && letters.iter().all(|&ch| {
                ch.len_utf8() == letters[0].len_utf8() && canonical_combining_class(ch) == 0
            })
        {
            plan.runs = nfc_starter_runs_with(&letters, |a, b| compose(a, b).is_some());
        }
    }
    dp_str_strategy(min_c, max_c, min_b, max_b, hint.discrete_byte_lens.as_deref(), plan)
}

fn bounded_i128_strategy(mut lo: i128, mut hi: i128, allows_zero: bool) -> BoxedStrategy<i128> {
    if !allows_zero {
        if lo == 0 {
            lo = 1;
        }
        if hi == 0 {
            hi = -1;
        }
    }
    if lo > hi {
        return rejecting_strategy("empty bounded integer interval");
    }
    if lo == hi {
        return proptest::strategy::Just(lo).boxed();
    }
    let mid = lo.wrapping_add_unsigned(hi.abs_diff(lo) / 2);
    if !allows_zero && lo < 0 && hi > 0 {
        let mid_neg = lo.wrapping_add_unsigned((-1_i128).abs_diff(lo) / 2);
        let mid_pos = 1_i128.wrapping_add_unsigned(hi.abs_diff(1) / 2);
        let near_lo = lo.saturating_add(1).min(-1);
        let near_hi = hi.saturating_sub(1).max(1);
        // Keep the two sign-specific midpoints and weight the whole interval's
        // midpoint too, unless it is forbidden or already represented.
        let mut edges = alloc::vec![lo, near_lo, mid_neg, -1, 1, mid_pos, near_hi, hi];
        if mid != 0 && !edges.contains(&mid) {
            edges.push(mid);
        }
        let starts = proptest::prop_oneof![
            1 => proptest::sample::select(edges),
            3 => lo..=-1_i128,
            3 => 1_i128..=hi,
        ];
        return ints_in_order(starts, i128::signum);
    }
    let near_lo = lo.saturating_add(1).min(hi);
    let near_hi = hi.saturating_sub(1).max(lo);
    let mut edges = alloc::vec![lo, hi, mid, near_lo, near_hi];
    for near_zero in [-1_i128, 0, 1] {
        if (lo..=hi).contains(&near_zero) {
            edges.push(near_zero);
        }
    }
    let starts = proptest::prop_oneof![
        1 => proptest::sample::select(edges),
        3 => lo..=hi,
    ];
    ints_in_order(starts, move |_| 0_i128.clamp(lo, hi))
}

/// Boundary-biased constructive `proptest` strategy for any [`Numeric`] carrier
/// within inclusive bounds `min..=max`.
///
/// Weights exact boundary values (`min`, `max`, midpoint, `min + 1`, `max - 1`)
/// alongside uniform interior draws so small property runs reliably probe edge
/// conditions.
pub fn bounded_int_strategy<T>(min: i128, max: i128) -> BoxedStrategy<T>
where
    T: Numeric + core::fmt::Debug + 'static,
{
    int_samples(min, max, T::ALLOWS_ZERO)
}

fn int_samples<T: Numeric + core::fmt::Debug + 'static>(
    min: i128,
    max: i128,
    allows_zero: bool,
) -> BoxedStrategy<T> {
    bounded_i128_strategy(min.max(T::MIN_I128), max.min(T::MAX_I128), allows_zero)
        .prop_filter_map("admissible bounded integer", T::from_i128)
        .boxed()
}

fn raw_int_schema_strategy<T>(schema: &Schema) -> BoxedStrategy<T>
where
    T: Numeric + core::fmt::Debug + 'static,
{
    let Some((lo, hi)) = int_bounds_from_schema(schema, T::MIN_I128, T::MAX_I128) else {
        return rejecting_strategy("empty bounded integer interval");
    };
    let allows_zero = !matches!(schema, Schema::NonZeroIntInterval { .. }) && T::ALLOWS_ZERO;
    int_samples(lo, hi, allows_zero)
}

/// Boundary-biased constructive `proptest` strategy for any integer
/// [`DomainType`] whose [`Schema`] is an `IntInterval` or `NonZeroIntInterval`.
pub fn int_domain_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType + core::fmt::Debug + 'static,
    D::Raw: Numeric + core::fmt::Debug,
{
    raw_int_schema_strategy::<D::Raw>(&D::schema())
        .prop_filter_map("admissible integer", |raw| D::try_new(raw).ok())
        .boxed()
}

fn text_field_string_strategy(
    min_c: usize,
    max_c: Option<usize>,
    min_b: usize,
    max_b: Option<usize>,
) -> BoxedStrategy<String> {
    let ceiling = max_c.or(max_b).or(Some(1 + MAX_STR_SAMPLE_SPAN));
    let charset = CharSet { allow_non_ascii: true, ..CharSet::ASCII_LOWERCASE };
    let pools = Arc::new(utf8_pools(charset, None, false, StrTrimMode::None));
    let Some(plan) = str_count_plan(min_c, ceiling, min_b, max_b, &pools) else {
        return bounded_str_strategy(min_c, max_c, min_b, max_b);
    };
    if crate::algebra::schema::min_opt(max_c, max_b).is_some_and(|hi| min_c.max(min_b) > hi) {
        return plan.strategy();
    }

    // Use the lowercase ASCII sampler for at least half the starts, including
    // its non_empty upper edge, and shrink only the selected tree.
    let ascii = bounded_str_strategy(min_c, max_c, min_b, max_b);
    let mut starts = alloc::vec![ascii.clone(), ascii, plan.strategy()];
    if max_c.is_none() && max_b.is_none() {
        starts.push(bounded_str_strategy(min_c, ceiling, min_b, max_b));
    }
    proptest::sample::select(starts).prop_ind_flat_map(|strategy| strategy).boxed()
}

/// Sample lowercase ASCII and representative UTF-8 for a model field stored as a
/// `String`, `Box<str>`, or `Cow<str>`.
pub fn text_field_strategy<T: From<String> + core::fmt::Debug + 'static>(
    min_c: usize,
    max_c: Option<usize>,
    min_b: usize,
    max_b: Option<usize>,
) -> BoxedStrategy<T> {
    text_field_string_strategy(min_c, max_c, min_b, max_b).prop_map(T::from).boxed()
}

/// Boundary-biased constructive `proptest` strategy for ASCII strings
/// satisfying character and byte length bounds.
///
/// If the least length is `usize::MAX`, every draw is rejected.
pub fn bounded_str_strategy(
    min_chars: usize,
    max_chars: Option<usize>,
    min_bytes: usize,
    max_bytes: Option<usize>,
) -> BoxedStrategy<String> {
    let lo = min_chars.max(min_bytes);
    let raw_hi = crate::algebra::schema::min_opt(max_chars, max_bytes)
        .unwrap_or_else(|| lo.saturating_add(16));
    if lo > raw_hi {
        return rejecting_strategy("empty bounded ASCII string range");
    }
    if raw_hi == 0 {
        return proptest::strategy::Just(String::new()).boxed();
    }
    // Reject lower bounds whose shrink-tree buffer cannot fit in a Rust allocation
    // (including `usize::MAX`, where `proptest::collection::SizeRange` also overflows).
    if core::alloc::Layout::array::<proptest::sample::SelectValueTree<char>>(lo).is_err() {
        return rejecting_strategy("string length too great to draw");
    }
    let pool: Vec<char> = ('a'..='z').collect();
    if lo == raw_hi {
        return proptest::collection::vec(proptest::sample::select(pool), lo..=lo)
            .prop_map(|chars| chars.into_iter().collect::<String>())
            .boxed();
    }
    let (span_hi, hi) = len_window(lo, raw_hi);
    let mid = lo.midpoint(span_hi);
    let mut edges = alloc::vec![lo, span_hi, mid];
    if hi > span_hi && hi <= MAX_STR_EXACT_UPPER {
        edges.push(hi);
    }
    let window = proptest::prop_oneof![
        2 => proptest::sample::select(edges),
        6 => lo..=span_hi,
    ];
    let lens = ranks_in_order(lo, len_starts(window.boxed(), span_hi, hi));
    PrefixVecStrategy { lens, items: proptest::sample::select(pool), min_len: lo }
        .prop_map(|chars| chars.into_iter().collect::<String>())
        .boxed()
}

// Compare after domain construction: different raw strings can normalize
// to the same value. Keep the original tree for both draws and rollback.
#[derive(Debug)]
struct VisibleString<T>(T);

impl<S: Strategy> Strategy for VisibleString<S>
where
    S::Value: DomainType<Raw = String>,
{
    type Tree = VisibleString<S::Tree>;
    type Value = S::Value;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.0.new_tree(runner).map(VisibleString)
    }
}

impl<T: ValueTree> VisibleString<T>
where
    T::Value: DomainType<Raw = String>,
{
    fn advance(&mut self, step: fn(&mut T) -> bool) -> bool {
        let previous = self.current();
        while step(&mut self.0) {
            if self.current().as_inner() != previous.as_inner() {
                return true;
            }
        }
        false
    }
}

impl<T: ValueTree> ValueTree for VisibleString<T>
where
    T::Value: DomainType<Raw = String>,
{
    type Value = T::Value;

    fn current(&self) -> T::Value {
        self.0.current()
    }

    fn simplify(&mut self) -> bool {
        self.advance(T::simplify)
    }

    fn complicate(&mut self) -> bool {
        self.advance(T::complicate)
    }
}

fn string_samples<D>(hint: &StrSampleHint, reason: &'static str) -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
{
    let raw = raw_str_strategy_with_hint(&D::schema(), hint);
    VisibleString(raw.prop_filter_map(reason, |s| D::try_new(s).ok())).boxed()
}

/// Boundary-biased constructive `proptest` strategy for any string
/// [`DomainType`] whose [`Schema`] is a non-opaque `Schema::Str`.
pub fn str_domain_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
{
    string_samples::<D>(&D::__str_sample_hint(), "admissible string")
}

fn ensure_trimmed(mut hint: StrSampleHint, trimmed: bool) -> StrSampleHint {
    if trimmed && hint.trim_mode == StrTrimMode::None {
        hint.trim_mode = StrTrimMode::Unicode;
    }
    hint
}

/// Boundary-biased constructive `proptest` strategy for trimmed string
/// [`DomainType`]s (`normalize(trim | trim_ascii)`): keeps interior whitespace
/// in the sampled state space while drawing non-whitespace characters at both
/// endpoints for zero rejection overhead.
pub fn str_domain_strategy_trimmed<D>() -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
{
    let hint = ensure_trimmed(D::__str_sample_hint(), true);
    string_samples::<D>(&hint, "admissible trimmed string")
}

/// Boundary-biased constructive `proptest` strategy for any string
/// [`DomainType`] whose predicate implements [`PredicateSchema<String>`],
/// combining [`DomainType::schema`] with [`StrSampleHint`] (path, discrete byte
/// lengths, non-ASCII literals, and exact trim mode) for zero-rejection
/// sampling.
pub fn str_domain_strategy_from_pred<D>(trimmed: bool) -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
    D::Predicate: PredicateSchema<String>,
{
    let hint =
        ensure_trimmed(<D::Predicate as PredicateSchema<String>>::__str_sample_hint(), trimmed);
    string_samples::<D>(&hint, "admissible string")
}

fn intersect_discrete_lens(pred_lens: Option<Vec<usize>>, caller_lens: &[usize]) -> Vec<usize> {
    match pred_lens {
        Some(existing) => caller_lens.iter().copied().filter(|l| existing.contains(l)).collect(),
        None => caller_lens.to_vec(),
    }
}

/// Constructive `proptest` strategy for string domains with discrete allowed
/// byte lengths (e.g. `bytes(40 | 64)`), sampling uniformly across `lens` with
/// zero length-rejection overhead while preserving predicate sampling hints
/// including trim mode.
pub fn str_domain_strategy_with_lens<D>(lens: &'static [usize]) -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
    D::Predicate: PredicateSchema<String>,
{
    let mut hint = <D::Predicate as PredicateSchema<String>>::__str_sample_hint();
    hint.discrete_byte_lens = Some(intersect_discrete_lens(hint.discrete_byte_lens, lens));
    string_samples::<D>(&hint, "admissible discrete-length string")
}

/// Boundary-biased constructive `proptest` strategy for
/// [`crate::primitive::NormalRelativePath`] domains, honoring length,
/// character-set, trim mode, and non-ASCII literal hints from
/// [`DomainType::schema`] and [`PredicateSchema`] with zero rejections.
pub fn normal_relative_path_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
    D::Predicate: PredicateSchema<String>,
{
    let mut hint = <D::Predicate as PredicateSchema<String>>::__str_sample_hint();
    hint.is_normal_relative_path = true;
    string_samples::<D>(&hint, "admissible normal relative path")
}

/// Constructive `proptest` strategy for
/// [`crate::primitive::NormalRelativePath`] domains with discrete allowed byte
/// lengths (e.g. `normal_relative_path, bytes(8 | 16)`), honoring predicate
/// hints including trim mode with zero rejections.
pub fn normal_relative_path_strategy_with_lens<D>(lens: &'static [usize]) -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
    D::Predicate: PredicateSchema<String>,
{
    let mut hint = <D::Predicate as PredicateSchema<String>>::__str_sample_hint();
    hint.is_normal_relative_path = true;
    hint.discrete_byte_lens = Some(intersect_discrete_lens(hint.discrete_byte_lens, lens));
    string_samples::<D>(&hint, "admissible discrete-length normal relative path")
}

/// Constructive `proptest` strategy for any [`ClosedSet`] enum.
pub fn closed_set_strategy<C: ClosedSet + core::fmt::Debug + 'static>() -> BoxedStrategy<C> {
    proptest::sample::select(C::members().to_vec()).boxed()
}

/// Boundary-biased constructive `proptest` strategy for any `Duration`
/// [`DomainType`] within `min_nanos..=max_nanos`.
pub fn duration_domain_strategy<D>(min_nanos: u128, max_nanos: u128) -> BoxedStrategy<D>
where
    D: DomainType<Raw = Duration> + core::fmt::Debug + 'static,
{
    let hi = max_nanos.min(DURATION_MAX_NANOS);
    if min_nanos > hi {
        return rejecting_strategy("empty duration interval");
    }
    let lo = min_nanos;
    let mid = lo.midpoint(hi);
    let near_lo = lo.saturating_add(1).min(hi);
    let near_hi = hi.saturating_sub(1).max(lo);
    let local_hi = lo.saturating_add(86_400_000_000_000).min(hi);
    proptest::prop_oneof![
        2 => proptest::sample::select(alloc::vec![lo, hi, mid, near_lo, near_hi]),
        3 => lo..=local_hi,
        3 => lo..=hi,
    ]
    .prop_ind_flat_map(move |start| {
        FromTree(proptest::num::u128::BinarySearch::new_above(lo, start))
    })
    .prop_filter_map("admissible duration", |nanos| D::try_new(nanos_to_duration(nanos)).ok())
    .boxed()
}

/// Sealed helper providing boundary-biased finite and ranged `proptest`
/// strategies for IEEE-754 floating-point carriers (`f32` and `f64`).
pub trait FloatSample: FloatCarrier + 'static {
    /// Boundary-biased strategy producing finite values of `Self`.
    fn finite_strategy() -> BoxedStrategy<Self>;

    /// Boundary-biased strategy producing finite values in `[min, max]`.
    fn range_strategy(min: f64, max: f64) -> BoxedStrategy<Self>;
}

impl FloatSample for f32 {
    fn finite_strategy() -> BoxedStrategy<Self> {
        let normal = proptest::num::f32::POSITIVE
            | proptest::num::f32::NEGATIVE
            | proptest::num::f32::NORMAL
            | proptest::num::f32::SUBNORMAL
            | proptest::num::f32::ZERO;
        proptest::prop_oneof![
            2 => proptest::sample::select(alloc::vec![
                0.0_f32,
                1.0_f32,
                -1.0_f32,
                Self::MIN_POSITIVE,
                -Self::MIN_POSITIVE,
                Self::MIN,
                Self::MAX,
            ]),
            6 => normal,
        ]
        .prop_ind_flat_map(|start| {
            FromTree(proptest::num::u32::BinarySearch::new_above(0, start.abs().to_bits()))
                .prop_map(move |magnitude| {
                    if magnitude == 0 {
                        0.0_f32
                    } else {
                        Self::from_bits(magnitude).copysign(start)
                    }
                })
        })
        .boxed()
    }

    fn range_strategy(min: f64, max: f64) -> BoxedStrategy<Self> {
        let (lo, hi) = f32_inward_bounds(min, max);
        if lo > hi {
            return rejecting_strategy("empty finite f32 interval");
        }
        if hi <= lo {
            let singleton = if lo == 0.0_f32 { 0.0_f32 } else { lo };
            return proptest::strategy::Just(singleton).boxed();
        }
        let mid = lo.midpoint(hi);
        let mut edges = alloc::vec![lo, hi, mid];
        for special in [0.0_f32, Self::from_bits(1), Self::from_bits(0x8000_0001)] {
            if (lo..=hi).contains(&special) {
                edges.push(special);
            }
        }
        // Finite magnitudes are ordered identically to their unsigned bit patterns.
        let least = 0.0_f32.clamp(lo, hi).abs().to_bits();
        proptest::prop_oneof![
            2 => proptest::sample::select(edges),
            6 => lo..=hi,
        ]
        .prop_ind_flat_map(move |start| {
            FromTree(proptest::num::u32::BinarySearch::new_above(least, start.abs().to_bits()))
                .prop_map(move |magnitude| {
                    if magnitude == 0 {
                        0.0_f32
                    } else {
                        Self::from_bits(magnitude).copysign(start)
                    }
                })
        })
        .boxed()
    }
}

impl FloatSample for f64 {
    fn finite_strategy() -> BoxedStrategy<Self> {
        let normal = proptest::num::f64::POSITIVE
            | proptest::num::f64::NEGATIVE
            | proptest::num::f64::NORMAL
            | proptest::num::f64::SUBNORMAL
            | proptest::num::f64::ZERO;
        proptest::prop_oneof![
            2 => proptest::sample::select(alloc::vec![
                0.0_f64,
                1.0_f64,
                -1.0_f64,
                Self::MIN_POSITIVE,
                -Self::MIN_POSITIVE,
                Self::MIN,
                Self::MAX,
            ]),
            6 => normal,
        ]
        .prop_ind_flat_map(|start| {
            FromTree(proptest::num::u64::BinarySearch::new_above(0, start.abs().to_bits()))
                .prop_map(move |magnitude| {
                    if magnitude == 0 {
                        0.0_f64
                    } else {
                        Self::from_bits(magnitude).copysign(start)
                    }
                })
        })
        .boxed()
    }

    fn range_strategy(min: f64, max: f64) -> BoxedStrategy<Self> {
        if min.is_nan() || max.is_nan() || min > max {
            return rejecting_strategy("empty finite f64 interval");
        }
        let lo = min.max(Self::MIN);
        let hi = max.min(Self::MAX);
        if lo > hi {
            return rejecting_strategy("empty finite f64 interval");
        }
        if hi <= lo {
            let singleton = if lo == 0.0_f64 { 0.0_f64 } else { lo };
            return proptest::strategy::Just(singleton).boxed();
        }
        let mid = lo.midpoint(hi);
        let mut edges = alloc::vec![lo, hi, mid];
        for special in [0.0_f64, Self::from_bits(1), Self::from_bits(0x8000_0000_0000_0001)] {
            if (lo..=hi).contains(&special) {
                edges.push(special);
            }
        }
        // Finite magnitudes are ordered identically to their unsigned bit patterns.
        let least = 0.0_f64.clamp(lo, hi).abs().to_bits();
        proptest::prop_oneof![
            2 => proptest::sample::select(edges),
            6 => lo..=hi,
        ]
        .prop_ind_flat_map(move |start| {
            FromTree(proptest::num::u64::BinarySearch::new_above(least, start.abs().to_bits()))
                .prop_map(move |magnitude| {
                    if magnitude == 0 {
                        0.0_f64
                    } else {
                        Self::from_bits(magnitude).copysign(start)
                    }
                })
        })
        .boxed()
    }
}

/// Boundary-biased constructive `proptest` strategy for any finite
/// floating-point [`DomainType`] (`f32` or `f64`).
pub fn float_finite_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType + core::fmt::Debug + 'static,
    D::Raw: FloatSample,
{
    D::Raw::finite_strategy()
        .prop_filter_map("admissible finite float", |v| D::try_new(v).ok())
        .boxed()
}

/// Boundary-biased constructive `proptest` strategy for any ranged
/// floating-point [`DomainType`] bounded by exact rationals
/// `(min_num / min_den)..=(max_num / max_den)`.
pub fn float_range_strategy<D>(
    min_num: i64,
    min_den: u64,
    max_num: i64,
    max_den: u64,
) -> BoxedStrategy<D>
where
    D: DomainType + core::fmt::Debug + 'static,
    D::Raw: FloatSample,
{
    let (Some(min_d), Some(max_d)) =
        (core::num::NonZeroU64::new(min_den), core::num::NonZeroU64::new(max_den))
    else {
        return rejecting_strategy("zero denominator in rational float interval");
    };
    if i128::from(min_num) * i128::from(max_den) > i128::from(max_num) * i128::from(min_den) {
        return rejecting_strategy("inverted rational float interval");
    }
    let min = crate::boundary::float::rational_to_f64_exact(min_num, min_d);
    let max = crate::boundary::float::rational_to_f64_exact(max_num, max_d);
    D::Raw::range_strategy(min, max)
        .prop_filter_map("admissible ranged float", |v| D::try_new(v).ok())
        .boxed()
}

#[cfg(feature = "decimal")]
fn decimal_scale_bounds(
    min_mant: i128,
    min_scale: u32,
    max_mant: i128,
    max_scale: u32,
    s: u32,
) -> Option<(i128, i128)> {
    const MAX_96: i128 = (1_i128 << 96) - 1;
    let lo = if s >= min_scale {
        let mul = 10_i128.saturating_pow(s - min_scale);
        let v = min_mant.saturating_mul(mul);
        if v > MAX_96 {
            return None;
        }
        v.max(-MAX_96)
    } else if let Some(div) = 10_i128.checked_pow(min_scale - s) {
        let q = min_mant / div;
        let ceil = if min_mant % div > 0 { q + 1 } else { q };
        ceil.max(-MAX_96)
    } else {
        i128::from(min_mant > 0)
    };
    let hi = if s >= max_scale {
        let mul = 10_i128.saturating_pow(s - max_scale);
        let v = max_mant.saturating_mul(mul);
        if v < -MAX_96 {
            return None;
        }
        v.min(MAX_96)
    } else if let Some(div) = 10_i128.checked_pow(max_scale - s) {
        let q = max_mant / div;
        let floor = if max_mant % div < 0 { q - 1 } else { q };
        floor.min(MAX_96)
    } else {
        -i128::from(max_mant < 0)
    };
    (lo <= hi).then_some((lo, hi))
}

#[cfg(feature = "decimal")]
fn decimal_range_raw_strategy(
    min_mant: i128,
    min_scale: u32,
    max_mant: i128,
    max_scale: u32,
    max_allowed_scale: u32,
) -> BoxedStrategy<rust_decimal::Decimal> {
    use rust_decimal::Decimal;

    const MAX_96_TENTH: u128 = ((1_u128 << 96) - 1) / 10;

    let allowed_s = max_allowed_scale.min(28);
    let inhabited: Vec<(u32, i128, i128)> = (0..=allowed_s)
        .filter_map(|s| {
            decimal_scale_bounds(min_mant, min_scale, max_mant, max_scale, s)
                .map(|(lo, hi)| (s, lo, hi))
        })
        .collect();
    if inhabited.is_empty() {
        return rejecting_strategy("empty decimal grid within max_allowed_scale");
    }
    proptest::sample::select(inhabited)
        .no_shrink()
        .prop_flat_map(|(s, lo, hi)| {
            let mid = lo.wrapping_add_unsigned(hi.abs_diff(lo) / 2);
            let near_lo = lo.saturating_add(1).min(hi);
            let near_hi = hi.saturating_sub(1).max(lo);
            let mut edges = alloc::vec![lo, hi, mid, near_lo, near_hi];
            if (lo..=hi).contains(&0) {
                edges.push(0);
            }
            let small_lo = lo.max(-1_000_000);
            let small_hi = hi.min(1_000_000);
            let small_strat = if small_lo <= small_hi { small_lo..=small_hi } else { lo..=hi };
            let mant_strat = proptest::prop_oneof![
                2 => proptest::sample::select(edges),
                3 => small_strat,
                3 => lo..=hi,
            ];
            let mant_strat = ints_in_order(mant_strat, move |_| 0_i128.clamp(lo, hi));
            // Optional representable trailing-zero padding shrinks back to `0` first,
            // then `scale` strips trailing zeros so reducing scale never alters the
            // numeric value or replaces a smaller failure.
            let pad_strat = proptest::prop_oneof![
                1 => proptest::strategy::Just(0_u32),
                1 => 0_u32..=(28 - s),
            ];
            let scale = FromTree(proptest::num::u32::BinarySearch::new(s));
            (mant_strat, pad_strat, scale).prop_map(move |(mut m, pad, target)| {
                let mut scale = s;
                if pad > 0 {
                    let mut rem = pad;
                    while rem > 0 && m.unsigned_abs() <= MAX_96_TENTH {
                        m *= 10;
                        scale += 1;
                        rem -= 1;
                    }
                } else {
                    while scale > target && m % 10 == 0 {
                        m /= 10;
                        scale -= 1;
                    }
                }
                Decimal::from_i128_with_scale(m, scale)
            })
        })
        .boxed()
}

/// Boundary-biased constructive `proptest` strategy for any
/// `rust_decimal::Decimal` [`DomainType`] within inclusive fixed-point bounds
/// and maximum fractional scale `max_allowed_scale`.
#[cfg(feature = "decimal")]
pub fn decimal_domain_strategy<D>(
    min_mant: i128,
    min_scale: u32,
    max_mant: i128,
    max_scale: u32,
    max_allowed_scale: u32,
) -> BoxedStrategy<D>
where
    D: DomainType<Raw = rust_decimal::Decimal> + core::fmt::Debug + 'static,
{
    decimal_range_raw_strategy(min_mant, min_scale, max_mant, max_scale, max_allowed_scale)
        .prop_filter_map("admissible decimal", |d| D::try_new(d).ok())
        .boxed()
}

/// Boundary-biased constructive `proptest` strategy for `chrono::NaiveDate`
/// values within inclusive CE day bounds `min_days..=max_days`.
#[cfg(feature = "chrono")]
pub fn date_range_strategy(min_days: i32, max_days: i32) -> BoxedStrategy<chrono::NaiveDate> {
    use chrono::{Datelike, NaiveDate};

    let min_ce = NaiveDate::MIN.num_days_from_ce();
    let max_ce = NaiveDate::MAX.num_days_from_ce();
    let lo = min_days.max(min_ce);
    let hi = max_days.min(max_ce);
    if lo > hi {
        return rejecting_strategy("empty NaiveDate interval");
    }
    if lo == hi {
        return proptest::strategy::Just(lo)
            .prop_filter_map("admissible NaiveDate", NaiveDate::from_num_days_from_ce_opt)
            .boxed();
    }
    let mid = lo.wrapping_add_unsigned(hi.abs_diff(lo) / 2);
    let near_lo = lo.saturating_add(1).min(hi);
    let near_hi = hi.saturating_sub(1).max(lo);
    let local_lo_hi = lo.saturating_add(36_500).min(hi);
    let local_hi_lo = hi.saturating_sub(36_500).max(lo);
    let starts = proptest::prop_oneof![
        2 => proptest::sample::select(alloc::vec![lo, hi, mid, near_lo, near_hi]),
        2 => lo..=local_lo_hi,
        2 => local_hi_lo..=hi,
        4 => lo..=hi,
    ];
    let nearest = i128::from(0.clamp(lo, hi));
    ints_in_order(starts.prop_map(i128::from), move |_| nearest)
        .prop_filter_map("admissible NaiveDate", |days| {
            i32::try_from(days).ok().and_then(NaiveDate::from_num_days_from_ce_opt)
        })
        .boxed()
}

/// Boundary-biased constructive `proptest` strategy for `chrono::NaiveDate`
/// [`DomainType`]s within inclusive CE day bounds `min_days..=max_days`.
#[cfg(feature = "chrono")]
pub fn date_domain_strategy<D>(min_days: i32, max_days: i32) -> BoxedStrategy<D>
where
    D: DomainType<Raw = chrono::NaiveDate> + core::fmt::Debug + 'static,
{
    date_range_strategy(min_days, max_days)
        .prop_filter_map("admissible NaiveDate domain", |d| D::try_new(d).ok())
        .boxed()
}

/// Constructive `proptest` strategy for RFC 9562 versioned UUID [`DomainType`]s
/// stamping exact version nibble `V` and RFC 4122/9562 variant bits (`10xx`)
/// with zero rejections.
#[cfg(feature = "uuid")]
pub fn uuid_version_strategy<D, const V: u8>() -> BoxedStrategy<D>
where
    D: DomainType<Raw = uuid::Uuid> + core::fmt::Debug + 'static,
{
    crate::kernel::force_gate::<crate::boundary::uuid::UuidVersionGate<V>>();
    proptest::arbitrary::any::<[u8; 16]>()
        .prop_filter_map("admissible RFC 9562 UUID", |mut bytes| {
            bytes[6] = (bytes[6] & 0x0f) | (V << 4);
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            D::try_new(uuid::Uuid::from_bytes(bytes)).ok()
        })
        .boxed()
}

#[cfg(feature = "url")]
fn http_url_raw_strategy() -> BoxedStrategy<url::Url> {
    let scheme = proptest::sample::select(alloc::vec!["http", "https"]);
    let host = proptest::sample::select(alloc::vec![
        "a.io",
        "example.com",
        "api.service-1.example.org",
        "foo.example",
        "127.0.0.1",
        "[::1]",
    ]);
    let port = proptest::sample::select(alloc::vec!["", "", ":8080", ":65535"]);
    let query = proptest::sample::select(alloc::vec!["", "", "?a=b", "?x=1&y=2"]);
    let seg_chars: Vec<char> = ('a'..='z').chain('0'..='9').chain(['-', '_']).collect();
    let seg = proptest::collection::vec(proptest::sample::select(seg_chars), 1..=8)
        .prop_map(|cs| cs.into_iter().collect::<String>());
    let path = proptest::prop_oneof![
        1 => proptest::strategy::Just(String::new()),
        1 => proptest::strategy::Just(String::from("/")),
        4 => proptest::collection::vec(seg, 1..=3).prop_map(|segs| {
            let mut out = String::from("/");
            out.push_str(&segs.join("/"));
            out
        }),
        1 => (1..=2000usize).prop_map(|len| alloc::format!("/{}", "x".repeat(len))),
    ];
    // Even the longest authority, path, and query stay within the 2,048-byte cap.
    (scheme, host, port, path, query)
        .prop_filter_map("admissible raw http url", |(sc, h, port, p, q)| {
            let raw = alloc::format!("{sc}://{h}{port}{p}{q}");
            crate::boundary::url::parse_http_url(&raw).ok().map(Refined::into_inner)
        })
        .boxed()
}

/// Constructive `proptest` strategy for hardened HTTP/HTTPS URL [`DomainType`]s
/// with zero rejections.
#[cfg(feature = "url")]
pub fn http_url_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType<Raw = url::Url> + core::fmt::Debug + 'static,
{
    http_url_raw_strategy().prop_filter_map("admissible http url", |u| D::try_new(u).ok()).boxed()
}

// Each generated model draw owns one frame until new_tree returns or unwinds.
// Compare live runner addresses only, so nested runners have separate budgets.
extern crate std;

const LEAF_PROBE_RECURSED: &str = "verin internal leaf probe recursed";

struct Frame {
    runner: *const TestRunner,
    model: core::any::TypeId,
    draws: usize,
    repeats: usize,
    limited: bool,
    probe_leaf: bool,
}

std::thread_local! {
    static PATH: core::cell::RefCell<Vec<Frame>> = const { core::cell::RefCell::new(Vec::new()) };
}

struct LeafProbe {
    idx: usize,
    prev: bool,
}

impl Drop for LeafProbe {
    fn drop(&mut self) {
        PATH.with_borrow_mut(|path| {
            path[self.idx].probe_leaf = self.prev;
        });
    }
}

fn enter_limited_probe(runner: &TestRunner) -> Option<LeafProbe> {
    PATH.with_borrow_mut(|path| {
        let (idx, frame) =
            path.iter_mut().enumerate().rev().find(|(_, f)| core::ptr::eq(f.runner, runner))?;
        if !frame.limited {
            return None;
        }
        let prev = frame.probe_leaf;
        frame.probe_leaf = true;
        Some(LeafProbe { idx, prev })
    })
}

fn is_probe_err(err: &Reason) -> bool {
    err.message() == LEAF_PROBE_RECURSED
}

struct Draw;

impl Draw {
    fn enter(runner: &TestRunner, model: core::any::TypeId, name: &str) -> Result<Self, Reason> {
        PATH.with_borrow_mut(|path| {
            let mut active = path.iter_mut().filter(|f| core::ptr::eq(f.runner, runner));
            let mut limited = false;
            if let Some(root) = active.next() {
                let mut depth = usize::from(root.model == model);
                let mut probing = root.probe_leaf;
                for frame in active {
                    depth += usize::from(frame.model == model);
                    probing |= frame.probe_leaf;
                }
                if depth > 0 && probing {
                    return Err(Reason::from(LEAF_PROBE_RECURSED));
                }
                // A handwritten chain of nine levels may still finish. Stop only
                // if models under this root also repeated 32 times.
                if depth >= 8 && root.draws >= 32 {
                    return Err(Reason::from(alloc::format!(
                        "recursive model `{name}` reached the recursion limit. Use #[verin::model(no_proptest)] and a custom strategy"
                    )));
                }
                if depth > 0 {
                    root.draws += 1;
                    limited = depth >= 4 || root.repeats >= 8;
                    root.repeats += usize::from(!limited);
                }
            }
            path.push(Frame { runner, model, draws: 0, repeats: 0, limited, probe_leaf: false });
            Ok(Self)
        })
    }
}

impl Drop for Draw {
    fn drop(&mut self) {
        PATH.with_borrow_mut(|path| {
            path.pop();
        });
    }
}

#[derive(Debug)]
struct Model<S>(S);

impl<S: Strategy<Value: 'static>> Strategy for Model<S> {
    type Tree = S::Tree;
    type Value = S::Value;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        let _draw = Draw::enter(
            runner,
            core::any::TypeId::of::<S::Value>(),
            core::any::type_name::<S::Value>(),
        )?;
        self.0.new_tree(runner)
    }
}

/// Track recursive draws of the generated model on this runner.
#[doc(hidden)]
pub fn model_strategy<S: Strategy<Value: 'static> + 'static>(
    strategy: S,
) -> BoxedStrategy<S::Value> {
    Model(strategy).boxed()
}

#[derive(Debug)]
struct WithLeaf<T>(BoxedStrategy<T>, usize, fn(usize) -> T);

impl<T: core::fmt::Debug + 'static> Strategy for WithLeaf<T> {
    type Tree = <BoxedStrategy<T> as Strategy>::Tree;
    type Value = T;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        let limited = PATH.with_borrow(|path| {
            path.iter().rev().find(|f| core::ptr::eq(f.runner, runner)).is_some_and(|f| f.limited)
        });
        if limited {
            proptest::strategy::Just(self.1).prop_map(self.2).boxed().new_tree(runner)
        } else {
            self.0.new_tree(runner)
        }
    }
}

fn optional<T: Default + core::fmt::Debug + 'static>(
    strategy: BoxedStrategy<T>,
    min_len: usize,
) -> BoxedStrategy<T> {
    if min_len == 0 { WithLeaf(strategy, 0, |_| T::default()).boxed() } else { strategy }
}

// The expansion knows the concrete type, even through aliases. Dispatch runs
// through UFCS helpers and `Index<()>` witnesses so caller blanket traits
// cannot intercept generated calls.
#[doc(hidden)]
pub struct ModelField<T>(core::marker::PhantomData<fn() -> T>);

impl<T> ModelField<T> {
    /// Select a strategy for this field or element type.
    pub const SELECT: Self = Self(core::marker::PhantomData);

    /// Select a strategy for the field borrowed by `_field`, inferring its
    /// concrete Rust type even through aliases or shadowed names.
    #[must_use]
    pub const fn of_field<M>(_field: fn(&M) -> &T) -> Self {
        Self::SELECT
    }

    /// Dispatch carrier for the element type of a sequence carrier.
    #[must_use]
    pub const fn elem(&self) -> ModelField<T::Elem>
    where
        T: crate::primitive::SeqCarrier,
    {
        ModelField::SELECT
    }

    /// Dispatch carrier for the key type of a map carrier.
    #[must_use]
    pub const fn key(&self) -> ModelField<T::Key>
    where
        T: crate::primitive::MapCarrier,
    {
        ModelField::SELECT
    }

    /// Dispatch carrier for the value type of a map carrier.
    #[must_use]
    pub const fn val(&self) -> ModelField<T::Value>
    where
        T: crate::primitive::MapCarrier,
    {
        ModelField::SELECT
    }
}

// A leaf needs no random draws. Total maps can compose these through
// aliases and any number of nested maps without inspecting macro tokens.
#[doc(hidden)]
pub trait ModelLeaf {
    /// Construct a value without drawing a child.
    fn leaf() -> Self;
}

impl<T> ModelLeaf for Option<T> {
    fn leaf() -> Self {
        None
    }
}

impl<T: ModelLeaf> ModelLeaf for Box<T> {
    fn leaf() -> Self {
        Self::new(T::leaf())
    }
}

impl<T> ModelLeaf for Box<[T]> {
    fn leaf() -> Self {
        Vec::new().into_boxed_slice()
    }
}

impl<K, V> ModelLeaf for BTreeMap<K, V> {
    fn leaf() -> Self {
        Self::new()
    }
}

impl<T> ModelLeaf for alloc::collections::BTreeSet<T> {
    fn leaf() -> Self {
        Self::new()
    }
}

impl<B> ModelLeaf for alloc::borrow::Cow<'_, B>
where
    B: ?Sized + alloc::borrow::ToOwned,
    B::Owned: ModelLeaf,
{
    fn leaf() -> Self {
        Self::Owned(B::Owned::leaf())
    }
}

impl<T: ModelLeaf, const N: usize> ModelLeaf for [T; N] {
    fn leaf() -> Self {
        core::array::from_fn(|_| T::leaf())
    }
}

impl<T> ModelLeaf for Vec<T> {
    fn leaf() -> Self {
        Self::new()
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: ModelLeaf> ModelLeaf for TotalMap<K, V> {
    fn leaf() -> Self {
        Self::from_ordered_values((0..K::COUNT).map(|_| V::leaf()).collect())
    }
}

#[derive(Debug)]
struct Child<T: Arbitrary>(core::cell::OnceCell<T::Strategy>);

fn child<T: Arbitrary>() -> alloc::rc::Rc<Child<T>> {
    alloc::rc::Rc::new(Child(core::cell::OnceCell::new()))
}

impl<T: Arbitrary> Child<T> {
    fn strategy(&self) -> &T::Strategy {
        self.0.get_or_init(proptest::arbitrary::any::<T>)
    }
}

impl<T: Arbitrary> Strategy for Child<T> {
    type Tree = <T::Strategy as Strategy>::Tree;
    type Value = T;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.strategy().new_tree(runner)
    }
}

struct LazyStrategy<F, S> {
    init: F,
    cell: core::cell::OnceCell<S>,
}

impl<F, S> core::fmt::Debug for LazyStrategy<F, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("LazyStrategy")
    }
}

impl<F: Fn() -> S, S> LazyStrategy<F, S> {
    fn new(init: F) -> alloc::rc::Rc<Self> {
        alloc::rc::Rc::new(Self { init, cell: core::cell::OnceCell::new() })
    }

    fn strategy(&self) -> &S {
        self.cell.get_or_init(&self.init)
    }
}

impl<F: Fn() -> S, S: Strategy> Strategy for LazyStrategy<F, S> {
    type Tree = S::Tree;
    type Value = S::Value;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.strategy().new_tree(runner)
    }
}

enum LazyResultTree<TT, ET> {
    Ok(TT),
    Err(ET),
}

impl<TT: ValueTree, ET: ValueTree> ValueTree for LazyResultTree<TT, ET> {
    type Value = Result<TT::Value, ET::Value>;

    fn current(&self) -> Self::Value {
        match self {
            Self::Ok(tree) => Ok(tree.current()),
            Self::Err(tree) => Err(tree.current()),
        }
    }

    fn simplify(&mut self) -> bool {
        match self {
            Self::Ok(tree) => tree.simplify(),
            Self::Err(tree) => tree.simplify(),
        }
    }

    fn complicate(&mut self) -> bool {
        match self {
            Self::Ok(tree) => tree.complicate(),
            Self::Err(tree) => tree.complicate(),
        }
    }
}

#[derive(Debug)]
struct LazyResultStrategy<S1, S2> {
    ok: S1,
    err: S2,
}

impl<S1: Strategy, S2: Strategy> LazyResultStrategy<S1, S2> {
    fn draw_arm(
        &self,
        draw_ok: bool,
        runner: &mut TestRunner,
    ) -> Result<LazyResultTree<S1::Tree, S2::Tree>, Reason> {
        if draw_ok {
            self.ok.new_tree(runner).map(LazyResultTree::Ok)
        } else {
            self.err.new_tree(runner).map(LazyResultTree::Err)
        }
    }
}

impl<S1: Strategy, S2: Strategy> Strategy for LazyResultStrategy<S1, S2> {
    type Tree = LazyResultTree<S1::Tree, S2::Tree>;
    type Value = Result<S1::Value, S2::Value>;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        let prefer_ok = proptest::num::sample_uniform_incl(runner, 0_usize, 1) == 0;
        let Some(probe) = enter_limited_probe(runner) else {
            return self.draw_arm(prefer_ok, runner);
        };
        match self.draw_arm(prefer_ok, runner) {
            Ok(tree) => Ok(tree),
            Err(err) if is_probe_err(&err) => match self.draw_arm(!prefer_ok, runner) {
                Ok(tree) => Ok(tree),
                Err(other) if is_probe_err(&other) => {
                    drop(probe);
                    self.draw_arm(prefer_ok, runner)
                }
                Err(other) => Err(other),
            },
            Err(err) => Err(err),
        }
    }
}

/// Defer building both `Result` arm strategies until drawn, probe a
/// non-recursive arm when the active recursion budget is limited, and preserve
/// the drawn arm while shrinking.
#[doc(hidden)]
pub fn lazy_result_strategy<T, E>(
    ok: impl Fn() -> BoxedStrategy<T> + 'static,
    err: impl Fn() -> BoxedStrategy<E> + 'static,
) -> BoxedStrategy<Result<T, E>>
where
    T: core::fmt::Debug + 'static,
    E: core::fmt::Debug + 'static,
{
    LazyResultStrategy { ok: LazyStrategy::new(ok), err: LazyStrategy::new(err) }.boxed()
}

/// Defer calling `proptest::arbitrary::any::<T>()` until drawn so recursive
/// model strategies never recurse eagerly while building.
#[doc(hidden)]
pub fn lazy_any<T: Arbitrary + 'static>() -> BoxedStrategy<T> {
    LazyStrategy::new(proptest::arbitrary::any::<T>).boxed()
}

#[derive(Debug)]
struct LazyArrayStrategy<S, const N: usize>(S);

struct LazyArrayTree<T, const N: usize> {
    trees: [T; N],
    cursor: usize,
    last: Option<usize>,
}

impl<S: Strategy, const N: usize> Strategy for LazyArrayStrategy<S, N> {
    type Tree = LazyArrayTree<S::Tree, N>;
    type Value = [S::Value; N];

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        let mut slots: [Option<S::Tree>; N] = [const { None }; N];
        for slot in &mut slots {
            *slot = Some(self.0.new_tree(runner)?);
        }
        Ok(LazyArrayTree { trees: slots.map(Option::unwrap), cursor: 0, last: None })
    }
}

impl<T: ValueTree, const N: usize> ValueTree for LazyArrayTree<T, N> {
    type Value = [T::Value; N];

    fn current(&self) -> Self::Value {
        core::array::from_fn(|idx| self.trees[idx].current())
    }

    fn simplify(&mut self) -> bool {
        while self.cursor < N {
            if self.trees[self.cursor].simplify() {
                self.last = Some(self.cursor);
                return true;
            }
            self.cursor += 1;
        }
        self.last = None;
        false
    }

    fn complicate(&mut self) -> bool {
        if let Some(idx) = self.last {
            let stepped = self.trees[idx].complicate();
            if !stepped {
                self.last = None;
            }
            stepped
        } else {
            false
        }
    }
}

/// Defer building the element strategy for fixed-size arrays `[T; N]` until
/// drawn.
#[doc(hidden)]
pub fn lazy_array_strategy<T, const N: usize>(
    item: impl Fn() -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<[T; N]>
where
    T: core::fmt::Debug + 'static,
{
    LazyArrayStrategy::<_, N>(LazyStrategy::new(item)).boxed()
}

/// Defer building the inner strategy for `Box<T>` until drawn.
#[doc(hidden)]
pub fn lazy_box_strategy<T: core::fmt::Debug + 'static>(
    inner: impl Fn() -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<Box<T>> {
    LazyStrategy::new(inner).prop_map(Box::new).boxed()
}

/// Defer building the owned strategy for `Cow<'static, B>` until drawn.
#[doc(hidden)]
pub fn lazy_cow_strategy<B>(
    owned: impl Fn() -> BoxedStrategy<B::Owned> + 'static,
) -> BoxedStrategy<alloc::borrow::Cow<'static, B>>
where
    B: ?Sized + alloc::borrow::ToOwned + core::fmt::Debug + 'static,
    B::Owned: core::fmt::Debug + 'static,
{
    LazyStrategy::new(owned).prop_map(alloc::borrow::Cow::Owned).boxed()
}

/// Length strategy for unconstrained `BTreeMap` / `BTreeSet` fields, honoring
/// `proptest::collection::SizeRange::default()` and clamping `bool` keys.
fn unconstrained_map_len_strategy(key_is_bool: bool) -> BoxedStrategy<usize> {
    let max_len = proptest::collection::SizeRange::default().end_incl();
    let capped = if key_is_bool { max_len.min(2) } else { max_len };
    (0..=capped).boxed()
}

/// Defer building key and value strategies for unconstrained `BTreeMap<K, V>`
/// and collapse to an empty map at the recursion limit.
#[doc(hidden)]
pub fn lazy_map_strategy<K, V>(
    key: impl Fn() -> BoxedStrategy<K> + 'static,
    val: impl Fn() -> BoxedStrategy<V> + 'static,
) -> BoxedStrategy<BTreeMap<K, V>>
where
    K: Ord + core::fmt::Debug + 'static,
    V: core::fmt::Debug + 'static,
{
    let len_strat = unconstrained_map_len_strategy(is_bool::<K>());
    WithLeaf(
        DistinctMapStrategy {
            len_strat,
            key_strat: LazyStrategy::new(key).boxed(),
            val_strat: LazyStrategy::new(val).boxed(),
            min_len: 0,
        }
        .boxed(),
        0,
        |_| BTreeMap::new(),
    )
    .boxed()
}

/// Defer building the inner strategy for `Option<T>` and yield `None` when
/// the active recursion depth limit is reached.
#[doc(hidden)]
pub fn lazy_option_strategy<T: core::fmt::Debug + 'static>(
    inner: impl Fn() -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<Option<T>> {
    WithLeaf(proptest::option::of(LazyStrategy::new(inner)).boxed(), 0, |_| None).boxed()
}

/// Defer building the element strategy for unconstrained `BTreeSet<T>` and
/// collapse to an empty set at the recursion limit.
#[doc(hidden)]
pub fn lazy_set_strategy<T>(
    item: impl Fn() -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<alloc::collections::BTreeSet<T>>
where
    T: Ord + core::fmt::Debug + 'static,
{
    let len_strat = unconstrained_map_len_strategy(is_bool::<T>());
    WithLeaf(
        DistinctMapStrategy {
            len_strat,
            key_strat: LazyStrategy::new(item).boxed(),
            val_strat: proptest::strategy::Just(()).boxed(),
            min_len: 0,
        }
        .prop_map(|map| map.into_keys().collect())
        .boxed(),
        0,
        |_| alloc::collections::BTreeSet::new(),
    )
    .boxed()
}

/// Defer building the value strategy for `TotalMap<K, V>` until drawn.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[doc(hidden)]
pub fn lazy_total_map_strategy<K, V>(
    val: impl Fn() -> BoxedStrategy<V> + 'static,
) -> BoxedStrategy<TotalMap<K, V>>
where
    K: ClosedSet + core::fmt::Debug + 'static,
    V: core::fmt::Debug + 'static,
{
    proptest::collection::vec(LazyStrategy::new(val), K::COUNT..=K::COUNT)
        .prop_map(TotalMap::from_ordered_values)
        .boxed()
}

/// Defer building the element strategy for `Vec<T>`, using proptest's default
/// `SizeRange` while collapsing to an empty vector at the recursion limit.
#[doc(hidden)]
pub fn lazy_vec_strategy<T: core::fmt::Debug + 'static>(
    item: impl Fn() -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<Vec<T>> {
    WithLeaf(
        proptest::collection::vec(
            LazyStrategy::new(item),
            proptest::collection::SizeRange::default(),
        )
        .boxed(),
        0,
        |_| Vec::new(),
    )
    .boxed()
}

/// Defer building the element strategy for `Box<[T]>` and collapse to an empty
/// boxed slice at the recursion limit.
#[doc(hidden)]
pub fn lazy_box_slice_strategy<T: core::fmt::Debug + 'static>(
    item: impl Fn() -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<Box<[T]>> {
    lazy_vec_strategy(item).prop_map(Vec::into_boxed_slice).boxed()
}

/// Recursion-aware strategy builder implemented for Verin primitives, domains,
/// models, and standard containers so `any::<Self>()` builds lazily and
/// collapses to leaves at the recursion limit.
#[doc(hidden)]
pub trait RecursiveField: Arbitrary + 'static {
    /// Construct a lazy, recursion-aware strategy for `Self`.
    fn recursive_strategy() -> BoxedStrategy<Self>;

    /// Return `true` when `Self`'s strategy is statically known to have an empty
    /// domain (used by length-bounded collections to choose length 0).
    #[must_use]
    fn is_known_empty() -> bool {
        false
    }
}

macro_rules! impl_recursive_leaf {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl RecursiveField for $ty {
                fn recursive_strategy() -> BoxedStrategy<Self> {
                    lazy_any::<Self>()
                }
            }
        )+
    };
}

impl_recursive_leaf!(
    (),
    bool,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    core::num::NonZeroI8,
    core::num::NonZeroI16,
    core::num::NonZeroI32,
    core::num::NonZeroI64,
    core::num::NonZeroI128,
    core::num::NonZeroIsize,
    core::num::NonZeroU8,
    core::num::NonZeroU16,
    core::num::NonZeroU32,
    core::num::NonZeroU64,
    core::num::NonZeroU128,
    core::num::NonZeroUsize,
    char,
    f32,
    f64,
    String,
    core::time::Duration,
    Box<str>,
);

impl<T: 'static> RecursiveField for core::marker::PhantomData<T> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_any::<Self>()
    }
}

impl<T: Value, P> RecursiveField for Refined<T, P>
where
    Self: Arbitrary<Strategy = RefinedStrategy<Self>> + 'static,
{
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_any::<Self>()
    }

    fn is_known_empty() -> bool {
        proptest::arbitrary::any::<Self>().empty
    }
}

impl<T: RecursiveField, const N: usize> RecursiveField for [T; N] {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_array_strategy::<T, N>(T::recursive_strategy)
    }
}

impl<K: RecursiveField + Ord, V: RecursiveField> RecursiveField for BTreeMap<K, V> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_map_strategy(K::recursive_strategy, V::recursive_strategy)
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet + core::fmt::Debug + 'static, V: RecursiveField> RecursiveField
    for TotalMap<K, V>
{
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_total_map_strategy::<K, V>(V::recursive_strategy)
    }
}

impl<T: RecursiveField> RecursiveField for Option<T> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_option_strategy(T::recursive_strategy)
    }
}

impl<T: RecursiveField, E: RecursiveField> RecursiveField for Result<T, E> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_result_strategy(T::recursive_strategy, E::recursive_strategy)
    }
}

impl<T: RecursiveField + Ord> RecursiveField for alloc::collections::BTreeSet<T> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_set_strategy(T::recursive_strategy)
    }
}

impl<T: RecursiveField> RecursiveField for Box<T> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_box_strategy(T::recursive_strategy)
    }
}

impl<T: RecursiveField> RecursiveField for Box<[T]> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_box_slice_strategy(T::recursive_strategy)
    }
}

impl<B: ?Sized + alloc::borrow::ToOwned + core::fmt::Debug + 'static> RecursiveField
    for alloc::borrow::Cow<'static, B>
where
    Self: Arbitrary,
    B::Owned: RecursiveField,
{
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_cow_strategy(B::Owned::recursive_strategy)
    }
}

macro_rules! impl_recursive_tuple {
    ($($ty:ident),+ $(,)?) => {
        impl<$($ty: RecursiveField),+> RecursiveField for ($($ty,)+) {
            fn recursive_strategy() -> BoxedStrategy<Self> {
                LazyStrategy::new(|| ($($ty::recursive_strategy(),)+)).boxed()
            }
        }
    };
}

impl_recursive_tuple!(T0, T1);
impl_recursive_tuple!(T0, T1, T2);
impl_recursive_tuple!(T0, T1, T2, T3);
impl_recursive_tuple!(T0, T1, T2, T3, T4);
impl_recursive_tuple!(T0, T1, T2, T3, T4, T5);
impl_recursive_tuple!(T0, T1, T2, T3, T4, T5, T6);
impl_recursive_tuple!(T0, T1, T2, T3, T4, T5, T6, T7);

impl<T: RecursiveField> RecursiveField for Vec<T> {
    fn recursive_strategy() -> BoxedStrategy<Self> {
        lazy_vec_strategy(T::recursive_strategy)
    }
}

/// Tag selecting leaf strategy resolution through [`field_on`].
#[doc(hidden)]
pub struct FieldLeaf;

type FieldWitnessMarker<Tag, T> = fn() -> (Tag, T);

/// Trait mapping a dispatch carrier and tag to an `Index<()>` matcher.
#[doc(hidden)]
pub trait FieldSelect<Tag> {
    /// Matcher resolved through `Index<()>` autoderef.
    type Output;

    /// Pair `self` with `tag`.
    fn field_on(&self, tag: Tag) -> Self::Output;
}

/// Bind a field carrier to `tag` without invoking an inherent method on the
/// carrier.
#[doc(hidden)]
#[must_use]
pub fn field_on<C: FieldSelect<Tag>, Tag>(carrier: &C, tag: Tag) -> C::Output {
    carrier.field_on(tag)
}

/// Execution contract for leaf witnesses produced by [`field_on`].
#[doc(hidden)]
pub trait FieldLeafRun {
    /// Strategy (or `()` for dead unmatched branches) returned for this leaf.
    type Out;

    /// Build the leaf strategy.
    fn run(&self) -> Self::Out;
}

/// Execute a leaf witness without invoking a method on caller-visible types.
#[doc(hidden)]
pub fn field_leaf<R: FieldLeafRun>(witness: &R) -> R::Out {
    witness.run()
}

/// Zero-sized placeholder passed to dead child closures when an AST-matched
/// container name is shadowed or unsized (`Box<str>`).
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct NoMatchField;

/// Witness returned by [`field_on`] for [`NoMatchField`].
#[doc(hidden)]
pub struct NoMatchFieldWitness<Tag>(core::marker::PhantomData<fn() -> Tag>);

impl<Tag> NoMatchFieldWitness<Tag> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<Tag> FieldSelect<Tag> for NoMatchField {
    type Output = NoMatchFieldWitness<Tag>;

    fn field_on(&self, _: Tag) -> Self::Output {
        NoMatchFieldWitness(core::marker::PhantomData)
    }
}

impl<Tag> core::ops::Index<()> for NoMatchFieldWitness<Tag> {
    type Output = Self;

    fn index(&self, (): ()) -> &Self::Output {
        &Self::INSTANCE
    }
}

impl FieldLeafRun for NoMatchFieldWitness<FieldLeaf> {
    type Out = ();

    fn run(&self) {}
}

/// Tag trait mapping a 1-closure container tag to its dead fallback closure arg.
#[doc(hidden)]
pub trait FieldTag {
    /// Fallback closure parameter type when the container tag does not match.
    type Fallback;
}

/// Tag trait for 2-closure containers (`BTreeMap`, `Result`).
#[doc(hidden)]
pub trait FieldTag2 {}

/// Execution contract for 1-closure container strategy witnesses.
#[doc(hidden)]
pub trait FieldRun1<R> {
    /// Child carrier passed to the 1-closure builder.
    type Arg;
    /// Strategy (or `()` for dead unmatched branches) produced by this witness.
    type Out;

    /// Build the container strategy from `f`.
    fn run(&self, f: impl Fn(Self::Arg) -> R + 'static) -> Self::Out;
}

/// Execute a 1-closure container witness without invoking caller-interceptable
/// methods.
#[doc(hidden)]
pub fn field_run<W: FieldRun1<R>, R>(witness: &W, f: impl Fn(W::Arg) -> R + 'static) -> W::Out {
    witness.run(f)
}

/// Execution contract for 2-closure container strategy witnesses.
#[doc(hidden)]
pub trait FieldRun2<R0, R1> {
    /// First child carrier passed to `f0`.
    type Arg0;
    /// Second child carrier passed to `f1`.
    type Arg1;
    /// Strategy (or `()` for dead unmatched branches) produced by this witness.
    type Out;

    /// Build the container strategy from `f0` and `f1`.
    fn run2(
        &self,
        f0: impl Fn(Self::Arg0) -> R0 + 'static,
        f1: impl Fn(Self::Arg1) -> R1 + 'static,
    ) -> Self::Out;
}

/// Execute a 2-closure container witness without invoking caller-interceptable
/// methods.
#[doc(hidden)]
pub fn field_run2<W: FieldRun2<R0, R1>, R0, R1>(
    witness: &W,
    f0: impl Fn(W::Arg0) -> R0 + 'static,
    f1: impl Fn(W::Arg1) -> R1 + 'static,
) -> W::Out {
    witness.run2(f0, f1)
}

impl<Tag: FieldTag, R> FieldRun1<R> for NoMatchFieldWitness<Tag> {
    type Arg = Tag::Fallback;
    type Out = ();

    fn run(&self, _f: impl Fn(Self::Arg) -> R + 'static) {}
}

impl<Tag: FieldTag2, R0, R1> FieldRun2<R0, R1> for NoMatchFieldWitness<Tag> {
    type Arg0 = NoMatchField;
    type Arg1 = NoMatchField;
    type Out = ();

    fn run2(
        &self,
        _f0: impl Fn(Self::Arg0) -> R0 + 'static,
        _f1: impl Fn(Self::Arg1) -> R1 + 'static,
    ) {
    }
}

/// Terminal fallback witness for third-party `Arbitrary` field types.
#[doc(hidden)]
pub struct DefaultFieldWitness<Tag, T>(core::marker::PhantomData<FieldWitnessMarker<Tag, T>>);

impl<Tag, T> DefaultFieldWitness<Tag, T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

/// Middle fallback witness for third-party `Arbitrary + ModelLeaf` field types.
#[doc(hidden)]
pub struct LeafFieldWitness<Tag, T>(core::marker::PhantomData<FieldWitnessMarker<Tag, T>>);

impl<Tag, T> LeafFieldWitness<Tag, T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

/// Top fallback witness for `RecursiveField` types.
#[doc(hidden)]
pub struct RecursiveFieldWitness<Tag, T>(core::marker::PhantomData<FieldWitnessMarker<Tag, T>>);

impl<Tag, T> RecursiveFieldWitness<Tag, T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

/// Terminal lazy fallback tier for third-party `Arbitrary` field types.
#[doc(hidden)]
pub struct ArbDefault<Tag, T>(core::marker::PhantomData<FieldWitnessMarker<Tag, T>>);

impl<Tag, T: Arbitrary + 'static> core::ops::Index<()> for ArbDefault<Tag, T> {
    type Output = DefaultFieldWitness<Tag, T>;

    fn index(&self, (): ()) -> &Self::Output {
        &DefaultFieldWitness::INSTANCE
    }
}

impl<T: Arbitrary + 'static> FieldLeafRun for DefaultFieldWitness<FieldLeaf, T> {
    type Out = BoxedStrategy<T>;

    fn run(&self) -> Self::Out {
        lazy_any::<T>()
    }
}

impl<Tag: FieldTag, T: Arbitrary + 'static, R> FieldRun1<R> for DefaultFieldWitness<Tag, T> {
    type Arg = Tag::Fallback;
    type Out = BoxedStrategy<T>;

    fn run(&self, _f: impl Fn(Self::Arg) -> R + 'static) -> Self::Out {
        lazy_any::<T>()
    }
}

impl<Tag: FieldTag2, T: Arbitrary + 'static, R0, R1> FieldRun2<R0, R1>
    for DefaultFieldWitness<Tag, T>
{
    type Arg0 = NoMatchField;
    type Arg1 = NoMatchField;
    type Out = BoxedStrategy<T>;

    fn run2(
        &self,
        _f0: impl Fn(Self::Arg0) -> R0 + 'static,
        _f1: impl Fn(Self::Arg1) -> R1 + 'static,
    ) -> Self::Out {
        lazy_any::<T>()
    }
}

/// Middle fallback tier for third-party `Arbitrary + ModelLeaf` field types.
#[doc(hidden)]
pub struct ArbLeaf<Tag, T>(ArbDefault<Tag, T>);

impl<Tag, T> core::ops::Deref for ArbLeaf<Tag, T> {
    type Target = ArbDefault<Tag, T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

fn leaf_any<T: Arbitrary + ModelLeaf + 'static>() -> BoxedStrategy<T> {
    WithLeaf(lazy_any::<T>(), 0, |_| T::leaf()).boxed()
}

impl<Tag, T: Arbitrary + ModelLeaf + 'static> core::ops::Index<()> for ArbLeaf<Tag, T> {
    type Output = LeafFieldWitness<Tag, T>;

    fn index(&self, (): ()) -> &Self::Output {
        &LeafFieldWitness::INSTANCE
    }
}

impl<T: Arbitrary + ModelLeaf + 'static> FieldLeafRun for LeafFieldWitness<FieldLeaf, T> {
    type Out = BoxedStrategy<T>;

    fn run(&self) -> Self::Out {
        leaf_any::<T>()
    }
}

impl<Tag: FieldTag, T: Arbitrary + ModelLeaf + 'static, R> FieldRun1<R>
    for LeafFieldWitness<Tag, T>
{
    type Arg = Tag::Fallback;
    type Out = BoxedStrategy<T>;

    fn run(&self, _f: impl Fn(Self::Arg) -> R + 'static) -> Self::Out {
        leaf_any::<T>()
    }
}

impl<Tag: FieldTag2, T: Arbitrary + ModelLeaf + 'static, R0, R1> FieldRun2<R0, R1>
    for LeafFieldWitness<Tag, T>
{
    type Arg0 = NoMatchField;
    type Arg1 = NoMatchField;
    type Out = BoxedStrategy<T>;

    fn run2(
        &self,
        _f0: impl Fn(Self::Arg0) -> R0 + 'static,
        _f1: impl Fn(Self::Arg1) -> R1 + 'static,
    ) -> Self::Out {
        leaf_any::<T>()
    }
}

/// Top fallback tier for `RecursiveField` types.
#[doc(hidden)]
pub struct ArbRecursive<Tag, T>(ArbLeaf<Tag, T>);

impl<Tag, T> core::ops::Deref for ArbRecursive<Tag, T> {
    type Target = ArbLeaf<Tag, T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<Tag, T: RecursiveField> core::ops::Index<()> for ArbRecursive<Tag, T> {
    type Output = RecursiveFieldWitness<Tag, T>;

    fn index(&self, (): ()) -> &Self::Output {
        &RecursiveFieldWitness::INSTANCE
    }
}

impl<T: RecursiveField> FieldLeafRun for RecursiveFieldWitness<FieldLeaf, T> {
    type Out = BoxedStrategy<T>;

    fn run(&self) -> Self::Out {
        T::recursive_strategy()
    }
}

impl<Tag: FieldTag, T: RecursiveField, R> FieldRun1<R> for RecursiveFieldWitness<Tag, T> {
    type Arg = Tag::Fallback;
    type Out = BoxedStrategy<T>;

    fn run(&self, _f: impl Fn(Self::Arg) -> R + 'static) -> Self::Out {
        T::recursive_strategy()
    }
}

impl<Tag: FieldTag2, T: RecursiveField, R0, R1> FieldRun2<R0, R1>
    for RecursiveFieldWitness<Tag, T>
{
    type Arg0 = NoMatchField;
    type Arg1 = NoMatchField;
    type Out = BoxedStrategy<T>;

    fn run2(
        &self,
        _f0: impl Fn(Self::Arg0) -> R0 + 'static,
        _f1: impl Fn(Self::Arg1) -> R1 + 'static,
    ) -> Self::Out {
        T::recursive_strategy()
    }
}

/// Type-checked container dispatcher pairing a tag with the concrete field
/// type `T`.
#[doc(hidden)]
pub struct MatchField<Tag, T>(ArbRecursive<Tag, T>);

impl<Tag, T> core::ops::Deref for MatchField<Tag, T> {
    type Target = ArbRecursive<Tag, T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<Tag, T> FieldSelect<Tag> for ModelField<T> {
    type Output = MatchField<Tag, T>;

    fn field_on(&self, _: Tag) -> Self::Output {
        MatchField(ArbRecursive(ArbLeaf(ArbDefault(core::marker::PhantomData))))
    }
}

/// Container tag for `[T; N]`.
#[doc(hidden)]
pub struct FieldTagArr;

impl FieldTag for FieldTagArr {
    type Fallback = NoMatchField;
}

/// Witness for `[T; N]` container dispatch.
#[doc(hidden)]
pub struct MatchArrField<T, const N: usize>(core::marker::PhantomData<fn() -> [T; N]>);

impl<T, const N: usize> MatchArrField<T, N> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static, const N: usize> core::ops::Index<()>
    for MatchField<FieldTagArr, [T; N]>
{
    type Output = MatchArrField<T, N>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchArrField::INSTANCE
    }
}

impl<T: core::fmt::Debug + 'static, const N: usize> FieldRun1<BoxedStrategy<T>>
    for MatchArrField<T, N>
{
    type Arg = ModelField<T>;
    type Out = BoxedStrategy<[T; N]>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<T> + 'static) -> Self::Out {
        lazy_array_strategy::<T, N>(move || f(ModelField::SELECT))
    }
}

/// Container tag for `BTreeMap<K, V>`.
#[doc(hidden)]
pub struct FieldTagMap;

impl FieldTag2 for FieldTagMap {}

/// Witness for `BTreeMap<K, V>` container dispatch.
#[doc(hidden)]
pub struct MatchMapField<K, V>(core::marker::PhantomData<fn() -> (K, V)>);

impl<K, V> MatchMapField<K, V> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<K: Ord + core::fmt::Debug + 'static, V: core::fmt::Debug + 'static> core::ops::Index<()>
    for MatchField<FieldTagMap, BTreeMap<K, V>>
{
    type Output = MatchMapField<K, V>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchMapField::INSTANCE
    }
}

impl<K: Ord + core::fmt::Debug + 'static, V: core::fmt::Debug + 'static>
    FieldRun2<BoxedStrategy<K>, BoxedStrategy<V>> for MatchMapField<K, V>
{
    type Arg0 = ModelField<K>;
    type Arg1 = ModelField<V>;
    type Out = BoxedStrategy<BTreeMap<K, V>>;

    fn run2(
        &self,
        fk: impl Fn(Self::Arg0) -> BoxedStrategy<K> + 'static,
        fv: impl Fn(Self::Arg1) -> BoxedStrategy<V> + 'static,
    ) -> Self::Out {
        lazy_map_strategy(move || fk(ModelField::SELECT), move || fv(ModelField::SELECT))
    }
}

/// Container tag for `TotalMap<K, V>`.
#[doc(hidden)]
pub struct FieldTagTotalMap;

impl FieldTag for FieldTagTotalMap {
    type Fallback = NoMatchField;
}

/// Witness for `TotalMap<K, V>` container dispatch.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[doc(hidden)]
pub struct MatchTotalMapField<K, V>(core::marker::PhantomData<fn() -> (K, V)>);

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K, V> MatchTotalMapField<K, V> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet + core::fmt::Debug + 'static, V: core::fmt::Debug + 'static> core::ops::Index<()>
    for MatchField<FieldTagTotalMap, TotalMap<K, V>>
{
    type Output = MatchTotalMapField<K, V>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchTotalMapField::INSTANCE
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet + core::fmt::Debug + 'static, V: core::fmt::Debug + 'static>
    FieldRun1<BoxedStrategy<V>> for MatchTotalMapField<K, V>
{
    type Arg = ModelField<V>;
    type Out = BoxedStrategy<TotalMap<K, V>>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<V> + 'static) -> Self::Out {
        lazy_total_map_strategy::<K, V>(move || f(ModelField::SELECT))
    }
}

/// Container tag for `Option<T>`.
#[doc(hidden)]
pub struct FieldTagOpt;

impl FieldTag for FieldTagOpt {
    type Fallback = NoMatchField;
}

/// Witness for `Option<T>` container dispatch.
#[doc(hidden)]
pub struct MatchOptField<T>(core::marker::PhantomData<fn() -> T>);

impl<T> MatchOptField<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static> core::ops::Index<()> for MatchField<FieldTagOpt, Option<T>> {
    type Output = MatchOptField<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchOptField::INSTANCE
    }
}

impl<T: core::fmt::Debug + 'static> FieldRun1<BoxedStrategy<T>> for MatchOptField<T> {
    type Arg = ModelField<T>;
    type Out = BoxedStrategy<Option<T>>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<T> + 'static) -> Self::Out {
        lazy_option_strategy(move || f(ModelField::SELECT))
    }
}

/// Container tag for `Result<T, E>`.
#[doc(hidden)]
pub struct FieldTagRes;

impl FieldTag2 for FieldTagRes {}

/// Witness for `Result<T, E>` container dispatch.
#[doc(hidden)]
pub struct MatchResField<T, E>(core::marker::PhantomData<fn() -> (T, E)>);

impl<T, E> MatchResField<T, E> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static, E: core::fmt::Debug + 'static> core::ops::Index<()>
    for MatchField<FieldTagRes, Result<T, E>>
{
    type Output = MatchResField<T, E>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchResField::INSTANCE
    }
}

impl<T: core::fmt::Debug + 'static, E: core::fmt::Debug + 'static>
    FieldRun2<BoxedStrategy<T>, BoxedStrategy<E>> for MatchResField<T, E>
{
    type Arg0 = ModelField<T>;
    type Arg1 = ModelField<E>;
    type Out = BoxedStrategy<Result<T, E>>;

    fn run2(
        &self,
        ft: impl Fn(Self::Arg0) -> BoxedStrategy<T> + 'static,
        fe: impl Fn(Self::Arg1) -> BoxedStrategy<E> + 'static,
    ) -> Self::Out {
        lazy_result_strategy(move || ft(ModelField::SELECT), move || fe(ModelField::SELECT))
    }
}

/// Container tag for `BTreeSet<T>`.
#[doc(hidden)]
pub struct FieldTagSet;

impl FieldTag for FieldTagSet {
    type Fallback = NoMatchField;
}

/// Witness for `BTreeSet<T>` container dispatch.
#[doc(hidden)]
pub struct MatchSetField<T>(core::marker::PhantomData<fn() -> T>);

impl<T> MatchSetField<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: Ord + core::fmt::Debug + 'static> core::ops::Index<()>
    for MatchField<FieldTagSet, alloc::collections::BTreeSet<T>>
{
    type Output = MatchSetField<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchSetField::INSTANCE
    }
}

impl<T: Ord + core::fmt::Debug + 'static> FieldRun1<BoxedStrategy<T>> for MatchSetField<T> {
    type Arg = ModelField<T>;
    type Out = BoxedStrategy<alloc::collections::BTreeSet<T>>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<T> + 'static) -> Self::Out {
        lazy_set_strategy(move || f(ModelField::SELECT))
    }
}

/// Container tag for `Box<T>` (`T: Sized`).
#[doc(hidden)]
pub struct FieldTagBox;

impl FieldTag for FieldTagBox {
    type Fallback = NoMatchField;
}

/// Witness for `Box<T>` (`T: Sized`) container dispatch.
#[doc(hidden)]
pub struct MatchBoxField<T>(core::marker::PhantomData<fn() -> T>);

impl<T> MatchBoxField<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static> core::ops::Index<()> for MatchField<FieldTagBox, Box<T>> {
    type Output = MatchBoxField<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchBoxField::INSTANCE
    }
}

impl<T: core::fmt::Debug + 'static> FieldRun1<BoxedStrategy<T>> for MatchBoxField<T> {
    type Arg = ModelField<T>;
    type Out = BoxedStrategy<Box<T>>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<T> + 'static) -> Self::Out {
        lazy_box_strategy(move || f(ModelField::SELECT))
    }
}

/// Container tag for `Box<[T]>`.
#[doc(hidden)]
pub struct FieldTagBoxSlice;

impl FieldTag for FieldTagBoxSlice {
    type Fallback = NoMatchField;
}

/// Witness for `Box<[T]>` container dispatch.
#[doc(hidden)]
pub struct MatchBoxSliceField<T>(core::marker::PhantomData<fn() -> T>);

impl<T> MatchBoxSliceField<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static> core::ops::Index<()>
    for MatchField<FieldTagBoxSlice, Box<[T]>>
{
    type Output = MatchBoxSliceField<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchBoxSliceField::INSTANCE
    }
}

impl<T: core::fmt::Debug + 'static> FieldRun1<BoxedStrategy<T>> for MatchBoxSliceField<T> {
    type Arg = ModelField<T>;
    type Out = BoxedStrategy<Box<[T]>>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<T> + 'static) -> Self::Out {
        lazy_box_slice_strategy(move || f(ModelField::SELECT))
    }
}

/// Container tag for `Cow<'static, B>`.
#[doc(hidden)]
pub struct FieldTagCow;

impl FieldTag for FieldTagCow {
    type Fallback = NoMatchField;
}

/// Witness for `Cow<'static, B>` container dispatch.
#[doc(hidden)]
pub struct MatchCowField<B: ?Sized + 'static>(core::marker::PhantomData<fn() -> &'static B>);

impl<B: ?Sized + 'static> MatchCowField<B> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<B: ?Sized + alloc::borrow::ToOwned + core::fmt::Debug + 'static> core::ops::Index<()>
    for MatchField<FieldTagCow, alloc::borrow::Cow<'static, B>>
where
    B::Owned: core::fmt::Debug + 'static,
{
    type Output = MatchCowField<B>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchCowField::INSTANCE
    }
}

impl<B: ?Sized + alloc::borrow::ToOwned + core::fmt::Debug + 'static>
    FieldRun1<BoxedStrategy<B::Owned>> for MatchCowField<B>
where
    B::Owned: core::fmt::Debug + 'static,
{
    type Arg = ModelField<B::Owned>;
    type Out = BoxedStrategy<alloc::borrow::Cow<'static, B>>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<B::Owned> + 'static) -> Self::Out {
        lazy_cow_strategy(move || f(ModelField::SELECT))
    }
}

macro_rules! impl_match_field_tuple {
    ($tag:ident, $witness:ident, $doc:literal, $($ty:ident),+ $(,)?) => {
        #[doc = $doc]
        #[doc(hidden)]
        pub struct $tag;

        impl FieldTag for $tag {
            type Fallback = ($(impl_match_field_tuple!(@nomatch $ty),)+);
        }

        #[doc(hidden)]
        pub struct $witness<$($ty),+>(core::marker::PhantomData<fn() -> ($($ty,)+)>);

        impl<$($ty),+> $witness<$($ty),+> {
            const INSTANCE: Self = Self(core::marker::PhantomData);
        }

        impl<$($ty: core::fmt::Debug + 'static),+> core::ops::Index<()>
            for MatchField<$tag, ($($ty,)+)>
        {
            type Output = $witness<$($ty),+>;

            fn index(&self, (): ()) -> &Self::Output {
                &$witness::INSTANCE
            }
        }

        impl<$($ty: core::fmt::Debug + 'static),+> FieldRun1<($(BoxedStrategy<$ty>,)+)>
            for $witness<$($ty),+>
        {
            type Arg = ($(ModelField<$ty>,)+);
            type Out = BoxedStrategy<($($ty,)+)>;

            fn run(
                &self,
                f: impl Fn(Self::Arg) -> ($(BoxedStrategy<$ty>,)+) + 'static,
            ) -> Self::Out {
                LazyStrategy::new(move || f(($(ModelField::<$ty>::SELECT,)+))).boxed()
            }
        }
    };
    (@nomatch $ty:ident) => {
        NoMatchField
    };
}

impl_match_field_tuple!(FieldTagTup2, MatchTup2Field, "Container tag for 2-tuples.", T0, T1);
impl_match_field_tuple!(FieldTagTup3, MatchTup3Field, "Container tag for 3-tuples.", T0, T1, T2);
impl_match_field_tuple!(
    FieldTagTup4,
    MatchTup4Field,
    "Container tag for 4-tuples.",
    T0,
    T1,
    T2,
    T3
);
impl_match_field_tuple!(
    FieldTagTup5,
    MatchTup5Field,
    "Container tag for 5-tuples.",
    T0,
    T1,
    T2,
    T3,
    T4
);
impl_match_field_tuple!(
    FieldTagTup6,
    MatchTup6Field,
    "Container tag for 6-tuples.",
    T0,
    T1,
    T2,
    T3,
    T4,
    T5
);
impl_match_field_tuple!(
    FieldTagTup7,
    MatchTup7Field,
    "Container tag for 7-tuples.",
    T0,
    T1,
    T2,
    T3,
    T4,
    T5,
    T6
);
impl_match_field_tuple!(
    FieldTagTup8,
    MatchTup8Field,
    "Container tag for 8-tuples.",
    T0,
    T1,
    T2,
    T3,
    T4,
    T5,
    T6,
    T7
);

/// Container tag for `Vec<T>`.
#[doc(hidden)]
pub struct FieldTagVec;

impl FieldTag for FieldTagVec {
    type Fallback = NoMatchField;
}

/// Witness for `Vec<T>` container dispatch.
#[doc(hidden)]
pub struct MatchVecField<T>(core::marker::PhantomData<fn() -> T>);

impl<T> MatchVecField<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static> core::ops::Index<()> for MatchField<FieldTagVec, Vec<T>> {
    type Output = MatchVecField<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &MatchVecField::INSTANCE
    }
}

impl<T: core::fmt::Debug + 'static> FieldRun1<BoxedStrategy<T>> for MatchVecField<T> {
    type Arg = ModelField<T>;
    type Out = BoxedStrategy<Vec<T>>;

    fn run(&self, f: impl Fn(Self::Arg) -> BoxedStrategy<T> + 'static) -> Self::Out {
        lazy_vec_strategy(move || f(ModelField::SELECT))
    }
}

/// Terminal fallback tier for constrained vector generation without `ModelLeaf`.
#[doc(hidden)]
pub struct BoundedVecDefault<T>(core::marker::PhantomData<fn() -> T>);

/// Top tier for constrained vector generation with `ModelLeaf`.
#[doc(hidden)]
pub struct BoundedVecMatch<T>(BoundedVecDefault<T>);

impl<T> core::ops::Deref for BoundedVecMatch<T> {
    type Target = BoundedVecDefault<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Witness for constrained vector generation without `ModelLeaf`.
#[doc(hidden)]
pub struct DefaultBoundedVecWitness<T>(core::marker::PhantomData<fn() -> T>);

impl<T> DefaultBoundedVecWitness<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

/// Witness for constrained vector generation with `ModelLeaf`.
#[doc(hidden)]
pub struct LeafBoundedVecWitness<T>(core::marker::PhantomData<fn() -> T>);

impl<T> LeafBoundedVecWitness<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static> core::ops::Index<()> for BoundedVecDefault<T> {
    type Output = DefaultBoundedVecWitness<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &DefaultBoundedVecWitness::INSTANCE
    }
}

impl<T: ModelLeaf + core::fmt::Debug + 'static> core::ops::Index<()> for BoundedVecMatch<T> {
    type Output = LeafBoundedVecWitness<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &LeafBoundedVecWitness::INSTANCE
    }
}

/// Execution contract for constrained vector witnesses.
#[doc(hidden)]
pub trait BoundedVecRun {
    /// Element type generated into the vector.
    type Item: core::fmt::Debug + 'static;

    /// Build a bounded vector strategy using a custom lazy item builder.
    fn run(
        &self,
        min: usize,
        max: usize,
        item: impl FnOnce() -> (BoxedStrategy<Self::Item>, Box<dyn Fn() -> bool>),
    ) -> BoxedStrategy<Vec<Self::Item>>;
}

impl<T: core::fmt::Debug + 'static> BoundedVecRun for DefaultBoundedVecWitness<T> {
    type Item = T;

    fn run(
        &self,
        min: usize,
        max: usize,
        item: impl FnOnce() -> (BoxedStrategy<Self::Item>, Box<dyn Fn() -> bool>),
    ) -> BoxedStrategy<Vec<Self::Item>> {
        optional(bounded_vec_with_items(min, max, item), min)
    }
}

impl<T: ModelLeaf + core::fmt::Debug + 'static> BoundedVecRun for LeafBoundedVecWitness<T> {
    type Item = T;

    fn run(
        &self,
        min: usize,
        max: usize,
        item: impl FnOnce() -> (BoxedStrategy<Self::Item>, Box<dyn Fn() -> bool>),
    ) -> BoxedStrategy<Vec<Self::Item>> {
        WithLeaf(bounded_vec_with_items(min, max, item), min, |len| {
            (0..len).map(|_| T::leaf()).collect()
        })
        .boxed()
    }
}

/// Bind an element carrier to a 2-tier bounded-vector matcher.
#[doc(hidden)]
#[must_use]
pub const fn field_bounded_vec_on<T>(_carrier: &ModelField<T>) -> BoundedVecMatch<T> {
    BoundedVecMatch(BoundedVecDefault(core::marker::PhantomData))
}

/// Build a constrained vector strategy from a resolved bounded-vector witness.
#[doc(hidden)]
pub fn field_bounded_vec<R: BoundedVecRun>(
    witness: &R,
    min: usize,
    max: usize,
    item: impl FnOnce() -> (BoxedStrategy<R::Item>, Box<dyn Fn() -> bool>),
) -> BoxedStrategy<Vec<R::Item>> {
    witness.run(min, max, item)
}

/// Terminal fallback tier for packaging an element strategy without
/// `RecursiveField`.
#[doc(hidden)]
pub struct ItemPartDefault<T>(core::marker::PhantomData<fn() -> T>);

/// Top tier for packaging an element strategy with `RecursiveField`.
#[doc(hidden)]
pub struct ItemPartMatch<T>(ItemPartDefault<T>);

impl<T> core::ops::Deref for ItemPartMatch<T> {
    type Target = ItemPartDefault<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Witness packaging a strategy with a non-empty predicate.
#[doc(hidden)]
pub struct DefaultItemPartWitness<T>(core::marker::PhantomData<fn() -> T>);

impl<T> DefaultItemPartWitness<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

/// Witness packaging a strategy with `T::is_known_empty`.
#[doc(hidden)]
pub struct RecursiveItemPartWitness<T>(core::marker::PhantomData<fn() -> T>);

impl<T> RecursiveItemPartWitness<T> {
    const INSTANCE: Self = Self(core::marker::PhantomData);
}

impl<T: core::fmt::Debug + 'static> core::ops::Index<()> for ItemPartDefault<T> {
    type Output = DefaultItemPartWitness<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &DefaultItemPartWitness::INSTANCE
    }
}

impl<T: RecursiveField> core::ops::Index<()> for ItemPartMatch<T> {
    type Output = RecursiveItemPartWitness<T>;

    fn index(&self, (): ()) -> &Self::Output {
        &RecursiveItemPartWitness::INSTANCE
    }
}

/// Execution contract for item-part witnesses.
#[doc(hidden)]
pub trait ItemPartRun {
    /// Element or map-part type carried by the strategy.
    type Item: core::fmt::Debug + 'static;

    /// Pair `strat` with an emptiness predicate for bounded collection plans.
    fn run(
        &self,
        strat: BoxedStrategy<Self::Item>,
    ) -> (BoxedStrategy<Self::Item>, Box<dyn Fn() -> bool>);
}

impl<T: core::fmt::Debug + 'static> ItemPartRun for DefaultItemPartWitness<T> {
    type Item = T;

    fn run(
        &self,
        strat: BoxedStrategy<Self::Item>,
    ) -> (BoxedStrategy<Self::Item>, Box<dyn Fn() -> bool>) {
        map_container_part(strat)
    }
}

impl<T: RecursiveField> ItemPartRun for RecursiveItemPartWitness<T> {
    type Item = T;

    fn run(
        &self,
        strat: BoxedStrategy<Self::Item>,
    ) -> (BoxedStrategy<Self::Item>, Box<dyn Fn() -> bool>) {
        (strat, Box::new(T::is_known_empty))
    }
}

/// Bind a field carrier to a 2-tier item-part matcher.
#[doc(hidden)]
#[must_use]
pub const fn field_item_part_on<T>(_carrier: &ModelField<T>) -> ItemPartMatch<T> {
    ItemPartMatch(ItemPartDefault(core::marker::PhantomData))
}

/// Package an element strategy from a resolved item-part witness.
#[doc(hidden)]
pub fn field_item_part<R: ItemPartRun>(
    witness: &R,
    strat: BoxedStrategy<R::Item>,
) -> (BoxedStrategy<R::Item>, Box<dyn Fn() -> bool>) {
    witness.run(strat)
}

fn empty_vec_strategy<T: core::fmt::Debug + 'static>() -> BoxedStrategy<Vec<T>> {
    proptest::strategy::Just(()).prop_map(|()| Vec::new()).boxed()
}

fn empty_map_strategy<K: core::fmt::Debug + 'static, V: core::fmt::Debug + 'static>()
-> BoxedStrategy<BTreeMap<K, V>> {
    proptest::strategy::Just(()).prop_map(|()| BTreeMap::new()).boxed()
}

/// Vectors whose length starts from `lens` and shrinks monotonically toward `min_len`.
#[derive(Debug)]
struct PrefixVecStrategy<S> {
    lens: BoxedStrategy<usize>,
    items: S,
    min_len: usize,
}

fn vec_length_too_great(_: alloc::collections::TryReserveError) -> Reason {
    Reason::from("vec length too great to draw")
}

impl<S: Strategy> Strategy for PrefixVecStrategy<S> {
    type Tree = PrefixVecTree<S::Tree>;
    type Value = Vec<S::Value>;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.lens.new_tree(runner).and_then(|len| {
            let count = len.current();
            // Match the RNG advancement of `prop_flat_map` into `collection::vec`
            // (a singleton size draw plus a child RNG fork) so seeds stay stable.
            let _size = proptest::num::sample_uniform_incl(runner, count, count);
            let mut items = Vec::new();
            items.try_reserve_exact(count).map_err(vec_length_too_great)?;
            for _ in 0..count {
                items.push(self.items.new_tree(runner)?);
            }
            let _fork = runner.new_rng();
            Ok(PrefixVecTree {
                // A positive draw mapped to zero has no shorter prefix to offer.
                len: (count != 0).then_some(len),
                items: VecItems { trees: items, shrink: SubsetShrink::new(0, self.min_len) },
            })
        })
    }
}

/// Shrinks a drawn vector by truncating to shorter prefixes first, then
/// interleaving deletion and shrinking of each surviving item.
struct PrefixVecTree<T> {
    /// Active length shrinker until prefix truncation finishes.
    len: Option<Box<dyn ValueTree<Value = usize>>>,
    items: VecItems<T>,
}

impl<T: ValueTree> ValueTree for PrefixVecTree<T> {
    type Value = Vec<T::Value>;

    fn current(&self) -> Self::Value {
        self.len.as_ref().map_or_else(
            || self.items.active_vec(),
            |len| self.items.trees.iter().take(len.current()).map(ValueTree::current).collect(),
        )
    }

    fn simplify(&mut self) -> bool {
        if let Some(len) = &mut self.len {
            if len.simplify() {
                return true;
            }
            let count = len.current();
            self.len = None;
            // Items past `count` have no inclusion flag, so they remain excluded.
            self.items.shrink = SubsetShrink::new(count, self.items.shrink.min);
        }
        // Try deleting each item once; if it must remain, shrink it before
        // advancing so long vectors do not exhaust the budget on deletions alone.
        let shrink = &mut self.items.shrink;
        while let Some(idx) = shrink.next_included_from_item_cursor() {
            if idx == shrink.del_cursor && shrink.try_remove_next() {
                return true;
            }
            if self.items.trees[idx].simplify() {
                shrink.last = Some(ShrinkOp::ShrinkItem(idx));
                return true;
            }
            shrink.item_cursor += 1;
        }
        shrink.last = None;
        false
    }

    fn complicate(&mut self) -> bool {
        self.len.as_mut().map_or_else(|| self.items.complicate(), ValueTree::complicate)
    }
}

fn bounded_vec_with_items<S, F>(
    min_len: usize,
    max_len: usize,
    items: impl FnOnce() -> (S, F),
) -> BoxedStrategy<Vec<S::Value>>
where
    S: Strategy + 'static,
    S::Value: core::fmt::Debug + 'static,
    F: Fn() -> bool + 'static,
{
    if min_len <= max_len
        && core::alloc::Layout::array::<Box<dyn ValueTree<Value = S::Value>>>(min_len).is_err()
    {
        return rejecting_strategy("vec length too great to draw");
    }
    match collection_len_plan(min_len, max_len) {
        CollectionLenPlan::Reject => rejecting_strategy("empty vec length interval"),
        CollectionLenPlan::Zero => empty_vec_strategy::<S::Value>(),
        CollectionLenPlan::Fixed(len) => {
            let (items, _) = items();
            proptest::collection::vec(items, len..=len).boxed()
        }
        CollectionLenPlan::Bounded(lens) => {
            let (items, is_empty) = items();
            let lens = lens.prop_map(move |len| feasible_length(len, min_len, &is_empty)).boxed();
            PrefixVecStrategy { lens, items, min_len }.boxed()
        }
    }
}

/// Boundary-biased constructive `proptest` strategy for `Vec<T>` values with
/// length in `min_len..=max_len`.
///
/// If both bounds are `usize::MAX`, no vector can be drawn and every draw is rejected.
pub fn bounded_vec_strategy<T>(min_len: usize, max_len: usize) -> BoxedStrategy<Vec<T>>
where
    T: Arbitrary + core::fmt::Debug + 'static,
{
    bounded_vec_with_items(min_len, max_len, || {
        let items = child::<T>();
        let probe = items.clone();
        (items, move || known_empty::<T>(probe.strategy()))
    })
}

/// Boundary-biased constructive `proptest` strategy for `Vec<T>` [`DomainType`]s
/// with length in `min_len..=max_len`.
pub fn vec_domain_strategy<D, T>(min_len: usize, max_len: usize) -> BoxedStrategy<D>
where
    D: DomainType<Raw = Vec<T>> + core::fmt::Debug + 'static,
    T: Arbitrary + core::fmt::Debug + 'static,
{
    optional(bounded_vec_strategy::<T>(min_len, max_len), min_len)
        .prop_filter_map("admissible vec domain", |v| D::try_new(v).ok())
        .boxed()
}

// Arbitrary does not expose a finite alphabet. For bool we know the
// remaining key exactly and can keep proptest's ordinary Boolean tree.
fn next_key<T: core::fmt::Debug + 'static>(
    strategy: &BoxedStrategy<T>,
    first: Option<&T>,
    runner: &mut TestRunner,
) -> NewTree<BoxedStrategy<T>> {
    use core::any::Any;

    let other = first
        .and_then(|key| (key as &dyn Any).downcast_ref::<bool>())
        .map(|flag| proptest::bool::weighted(f64::from(!flag)).boxed());
    other
        .as_ref()
        .and_then(|s| (s as &dyn Any).downcast_ref::<BoxedStrategy<T>>())
        .unwrap_or(strategy)
        .new_tree(runner)
}

/// The default strategy for refined values preserves an explicit contradiction
/// until the parent chooses its length. A failed draw alone proves nothing.
#[derive(Debug)]
pub struct RefinedStrategy<T> {
    inner: BoxedStrategy<T>,
    empty: bool,
}

impl<T> Clone for RefinedStrategy<T> {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone(), empty: self.empty }
    }
}

impl<T: core::fmt::Debug + 'static> Strategy for RefinedStrategy<T> {
    type Tree = <BoxedStrategy<T> as Strategy>::Tree;
    type Value = T;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.inner.new_tree(runner)
    }
}

fn feasible_lengths<T: Arbitrary + 'static>(
    lens: BoxedStrategy<usize>,
    min_len: usize,
    child: &alloc::rc::Rc<Child<T>>,
) -> BoxedStrategy<usize> {
    let child = child.clone();
    lens.prop_map(move |len| feasible_length(len, min_len, &|| known_empty::<T>(child.strategy())))
        .boxed()
}

fn feasible_length(len: usize, min_len: usize, empty: &dyn Fn() -> bool) -> usize {
    if min_len == 0 && len > 0 && empty() { 0 } else { len }
}

fn known_empty<T: Arbitrary + 'static>(child: &T::Strategy) -> bool {
    (child as &dyn core::any::Any)
        .downcast_ref::<RefinedStrategy<T>>()
        .is_some_and(|strategy| strategy.empty)
}

fn distinct_attempt_budget(target_len: usize) -> usize {
    if target_len == 0 { 0 } else { target_len.saturating_mul(32).max(64) }
}

fn check_min_cardinality(actual: usize, min_len: usize) -> Result<(), Reason> {
    if actual < min_len { Err(Reason::from(CARRIER_EXHAUSTED)) } else { Ok(()) }
}

#[derive(Clone, Copy)]
enum ShrinkOp {
    Remove(usize),
    ShrinkItem(usize),
}

struct SubsetShrink {
    min: usize,
    included: Vec<bool>,
    active: usize,
    del_cursor: usize,
    item_cursor: usize,
    /// Item index visited at each `item_cursor` step; empty uses index order.
    order: Vec<usize>,
    last: Option<ShrinkOp>,
}

impl SubsetShrink {
    fn new(len: usize, min: usize) -> Self {
        Self {
            min,
            included: alloc::vec![true; len],
            active: len,
            del_cursor: 0,
            item_cursor: 0,
            order: Vec::new(),
            last: None,
        }
    }

    fn try_remove_next(&mut self) -> bool {
        if self.active > self.min && self.del_cursor < self.included.len() {
            let idx = self.del_cursor;
            self.del_cursor += 1;
            self.included[idx] = false;
            self.active -= 1;
            self.last = Some(ShrinkOp::Remove(idx));
            true
        } else {
            false
        }
    }

    fn restore_removed(&mut self, idx: usize) {
        self.included[idx] = true;
        self.active += 1;
        self.last = None;
    }

    fn next_included_from_item_cursor(&mut self) -> Option<usize> {
        while self.item_cursor < self.included.len() {
            let idx = self.order.get(self.item_cursor).copied().unwrap_or(self.item_cursor);
            if self.included[idx] {
                return Some(idx);
            }
            self.item_cursor += 1;
        }
        None
    }
}

#[allow(clippy::ptr_arg)]
fn all_distinct_ord<T: Ord>(items: &Vec<T>) -> bool {
    let mut seen = alloc::collections::BTreeSet::new();
    items.iter().all(|item| seen.insert(item))
}

type VecValidFn<T> = Box<dyn Fn(&Vec<T>) -> bool>;

struct VecItems<T> {
    trees: Vec<T>,
    shrink: SubsetShrink,
}

impl<T: ValueTree> VecItems<T> {
    fn new(trees: Vec<T>, min_len: usize) -> Self {
        let shrink = SubsetShrink::new(trees.len(), min_len);
        Self { trees, shrink }
    }

    fn active_vec(&self) -> Vec<T::Value> {
        let mut values = Vec::with_capacity(self.shrink.active);
        values.extend(
            self.trees
                .iter()
                .zip(self.shrink.included.iter())
                .filter(|&(_, &inc)| inc)
                .map(|(t, _)| t.current()),
        );
        values
    }

    fn complicate(&mut self) -> bool {
        match self.shrink.last {
            Some(ShrinkOp::Remove(idx)) => {
                self.shrink.restore_removed(idx);
                true
            }
            Some(ShrinkOp::ShrinkItem(idx)) => {
                let stepped = self.trees[idx].complicate();
                if !stepped {
                    self.shrink.last = None;
                }
                stepped
            }
            None => false,
        }
    }
}

type VecSameKeyFn<T> = Box<dyn Fn(&T, &T) -> bool>;

struct DistinctVecTree<T> {
    items: VecItems<Box<dyn ValueTree<Value = T>>>,
    is_valid: VecValidFn<T>,
    same_key: Option<VecSameKeyFn<T>>,
    shifted: VecDeque<usize>,
}

impl<T: core::fmt::Debug> DistinctVecTree<T> {
    fn new(
        trees: Vec<Box<dyn ValueTree<Value = T>>>,
        min_len: usize,
        is_valid: VecValidFn<T>,
    ) -> Self {
        Self {
            items: VecItems::new(trees, min_len),
            is_valid,
            same_key: None,
            shifted: VecDeque::new(),
        }
    }

    /// Shrink items in `order` (smallest key to largest) so smaller items free
    /// keys before larger items try to move into them.
    fn in_order(mut self, order: Vec<usize>) -> Self {
        self.items.shrink.order = order;
        self
    }

    /// Provide pairwise key equality so a colliding shrink can shift the
    /// occupying item before rolling back (for example, negative keys shrinking
    /// upward toward zero).
    fn with_same_key(mut self, same_key: VecSameKeyFn<T>) -> Self {
        self.same_key = Some(same_key);
        self
    }

    fn find_collision(&self, idx: usize) -> Option<usize> {
        let same_key = self.same_key.as_ref()?;
        let val = self.items.trees[idx].current();
        self.items.shrink.included.iter().enumerate().find_map(|(other, &active)| {
            (active && other != idx && same_key(&self.items.trees[other].current(), &val))
                .then_some(other)
        })
    }

    /// Offers the value that `trees[idx]` just stepped to. When that value
    /// collides with another active element, complicates the child step by step
    /// (matching `prop_filter`) and offers the first valid value encountered on
    /// the way back. Any child obeying the `ValueTree` contract reaches its
    /// last valid value before exhausting `complicate`; running out of steps
    /// while still colliding panics loudly instead of exposing a duplicate.
    fn offer(&mut self, idx: usize) {
        while !(self.is_valid)(&self.items.active_vec()) {
            assert!(
                self.items.trees[idx].complicate(),
                "distinct vec item ran out of complicate steps with its key still taken"
            );
        }
        self.items.shrink.last = Some(ShrinkOp::ShrinkItem(idx));
    }

    fn resolve_item_step(&mut self, idx: usize) {
        self.shifted.clear();
        self.shifted.push_back(idx);
        let mut curr = idx;
        while let Some(blocker) = self.find_collision(curr) {
            if !self.shifted.contains(&blocker) && self.items.trees[blocker].simplify() {
                self.shifted.push_back(blocker);
                curr = blocker;
                continue;
            }
            let mut unwind = Vec::with_capacity(self.shifted.len());
            while let Some(step) = self.shifted.pop_front() {
                let _ = self.items.trees[step].complicate();
                unwind.push(step);
            }
            for step in unwind {
                self.offer(step);
            }
            self.shifted.push_back(idx);
            break;
        }
        self.offer(idx);
    }
}

impl<T: core::fmt::Debug> ValueTree for DistinctVecTree<T> {
    type Value = Vec<T>;

    fn current(&self) -> Self::Value {
        self.items.active_vec()
    }

    fn simplify(&mut self) -> bool {
        if self.items.shrink.try_remove_next() {
            return true;
        }
        while let Some(idx) = self.items.shrink.next_included_from_item_cursor() {
            if self.items.trees[idx].simplify() {
                self.resolve_item_step(idx);
                return true;
            }
            self.items.shrink.item_cursor += 1;
        }
        self.items.shrink.last = None;
        false
    }

    fn complicate(&mut self) -> bool {
        match self.items.shrink.last {
            Some(ShrinkOp::Remove(idx)) => {
                self.items.shrink.restore_removed(idx);
                true
            }
            Some(ShrinkOp::ShrinkItem(_)) => {
                while let Some(&step) = self.shifted.front() {
                    if self.items.trees[step].complicate() {
                        self.offer(step);
                        return true;
                    }
                    let _ = self.shifted.pop_front();
                }
                false
            }
            None => false,
        }
    }
}

type MapEntryTree<K, V> = (Box<dyn ValueTree<Value = K>>, Box<dyn ValueTree<Value = V>>);

struct DistinctMapTree<K, V> {
    trees: Vec<MapEntryTree<K, V>>,
    shrinking_value: bool,
    shrink: SubsetShrink,
    shifted: VecDeque<usize>,
}

impl<K, V> DistinctMapTree<K, V> {
    fn new(trees: Vec<MapEntryTree<K, V>>, min_len: usize) -> Self {
        let shrink = SubsetShrink::new(trees.len(), min_len);
        Self { trees, shrink, shrinking_value: false, shifted: VecDeque::new() }
    }
}

impl<K: Ord + core::fmt::Debug, V> DistinctMapTree<K, V> {
    fn find_collision(&self, idx: usize) -> Option<usize> {
        if self.shrink.active <= 1 {
            return None;
        }
        let key = self.trees[idx].0.current();
        self.shrink.included.iter().enumerate().find_map(|(other, &active)| {
            (active && other != idx && self.trees[other].0.current() == key).then_some(other)
        })
    }

    // Like distinct vectors, walk back through collisions on both simplify
    // and complicate. Only the changed key can introduce a collision.
    fn restore_unique(&mut self, idx: usize) {
        while self.find_collision(idx).is_some() {
            assert!(self.trees[idx].0.complicate(), "map key could not restore uniqueness");
        }
    }

    fn resolve_key_step(&mut self, idx: usize) {
        self.shifted.clear();
        self.shifted.push_back(idx);
        let mut curr = idx;
        while let Some(blocker) = self.find_collision(curr) {
            if !self.shifted.contains(&blocker) && self.trees[blocker].0.simplify() {
                self.shifted.push_back(blocker);
                curr = blocker;
                continue;
            }
            let mut unwind = Vec::with_capacity(self.shifted.len());
            while let Some(step) = self.shifted.pop_front() {
                let _ = self.trees[step].0.complicate();
                unwind.push(step);
            }
            for step in unwind {
                self.restore_unique(step);
            }
            self.shifted.push_back(idx);
            break;
        }
    }
}

impl<K: Ord + core::fmt::Debug, V: core::fmt::Debug> ValueTree for DistinctMapTree<K, V> {
    type Value = BTreeMap<K, V>;

    fn current(&self) -> Self::Value {
        self.trees
            .iter()
            .zip(self.shrink.included.iter())
            .filter(|&(_, &inc)| inc)
            .map(|((k, v), _)| (k.current(), v.current()))
            .collect()
    }

    fn simplify(&mut self) -> bool {
        if self.shrink.try_remove_next() {
            return true;
        }
        while let Some(idx) = self.shrink.next_included_from_item_cursor() {
            // Equal keys can expose different data, even after a collision.
            if !self.shrinking_value && self.trees[idx].0.simplify() {
                self.resolve_key_step(idx);
                self.shrink.last = Some(ShrinkOp::ShrinkItem(idx));
                return true;
            }
            self.shrinking_value = true;
            if self.trees[idx].1.simplify() {
                self.shrink.last = Some(ShrinkOp::ShrinkItem(idx));
                return true;
            }
            self.shrinking_value = false;
            self.shrink.item_cursor += 1;
        }
        self.shrink.last = None;
        false
    }

    fn complicate(&mut self) -> bool {
        match self.shrink.last {
            Some(ShrinkOp::Remove(idx)) => {
                self.shrink.restore_removed(idx);
                true
            }
            Some(ShrinkOp::ShrinkItem(idx)) => {
                if self.shrinking_value {
                    return self.trees[idx].1.complicate();
                }
                while let Some(&step) = self.shifted.front() {
                    if self.trees[step].0.complicate() {
                        self.restore_unique(step);
                        return true;
                    }
                    let _ = self.shifted.pop_front();
                }
                false
            }
            None => false,
        }
    }
}

struct DistinctVecStrategy<T> {
    len_strat: BoxedStrategy<usize>,
    elem_strat: BoxedStrategy<T>,
    min_len: usize,
}

impl<T> core::fmt::Debug for DistinctVecStrategy<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DistinctVecStrategy")
    }
}

impl<T: Ord + core::fmt::Debug + 'static> Strategy for DistinctVecStrategy<T> {
    type Tree = DistinctVecTree<T>;
    type Value = Vec<T>;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.len_strat.new_tree(runner).and_then(|len_tree| {
            let target_len = len_tree.current();
            let budget = distinct_attempt_budget(target_len);
            let mut first_seen: BTreeMap<T, (usize, Box<dyn ValueTree<Value = T>>)> =
                BTreeMap::new();
            let mut attempts = 0_usize;
            while first_seen.len() < target_len && attempts < budget {
                let tree = next_key(&self.elem_strat, first_seen.keys().next(), runner)?;
                let val = tree.current();
                first_seen.entry(val).or_insert((attempts, tree));
                attempts += 1;
            }
            let mut drawn: Vec<_> = first_seen.into_values().enumerate().collect();
            drawn.sort_unstable_by_key(|&(_, (attempt, _))| attempt);
            let mut order = alloc::vec![0; drawn.len()];
            let mut trees = Vec::with_capacity(drawn.len());
            for (rank, (_, tree)) in drawn {
                order[rank] = trees.len();
                trees.push(tree);
            }
            check_min_cardinality(trees.len(), self.min_len).map(|()| {
                DistinctVecTree::new(trees, self.min_len, Box::new(all_distinct_ord))
                    .in_order(order)
                    .with_same_key(Box::new(|a, b| a == b))
            })
        })
    }
}

struct DistinctByVecStrategy<T, K: ?Sized, F> {
    len_strat: BoxedStrategy<usize>,
    elem_strat: BoxedStrategy<T>,
    min_len: usize,
    key_fn: F,
    _key: core::marker::PhantomData<fn(&T) -> &K>,
}

impl<T, K: ?Sized, F> core::fmt::Debug for DistinctByVecStrategy<T, K, F> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DistinctByVecStrategy")
    }
}

impl<T, K, F> Strategy for DistinctByVecStrategy<T, K, F>
where
    T: core::fmt::Debug + 'static,
    K: Ord + ?Sized + 'static,
    F: Fn(&T) -> &K + Clone + 'static,
{
    type Tree = DistinctVecTree<T>;
    type Value = Vec<T>;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.len_strat.new_tree(runner).and_then(|len_tree| {
            let target_len = len_tree.current();
            let budget = distinct_attempt_budget(target_len);
            let mut kept: Vec<(T, Box<dyn ValueTree<Value = T>>)> = Vec::new();
            kept.try_reserve_exact(target_len).map_err(vec_length_too_great)?;
            let mut order: Vec<usize> = Vec::new();
            let mut attempts = 0_usize;
            while kept.len() < target_len && attempts < budget {
                let tree = self.elem_strat.new_tree(runner)?;
                let val = tree.current();
                let key = (self.key_fn)(&val);
                if let Err(pos) =
                    order.binary_search_by(|&idx| (self.key_fn)(&kept[idx].0).cmp(key))
                {
                    order.insert(pos, kept.len());
                    kept.push((val, tree));
                }
                attempts += 1;
            }
            let trees: Vec<Box<dyn ValueTree<Value = T>>> =
                kept.into_iter().map(|(_, t)| t).collect();
            let key_fn = self.key_fn.clone();
            let eq_key_fn = self.key_fn.clone();
            check_min_cardinality(trees.len(), self.min_len).map(|()| {
                DistinctVecTree::new(
                    trees,
                    self.min_len,
                    Box::new(move |items: &Vec<T>| {
                        let mut seen = alloc::collections::BTreeSet::new();
                        items.iter().all(|item| seen.insert((key_fn)(item)))
                    }),
                )
                .in_order(order)
                .with_same_key(Box::new(move |a, b| (eq_key_fn)(a) == (eq_key_fn)(b)))
            })
        })
    }
}

struct DistinctMapStrategy<K, V> {
    len_strat: BoxedStrategy<usize>,
    key_strat: BoxedStrategy<K>,
    val_strat: BoxedStrategy<V>,
    min_len: usize,
}

impl<K, V> core::fmt::Debug for DistinctMapStrategy<K, V> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DistinctMapStrategy")
    }
}

impl<K, V> Strategy for DistinctMapStrategy<K, V>
where
    K: Ord + core::fmt::Debug + 'static,
    V: core::fmt::Debug + 'static,
{
    type Tree = DistinctMapTree<K, V>;
    type Value = BTreeMap<K, V>;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.len_strat.new_tree(runner).and_then(|len_tree| {
            let target_len = len_tree.current();
            let budget = distinct_attempt_budget(target_len);
            let mut seen: BTreeMap<K, MapEntryTree<K, V>> = BTreeMap::new();
            let mut attempts = 0_usize;
            while seen.len() < target_len && attempts < budget {
                let k_tree = next_key(&self.key_strat, seen.keys().next(), runner)?;
                let k = k_tree.current();
                if let alloc::collections::btree_map::Entry::Vacant(slot) = seen.entry(k) {
                    let v_tree = self.val_strat.new_tree(runner)?;
                    slot.insert((k_tree, v_tree));
                }
                attempts += 1;
            }
            let trees: Vec<MapEntryTree<K, V>> = seen.into_values().collect();
            check_min_cardinality(trees.len(), self.min_len)
                .map(|()| DistinctMapTree::new(trees, self.min_len))
        })
    }
}

/// Boundary-biased constructive `proptest` strategy for distinct `Vec<T>`
/// [`DomainType`]s with `T: Ord` and length in `min_len..=max_len`.
///
/// Draws distinct items incrementally while preserving arbitrary insertion
/// order so tests explore the full permutation space (including full-carrier
/// permutations like `256..=256` on `u8`) with zero local rejections.
pub fn vec_distinct_domain_strategy<D, T>(min_len: usize, max_len: usize) -> BoxedStrategy<D>
where
    D: DomainType<Raw = Vec<T>> + core::fmt::Debug + 'static,
    T: Arbitrary + Ord + core::fmt::Debug + 'static,
{
    let raw_strat: BoxedStrategy<Vec<T>> = match distinct_len_plan(min_len, max_len, is_bool::<T>())
    {
        DistinctLenPlan::Reject => {
            return rejecting_strategy("empty distinct vec length interval");
        }
        DistinctLenPlan::Zero => empty_vec_strategy::<T>(),
        DistinctLenPlan::Len(len_strat) => {
            let items = child::<T>();
            let len_strat = feasible_lengths(len_strat, min_len, &items);
            DistinctVecStrategy { len_strat, elem_strat: items.boxed(), min_len }.boxed()
        }
    };
    optional(raw_strat, min_len)
        .prop_filter_map("admissible distinct vec domain", |v| D::try_new(v).ok())
        .boxed()
}

/// Boundary-biased constructive `proptest` strategy for key-distinct `Vec<T>`
/// [`DomainType`]s (`distinct_by(key_fn)`) with length in `min_len..=max_len`.
///
/// Draws key-distinct items incrementally while preserving arbitrary insertion
/// order without requiring `T: Clone` or `K: Clone`.
pub fn vec_distinct_by_domain_strategy<D, T, K, F>(
    min_len: usize,
    max_len: usize,
    key_fn: F,
) -> BoxedStrategy<D>
where
    D: DomainType<Raw = Vec<T>> + core::fmt::Debug + 'static,
    T: Arbitrary + core::fmt::Debug + 'static,
    K: Ord + ?Sized + 'static,
    F: Fn(&T) -> &K + Clone + 'static,
{
    let raw_strat: BoxedStrategy<Vec<T>> = match distinct_len_plan(min_len, max_len, is_bool::<T>())
    {
        DistinctLenPlan::Reject => {
            return rejecting_strategy("empty distinct-by vec length interval");
        }
        DistinctLenPlan::Zero => empty_vec_strategy::<T>(),
        DistinctLenPlan::Len(len_strat) => {
            let items = child::<T>();
            let len_strat = feasible_lengths(len_strat, min_len, &items);
            DistinctByVecStrategy {
                len_strat,
                elem_strat: items.boxed(),
                min_len,
                key_fn,
                _key: core::marker::PhantomData,
            }
            .boxed()
        }
    };
    optional(raw_strat, min_len)
        .prop_filter_map("admissible distinct-by vec domain", |v| D::try_new(v).ok())
        .boxed()
}

fn bounded_map_with_entries<K, V, KF, VF>(
    min_len: usize,
    max_len: usize,
    keys: impl FnOnce() -> (BoxedStrategy<K>, KF),
    values: impl FnOnce() -> (BoxedStrategy<V>, VF),
) -> BoxedStrategy<BTreeMap<K, V>>
where
    K: Ord + core::fmt::Debug + 'static,
    V: core::fmt::Debug + 'static,
    KF: Fn() -> bool + 'static,
    VF: Fn() -> bool + 'static,
{
    match distinct_len_plan(min_len, max_len, is_bool::<K>()) {
        DistinctLenPlan::Reject => rejecting_strategy("empty map length interval"),
        DistinctLenPlan::Zero => empty_map_strategy::<K, V>(),
        DistinctLenPlan::Len(len_strat) => {
            let (key_strat, key_is_empty) = keys();
            let (val_strat, val_is_empty) = values();
            let len_strat = len_strat
                .prop_map(move |len| feasible_length(len, min_len, &key_is_empty))
                .prop_map(move |len| feasible_length(len, min_len, &val_is_empty))
                .boxed();
            optional(
                DistinctMapStrategy { len_strat, key_strat, val_strat, min_len }.boxed(),
                min_len,
            )
        }
    }
}

/// Package a container strategy with a non-empty predicate for
/// [`bounded_map_strategy_with`].
#[doc(hidden)]
pub fn map_container_part<T: 'static>(
    strat: BoxedStrategy<T>,
) -> (BoxedStrategy<T>, Box<dyn Fn() -> bool>) {
    (strat, Box::new(|| false))
}

/// Build a length-constrained `BTreeMap<K, V>` strategy using custom lazy key
/// and value strategy builders.
#[doc(hidden)]
pub fn bounded_map_strategy_with<K, V>(
    min_len: usize,
    max_len: usize,
    keys: impl FnOnce() -> (BoxedStrategy<K>, Box<dyn Fn() -> bool>),
    values: impl FnOnce() -> (BoxedStrategy<V>, Box<dyn Fn() -> bool>),
) -> BoxedStrategy<BTreeMap<K, V>>
where
    K: Ord + core::fmt::Debug + 'static,
    V: core::fmt::Debug + 'static,
{
    bounded_map_with_entries(min_len, max_len, keys, values)
}

/// Boundary-biased constructive `proptest` strategy for `BTreeMap<K, V>` values
/// with entry count in `min_len..=max_len`.
pub fn bounded_map_strategy<K, V>(min_len: usize, max_len: usize) -> BoxedStrategy<BTreeMap<K, V>>
where
    K: Arbitrary + Ord + core::fmt::Debug + 'static,
    V: Arbitrary + core::fmt::Debug + 'static,
{
    bounded_map_with_entries(
        min_len,
        max_len,
        || {
            let keys = child::<K>();
            let probe = keys.clone();
            (keys.boxed(), move || known_empty::<K>(probe.strategy()))
        },
        || {
            let values = child::<V>();
            let probe = values.clone();
            (values.boxed(), move || known_empty::<V>(probe.strategy()))
        },
    )
}

/// Boundary-biased constructive `proptest` strategy for `BTreeMap<K, V>`
/// [`DomainType`]s with entry count in `min_len..=max_len`.
pub fn map_domain_strategy<D, K, V>(min_len: usize, max_len: usize) -> BoxedStrategy<D>
where
    D: DomainType<Raw = BTreeMap<K, V>> + core::fmt::Debug + 'static,
    K: Arbitrary + Ord + core::fmt::Debug + 'static,
    V: Arbitrary + core::fmt::Debug + 'static,
{
    bounded_map_strategy::<K, V>(min_len, max_len)
        .prop_filter_map("admissible map domain", |m| D::try_new(m).ok())
        .boxed()
}

impl Arbitrary for CharSet {
    type Parameters = ();
    type Strategy = BoxedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        let presets = proptest::sample::select(alloc::vec![
            Self::EMPTY,
            Self::ANY,
            Self::ASCII_UPPERCASE,
            Self::ASCII_LOWERCASE,
            Self::ASCII_DIGIT,
            Self::ASCII_ALPHABETIC,
            Self::ASCII_ALPHANUMERIC,
            Self::ASCII_HEX_DIGIT,
            Self::ASCII_HEX_LOWER,
            Self::ASCII_HEX_UPPER,
            Self::PRINTABLE_LINE,
        ]);
        let single = proptest::arbitrary::any::<char>().prop_map(Self::literal);
        let raw = (proptest::arbitrary::any::<u128>(), proptest::arbitrary::any::<bool>())
            .prop_map(|(ascii_mask, allow_non_ascii)| Self { ascii_mask, allow_non_ascii });
        proptest::prop_oneof![
            2 => presets,
            2 => single,
            4 => raw,
        ]
        .boxed()
    }
}

impl Arbitrary for Schema {
    type Parameters = ();
    type Strategy = BoxedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        let int_interval = (proptest::arbitrary::any::<i128>(), proptest::arbitrary::any::<i128>())
            .prop_map(|(a, b)| Self::IntInterval { min: a.min(b), max: a.max(b) });
        let nonzero_int_interval = (i128::MIN..=-1_i128, 1_i128..=i128::MAX)
            .prop_map(|(min, max)| Self::NonZeroIntInterval { min, max });
        let float_interval =
            (f64::range_strategy(-1_000.0, 1_000.0), f64::range_strategy(-1_000.0, 1_000.0))
                .prop_map(|(a, b)| Self::FloatInterval { min: a.min(b), max: a.max(b) });
        let float32_interval =
            (f32::range_strategy(-1_000.0, 1_000.0), f32::range_strategy(-1_000.0, 1_000.0))
                .prop_map(|(a, b)| Self::Float32Interval { min: a.min(b), max: a.max(b) });
        let str_schema = (
            0_usize..=16_usize,
            proptest::option::of(0_usize..=16_usize),
            0_usize..=16_usize,
            proptest::option::of(0_usize..=16_usize),
            proptest::arbitrary::any::<CharSet>(),
            proptest::arbitrary::any::<bool>(),
        )
            .prop_map(
                |(min_chars, extra_chars, min_bytes, extra_bytes, charset, opaque)| {
                    let raw = Self::Str {
                        min_chars,
                        max_chars: extra_chars.map(|d| min_chars.saturating_add(d)),
                        min_bytes,
                        max_bytes: extra_bytes.map(|d| min_bytes.saturating_add(d)),
                        charset,
                        opaque,
                    };
                    raw.intersect(&raw)
                },
            );
        let closed_set = (
            proptest::sample::subsequence(
                alloc::vec!["a", "b", "c", "free", "pro", "enterprise"],
                1..=4,
            )
            .prop_shuffle(),
            proptest::arbitrary::any::<bool>(),
        )
            .prop_map(|(variants, opaque)| Self::ClosedSet { variants, opaque });
        let seq = (
            0_usize..=16_usize,
            proptest::option::of(0_usize..=16_usize),
            proptest::arbitrary::any::<bool>(),
        )
            .prop_map(|(min_items, extra, unique_items)| Self::Seq {
                min_items,
                max_items: extra.map(|d| min_items.saturating_add(d)),
                unique_items,
            });
        let map = (0_usize..=16_usize, proptest::option::of(0_usize..=16_usize)).prop_map(
            |(min_entries, extra)| Self::Map {
                min_entries,
                max_entries: extra.map(|d| min_entries.saturating_add(d)),
            },
        );
        let opaque = proptest::strategy::Just(Self::Opaque);
        let empty = proptest::strategy::Just(Self::Empty);
        proptest::prop_oneof![
            int_interval,
            nonzero_int_interval,
            float_interval,
            float32_interval,
            str_schema,
            closed_set,
            seq,
            map,
            opaque,
            empty,
        ]
        .boxed()
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K, V> Arbitrary for TotalMap<K, V>
where
    K: ClosedSet + core::fmt::Debug + 'static,
    V: Arbitrary + core::fmt::Debug + 'static,
{
    type Parameters = ();
    type Strategy = BoxedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        proptest::collection::vec(child::<V>(), K::COUNT..=K::COUNT)
            .prop_map(Self::from_ordered_values)
            .boxed()
    }
}

/// Sealed helper providing constructive `proptest` strategies for
/// [`Refined<Self, P>`] from [`PredicateSchema<Self>`].
pub trait RefinedSample: Sealed + Value + core::fmt::Debug + Sized + 'static {
    /// Construct a boundary-biased `proptest` strategy for [`Refined<Self, P>`].
    fn refined_strategy<P>() -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static,
    {
        Self::__refined_strategy_for::<P>(&P::schema())
    }

    #[doc(hidden)]
    fn __refined_strategy_for<P>(schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static;
}

fn refined_int_strategy<T, P>(schema: &Schema) -> BoxedStrategy<Refined<T, P>>
where
    T: Numeric + core::fmt::Debug + 'static,
    P: Predicate<T> + PredicateSchema<T> + 'static,
{
    raw_int_schema_strategy::<T>(schema)
        .prop_filter_map("admissible refined integer", |raw| Refined::<T, P>::try_new(raw).ok())
        .boxed()
}

macro_rules! impl_int_refined_sample {
    ($($ty:ty),* $(,)?) => {
        $(
            impl RefinedSample for $ty {
                fn __refined_strategy_for<P>(schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
                where
                    P: Predicate<Self> + PredicateSchema<Self> + 'static,
                {
                    refined_int_strategy::<Self, P>(schema)
                }
            }
        )*
    };
}

impl_int_refined_sample!(
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    usize,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroUsize,
);

impl RefinedSample for String {
    fn __refined_strategy_for<P>(schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static,
    {
        raw_str_strategy_with_hint(schema, &P::__str_sample_hint())
            .prop_filter_map("admissible refined string", |s| Refined::<Self, P>::try_new(s).ok())
            .boxed()
    }
}

fn seq_bounds_from_schema(schema: &Schema) -> Option<(usize, usize)> {
    match *schema {
        Schema::Seq { min_items, max_items, .. } => Some((
            min_items,
            match max_items {
                Some(mx) => mx,
                None => min_items.saturating_add(MAX_COLLECTION_SAMPLE_SPAN),
            },
        )),
        Schema::Empty => None,
        _ => Some((0, MAX_COLLECTION_SAMPLE_SPAN)),
    }
}

struct DistinctPredVecStrategy<T> {
    len_strat: BoxedStrategy<usize>,
    elem_strat: BoxedStrategy<T>,
    min_len: usize,
    multiple: bool,
    is_fresh: fn(&Vec<T>) -> bool,
    is_valid: fn(&Vec<T>) -> bool,
    order: fn(&Vec<T>) -> Option<Vec<usize>>,
}

impl<T> core::fmt::Debug for DistinctPredVecStrategy<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DistinctPredVecStrategy")
    }
}

impl<T> Strategy for DistinctPredVecStrategy<T>
where
    T: core::fmt::Debug + 'static,
{
    type Tree = DistinctVecTree<T>;
    type Value = Vec<T>;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        self.len_strat.new_tree(runner).and_then(|len_tree| {
            let target_len = len_tree.current();
            let budget = distinct_attempt_budget(target_len);
            let mut rejected: Vec<Box<dyn ValueTree<Value = T>>> = Vec::new();
            let mut vals: Vec<T> = Vec::with_capacity(target_len);
            let mut trees: Vec<Box<dyn ValueTree<Value = T>>> = Vec::with_capacity(target_len);
            let mut attempts = 0_usize;
            while vals.len() < target_len && attempts < budget {
                let tree = next_key(&self.elem_strat, vals.first(), runner)?;
                vals.push(tree.current());
                let fresh = (self.is_fresh)(&vals);
                attempts += 1;
                // Only a required pair with intersecting checks can benefit.
                // Replacing the prefix of a longer vector may block its suffix.
                if !fresh && target_len == 2 && self.min_len == 2 && self.multiple {
                    let partner = rejected.iter().position(|prior| {
                        vals[0] = prior.current();
                        (self.is_fresh)(&vals)
                    });
                    if let Some(index) = partner {
                        trees[0] = rejected.swap_remove(index);
                        trees.push(tree);
                    } else {
                        vals[0] = trees[0].current();
                        vals.truncate(1);
                        rejected.push(tree);
                    }
                } else {
                    vals.truncate(vals.len() - usize::from(!fresh));
                    trees.extend(fresh.then_some(tree));
                }
            }
            check_min_cardinality(trees.len(), self.min_len).map(|()| {
                DistinctVecTree::new(trees, self.min_len, Box::new(self.is_valid))
                    .in_order((self.order)(&vals).unwrap_or_default())
            })
        })
    }
}

fn raw_vec_schema_strategy<T>(
    schema: &Schema,
    requires_distinct: bool,
    multiple: bool,
    is_fresh: fn(&Vec<T>) -> bool,
    is_valid: fn(&Vec<T>) -> bool,
    order: fn(&Vec<T>) -> Option<Vec<usize>>,
) -> BoxedStrategy<Vec<T>>
where
    T: Arbitrary + core::fmt::Debug + 'static,
{
    let Some((min_len, max_len)) = seq_bounds_from_schema(schema) else {
        return rejecting_strategy("empty vec length interval");
    };
    if requires_distinct {
        match distinct_len_plan(min_len, max_len, is_bool::<T>()) {
            DistinctLenPlan::Reject => rejecting_strategy("empty distinct vec length interval"),
            DistinctLenPlan::Zero => empty_vec_strategy::<T>(),
            DistinctLenPlan::Len(len_strat) => {
                let items = child::<T>();
                let len_strat = feasible_lengths(len_strat, min_len, &items);
                optional(
                    DistinctPredVecStrategy::<T> {
                        len_strat,
                        elem_strat: items.boxed(),
                        min_len,
                        multiple,
                        is_fresh,
                        is_valid,
                        order,
                    }
                    .boxed(),
                    min_len,
                )
            }
        }
    } else {
        optional(bounded_vec_strategy::<T>(min_len, max_len), min_len)
    }
}

impl<T> Sealed for Vec<T> {}

impl<T> RefinedSample for Vec<T>
where
    T: Arbitrary + Value + core::fmt::Debug + 'static,
{
    fn __refined_strategy_for<P>(schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static,
    {
        raw_vec_schema_strategy::<T>(
            schema,
            P::__VEC_REQUIRES_DISTINCT,
            P::__VEC_PROJECTIONS > 1,
            P::__vec_last_is_fresh,
            |v| P::check(v).is_ok(),
            P::__vec_order,
        )
        .prop_filter_map("admissible refined vec", |v| Refined::<Self, P>::try_new(v).ok())
        .boxed()
    }
}

fn float_bounds_from_schema(
    schema: &Schema,
    finite_min: f64,
    finite_max: f64,
) -> Option<(f64, f64)> {
    match *schema {
        Schema::FloatInterval { min, max }
            if (min.to_bits(), max.to_bits()) != (finite_min.to_bits(), finite_max.to_bits()) =>
        {
            Some((min, max))
        }
        Schema::Float32Interval { min, max } => {
            let (lo, hi) = (f64::from(min), f64::from(max));
            ((lo.to_bits(), hi.to_bits()) != (finite_min.to_bits(), finite_max.to_bits()))
                .then_some((lo, hi))
        }
        _ => None,
    }
}

fn raw_f32_schema_strategy(schema: &Schema) -> BoxedStrategy<f32> {
    if matches!(*schema, Schema::Empty) {
        return rejecting_strategy("empty finite f32 interval");
    }
    match float_bounds_from_schema(schema, f32::FINITE_MIN_F64, f32::FINITE_MAX_F64) {
        Some((min, max)) => f32::range_strategy(min, max),
        None => f32::finite_strategy(),
    }
}

fn raw_f64_schema_strategy(schema: &Schema) -> BoxedStrategy<f64> {
    if matches!(*schema, Schema::Empty) {
        return rejecting_strategy("empty finite f64 interval");
    }
    match float_bounds_from_schema(schema, f64::FINITE_MIN_F64, f64::FINITE_MAX_F64) {
        Some((min, max)) => f64::range_strategy(min, max),
        None => f64::finite_strategy(),
    }
}

impl RefinedSample for f32 {
    fn __refined_strategy_for<P>(schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static,
    {
        raw_f32_schema_strategy(schema)
            .prop_filter_map("admissible refined f32", |v| Refined::<Self, P>::try_new(v).ok())
            .boxed()
    }
}

impl RefinedSample for f64 {
    fn __refined_strategy_for<P>(schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static,
    {
        raw_f64_schema_strategy(schema)
            .prop_filter_map("admissible refined f64", |v| Refined::<Self, P>::try_new(v).ok())
            .boxed()
    }
}

fn map_bounds_from_schema(schema: &Schema) -> Option<(usize, usize)> {
    match *schema {
        Schema::Map { min_entries, max_entries } => Some((
            min_entries,
            match max_entries {
                Some(mx) => mx,
                None => min_entries.saturating_add(MAX_COLLECTION_SAMPLE_SPAN),
            },
        )),
        Schema::Empty => None,
        _ => Some((0, MAX_COLLECTION_SAMPLE_SPAN)),
    }
}

fn raw_map_schema_strategy<K, V>(schema: &Schema) -> BoxedStrategy<BTreeMap<K, V>>
where
    K: Arbitrary + Ord + core::fmt::Debug + 'static,
    V: Arbitrary + core::fmt::Debug + 'static,
{
    let Some((min_len, max_len)) = map_bounds_from_schema(schema) else {
        return rejecting_strategy("empty map length interval");
    };
    bounded_map_strategy::<K, V>(min_len, max_len)
}

impl<K, V> Sealed for BTreeMap<K, V> {}

impl<K, V> RefinedSample for BTreeMap<K, V>
where
    K: Arbitrary + Ord + Value + core::fmt::Debug + 'static,
    V: Arbitrary + Value + core::fmt::Debug + 'static,
{
    fn __refined_strategy_for<P>(schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static,
    {
        raw_map_schema_strategy::<K, V>(schema)
            .prop_filter_map("admissible refined map", |m| Refined::<Self, P>::try_new(m).ok())
            .boxed()
    }
}

#[cfg(feature = "url")]
impl Sealed for url::Url {}

#[cfg(feature = "url")]
impl RefinedSample for url::Url {
    fn __refined_strategy_for<P>(_schema: &Schema) -> BoxedStrategy<Refined<Self, P>>
    where
        P: Predicate<Self> + PredicateSchema<Self> + 'static,
    {
        http_url_raw_strategy()
            .prop_filter_map("admissible refined url", |u| Refined::<Self, P>::try_new(u).ok())
            .boxed()
    }
}

impl<T, P> Arbitrary for Refined<T, P>
where
    T: RefinedSample,
    P: Predicate<T> + PredicateSchema<T> + 'static,
{
    type Parameters = ();
    type Strategy = RefinedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        let schema = P::schema();
        RefinedStrategy {
            inner: T::__refined_strategy_for::<P>(&schema),
            empty: matches!(schema, Schema::Empty),
        }
    }
}

/// Sealed helper executing schema-derived boundary assertions for a carrier.
pub trait BoundaryProbe: Sealed + Value + Sized {
    /// Run boundary matrix assertions for domain type `D`.
    fn assert_domain_boundaries<D: DomainType<Raw = Self>>() {
        Self::try_assert_domain_boundaries::<D>();
    }

    /// Run boundary assertions and return whether any probe executed.
    fn try_assert_domain_boundaries<D: DomainType<Raw = Self>>() -> bool;
}

fn assert_int_boundaries_impl(
    schema: &Schema,
    carrier_min: i128,
    carrier_max: i128,
    try_ok: &mut dyn FnMut(i128) -> bool,
) -> bool {
    let (min, max, excludes_zero) = match *schema {
        Schema::IntInterval { min, max } => (min, max, false),
        Schema::NonZeroIntInterval { min, max } => (min, max, true),
        _ => return false,
    };
    let mid = min.wrapping_add_unsigned(max.abs_diff(min) / 2);
    let points = [min, max, mid, -1, 1];
    let count = if excludes_zero { 5 } else { 3 };
    for (index, &v) in points[..count].iter().enumerate() {
        if points[..index].contains(&v) || (excludes_zero && v == 0) {
            continue;
        }
        assert!(try_ok(v), "schema value {v} must be accepted");
        assert!(schema.denotes_i128(v));
    }
    if excludes_zero {
        assert!(!try_ok(0), "0 must be rejected for non-zero integer schema");
        assert!(!schema.denotes_i128(0));
    }
    if let Some(below) = min.checked_sub(1).filter(|&v| v >= carrier_min) {
        assert!(!try_ok(below), "min - 1 ({below}) must be rejected");
        assert!(!schema.denotes_i128(below));
    }
    if let Some(above) = max.checked_add(1).filter(|&v| v <= carrier_max) {
        assert!(!try_ok(above), "max + 1 ({above}) must be rejected");
        assert!(!schema.denotes_i128(above));
    }
    true
}

fn assert_int_boundaries<T: Numeric, D: DomainType<Raw = T>>() -> bool {
    let schema = D::schema();
    assert_int_boundaries_impl(&schema, T::MIN_I128, T::MAX_I128, &mut |v| {
        T::from_i128(v).is_some_and(|raw| D::try_new(raw).is_ok())
    })
}

macro_rules! impl_int_boundary_probe {
    ($($ty:ty),* $(,)?) => {
        $(
            impl BoundaryProbe for $ty {
                fn try_assert_domain_boundaries<D: DomainType<Raw = Self>>() -> bool {
                    assert_int_boundaries::<$ty, D>()
                }
            }
        )*
    };
}

impl_int_boundary_probe!(
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    usize,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroUsize,
);

fn synthesize_utf8_str(chars: usize, bytes: usize, filler: char, suffix: &str) -> Option<String> {
    let mut out = String::new();
    out.try_reserve_exact(bytes.checked_add(suffix.len())?).ok()?;
    let width = filler.len_utf8();
    let mut extra = bytes - chars * width;

    for _ in 0..chars {
        let added = extra.min(4 - width);
        extra -= added;
        out.push(if added == 0 { filler } else { ['é', '中', '🦀'][width + added - 2] });
    }
    out.push_str(suffix);
    Some(out)
}

fn boundary_lengths(lo: usize, hi: Option<usize>) -> impl Iterator<Item = (usize, &'static str)> {
    [
        Some((lo, "minimum must be accepted")),
        lo.checked_sub(1).map(|n| (n, "min - 1 must be rejected")),
        hi.map(|n| (lo.midpoint(n), "midpoint must be accepted")),
        hi.map(|n| (n, "maximum must be accepted")),
        hi.and_then(|n| n.checked_add(1)).map(|n| (n, "max + 1 must be rejected")),
    ]
    .into_iter()
    .flatten()
}

fn assert_str_boundaries_impl(schema: &Schema, try_ok: &mut dyn FnMut(String) -> bool) -> bool {
    let Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque: false } =
        *schema
    else {
        return false;
    };
    if charset.is_empty() {
        assert_eq!(
            try_ok(String::new()),
            schema.denotes_str(""),
            "schema empty string must be accepted"
        );
        for bad in ["\0", "a"] {
            assert!(!try_ok(String::from(bad)), "excluded char must be rejected");
        }
        return true;
    }
    let alphabet = charset.ascii_chars();
    let good = alphabet
        .iter()
        .copied()
        .find(|c| !c.is_whitespace())
        .or_else(|| alphabet.first().copied())
        .unwrap_or('é');
    let narrow = good.len_utf8();
    let wide = if charset.allow_non_ascii { 4 } else { 1 };
    let lo = min_chars.max(min_bytes.div_ceil(wide));
    let hi = crate::algebra::schema::min_opt(max_chars, max_bytes.map(|n| n / narrow));

    let mut ran = false;
    let mut seen = Vec::new();
    let mut check = |chars: usize, bytes: usize, reason: &str| {
        if !seen.contains(&(chars, bytes)) {
            let Some(value) = synthesize_utf8_str(chars, bytes, good, "") else { return };
            seen.push((chars, bytes));
            ran = true;
            let expected = schema.denotes_str(&value);
            assert_eq!(try_ok(value), expected, "{reason} ({chars} chars, {bytes} bytes)");
        }
    };
    for (chars, reason) in boundary_lengths(lo, hi) {
        let bytes = min_bytes.clamp(chars.saturating_mul(narrow), chars.saturating_mul(wide));
        check(chars, bytes, reason);
    }
    // Keep the ASCII minimum and its neighbor when they fit; otherwise shorten
    // the narrowest feasible scalar count by one byte.
    if narrow == 1 && min_bytes > 0 && min_bytes >= min_chars {
        if max_chars.is_some_and(|max| min_bytes > max) {
            check(lo, min_bytes - 1, "min - 1 must be rejected");
        } else {
            check(min_bytes, min_bytes, "minimum must be accepted");
            check(min_bytes - 1, min_bytes - 1, "min - 1 must be rejected");
        }
    }

    // Probe byte-length boundaries with a legal scalar count whenever one exists.
    if min_bytes > 0 || max_bytes.is_some() {
        let first = min_bytes.max(lo.saturating_mul(narrow));
        let last =
            crate::algebra::schema::min_opt(max_bytes, max_chars.map(|n| n.saturating_mul(wide)));
        for (bytes, reason) in boundary_lengths(first, last) {
            let fewest = bytes.div_ceil(wide);
            let most = bytes / narrow;
            if fewest <= most {
                check(max_chars.unwrap_or(most).clamp(fewest, most), bytes, reason);
            }
        }
    }

    // Keep the repeated excluded character and also isolate a single violation.
    let mut candidates =
        ['\0', '\x01', '!', '@', '#'].into_iter().chain('\0'..='\x7f').chain(['é']);
    if let Some(bad) = candidates.find(|&ch| !charset.contains(ch)) {
        let count = min_chars.max(min_bytes).max(1);
        if count > 1
            && let Some(repeated) =
                synthesize_utf8_str(count, count.saturating_mul(bad.len_utf8()), bad, "")
        {
            ran = true;
            assert!(!try_ok(repeated), "excluded char must be rejected");
        }
        let needed = min_bytes.saturating_sub(bad.len_utf8());
        let rest = min_chars.saturating_sub(1).max(needed.div_ceil(wide));
        let bytes = needed.max(rest.saturating_mul(narrow));
        if let Some(value) = synthesize_utf8_str(rest, bytes, good, bad.encode_utf8(&mut [0; 4])) {
            ran = true;
            assert!(!try_ok(value), "excluded char must be rejected");
        }
    }
    ran
}

impl BoundaryProbe for String {
    fn try_assert_domain_boundaries<D: DomainType<Raw = Self>>() -> bool {
        let schema = D::schema();
        assert_str_boundaries_impl(&schema, &mut |s| {
            <D::Predicate as Predicate<Self>>::check(&s).is_ok()
        })
    }
}

/// Run [`assert_boundaries`] and return `false` if no probes ran, such as when
/// the domain schema is opaque. Any schema-vs-predicate disagreement still panics.
#[must_use]
pub fn try_assert_boundaries<D>() -> bool
where
    D: DomainType,
    D::Raw: BoundaryProbe,
{
    D::Raw::try_assert_domain_boundaries::<D>()
}

/// Assert the boundary test matrix (`min`, `min - 1`, `max`, `max + 1`,
/// midpoint, and excluded character classes) derived directly from
/// [`DomainType::schema`]. String probes that cannot reserve their bytes are skipped.
/// Use [`try_assert_boundaries`] to detect skipped checks.
pub fn assert_boundaries<D>()
where
    D: DomainType,
    D::Raw: BoundaryProbe,
{
    D::Raw::assert_domain_boundaries::<D>();
}

/// Run a property test checking that `check` holds across samples drawn from
/// `strategy` without panicking.
///
/// # Panics
///
/// Panics with the shrunk counterexample if `check` panics or fails for any
/// generated sample, or panics with `Err(TestError::Abort(...))` (with zero
/// counterexample) if `strategy` aborts generation (for example, an empty
/// interval or exhausted filter retries).
pub fn prop_total<S, F>(strategy: S, check: F)
where
    S: Strategy,
    S::Value: core::fmt::Debug,
    F: Fn(S::Value),
{
    let mut runner = TestRunner::new(Config::with_cases(64));
    let result = runner.run(&strategy, |val| {
        check(val);
        Ok(())
    });
    assert!(result.is_ok(), "prop_total failed: {result:?}");
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod test_support {
    pub mod methods {
        use alloc::{
            boxed::Box, collections::BTreeMap, format, string::String, sync::Arc, vec, vec::Vec,
        };
        use core::marker::PhantomData;

        use proptest::num::u8::BinarySearch;
        use proptest::strategy::{BoxedStrategy, Just, Strategy, ValueTree};

        use super::super::{
            DistinctByVecStrategy, DistinctMapStrategy, DistinctMapTree, DistinctPredVecStrategy,
            DistinctVecStrategy, DistinctVecTree, DpStringStrategy, DpStringTree,
            EmptyPlanStrategy, Ranks, all_distinct_ord, rejecting_strategy, utf8_pools,
        };
        use super::scripted::{Probe, probe_key, scripted_child};
        use super::{CharSet, sampler};
        use crate::algebra::schema::StrTrimMode;

        pub fn empty_plan(reason: &'static str) {
            let plan = EmptyPlanStrategy::<u8> { reason, _marker: PhantomData };
            assert_eq!(plan.new_tree(&mut sampler(0)).err().unwrap().message(), reason);
        }

        pub fn words(letter: char) {
            let ascii = CharSet::literal(letter);
            let both = ascii.union(CharSet::literal('é'));
            // Enumerate the legal words for each tiny plan. A third width
            // changes the sampling path even when it cannot fit.
            for (chars, bytes, alphabet, wide, path, trim, expected) in [
                (
                    2,
                    3,
                    both,
                    &['é'][..],
                    false,
                    StrTrimMode::None,
                    vec![format!("{letter}é"), format!("é{letter}")],
                ),
                (
                    2,
                    3,
                    both,
                    &['é', '中'],
                    false,
                    StrTrimMode::None,
                    vec![format!("{letter}é"), format!("é{letter}")],
                ),
                (
                    2,
                    3,
                    both,
                    &['é'],
                    true,
                    StrTrimMode::None,
                    vec![format!("{letter}é"), format!("é{letter}")],
                ),
                (
                    4,
                    7,
                    CharSet::literal(' ').union(CharSet::literal('é')),
                    &['é'],
                    false,
                    StrTrimMode::Ascii,
                    vec![String::from("é éé"), String::from("éé é")],
                ),
                (
                    3,
                    3,
                    ascii.union(CharSet::literal('/')),
                    &[],
                    true,
                    StrTrimMode::None,
                    vec![format!("{letter}/{letter}"), format!("{letter}{letter}{letter}")],
                ),
                (
                    3,
                    3,
                    CharSet::literal('.'),
                    &[],
                    false,
                    StrTrimMode::None,
                    vec![String::from("...")],
                ),
            ] {
                let plan = Arc::new(utf8_pools(alphabet, Some(wide), path, trim));
                let strategy = DpStringStrategy { nc: chars, nb: bytes, plan };
                let mut seen = (0..16)
                    .map(|seed| strategy.new_tree(&mut sampler(seed)).unwrap().current())
                    .collect::<Vec<_>>();
                seen.sort();
                seen.dedup();
                assert_eq!(seen, expected);
            }
        }

        // Only the second character can shrink. Its offset follows a wide character.
        fn word(letter: char) -> DpStringTree {
            let set = CharSet::literal('é');
            DpStringTree {
                plan: Arc::new(utf8_pools(set, Some(&['é', letter]), false, StrTrimMode::None)),
                ranks: vec![Ranks::default(), Ranks { drawn: [0, 1], visible: [0, 1] }],
                word: format!("é{letter}"),
                cursor: 0,
                offset: 0,
                search: None,
            }
        }

        pub fn word_current(letter: char) {
            let tree = word(letter);
            assert_eq!(tree.current(), format!("é{letter}"));
        }

        pub fn word_simplify(letter: char) {
            let mut tree = word(letter);
            assert!(tree.simplify());
            assert_eq!(tree.current(), "éé");
            assert!(!tree.simplify());
        }

        pub fn word_complicate(letter: char) {
            let mut tree = word(letter);
            assert!(!tree.complicate());
            assert!(tree.simplify());
            assert!(tree.complicate());
            assert_eq!(tree.current(), format!("é{letter}"));
            assert!(!tree.complicate());
        }

        fn vector(first: u8) -> DistinctVecTree<u8> {
            DistinctVecTree::new(
                vec![Box::new(Just(first)), Box::new(BinarySearch::new(1))],
                1,
                Box::new(all_distinct_ord),
            )
        }

        pub fn vec_current(first: u8) {
            let mut tree = vector(first);
            assert_eq!(tree.current(), [first, 1]);
            assert!(tree.simplify());
            assert_eq!(tree.current(), [1]);
        }

        pub fn vec_simplify(first: u8) {
            let mut tree = vector(first);
            for expected in [vec![1], vec![first]] {
                assert!(tree.simplify());
                assert_eq!(tree.current(), expected);
                assert!(tree.complicate());
            }
            assert!(tree.simplify());
            assert_eq!(tree.current(), [first, 0]);
            assert!(!tree.simplify());
        }

        pub fn vec_complicate(first: u8) {
            let mut tree = vector(first);
            assert!(!tree.complicate());
            for _ in 0..3 {
                assert!(tree.simplify());
                assert!(tree.complicate());
                assert_eq!(tree.current(), [first, 1]);
                assert!(!tree.complicate());
            }
        }

        fn map(value: u8) -> DistinctMapTree<u8, u8> {
            DistinctMapTree::new(
                vec![
                    (Box::new(Just(0)), Box::new(Just(value))),
                    (Box::new(BinarySearch::new(1)), Box::new(BinarySearch::new(1))),
                ],
                1,
            )
        }

        pub fn map_current(value: u8) {
            let mut tree = map(value);
            assert_eq!(tree.current(), BTreeMap::from([(0, value), (1, 1)]));
            assert!(tree.simplify());
            assert_eq!(tree.current(), BTreeMap::from([(1, 1)]));
        }

        pub fn map_simplify(value: u8) {
            let mut tree = map(value);
            assert!(tree.simplify());
            for pair in [(0, 1), (0, 0)] {
                assert!(tree.simplify());
                assert_eq!(tree.current(), BTreeMap::from([pair]));
            }
            assert!(!tree.simplify());
            // Keep both entries. Key 1 cannot move to 0, but its value can.
            let mut tree = map(value);
            for _ in 0..2 {
                assert!(tree.simplify());
                assert!(tree.complicate());
            }
            assert!(tree.simplify());
            assert_eq!(tree.current(), BTreeMap::from([(0, value), (1, 1)]));
            assert!(tree.simplify());
            assert_eq!(tree.current(), BTreeMap::from([(0, value), (1, 0)]));
            assert!(!tree.simplify());
        }

        pub fn map_complicate(value: u8) {
            let mut tree = map(value);
            assert!(!tree.complicate());
            assert!(tree.simplify());
            assert!(tree.complicate());
            assert_eq!(tree.current(), BTreeMap::from([(0, value), (1, 1)]));
            let mut tree = map(value);
            assert!(tree.simplify());
            for _ in 0..2 {
                assert!(tree.simplify());
                assert!(tree.complicate());
                assert_eq!(tree.current(), BTreeMap::from([(1, 1)]));
                assert!(!tree.complicate());
            }
        }

        fn probe(key: u8, payload: u8) -> Probe {
            Probe { axis: 0, cells: [key, payload, 0] }
        }

        // A two-item request gets 64 attempts. Leave a sentinel for the
        // next draw to distinguish exhaustion from stopping early.
        fn draw_errors<S: Strategy>(key: u8, build: impl Fn(BoxedStrategy<Probe>) -> S) {
            let mut draws = vec![probe(key, 0); 64];
            let sentinel = probe(!key, 1);
            draws.push(sentinel);
            let child = scripted_child(draws);
            let mut runner = sampler(0);
            let failed = build(rejecting_strategy("child failed"));
            assert_eq!(failed.new_tree(&mut runner).err().unwrap().message(), "child failed");
            let error = build(child.clone()).new_tree(&mut runner).err().unwrap();
            assert_eq!(
                error.message(),
                "carrier exhausted before reaching minimum distinct cardinality"
            );
            assert_eq!(child.new_tree(&mut runner).unwrap().current(), sentinel);
        }

        pub fn distinct(key: u8) {
            let build = |elem_strat| DistinctVecStrategy {
                len_strat: Just(2).boxed(),
                elem_strat,
                min_len: 2,
            };
            draw_errors(key, build);
            let (a, b) = (probe(key, 0), probe(!key, 0));
            let tree = build(scripted_child(vec![a, a, b])).new_tree(&mut sampler(0)).unwrap();
            assert_eq!(tree.current(), [a, b]);
        }

        pub fn by_key(key: u8) {
            let build = |elem_strat| DistinctByVecStrategy {
                len_strat: Just(2).boxed(),
                elem_strat,
                min_len: 2,
                key_fn: probe_key,
                _key: PhantomData,
            };
            draw_errors(key, build);
            let (a, b, c) = (probe(key, 0), probe(key, 1), probe(!key, 0));
            let tree = build(scripted_child(vec![a, b, c])).new_tree(&mut sampler(0)).unwrap();
            assert_eq!(tree.current(), [a, c]);
            assert!((tree.is_valid)(&vec![a, c]));
            assert!(!(tree.is_valid)(&vec![a, b]));
        }

        pub fn entries(key: u8) {
            let (a, b) = (probe(key, 0), probe(!key, 0));
            let build = |key_strat| DistinctMapStrategy {
                len_strat: Just(2).boxed(),
                key_strat,
                min_len: 2,
                val_strat: scripted_child(vec![b, a]),
            };
            draw_errors(key, build);
            let tree = build(scripted_child(vec![a, a, b])).new_tree(&mut sampler(0)).unwrap();
            assert_eq!(tree.current(), BTreeMap::from([(a, b), (b, a)]));
            let mut failed = build(scripted_child(vec![a]));
            failed.val_strat = rejecting_strategy("value failed");
            assert_eq!(failed.new_tree(&mut sampler(0)).err().unwrap().message(), "value failed");
        }

        pub fn partners(key: u8) {
            // Both columns must differ. Each candidate conflicts with the
            // initial draw, but the last two work together.
            let unique = |rows: &Vec<Probe>| {
                rows.iter().enumerate().all(|(i, a)| {
                    rows[..i].iter().all(|b| a.cells[0] != b.cells[0] && a.cells[1] != b.cells[1])
                })
            };
            let build = |elem_strat, target, min_len, multiple| DistinctPredVecStrategy::<Probe> {
                len_strat: Just(target).boxed(),
                elem_strat,
                min_len,
                multiple,
                is_fresh: unique,
                is_valid: unique,
                order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
            };
            for (min, multiple) in [(2, true), (2, false)] {
                draw_errors(key, |child| build(child, 2, min, multiple));
            }
            let (a, b, c) = (probe(key, 0), probe(key, 1), probe(!key, 0));
            let tree =
                build(scripted_child(vec![a, b, c]), 2, 2, true).new_tree(&mut sampler(0)).unwrap();
            assert_eq!(tree.current(), [b, c]);
            for (target, min) in [(2, 1), (3, 2)] {
                let draws = vec![a, b, c, probe(!key, 1), probe(key.wrapping_add(2), 2)];
                let tree = build(scripted_child(draws), target, min, true)
                    .new_tree(&mut sampler(0))
                    .unwrap();
                assert_eq!(
                    tree.current(),
                    &[a, probe(!key, 1), probe(key.wrapping_add(2), 2)][..target]
                );
            }
        }
    }

    // Fixed tests replay the same draws. Properties vary the seed for each check.
    pub mod sampling {
        #[cfg(feature = "url")]
        pub fn url_path_shrinks(seed: u64) -> usize {
            use super::super::http_url_strategy;
            use super::UrlDom;

            let fails = |url: &UrlDom| url.as_inner().path().split('/').any(|s| s.len() >= 9);
            let mut r = runner(seed);
            let strategy = http_url_strategy::<UrlDom>();
            let mut long = 0;
            for _ in 0..64 {
                let mut tree = strategy.new_tree(&mut r).unwrap();
                if !fails(&tree.current()) {
                    continue;
                }
                long += 1;
                let mut more = tree.simplify();
                while more {
                    more = if fails(&tree.current()) { tree.simplify() } else { tree.complicate() };
                }
                assert_eq!(tree.current().as_inner().path(), "/xxxxxxxxx");
            }
            long
        }

        #[cfg(feature = "url")]
        pub fn url_shapes(seed: u64) {
            use super::super::http_url_strategy;
            use super::UrlDom;

            let mut r = runner(seed);
            let strategy = http_url_strategy::<UrlDom>();
            let mut ports = BTreeSet::new();
            let mut queries = BTreeSet::new();
            let mut hosts = BTreeSet::new();
            let mut short = 0;
            let mut longest = 0;
            for _ in 0..256 {
                let url = strategy.new_tree(&mut r).unwrap().current().into_inner();
                let raw = url.as_str();
                assert_eq!(url::Url::parse(raw).unwrap().as_str(), raw);
                assert_eq!(url.username(), "");
                assert!(url.password().is_none());
                assert!(url.fragment().is_none());
                assert!(raw.len() <= 2048);
                short += usize::from(raw.len() <= 64);
                longest = longest.max(raw.len());
                ports.insert(url.port());
                queries.insert(url.query().map(String::from));
                hosts.insert(String::from(url.host_str().unwrap()));
            }
            assert!(short > 128);
            assert!(longest > 1024);
            assert!(hosts.contains("[::1]"));
            assert!(hosts.contains("127.0.0.1"));
            assert_eq!(ports, BTreeSet::from([None, Some(8080), Some(65535)]));
            assert_eq!(queries, BTreeSet::from([None, Some("a=b".into()), Some("x=1&y=2".into())]));
        }

        use super::super::{
            RefinedSample, bounded_map_strategy, bounded_vec_strategy,
            vec_distinct_by_domain_strategy, vec_distinct_domain_strategy,
        };
        use super::{PredSchema, TestDom};
        use crate::{
            And, CharLiteral, CharOr, Distinct, DistinctBy, DistinctChecker, DomainType,
            DuplicateError, EachChar, LenBytes, LenChars, LenItems, Refined, StrRule,
            check_distinct_by,
        };
        use alloc::{collections::BTreeSet, string::String, vec, vec::Vec};
        use proptest::{
            arbitrary::any,
            strategy::{Strategy, ValueTree},
            test_runner::{Config, RngSeed, TestRunner},
        };

        fn config() -> Config {
            Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            }
        }

        pub fn vary(check: fn(u64)) {
            TestRunner::new(config())
                .run(&any::<u64>(), |seed| {
                    check(seed);
                    Ok(())
                })
                .unwrap();
        }

        fn runner(seed: u64) -> TestRunner {
            TestRunner::new(Config { rng_seed: RngSeed::Fixed(seed), ..config() })
        }

        pub fn floats(seed: u64) {
            type Gap = And<crate::FloatInRange<0, 1, 1, 10>, crate::FloatInRange<1, 2, 1, 1>>;
            let mut r = runner(seed);
            for _ in 0..64 {
                assert_eq!(
                    bounded_vec_strategy::<Refined<f32, Gap>>(0, 1)
                        .new_tree(&mut r)
                        .unwrap()
                        .current()
                        .as_slice(),
                    []
                );
                assert_eq!(
                    bounded_vec_strategy::<Refined<f64, Gap>>(0, 1)
                        .new_tree(&mut r)
                        .unwrap()
                        .current()
                        .as_slice(),
                    []
                );
            }
        }

        type Empty = Refined<String, StrRule<And<LenChars<1, 1>, LenBytes<0, 0>>>>;

        fn check_forwarded_errors(r: &mut TestRunner) {
            #[derive(Debug, Clone)]
            struct Mixed;
            impl proptest::arbitrary::Arbitrary for Mixed {
                type Parameters = ();
                type Strategy = Self;
                fn arbitrary_with((): ()) -> Self {
                    Self
                }
            }
            impl Strategy for Mixed {
                type Tree = proptest::strategy::Just<Self>;
                type Value = Self;
                fn new_tree(&self, r: &mut TestRunner) -> proptest::strategy::NewTree<Self> {
                    if any::<bool>().new_tree(r).unwrap().current() {
                        any::<Empty>().new_tree(r)?;
                    }
                    Ok(proptest::strategy::Just(Self))
                }
            }
            let mixed = bounded_vec_strategy::<Mixed>(0, 1);
            let mut outcomes = [0; 3];
            for _ in 0..128 {
                let index = mixed.new_tree(r).map_or(2, |t| t.current().len());
                outcomes[index] += 1;
            }
            assert!(outcomes.into_iter().all(|n| n > 0), "{outcomes:?}");
        }

        pub fn empty_child(seed: u64) {
            #[derive(Debug)]
            struct Broken;
            impl proptest::arbitrary::Arbitrary for Broken {
                type Parameters = ();
                type Strategy = proptest::strategy::BoxedStrategy<Self>;
                fn arbitrary_with((): ()) -> Self::Strategy {
                    super::super::rejecting_strategy("empty string schema")
                }
            }
            type NoVec = Refined<Vec<bool>, And<LenItems<1, 1>, LenItems<0, 0>>>;
            type NoMap = Refined<
                alloc::collections::BTreeMap<bool, bool>,
                And<crate::LenEntries<1, 1>, crate::LenEntries<0, 0>>,
            >;
            type NoInt = Refined<u8, And<crate::Within<1, 2>, crate::Within<4, 5>>>;
            type Items = TestDom<Vec<Empty>, And<LenItems<0, 2>, Distinct>, PredSchema>;
            type Nested = Refined<Vec<Empty>, LenItems<0, 1>>;
            let mut r = runner(seed);
            let nested = bounded_vec_strategy::<Nested>(1, 1);
            let empty = any::<Empty>();
            assert!(empty.clone().new_tree(&mut r).is_err());
            assert!(empty.new_tree(&mut r).is_err());
            let broken = bounded_vec_strategy::<Broken>(0, 1);
            let mut errors = 0;
            for _ in 0..64 {
                assert_eq!(nested.new_tree(&mut r).unwrap().current()[0].as_inner().as_slice(), []);
                assert_eq!(
                    bounded_vec_strategy::<NoVec>(0, 1)
                        .new_tree(&mut r)
                        .unwrap()
                        .current()
                        .as_slice(),
                    []
                );
                assert_eq!(
                    bounded_vec_strategy::<NoMap>(0, 1)
                        .new_tree(&mut r)
                        .unwrap()
                        .current()
                        .as_slice(),
                    []
                );
                assert_eq!(
                    bounded_vec_strategy::<NoInt>(0, 1)
                        .new_tree(&mut r)
                        .unwrap()
                        .current()
                        .as_slice(),
                    []
                );
                errors += usize::from(broken.new_tree(&mut r).is_err());
            }
            assert!((1..64).contains(&errors));
            check_forwarded_errors(&mut r);
            for hi in [0, 1, 2] {
                let plain = bounded_vec_strategy::<Empty>(0, hi);
                let ordered = vec_distinct_domain_strategy::<Items, Empty>(0, hi);
                let projected =
                    vec_distinct_by_domain_strategy::<Items, Empty, _, _>(0, hi, Empty::as_inner);
                let refined = Vec::<Empty>::refined_strategy::<And<LenItems<0, 2>, Distinct>>();
                let keys = bounded_map_strategy::<Empty, u8>(0, hi);
                let values = bounded_map_strategy::<u8, Empty>(0, hi);
                for _ in 0..16 {
                    let mut tree = plain.new_tree(&mut r).unwrap();
                    assert_eq!(tree.current().as_slice(), []);
                    assert!(!tree.simplify());
                    assert_eq!(
                        ordered.new_tree(&mut r).unwrap().current().as_inner().as_slice(),
                        []
                    );
                    assert_eq!(
                        projected.new_tree(&mut r).unwrap().current().as_inner().as_slice(),
                        []
                    );
                    assert_eq!(
                        refined.new_tree(&mut r).unwrap().current().as_inner().as_slice(),
                        []
                    );
                    assert!(keys.new_tree(&mut r).unwrap().current().is_empty());
                    assert!(values.new_tree(&mut r).unwrap().current().is_empty());
                }
            }
            assert!(bounded_vec_strategy::<Empty>(1, 2).new_tree(&mut r).is_err());
            assert!(bounded_map_strategy::<Empty, u8>(1, 1).new_tree(&mut r).is_err());
            assert_eq!(
                bounded_vec_strategy::<u8>(1, 1).new_tree(&mut r).unwrap().current().len(),
                1
            );
        }

        pub fn hex_words(seed: u64) {
            use super::super::str_domain_strategy_from_pred;
            use crate::{AsciiHexLower, LenBytesEither};

            type Hex = TestDom<
                String,
                StrRule<And<LenBytesEither<40, 64>, EachChar<AsciiHexLower>>>,
                PredSchema,
            >;
            let strategy = str_domain_strategy_from_pred::<Hex>(false);
            let mut r = runner(seed);
            let mut control = r.clone();
            let mut lengths = BTreeSet::new();
            let mut digits = BTreeSet::new();
            for _ in 0..32 {
                // One group choice, then one width and one digit per position.
                let group = (0..2usize).new_tree(&mut control).unwrap().current();
                let expected: String = (0..[40, 64][group])
                    .map(|_| {
                        let _width = (0..1usize).new_tree(&mut control).unwrap();
                        let digit = (0..16usize).new_tree(&mut control).unwrap().current();
                        char::from(b"0123456789abcdef"[digit])
                    })
                    .collect();
                // Only the group selection needs a flat-map child runner.
                let _child = control.new_rng();
                let mut tree = strategy.new_tree(&mut r).unwrap();
                let word = tree.current().into_inner();
                assert_eq!(word, expected);
                lengths.insert(word.len());
                digits.extend(word.bytes());
                while tree.simplify() {
                    let smaller = tree.current().into_inner();
                    assert!(matches!(smaller.len(), 40 | 64));
                    assert!(smaller.bytes().all(|b| b"0123456789abcdef".contains(&b)));
                }
                assert_eq!(tree.current().into_inner(), "0".repeat(40));
            }
            assert_eq!(lengths, BTreeSet::from([40, 64]));
            assert_eq!(digits.len(), 16);
        }

        pub fn finite_lengths(seed: u64) {
            type Atom = Refined<String, StrRule<And<LenBytes<0, 17>, EachChar<CharLiteral<'a'>>>>>;
            let mut r = runner(seed);
            let keys = bounded_map_strategy::<Atom, u8>(18, 18).new_tree(&mut r).unwrap().current();
            assert!(keys.keys().enumerate().all(|(i, k)| *k.as_inner() == "a".repeat(i)));
            let wide = bounded_vec_strategy::<()>(0, 64);
            let draws: usize =
                (0..4096).map(|_| wide.new_tree(&mut r).unwrap().current().len()).sum();
            assert!((10 * 4096..13 * 4096).contains(&draws), "{draws}");
            let vecs = bounded_vec_strategy::<()>(0, 18);
            let maps = bounded_map_strategy::<u8, ()>(0, 18);
            let mut lengths = [BTreeSet::new(), BTreeSet::new()];
            for _ in 0..131_072 {
                lengths[0].insert(vecs.new_tree(&mut r).unwrap().current().len());
                lengths[1].insert(maps.new_tree(&mut r).unwrap().current().len());
                if lengths.iter().all(|s| s.len() == 19) {
                    break;
                }
            }
            for seen in lengths {
                assert_eq!(seen, (0..=18).collect());
            }
        }

        pub fn boolean_draws(seed: u64) {
            use super::super::{DistinctMapStrategy, DistinctPredVecStrategy, DistinctVecStrategy};
            use crate::PredicateSchema;
            use alloc::{collections::BTreeMap, rc::Rc};
            use core::cell::Cell;
            use proptest::strategy::{Just, NewTree};

            // A retry still produces a valid pair, but costs an extra child draw.
            #[derive(Debug)]
            struct Alternating {
                first: bool,
                draws: Cell<usize>,
            }

            impl Strategy for Alternating {
                type Tree = Just<bool>;
                type Value = bool;

                fn new_tree(&self, _: &mut TestRunner) -> NewTree<Self> {
                    let index = self.draws.replace(self.draws.get() + 1);
                    Ok(Just(self.first ^ (index % 2 == 1)))
                }
            }

            let mut r = runner(seed);
            for first in [false, true] {
                let keys = Rc::new(Alternating { first, draws: Cell::new(0) });
                let plain = DistinctVecStrategy {
                    len_strat: Just(2).boxed(),
                    elem_strat: keys.clone().boxed(),
                    min_len: 2,
                };
                assert_eq!(plain.new_tree(&mut r).unwrap().current(), [first, !first]);
                assert_eq!(keys.draws.replace(0), 1);

                let refined = DistinctPredVecStrategy {
                    len_strat: Just(2).boxed(),
                    elem_strat: keys.clone().boxed(),
                    min_len: 2,
                    multiple: false,
                    is_fresh: Distinct::__vec_last_is_fresh,
                    is_valid: super::super::all_distinct_ord,
                    order: Distinct::__vec_order,
                };
                assert_eq!(refined.new_tree(&mut r).unwrap().current(), [first, !first]);
                assert_eq!(keys.draws.replace(0), 1);

                let values = Rc::new(Alternating { first: false, draws: Cell::new(0) });
                let map = DistinctMapStrategy {
                    len_strat: Just(2).boxed(),
                    key_strat: keys.clone().boxed(),
                    val_strat: values.clone().boxed(),
                    min_len: 2,
                };
                let expected = BTreeMap::from([(first, false), (!first, true)]);
                assert_eq!(map.new_tree(&mut r).unwrap().current(), expected);
                assert_eq!(keys.draws.get(), 1);
                assert_eq!(values.draws.get(), 2);
            }
        }

        pub fn booleans(seed: u64) {
            type Flags = TestDom<Vec<bool>, And<LenItems<0, 18>, Distinct>, PredSchema>;
            let mut r = runner(seed);
            let exhausted = "carrier exhausted before reaching minimum distinct cardinality";
            for (max, map_error, vec_error) in [
                (2, "empty map length interval", "empty distinct vec length interval"),
                (3, exhausted, exhausted),
            ] {
                let map = bounded_map_strategy::<bool, u8>(3, max);
                let vec = vec_distinct_domain_strategy::<Flags, bool>(3, max);
                assert_eq!(map.new_tree(&mut r).err().unwrap().message(), map_error);
                assert_eq!(vec.new_tree(&mut r).err().unwrap().message(), vec_error);
            }
            let mut control = runner(seed);
            let flags = vec_distinct_domain_strategy::<Flags, bool>(0, 18);
            let feasible = vec_distinct_domain_strategy::<Flags, bool>(0, 2);
            let by_key =
                |max| vec_distinct_by_domain_strategy::<Flags, bool, bool, _>(0, max, |b| b);
            let (keyed, feasible_keyed) = (by_key(18), by_key(2));
            let refined = any::<Refined<Vec<bool>, And<LenItems<0, 18>, Distinct>>>();
            let feasible_refined = any::<Refined<Vec<bool>, And<LenItems<0, 2>, Distinct>>>();
            let maps = bounded_map_strategy::<bool, bool>(0, 18);
            let mut vectors = BTreeSet::new();
            let mut tables = BTreeSet::new();
            for _ in 0..256 {
                let v = flags.new_tree(&mut r).unwrap().current().into_inner();
                assert_eq!(v, feasible.new_tree(&mut control).unwrap().current().into_inner());
                vectors.insert(v);
                let v = keyed.new_tree(&mut r).unwrap().current().into_inner();
                assert_eq!(
                    v,
                    feasible_keyed.new_tree(&mut control).unwrap().current().into_inner()
                );
                let v = refined.new_tree(&mut r).unwrap().current().into_inner();
                assert_eq!(
                    v,
                    feasible_refined.new_tree(&mut control).unwrap().current().into_inner()
                );
                let map = maps.new_tree(&mut r).unwrap().current();
                assert_eq!(
                    map,
                    bounded_map_strategy::<bool, bool>(0, 2)
                        .new_tree(&mut control)
                        .unwrap()
                        .current()
                );
                tables.insert(map);
            }
            assert_eq!(
                vectors,
                BTreeSet::from([
                    vec![],
                    vec![false],
                    vec![true],
                    vec![true, false],
                    vec![false, true]
                ])
            );
            assert_eq!(tables.len(), 9);
        }

        pub fn trimmed_scalars(seed: u64) {
            use super::super::StrTrimMode;
            use crate::algebra::{CharSet, Schema};

            let mut r = runner(seed);
            for width in [2, 3, 4] {
                for opaque in [false, true] {
                    let schema = Schema::Str {
                        min_chars: 1,
                        max_chars: Some(1),
                        min_bytes: width,
                        max_bytes: Some(width),
                        charset: CharSet::ANY,
                        opaque,
                    };
                    let hint = super::super::StrSampleHint {
                        trim_mode: StrTrimMode::Unicode,
                        ..super::super::StrSampleHint::default()
                    };
                    let trimmed = super::super::raw_str_strategy_with_hint(&schema, &hint);
                    let mut words = BTreeSet::new();
                    for _ in 0..4_096 {
                        let word = trimmed.new_tree(&mut r).unwrap().current();
                        assert_eq!((word.len(), word.trim()), (width, word.as_str()));
                        words.insert(word);
                    }
                    assert!(words.len() > 500, "{}", words.len());
                    for _ in 0..64 {
                        let mut tree = trimmed.new_tree(&mut r).unwrap();
                        let mut previous = tree.current();
                        while tree.simplify() {
                            let smaller = tree.current();
                            assert!(smaller < previous, "{smaller:?} after {previous:?}");
                            assert_eq!(smaller.trim(), smaller);
                            previous = smaller;
                        }
                        let least = ["\u{80}", "\u{800}", "\u{10000}"][width - 2];
                        assert_eq!(previous, least);
                    }
                }
            }
        }

        pub fn scalars(seed: u64) {
            use super::super::StrTrimMode;
            type Five = Refined<
                String,
                StrRule<
                    And<
                        LenChars<1, 1>,
                        And<
                            LenBytes<2, 2>,
                            EachChar<
                                CharOr<
                                    CharLiteral<'é'>,
                                    CharOr<
                                        CharLiteral<'Ω'>,
                                        CharOr<
                                            CharLiteral<'ü'>,
                                            CharOr<CharLiteral<'λ'>, CharLiteral<'ñ'>>,
                                        >,
                                    >,
                                >,
                            >,
                        >,
                    >,
                >,
            >;
            fn width<const N: usize>(r: &mut TestRunner) {
                type Key<const B: usize> =
                    Refined<String, StrRule<And<LenChars<1, 1>, LenBytes<B, B>>>>;
                let keys = bounded_map_strategy::<Key<N>, u8>(5, 5).new_tree(r).unwrap().current();
                assert_eq!(keys.len(), 5);
                assert!(
                    keys.keys()
                        .all(|k| (k.as_inner().chars().count(), k.as_inner().len()) == (1, N))
                );
                let items = Vec::<Key<N>>::refined_strategy::<And<LenItems<5, 5>, Distinct>>()
                    .new_tree(r)
                    .unwrap()
                    .current();
                assert_eq!(items.as_inner().iter().collect::<BTreeSet<_>>().len(), 5);
            }
            let mut r = runner(seed);
            let schema = crate::Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 4,
                max_bytes: Some(4),
                charset: crate::CharSet::ANY,
                opaque: true,
            };
            let opaque = super::super::raw_str_strategy_with_hint(
                &schema,
                &super::super::StrSampleHint::default(),
            );
            let mut crabs = 0;
            let mut samples = BTreeSet::new();
            for _ in 0..512 {
                let mut tree = opaque.new_tree(&mut r).unwrap();
                let word = tree.current();
                let mut previous = word.clone();
                while tree.simplify() {
                    let smaller = tree.current();
                    assert!(smaller < previous, "{smaller:?} after {previous:?}");
                    previous = smaller;
                }
                assert_eq!(previous, "\u{10000}");
                let mut rollback = opaque.new_tree(&mut r).unwrap();
                let start = rollback.current();
                rollback.simplify();
                while rollback.complicate() {}
                assert_eq!(rollback.current(), start);
                crabs += usize::from(word == "🦀");
                samples.insert(word);
            }
            assert!(crabs >= 24, "{crabs}");
            assert!(samples.len() > 4);
            for (lengths, trim_mode, possible) in [
                ([3, 4], StrTrimMode::Ascii, true),
                ([2, 3], StrTrimMode::Ascii, false),
                ([3, 4], StrTrimMode::Unicode, true),
            ] {
                let hint = super::super::StrSampleHint {
                    trim_mode,
                    discrete_byte_lens: Some(lengths.to_vec()),
                    ..super::super::StrSampleHint::default()
                };
                let hinted = super::super::raw_str_strategy_with_hint(&schema, &hint);
                assert_eq!(hinted.new_tree(&mut r).is_ok(), possible);
            }
            width::<1>(&mut r);
            width::<2>(&mut r);
            width::<3>(&mut r);
            width::<4>(&mut r);
            let keys = bounded_map_strategy::<Five, u8>(5, 5).new_tree(&mut r).unwrap().current();
            assert_eq!(
                keys.keys().map(|k| k.as_inner().as_str()).collect::<BTreeSet<_>>(),
                BTreeSet::from(["é", "Ω", "ü", "λ", "ñ"])
            );
        }

        pub fn ordered_slots(seed: u64) {
            extern crate std;
            use crate::{ClosedSet, TotalMap, Value};
            use core::cell::Cell;

            std::thread_local! { static CALLS: Cell<usize> = const { Cell::new(0) }; }

            #[derive(Clone, Copy, Debug, PartialEq, Eq)]
            enum Key {
                A,
                B,
                C,
            }
            impl crate::kernel::ValueSeal for Key {}
            impl Value for Key {}
            fn check(tree: &impl ValueTree<Value = TotalMap<Key, u16>>, expected: &[u16]) {
                let map = tree.current();
                assert_eq!(CALLS.take(), 0);
                assert_eq!(tree.current(), map);
                assert_eq!(CALLS.take(), 0);
                assert_eq!(
                    Key::members().iter().map(|&key| map[key]).collect::<Vec<_>>(),
                    expected
                );
                CALLS.set(0);
            }
            impl ClosedSet for Key {
                const COUNT: usize = 3;
                fn members() -> &'static [Self] {
                    &[Self::A, Self::B, Self::C]
                }
                fn index(self) -> usize {
                    CALLS.set(CALLS.get() + 1);
                    self as usize
                }
                fn as_str(self) -> &'static str {
                    ["a", "b", "c"][self as usize]
                }
            }

            assert_eq!(Key::A.as_str(), "a");
            let mut r = runner(seed);
            let mut control = r.clone();
            let mut values =
                proptest::collection::vec(any::<u16>(), 3..=3).new_tree(&mut control).unwrap();
            CALLS.set(0);
            let mut tree = any::<TotalMap<Key, u16>>().new_tree(&mut r).unwrap();
            assert_eq!(CALLS.take(), 0);
            check(&tree, &values.current());
            assert_eq!(tree.simplify(), values.simplify());
            check(&tree, &values.current());
            while values.complicate() {
                assert!(tree.complicate());
                check(&tree, &values.current());
            }
            assert!(!tree.complicate());
        }

        pub fn placements(seed: u64) {
            type Trimmed = StrRule<
                And<
                    crate::IsTrimmed,
                    And<
                        LenChars<4, 4>,
                        And<LenBytes<7, 7>, EachChar<CharOr<CharLiteral<' '>, CharLiteral<'é'>>>>,
                    >,
                >,
            >;
            type Path = StrRule<
                And<crate::NormalRelativePath, And<LenChars<2, 2>, And<LenBytes<3, 3>, Letters>>>,
            >;
            type Letters = EachChar<CharOr<CharLiteral<'a'>, CharLiteral<'é'>>>;
            type Key =
                Refined<String, StrRule<And<LenChars<10, 10>, And<LenBytes<11, 11>, Letters>>>>;
            let mut r = runner(seed);
            let trimmed = String::refined_strategy::<Trimmed>().new_tree(&mut r).unwrap().current();
            assert!(matches!(trimmed.as_inner().as_str(), "é éé" | "éé é"));
            let path = String::refined_strategy::<Path>().new_tree(&mut r).unwrap().current();
            assert!(matches!(path.as_inner().as_str(), "aé" | "éa"));
            let expected: BTreeSet<_> =
                (0..10).map(|i| "a".repeat(i) + "é" + &"a".repeat(9 - i)).collect();
            let keys = bounded_map_strategy::<Key, u8>(10, 10).new_tree(&mut r).unwrap().current();
            assert_eq!(
                keys.into_keys().map(Refined::into_inner).collect::<BTreeSet<_>>(),
                expected
            );
            let items = Vec::<Key>::refined_strategy::<And<LenItems<10, 10>, Distinct>>()
                .new_tree(&mut r)
                .unwrap()
                .current();
            assert_eq!(
                items.into_inner().into_iter().map(Refined::into_inner).collect::<BTreeSet<_>>(),
                expected
            );
        }

        struct Projection<const N: u8>;
        impl<const N: u8> DistinctChecker<u8> for Projection<N> {
            fn check_distinct(xs: &[u8]) -> Result<(), DuplicateError> {
                check_distinct_by(xs, |x| if x % 3 == N { &true } else { &false })
            }
        }
        type Pair<const A: u8, const B: u8> =
            And<LenItems<2, 2>, And<DistinctBy<Projection<A>>, DistinctBy<Projection<B>>>>;
        fn legal(a: u8, b: u8) -> bool {
            matches!((a % 3, b % 3), (1, 2) | (2, 1))
        }

        pub fn pairs() {
            let mut count = 0;
            for a in 0..=255 {
                for b in 0..=255 {
                    assert_eq!(
                        Refined::<Vec<u8>, Pair<1, 2>>::try_new(vec![a, b]).is_ok(),
                        legal(a, b)
                    );
                    count += usize::from(legal(a, b));
                }
            }
            assert_eq!(count, 14_450);
        }

        pub fn single(seed: u64) {
            type Constant = DistinctBy<Projection<3>>;
            type Redundant = And<LenItems<2, 2>, And<Distinct, Constant>>;

            let calls = alloc::rc::Rc::new(core::cell::Cell::new(0));
            let counter = calls.clone();
            let single = super::super::DistinctPredVecStrategy {
                len_strat: proptest::strategy::Just(2).boxed(),
                elem_strat: proptest::strategy::Just(0_u8)
                    .prop_map(move |x| {
                        counter.set(counter.get() + 1);
                        x
                    })
                    .boxed(),
                min_len: 2,
                multiple: <Constant as crate::PredicateSchema<Vec<u8>>>::__VEC_PROJECTIONS > 1,
                is_fresh: |xs| xs.len() == 1,
                is_valid: super::super::all_distinct_ord,
                order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
            };
            assert!(single.new_tree(&mut runner(seed)).is_err());
            assert_eq!(calls.get(), 64);
            calls.set(0);
            let redundant = super::super::DistinctPredVecStrategy {
                multiple: <Redundant as crate::PredicateSchema<Vec<u8>>>::__VEC_PROJECTIONS > 1,
                ..single
            };
            assert!(redundant.new_tree(&mut runner(seed)).is_err());
            assert_eq!(calls.get(), 64);
        }

        pub fn prefix(seed: u64) {
            use super::super::DistinctPredVecStrategy;
            use super::scripted::{Probe, scripted_child};
            type Impossible = And<LenItems<3, 3>, DistinctBy<Projection<1>>>;
            type Constant = And<LenItems<3, 3>, DistinctBy<Projection<3>>>;
            type Optional = And<LenItems<1, 2>, DistinctBy<Projection<3>>>;
            let draws = [[0, 0], [0, 1], [1, 0], [1, 2], [2, 1]]
                .into_iter()
                .cycle()
                .take(96)
                .map(|[x, y]| Probe { axis: 0, cells: [x, y, 0] })
                .collect::<Vec<_>>();
            let triple = DistinctPredVecStrategy {
                len_strat: proptest::strategy::Just(3).boxed(),
                elem_strat: scripted_child(draws.clone()),
                min_len: 3,
                multiple: <Pair<1, 2> as crate::PredicateSchema<Vec<u8>>>::__VEC_PROJECTIONS > 1,
                is_fresh: |xs| {
                    (0..2).all(|i| {
                        xs.iter().map(|p| p.cells[i]).collect::<BTreeSet<_>>().len() == xs.len()
                    })
                },
                is_valid: super::scripted::probe_keys_distinct,
                order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
            };
            assert_eq!(
                triple.new_tree(&mut runner(seed)).unwrap().current(),
                [draws[0], draws[3], draws[4]]
            );

            assert!(Vec::<u8>::refined_strategy::<Constant>().new_tree(&mut runner(seed)).is_err());
            let optional = Vec::<u8>::refined_strategy::<Optional>();
            let mut r = runner(seed);
            for _ in 0..16 {
                assert_eq!(optional.new_tree(&mut r).unwrap().current().as_inner().len(), 1);
            }
            assert!(
                Vec::<u8>::refined_strategy::<Impossible>().new_tree(&mut runner(seed)).is_err()
            );
            for pair in [
                Vec::<u8>::refined_strategy::<Pair<1, 2>>().prop_map(Refined::into_inner).boxed(),
                Vec::<u8>::refined_strategy::<Pair<2, 1>>().prop_map(Refined::into_inner).boxed(),
            ] {
                let mut r = runner(seed);
                for _ in 0..16 {
                    let v = pair.new_tree(&mut r).unwrap().current();
                    assert!(legal(v[0], v[1]));
                }
            }
        }

        #[cfg(feature = "unicode")]
        pub fn composition(seed: u64) {
            type One<P> = Refined<String, StrRule<And<LenChars<1, 1>, And<P, crate::IsNfc>>>>;
            type Either<const A: char, const B: char> =
                EachChar<CharOr<CharLiteral<A>, CharLiteral<B>>>;
            type Path = And<
                crate::NormalRelativePath,
                EachChar<CharOr<CharLiteral<'/'>, CharOr<CharLiteral<'a'>, CharLiteral<'b'>>>>,
            >;
            type Trim = And<crate::IsTrimmed, Either<' ', 'x'>>;
            type Mark = Either<'\u{301}', 'Ω'>;
            type LastMark = Either<'Ω', '\u{301}'>;
            type Letters = EachChar<CharOr<CharLiteral<'ᄀ'>, CharLiteral<'ᅡ'>>>;
            type Word<const N: usize> =
                Refined<String, StrRule<And<LenChars<N, N>, And<Letters, crate::IsNfc>>>>;
            type Reversed = EachChar<CharOr<CharLiteral<'ᅡ'>, CharLiteral<'ᄀ'>>>;
            type Reverse =
                Refined<String, StrRule<And<LenChars<8, 8>, And<Reversed, crate::IsNfc>>>>;
            type ThreeLetters =
                EachChar<CharOr<CharLiteral<'ᄀ'>, CharOr<CharLiteral<'ᅡ'>, CharLiteral<'ᄂ'>>>>;
            type ThreeWord =
                Refined<String, StrRule<And<LenChars<128, 128>, And<ThreeLetters, crate::IsNfc>>>>;
            let words: BTreeSet<_> = (0..256)
                .map(|bits| {
                    (0..8).map(|i| if bits & (1 << i) == 0 { 'ᄀ' } else { 'ᅡ' }).collect::<String>()
                })
                .filter(|s| Word::<8>::try_new(s.clone()).is_ok())
                .collect();
            assert_eq!(words, (0..=8).map(|i| "ᅡ".repeat(i) + &"ᄀ".repeat(8 - i)).collect());
            let mut r = runner(seed);
            let strategy = any::<Word<32>>();
            let reverse = any::<Reverse>();
            assert!(matches!(
                any::<One<Path>>().new_tree(&mut r).unwrap().current().as_inner().as_str(),
                "a" | "b"
            ));
            assert_eq!(any::<One<Trim>>().new_tree(&mut r).unwrap().current().as_inner(), "x");
            assert!(any::<One<Mark>>().new_tree(&mut r).is_ok());
            assert!(any::<One<LastMark>>().new_tree(&mut r).is_ok());
            assert!(any::<One<Either<'é', 'Ω'>>>().new_tree(&mut r).is_ok());
            assert!(any::<One<Either<'é', 'a'>>>().new_tree(&mut r).is_ok());
            let forward = any::<Word<8>>();
            let mut observed = [BTreeSet::new(), BTreeSet::new()];
            for _ in 0..256 {
                observed[0].insert(forward.new_tree(&mut r).unwrap().current().into_inner());
                observed[1].insert(reverse.new_tree(&mut r).unwrap().current().into_inner());
            }
            for set in observed {
                assert_eq!(set, words);
            }
            for _ in 0..32 {
                let s = strategy.new_tree(&mut r).unwrap().current().into_inner();
                assert_eq!(s.chars().count(), 32);
                assert!(!s.contains("\u{1100}\u{1161}"));
            }
            // Three equal-width Hangul starters (two leading consonants + one vowel).
            let three_strat = any::<ThreeWord>();
            let mut saw_n = false;
            for _ in 0..16 {
                let s = three_strat.new_tree(&mut r).unwrap().current().into_inner();
                assert_eq!(s.chars().count(), 128);
                assert!(!s.contains("\u{1100}\u{1161}"));
                assert!(!s.contains("\u{1102}\u{1161}"));
                saw_n |= s.contains('ᄂ');
            }
            assert!(saw_n);
            assert_eq!(super::super::nfc_starter_runs_with(&['a', 'b'], |a, b| a != b), None);
            assert_eq!(
                super::super::nfc_starter_runs_with(&['a', 'b', 'c'], |a, b| {
                    matches!((a, b), ('a', 'b') | ('b', 'c'))
                }),
                None
            );
        }
    }

    use alloc::collections::BTreeMap;
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::marker::PhantomData;
    use core::time::Duration;

    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::{
        Config, RngAlgorithm, RngSeed, TestCaseError, TestError, TestRunner,
    };

    use super::FloatSample;
    use crate::algebra::{CharSet, PredicateSchema, Schema};
    use crate::boundary::float::{Finite, FloatInRange};
    use crate::composition::And;
    use crate::kernel::{DomainType, Predicate, Refined, Value};
    use crate::primitive::{
        AsciiLowercase, AsciiUppercase, AtLeast, AtMost, CharLiteral, CharOr, ClosedSet, Distinct,
        DurationInRange, EachChar, LenBytes, LenChars, LenEntries, LenItems, NonEmpty,
        NormalRelativePath, StrRule, Within,
    };

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PredSchema;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OpaqueSchema;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct EmptyCharsetSchema;

    /// Extracts the failing value returned by a run; panics on pass or abort.
    pub fn returned_failure<V: core::fmt::Debug>(ended: Result<(), TestError<V>>) -> V {
        match ended.unwrap_err() {
            TestError::Fail(_, value) => Ok(value),
            aborted @ TestError::Abort(_) => Err(aborted),
        }
        .unwrap()
    }

    fn shrink_runner(seed: u64, max_shrink_iters: u32) -> TestRunner {
        TestRunner::new(Config {
            cases: 256,
            max_shrink_iters,
            max_shrink_time: 0,
            max_local_rejects: 0,
            max_global_rejects: 0,
            rng_algorithm: RngAlgorithm::ChaCha,
            rng_seed: RngSeed::Fixed(seed),
            failure_persistence: None,
            ..Config::default()
        })
    }

    pub fn prefix_draws(seed: u64, count: usize) -> (usize, usize) {
        use super::{FromTree, PrefixVecStrategy};
        use core::cell::Cell;
        use proptest::strategy::{Just, NewTree};

        #[derive(Debug)]
        struct Counted(Cell<usize>);
        impl Strategy for Counted {
            type Tree = Just<()>;
            type Value = ();
            fn new_tree(&self, _: &mut TestRunner) -> NewTree<Self> {
                self.0.set(self.0.get() + 1);
                Ok(Just(()))
            }
        }

        let items = Counted(Cell::new(0));
        let lens = FromTree(proptest::num::usize::BinarySearch::new(count)).boxed();
        let strategy = PrefixVecStrategy { lens, items: &items, min_len: 0 };
        let (_, returned) = failures(seed, &strategy, Vec::len, |&len| len < count - 1);
        (items.0.get(), returned)
    }

    pub fn equal_keys(payload: u8) {
        extern crate std;

        use alloc::boxed::Box;
        use proptest::strategy::Just;
        use std::path::PathBuf;

        // Rust compares paths by component, ignoring trailing slashes.
        let key = super::FromTree(proptest::num::u8::BinarySearch::new(payload))
            .prop_map(|n| PathBuf::from(alloc::format!("k{}", "/".repeat(usize::from(n)))))
            .new_tree(&mut sampler(0))
            .unwrap();
        let mut map =
            super::DistinctMapTree::new(alloc::vec![(Box::new(key), Box::new(Just(())))], 1);
        let original = map.current();
        assert!(map.simplify());
        assert_eq!(map.current(), original);
        assert_eq!(
            map.current().keys().next().unwrap().as_os_str().len(),
            1 + usize::from(payload / 2)
        );
        while map.complicate() {}
        assert_eq!(
            map.current().keys().next().unwrap().as_os_str().len(),
            1 + usize::from(payload)
        );

        // 8 -> 4 collides with "a". The first free key at 6 compares equal to 8.
        let key = super::FromTree(proptest::num::u8::BinarySearch::new(8))
            .prop_map(|n| {
                PathBuf::from(match n {
                    4 => "a",
                    6 => "b/",
                    _ => "b///",
                })
            })
            .new_tree(&mut sampler(0))
            .unwrap();
        let mut pair = super::DistinctMapTree::new(
            alloc::vec![
                (Box::new(Just(PathBuf::from("a"))), Box::new(Just(()))),
                (Box::new(key), Box::new(Just(())))
            ],
            2,
        );
        assert!(pair.simplify());
        assert_eq!(pair.current().keys().last().unwrap().as_os_str(), "b/");
        assert!(pair.complicate());
        assert_eq!(pair.current().keys().last().unwrap().as_os_str(), "b///");
    }

    struct Lowercase;

    impl<P: Predicate<String> + PredicateSchema<String>> DomainType for TestDom<String, P, Lowercase> {
        type Raw = String;
        type Predicate = P;
        type Error = P::Error;

        fn try_new(raw: String) -> Result<Self, Self::Error> {
            Refined::try_new(raw.to_ascii_lowercase()).map(Self::from_refined)
        }
        fn from_refined(value: Refined<String, P>) -> Self {
            Self(value, PhantomData)
        }
        fn as_inner(&self) -> &String {
            self.as_refined().as_inner()
        }
        fn as_refined(&self) -> &Refined<String, P> {
            &self.0
        }
        fn into_inner(self) -> String {
            self.into_refined().into_inner()
        }
        fn into_refined(self) -> Refined<String, P> {
            self.0
        }
        fn schema() -> Schema {
            P::schema()
        }
    }

    pub fn normalized_step(seed: u8) {
        type A = CharOr<CharLiteral<'A'>, CharLiteral<'a'>>;
        type B = CharOr<CharLiteral<'B'>, CharLiteral<'b'>>;
        type Letter<C> = StrRule<And<LenChars<1, 1>, EachChar<C>>>;
        type Lower<C> = TestDom<String, Letter<C>, Lowercase>;
        type Both = CharOr<A, B>;
        type Raw = TestDom<String, Letter<Both>, PredSchema>;

        let domain = super::str_domain_strategy_from_pred::<Lower<A>>(false);
        let bit = super::FromTree(proptest::num::u8::BinarySearch::new(1));
        let mut pair = (domain, bit).new_tree(&mut sampler(seed)).unwrap();
        assert_eq!(pair.current().0.into_inner(), "a");
        assert!(pair.simplify());
        let (word, payload) = pair.current();
        assert_eq!(word.as_inner(), "a");
        assert_eq!(payload, 0);
        assert!(pair.complicate());
        assert_eq!(pair.current().1, 1);

        // Compare with plain Rust on the same draw. In A B a b order,
        // b -> B is invisible but the following B -> A is real.
        let raw = super::str_domain_strategy_from_pred::<Raw>(false);
        let start = raw.new_tree(&mut sampler(seed)).unwrap().current().into_inner();
        let strategy = super::str_domain_strategy_from_pred::<Lower<Both>>(false);
        let mut tree = strategy.new_tree(&mut sampler(seed)).unwrap();
        assert_eq!(tree.current().into_inner(), start.to_ascii_lowercase());
        assert_eq!(tree.simplify(), start != "A");
        if start != "A" {
            assert_eq!(tree.current().as_inner(), if start == "a" { "b" } else { "a" });
            while tree.complicate() {}
            assert_eq!(tree.current().into_inner(), start.to_ascii_lowercase());
        }
    }

    pub fn word_steps(seed: u8) -> Vec<String> {
        use crate::algebra::schema::StrTrimMode;

        let letters = CharSet::literal('a').union(CharSet::literal('b'));
        let mut words = Vec::new();
        for (chars, bytes, alphabet, path) in [
            (2, 3, letters.union(CharSet::literal('é')), false),
            (3, 5, CharSet::literal('a').union(CharSet::literal('é')), true),
            (2, 2, letters.union(CharSet::literal('.')), true),
            (3, 3, letters.union(CharSet::literal('/')), true),
        ] {
            let pools = super::utf8_pools(alphabet, Some(&['é']), path, StrTrimMode::None);
            let strategy = super::dp_fixed_len_strategy(chars, bytes, alloc::sync::Arc::new(pools));
            let mut tree = strategy.new_tree(&mut sampler(seed)).unwrap();
            let start = tree.current();
            if tree.simplify() {
                while tree.complicate() {}
                assert_eq!(tree.current(), start);
            }
            let mut tree = strategy.new_tree(&mut sampler(seed)).unwrap();
            let mut before = start;
            while tree.simplify() {
                let after = tree.current();
                assert_ne!(before, after);
                assert_eq!(after.len(), bytes);
                assert_eq!(after.chars().count(), chars);
                assert_ne!(after, "..");
                before = after;
            }
            assert!(!tree.complicate());
            words.push(before);
        }
        words
    }

    pub fn map_shrinks(seed: u8, len: usize) {
        use alloc::boxed::Box;
        use proptest::strategy::Just;

        // Offer the restored key before shrinking the value.
        let mut capped = super::DistinctMapTree::new(
            alloc::vec![
                (Box::new(Just(0_u8)), Box::new(Just(7_u8))),
                (
                    Box::new(proptest::num::u8::BinarySearch::new(1)),
                    Box::new(proptest::num::u8::BinarySearch::new(1)),
                ),
            ],
            2,
        );
        assert!(capped.simplify());
        assert_eq!(capped.current(), BTreeMap::from([(0, 7), (1, 1)]));
        assert!(capped.simplify());
        assert_eq!(capped.current(), BTreeMap::from([(0, 7), (1, 0)]));
        assert!(capped.complicate());
        assert_eq!(capped.current(), BTreeMap::from([(0, 7), (1, 1)]));

        // (1, 1) -> (0, 1) is taken. The same key can still move to (1, 0).
        let mut pairs = super::DistinctMapTree::new(
            alloc::vec![
                (Box::new(Just((0_u8, 0_u8))), Box::new(Just(0_u8))),
                (Box::new(Just((0, 1))), Box::new(Just(0))),
                (
                    Box::new(proptest::tuple::TupleValueTree::new((
                        proptest::num::u8::BinarySearch::new(1),
                        proptest::num::u8::BinarySearch::new(1),
                    ))),
                    Box::new(Just(0)),
                ),
            ],
            3,
        );
        assert!(pairs.simplify());
        assert!(pairs.current().keys().copied().eq([(0, 0), (0, 1), (1, 1)]));
        assert!(pairs.simplify());
        assert!(pairs.current().keys().copied().eq([(0, 0), (0, 1), (1, 0)]));
        assert!(pairs.complicate());
        assert!(pairs.current().keys().copied().eq([(0, 0), (0, 1), (1, 1)]));

        // 8 -> 4 -> 2 collides on simplify. 8 -> 4 -> 6 collides on rollback.
        for (reject, expected) in [(false, 3), (true, 7)] {
            let mut map = super::DistinctMapTree::new(
                alloc::vec![
                    (Box::new(Just(2_u8)), Box::new(Just('a'))),
                    (Box::new(Just(6_u8)), Box::new(Just('b'))),
                    (Box::new(proptest::num::u8::BinarySearch::new(8)), Box::new(Just('c'))),
                ],
                3,
            );
            assert!(map.simplify());
            assert_eq!(map.current()[&4], 'c');
            assert!(if reject { map.complicate() } else { map.simplify() });
            assert_eq!(map.current(), BTreeMap::from([(2, 'a'), (6, 'b'), (expected, 'c')]));
        }
        // A removed key is available. A rejected value must restore its own tree.
        let mut removed = super::DistinctMapTree::new(
            alloc::vec![
                (Box::new(Just(0_u16)), Box::new(Just(0_u8))),
                (Box::new(Just(3_u16)), Box::new(Just(0_u8))),
                (
                    Box::new(proptest::num::u16::BinarySearch::new(1)),
                    Box::new(proptest::num::u8::BinarySearch::new(2)),
                ),
            ],
            2,
        );
        assert!(removed.simplify());
        assert!(removed.simplify());
        assert_eq!(removed.current()[&0], 2);
        assert!(removed.simplify());
        assert_eq!(removed.current()[&0], 1);
        assert!(removed.complicate());
        assert_eq!(removed.current()[&0], 2);
        let strategy = super::bounded_map_strategy::<u16, u8>(len, len);
        let mut tree = strategy.new_tree(&mut sampler(seed)).unwrap();
        let start = tree.current();
        assert!(tree.simplify());
        while tree.complicate() {
            assert_eq!(tree.current().len(), len);
        }
        assert_eq!(tree.current(), start);
        while tree.simplify() {
            assert_eq!(tree.current().len(), len);
        }
        assert!(tree.current().values().all(|&value| value == 0));

        let mut singleton =
            super::bounded_map_strategy::<u16, u8>(1, 1).new_tree(&mut sampler(seed)).unwrap();
        while singleton.simplify() {}
        assert!(singleton.current().keys().copied().eq([0]));
    }

    pub struct ExceptZero<const MIN: i8, const MAX: i8>;

    impl<const MIN: i8, const MAX: i8> Predicate<i8> for ExceptZero<MIN, MAX> {
        type Error = ();

        fn check(value: &i8) -> Result<(), ()> {
            assert_ne!(*value, 0);
            (MIN..=MAX).contains(value).then_some(()).ok_or(())
        }
    }

    impl<const MIN: i8, const MAX: i8> PredicateSchema<i8> for ExceptZero<MIN, MAX> {
        fn schema() -> Schema {
            Schema::NonZeroIntInterval { min: MIN.into(), max: MAX.into() }
        }
    }

    pub fn nonzero_start(seed: u8) -> i8 {
        type Signed = TestDom<i8, ExceptZero<-5, 5>, PredSchema>;
        type Positive = TestDom<i8, ExceptZero<0, 2>, PredSchema>;
        type Typed = TestDom<core::num::NonZeroI8, Within<-5, 5>, PredSchema>;
        type Zero = TestDom<i8, Within<0, 0>, PredSchema>;
        type Empty = TestDom<i8, And<Within<-5, -1>, Within<1, 5>>, PredSchema>;

        let positive =
            super::int_domain_strategy::<Positive>().new_tree(&mut sampler(seed)).unwrap();
        let plain = super::bounded_int_strategy::<i8>(1, 2).new_tree(&mut sampler(seed)).unwrap();
        assert_eq!(positive.current().into_inner(), plain.current());
        assert!(super::int_domain_strategy::<Empty>().new_tree(&mut sampler(seed)).is_err());
        let zero = super::int_domain_strategy::<Zero>().new_tree(&mut sampler(seed)).unwrap();
        assert_eq!(zero.current().into_inner(), 0);
        let mut tree = super::int_domain_strategy::<Signed>().new_tree(&mut sampler(seed)).unwrap();
        let start = tree.current().into_inner();
        let typed = super::int_domain_strategy::<Typed>().new_tree(&mut sampler(seed)).unwrap();
        assert_eq!(start, typed.current().into_inner().get());
        while tree.simplify() {
            assert_eq!(tree.current().into_inner().signum(), start.signum());
        }
        assert_eq!(tree.current().into_inner(), start.signum());
        start
    }

    pub fn mirrored_weights() {
        let weighted = proptest::prop_oneof![
            1 => proptest::sample::select(alloc::vec![-30, -29, -16, -1, 1, 10, 19, 20, -5]),
            3 => -30_i128..=-1,
            3 => 1_i128..=20,
        ];
        assert_eq!(
            first_moved_start(&super::bounded_i128_strategy(-30, 20, false), &weighted),
            None
        );
    }

    pub fn hits_midpoint(lo: i64, hi: i64) -> bool {
        use core::num::NonZeroI64;

        let strategy = super::bounded_int_strategy::<NonZeroI64>(lo.into(), hi.into());
        let mut runner = sampler(13);
        let target = (lo + hi).div_euclid(2);
        (0..1024).any(|_| strategy.new_tree(&mut runner).unwrap().current().get() == target)
    }

    pub fn sampler(seed: u8) -> TestRunner {
        TestRunner::new_with_rng(
            Config {
                cases: 1,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            },
            proptest::test_runner::TestRng::from_seed(RngAlgorithm::ChaCha, &[seed; 32]),
        )
    }

    pub fn draws_after_rejection(seed: u64) -> (u64, u64) {
        use proptest::arbitrary::{Arbitrary, any};

        #[derive(Debug)]
        struct Rejected;

        impl Arbitrary for Rejected {
            type Parameters = ();
            type Strategy = proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with((): ()) -> Self::Strategy {
                super::rejecting_strategy("item")
            }
        }

        let mut actual = shrink_runner(seed, 0);
        let mut expected = shrink_runner(seed, 0);
        // An empty vector succeeds without drawing an item; min = 1 rejects before the u64.
        for min in [0_usize, 1] {
            let bounded = super::bounded_vec_strategy::<Rejected>(min, 3);
            let plain = proptest::prop_oneof![
                2 => proptest::sample::select(alloc::vec![min, 3, min.midpoint(3)]),
                6 => min..=3,
            ]
            .prop_flat_map(|len| proptest::collection::vec(any::<Rejected>(), len..=len));
            let rejected = bounded.new_tree(&mut actual).err();
            assert_eq!(rejected, plain.new_tree(&mut expected).err());
        }
        let next = |runner: &mut TestRunner| any::<u64>().new_tree(runner).unwrap().current();
        (next(&mut actual), next(&mut expected))
    }

    pub fn start<S: Strategy>(seed: u64, strategy: &S) -> S::Value {
        returned_failure(
            shrink_runner(seed, 0).run(strategy, |_| Err(TestCaseError::fail("start"))),
        )
    }

    /// Records the measure of every failing value tried at `seed` in order,
    /// together with the measure of the final returned failure.
    pub fn failures<S: Strategy, T>(
        seed: u64,
        strategy: &S,
        measure: impl Fn(&S::Value) -> T,
        passes: impl Fn(&T) -> bool,
    ) -> (Vec<T>, T) {
        let tried = RefCell::new(Vec::new());
        let ended = shrink_runner(seed, 1024).run(strategy, |value| {
            let found = measure(&value);
            if passes(&found) {
                return Ok(());
            }
            tried.borrow_mut().push(found);
            Err(TestCaseError::fail("measure"))
        });
        (tried.into_inner(), measure(&returned_failure(ended)))
    }

    /// Returns deduplicated final failure measures across 64 fixed seeds.
    pub fn returned_failures<S: Strategy, T: PartialEq>(
        strategy: &S,
        measure: impl Fn(&S::Value) -> T,
        passes: impl Fn(&T) -> bool,
    ) -> Vec<T> {
        let mut returned: Vec<T> =
            (0..64).map(|seed| failures(seed, strategy, &measure, &passes).1).collect();
        returned.dedup();
        returned
    }

    /// Bits of the `f64` magnitudes that 64 fixed seeds end at when every value
    /// in `min..=max` fails, deduplicated consecutively.
    pub fn least_magnitudes<F>(min: f64, max: f64) -> Vec<u64>
    where
        F: FloatSample + Copy + Into<f64>,
    {
        let strategy = F::range_strategy(min, max);
        returned_failures(&strategy, |&x| x.into().abs().to_bits(), |_| false)
    }

    /// Reports the first upward step between tried failures or a return above the minimum.
    fn lost_minimum<S: Strategy>(
        seed: u64,
        strategy: &S,
        size: impl Fn(&S::Value) -> usize,
        passes: impl Fn(usize) -> bool,
    ) -> Option<(u64, usize, usize)> {
        let (tried, returned) = failures(seed, strategy, size, |&found| passes(found));
        let least = *tried.iter().min().unwrap();
        if let Some(pair) = tried.windows(2).find(|pair| pair[0] < pair[1]) {
            return Some((seed, pair[0], pair[1]));
        }
        (returned != least).then_some((seed, least, returned))
    }

    /// Forces the initial draw to fail so shrink monotonicity is always exercised.
    pub fn witnessed_minimum<S: Strategy>(
        seed: u64,
        strategy: &S,
        size: impl Fn(&S::Value) -> usize,
        passes: impl Fn(usize) -> bool,
    ) -> Option<(u64, usize, usize)> {
        let first = size(&start(seed, strategy));
        lost_minimum(seed, strategy, size, |n| n != first && passes(n))
    }

    /// Returns every [`lost_minimum`] across 256 fixed seeds.
    pub fn lost_minima<S: Strategy>(
        strategy: &S,
        size: impl Fn(&S::Value) -> usize,
        passes: impl Fn(usize) -> bool,
    ) -> Vec<(u64, usize, usize)> {
        (0..256).filter_map(|seed| lost_minimum(seed, strategy, &size, &passes)).collect()
    }

    /// Finds the first of 256 fixed seeds where `strategy` differs from `weighted` on its initial draw.
    pub fn first_moved_start<T: PartialEq>(
        strategy: &impl Strategy<Value = T>,
        weighted: &impl Strategy<Value = T>,
    ) -> Option<u64> {
        let runner = |seed| shrink_runner(seed, 0);
        (0..256).find(|&seed| {
            let start = strategy.new_tree(&mut runner(seed)).unwrap().current();
            start != weighted.new_tree(&mut runner(seed)).unwrap().current()
        })
    }

    /// Runs `property` on 32 drawn inputs regardless of `PROPTEST_CASES`.
    pub fn check<S: Strategy>(
        inputs: &S,
        property: impl Fn(S::Value) -> Result<(), TestCaseError>,
    ) {
        TestRunner::new(Config {
            cases: 32,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
        .run(inputs, property)
        .unwrap();
    }

    pub struct TestDom<Raw: Value, Pred, S>(Refined<Raw, Pred>, PhantomData<S>);

    impl<Raw: Value + core::fmt::Debug, Pred, S> core::fmt::Debug for TestDom<Raw, Pred, S> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            self.0.fmt(f)
        }
    }

    impl<Raw: Value, Pred, S> crate::kernel::ValueSeal for TestDom<Raw, Pred, S> {}
    impl<Raw: Value, Pred, S> Value for TestDom<Raw, Pred, S> {}

    impl<Raw, Pred> DomainType for TestDom<Raw, Pred, PredSchema>
    where
        Raw: Value,
        Pred: Predicate<Raw> + PredicateSchema<Raw>,
    {
        type Raw = Raw;
        type Predicate = Pred;
        type Error = Pred::Error;

        fn try_new(raw: Raw) -> Result<Self, Self::Error> {
            Refined::try_new(raw).map(|r| Self(r, PhantomData))
        }
        fn as_inner(&self) -> &Raw {
            self.0.as_inner()
        }
        fn into_inner(self) -> Raw {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &Refined<Raw, Pred> {
            &self.0
        }
        fn into_refined(self) -> Refined<Raw, Pred> {
            self.0
        }
        fn from_refined(refined: Refined<Raw, Pred>) -> Self {
            Self(refined, PhantomData)
        }
        fn schema() -> Schema {
            Pred::schema()
        }
    }

    impl<Raw, Pred> DomainType for TestDom<Raw, Pred, OpaqueSchema>
    where
        Raw: Value,
        Pred: Predicate<Raw>,
    {
        type Raw = Raw;
        type Predicate = Pred;
        type Error = Pred::Error;

        fn try_new(raw: Raw) -> Result<Self, Self::Error> {
            Refined::try_new(raw).map(|r| Self(r, PhantomData))
        }
        fn as_inner(&self) -> &Raw {
            self.0.as_inner()
        }
        fn into_inner(self) -> Raw {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &Refined<Raw, Pred> {
            &self.0
        }
        fn into_refined(self) -> Refined<Raw, Pred> {
            self.0
        }
        fn from_refined(refined: Refined<Raw, Pred>) -> Self {
            Self(refined, PhantomData)
        }
        fn schema() -> Schema {
            Schema::Opaque
        }
    }

    impl<Pred: Predicate<String>> DomainType for TestDom<String, Pred, EmptyCharsetSchema> {
        type Raw = String;
        type Predicate = Pred;
        type Error = Pred::Error;

        fn try_new(raw: String) -> Result<Self, Self::Error> {
            Refined::try_new(raw).map(|r| Self(r, PhantomData))
        }
        fn as_inner(&self) -> &String {
            self.0.as_inner()
        }
        fn into_inner(self) -> String {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &Refined<String, Self::Predicate> {
            &self.0
        }
        fn into_refined(self) -> Refined<String, Self::Predicate> {
            self.0
        }
        fn from_refined(refined: Refined<String, Self::Predicate>) -> Self {
            Self(refined, PhantomData)
        }
        fn schema() -> Schema {
            Schema::Str {
                min_chars: 0,
                max_chars: Some(0),
                min_bytes: 0,
                max_bytes: Some(0),
                charset: CharSet::EMPTY,
                opaque: false,
            }
        }
    }

    pub type DomI8 = TestDom<i8, Within<1, 10>, PredSchema>;
    pub type DomI16 = TestDom<i16, Within<1, 10>, PredSchema>;
    pub type DomI32 = TestDom<i32, Within<1, 10>, PredSchema>;
    pub type DomI64 = TestDom<i64, Within<1, 10>, PredSchema>;
    pub type DomI128 = TestDom<i128, Within<1, 10>, PredSchema>;
    pub type FullI128 = TestDom<i128, Within<{ i128::MIN }, { i128::MAX }>, PredSchema>;
    pub type WideAtLeastI128 = TestDom<i128, AtLeast<-1>, PredSchema>;
    pub type WideAtMostI128 = TestDom<i128, AtMost<1>, PredSchema>;
    pub type DomIsize = TestDom<isize, Within<1, 10>, PredSchema>;
    pub type DomU8 = TestDom<u8, Within<1, 10>, PredSchema>;
    pub type DomU16 = TestDom<u16, Within<1, 10>, PredSchema>;
    pub type DomU32 = TestDom<u32, Within<1, 10>, PredSchema>;
    pub type DomU64 = TestDom<u64, Within<1, 10>, PredSchema>;
    pub type DomUsize = TestDom<usize, Within<1, 10>, PredSchema>;
    pub type ZeroFloorU8 = TestDom<u8, AtMost<100>, PredSchema>;
    pub type MaxCeilU8 = TestDom<u8, AtLeast<10>, PredSchema>;
    pub type OpaqueIntU8 = TestDom<u8, Within<1, 5>, OpaqueSchema>;

    pub type AsciiBoundedStr =
        TestDom<String, StrRule<And<LenChars<2, 4>, EachChar<AsciiUppercase>>>, PredSchema>;
    pub type ByteBoundedStr = TestDom<String, StrRule<LenBytes<1, 6>>, PredSchema>;
    pub type WideByteStr = TestDom<String, StrRule<LenBytes<1, 4096>>, PredSchema>;
    pub type BothBoundedOptStr = TestDom<
        String,
        StrRule<And<LenBytes<0, 4>, And<LenChars<0, 5>, EachChar<AsciiLowercase>>>>,
        PredSchema,
    >;
    pub type UnboundedNonEmptyStr = TestDom<String, StrRule<NonEmpty>, PredSchema>;
    pub type Utf8DenseStr =
        TestDom<String, StrRule<And<LenChars<1, 2>, LenBytes<3, 8>>>, PredSchema>;
    pub type Utf8WideStr =
        TestDom<String, StrRule<And<LenChars<1, 2>, LenBytes<5, 8>>>, PredSchema>;
    pub type Utf8NormalStr = TestDom<String, StrRule<LenChars<1, 4>>, PredSchema>;
    pub type XOrSpaceStr<const MAX: usize> = TestDom<
        String,
        StrRule<And<LenChars<3, MAX>, EachChar<CharOr<CharLiteral<'X'>, CharLiteral<' '>>>>>,
        PredSchema,
    >;
    pub type SpaceOnlyStr = TestDom<
        String,
        StrRule<And<LenChars<1, 3>, EachChar<crate::primitive::AsciiByte<b' '>>>>,
        PredSchema,
    >;
    pub type EmptyCharsetStr = TestDom<String, StrRule<LenChars<0, 0>>, EmptyCharsetSchema>;
    pub type RelPathStr = TestDom<String, StrRule<NormalRelativePath>, PredSchema>;
    pub type ShortRelPathStr =
        TestDom<String, StrRule<And<NormalRelativePath, LenBytes<1, 5>>>, PredSchema>;
    pub type LongRelPathStr =
        TestDom<String, StrRule<And<NormalRelativePath, LenBytes<40, 80>>>, PredSchema>;
    pub type UpperRelPathStr = TestDom<
        String,
        StrRule<
            And<
                NormalRelativePath,
                EachChar<
                    crate::primitive::CharOr<AsciiUppercase, crate::primitive::AsciiByte<b'/'>>,
                >,
            >,
        >,
        PredSchema,
    >;
    pub type NoSlashRelPathStr =
        TestDom<String, StrRule<And<NormalRelativePath, EachChar<AsciiLowercase>>>, PredSchema>;
    pub type OpaqueRelPathStr = TestDom<String, StrRule<NormalRelativePath>, OpaqueSchema>;
    pub type EmptyCharsetRelPathStr =
        TestDom<String, StrRule<NormalRelativePath>, EmptyCharsetSchema>;
    pub type OpaqueSchemaStr = TestDom<String, StrRule<NonEmpty>, OpaqueSchema>;
    pub type DurDom = TestDom<Duration, DurationInRange<1_000_000, 5_000_000_000>, PredSchema>;
    pub type SubsecDurDom = TestDom<Duration, DurationInRange<1_000_000, 999_999_999>, PredSchema>;
    pub type FloatFiniteF32Dom = TestDom<f32, Finite, PredSchema>;
    pub type FloatFiniteF64Dom = TestDom<f64, Finite, PredSchema>;
    pub type FloatRangeF32Dom = TestDom<f32, FloatInRange<0, 1, 1, 1>, PredSchema>;
    pub type FloatRangeF64Dom = TestDom<f64, FloatInRange<1, 4, 3, 4>, PredSchema>;
    #[cfg(feature = "decimal")]
    pub type DecDom = TestDom<
        rust_decimal::Decimal,
        And<
            crate::boundary::decimal::DecimalInRange<1, 2, 10_000, 2>,
            crate::boundary::decimal::DecimalMaxScale<2>,
        >,
        OpaqueSchema,
    >;
    #[cfg(feature = "url")]
    pub type UrlDom = TestDom<url::Url, crate::boundary::url::HttpUrl, OpaqueSchema>;
    #[cfg(feature = "uuid")]
    pub type UuidDom = TestDom<uuid::Uuid, crate::boundary::uuid::UuidVersion<7>, OpaqueSchema>;
    pub type VecDom = TestDom<Vec<u8>, LenItems<1, 4>, PredSchema>;
    pub type DistinctVecDom = TestDom<Vec<u16>, And<LenItems<1, 4>, Distinct>, PredSchema>;
    pub type MapDom = TestDom<BTreeMap<u8, u16>, LenEntries<1, 3>, PredSchema>;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TestTier {
        Free,
        Pro,
    }
    impl crate::kernel::ValueSeal for TestTier {}
    impl Value for TestTier {}
    impl ClosedSet for TestTier {
        const COUNT: usize = 2;

        fn index(self) -> usize {
            match self {
                Self::Free => 0,
                Self::Pro => 1,
            }
        }

        fn as_str(self) -> &'static str {
            match self {
                Self::Free => "free",
                Self::Pro => "pro",
            }
        }

        fn members() -> &'static [Self] {
            &[Self::Free, Self::Pro]
        }
    }

    /// Scripted child draws and an independent first-occurrence oracle pinning
    /// encounter-order starts across all distinct `Vec` strategies.
    pub mod scripted {
        use alloc::collections::BTreeSet;
        use alloc::vec::Vec;
        use core::cell::Cell;

        use proptest::arbitrary::any;
        use proptest::sample::Index;
        use proptest::strategy::{BoxedStrategy, Just, NewTree, Strategy};
        use proptest::test_runner::TestRunner;

        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub struct Probe {
            pub axis: usize,
            pub cells: [u8; 3],
        }

        pub fn probe_key(probe: &Probe) -> &u8 {
            &probe.cells[probe.axis]
        }

        #[allow(clippy::ptr_arg)]
        pub fn probe_keys_distinct(items: &Vec<Probe>) -> bool {
            let mut seen = BTreeSet::new();
            items.iter().all(|probe| seen.insert(probe_key(probe)))
        }

        #[derive(Debug)]
        struct ScriptedChild {
            draws: Vec<Probe>,
            next: Cell<usize>,
        }

        impl Strategy for ScriptedChild {
            type Tree = Just<Probe>;
            type Value = Probe;

            fn new_tree(&self, _runner: &mut TestRunner) -> NewTree<Self> {
                let index = self.next.get();
                self.next.set(index + 1);
                Ok(Just(
                    *self
                        .draws
                        .get(index)
                        .expect("distinct strategy exhausted scripted child draws"),
                ))
            }
        }

        pub fn scripted_child(draws: Vec<Probe>) -> BoxedStrategy<Probe> {
            ScriptedChild { draws, next: Cell::new(0) }.boxed()
        }

        /// Axis-0 `[key, payload]` draws with both a repeated value and a repeated key
        /// carrying a new payload.
        pub fn regression_draws() -> Vec<Probe> {
            [[3, 0], [1, 1], [2, 0], [1, 1], [1, 2], [0, 0]]
                .into_iter()
                .map(|[key, payload]| Probe { axis: 0, cells: [key, payload, 0] })
                .collect()
        }

        pub fn scripted_draws() -> impl Strategy<Value = (Vec<Probe>, Index)> {
            (
                0_usize..3,
                proptest::collection::vec(proptest::array::uniform3(0_u8..3), 1..=8),
                (any::<Index>(), any::<Index>()),
                any::<Index>(),
            )
                .prop_map(|(axis, fresh, (from, to), pick)| {
                    let mut draws: Vec<Probe> =
                        fresh.into_iter().map(|cells| Probe { axis, cells }).collect();
                    let copy = draws[from.index(draws.len())];
                    draws.insert(to.index(draws.len() + 1), copy);
                    (draws, pick)
                })
        }

        pub fn expected_start<K: Ord>(
            draws: &[Probe],
            pick: Index,
            key: fn(&Probe) -> K,
        ) -> (usize, Vec<Probe>) {
            let mut seen = BTreeSet::new();
            let mut expected: Vec<Probe> =
                draws.iter().copied().filter(|probe| seen.insert(key(probe))).collect();
            let target = 1 + pick.index(expected.len());
            expected.truncate(target);
            (target, expected)
        }
    }

    /// Three-bit rows whose real `bool` children each clear one bit per step.
    pub mod bit_rows {
        use alloc::collections::BTreeSet;
        use alloc::vec::Vec;
        use core::cell::Cell;

        use proptest::arbitrary::any;
        use proptest::strategy::{BoxedStrategy, Just, NewTree, Strategy, ValueTree};
        use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};

        use super::super::{
            DistinctByVecStrategy, DistinctPredVecStrategy, DistinctVecStrategy, RefinedSample,
        };
        use crate::{
            And, Distinct, DistinctBy, DistinctChecker, DuplicateError, LenItems, Predicate,
            PredicateSchema, check_distinct_by,
        };

        type Row = (bool, bool, bool);

        fn code((a, b, c): Row) -> u8 {
            4 * u8::from(a) + 2 * u8::from(b) + u8::from(c)
        }

        fn runner(seed: u64) -> TestRunner {
            TestRunner::new(Config {
                rng_seed: RngSeed::Fixed(seed),
                failure_persistence: None,
                max_shrink_iters: 256,
                max_shrink_time: 0,
                ..Config::default()
            })
        }

        /// A seed of the standard row strategy for each code.
        pub fn seeds() -> Vec<u64> {
            (0..8)
                .map(|want| {
                    (0..256)
                        .find(|&seed| {
                            let row = any::<Row>().new_tree(&mut runner(seed)).unwrap();
                            code(row.current()) == want
                        })
                        .unwrap()
                })
                .collect()
        }

        /// Draws the rows with the given codes, one per `new_tree` call.
        #[derive(Debug)]
        struct Rows {
            draws: Vec<u64>,
            next: Cell<usize>,
        }

        impl Strategy for Rows {
            type Tree = <BoxedStrategy<Row> as Strategy>::Tree;
            type Value = Row;

            fn new_tree(&self, _runner: &mut TestRunner) -> NewTree<Self> {
                let index = self.next.replace(self.next.get() + 1);
                any::<Row>().boxed().new_tree(&mut runner(self.draws[index]))
            }
        }

        #[derive(Debug, Clone, Copy)]
        pub enum Route {
            Whole,
            LowBits,
            HighBits,
            Refined,
            /// Whole rows and their low bits, through the predicate strategy.
            Both,
        }

        impl Route {
            pub const ALL: [Self; 4] = [Self::Whole, Self::LowBits, Self::HighBits, Self::Refined];

            /// The bits that must differ between two rows.
            pub const fn mask(self) -> u8 {
                match self {
                    Self::Whole | Self::Refined => 7,
                    Self::LowBits | Self::Both => 3,
                    Self::HighBits => 6,
                }
            }
        }

        const KEYS: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

        fn low_bits(row: &Row) -> &u8 {
            &KEYS[usize::from(code(*row) & 3)]
        }

        struct LowBits;

        impl DistinctChecker<Row> for LowBits {
            fn check_distinct(rows: &[Row]) -> Result<(), DuplicateError> {
                check_distinct_by(rows, low_bits)
            }
        }

        pub fn legal(rows: &[u8], mask: u8) -> bool {
            rows.iter().map(|row| row & mask).collect::<BTreeSet<_>>().len() == rows.len()
        }

        /// Every value that proptest saw while it shrank `start`, and the last
        /// failure, with at least `min_len` rows.
        pub fn shrink(
            (route, seeds): (Route, &[u64]),
            start: &[u8],
            min_len: usize,
            fails: &dyn Fn(&[u8]) -> bool,
        ) -> (Vec<Vec<u8>>, Vec<u8>) {
            type Known = And<LenItems<0, 8>, Distinct>;
            type Mixed = And<Distinct, DistinctBy<LowBits>>;
            let len_strat = Just(start.len()).boxed();
            let draws = start.iter().map(|&row| seeds[usize::from(row)]).collect();
            let elem_strat = Rows { draws, next: Cell::new(0) }.boxed();
            let by = |key_fn: fn(&Row) -> &u8, len_strat, elem_strat| {
                DistinctByVecStrategy {
                    len_strat,
                    elem_strat,
                    min_len,
                    key_fn,
                    _key: core::marker::PhantomData,
                }
                .boxed()
            };
            let strategy = match route {
                Route::Whole => DistinctVecStrategy { len_strat, elem_strat, min_len }.boxed(),
                Route::LowBits => by(low_bits, len_strat, elem_strat),
                Route::HighBits => {
                    by(|row| &KEYS[usize::from(code(*row) & 6)], len_strat, elem_strat)
                }
                Route::Refined => DistinctPredVecStrategy {
                    len_strat,
                    elem_strat,
                    min_len,
                    multiple: false,
                    is_fresh: Known::__vec_last_is_fresh,
                    is_valid: super::super::all_distinct_ord,
                    order: Known::__vec_order,
                }
                .boxed(),
                Route::Both => DistinctPredVecStrategy {
                    len_strat,
                    elem_strat,
                    min_len,
                    multiple: false,
                    is_fresh: Mixed::__vec_last_is_fresh,
                    is_valid: |rows| Mixed::check(rows).is_ok(),
                    order: Mixed::__vec_order,
                }
                .boxed(),
            };
            let mut runner = runner(0);
            let tree = strategy.new_tree(&mut runner).unwrap();
            let seen = core::cell::RefCell::new(Vec::new());
            let result = runner.run_one(tree, |rows| {
                let rows: Vec<u8> = rows.into_iter().map(code).collect();
                let failed = fails(&rows);
                seen.borrow_mut().push(rows);
                if failed { Err(TestCaseError::fail("fails")) } else { Ok(()) }
            });
            assert!(result.is_err());
            let seen = seen.into_inner();
            let last = seen.iter().rfind(|rows| fails(rows)).unwrap().clone();
            (seen, last)
        }

        /// The end of a shrink of three refined rows when every value fails.
        pub fn refined_shrink(seed: u64) -> Vec<u8> {
            let mut runner = runner(seed);
            let strategy = Vec::<Row>::refined_strategy::<And<LenItems<3, 3>, Distinct>>();
            let mut tree = strategy.new_tree(&mut runner).unwrap();
            while tree.simplify() {}
            tree.current().into_inner().into_iter().map(code).collect()
        }

        /// The legal rows that still fail after one more bit is cleared.
        pub fn reductions(end: &[u8], mask: u8, fails: &dyn Fn(&[u8]) -> bool) -> Vec<Vec<u8>> {
            (0..3 * end.len())
                .map(|bit| {
                    let mut next = end.to_vec();
                    next[bit / 3] &= !(1 << (bit % 3));
                    next
                })
                .filter(|next| (next != end) & legal(next, mask) & fails(next))
                .collect()
        }
    }

    /// Helpers for exercising collision handling in `DistinctVecTree` shrinking.
    pub mod collision {
        use alloc::boxed::Box;
        use alloc::collections::BTreeSet;
        use alloc::vec::Vec;
        use core::cell::RefCell;

        use proptest::num::u8::BinarySearch;
        use proptest::num::u16;
        use proptest::strategy::{Just, ValueTree};
        use proptest::test_runner::{Config, TestCaseError, TestError, TestRunner};

        use super::super::{DistinctVecTree, all_distinct_ord};

        /// Distinctness predicate keyed by `n >= 64`: a valid pair must hold one
        /// value below 64 and one at or above 64, so shrinking the high item past
        /// 64 collides with the low item.
        #[allow(clippy::ptr_arg)]
        pub fn high_keys_distinct(items: &Vec<u8>) -> bool {
            let mut seen = BTreeSet::new();
            items.iter().all(|&n| seen.insert(n >= 64))
        }

        /// Fixed-length pair of `u8` binary searches under [`high_keys_distinct`].
        pub fn high_key_pair(first: u8, second: u8) -> DistinctVecTree<u8> {
            DistinctVecTree::new(
                alloc::vec![
                    Box::new(BinarySearch::new(first)),
                    Box::new(BinarySearch::new(second))
                ],
                2,
                Box::new(high_keys_distinct),
            )
        }

        /// Fixed `5` paired with a `u16` binary search from `start`, distinct by value.
        pub fn fixed_five_and(start: u16) -> DistinctVecTree<u16> {
            DistinctVecTree::new(
                alloc::vec![Box::new(Just(5_u16)), Box::new(u16::BinarySearch::new(start))],
                2,
                Box::new(all_distinct_ord),
            )
        }

        /// Child tree that simplifies once to `to` and refuses to complicate back.
        #[derive(Debug)]
        pub struct StepsOnce {
            pub now: u16,
            pub to: u16,
        }

        impl ValueTree for StepsOnce {
            type Value = u16;

            fn current(&self) -> u16 {
                self.now
            }

            fn simplify(&mut self) -> bool {
                let moved = self.now != self.to;
                self.now = self.to;
                moved
            }

            fn complicate(&mut self) -> bool {
                false
            }
        }

        /// Recorded sequence of offered vectors alongside the runner result.
        pub type Shrunk = (Vec<Vec<u8>>, Result<bool, TestError<Vec<u8>>>);

        /// Fixed shrink iteration cap well above any trace needed here, preventing
        /// environment overrides from truncating shrink traces.
        pub const SHRINK_ITERS: u32 = 64;

        /// Runs `tree` through proptest's shrinking loop with a predicate that
        /// fails whenever `fails` holds, returning every offered vector and the
        /// final runner result.
        pub fn shrink<V: ValueTree<Value = Vec<u8>>>(
            tree: V,
            fails: impl Fn(&Vec<u8>) -> bool,
        ) -> Shrunk {
            let seen = RefCell::new(Vec::new());
            let config = Config {
                failure_persistence: None,
                max_shrink_iters: SHRINK_ITERS,
                max_shrink_time: 0,
                ..Config::default()
            };
            let result = TestRunner::new(config).run_one(tree, |value| {
                let failed = fails(&value);
                seen.borrow_mut().push(value);
                if failed { Err(TestCaseError::fail("fails")) } else { Ok(()) }
            });
            (seen.into_inner(), result)
        }
    }

    pub fn huge_bounds(min: usize) {
        let schema = Schema::Str {
            min_chars: min,
            max_chars: Some(usize::MAX),
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet { ascii_mask: 0, allow_non_ascii: true },
            opaque: false,
        };
        let mut probes = Vec::new();
        let mut probe = |s: String| {
            let accepted = s.chars().count() >= min && s.chars().all(|c| !c.is_ascii());
            probes.push(s);
            accepted
        };
        assert!(super::assert_str_boundaries_impl(&schema, &mut probe));
        let impossible = Schema::Str {
            min_chars: usize::MAX,
            max_chars: Some(usize::MAX),
            min_bytes: 1,
            max_bytes: None,
            charset: CharSet { ascii_mask: 0, allow_non_ascii: true },
            opaque: false,
        };
        assert!(!super::assert_str_boundaries_impl(&impossible, &mut probe));
        assert_eq!(probes[0], "é".repeat(min));
        assert_eq!(probes.last().unwrap().as_bytes().last(), Some(&0));
    }

    pub fn empty_alphabet_probes() {
        let only_empty = Schema::Str {
            min_chars: 0,
            max_chars: Some(4),
            min_bytes: 0,
            max_bytes: Some(4),
            charset: CharSet { ascii_mask: 0, allow_non_ascii: false },
            opaque: false,
        };
        let mut seen = Vec::new();
        assert!(super::assert_str_boundaries_impl(&only_empty, &mut |s| {
            let ok = s.is_empty();
            seen.push(s);
            ok
        }));
        assert_eq!(seen, alloc::vec![String::new(), String::from("\0"), String::from("a")]);

        let unsatisfiable = Schema::Str {
            min_chars: 1,
            max_chars: Some(4),
            min_bytes: 1,
            max_bytes: Some(4),
            charset: CharSet { ascii_mask: 0, allow_non_ascii: false },
            opaque: false,
        };
        assert!(super::assert_str_boundaries_impl(&unsatisfiable, &mut |_| false));
    }

    pub fn uneven_bounds(min: usize) {
        let wide = CharSet { ascii_mask: 0, allow_non_ascii: true };
        // The byte minimum is below the character minimum or below the narrowest
        // character, so one byte less is not an independent probe.
        for (chars, bytes, charset) in [(min + 1, min, CharSet::literal('a')), (1, 1, wide)] {
            let schema = Schema::Str {
                min_chars: chars,
                max_chars: Some(8),
                min_bytes: bytes,
                max_bytes: None,
                charset,
                opaque: false,
            };
            let mut probe = |s: String| {
                (chars..=8).contains(&s.chars().count())
                    && s.chars().all(|c| if bytes == min { c == 'a' } else { !c.is_ascii() })
            };
            assert!(super::assert_str_boundaries_impl(&schema, &mut probe));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod empty_plan_strategy {
        pub mod strategy {
            pub mod new_tree {
                #[test]
                fn reports_plan_reason() {
                    super::super::super::super::test_support::methods::empty_plan("no lengths");
                }
            }
        }
    }

    mod dp_string_strategy {
        pub mod strategy {
            pub mod new_tree {
                #[test]
                fn draws_only_feasible_words() {
                    super::super::super::super::test_support::methods::words('m');
                }
            }
        }
    }

    mod dp_string_tree {
        pub mod value_tree {
            pub mod current {
                #[test]
                fn returns_visible_word() {
                    super::super::super::super::test_support::methods::word_current('ü');
                }
            }

            pub mod simplify {
                #[test]
                fn shrinks_after_wide_prefix() {
                    super::super::super::super::test_support::methods::word_simplify('ü');
                }
            }

            pub mod complicate {
                #[test]
                fn restores_character_once() {
                    super::super::super::super::test_support::methods::word_complicate('ü');
                }
            }
        }
    }

    mod distinct_map_strategy {
        pub mod strategy {
            pub mod new_tree {
                #[test]
                fn draws_one_value_per_new_key() {
                    super::super::super::super::test_support::methods::entries(7);
                }
            }
        }
    }

    mod distinct_map_tree {
        pub mod value_tree {
            pub mod current {
                #[test]
                fn omits_removed_entries() {
                    super::super::super::super::test_support::methods::map_current(7);
                }
            }

            pub mod simplify {
                #[test]
                fn visits_values_even_after_key_collisions() {
                    super::super::super::super::test_support::methods::map_simplify(7);
                }
            }

            pub mod complicate {
                #[test]
                fn restores_removals_keys_and_values() {
                    super::super::super::super::test_support::methods::map_complicate(7);
                }
            }
        }
    }

    mod int_domain_strategy {
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::int_domain_strategy;
        use super::super::test_support::{DomU8, OpaqueIntU8};
        use crate::kernel::DomainType;

        #[test]
        fn sampler_excludes_zero_on_plain_integers() {
            use super::super::test_support::nonzero_start;
            use alloc::collections::BTreeSet;

            let seen: BTreeSet<_> = (0..=255).map(nonzero_start).collect();
            assert_eq!(seen, (-5..=5).filter(|&n| n != 0).collect());
        }

        #[test]
        fn generates_admissible_values_for_interval_and_opaque_domains() {
            type HighBand = super::super::test_support::TestDom<
                u64,
                crate::primitive::Within<100, 200>,
                super::super::test_support::PredSchema,
            >;
            type EmptyIntDom = super::super::test_support::TestDom<
                u8,
                crate::composition::And<
                    crate::primitive::Within<1, 2>,
                    crate::primitive::Within<4, 5>,
                >,
                super::super::test_support::PredSchema,
            >;
            let cfg = || Config {
                cases: 16,
                rng_algorithm: RngAlgorithm::ChaCha,
                // Includes a value above the lower bound in 16 draws.
                rng_seed: RngSeed::Fixed(818_491),
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let bounded = || Config { max_local_rejects: 0, ..cfg() };
            let saw_gt_one_interval = core::cell::Cell::new(false);
            TestRunner::new(bounded())
                .run(&int_domain_strategy::<DomU8>(), |v| {
                    assert!((1..=10).contains(v.as_inner()));
                    saw_gt_one_interval.set(saw_gt_one_interval.get() | (*v.as_inner() > 1));
                    assert_ne!(alloc::format!("{v:?}"), "");
                    let r = DomU8::from_refined(v.into_refined());
                    assert!((1..=10).contains(r.as_refined().as_inner()));
                    assert!((1..=10).contains(&r.into_inner()));
                    Ok(())
                })
                .unwrap();
            assert!(saw_gt_one_interval.get());
            // This ChaCha stream reaches all five values in five accepted draws.
            let seen = [const { core::cell::Cell::new(false) }; 5];
            TestRunner::new(Config {
                cases: 5,
                rng_seed: RngSeed::Fixed(15_603),
                max_local_rejects: 16,
                ..cfg()
            })
            .run(&int_domain_strategy::<OpaqueIntU8>(), |v| {
                assert!((1..=5).contains(v.as_inner()));
                seen[usize::from(*v.as_inner() - 1)].set(true);
                Ok(())
            })
            .unwrap();
            assert_eq!(seen.map(core::cell::Cell::into_inner), [true; 5]);
            for raw in 1_u8..=5 {
                let v = OpaqueIntU8::try_new(raw).unwrap();
                let r = OpaqueIntU8::from_refined(v.into_refined());
                assert_eq!(*r.as_refined().as_inner(), raw);
                assert_eq!(r.into_inner(), raw);
            }
            // Interval disjoint from (-1..=1) kills `int_bounds_from_schema -> (-1, 1)` and match arm deletion.
            TestRunner::new(bounded())
                .run(&int_domain_strategy::<HighBand>(), |v| {
                    assert!((100..=200).contains(v.as_inner()));
                    Ok(())
                })
                .unwrap();
            // Contradictory empty schema short-circuits with zero retries instead of burning local rejects.
            let mut zero_runner = TestRunner::new(Config { cases: 1, ..bounded() });
            let err = proptest::strategy::Strategy::new_tree(
                &int_domain_strategy::<EmptyIntDom>(),
                &mut zero_runner,
            )
            .err()
            .unwrap();
            assert_eq!(err.message(), "empty bounded integer interval");
            let refined_err = proptest::strategy::Strategy::new_tree(
                &<u8 as super::super::RefinedSample>::refined_strategy::<
                    crate::composition::And<
                        crate::primitive::Within<1, 2>,
                        crate::primitive::Within<4, 5>,
                    >,
                >(),
                &mut zero_runner,
            )
            .err()
            .unwrap();
            assert_eq!(refined_err.message(), "empty bounded integer interval");
        }
    }

    mod str_domain_strategy {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::str_domain_strategy;
        use super::super::test_support::{
            AsciiBoundedStr, BothBoundedOptStr, ByteBoundedStr, EmptyCharsetStr, OpaqueSchemaStr,
            UnboundedNonEmptyStr, Utf8DenseStr, WideByteStr,
        };
        use crate::kernel::DomainType;

        fn draws_wide_word(pick: fn(&str) -> bool) -> bool {
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                rng_seed: RngSeed::Fixed(818_491),
                failure_persistence: None,
                ..Config::default()
            });
            let strategy = str_domain_strategy::<WideByteStr>();
            (0..4096).any(|_| pick(strategy.new_tree(&mut runner).unwrap().current().as_inner()))
        }

        #[test]
        fn byte_limit_alone_admits_eighteen_character_word() {
            let drawn = draws_wide_word(|word| word.chars().count() == 18);

            assert!(drawn);
        }

        #[test]
        fn byte_limit_alone_admits_word_past_sixty_eight_bytes() {
            let drawn = draws_wide_word(|word| word.len() > 68);

            assert!(drawn);
        }

        #[test]
        fn generates_admissible_strings_across_all_schema_shapes() {
            let cfg = || Config { cases: 16, failure_persistence: None, ..Config::default() };
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<Utf8DenseStr>(), |s| {
                    assert!((1..=2).contains(&s.as_inner().chars().count()));
                    assert!((3..=8).contains(&s.as_inner().len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<AsciiBoundedStr>(), |s| {
                    assert!((2..=4).contains(&s.as_inner().len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<ByteBoundedStr>(), |s| {
                    assert!((1..=6).contains(&s.as_inner().len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<BothBoundedOptStr>(), |s| {
                    assert!(s.as_inner().len() <= 4);
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<UnboundedNonEmptyStr>(), |s| {
                    assert_ne!(s.as_inner(), "");
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<EmptyCharsetStr>(), |s| {
                    assert_eq!(s.as_inner(), "");
                    let r = EmptyCharsetStr::from_refined(s.into_refined());
                    assert_eq!(r.as_refined().as_inner(), "");
                    assert_eq!(r.into_inner(), "");
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<super::super::test_support::Utf8NormalStr>(), |s| {
                    assert!((1..=4).contains(&s.as_inner().chars().count()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<OpaqueSchemaStr>(), |s| {
                    assert_ne!(s.as_inner(), "");
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<super::super::test_support::WideByteStr>(), |s| {
                    assert!((1..=4096).contains(&s.as_inner().len()));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn dp_string_shrinks_monotonically_without_modulo_wraparound() {
            // S15-11 (L134): `DpStringStrategy` shrinks monotonically without modulo wraparound,
            // formats via `Debug`, and rolls back cleanly across both transition and char slots.
            let letter_plan = super::super::utf8_pools(
                crate::algebra::CharSet::ASCII_LOWERCASE,
                None,
                false,
                crate::algebra::schema::StrTrimMode::None,
            );
            let letter_strat =
                super::super::dp_fixed_len_strategy(1, 1, alloc::sync::Arc::new(letter_plan));
            assert!(alloc::format!("{letter_strat:?}").contains("DpStringStrategy"));
            let mut saw_descent = false;
            for seed in 0_u8..32_u8 {
                let mut r = TestRunner::new_with_rng(
                    Config { cases: 1, failure_persistence: None, ..Config::default() },
                    proptest::test_runner::TestRng::from_seed(
                        proptest::test_runner::RngAlgorithm::ChaCha,
                        &[seed; 32],
                    ),
                );
                let mut tree =
                    proptest::strategy::Strategy::new_tree(&letter_strat, &mut r).unwrap();
                assert!(!proptest::strategy::ValueTree::complicate(&mut tree));
                let start = proptest::strategy::ValueTree::current(&tree);
                let mut trace = alloc::vec![start];
                while proptest::strategy::ValueTree::simplify(&mut tree) {
                    trace.push(proptest::strategy::ValueTree::current(&tree));
                }
                for value in &trace {
                    assert!(matches!(value.as_bytes(), [b'a'..=b'z']));
                }
                assert_eq!(trace.last().unwrap(), "a");
                assert!(trace.windows(2).all(|w| w[0] > w[1]));
                assert!(trace.len() <= 6);
                saw_descent |= trace.len() > 1;
            }
            assert!(saw_descent);
            // Multi-width `chars=2, bytes=3`: exercises both `t_trees` and `c_trees` in
            // `simplify` and `complicate` (rollback).
            let mw_plan = super::super::utf8_pools(
                crate::algebra::CharSet::ASCII_LOWERCASE
                    .union(crate::algebra::CharSet { ascii_mask: 0, allow_non_ascii: true }),
                None,
                false,
                crate::algebra::schema::StrTrimMode::None,
            );
            let mw_strat =
                super::super::dp_fixed_len_strategy(2, 3, alloc::sync::Arc::new(mw_plan));
            let mut saw_width_rollback = false;
            let mut saw_char_rollback = false;
            for seed in 0_u8..64_u8 {
                let mut r = TestRunner::new_with_rng(
                    Config { cases: 1, failure_persistence: None, ..Config::default() },
                    proptest::test_runner::TestRng::from_seed(
                        proptest::test_runner::RngAlgorithm::ChaCha,
                        &[seed; 32],
                    ),
                );
                let mut tree = proptest::strategy::Strategy::new_tree(&mw_strat, &mut r).unwrap();
                let start = proptest::strategy::ValueTree::current(&tree);
                let first_is_wide = start.chars().next().unwrap().len_utf8() > 1;
                if proptest::strategy::ValueTree::simplify(&mut tree) {
                    let after_first = proptest::strategy::ValueTree::current(&tree);
                    let mut rolled = false;
                    while proptest::strategy::ValueTree::complicate(&mut tree) {
                        rolled = true;
                    }
                    assert!(rolled);
                    assert_eq!(proptest::strategy::ValueTree::current(&tree), start);
                    if first_is_wide {
                        assert_eq!(after_first.chars().next().unwrap().len_utf8(), 1);
                        saw_width_rollback = true;
                    } else {
                        saw_char_rollback = true;
                    }
                }
                let mut t2 = proptest::strategy::Strategy::new_tree(&mw_strat, &mut r).unwrap();
                while proptest::strategy::ValueTree::simplify(&mut t2) {}
                assert_eq!(proptest::strategy::ValueTree::current(&t2), "aé");
            }
            assert!(saw_width_rollback);
            assert!(saw_char_rollback);
        }
    }

    mod str_domain_strategy_trimmed {
        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::str_domain_strategy_trimmed;
        use super::super::test_support::{AsciiBoundedStr, SpaceOnlyStr, XOrSpaceStr};
        use crate::kernel::DomainType;

        #[test]
        fn generates_trimmed_strings_and_handles_whitespace_only_fallback() {
            let cfg = || Config {
                cases: 32,
                rng_algorithm: RngAlgorithm::ChaCha,
                // Draws both XXX and X X in eight tries.
                rng_seed: RngSeed::Fixed(42),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            TestRunner::new(cfg())
                .run(&str_domain_strategy_trimmed::<AsciiBoundedStr>(), |s| {
                    let raw = s.as_inner();
                    assert!((2..=4).contains(&raw.len()));
                    assert!(raw.bytes().all(|b| b.is_ascii_uppercase()));
                    Ok(())
                })
                .unwrap();
            let mut runner = TestRunner::new(cfg());
            let mixed = str_domain_strategy_trimmed::<XOrSpaceStr<3>>();
            let seen: BTreeSet<_> = (0..8)
                .map(|_| mixed.new_tree(&mut runner).unwrap().current().into_inner())
                .collect();
            assert_eq!(seen, BTreeSet::from(["XXX".into(), "X X".into()]));
            let err =
                str_domain_strategy_trimmed::<SpaceOnlyStr>().new_tree(&mut runner).err().unwrap();
            assert_eq!(err.message(), "no admissible characters for string strategy");
        }
    }

    mod str_domain_strategy_from_pred {
        use alloc::collections::BTreeSet;
        use alloc::format;
        use alloc::string::String;
        use alloc::sync::Arc;
        use alloc::vec::Vec;
        use core::cell::RefCell;

        use proptest::strategy::{BoxedStrategy, Just, Strategy, ValueTree};
        use proptest::test_runner::{
            Config, RngAlgorithm, RngSeed, TestCaseError, TestError, TestRunner,
        };

        use super::super::test_support::{PredSchema, TestDom, first_moved_start, lost_minima};

        #[test]
        fn sampler_skips_normalized_repeats() {
            for seed in 0..16 {
                super::super::test_support::normalized_step(seed);
            }
        }

        #[test]
        fn samples_hex_words() {
            super::super::test_support::sampling::hex_words(818_491);
        }
        use super::super::{
            StrSampleHint, StrTrimMode, Utf8Pools, collect_dp_transitions, discrete_count_plans,
            dp_str_strategy, is_path_bad_char, raw_str_strategy_with_hint, str_count_plan,
            str_domain_strategy_from_pred, utf8_pools,
        };
        use crate::algebra::{CharSet, Schema};
        use crate::composition::And;
        use crate::kernel::DomainType;
        use crate::primitive::{
            CharLiteral, CharOr, EachChar, LenBytes, LenBytesEither, LenChars, NormalRelativePath,
            StrRule,
        };

        type SingleWidePred = StrRule<And<LenChars<1, 1>, LenBytesEither<2, 3>>>;
        type SingleWideDom = TestDom<String, SingleWidePred, PredSchema>;
        type MixedLitPred = StrRule<
            And<
                LenChars<1, 1>,
                And<LenBytes<2, 2>, EachChar<CharOr<CharLiteral<'a'>, CharLiteral<'ß'>>>>,
            >,
        >;
        type MixedLitDom = TestDom<String, MixedLitPred, PredSchema>;
        type TrimmedMixedPred = StrRule<
            And<
                LenChars<1, 3>,
                EachChar<CharOr<CharLiteral<' '>, CharOr<CharLiteral<'a'>, CharLiteral<'ß'>>>>,
            >,
        >;
        type TrimmedMixedDom = TestDom<String, TrimmedMixedPred, PredSchema>;
        type ShortPathPred = StrRule<And<LenChars<1, 1>, And<LenBytes<2, 2>, NormalRelativePath>>>;
        type ShortPathDom = TestDom<String, ShortPathPred, PredSchema>;

        #[test]
        fn utf8_dp_reachability_matches_exhaustive_width_table() {
            for mask in 0_u8..=15_u8 {
                let mut lits = alloc::vec::Vec::new();
                if (mask & 0b0010) != 0 {
                    lits.push('é');
                }
                if (mask & 0b0100) != 0 {
                    lits.push('中');
                }
                if (mask & 0b1000) != 0 {
                    lits.push('🦀');
                }
                let charset = CharSet {
                    ascii_mask: if (mask & 0b0001) != 0 { 1u128 << b'a' } else { 0 },
                    allow_non_ascii: !lits.is_empty(),
                };
                let plan = utf8_pools(charset, Some(&lits), false, StrTrimMode::None);
                for nc in 1_usize..=4 {
                    let mut ref_dp = [false; 17];
                    ref_dp[0] = true;
                    for _ in 0..nc {
                        let mut next = [false; 17];
                        for (cur, &ok) in ref_dp.iter().enumerate() {
                            if ok {
                                for w in 1..=4 {
                                    if (mask & (1 << (w - 1))) != 0 {
                                        next[cur + w] = true;
                                    }
                                }
                            }
                        }
                        ref_dp = next;
                    }
                    for (nb, &expected) in ref_dp.iter().enumerate() {
                        assert_eq!(plan.spans(nc, nb), expected, "mask={mask:#b} nc={nc} nb={nb}");
                    }
                }
            }
        }

        fn zero_reject_cfg() -> Config {
            Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            }
        }

        fn hint_sample_runner() -> TestRunner {
            TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Start each hint check from the same seed.
                rng_seed: RngSeed::Fixed(93),
                ..zero_reject_cfg()
            })
        }

        fn first_with_chars(strategy: &BoxedStrategy<String>, count: usize) -> Option<String> {
            let mut runner = hint_sample_runner();
            (0..4096)
                .map(|_| strategy.new_tree(&mut runner).unwrap().current())
                .find(|word| word.chars().count() == count)
        }

        fn letter_and(wide: &[char]) -> Utf8Pools {
            let charset = CharSet { allow_non_ascii: !wide.is_empty(), ..CharSet::literal('a') };
            utf8_pools(charset, Some(wide), false, StrTrimMode::None)
        }

        #[test]
        fn unary_char_range_reaches_count_below_distant_maximum() {
            let strategy = dp_str_strategy(1, Some(67), 0, None, None, letter_and(&[]));

            let witness = first_with_chars(&strategy, 66);

            assert_eq!(witness, Some("a".repeat(66)));
        }

        #[test]
        fn discrete_byte_length_reaches_count_below_distant_maximum() {
            let strategy = dp_str_strategy(0, None, 0, None, Some(&[132]), letter_and(&['é']));

            let witness = first_with_chars(&strategy, 131);

            assert_eq!(witness.map(|word| (word.chars().count(), word.len())), Some((131, 132)));
        }

        #[test]
        fn exact_count_keeps_only_feasible_byte_length() {
            let plan = letter_and(&['中']);
            let strategy = dp_str_strategy(1366, Some(1366), 4097, Some(4098), None, plan);

            let word = strategy.new_tree(&mut hint_sample_runner()).unwrap().current();

            assert_eq!(word, "中".repeat(1366));
        }

        #[test]
        fn max_forced_count_is_planned() {
            let plan = Arc::new(letter_and(&[]));

            let counts = str_count_plan(1 << 20, Some(1 << 20), 0, None, &plan).unwrap();

            assert_eq!(counts.window, [1 << 20]);
        }

        #[test]
        fn count_past_max_forced_limit_is_rejected() {
            let least = (1 << 20) + 1;
            let strategy = dp_str_strategy(least, Some(least), 0, None, None, letter_and(&[]));

            let rejection = strategy.new_tree(&mut hint_sample_runner()).err();

            assert_eq!(rejection, Some("empty string length plan".into()));
        }

        #[test]
        fn discrete_min_feasible_count_past_forced_limit_is_rejected() {
            let plan = Arc::new(letter_and(&['🦀']));

            let plans = discrete_count_plans(0, None, 0, None, &[4_194_303], &plan);

            assert_eq!(plans.len(), 0);
        }

        #[test]
        fn usize_max_count_is_rejected() {
            let strategy = dp_str_strategy(usize::MAX, None, 0, None, None, letter_and(&['é']));

            let rejection = strategy.new_tree(&mut hint_sample_runner()).err();

            assert_eq!(rejection, Some("empty string length plan".into()));
        }

        fn slash_may_follow(out: &str) -> bool {
            let charset =
                CharSet::literal('a').union(CharSet::literal('.')).union(CharSet::literal('/'));
            let plan = utf8_pools(charset, None, true, StrTrimMode::None);
            let (all, len) = collect_dp_transitions(&plan, false, (2, 3), false, out);
            all[..len].contains(&(true, 1))
        }

        #[test]
        fn slash_never_follows_dot_segment() {
            let allowed = [".", "..", "a/.", "a/.."].map(slash_may_follow);

            assert_eq!(allowed, [false; 4]);
        }

        #[test]
        fn slash_follows_names_ending_in_dots() {
            let allowed = ["a", "a.", "a..", "...", "a/a.", "a/..."].map(slash_may_follow);

            assert_eq!(allowed, [true; 6]);
        }

        fn final_dot_may_follow(out: &str) -> bool {
            !is_path_bad_char('.', out.len() + 1, out.len(), out, false)
        }

        #[test]
        fn final_dot_never_completes_dot_segment() {
            let allowed = ["a/", ".", "a/."].map(final_dot_may_follow);

            assert_eq!(allowed, [false; 3]);
        }

        #[test]
        fn final_dot_may_end_longer_name() {
            let allowed = ["a", "a.", ".."].map(final_dot_may_follow);

            assert_eq!(allowed, [true; 3]);
        }

        #[test]
        fn count_past_4096_is_planned() {
            let counts =
                str_count_plan(1, Some(4097), 0, None, &Arc::new(letter_and(&[]))).unwrap();

            let resolved = counts.resolve(counts.hi);

            assert_eq!(resolved, 4097);
        }

        #[test]
        fn four_width_counts_past_window_resolve_to_themselves() {
            let plan = Arc::new(letter_and(&['é', '中', '🦀']));
            let counts = discrete_count_plans(0, None, 0, None, &[6000], &plan).remove(0);

            let changed = (1500..=6000).find(|&count| counts.resolve(count) != count);

            assert_eq!(changed, None);
        }

        // Starts after content shrinking with 4,096 characters in 6,000 bytes.
        fn distant_counts(counts: Arc<super::super::CountPlan>) -> impl Strategy<Value = usize> {
            let word = "a".repeat(2192) + &"é".repeat(1904);
            super::super::ShorterWords {
                words: Just(word).boxed(),
                plan: counts.plan.clone(),
                choices: super::super::Sizes::Counts(counts),
            }
            .prop_map(|word| word.chars().count())
        }

        #[test]
        fn distant_start_keeps_shortest_failure_seen() {
            let plan = Arc::new(letter_and(&['é', '中', '🦀']));
            let counts = discrete_count_plans(0, None, 0, None, &[6000], &plan).remove(0);
            let shrunk = distant_counts(counts);

            let (tried, returned) = super::super::test_support::failures(
                0,
                &shrunk,
                |&count| count,
                |&count| !matches!(count, 1564 | 2200..),
            );
            assert_eq!(tried.into_iter().min(), Some(returned));
        }

        #[test]
        fn distant_start_reaches_least_failing_count() {
            let plan = Arc::new(letter_and(&['é', '中', '🦀']));
            let counts = discrete_count_plans(0, None, 0, None, &[6000], &plan).remove(0);
            let shrunk = distant_counts(counts);
            let tried = RefCell::new(Vec::new());

            let outcome = hint_sample_runner().run(&shrunk, |count| {
                tried.borrow_mut().push(count);
                if count < 2200 { Ok(()) } else { Err(TestCaseError::fail("count")) }
            });

            assert_eq!(outcome, Err(TestError::Fail("count".into(), 2200)));
            assert_eq!(tried.borrow()[..3], [4096, 2798, 2149]);
        }

        #[test]
        fn discrete_minimum_count_bounds_plan() {
            let plan = Arc::new(letter_and(&['é', '中', '🦀']));

            let counts = discrete_count_plans(5, None, 0, None, &[8], &plan).remove(0);

            assert_eq!(counts.window, [5, 6, 7, 8]);
        }

        #[test]
        fn discrete_plans_share_single_pool_arc() {
            let plan = Arc::new(letter_and(&['é']));

            let groups = discrete_count_plans(0, None, 0, None, &[3, 4, 5], &plan);

            assert_eq!((groups.len(), Arc::strong_count(&plan)), (3, 4));
        }

        #[test]
        fn infeasible_count_resolves_to_nearest_feasible_below() {
            let plan = Arc::new(letter_and(&['中']));
            let counts = str_count_plan(0, Some(200), 200, Some(200), &plan).unwrap();

            let resolved = [68, 69, 199, 200].map(|count| counts.resolve(count));

            assert_eq!(resolved, [68, 68, 198, 200]);
        }

        #[test]
        fn infeasible_count_resolves_across_widest_gap() {
            let plan = Arc::new(letter_and(&['🦀']));
            let counts = str_count_plan(0, Some(200), 200, Some(200), &plan).unwrap();

            let resolved = [197, 198, 199, 200].map(|count| counts.resolve(count));

            assert_eq!(resolved, [197, 197, 197, 200]);
        }

        #[test]
        fn infeasible_tail_start_draws_nearest_feasible_below() {
            let plan = Arc::new(letter_and(&['中']));
            let counts = str_count_plan(0, Some(200), 200, Some(200), &plan).unwrap();
            let drawn = counts.counts_from(Just(199).boxed());

            let count = drawn.new_tree(&mut hint_sample_runner()).unwrap().current();

            assert_eq!(count, 198);
        }

        #[test]
        fn infeasible_discrete_count_resolves_to_nearest_feasible_below() {
            let plan = Arc::new(letter_and(&['中']));
            let counts = discrete_count_plans(0, None, 0, None, &[200], &plan).remove(0);

            let resolved = [68, 69, 199, 200].map(|count| counts.resolve(count));

            assert_eq!(resolved, [68, 68, 198, 200]);
        }

        #[test]
        fn count_past_every_feasible_one_resolves_within_window() {
            let charset = CharSet { allow_non_ascii: true, ..CharSet::literal('/') };
            let plan = Arc::new(utf8_pools(charset, Some(&['é']), true, StrTrimMode::None));
            let counts = str_count_plan(1, Some(200), 200, Some(200), &plan).unwrap();

            let count = counts.resolve(200);

            assert_eq!(count, 133);
        }

        #[test]
        fn counts_past_every_feasible_one_keep_shortest_failure_seen() {
            let charset = CharSet { allow_non_ascii: true, ..CharSet::literal('/') };
            let plan = Arc::new(utf8_pools(charset, Some(&['é']), true, StrTrimMode::None));
            let counts = discrete_count_plans(1, None, 1, None, &[600], &plan).remove(0);

            let lost = lost_minima(
                &counts.strategy(),
                |word| word.chars().count(),
                |count| count < 380 && count != 364,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn byte_limit_alone_sets_greatest_count() {
            let plan = Arc::new(letter_and(&['é', '中', '🦀']));

            let counts = str_count_plan(0, None, 1, Some(4096), &plan).unwrap();

            assert_eq!((counts.window[0], counts.hi), (1, 4096));
        }

        #[test]
        fn tighter_byte_limit_caps_planned_ascii_count() {
            let plan = Arc::new(letter_and(&[]));

            let counts = str_count_plan(1, Some(100), 0, Some(40), &plan).unwrap();

            assert_eq!((counts.window[0], counts.hi), (1, 40));
        }

        #[test]
        fn tighter_byte_limit_caps_planned_two_byte_count() {
            let charset = CharSet { ascii_mask: 0, allow_non_ascii: true };
            let plan = Arc::new(utf8_pools(charset, Some(&['é']), false, StrTrimMode::None));

            let counts = str_count_plan(1, Some(100), 0, Some(40), &plan).unwrap();

            assert_eq!((counts.window[0], counts.hi), (1, 20));
        }

        #[test]
        fn small_count_range_keeps_shortest_failure_seen() {
            let strategy = dp_str_strategy(1, Some(3), 0, None, None, letter_and(&[]));

            let lost = lost_minima(&strategy, |word| word.chars().count(), |count| count == 3);

            assert_eq!(lost, []);
        }

        #[test]
        fn count_range_with_gaps_keeps_shortest_failure_seen() {
            let plan = Arc::new(letter_and(&['中']));
            let counts = discrete_count_plans(0, None, 0, None, &[200], &plan).remove(0);

            let lost = lost_minima(
                &counts.strategy(),
                |word| word.chars().count(),
                |count| count % 3 == 0,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn discrete_lengths_declared_longest_first_shrink_to_shortest_word() {
            let schema = Schema::Str {
                min_chars: 1,
                max_chars: Some(8),
                min_bytes: 1,
                max_bytes: Some(8),
                charset: CharSet::literal('a'),
                opaque: false,
            };
            let hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![8, 1]),
                ..StrSampleHint::default()
            };
            let mut runner = hint_sample_runner();
            let tree = raw_str_strategy_with_hint(&schema, &hint).new_tree(&mut runner).unwrap();

            let shrunk = runner.run_one(tree, |_| Err(TestCaseError::fail("always fails")));

            assert_eq!(shrunk, Err(TestError::Fail("always fails".into(), String::from("a"))));
        }

        #[test]
        fn covers_discrete_multibyte_mixed_literals_and_multibyte_paths_with_zero_rejections() {
            let mut runner = hint_sample_runner();
            let wide = str_domain_strategy_from_pred::<SingleWideDom>(false);
            let short = str_domain_strategy_from_pred::<ShortPathDom>(false);
            let mut widths = BTreeSet::new();
            let mut paths = BTreeSet::new();
            for _ in 0..12 {
                let s = wide.new_tree(&mut runner).unwrap().current();
                assert_eq!(s.as_inner().chars().count(), 1);
                widths.insert(s.as_inner().len());

                let path = short.new_tree(&mut runner).unwrap().current();
                assert_eq!(path.as_inner().chars().count(), 1);
                assert_eq!(path.as_inner().len(), 2);
                paths.insert(path.into_inner());
            }
            assert_eq!(widths, BTreeSet::from([2, 3]));
            assert!(paths.len() > 1);

            TestRunner::new(zero_reject_cfg())
                .run(&str_domain_strategy_from_pred::<MixedLitDom>(false), |s| {
                    assert_eq!(s.as_inner(), "ß");
                    Ok(())
                })
                .unwrap();
            TestRunner::new(zero_reject_cfg())
                .run(&str_domain_strategy_from_pred::<TrimmedMixedDom>(true), |s| {
                    assert_eq!(s.as_inner().trim(), s.as_inner());
                    assert!((1..=3).contains(&s.as_inner().chars().count()));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn covers_fallback_and_non_ascii_path_hint_branches() {
            let non_ascii_schema = Schema::Str {
                min_chars: 1,
                max_chars: Some(2),
                min_bytes: 2,
                max_bytes: Some(8),
                charset: CharSet { ascii_mask: 0, allow_non_ascii: true },
                opaque: false,
            };
            let mut runner = hint_sample_runner();
            let raw = raw_str_strategy_with_hint(&non_ascii_schema, &StrSampleHint::default());
            let mut lengths = BTreeSet::new();
            for _ in 0..21 {
                let s = raw.new_tree(&mut runner).unwrap().current();
                assert!((1..=2).contains(&s.chars().count()));
                assert!(s.chars().all(|c| !c.is_ascii()));
                lengths.insert(s.len());
            }
            assert_eq!(lengths, (2..=8).collect());
            let opaque_path_hint = StrSampleHint {
                is_normal_relative_path: true,
                discrete_byte_lens: Some(alloc::vec![4, 8]),
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&Schema::Opaque, &opaque_path_hint), |s| {
                    assert!(matches!(s.len(), 4 | 8));
                    Ok(())
                })
                .unwrap();
            let disjoint_hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![99]),
                ..StrSampleHint::default()
            };
            let empty_strat = raw_str_strategy_with_hint(&non_ascii_schema, &disjoint_hint);
            assert!(format!("{empty_strat:?}").contains("EmptyPlanStrategy"));
            let ascii_schema = Schema::Str {
                min_chars: 1,
                max_chars: Some(4),
                min_bytes: 1,
                max_bytes: Some(4),
                charset: CharSet::ASCII_LOWERCASE,
                opaque: false,
            };
            drop(raw_str_strategy_with_hint(&ascii_schema, &disjoint_hint));
            let mb_path_schema = Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 2,
                max_bytes: Some(3),
                charset: CharSet::ANY,
                opaque: true,
            };
            let mb_path_hint = StrSampleHint {
                is_normal_relative_path: true,
                discrete_byte_lens: Some(alloc::vec![2, 3]),
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&mb_path_schema, &mb_path_hint), |s| {
                    assert_eq!(s.chars().count(), 1);
                    assert!(matches!(s.len(), 2 | 3));
                    Ok(())
                })
                .unwrap();
            let non_ascii_path_hint = StrSampleHint {
                is_normal_relative_path: true,
                discrete_byte_lens: Some(alloc::vec![2, 4]),
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&non_ascii_schema, &non_ascii_path_hint), |s| {
                    assert!(matches!(s.len(), 2 | 4));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn covers_unreachable_discrete_and_exact_upper_span_branches() {
            let non_ascii_unbounded = Schema::Str {
                min_chars: 1,
                max_chars: None,
                min_bytes: 2,
                max_bytes: None,
                charset: CharSet { ascii_mask: 0, allow_non_ascii: true },
                opaque: false,
            };
            TestRunner::new(zero_reject_cfg())
                .run(
                    &raw_str_strategy_with_hint(&non_ascii_unbounded, &StrSampleHint::default()),
                    |s| {
                        assert_ne!(s, "");
                        assert!(s.chars().all(|c| !c.is_ascii()));
                        Ok(())
                    },
                )
                .unwrap();
            let step3_discrete_hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![2]),
                non_ascii_literals: Some(alloc::vec!['🦀']),
                ..StrSampleHint::default()
            };
            let step3_hint = StrSampleHint {
                non_ascii_literals: Some(alloc::vec!['🦀']),
                ..StrSampleHint::default()
            };
            let unreachable_schema = Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 2,
                max_bytes: Some(3),
                charset: CharSet { ascii_mask: 1u128 << b'a', allow_non_ascii: true },
                opaque: true,
            };
            drop(raw_str_strategy_with_hint(&unreachable_schema, &step3_discrete_hint));
            drop(raw_str_strategy_with_hint(&unreachable_schema, &step3_hint));
            // Discrete 130-byte mixed ASCII/2-byte string hits nc_hi_raw > span_hi exact upper.
            let discrete_wide_schema = Schema::Str {
                min_chars: 1,
                max_chars: None,
                min_bytes: 65,
                max_bytes: Some(130),
                charset: CharSet { ascii_mask: 1u128 << b'a', allow_non_ascii: true },
                opaque: true,
            };
            let discrete_wide_hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![0, 130]),
                non_ascii_literals: Some(alloc::vec!['é']),
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&discrete_wide_schema, &discrete_wide_hint), |s| {
                    assert_eq!(s.len(), 130);
                    Ok(())
                })
                .unwrap();
            // Zero-length discrete len when min_chars == 0 && min_bytes == 0.
            let zero_ok_schema = Schema::Str {
                min_chars: 0,
                max_chars: Some(2),
                min_bytes: 0,
                max_bytes: Some(2),
                charset: CharSet::literal('a'),
                opaque: false,
            };
            let zero_hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![0]),
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&zero_ok_schema, &zero_hint), |s| {
                    assert_eq!(s, "");
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn empty_alphabet_requires_zero_length_to_be_admissible() {
            let mut runner = TestRunner::new(zero_reject_cfg());
            let hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![0, 1]),
                ..StrSampleHint::default()
            };
            let mut draw = |min_chars| {
                let schema = Schema::Str {
                    min_chars,
                    max_chars: Some(1),
                    min_bytes: 0,
                    max_bytes: Some(1),
                    charset: CharSet::EMPTY,
                    opaque: false,
                };
                raw_str_strategy_with_hint(&schema, &hint)
                    .new_tree(&mut runner)
                    .map(|tree| tree.current())
            };
            assert_eq!(draw(0), Ok(String::new()));
            assert_eq!(draw(1), Err("no admissible characters for string strategy".into()));
        }

        #[test]
        fn covers_empty_schema_trimmed_edge_and_ascii_trim_plans() {
            let mut runner = TestRunner::new(zero_reject_cfg());
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&Schema::Empty, &StrSampleHint::default()),
                    &mut runner,
                )
                .is_err()
            );
            let empty_lens_hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![]),
                ..StrSampleHint::default()
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&Schema::Opaque, &empty_lens_hint),
                    &mut runner,
                )
                .is_err()
            );
            // Unicode trim (' ' | 'é'): edge_mask != mid_mask (both realizable and impossible).
            let ws_mb_schema = Schema::Str {
                min_chars: 3,
                max_chars: Some(3),
                min_bytes: 5,
                max_bytes: Some(5),
                charset: CharSet { ascii_mask: 1u128 << b' ', allow_non_ascii: true },
                opaque: true,
            };
            let mb_e_unicode_hint = StrSampleHint {
                non_ascii_literals: Some(alloc::vec!['é']),
                trim_mode: StrTrimMode::Unicode,
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&ws_mb_schema, &mb_e_unicode_hint), |s| {
                    assert_eq!(s, "é é");
                    Ok(())
                })
                .unwrap();
            let ws_mb_impossible = Schema::Str {
                min_chars: 2,
                max_chars: Some(2),
                min_bytes: 3,
                max_bytes: Some(3),
                charset: CharSet { ascii_mask: 1u128 << b' ', allow_non_ascii: true },
                opaque: true,
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&ws_mb_impossible, &mb_e_unicode_hint),
                    &mut runner,
                )
                .is_err()
            );
            // ASCII trim preserves NBSP and vertical tab.
            let ascii_nbsp_schema = Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 1,
                max_bytes: Some(2),
                charset: CharSet {
                    ascii_mask: (1u128 << b' ') | (1u128 << 0x0b),
                    allow_non_ascii: true,
                },
                opaque: true,
            };
            let ascii_nbsp_hint = StrSampleHint {
                non_ascii_literals: Some(alloc::vec!['\u{00a0}']),
                trim_mode: StrTrimMode::Ascii,
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&ascii_nbsp_schema, &ascii_nbsp_hint), |s| {
                    assert!(matches!(s.as_str(), "\u{000b}" | "\u{00a0}"));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn covers_slash_overflow_and_hi_lt_lo_utf8_plans() {
            let mut runner = TestRunner::new(zero_reject_cfg());
            let mb_e_hint = StrSampleHint {
                non_ascii_literals: Some(alloc::vec!['é']),
                ..StrSampleHint::default()
            };
            let slash_overflow = Schema::Str {
                min_chars: 3,
                max_chars: Some(3),
                min_bytes: 7,
                max_bytes: Some(7),
                charset: CharSet { ascii_mask: 1u128 << b'/', allow_non_ascii: true },
                opaque: true,
            };
            let slash_path_hint = StrSampleHint {
                is_normal_relative_path: true,
                non_ascii_literals: Some(alloc::vec!['é']),
                ..StrSampleHint::default()
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&slash_overflow, &slash_path_hint),
                    &mut runner,
                )
                .is_err()
            );
            let slash_too_few_bytes = Schema::Str {
                min_chars: 3,
                max_chars: Some(3),
                min_bytes: 4,
                max_bytes: Some(4),
                charset: CharSet { ascii_mask: 1u128 << b'/', allow_non_ascii: true },
                opaque: true,
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&slash_too_few_bytes, &slash_path_hint),
                    &mut runner,
                )
                .is_err()
            );
            let mb_hi_lt_lo = Schema::Str {
                min_chars: 2,
                max_chars: Some(2),
                min_bytes: 2,
                max_bytes: Some(2),
                charset: CharSet { ascii_mask: 0, allow_non_ascii: true },
                opaque: true,
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&mb_hi_lt_lo, &mb_e_hint),
                    &mut runner,
                )
                .is_err()
            );
        }

        #[test]
        fn covers_dot_path_and_punctuation_plans() {
            let plain_path_hint =
                StrSampleHint { is_normal_relative_path: true, ..StrSampleHint::default() };
            let dot_path_ok = Schema::Str {
                min_chars: 1,
                max_chars: Some(3),
                min_bytes: 1,
                max_bytes: Some(3),
                charset: CharSet::literal('.'),
                opaque: false,
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&dot_path_ok, &plain_path_hint), |s| {
                    assert_eq!(s, "...");
                    Ok(())
                })
                .unwrap();
            let dot_slash_path = Schema::Str {
                min_chars: 5,
                max_chars: Some(7),
                min_bytes: 5,
                max_bytes: Some(7),
                charset: CharSet::literal('.').union(CharSet::literal('/')),
                opaque: false,
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&dot_slash_path, &plain_path_hint), |s| {
                    assert!(<crate::primitive::NormalRelativePath as crate::kernel::Predicate<str>>::check(&s).is_ok());
                    Ok(())
                })
                .unwrap();
            let colon_path_ok = Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 1,
                max_bytes: Some(1),
                charset: CharSet::literal(':'),
                opaque: false,
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&colon_path_ok, &plain_path_hint), |s| {
                    assert_eq!(s, ":");
                    Ok(())
                })
                .unwrap();
            let punct_path = Schema::Str {
                min_chars: 2,
                max_chars: Some(2),
                min_bytes: 2,
                max_bytes: Some(2),
                charset: CharSet::literal('.')
                    .union(CharSet::literal(':'))
                    .union(CharSet::literal('a')),
                opaque: false,
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&punct_path, &plain_path_hint), |s| {
                    assert!(<crate::primitive::NormalRelativePath as crate::kernel::Predicate<str>>::check(&s).is_ok());
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn covers_discrete_path_and_empty_ascii_range_plans() {
            let mut runner = TestRunner::new(zero_reject_cfg());
            let plain_path_hint =
                StrSampleHint { is_normal_relative_path: true, ..StrSampleHint::default() };
            let non_ascii_discrete_path = Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 2,
                max_bytes: Some(3),
                charset: CharSet { ascii_mask: 1u128 << b'x', allow_non_ascii: true },
                opaque: true,
            };
            let non_ascii_discrete_hint = StrSampleHint {
                is_normal_relative_path: true,
                discrete_byte_lens: Some(alloc::vec![2, 3]),
                non_ascii_literals: Some(alloc::vec!['λ', '猫']),
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(
                    &raw_str_strategy_with_hint(&non_ascii_discrete_path, &non_ascii_discrete_hint),
                    |s| {
                        assert!(matches!(s.as_str(), "λ" | "猫"));
                        Ok(())
                    },
                )
                .unwrap();
            let dot_path_empty = Schema::Str {
                min_chars: 1,
                max_chars: Some(2),
                min_bytes: 1,
                max_bytes: Some(2),
                charset: CharSet::literal('.'),
                opaque: false,
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&dot_path_empty, &plain_path_hint),
                    &mut runner,
                )
                .is_err()
            );
            let ascii_empty = Schema::Str {
                min_chars: 3,
                max_chars: Some(3),
                min_bytes: 1,
                max_bytes: Some(2),
                charset: CharSet::ASCII_LOWERCASE,
                opaque: false,
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&ascii_empty, &StrSampleHint::default()),
                    &mut runner,
                )
                .is_err()
            );
        }

        #[test]
        fn covers_multi_slash_trimmed_crab_and_empty_charset_min_bytes() {
            let mut runner = TestRunner::new(zero_reject_cfg());
            let slash_path_hint = StrSampleHint {
                is_normal_relative_path: true,
                non_ascii_literals: Some(alloc::vec!['é']),
                ..StrSampleHint::default()
            };
            let slash_five = Schema::Str {
                min_chars: 5,
                max_chars: Some(5),
                min_bytes: 8,
                max_bytes: Some(8),
                charset: CharSet { ascii_mask: 1u128 << b'/', allow_non_ascii: true },
                opaque: true,
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&slash_five, &slash_path_hint), |s| {
                    assert_eq!(s, "é/é/é");
                    Ok(())
                })
                .unwrap();
            let slash_four_full = Schema::Str {
                min_chars: 4,
                max_chars: Some(4),
                min_bytes: 8,
                max_bytes: Some(8),
                charset: CharSet { ascii_mask: 1u128 << b'/', allow_non_ascii: true },
                opaque: true,
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&slash_four_full, &slash_path_hint), |s| {
                    assert_eq!(s, "éééé");
                    Ok(())
                })
                .unwrap();
            let ws_crab = Schema::Str {
                min_chars: 4,
                max_chars: Some(4),
                min_bytes: 10,
                max_bytes: Some(10),
                charset: CharSet { ascii_mask: 1u128 << b' ', allow_non_ascii: true },
                opaque: true,
            };
            let crab_hint = StrSampleHint {
                non_ascii_literals: Some(alloc::vec!['🦀']),
                trim_mode: StrTrimMode::Unicode,
                ..StrSampleHint::default()
            };
            TestRunner::new(zero_reject_cfg())
                .run(&raw_str_strategy_with_hint(&ws_crab, &crab_hint), |s| {
                    assert_eq!(s, "🦀  🦀");
                    Ok(())
                })
                .unwrap();
            let empty_cs_min_bytes = Schema::Str {
                min_chars: 0,
                max_chars: Some(4),
                min_bytes: 1,
                max_bytes: Some(4),
                charset: CharSet::EMPTY,
                opaque: false,
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &raw_str_strategy_with_hint(&empty_cs_min_bytes, &StrSampleHint::default()),
                    &mut runner,
                )
                .is_err()
            );
            // Bounded string upper boundary inclusion up to 256 and cap above 256.
            TestRunner::new(zero_reject_cfg())
                .run(&super::super::bounded_str_strategy(1, Some(100), 1, Some(100)), |s| {
                    assert!((1..=100).contains(&s.len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(zero_reject_cfg())
                .run(&super::super::bounded_str_strategy(1, Some(300), 1, Some(300)), |s| {
                    assert!((1..=300).contains(&s.len()));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn covers_exact_upper_bounds_and_explicit_ascii_trim_mode_preservation() {
            type AsciiTrimPred = StrRule<And<LenChars<1, 2>, crate::primitive::IsAsciiTrimmed>>;
            type AsciiTrimDom = TestDom<String, AsciiTrimPred, PredSchema>;

            #[derive(Debug)]
            struct ExplicitAsciiTrim(crate::kernel::Refined<String, AsciiTrimPred>);

            impl crate::kernel::ValueSeal for ExplicitAsciiTrim {}
            impl crate::kernel::Value for ExplicitAsciiTrim {}

            impl DomainType for ExplicitAsciiTrim {
                type Raw = String;
                type Predicate = AsciiTrimPred;
                type Error = <AsciiTrimPred as crate::kernel::Predicate<String>>::Error;
                fn try_new(raw: String) -> Result<Self, Self::Error> {
                    crate::kernel::Refined::try_new(raw).map(Self)
                }
                fn from_refined(refined: crate::kernel::Refined<String, AsciiTrimPred>) -> Self {
                    Self(refined)
                }
                fn as_inner(&self) -> &String {
                    self.0.as_inner()
                }
                fn as_refined(&self) -> &crate::kernel::Refined<String, AsciiTrimPred> {
                    &self.0
                }
                fn into_inner(self) -> String {
                    self.0.into_inner()
                }
                fn into_refined(self) -> crate::kernel::Refined<String, AsciiTrimPred> {
                    self.0
                }
                fn schema() -> Schema {
                    <AsciiTrimPred as crate::algebra::PredicateSchema<String>>::schema()
                }
                fn __str_sample_hint() -> StrSampleHint {
                    <AsciiTrimPred as crate::algebra::PredicateSchema<String>>::__str_sample_hint()
                }
            }

            let discrete_over_cap = Schema::Str {
                min_chars: 1,
                max_chars: None,
                min_bytes: 1,
                max_bytes: Some(300),
                charset: CharSet { ascii_mask: 1u128 << b'a', allow_non_ascii: true },
                opaque: true,
            };
            let over_cap_hint = StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![300]),
                non_ascii_literals: Some(alloc::vec!['é']),
                ..StrSampleHint::default()
            };
            drop(raw_str_strategy_with_hint(&discrete_over_cap, &over_cap_hint));
            for cap in [66, 300] {
                let ranged = Schema::Str {
                    min_chars: 1,
                    max_chars: Some(cap),
                    min_bytes: 1,
                    max_bytes: Some(cap),
                    charset: CharSet::literal('a'),
                    opaque: false,
                };
                TestRunner::new(zero_reject_cfg())
                    .run(&raw_str_strategy_with_hint(&ranged, &StrSampleHint::default()), |s| {
                        assert!((1..=cap).contains(&s.len()));
                        Ok(())
                    })
                    .unwrap();
            }
            TestRunner::new(zero_reject_cfg())
                .run(&str_domain_strategy_from_pred::<AsciiTrimDom>(true), |s| {
                    assert_eq!(s.as_inner().trim_ascii(), s.as_inner());
                    Ok(())
                })
                .unwrap();
            TestRunner::new(zero_reject_cfg())
                .run(&super::super::str_domain_strategy_trimmed::<ExplicitAsciiTrim>(), |s| {
                    assert_eq!(s.as_inner().trim_ascii(), s.as_inner());
                    let roundtrip = ExplicitAsciiTrim::from_refined(s.into_refined());
                    assert_eq!(roundtrip.as_refined().as_inner(), roundtrip.as_inner());
                    assert_ne!(roundtrip.into_inner().trim_ascii(), "");
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn explicit_lengths_cannot_trade_crab_for_aa() {
            use super::super::test_support::{failures, start};
            for path in [false, true] {
                let charset = CharSet { allow_non_ascii: true, ..CharSet::literal('a') };
                let plan = utf8_pools(charset, Some(&['🦀']), path, StrTrimMode::None);
                let strategy = dp_str_strategy(1, Some(2), 2, Some(4), Some(&[2, 4]), plan);
                let seed = (0..64).find(|&s| start(s, &strategy) == "🦀").unwrap();
                let (tried, end) = failures(seed, &strategy, String::clone, |s| {
                    !["aa", "🦀"].contains(&s.as_str())
                });
                assert_eq!(tried, ["🦀"]);
                assert_eq!(end, "🦀");
            }
        }

        #[test]
        fn only_distinct_feasible_lengths_are_tried() {
            use super::super::test_support::{failures, start};
            let charset = CharSet { allow_non_ascii: true, ..CharSet::literal('/') };
            let plan = utf8_pools(charset, Some(&['é']), true, StrTrimMode::None);
            for (strategy, first, last) in [
                (dp_str_strategy(1, Some(1), 1, None, None, letter_and(&['🦀'])), "🦀", "a"),
                (dp_str_strategy(3, Some(3), 5, Some(6), Some(&[5, 6]), plan), "ééé", "é/é"),
                (dp_str_strategy(1, Some(4), 4, Some(4), None, letter_and(&['🦀'])), "aaaa", "🦀"),
            ] {
                let seed = (0..128).find(|&s| start(s, &strategy) == first).unwrap();
                let (tried, end) = failures(seed, &strategy, String::clone, |_| false);
                assert_eq!(tried, [first, last]);
                assert_eq!(end, last);
            }
        }

        #[test]
        fn shorter_count_cannot_trade_aa_for_crab() {
            use super::super::test_support::{failures, start};
            let strategy = dp_str_strategy(1, Some(2), 0, None, None, letter_and(&['🦀']));

            let starts: Vec<_> = (0..256).filter(|&seed| start(seed, &strategy) == "aa").collect();
            assert_ne!(starts, [] as [u64; 0]);
            for seed in starts {
                let (tried, end) =
                    failures(seed, &strategy, String::clone, |s| s != "aa" && s != "🦀");
                assert!(tried.iter().all(|s| s == "aa"));
                assert_eq!(end, "aa");
            }
        }

        #[test]
        fn count_and_byte_draws_preserve_next_sample() {
            use proptest::arbitrary::any;
            use proptest::sample::select;

            let plan = Arc::new(letter_and(&['é', '中', '🦀']));
            let counts = proptest::prop_oneof![
                2 => select(alloc::vec![1_usize, 4, 3]),
                6 => select(alloc::vec![1, 2, 3, 4]),
            ];
            let nested = counts.prop_flat_map(move |nc| {
                let plan = plan.clone();
                let sizes = proptest::prop_oneof![
                    2 => select(alloc::vec![nc, 4 * nc, nc + (3 * nc).div_ceil(2)]),
                    6 => select((nc..=4 * nc).collect::<Vec<_>>()),
                ];
                sizes.prop_flat_map(move |nb| {
                    super::super::dp_fixed_len_strategy(nc, nb, plan.clone())
                })
            });
            let strategy =
                dp_str_strategy(1, Some(4), 0, None, None, letter_and(&['é', '中', '🦀']));
            let moved = first_moved_start(&(strategy, any::<u64>()), &(nested, any::<u64>()));
            assert_eq!(moved, None);
        }

        #[test]
        fn detects_failure_that_grows_then_recovers() {
            use super::super::test_support::witnessed_minimum;
            for (middle, expected) in [(1, None), (3, Some((0, 1, 3)))] {
                let tree = super::super::FromTree(proptest::num::usize::BinarySearch::new(2));
                let trace = tree.prop_map(move |n| [1, middle, 1][n]);
                let lost = witnessed_minimum(0, &trace, |&n| n, |_| false);
                assert_eq!(lost, expected);
            }
        }

        #[test]
        fn byte_length_shrink_keeps_shortest_failure_seen() {
            let plan = letter_and(&['é', '中', '🦀']);
            let strategy = dp_str_strategy(1, Some(1), 0, None, None, plan);

            let returned =
                super::super::test_support::returned_failures(&strategy, String::len, |_| false);
            assert_eq!(returned, [1]);
            let lost: Vec<_> = (2..=4)
                .flat_map(|passing| lost_minima(&strategy, String::len, |len| len == passing))
                .collect();

            assert_eq!(lost, []);
        }

        #[test]
        fn path_byte_length_shrink_keeps_shortest_failure_seen() {
            let charset = CharSet { allow_non_ascii: true, ..CharSet::literal('a') };
            let plan = utf8_pools(charset, Some(&['é', '中', '🦀']), true, StrTrimMode::None);
            let strategy = dp_str_strategy(1, Some(1), 0, None, None, plan);

            let lost = lost_minima(&strategy, String::len, |len| len == 4);

            assert_eq!(lost, []);
        }

        #[test]
        fn letter_shrink_keeps_first_failure_seen() {
            let charset = CharSet { ascii_mask: 0b111 << b'a', allow_non_ascii: false };
            let plan = utf8_pools(charset, None, false, StrTrimMode::None);
            let strategy = dp_str_strategy(1, Some(1), 0, None, None, plan);

            let lost = lost_minima(
                &strategy,
                |word| usize::from(word.as_bytes()[0] - b'a'),
                |letter| letter == 1,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn path_arrangement_shrink_keeps_first_failure_seen() {
            // Every path of three characters in four bytes, in draw order.
            let order = ["aaé", "aéa", "a/é", "éaa", "é/a"];
            let charset = CharSet {
                allow_non_ascii: true,
                ..CharSet::literal('a').union(CharSet::literal('/'))
            };
            let plan = utf8_pools(charset, Some(&['é']), true, StrTrimMode::None);
            let strategy = dp_str_strategy(3, Some(3), 0, None, Some(&[4]), plan);

            let lost = lost_minima(
                &strategy,
                |word| order.iter().position(|path| path == word).unwrap(),
                |rank| !matches!(rank, 0 | 2),
            );

            assert_eq!(lost, []);
        }
    }

    mod str_domain_strategy_with_lens {
        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::str_domain_strategy_with_lens;
        use super::super::test_support::{
            AsciiBoundedStr, EmptyCharsetStr, OpaqueSchemaStr, UnboundedNonEmptyStr,
        };
        use crate::kernel::DomainType;

        #[test]
        fn filters_requested_lengths_and_rejects_empty_intersections() {
            type Either24 = super::super::test_support::TestDom<
                alloc::string::String,
                crate::primitive::StrRule<crate::primitive::LenBytesEither<2, 4>>,
                super::super::test_support::PredSchema,
            >;
            let cfg = || Config {
                cases: 16,
                rng_algorithm: RngAlgorithm::ChaCha,
                // Reaches both admissible lengths in 16 draws.
                rng_seed: RngSeed::Fixed(42),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let mut runner = TestRunner::new(cfg());
            let nonempty = str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[0, 2, 20]);
            let lengths: BTreeSet<_> = (0..runner.config().cases)
                .map(|_| nonempty.new_tree(&mut runner).unwrap().current().as_inner().len())
                .collect();
            assert_eq!(lengths, BTreeSet::from([2, 20]));
            // Only 2 is within the ASCII domain's 2..=4 character bounds.
            TestRunner::new(cfg())
                .run(&str_domain_strategy_with_lens::<AsciiBoundedStr>(&[0, 2, 20]), |s| {
                    assert_eq!(s.as_inner().len(), 2);
                    Ok(())
                })
                .unwrap();
            // The unbounded domain also accepts 20 as the only requested byte length.
            TestRunner::new(cfg())
                .run(&str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[20]), |s| {
                    assert_eq!(s.as_inner().len(), 20);
                    Ok(())
                })
                .unwrap();
            let opaque = str_domain_strategy_with_lens::<OpaqueSchemaStr>(&[3, 5]);
            let lengths: BTreeSet<_> = (0..runner.config().cases)
                .map(|_| opaque.new_tree(&mut runner).unwrap().current().as_inner().len())
                .collect();
            assert_eq!(lengths, BTreeSet::from([3, 5]));
            TestRunner::new(cfg())
                .run(&str_domain_strategy_with_lens::<EmptyCharsetStr>(&[0]), |s| {
                    assert_eq!(s.as_inner(), "");
                    Ok(())
                })
                .unwrap();
            // 3 fits the schema's 2..=4 interval but fails the discrete predicate.
            TestRunner::new(cfg())
                .run(&str_domain_strategy_with_lens::<Either24>(&[2, 3, 9]), |s| {
                    assert_eq!(s.as_inner().len(), 2);
                    Ok(())
                })
                .unwrap();
            let err = str_domain_strategy_with_lens::<Either24>(&[3])
                .new_tree(&mut runner)
                .err()
                .unwrap();
            assert_eq!(err.message(), "empty string length plan");
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn discrete_lengths_are_uniform_and_singletons_shrink_in_zero_steps() {
            let cfg = Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            // Discrete byte-length selection weights each feasible byte length uniformly
            // regardless of how many UTF-8 scalar-count plans exist for each byte length.
            let mut rng_runner = TestRunner::new_with_rng(
                cfg,
                proptest::test_runner::TestRng::from_seed(
                    proptest::test_runner::RngAlgorithm::ChaCha,
                    &[19; 32],
                ),
            );
            let utf8_schema = crate::algebra::Schema::Str {
                min_chars: 1,
                max_chars: Some(2),
                min_bytes: 1,
                max_bytes: Some(2),
                charset: crate::algebra::CharSet::ANY,
                opaque: false,
            };
            let hint_12 = crate::algebra::schema::StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![2, 1, 2, 10]),
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let strat_12 = super::super::raw_str_strategy_with_hint(&utf8_schema, &hint_12);
            let mut len1 = 0_usize;
            let mut len2 = 0_usize;
            for _ in 0..400 {
                let s = proptest::strategy::ValueTree::current(
                    &proptest::strategy::Strategy::new_tree(&strat_12, &mut rng_runner).unwrap(),
                );
                assert!(matches!(s.len(), 1 | 2));
                if s.len() == 1 {
                    len1 += 1;
                } else {
                    len2 += 1;
                }
            }
            assert!((150..=250).contains(&len1), "expected balanced len1, got {len1}/{len2}");
            // Single discrete byte length with multiple scalar plans (2 bytes -> 1 or 2 chars)
            // and singleton string (`Just` tree, 0 shrink steps).
            let hint_two = crate::algebra::schema::StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![2]),
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let strat_two = super::super::raw_str_strategy_with_hint(&utf8_schema, &hint_two);
            let s2 = proptest::strategy::ValueTree::current(
                &proptest::strategy::Strategy::new_tree(&strat_two, &mut rng_runner).unwrap(),
            );
            assert_eq!(s2.len(), 2);

            let single_schema = crate::algebra::Schema::Str {
                min_chars: 3,
                max_chars: Some(3),
                min_bytes: 3,
                max_bytes: Some(3),
                charset: crate::algebra::CharSet::literal('a'),
                opaque: false,
            };
            let single_strat = super::super::raw_str_strategy_with_hint(
                &single_schema,
                &crate::algebra::schema::StrSampleHint::default(),
            );
            let mut single_tree =
                proptest::strategy::Strategy::new_tree(&single_strat, &mut rng_runner).unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&single_tree), "aaa");
            assert!(!proptest::strategy::ValueTree::simplify(&mut single_tree));

            // Forced-slash singleton path ("é/é") and bad-char-filtered singleton path ("a").
            let slash_path_schema = crate::algebra::Schema::Str {
                min_chars: 3,
                max_chars: Some(3),
                min_bytes: 5,
                max_bytes: Some(5),
                charset: crate::algebra::CharSet {
                    ascii_mask: crate::algebra::CharSet::literal('/').ascii_mask,
                    allow_non_ascii: true,
                },
                opaque: false,
            };
            let slash_hint = crate::algebra::schema::StrSampleHint {
                is_normal_relative_path: true,
                non_ascii_literals: Some(alloc::vec!['é']),
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let slash_strat =
                super::super::raw_str_strategy_with_hint(&slash_path_schema, &slash_hint);
            let mut slash_tree =
                proptest::strategy::Strategy::new_tree(&slash_strat, &mut rng_runner).unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&slash_tree), "é/é");
            assert!(!proptest::strategy::ValueTree::simplify(&mut slash_tree));

            let dot_a_schema = crate::algebra::Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 1,
                max_bytes: Some(1),
                charset: crate::algebra::CharSet::literal('.')
                    .union(crate::algebra::CharSet::literal('a')),
                opaque: false,
            };
            let dot_a_hint = crate::algebra::schema::StrSampleHint {
                is_normal_relative_path: true,
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let dot_a_strat = super::super::raw_str_strategy_with_hint(&dot_a_schema, &dot_a_hint);
            let mut dot_a_tree =
                proptest::strategy::Strategy::new_tree(&dot_a_strat, &mut rng_runner).unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&dot_a_tree), "a");
            assert!(!proptest::strategy::ValueTree::simplify(&mut dot_a_tree));

            // Multi-width (non-singleton) single-(nc, nb) plan (`nc=2, nb=3` with `a | é`)
            // hits `all_len != 1` inside `try_unique_dp_string`.
            let multi_w_schema = crate::algebra::Schema::Str {
                min_chars: 2,
                max_chars: Some(2),
                min_bytes: 3,
                max_bytes: Some(3),
                charset: crate::algebra::CharSet {
                    ascii_mask: crate::algebra::CharSet::literal('a').ascii_mask,
                    allow_non_ascii: true,
                },
                opaque: false,
            };
            let multi_w_hint = crate::algebra::schema::StrSampleHint {
                non_ascii_literals: Some(alloc::vec!['é']),
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let multi_w_strat =
                super::super::raw_str_strategy_with_hint(&multi_w_schema, &multi_w_hint);
            let multi_w_val = proptest::strategy::ValueTree::current(
                &proptest::strategy::Strategy::new_tree(&multi_w_strat, &mut rng_runner).unwrap(),
            );
            assert_eq!(multi_w_val.len(), 3);
            assert_eq!(multi_w_val.chars().count(), 2);

            // Single discrete length whose exact char count is infeasible (`nc_lo > nc_hi_raw`) is skipped.
            let imposs_discrete = crate::algebra::schema::StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![5]),
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let imposs_schema = crate::algebra::Schema::Str {
                min_chars: 1,
                max_chars: Some(1),
                min_bytes: 1,
                max_bytes: Some(8),
                charset: crate::algebra::CharSet::ASCII_LOWERCASE,
                opaque: false,
            };
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &super::super::raw_str_strategy_with_hint(&imposs_schema, &imposs_discrete),
                    &mut rng_runner,
                )
                .is_err()
            );

            // Empty discrete byte length `0` with `min_c == 0` yields 0-step `Just("")`.
            let zero_hint = crate::algebra::schema::StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![0]),
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let zero_schema = crate::algebra::Schema::Str {
                min_chars: 0,
                max_chars: Some(4),
                min_bytes: 0,
                max_bytes: Some(4),
                charset: crate::algebra::CharSet::ASCII_LOWERCASE,
                opaque: false,
            };
            let mut zero_tree = proptest::strategy::Strategy::new_tree(
                &super::super::raw_str_strategy_with_hint(&zero_schema, &zero_hint),
                &mut rng_runner,
            )
            .unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&zero_tree), "");
            assert!(!proptest::strategy::ValueTree::simplify(&mut zero_tree));

            // Discrete length 0 with `min_c == 1` is skipped while length 1 succeeds.
            let zero_and_one = crate::algebra::schema::StrSampleHint {
                discrete_byte_lens: Some(alloc::vec![0, 1]),
                ..crate::algebra::schema::StrSampleHint::default()
            };
            let min1_schema = crate::algebra::Schema::Str {
                min_chars: 1,
                max_chars: Some(4),
                min_bytes: 0,
                max_bytes: Some(4),
                charset: crate::algebra::CharSet::ASCII_LOWERCASE,
                opaque: false,
            };
            let min1_val = proptest::strategy::ValueTree::current(
                &proptest::strategy::Strategy::new_tree(
                    &super::super::raw_str_strategy_with_hint(&min1_schema, &zero_and_one),
                    &mut rng_runner,
                )
                .unwrap(),
            );
            assert_eq!(min1_val.len(), 1);
        }
    }

    mod normal_relative_path_strategy_with_lens {
        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::normal_relative_path_strategy_with_lens;
        use super::super::test_support::RelPathStr;
        use crate::kernel::DomainType;

        #[test]
        fn generates_discrete_length_normal_relative_paths_with_zero_rejections() {
            let mut runner = TestRunner::new(Config {
                cases: 32,
                rng_algorithm: RngAlgorithm::ChaCha,
                rng_seed: RngSeed::Fixed(818_491),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let paths = normal_relative_path_strategy_with_lens::<RelPathStr>(&[4, 8]);
            // Exercise single and multiple segments at each requested byte length.
            let observed: BTreeSet<_> = (0..runner.config().cases)
                .map(|_| {
                    let path = paths.new_tree(&mut runner).unwrap().current();
                    let s = path.as_inner();
                    assert!(!s.starts_with('/'));
                    assert!(s.split('/').all(|seg| !matches!(seg, "" | "." | "..")));
                    (s.len(), s.contains('/'))
                })
                .collect();
            assert_eq!(observed, BTreeSet::from([(4, false), (4, true), (8, false), (8, true)]));
        }
    }

    mod normal_relative_path_strategy {
        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::normal_relative_path_strategy;
        use super::super::test_support::{
            EmptyCharsetRelPathStr, LongRelPathStr, NoSlashRelPathStr, OpaqueRelPathStr,
            RelPathStr, ShortRelPathStr, UpperRelPathStr,
        };
        use crate::kernel::DomainType;

        #[test]
        fn byte_limit_alone_admits_every_character_count() {
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                rng_seed: RngSeed::Fixed(818_491),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let strategy = normal_relative_path_strategy::<LongRelPathStr>();

            let counts: BTreeSet<usize> = (0..2048)
                .map(|_| {
                    strategy.new_tree(&mut runner).unwrap().current().as_inner().chars().count()
                })
                .collect();

            assert_eq!(counts, (10..=80).collect());
        }

        #[test]
        fn generates_valid_normal_relative_paths() {
            let cfg = || Config {
                cases: 16,
                rng_algorithm: RngAlgorithm::ChaCha,
                // This seed reaches all five short lengths in 16 draws.
                rng_seed: RngSeed::Fixed(818_491),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            TestRunner::new(cfg())
                .run(&normal_relative_path_strategy::<RelPathStr>(), |path| {
                    let s = path.as_inner();
                    assert_ne!(s, "");
                    assert!(!s.starts_with('/'));
                    assert!(s.split('/').all(|seg| !matches!(seg, "" | "." | "..")));
                    Ok(())
                })
                .unwrap();
            let mut runner = TestRunner::new(cfg());
            let short = normal_relative_path_strategy::<ShortRelPathStr>();
            let lengths: BTreeSet<_> = (0..runner.config().cases)
                .map(|_| short.new_tree(&mut runner).unwrap().current().as_inner().len())
                .collect();
            assert_eq!(lengths, BTreeSet::from([1, 2, 3, 4, 5]));
            TestRunner::new(cfg())
                .run(&normal_relative_path_strategy::<LongRelPathStr>(), |path| {
                    assert!((40..=80).contains(&path.as_inner().len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&normal_relative_path_strategy::<UpperRelPathStr>(), |path| {
                    assert!(
                        path.as_inner()
                            .split('/')
                            .all(|seg| seg.chars().all(|c| c.is_ascii_uppercase()))
                    );
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&normal_relative_path_strategy::<NoSlashRelPathStr>(), |path| {
                    assert!(path.as_inner().chars().all(|c| c.is_ascii_lowercase()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&normal_relative_path_strategy::<OpaqueRelPathStr>(), |path| {
                    assert_ne!(path.as_inner(), "");
                    Ok(())
                })
                .unwrap();
            let mut runner = TestRunner::new(cfg());
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &normal_relative_path_strategy::<EmptyCharsetRelPathStr>(),
                    &mut runner,
                )
                .is_err()
            );
        }
    }

    mod closed_set_strategy {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::closed_set_strategy;
        use super::super::test_support::TestTier;
        use crate::primitive::ClosedSet;

        #[test]
        fn generates_all_closed_set_members() {
            assert_eq!(TestTier::Free.index(), 0);
            assert_eq!(TestTier::Pro.index(), 1);
            assert_eq!(TestTier::Free.as_str(), "free");
            assert_eq!(TestTier::Pro.as_str(), "pro");
            let mut runner = TestRunner::new(Config {
                cases: 16,
                rng_algorithm: RngAlgorithm::ChaCha,
                // Draws both tiers within 16 samples.
                rng_seed: RngSeed::Fixed(818_491),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let tiers = closed_set_strategy::<TestTier>();
            let mut seen = [false; 2];
            for _ in 0..runner.config().cases {
                let tier = tiers.new_tree(&mut runner).unwrap().current();
                seen[tier.index()] = true;
            }
            assert_eq!(seen, [true, true]);
        }
    }

    mod string {
        pub mod boundary_probe {
            pub mod assert_domain_boundaries {
                use alloc::string::String;

                use super::super::super::super::BoundaryProbe;
                use super::super::super::super::test_support::{
                    AsciiBoundedStr, BothBoundedOptStr, ByteBoundedStr, EmptyCharsetStr,
                    OpaqueSchemaStr, RelPathStr, SpaceOnlyStr, UnboundedNonEmptyStr, Utf8DenseStr,
                    Utf8WideStr,
                };

                #[test]
                fn probes_bounded_unbounded_empty_and_opaque_string_domains() {
                    String::assert_domain_boundaries::<AsciiBoundedStr>();
                    String::assert_domain_boundaries::<ByteBoundedStr>();
                    String::assert_domain_boundaries::<BothBoundedOptStr>();
                    String::assert_domain_boundaries::<UnboundedNonEmptyStr>();
                    String::assert_domain_boundaries::<EmptyCharsetStr>();
                    String::assert_domain_boundaries::<RelPathStr>();
                    String::assert_domain_boundaries::<OpaqueSchemaStr>();
                    String::assert_domain_boundaries::<Utf8DenseStr>();
                    String::assert_domain_boundaries::<Utf8WideStr>();
                    String::assert_domain_boundaries::<SpaceOnlyStr>();
                }

                #[test]
                #[should_panic(expected = "must be accepted")]
                fn panics_when_string_domain_contradicts_its_schema() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AlwaysRejectStr;
                    impl Predicate<String> for AlwaysRejectStr {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Err(())
                        }
                    }
                    impl PredicateSchema<String> for AlwaysRejectStr {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<TestDom<String, AlwaysRejectStr, PredSchema>>(
                    );
                }

                #[test]
                #[should_panic(expected = "min - 1 must be rejected")]
                fn panics_when_string_domain_accepts_below_min() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsEmptyPred;
                    impl Predicate<String> for AcceptsEmptyPred {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Ok(())
                        }
                    }
                    impl PredicateSchema<String> for AcceptsEmptyPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<TestDom<String, AcceptsEmptyPred, PredSchema>>(
                    );
                }

                #[test]
                #[should_panic(expected = "max + 1 must be rejected")]
                fn panics_when_string_domain_accepts_above_max() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsOverMaxPred;
                    impl Predicate<String> for AcceptsOverMaxPred {
                        type Error = ();
                        fn check(value: &String) -> Result<(), ()> {
                            if value.is_empty() { Err(()) } else { Ok(()) }
                        }
                    }
                    impl PredicateSchema<String> for AcceptsOverMaxPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(3),
                                min_bytes: 1,
                                max_bytes: Some(3),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AcceptsOverMaxPred, PredSchema>,
                    >();
                }
            }
        }

        pub mod refined_sample {
            pub mod refined_strategy {
                use alloc::string::String;

                use proptest::test_runner::{Config, TestRunner};

                use super::super::super::super::RefinedSample;
                use crate::composition::And;
                use crate::primitive::{
                    CharLiteral, CharOr, EachChar, LenBytes, LenBytesEither, LenChars, NonEmpty,
                    NormalRelativePath, StrRule,
                };

                #[cfg(feature = "unicode")]
                #[test]
                fn samples_normalized_strings_and_paths() {
                    use crate::boundary::testing::test_support::sampling;

                    sampling::composition(818_491);
                }

                #[test]
                fn generates_admissible_refined_strings() {
                    let cfg = || Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    TestRunner::new(cfg())
                        .run(&String::refined_strategy::<StrRule<NonEmpty>>(), |s| {
                            assert_ne!(s.as_inner(), "");
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&String::refined_strategy::<StrRule<LenBytes<2, 5>>>(), |s| {
                            assert!((2..=5).contains(&s.as_inner().len()));
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&String::refined_strategy::<StrRule<NormalRelativePath>>(), |s| {
                            assert_ne!(s.as_inner(), "");
                            assert!(!s.as_inner().starts_with('/'));
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&String::refined_strategy::<StrRule<LenBytesEither<4, 8>>>(), |s| {
                            assert!(matches!(s.as_inner().len(), 4 | 8));
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(
                            &String::refined_strategy::<
                                StrRule<And<NormalRelativePath, LenBytesEither<4, 8>>>,
                            >(),
                            |s| {
                                assert!(matches!(s.as_inner().len(), 4 | 8));
                                assert!(!s.as_inner().starts_with('/'));
                                Ok(())
                            },
                        )
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(
                            &String::refined_strategy::<
                                StrRule<
                                    And<
                                        EachChar<CharOr<CharLiteral<'é'>, CharLiteral<'中'>>>,
                                        LenChars<1, 4>,
                                    >,
                                >,
                            >(),
                            |s| {
                                assert!((1..=4).contains(&s.as_inner().chars().count()));
                                assert!(s.as_inner().chars().all(|c| matches!(c, 'é' | '中')));
                                Ok(())
                            },
                        )
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(
                            &String::refined_strategy::<
                                StrRule<And<LenChars<1, 4>, LenBytes<8, 8>>>,
                            >(),
                            |s| {
                                assert!((1..=4).contains(&s.as_inner().chars().count()));
                                assert_eq!(s.as_inner().len(), 8);
                                Ok(())
                            },
                        )
                        .unwrap();
                }

                #[test]
                fn preserves_unrestricted_char_or_widths() {
                    struct AnyCharPred;
                    impl crate::primitive::CharPredicate for AnyCharPred {
                        fn test(_: char) -> bool {
                            true
                        }
                    }
                    impl crate::algebra::CharSetOf for AnyCharPred {
                        const CHAR_SET: crate::algebra::CharSet = crate::algebra::CharSet::ANY;
                    }
                    let cfg = || Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    TestRunner::new(cfg())
                        .run(
                            &String::refined_strategy::<
                                StrRule<
                                    And<
                                        And<LenChars<1, 1>, LenBytes<3, 3>>,
                                        EachChar<CharOr<AnyCharPred, CharLiteral<'é'>>>,
                                    >,
                                >,
                            >(),
                            |s| {
                                assert_eq!(s.as_inner().chars().count(), 1);
                                assert_eq!(s.as_inner().len(), 3);
                                Ok(())
                            },
                        )
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(
                            &String::refined_strategy::<
                                StrRule<
                                    And<
                                        And<LenChars<1, 1>, LenBytes<3, 3>>,
                                        EachChar<CharOr<CharLiteral<'é'>, AnyCharPred>>,
                                    >,
                                >,
                            >(),
                            |s| {
                                assert_eq!(s.as_inner().chars().count(), 1);
                                assert_eq!(s.as_inner().len(), 3);
                                Ok(())
                            },
                        )
                        .unwrap();
                }

                #[test]
                fn avoids_trimmed_path_trailing_parent_segment() {
                    type TrimmedDotPath = StrRule<
                        And<
                            And<LenChars<5, 5>, NormalRelativePath>,
                            And<
                                EachChar<
                                    CharOr<
                                        CharLiteral<' '>,
                                        CharOr<CharLiteral<'.'>, CharLiteral<'/'>>,
                                    >,
                                >,
                                crate::primitive::IsTrimmed,
                            >,
                        >,
                    >;
                    type MbTrimmedPath = StrRule<
                        And<
                            And<And<LenChars<4, 4>, LenBytes<5, 5>>, NormalRelativePath>,
                            And<
                                EachChar<
                                    CharOr<
                                        CharLiteral<'é'>,
                                        CharOr<
                                            CharLiteral<' '>,
                                            CharOr<CharLiteral<'.'>, CharLiteral<'/'>>,
                                        >,
                                    >,
                                >,
                                crate::primitive::IsTrimmed,
                            >,
                        >,
                    >;
                    type MbDotTrailing = StrRule<
                        And<
                            And<And<LenChars<4, 4>, LenBytes<6, 6>>, NormalRelativePath>,
                            And<
                                EachChar<
                                    CharOr<
                                        CharLiteral<'é'>,
                                        CharOr<CharLiteral<'.'>, CharLiteral<'/'>>,
                                    >,
                                >,
                                crate::primitive::IsTrimmed,
                            >,
                        >,
                    >;

                    let cfg = || Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    let seen_paths = core::cell::RefCell::new(alloc::collections::BTreeSet::new());
                    let mut trim_runner = TestRunner::new(Config {
                        cases: 256,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        rng_seed: proptest::test_runner::RngSeed::Fixed(17),
                        failure_persistence: None,
                        ..Config::default()
                    });
                    trim_runner
                        .run(&String::refined_strategy::<TrimmedDotPath>(), |s| {
                            seen_paths.borrow_mut().insert(s.as_inner().clone());
                            Ok(())
                        })
                        .unwrap();
                    assert_eq!(seen_paths.borrow().len(), 9);
                    assert!(seen_paths.borrow().contains(". / ."));
                    TestRunner::new(Config {
                        cases: 128,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        rng_seed: proptest::test_runner::RngSeed::Fixed(19),
                        failure_persistence: None,
                        ..Config::default()
                    })
                    .run(&String::refined_strategy::<MbTrimmedPath>(), |s| {
                        assert_eq!(s.as_inner().chars().count(), 4);
                        assert_eq!(s.as_inner().len(), 5);
                        Ok(())
                    })
                    .unwrap();
                    TestRunner::new(cfg())
                        .run(&String::refined_strategy::<MbDotTrailing>(), |s| {
                            assert_eq!(s.as_inner().chars().count(), 4);
                            assert_eq!(s.as_inner().len(), 6);
                            Ok(())
                        })
                        .unwrap();
                }

                #[cfg(feature = "unicode")]
                #[test]
                fn filters_non_nfc_literals_while_keeping_residual_combining_check() {
                    type NfcLetters = EachChar<CharOr<CharLiteral<'\u{212a}'>, CharLiteral<'中'>>>;
                    type Nfc64 = StrRule<
                        And<LenChars<64, 64>, And<NfcLetters, crate::boundary::unicode::IsNfc>>,
                    >;
                    type AllNonNfc = StrRule<
                        And<
                            LenChars<1, 1>,
                            And<EachChar<CharLiteral<'\u{212a}'>>, crate::boundary::unicode::IsNfc>,
                        >,
                    >;
                    type CombiningNfc = StrRule<
                        And<
                            LenChars<2, 2>,
                            And<
                                EachChar<CharOr<CharLiteral<'e'>, CharLiteral<'\u{0301}'>>>,
                                crate::boundary::unicode::IsNfc,
                            >,
                        >,
                    >;

                    TestRunner::new(Config {
                        cases: 16,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        rng_seed: proptest::test_runner::RngSeed::Fixed(42),
                        failure_persistence: None,
                        ..Config::default()
                    })
                    .run(&String::refined_strategy::<Nfc64>(), |s| {
                        assert_eq!(s.as_inner(), &"中".repeat(64));
                        Ok(())
                    })
                    .unwrap();
                    let mut empty_runner = TestRunner::new(Config {
                        cases: 1,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    let err = proptest::strategy::Strategy::new_tree(
                        &String::refined_strategy::<AllNonNfc>(),
                        &mut empty_runner,
                    )
                    .err()
                    .unwrap();
                    assert_eq!(err.message(), "no admissible characters for string strategy");
                    TestRunner::new(Config {
                        cases: 16,
                        max_local_rejects: 64,
                        failure_persistence: None,
                        ..Config::default()
                    })
                    .run(&String::refined_strategy::<CombiningNfc>(), |s| {
                        assert_ne!(s.as_inner(), "e\u{0301}");
                        Ok(())
                    })
                    .unwrap();
                }

                #[test]
                fn byte_length_shrink_keeps_shortest_failure_seen() {
                    let strategy = String::refined_strategy::<StrRule<LenChars<1, 1>>>();

                    let lost = super::super::super::super::test_support::lost_minima(
                        &strategy,
                        |word| word.as_inner().len(),
                        |len| len == 4,
                    );

                    assert_eq!(lost, []);
                }
            }
        }
    }

    mod assert_boundaries {
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

        use super::super::assert_boundaries;
        use super::super::test_support::{
            AsciiBoundedStr, DomI8, DomI16, DomI32, DomI64, DomI128, DomIsize, DomU8, DomU16,
            DomU32, DomU64, DomUsize, FullI128, MaxCeilU8, OpaqueIntU8, WideAtLeastI128,
            WideAtMostI128, ZeroFloorU8,
        };
        use crate::algebra::Schema;
        use crate::kernel::{DomainType, Predicate, Refined, Value};

        #[test]
        fn huge_bounds() {
            super::super::test_support::huge_bounds(0);
            super::super::test_support::huge_bounds(2);
        }

        #[test]
        fn uneven_bounds() {
            super::super::test_support::uneven_bounds(2);
        }

        static UNIT_SEEN: [AtomicI32; 8] = [const { AtomicI32::new(0) }; 8];
        static UNIT_LEN: AtomicUsize = AtomicUsize::new(0);

        struct UnitRecordPred;

        impl Predicate<i32> for UnitRecordPred {
            type Error = ();

            fn check(value: &i32) -> Result<(), ()> {
                let idx = UNIT_LEN.fetch_add(1, Ordering::Relaxed);
                UNIT_SEEN[idx % UNIT_SEEN.len()].store(*value, Ordering::Relaxed);
                if (10..=20).contains(value) { Ok(()) } else { Err(()) }
            }
        }

        #[derive(Debug)]
        struct RecordingInt(Refined<i32, UnitRecordPred>);

        impl crate::kernel::ValueSeal for RecordingInt {}
        impl Value for RecordingInt {}

        impl DomainType for RecordingInt {
            type Raw = i32;
            type Predicate = UnitRecordPred;
            type Error = ();

            fn try_new(value: i32) -> Result<Self, ()> {
                Refined::try_new(value).map(Self)
            }
            fn as_inner(&self) -> &i32 {
                self.0.as_inner()
            }
            fn into_inner(self) -> i32 {
                self.0.into_inner()
            }
            fn as_refined(&self) -> &Refined<i32, UnitRecordPred> {
                &self.0
            }
            fn into_refined(self) -> Refined<i32, UnitRecordPred> {
                self.0
            }
            fn from_refined(refined: Refined<i32, UnitRecordPred>) -> Self {
                Self(refined)
            }
            fn schema() -> Schema {
                Schema::IntInterval { min: 10, max: 20 }
            }
        }

        #[test]
        fn assert_int_boundaries_probes_exact_midpoint_and_neighbors() {
            UNIT_LEN.store(0, Ordering::Relaxed);
            assert_boundaries::<RecordingInt>();
            let len = UNIT_LEN.load(Ordering::Relaxed);
            let seen: Vec<i32> = (0..len).map(|i| UNIT_SEEN[i].load(Ordering::Relaxed)).collect();
            assert_eq!(seen, alloc::vec![10, 20, 15, 9, 21]);
            let sample = RecordingInt::try_new(12).unwrap();
            assert_eq!(*sample.as_inner(), 12);
            assert_eq!(*sample.as_refined().as_inner(), 12);
            let rebuilt = RecordingInt::from_refined(sample.into_refined());
            assert_eq!(rebuilt.into_inner(), 12);
        }

        macro_rules! probe_nonzero_dom {
            ($dom:ident, $ty:ty, $lo:expr, $hi:expr) => {{
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                struct $dom(crate::kernel::Refined<$ty, crate::primitive::Within<$lo, $hi>>);
                impl crate::kernel::ValueSeal for $dom {}
                impl crate::kernel::Value for $dom {}
                impl crate::kernel::DomainType for $dom {
                    type Raw = $ty;
                    type Predicate = crate::primitive::Within<$lo, $hi>;
                    type Error = crate::primitive::RangeError<$ty>;
                    fn try_new(raw: Self::Raw) -> Result<Self, Self::Error> {
                        crate::kernel::Refined::try_new(raw).map(Self)
                    }
                    fn as_inner(&self) -> &Self::Raw {
                        self.0.as_inner()
                    }
                    fn into_inner(self) -> Self::Raw {
                        self.0.into_inner()
                    }
                    fn as_refined(&self) -> &crate::kernel::Refined<Self::Raw, Self::Predicate> {
                        &self.0
                    }
                    fn into_refined(self) -> crate::kernel::Refined<Self::Raw, Self::Predicate> {
                        self.0
                    }
                    fn from_refined(r: crate::kernel::Refined<Self::Raw, Self::Predicate>) -> Self {
                        Self(r)
                    }
                    fn schema() -> crate::algebra::Schema {
                        <Self::Predicate as crate::algebra::PredicateSchema<Self::Raw>>::schema()
                    }
                }
                assert_boundaries::<$dom>();
                let mut runner =
                    proptest::test_runner::TestRunner::new(proptest::test_runner::Config {
                        cases: 4,
                        max_local_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    });
                let strat = <$ty as super::super::RefinedSample>::refined_strategy::<
                    crate::primitive::Within<$lo, $hi>,
                >();
                runner
                    .run(&strat, |r| {
                        let d = $dom::from_refined(r);
                        assert_eq!(*d.as_inner(), *d.as_refined().as_inner());
                        let _ = d.into_inner();
                        Ok(())
                    })
                    .unwrap();
                let sample =
                    $dom::try_new(<$ty as crate::primitive::Numeric>::from_i128($hi).unwrap())
                        .unwrap();
                let _ = sample.into_refined();
            }};
        }

        #[test]
        fn probes_all_integer_widths_carrier_edges_opaque_and_strings() {
            use core::num::{
                NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize,
                NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize,
            };

            super::super::test_support::empty_alphabet_probes();

            assert_boundaries::<DomI8>();
            assert_boundaries::<DomI16>();
            assert_boundaries::<DomI32>();
            assert_boundaries::<DomI64>();
            assert_boundaries::<DomI128>();
            assert_boundaries::<FullI128>();
            assert_boundaries::<WideAtLeastI128>();
            assert_boundaries::<WideAtMostI128>();
            assert_boundaries::<DomIsize>();
            assert_boundaries::<DomU8>();
            assert_boundaries::<DomU16>();
            assert_boundaries::<DomU32>();
            assert_boundaries::<DomU64>();
            assert_boundaries::<DomUsize>();
            assert_boundaries::<ZeroFloorU8>();
            assert_boundaries::<MaxCeilU8>();
            assert_boundaries::<OpaqueIntU8>();
            assert_boundaries::<AsciiBoundedStr>();
            assert_boundaries::<super::super::test_support::Utf8DenseStr>();
            assert_boundaries::<super::super::test_support::Utf8WideStr>();
            assert_boundaries::<super::super::test_support::SpaceOnlyStr>();

            probe_nonzero_dom!(DomNzI8, NonZeroI8, -5, 5);
            probe_nonzero_dom!(DomNzI16, NonZeroI16, -5, 5);
            probe_nonzero_dom!(DomNzI32, NonZeroI32, -5, 5);
            probe_nonzero_dom!(DomNzI64, NonZeroI64, -5, 5);
            probe_nonzero_dom!(DomNzI128, NonZeroI128, -5, 5);
            probe_nonzero_dom!(DomNzIsize, NonZeroIsize, -5, 5);
            probe_nonzero_dom!(DomNzU8, NonZeroU8, 1, 10);
            probe_nonzero_dom!(DomNzU16, NonZeroU16, 1, 10);
            probe_nonzero_dom!(DomNzU32, NonZeroU32, 1, 10);
            probe_nonzero_dom!(DomNzU64, NonZeroU64, 1, 10);
            probe_nonzero_dom!(DomNzUsize, NonZeroUsize, 1, 10);
        }

        #[test]
        #[should_panic(expected = "excluded char must be rejected")]
        fn rejects_loose_predicate_with_empty_alphabet_on_nul() {
            let schema = crate::algebra::Schema::Str {
                min_chars: 0,
                max_chars: Some(4),
                min_bytes: 0,
                max_bytes: Some(4),
                charset: crate::algebra::CharSet { ascii_mask: 0, allow_non_ascii: false },
                opaque: false,
            };
            let _ = super::super::assert_str_boundaries_impl(&schema, &mut |s| {
                s.is_empty() || s == "\0"
            });
        }

        #[test]
        #[should_panic(expected = "excluded char must be rejected")]
        fn rejects_loose_predicate_with_empty_alphabet_on_ascii() {
            let schema = crate::algebra::Schema::Str {
                min_chars: 0,
                max_chars: Some(4),
                min_bytes: 0,
                max_bytes: Some(4),
                charset: crate::algebra::CharSet { ascii_mask: 0, allow_non_ascii: false },
                opaque: false,
            };
            let _ = super::super::assert_str_boundaries_impl(&schema, &mut |s| {
                s.is_empty() || s == "a"
            });
        }
    }

    mod prop_total {
        use core::cell::Cell;

        use super::super::test_support::DomU8;
        use super::super::{int_domain_strategy, prop_total};
        use crate::kernel::DomainType;

        #[test]
        fn starts_a_fresh_tree_for_each_callback() {
            use proptest::strategy::{Just, Strategy};

            let starts = Cell::new(0);
            let draws = Just(()).prop_flat_map(|()| {
                starts.set(starts.get() + 1);
                Just(starts.get())
            });
            let samples = core::cell::RefCell::new(alloc::vec::Vec::new());
            prop_total(draws, |value| samples.borrow_mut().push(value));
            let values = samples.into_inner();
            assert_eq!(values.len(), 64);
            assert_eq!(starts.get(), 64);
            assert!(values.into_iter().eq(1..=64));
        }

        #[test]
        fn executes_check_across_generated_samples() {
            let count = Cell::new(0usize);
            prop_total(int_domain_strategy::<DomU8>(), |v| {
                assert!((1..=10).contains(v.as_inner()));
                count.set(count.get() + 1);
            });
            assert_eq!(count.get(), 64);
        }
    }

    mod text_field_strategy {
        use alloc::string::String;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::text_field_strategy;

        #[test]
        fn skips_infeasible_ascii_branch_when_only_multibyte_utf8_fits() {
            for (min_c, max_c, min_b, max_b) in
                [(1, Some(1), 1, Some(1)), (1, Some(1), 2, Some(2)), (1, Some(1), 2, None)]
            {
                let strategy = text_field_strategy::<String>(min_c, max_c, min_b, max_b);
                let mut runner = TestRunner::deterministic();
                for _ in 0..100 {
                    let s = strategy.new_tree(&mut runner).unwrap().current();
                    assert_eq!(s.chars().count(), 1);
                    assert!(s.len() >= min_b);
                    if let Some(hi) = max_b {
                        assert!(s.len() <= hi);
                    }
                }
            }

            let mut runner = TestRunner::deterministic();
            let unbounded = text_field_strategy::<String>(0, None, 0, None);
            assert!(unbounded.new_tree(&mut runner).is_ok());
            let byte_capped = text_field_strategy::<String>(0, None, 0, Some(4));
            assert!(byte_capped.new_tree(&mut runner).is_ok());
            assert!(
                text_field_strategy::<String>(2, Some(2), 1, Some(1))
                    .new_tree(&mut runner)
                    .is_err()
            );
        }
    }

    mod failures {
        use super::super::test_support::failures;
        use super::super::{FromTree, rejecting_strategy};
        use proptest::strategy::{Just, ValueTree};

        /// Steps down on every simplification and cannot step back.
        #[derive(Debug, Clone)]
        struct OneWayTree(u8);

        impl ValueTree for OneWayTree {
            type Value = u8;

            fn current(&self) -> u8 {
                self.0
            }

            fn simplify(&mut self) -> bool {
                self.0 -= 1;
                true
            }

            fn complicate(&mut self) -> bool {
                false
            }
        }

        #[test]
        fn measures_returned_value_of_run() {
            let strategy = FromTree(OneWayTree(5));

            // Three passes, and the tree stays there.
            let found = failures(0, &strategy, |&n| n, |&n| n == 3);

            assert_eq!(found, (alloc::vec![5, 4], 3));
        }

        #[test]
        #[should_panic(expected = "on an `Err` value: Abort(")]
        fn refuses_aborting_run() {
            failures(0, &rejecting_strategy::<u8>("no values"), |&n| n, |_| false);
        }

        #[test]
        #[should_panic(expected = "on an `Ok` value: ()")]
        fn refuses_passing_run() {
            failures(0, &Just(5_u8), |&n| n, |_| true);
        }
    }

    mod bounded_int_strategy {
        use alloc::vec::Vec;
        use core::num::NonZeroI8;

        use proptest::test_runner::{Config, TestRunner};

        use super::super::test_support::{failures, first_moved_start, lost_minima};
        use super::super::{bounded_i128_strategy, bounded_int_strategy};

        #[test]
        fn sampler_weights_nonzero_midpoints() {
            use super::super::test_support::{hits_midpoint, mirrored_weights};

            mirrored_weights();
            assert!(hits_midpoint(-1_000_000_000, 100_000_000));
            assert!(hits_midpoint(-100_000_001, 1_000_000_000));
            assert!(!hits_midpoint(-10, 10));
            assert!(hits_midpoint(-3, 1));
        }

        #[test]
        fn generates_values_in_bounds_including_full_i128_extremes() {
            use core::num::NonZeroU8;

            let cfg = || Config { cases: 32, failure_persistence: None, ..Config::default() };
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<u16>(10, 20), |v| {
                    assert!((10..=20).contains(&v));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<i128>(i128::MIN, i128::MIN), |v| {
                    assert_eq!(v, i128::MIN);
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<i128>(i128::MIN, i128::MAX), |_v| Ok(()))
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<i8>(-500, 500), |_v| Ok(()))
                .unwrap();
            let mut runner = TestRunner::new(cfg());
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &bounded_int_strategy::<u8>(256, 257),
                    &mut runner,
                )
                .is_err()
            );
            // Boundary pool probes near-zero (-1, 0, 1) and exact midpoint in wide intervals.
            let mut wide_runner = TestRunner::new_with_rng(
                Config { failure_persistence: None, ..Config::default() },
                proptest::test_runner::TestRng::from_seed(
                    proptest::test_runner::RngAlgorithm::ChaCha,
                    &[7; 32],
                ),
            );
            let asym_i64 = bounded_int_strategy::<i64>(-1_000_000_000, 100_000_000);
            let (mut saw_neg1, mut saw_zero, mut saw_pos1) = (false, false, false);
            for _ in 0..256 {
                let v = proptest::strategy::ValueTree::current(
                    &proptest::strategy::Strategy::new_tree(&asym_i64, &mut wide_runner).unwrap(),
                );
                saw_neg1 |= v == -1;
                saw_zero |= v == 0;
                saw_pos1 |= v == 1;
            }
            assert!(saw_neg1);
            assert!(saw_zero);
            assert!(saw_pos1);
            let wide_pos = bounded_int_strategy::<i64>(0, 1_000_000_000);
            let mut saw_mid = false;
            for _ in 0..256 {
                let v = proptest::strategy::ValueTree::current(
                    &proptest::strategy::Strategy::new_tree(&wide_pos, &mut wide_runner).unwrap(),
                );
                saw_mid |= v == 500_000_000;
            }
            assert!(saw_mid);

            // NonZero carriers: empty (0, 0), trimmed endpoints (0..=5, -5..=0),
            // straddling zero (-10..=10), positive-only, negative-only, and singleton.
            let mut nz_runner = TestRunner::new(cfg());
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &bounded_int_strategy::<NonZeroI8>(0, 0),
                    &mut nz_runner,
                )
                .is_err()
            );
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<NonZeroI8>(0, 5), |v| {
                    assert!((1..=5).contains(&v.get()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<NonZeroI8>(-5, 0), |v| {
                    assert!((-5..=-1).contains(&v.get()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<NonZeroI8>(-10, 10), |v| {
                    assert!((-10..=10).contains(&v.get()));
                    assert_ne!(v.get(), 0);
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<NonZeroU8>(1, 10), |v| {
                    assert!((1..=10).contains(&v.get()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_int_strategy::<NonZeroU8>(7, 7), |v| {
                    assert_eq!(v.get(), 7);
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn shrink_keeps_least_failure_seen() {
            let strategy = bounded_int_strategy::<u8>(0, 2);

            let lost = lost_minima(&strategy, |&value| usize::from(value), |value| value == 2);

            assert_eq!(lost, []);
        }

        #[test]
        fn shrink_across_zero_keeps_failure_seen_nearest_zero() {
            let strategy = bounded_int_strategy::<i8>(-3, 2);

            let lost = lost_minima(
                &strategy,
                |value| usize::from(value.unsigned_abs()),
                |distance| distance == 2,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn shrink_below_zero_keeps_failure_seen_nearest_zero() {
            let strategy = bounded_int_strategy::<i8>(-8, -5);
            let returned =
                super::super::test_support::returned_failures(&strategy, |&n| n, |_| false);
            assert_eq!(returned, [-5]);

            let lost = lost_minima(
                &strategy,
                |value| usize::from(value.unsigned_abs()),
                |distance| distance > 6,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn nonzero_shrink_keeps_failure_seen_nearest_zero() {
            let strategy = bounded_int_strategy::<NonZeroI8>(-3, 3);

            let lost = lost_minima(
                &strategy,
                |value| usize::from(value.get().unsigned_abs()),
                |distance| distance == 3,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn starts_keep_their_weights() {
            let weighted = proptest::prop_oneof![
                1 => proptest::sample::select(alloc::vec![-20, 30, 5, -19, 29, -1, 0, 1]),
                3 => -20_i128..=30,
            ];

            let moved = first_moved_start(&bounded_i128_strategy(-20, 30, true), &weighted);

            assert_eq!(moved, None);
        }

        #[test]
        fn nonzero_starts_include_the_interval_midpoint() {
            let weighted = proptest::prop_oneof![
                1 => proptest::sample::select(alloc::vec![-20, -19, -11, -1, 1, 15, 29, 30, 5]),
                3 => -20_i128..=-1,
                3 => 1_i128..=30,
            ];

            let moved = first_moved_start(&bounded_i128_strategy(-20, 30, false), &weighted);

            assert_eq!(moved, None);
        }

        #[test]
        fn nonzero_shrink_ends_on_its_own_side_of_zero() {
            let strategy = bounded_i128_strategy(-3, 3, false);

            let crossed: Vec<_> = (0..64)
                .map(|seed| failures(seed, &strategy, |&value| value, |_| false))
                .filter(|(tried, returned)| tried[0].signum() != *returned)
                .collect();

            assert_eq!(crossed, []);
        }
    }

    mod bounded_str_strategy {
        use alloc::collections::BTreeSet;
        use alloc::string::String;
        use alloc::vec::Vec;

        use proptest::arbitrary::any;
        use proptest::strategy::{Just, Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::test_support::{first_moved_start, lost_minima, returned_failures};
        use super::super::{bounded_str_strategy, len_window, start_choices, tail_choices};

        #[test]
        fn sampler_skips_stale_suffix_choices() {
            use super::super::test_support::word_steps;

            for seed in 0..=15 {
                assert_eq!(word_steps(seed), ["aé", "aéé", ".a", "aaa"]);
            }
        }

        fn drawn_lens(strategy: &impl Strategy<Value = usize>) -> BTreeSet<usize> {
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                rng_seed: RngSeed::Fixed(93),
                failure_persistence: None,
                ..Config::default()
            });
            (0..512).map(|_| strategy.new_tree(&mut runner).unwrap().current()).collect()
        }

        #[test]
        fn reaches_maximum_past_exact_upper_edge() {
            let lens = bounded_str_strategy(192, Some(257), 192, Some(257)).prop_map(|s| s.len());

            let longest = drawn_lens(&lens).last().copied();

            assert_eq!(longest, Some(257));
        }

        #[test]
        fn window_extends_past_greatest_tail_length() {
            let window = len_window(65_536, 65_537);

            assert_eq!(window, (65_537, 65_537));
        }

        #[test]
        fn tail_reach_doubles_until_greatest_length() {
            let reaches = tail_choices(65, 80);

            assert_eq!(reaches, [66..=66, 66..=67, 66..=69, 66..=73, 66..=80]);
        }

        #[test]
        fn eight_of_nine_starts_are_window() {
            let choices = start_choices(&Just(1).boxed(), 65, 66);
            let mut runner = TestRunner::new(Config::default());

            let starts: Vec<usize> = choices
                .iter()
                .map(|starts| starts.new_tree(&mut runner).unwrap().current())
                .collect();

            assert_eq!(starts, [1, 1, 1, 1, 1, 1, 1, 1, 66]);
        }

        #[test]
        fn shrink_keeps_shortest_failure_seen() {
            let strategy = bounded_str_strategy(1, Some(4), 1, Some(4));

            let lost = lost_minima(&strategy, String::len, |len| len == 4);

            assert_eq!(lost, []);
        }

        #[test]
        fn rejects_draws_of_the_greatest_length() {
            let mut runner = TestRunner::deterministic();
            for (chars, bytes) in [
                ((usize::MAX, Some(usize::MAX)), 0),
                ((usize::MAX - 1, Some(usize::MAX - 1)), 0),
                ((usize::MAX - 1, Some(usize::MAX)), 0),
                ((0, None), usize::MAX),
                ((0, None), usize::MAX - 1),
            ] {
                let strategy = bounded_str_strategy(chars.0, chars.1, bytes, None);

                let reason = strategy.new_tree(&mut runner).err().unwrap();

                assert_eq!(reason.message(), "string length too great to draw");
            }
        }

        #[test]
        fn generates_ascii_strings_within_char_and_byte_bounds() {
            let cfg = || Config { cases: 16, failure_persistence: None, ..Config::default() };
            TestRunner::new(cfg())
                .run(&bounded_str_strategy(2, Some(5), 1, Some(4)), |s| {
                    assert!((2..=4).contains(&s.len()));
                    assert!(s.bytes().all(|b| b.is_ascii_lowercase()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_str_strategy(1, None, 1, None), |s| {
                    assert_ne!(s, "");
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_str_strategy(1, Some(128), 1, Some(128)), |s| {
                    assert!((1..=128).contains(&s.len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&bounded_str_strategy(1, Some(4096), 1, Some(4096)), |s| {
                    assert!((1..=4096).contains(&s.len()));
                    Ok(())
                })
                .unwrap();
            let mut runner = TestRunner::new(cfg());
            let mut empty_tree = proptest::strategy::Strategy::new_tree(
                &bounded_str_strategy(0, Some(0), 0, Some(0)),
                &mut runner,
            )
            .unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&empty_tree), "");
            assert!(!proptest::strategy::ValueTree::simplify(&mut empty_tree));
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &bounded_str_strategy(2, Some(2), 1, Some(1)),
                    &mut runner,
                )
                .is_err()
            );
            // S15-12 (L135): fixed-length ASCII string shrinks monotonically without regrowth.
            let fixed = bounded_str_strategy(1, Some(1), 0, None);
            let mut saw_descent = false;
            for seed in 0_u8..32_u8 {
                let mut r = TestRunner::new_with_rng(
                    Config { cases: 1, failure_persistence: None, ..Config::default() },
                    proptest::test_runner::TestRng::from_seed(
                        proptest::test_runner::RngAlgorithm::ChaCha,
                        &[seed; 32],
                    ),
                );
                let mut tree = proptest::strategy::Strategy::new_tree(&fixed, &mut r).unwrap();
                let mut trace = alloc::vec![tree.current()];
                while tree.simplify() {
                    trace.push(tree.current());
                }
                for value in &trace {
                    assert!(matches!(value.as_bytes(), [b'a'..=b'z']));
                }
                assert_eq!(trace.last().unwrap(), "a");
                assert!(trace.windows(2).all(|w| w[0] > w[1]));
                assert!(trace.len() <= 6);
                saw_descent |= trace.len() > 1;
            }
            assert!(saw_descent);
        }

        #[test]
        fn shrink_reaches_shortest_failing_length_within_default_budget() {
            let strategy = bounded_str_strategy(0, Some(256), 0, None);

            let returned = returned_failures(&strategy, String::len, |&len| len < 250);

            assert_eq!(returned, [250]);
        }

        #[test]
        fn shrink_keeps_only_failing_letter() {
            let strategy = bounded_str_strategy(0, Some(64), 0, None);

            let returned =
                returned_failures(&strategy, String::clone, |word| word.bytes().all(|b| b < b'm'));

            assert_eq!(returned, ["m"]);
        }

        #[test]
        fn starts_and_later_draws_keep_their_weights() {
            let strategy = (bounded_str_strategy(0, Some(40), 0, None), any::<u64>());
            let weighted = proptest::prop_oneof![
                2 => proptest::sample::select(alloc::vec![0, 40, 20]),
                6 => 0_usize..=40,
            ]
            .prop_flat_map(|len| {
                let letters: Vec<char> = ('a'..='z').collect();
                proptest::collection::vec(proptest::sample::select(letters), len..=len)
            })
            .prop_map(|letters| letters.into_iter().collect::<String>());

            let moved = first_moved_start(&strategy, &(weighted, any::<u64>()));

            assert_eq!(moved, None);
        }
    }

    mod duration_domain_strategy {
        use alloc::collections::BTreeSet;
        use core::time::Duration;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::duration_domain_strategy;
        use super::super::test_support::{
            DurDom, PredSchema, SubsecDurDom, TestDom, first_moved_start, lost_minima,
            returned_failures,
        };
        use crate::kernel::DomainType;
        use crate::primitive::DurationInRange;

        #[test]
        fn generates_admissible_durations_within_nanos_range() {
            let mut runner = TestRunner::new(Config {
                cases: 32,
                rng_algorithm: RngAlgorithm::ChaCha,
                // This seed reaches all five boundary targets in both domains.
                rng_seed: RngSeed::Fixed(13),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let durations = (
                duration_domain_strategy::<DurDom>(1_000_000, 5_000_000_000),
                duration_domain_strategy::<SubsecDurDom>(1_000_000, 999_999_999),
            );
            let (wide, subsecond): (BTreeSet<_>, BTreeSet<_>) = (0..runner.config().cases)
                .map(|_| {
                    let (a, b) = durations.new_tree(&mut runner).unwrap().current();
                    (a.as_inner().as_nanos(), b.as_inner().as_nanos())
                })
                .unzip();
            for (draws, hi, mid) in
                [(wide, 5_000_000_000, 2_500_500_000), (subsecond, 999_999_999, 500_499_999)]
            {
                assert_eq!(draws.first(), Some(&1_000_000));
                assert_eq!(draws.last(), Some(&hi));
                for target in [1_000_001, mid, hi - 1] {
                    assert!(draws.contains(&target), "missing {target} ns");
                }
            }
            let beyond = crate::primitive::DURATION_MAX_NANOS + 1;
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &duration_domain_strategy::<DurDom>(beyond, beyond),
                    &mut runner,
                )
                .is_err()
            );
        }

        type NanosDom = TestDom<Duration, DurationInRange<0, 100>, PredSchema>;

        #[test]
        fn shrink_keeps_shortest_failure_seen() {
            let strategy = duration_domain_strategy::<NanosDom>(0, 2);

            let lost = lost_minima(
                &strategy,
                |value| usize::try_from(value.as_inner().as_nanos()).unwrap(),
                |nanos| nanos == 2,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn shrink_stays_in_range() {
            let strategy = duration_domain_strategy::<NanosDom>(5, 8);
            let nanos = |value: &NanosDom| value.as_inner().as_nanos();

            let returned = returned_failures(&strategy, nanos, |_| false);

            assert_eq!(returned, [5]);
        }

        #[test]
        fn starts_keep_their_weights() {
            let nanos =
                duration_domain_strategy::<NanosDom>(1, 90).prop_map(|d| d.as_inner().as_nanos());
            let weighted = proptest::prop_oneof![
                2 => proptest::sample::select(alloc::vec![1, 90, 45, 2, 89]),
                3 => 1_u128..=90,
                3 => 1_u128..=90,
            ];

            let moved = first_moved_start(&nanos, &weighted);

            assert_eq!(moved, None);
        }
    }

    mod f32 {
        pub mod float_sample {
            pub mod finite_strategy {
                use alloc::collections::BTreeSet;

                use proptest::strategy::{Strategy, ValueTree};
                use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

                use super::super::super::super::FloatSample;

                #[test]
                fn generates_finite_f32_samples() {
                    let mut runner = TestRunner::new(Config {
                        // Covers every non-negative-zero edge and both normal/subnormal signs.
                        cases: 512,
                        rng_algorithm: RngAlgorithm::ChaCha,
                        rng_seed: RngSeed::Fixed(36),
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    let strategy = f32::finite_strategy();
                    let mut bits = BTreeSet::new();
                    for _ in 0..runner.config().cases {
                        let value = strategy.new_tree(&mut runner).unwrap().current();
                        assert!(value.is_finite());
                        bits.insert(value.to_bits());
                    }
                    // Exclude positive zero and non-zero edges from the broad sample check,
                    // and assert negative zero is never generated.
                    assert!(!bits.contains(&(-0.0_f32).to_bits()));
                    assert!(bits.remove(&0.0_f32.to_bits()), "missing 0.0");
                    for magnitude in [1.0_f32, f32::MIN_POSITIVE, f32::MAX] {
                        for edge in [magnitude, -magnitude] {
                            assert!(bits.remove(&edge.to_bits()), "missing {edge:?}");
                        }
                    }
                    for negative in [false, true] {
                        let mut signed = bits
                            .iter()
                            .copied()
                            .map(f32::from_bits)
                            .filter(|value| value.is_sign_negative() == negative);
                        assert!(
                            signed.clone().any(f32::is_normal),
                            "missing normal, negative={negative}"
                        );
                        assert!(
                            signed.any(f32::is_subnormal),
                            "missing subnormal, negative={negative}"
                        );
                    }
                }

                #[test]
                fn negative_starts_shrink_to_positive_zero() {
                    let strategy = f32::finite_strategy();
                    let mut saw_negative = false;
                    for seed in 0..64 {
                        let (tried, end) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |x| *x,
                            |_| false,
                        );
                        let negative = tried[0].is_sign_negative();
                        saw_negative |= tried[0] < 0.0;
                        assert!(tried.iter().all(|x| x.to_bits() != (-0.0_f32).to_bits()));
                        assert!(
                            tried.iter().all(|x| *x == 0.0 || x.is_sign_negative() == negative)
                        );
                        assert_eq!(end.to_bits(), 0.0_f32.to_bits());
                    }
                    assert!(saw_negative);
                }

                #[test]
                fn shrink_finds_least_failing_magnitude() {
                    let limit = 1000.0_f32.to_bits();
                    let strategy = f32::finite_strategy();

                    let returned = super::super::super::super::test_support::returned_failures(
                        &strategy,
                        |x: &f32| x.abs().to_bits(),
                        |&bits| bits < limit,
                    );

                    assert_eq!(returned, [limit]);
                }

                #[test]
                fn shrink_keeps_failure_seen_nearest_zero() {
                    let strategy = f32::finite_strategy();

                    // Zero and the greatest magnitude fail; the rest pass.
                    let lost = super::super::super::super::test_support::lost_minima(
                        &strategy,
                        |x| usize::from(x.abs() > 0.0) + usize::from(x.abs() >= f32::MAX),
                        |class| class == 1,
                    );

                    assert_eq!(lost, []);
                }

                #[test]
                fn starts_keep_their_weights() {
                    use proptest::num::f32::{NEGATIVE, NORMAL, POSITIVE, SUBNORMAL, ZERO};

                    let weighted = proptest::prop_oneof![
                        2 => proptest::sample::select(alloc::vec![
                            0.0,
                            1.0,
                            -1.0,
                            f32::MIN_POSITIVE,
                            -f32::MIN_POSITIVE,
                            f32::MIN,
                            f32::MAX,
                        ]),
                        6 => POSITIVE | NEGATIVE | NORMAL | SUBNORMAL | ZERO,
                    ]
                    .prop_map(|v: f32| if v == 0.0 { 0.0_f32 } else { v });

                    let moved = super::super::super::super::test_support::first_moved_start(
                        &f32::finite_strategy().prop_map(f32::to_bits),
                        &weighted.prop_map(f32::to_bits),
                    );

                    assert_eq!(moved, None);
                }
            }

            pub mod range_strategy {
                use proptest::test_runner::{Config, TestRunner};

                use super::super::super::super::FloatSample;

                #[test]
                fn singleton_zero_emits_only_positive_zero() {
                    let strategy = f32::range_strategy(-0.0, 0.0);
                    let mut starts = alloc::vec::Vec::new();
                    for seed in 0..32 {
                        let (tried, returned) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |x| x.to_bits(),
                            |_| false,
                        );
                        assert_eq!(returned, tried[0]);
                        starts.push(tried[0]);
                    }
                    starts.sort_unstable();
                    starts.dedup();
                    assert_eq!(starts, [0]);
                }

                #[test]
                fn shrink_ends_at_zero_when_range_holds_zero() {
                    let least = super::super::super::super::test_support::least_magnitudes::<f32>(
                        -2.0, 3.0,
                    );

                    assert_eq!(least, [0]);
                }

                #[test]
                fn generates_ranged_f32_samples() {
                    let cfg =
                        || Config { cases: 32, failure_persistence: None, ..Config::default() };
                    TestRunner::new(cfg())
                        .run(&f32::range_strategy(0.0, 1.0), |v| {
                            assert!(v.is_finite());
                            assert!((0.0..=1.0).contains(&v));
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f32::range_strategy(1.5, 1.5), |v| {
                            assert_eq!(v.to_bits(), 1.5_f32.to_bits());
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f32::range_strategy(0.0, 0.0), |v| {
                            assert!(v.to_bits().trailing_zeros() >= 31);
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f32::range_strategy(-0.0, -0.0), |v| {
                            assert!(v.to_bits().trailing_zeros() >= 31);
                            Ok(())
                        })
                        .unwrap();
                    let mut runner = TestRunner::new(cfg());
                    assert!(
                        proptest::strategy::Strategy::new_tree(
                            &f32::range_strategy(1.000_000_01, 1.000_000_02),
                            &mut runner,
                        )
                        .is_err()
                    );
                }

                #[test]
                fn shrink_finds_least_failing_magnitude() {
                    let limit = 0.3_f32.to_bits();
                    let strategy = f32::range_strategy(0.0, 1.0);

                    let returned = super::super::super::super::test_support::returned_failures(
                        &strategy,
                        |x: &f32| x.abs().to_bits(),
                        |&bits| bits < limit,
                    );

                    assert_eq!(returned, [limit]);
                }

                #[test]
                fn shrink_keeps_failure_seen_nearest_zero() {
                    let strategy = f32::range_strategy(0.0, 1.0);

                    // Only one passes.
                    let lost = super::super::super::super::test_support::lost_minima(
                        &strategy,
                        |&x| usize::from(x > 0.0) + usize::from(x >= 1.0),
                        |class| class == 2,
                    );

                    assert_eq!(lost, []);
                }

                #[test]
                fn shrink_below_zero_keeps_failure_seen_nearest_zero() {
                    let strategy = f32::range_strategy(-3.0, -2.0);
                    for seed in 0..64 {
                        let (tried, returned) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |&x| x,
                            |_| false,
                        );
                        assert!(tried.iter().all(|x| (-3.0..=-2.0).contains(x)));
                        assert_eq!(returned.to_bits(), (-2.0_f32).to_bits());
                    }
                }

                #[test]
                fn shrink_stays_in_range() {
                    let strategy = f32::range_strategy(2.0, 3.0);

                    let returned = super::super::super::super::test_support::returned_failures(
                        &strategy,
                        |x: &f32| x.to_bits(),
                        |_| false,
                    );

                    assert_eq!(returned, [2.0_f32.to_bits()]);
                }

                #[test]
                fn starts_keep_their_weights() {
                    use proptest::strategy::Strategy;

                    let weighted = proptest::prop_oneof![
                        2 => proptest::sample::select(alloc::vec![2.0, 3.0, 2.5]),
                        6 => 2.0_f32..=3.0,
                    ];

                    let moved = super::super::super::super::test_support::first_moved_start(
                        &f32::range_strategy(2.0, 3.0).prop_map(f32::to_bits),
                        &weighted.prop_map(f32::to_bits),
                    );

                    assert_eq!(moved, None);
                }
            }
        }

        pub mod refined_sample {
            pub mod refined_strategy {
                use proptest::test_runner::{Config, TestRunner};

                use super::super::super::super::RefinedSample;
                use crate::boundary::float::{Finite, FloatInRange};

                #[test]
                fn generates_admissible_refined_f32_with_zero_rejections() {
                    let cfg = || Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    TestRunner::new(cfg())
                        .run(&f32::refined_strategy::<Finite>(), |v| {
                            assert!(v.as_inner().is_finite());
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f32::refined_strategy::<FloatInRange<0, 1, 1, 10>>(), |v| {
                            assert!(v.as_inner().is_finite());
                            assert!((0.0_f64..=0.1_f64).contains(&f64::from(*v.as_inner())));
                            Ok(())
                        })
                        .unwrap();
                    let mut zero_runner = TestRunner::new(cfg());
                    let disjoint_err = proptest::strategy::Strategy::new_tree(
                        &f32::refined_strategy::<
                            crate::composition::And<
                                FloatInRange<0, 1, 1, 10>,
                                FloatInRange<1, 2, 1, 1>,
                            >,
                        >(),
                        &mut zero_runner,
                    )
                    .err()
                    .unwrap();
                    assert_eq!(disjoint_err.message(), "empty finite f32 interval");
                    // Touching 0.1 is empty in f32 because 0.1 is not f32-representable.
                    let tenth_err = proptest::strategy::Strategy::new_tree(
                        &f32::refined_strategy::<
                            crate::composition::And<
                                FloatInRange<0, 1, 1, 10>,
                                FloatInRange<1, 10, 1, 1>,
                            >,
                        >(),
                        &mut zero_runner,
                    )
                    .err()
                    .unwrap();
                    assert_eq!(tenth_err.message(), "empty finite f32 interval");
                }
            }
        }
    }

    mod f64 {
        pub mod float_sample {
            pub mod finite_strategy {
                use alloc::collections::BTreeSet;

                use proptest::strategy::{Strategy, ValueTree};
                use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

                use super::super::super::super::FloatSample;

                #[test]
                fn generates_finite_f64_samples() {
                    let mut runner = TestRunner::new(Config {
                        // Covers every non-negative-zero edge and both normal/subnormal signs.
                        cases: 512,
                        rng_algorithm: RngAlgorithm::ChaCha,
                        rng_seed: RngSeed::Fixed(280),
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    let strategy = f64::finite_strategy();
                    let mut bits = BTreeSet::new();
                    for _ in 0..runner.config().cases {
                        let value = strategy.new_tree(&mut runner).unwrap().current();
                        assert!(value.is_finite());
                        bits.insert(value.to_bits());
                    }
                    // Exclude positive zero and non-zero edges from the broad sample check,
                    // and assert negative zero is never generated.
                    assert!(!bits.contains(&(-0.0_f64).to_bits()));
                    assert!(bits.remove(&0.0_f64.to_bits()), "missing 0.0");
                    for magnitude in [1.0_f64, f64::MIN_POSITIVE, f64::MAX] {
                        for edge in [magnitude, -magnitude] {
                            assert!(bits.remove(&edge.to_bits()), "missing {edge:?}");
                        }
                    }
                    for negative in [false, true] {
                        let mut signed = bits
                            .iter()
                            .copied()
                            .map(f64::from_bits)
                            .filter(|value| value.is_sign_negative() == negative);
                        assert!(
                            signed.clone().any(f64::is_normal),
                            "missing normal, negative={negative}"
                        );
                        assert!(
                            signed.any(f64::is_subnormal),
                            "missing subnormal, negative={negative}"
                        );
                    }
                }

                #[test]
                fn negative_starts_shrink_to_positive_zero() {
                    let strategy = f64::finite_strategy();
                    let mut saw_negative = false;
                    for seed in 0..64 {
                        let (tried, end) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |x| *x,
                            |_| false,
                        );
                        let negative = tried[0].is_sign_negative();
                        saw_negative |= tried[0] < 0.0;
                        assert!(tried.iter().all(|x| x.to_bits() != (-0.0_f64).to_bits()));
                        assert!(
                            tried.iter().all(|x| *x == 0.0 || x.is_sign_negative() == negative)
                        );
                        assert_eq!(end.to_bits(), 0.0_f64.to_bits());
                    }
                    assert!(saw_negative);
                }

                #[test]
                fn shrink_finds_least_failing_magnitude() {
                    let limit = 1000.0_f64.to_bits();
                    let strategy = f64::finite_strategy();

                    let returned = super::super::super::super::test_support::returned_failures(
                        &strategy,
                        |x: &f64| x.abs().to_bits(),
                        |&bits| bits < limit,
                    );

                    assert_eq!(returned, [limit]);
                }

                #[test]
                fn shrink_keeps_failure_seen_nearest_zero() {
                    let strategy = f64::finite_strategy();

                    // Zero and the greatest magnitude fail; the rest pass.
                    let lost = super::super::super::super::test_support::lost_minima(
                        &strategy,
                        |x| usize::from(x.abs() > 0.0) + usize::from(x.abs() >= f64::MAX),
                        |class| class == 1,
                    );

                    assert_eq!(lost, []);
                }

                #[test]
                fn starts_keep_their_weights() {
                    use proptest::num::f64::{NEGATIVE, NORMAL, POSITIVE, SUBNORMAL, ZERO};

                    let weighted = proptest::prop_oneof![
                        2 => proptest::sample::select(alloc::vec![
                            0.0,
                            1.0,
                            -1.0,
                            f64::MIN_POSITIVE,
                            -f64::MIN_POSITIVE,
                            f64::MIN,
                            f64::MAX,
                        ]),
                        6 => POSITIVE | NEGATIVE | NORMAL | SUBNORMAL | ZERO,
                    ]
                    .prop_map(|v: f64| if v == 0.0 { 0.0_f64 } else { v });

                    let moved = super::super::super::super::test_support::first_moved_start(
                        &f64::finite_strategy().prop_map(f64::to_bits),
                        &weighted.prop_map(f64::to_bits),
                    );

                    assert_eq!(moved, None);
                }
            }

            pub mod range_strategy {
                use proptest::strategy::{Strategy, ValueTree};
                use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

                use super::super::super::super::FloatSample;

                #[test]
                fn singleton_zero_emits_only_positive_zero() {
                    let strategy = f64::range_strategy(-0.0, 0.0);
                    let mut starts = alloc::vec::Vec::new();
                    for seed in 0..32 {
                        let (tried, returned) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |x| x.to_bits(),
                            |_| false,
                        );
                        assert_eq!(returned, tried[0]);
                        starts.push(tried[0]);
                    }
                    starts.sort_unstable();
                    starts.dedup();
                    assert_eq!(starts, [0]);
                }

                #[test]
                fn shrink_ends_at_zero_when_range_holds_zero() {
                    let least = super::super::super::super::test_support::least_magnitudes::<f64>(
                        -2.0, 3.0,
                    );

                    assert_eq!(least, [0]);
                }

                #[test]
                fn never_emits_negative_zero_between_smallest_normal_magnitudes() {
                    let strategy = f64::range_strategy(-f64::MIN_POSITIVE, f64::MIN_POSITIVE);
                    let mut runner = TestRunner::new_with_rng(
                        Config {
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        },
                        TestRng::from_seed(RngAlgorithm::ChaCha, &[42; 32]),
                    );
                    for _ in 0..256 {
                        let value = strategy.new_tree(&mut runner).unwrap().current();
                        assert_ne!(value.to_bits(), (-0.0_f64).to_bits());
                    }
                }

                #[test]
                fn generates_ranged_f64_samples() {
                    let cfg =
                        || Config { cases: 32, failure_persistence: None, ..Config::default() };
                    TestRunner::new(cfg())
                        .run(&f64::range_strategy(0.5, 2.5), |v| {
                            assert!(v.is_finite());
                            assert!((0.5..=2.5).contains(&v));
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f64::range_strategy(2.5, 2.5), |v| {
                            assert_eq!(v.to_bits(), 2.5_f64.to_bits());
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f64::range_strategy(0.0, 0.0), |v| {
                            assert!(v.to_bits().trailing_zeros() >= 63);
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f64::range_strategy(-0.0, -0.0), |v| {
                            assert!(v.to_bits().trailing_zeros() >= 63);
                            Ok(())
                        })
                        .unwrap();
                    let mut runner = TestRunner::new(cfg());
                    for (lo, hi) in [
                        (f64::NAN, 1.0),
                        (1.0, f64::NAN),
                        (2.0, 1.0),
                        (f64::NEG_INFINITY, f64::NEG_INFINITY),
                    ] {
                        assert!(
                            proptest::strategy::Strategy::new_tree(
                                &f64::range_strategy(lo, hi),
                                &mut runner,
                            )
                            .is_err()
                        );
                    }
                }

                #[test]
                fn shrink_finds_least_failing_magnitude() {
                    let limit = 0.3_f64.to_bits();
                    let strategy = f64::range_strategy(0.0, 1.0);

                    let returned = super::super::super::super::test_support::returned_failures(
                        &strategy,
                        |x: &f64| x.abs().to_bits(),
                        |&bits| bits < limit,
                    );

                    assert_eq!(returned, [limit]);
                }

                #[test]
                fn shrink_keeps_failure_seen_nearest_zero() {
                    let strategy = f64::range_strategy(0.0, 1.0);

                    // Only one passes.
                    let lost = super::super::super::super::test_support::lost_minima(
                        &strategy,
                        |&x| usize::from(x > 0.0) + usize::from(x >= 1.0),
                        |class| class == 2,
                    );

                    assert_eq!(lost, []);
                }

                #[test]
                fn shrink_below_zero_keeps_failure_seen_nearest_zero() {
                    let strategy = f64::range_strategy(-3.0, -2.0);
                    for seed in 0..64 {
                        let (tried, returned) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |&x| x,
                            |_| false,
                        );
                        assert!(tried.iter().all(|x| (-3.0..=-2.0).contains(x)));
                        assert_eq!(returned.to_bits(), (-2.0_f64).to_bits());
                    }
                }

                #[test]
                fn shrink_stays_in_range() {
                    let strategy = f64::range_strategy(2.0, 3.0);

                    let returned = super::super::super::super::test_support::returned_failures(
                        &strategy,
                        |x: &f64| x.to_bits(),
                        |_| false,
                    );

                    assert_eq!(returned, [2.0_f64.to_bits()]);
                }

                #[test]
                fn starts_keep_their_weights() {
                    let weighted = proptest::prop_oneof![
                        2 => proptest::sample::select(alloc::vec![2.0, 3.0, 2.5]),
                        6 => 2.0_f64..=3.0,
                    ];

                    let moved = super::super::super::super::test_support::first_moved_start(
                        &f64::range_strategy(2.0, 3.0).prop_map(f64::to_bits),
                        &weighted.prop_map(f64::to_bits),
                    );

                    assert_eq!(moved, None);
                }
            }
        }

        pub mod refined_sample {
            pub mod refined_strategy {
                use proptest::test_runner::{Config, TestRunner};

                use super::super::super::super::RefinedSample;
                use crate::boundary::float::{Finite, FloatInRange};

                #[test]
                fn generates_admissible_refined_f64_with_zero_rejections() {
                    let cfg = || Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    TestRunner::new(cfg())
                        .run(&f64::refined_strategy::<Finite>(), |v| {
                            assert!(v.as_inner().is_finite());
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&f64::refined_strategy::<FloatInRange<-3, 2, 9, 4>>(), |v| {
                            assert!(v.as_inner().is_finite());
                            assert!((-1.5_f64..=2.25_f64).contains(v.as_inner()));
                            Ok(())
                        })
                        .unwrap();
                    let mut zero_runner = TestRunner::new(cfg());
                    let disjoint_err = proptest::strategy::Strategy::new_tree(
                        &f64::refined_strategy::<
                            crate::composition::And<
                                FloatInRange<0, 1, 1, 10>,
                                FloatInRange<1, 2, 1, 1>,
                            >,
                        >(),
                        &mut zero_runner,
                    )
                    .err()
                    .unwrap();
                    assert_eq!(disjoint_err.message(), "empty finite f64 interval");
                    // Touching 0.1 IS inhabited in f64 (0.1_f64).
                    TestRunner::new(cfg())
                        .run(
                            &f64::refined_strategy::<
                                crate::composition::And<
                                    FloatInRange<0, 1, 1, 10>,
                                    FloatInRange<1, 10, 1, 1>,
                                >,
                            >(),
                            |v| {
                                assert_eq!(v.as_inner().to_bits(), 0.1_f64.to_bits());
                                Ok(())
                            },
                        )
                        .unwrap();
                }
            }
        }
    }

    mod float_finite_strategy {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::test_support::{FloatFiniteF32Dom, FloatFiniteF64Dom};
        use super::super::{FloatSample, float_finite_strategy};
        use crate::kernel::DomainType;

        #[test]
        fn generates_finite_f32_and_f64_domains() {
            let mut raw_runner = TestRunner::new(Config {
                cases: 16,
                rng_algorithm: RngAlgorithm::ChaCha,
                // Both signs of zero, normal and subnormal values occur at each width.
                rng_seed: RngSeed::Fixed(205),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            // Finite domains accept every raw draw, so wrapping must preserve its bits.
            let mut domain_runner = raw_runner.clone();
            let raw = (f32::finite_strategy(), f64::finite_strategy());
            let domains = (
                float_finite_strategy::<FloatFiniteF32Dom>(),
                float_finite_strategy::<FloatFiniteF64Dom>(),
            );
            for _ in 0..raw_runner.config().cases {
                let (x, y) = raw.new_tree(&mut raw_runner).unwrap().current();
                let (left, right) = domains.new_tree(&mut domain_runner).unwrap().current();
                assert!(left.as_inner().is_finite());
                assert!(right.as_inner().is_finite());
                assert_eq!(left.as_inner().to_bits(), x.to_bits());
                assert_eq!(right.as_inner().to_bits(), y.to_bits());
            }
        }
    }

    mod float_range_strategy {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::float_range_strategy;
        use super::super::test_support::{FloatRangeF32Dom, FloatRangeF64Dom};
        use crate::kernel::DomainType;

        #[test]
        fn generates_ranged_f32_and_f64_domains() {
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Reaches both endpoints of every interval and positive zero.
                rng_seed: RngSeed::Fixed(375),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let domains = (
                float_range_strategy::<FloatRangeF32Dom>(0, 1, 1, 1),
                float_range_strategy::<FloatRangeF64Dom>(1, 4, 3, 4),
                float_range_strategy::<FloatRangeF32Dom>(0, 1, 0, 1),
                float_range_strategy::<FloatRangeF32Dom>(3, 5, 2, 3),
            );
            let samples = core::array::from_fn::<_, 64, _>(|_| {
                let sample = domains.new_tree(&mut runner).unwrap().current();
                let (unit, middle, zero, ratio) = &sample;
                assert!((0.0..=1.0).contains(unit.as_inner()));
                assert!((0.25..=0.75).contains(middle.as_inner()));
                assert!((0.0..=0.0).contains(zero.as_inner()));
                let x = f64::from(*ratio.as_inner());
                assert!(x * 5.0 >= 3.0);
                assert!(x * 3.0 <= 2.0);
                sample
            });
            for edge in [0.0_f32, f32::from_bits(1), 0.5, 1.0] {
                assert!(
                    samples.iter().any(|(unit, ..)| unit.as_inner().to_bits() == edge.to_bits())
                );
            }
            for edge in [0.25_f64, 0.5, 0.75] {
                assert!(
                    samples
                        .iter()
                        .any(|(_, middle, ..)| middle.as_inner().to_bits() == edge.to_bits())
                );
            }
            assert!(
                samples
                    .iter()
                    .all(|(_, _, zero, _)| zero.as_inner().to_bits() == 0.0_f32.to_bits())
            );
            // Nearest representable endpoints inside [3/5, 2/3].
            let lo = f32::from_bits(0x3f19_999a);
            let hi = f32::from_bits(0x3f2a_aaaa);
            for edge in [lo, lo.midpoint(hi), hi] {
                assert!(
                    samples.iter().any(|(.., ratio)| ratio.as_inner().to_bits() == edge.to_bits())
                );
            }

            let n = 1_i64 << 53;
            let zero = "zero denominator in rational float interval";
            let inverted = "inverted rational float interval";
            for (a, b, c, d, reason) in [
                (1, 0, 1, 1, zero),
                (1, 1, 1, 0, zero),
                (n + 1, 1, n, 1, inverted),
                (-n, 1, -n - 1, 1, inverted),
                (100_000_000_000_000_001, 200_000_000_000_000_000, 1, 2, inverted),
            ] {
                let err = float_range_strategy::<FloatRangeF32Dom>(a, b, c, d)
                    .new_tree(&mut runner)
                    .err()
                    .unwrap();
                assert_eq!(err.message(), reason);
                let err = float_range_strategy::<FloatRangeF64Dom>(a, b, c, d)
                    .new_tree(&mut runner)
                    .err()
                    .unwrap();
                assert_eq!(err.message(), reason);
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_domain_strategy {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};
        use rust_decimal::Decimal;

        use super::super::decimal_domain_strategy;
        use super::super::test_support::{
            DecDom, OpaqueSchema, TestDom, first_moved_start, lost_minima,
        };
        use crate::boundary::decimal::DecimalMaxScale;
        use crate::kernel::DomainType;

        type AnyDecDom = TestDom<Decimal, DecimalMaxScale<28>, OpaqueSchema>;

        #[test]
        fn generates_admissible_decimals_within_range_and_scale() {
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Covers the numeric and scale endpoints of each grid in 256 draws.
                rng_seed: RngSeed::Fixed(24),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let grids = (
                decimal_domain_strategy::<DecDom>(1, 2, 10_000, 2, 2),
                decimal_domain_strategy::<AnyDecDom>(1, 3, 999, 3, 2),
                decimal_domain_strategy::<AnyDecDom>(-999, 3, -1, 3, 2),
                decimal_domain_strategy::<AnyDecDom>(10, 0, 20, 0, 28),
                decimal_domain_strategy::<AnyDecDom>(-20, 0, -10, 0, 28),
                decimal_domain_strategy::<AnyDecDom>(0, 40, 0, 40, 28),
                decimal_domain_strategy::<AnyDecDom>(2_000_000, 0, 3_000_000, 0, 0),
            );
            let samples = core::array::from_fn::<_, 256, _>(|_| {
                let (amount, pos, neg, wide_pos, wide_neg, zero, whole) =
                    grids.new_tree(&mut runner).unwrap().current();
                assert!(zero.as_inner().is_zero());
                let values = [
                    amount.into_inner(),
                    pos.into_inner(),
                    neg.into_inner(),
                    wide_pos.into_inner(),
                    wide_neg.into_inner(),
                    whole.into_inner(),
                ];
                (values, zero.into_inner())
            });

            let cent = Decimal::new(1, 2);
            let cents = Decimal::new(99, 2);
            for (column, (lo, hi, first_scale, last_scale)) in [
                (cent, Decimal::from(100), 0, 2),
                // Rounding inward to the hundredths grid excludes both thousandths bounds.
                (cent, cents, 1, 2),
                (-cents, -cent, 1, 2),
                // At scale 28 even 10 exceeds the 96-bit mantissa.
                (Decimal::from(10), Decimal::from(20), 0, 27),
                (Decimal::from(-20), Decimal::from(-10), 0, 27),
                (Decimal::from(2_000_000), Decimal::from(3_000_000), 0, 0),
            ]
            .into_iter()
            .enumerate()
            {
                let values = samples.iter().map(|(row, _)| row[column]);
                let norm_scales = values.clone().map(|value| value.normalize().scale());
                assert_eq!(values.clone().min(), Some(lo));
                assert_eq!(values.max(), Some(hi));
                assert_eq!(norm_scales.clone().min(), Some(first_scale));
                assert_eq!(norm_scales.max(), Some(last_scale));
            }
            // Whole-number `max_scale = 0` emits both unpadded and trailing-zero-padded values.
            assert!(samples.iter().any(|(row, _)| row[5].scale() == 0));
            assert!(samples.iter().any(|(row, _)| row[5].scale() > 0));
            // 96-bit boundary values stop padding without overflowing mantissa.
            let max_96 = i128::try_from(crate::DECIMAL_MAX_MANTISSA).unwrap();
            let max_strat = decimal_domain_strategy::<AnyDecDom>(max_96, 0, max_96, 0, 0);
            for _ in 0..16 {
                let d = max_strat.new_tree(&mut runner).unwrap().current().into_inner();
                assert_eq!(d, Decimal::MAX);
                assert_eq!(d.scale(), 0);
            }
            // Zero preserves scale variations while never carrying a negative sign bit.
            assert!(samples.iter().all(|(_, zero)| !zero.is_sign_negative()));
            for scale in [0, 28] {
                assert!(samples.iter().any(|(_, zero)| zero.scale() == scale));
            }

            // Between grid points, and inverted at a scale whose power of ten overflows i128.
            for (lo, hi, scale, limit) in [(1001, 1009, 3, 2), (1, -1, 40, 28)] {
                let err = decimal_domain_strategy::<AnyDecDom>(lo, scale, hi, scale, limit)
                    .new_tree(&mut runner)
                    .err()
                    .unwrap();
                assert_eq!(err.message(), "empty decimal grid within max_allowed_scale");
            }
        }

        #[test]
        fn shrink_keeps_least_failure_seen() {
            let strategy = decimal_domain_strategy::<AnyDecDom>(0, 0, 2, 0, 0);

            let lost = lost_minima(
                &strategy,
                |value| usize::try_from(value.as_inner().normalize().mantissa()).unwrap(),
                |mantissa| mantissa == 2,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn scale_shrink_removes_only_trailing_zeros() {
            for (tenths, expected) in [(10, (1, 0)), (1, (1, 1))] {
                let strategy = decimal_domain_strategy::<AnyDecDom>(tenths, 1, tenths, 1, 1);
                let returned = super::super::test_support::returned_failures(
                    &strategy,
                    |value| (value.as_inner().mantissa(), value.as_inner().scale()),
                    |_| false,
                );
                assert_eq!(returned, [expected]);
            }
        }

        #[test]
        fn dropping_scale_keeps_least_failure_seen() {
            let strategy = decimal_domain_strategy::<AnyDecDom>(0, 0, 2, 0, 1);
            let returned = super::super::test_support::returned_failures(
                &strategy,
                |d| d.as_inner().mantissa(),
                |_| false,
            );
            assert_eq!(returned, [0]);
            let lost = lost_minima(
                &strategy,
                |value| {
                    let d = value.as_inner().normalize();
                    usize::try_from(d.mantissa() * 10_i128.pow(1 - d.scale())).unwrap()
                },
                |tenths| !matches!(tenths, 0 | 20),
            );
            assert_eq!(lost, []);
        }

        #[test]
        fn starts_keep_their_weights() {
            use proptest::arbitrary::any;
            let decimals = decimal_domain_strategy::<AnyDecDom>(0, 0, 2, 0, 1).prop_map(|value| {
                let d = value.as_inner();
                (d.mantissa(), d.scale(), d.is_sign_negative())
            });
            let weighted = proptest::sample::select(alloc::vec![0_u32, 1]).prop_flat_map(|scale| {
                let hi = [2_i128, 20][scale as usize];
                let mantissas = proptest::prop_oneof![
                    2 => proptest::sample::select(alloc::vec![0, hi, hi / 2, 1, hi - 1, 0]),
                    3 => 0..=hi,
                    3 => 0..=hi,
                ];
                let pad_strat = proptest::prop_oneof![
                    1 => proptest::strategy::Just(0_u32),
                    1 => 0_u32..=(28 - scale),
                ];
                (mantissas, pad_strat).prop_map(move |(mut m, pad)| {
                    let mut out_scale = scale;
                    for _ in 0..pad {
                        m *= 10;
                        out_scale += 1;
                    }
                    (m, out_scale, false)
                })
            });
            let moved = first_moved_start(&(decimals, any::<u64>()), &(weighted, any::<u64>()));

            assert_eq!(moved, None);
        }
    }

    #[cfg(feature = "chrono")]
    mod date_range_strategy {
        use chrono::{Datelike, NaiveDate};
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::date_range_strategy;
        use super::super::test_support::{first_moved_start, lost_minima};
        use crate::boundary::date::ymd_to_ce_days;

        #[test]
        fn generates_naive_dates_within_ce_day_bounds() {
            let lo = ymd_to_ce_days(2025, 1, 1).unwrap();
            let hi = ymd_to_ce_days(2035, 12, 31).unwrap();
            let cfg = Config {
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let mut panel = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                rng_seed: RngSeed::Fixed(4012),
                ..cfg.clone()
            });
            let strategy = date_range_strategy(lo, hi);
            let dates = core::array::from_fn::<_, 18, _>(|_| {
                let date = strategy.new_tree(&mut panel).unwrap().current();
                assert!((lo..=hi).contains(&date.num_days_from_ce()));
                date
            });
            // Both endpoints, their neighbors, the midpoint, and a leap day.
            for (year, month, day) in [
                (2025, 1, 1),
                (2025, 1, 2),
                (2030, 7, 2),
                (2035, 12, 30),
                (2035, 12, 31),
                (2032, 2, 29),
            ] {
                let expected = NaiveDate::from_ymd_opt(year, month, day).unwrap();
                assert!(dates.contains(&expected));
            }

            let mut runner = TestRunner::new(cfg);
            let mut single_date = date_range_strategy(lo, lo).new_tree(&mut runner).unwrap();
            assert_eq!(single_date.current().num_days_from_ce(), lo);
            assert!(!single_date.simplify());

            // One-sided real date bounds sample distant years (1800 and 2200 around 2000).
            let y2000 = ymd_to_ce_days(2000, 1, 1).unwrap();
            let y1800 = ymd_to_ce_days(1800, 1, 1).unwrap();
            let y2200 = ymd_to_ce_days(2200, 1, 1).unwrap();
            let min_ce = chrono::NaiveDate::MIN.num_days_from_ce();
            let max_ce = chrono::NaiveDate::MAX.num_days_from_ce();
            let mut saw_distant_future = false;
            let mut saw_distant_past = false;
            let ge_strat = date_range_strategy(y2000, max_ce);
            let le_strat = date_range_strategy(min_ce, y2000);
            for _ in 0..64 {
                let hi_d = proptest::strategy::ValueTree::current(
                    &proptest::strategy::Strategy::new_tree(&ge_strat, &mut runner).unwrap(),
                );
                let lo_d = proptest::strategy::ValueTree::current(
                    &proptest::strategy::Strategy::new_tree(&le_strat, &mut runner).unwrap(),
                );
                assert!(hi_d.num_days_from_ce() >= y2000);
                assert!(lo_d.num_days_from_ce() <= y2000);
                saw_distant_future |= hi_d.num_days_from_ce() >= y2200;
                saw_distant_past |= lo_d.num_days_from_ce() <= y1800;
            }
            assert!(saw_distant_future);
            assert!(saw_distant_past);

            let beyond = chrono::NaiveDate::MAX.num_days_from_ce() + 1;
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &date_range_strategy(beyond, beyond),
                    &mut runner,
                )
                .is_err()
            );
        }

        #[test]
        fn shrink_reaches_day_nearest_zero() {
            for (lo, hi, expected) in [(1, 3, 1), (-8, -5, -5)] {
                let returned = super::super::test_support::returned_failures(
                    &date_range_strategy(lo, hi),
                    Datelike::num_days_from_ce,
                    |_| false,
                );
                assert_eq!(returned, [expected]);
            }
        }

        #[test]
        fn shrink_keeps_earliest_failure_seen() {
            let strategy = date_range_strategy(1, 3);

            let lost = lost_minima(
                &strategy,
                |date| usize::try_from(date.num_days_from_ce()).unwrap(),
                |day| day == 3,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn shrink_across_day_zero_keeps_failure_seen_nearest_zero() {
            let strategy = date_range_strategy(-3, 2);

            let lost = lost_minima(
                &strategy,
                |date| usize::try_from(date.num_days_from_ce().unsigned_abs()).unwrap(),
                |distance| distance == 2,
            );

            assert_eq!(lost, []);
        }

        #[test]
        fn starts_keep_their_weights() {
            let days = date_range_strategy(1, 100_000).prop_map(|date| date.num_days_from_ce());
            let weighted = proptest::prop_oneof![
                2 => proptest::sample::select(alloc::vec![1, 100_000, 50_000, 2, 99_999]),
                2 => 1..=36_501,
                2 => 63_500..=100_000,
                4 => 1..=100_000,
            ];

            let moved = first_moved_start(&days, &weighted);

            assert_eq!(moved, None);
        }
    }

    #[cfg(feature = "chrono")]
    mod date_domain_strategy {
        use chrono::NaiveDate;
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::date_domain_strategy;
        use crate::algebra::{PredicateSchema, Schema};
        use crate::boundary::date::{DateInRange, ymd_to_ce_days};
        use crate::kernel::{DomainType, Refined, Value};
        use crate::primitive::numeric::RangeError;

        const LO: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();
        const HI: i32 = ymd_to_ce_days(2025, 12, 31).unwrap();

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct TestDay(Refined<NaiveDate, DateInRange<LO, HI>>);

        impl crate::kernel::ValueSeal for TestDay {}
        impl Value for TestDay {}

        impl DomainType for TestDay {
            type Raw = NaiveDate;
            type Predicate = DateInRange<LO, HI>;
            type Error = RangeError<NaiveDate>;

            fn try_new(raw: Self::Raw) -> Result<Self, Self::Error> {
                Refined::try_new(raw).map(Self)
            }

            fn as_inner(&self) -> &Self::Raw {
                self.0.as_inner()
            }

            fn into_inner(self) -> Self::Raw {
                self.0.into_inner()
            }

            fn as_refined(&self) -> &Refined<Self::Raw, Self::Predicate> {
                &self.0
            }

            fn into_refined(self) -> Refined<Self::Raw, Self::Predicate> {
                self.0
            }

            fn from_refined(refined: Refined<Self::Raw, Self::Predicate>) -> Self {
                Self(refined)
            }

            fn schema() -> Schema {
                <Self::Predicate as PredicateSchema<Self::Raw>>::schema()
            }
        }

        #[test]
        fn samples_domain_values_within_bounds() {
            let lo = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
            let hi = NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
            let strategy = date_domain_strategy::<TestDay>(LO, HI);
            let mut runner = TestRunner::deterministic();
            let mut saw_lo = false;
            let mut saw_hi = false;
            let mut saw_interior = false;
            for _ in 0..512 {
                let day = strategy.new_tree(&mut runner).unwrap().current();
                let inner = *day.as_inner();
                assert!((lo..=hi).contains(&inner));
                saw_lo |= inner == lo;
                saw_hi |= inner == hi;
                saw_interior |= inner > lo && inner < hi;
                assert_eq!(day.into_inner(), *day.as_refined().as_inner());
                assert_eq!(TestDay::from_refined(day.into_refined()), day);
            }
            assert_eq!((saw_lo, saw_hi, saw_interior), (true, true, true));
            drop(TestDay::schema());
        }
    }

    #[cfg(feature = "url")]
    mod http_url_strategy {
        #[test]
        fn samples_url_shapes() {
            super::super::test_support::sampling::url_shapes(818_491);
            assert!(super::super::test_support::sampling::url_path_shrinks(818_491) > 0);
            for raw in [
                alloc::format!("https://example.com/{}", "x".repeat(2028)),
                "https://foo.example:8080/abc?a=b".into(),
                "https://[::1]/".into(),
            ] {
                let url = UrlDom::try_new(url::Url::parse(&raw).unwrap()).unwrap();
                assert_eq!(url.as_inner().as_str(), raw);
            }
            let over = alloc::format!("https://example.com/{}", "x".repeat(2029));
            assert!(UrlDom::try_new(url::Url::parse(&over).unwrap()).is_err());
        }

        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::http_url_strategy;
        use super::super::test_support::UrlDom;
        use crate::kernel::DomainType;

        #[test]
        fn generates_valid_http_and_https_urls() {
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // In 256 draws, both HTTP and HTTPS reach root and non-root paths
                // on a.io, example.com, and api.service-1.example.org.
                rng_seed: RngSeed::Fixed(52),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let strategy = http_url_strategy::<UrlDom>();
            let urls = core::array::from_fn::<_, 256, _>(|_| {
                strategy.new_tree(&mut runner).unwrap().current().into_inner()
            });

            let mut origins = BTreeSet::new();
            let mut depths = BTreeSet::new();
            let mut lengths = BTreeSet::new();
            for url in &urls {
                assert!(matches!(url.scheme(), "http" | "https"));
                // Empty paths and explicit slashes both parse as the root.
                origins.insert((url.scheme(), url.host_str().unwrap(), url.path() == "/"));
                let segments = url.path_segments().unwrap().filter(|part| !part.is_empty());
                depths.insert(segments.clone().count());
                lengths.extend(segments.map(str::len));
            }
            for scheme in ["http", "https"] {
                for host in ["a.io", "example.com", "api.service-1.example.org"] {
                    assert!(origins.contains(&(scheme, host, true)));
                    assert!(origins.contains(&(scheme, host, false)));
                }
            }
            assert!((1..=3).all(|depth| depths.contains(&depth)));
            assert!((1..=8).all(|len| lengths.contains(&len)));
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version_strategy {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};
        use uuid::Variant;

        use super::super::test_support::UuidDom;
        use super::super::uuid_version_strategy;
        use crate::kernel::DomainType;

        #[test]
        fn generates_valid_rfc9562_versioned_uuids() {
            // Only the version nibble in byte 6 and the variant bits in byte 8 are fixed.
            const FIXED_BITS: u128 = 0x0000_0000_0000_f000_c000_0000_0000_0000;
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Every variable bit takes both values in 16 draws.
                rng_seed: RngSeed::Fixed(12),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let strategy = uuid_version_strategy::<UuidDom, 7>();
            let mut seen_zero = 0;
            let mut seen_one = 0;
            for _ in 0..16 {
                let sample = strategy.new_tree(&mut runner).unwrap().current();
                let id = sample.as_inner();
                assert_eq!(id.get_variant(), Variant::RFC4122);
                assert_eq!(id.get_version_num(), 7);
                let bits = id.as_u128();
                seen_zero |= !bits;
                seen_one |= bits;
            }
            assert_eq!(seen_zero & seen_one, !FIXED_BITS);
        }
    }

    mod bounded_vec_strategy {
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicUsize, Ordering};

        use proptest::arbitrary::{Arbitrary, any};
        use proptest::strategy::{Just, Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::bounded_vec_strategy;
        use super::super::test_support::{first_moved_start, lost_minima, returned_failures};

        #[test]
        fn empty_float_intersections_yield_empty_vectors() {
            use crate::boundary::testing::test_support::sampling;

            sampling::floats(818_491);
        }

        #[test]
        fn distinguishes_empty_domains_from_child_errors() {
            use crate::boundary::testing::test_support::sampling;

            sampling::empty_child(818_491);
        }

        static BUILDS: AtomicUsize = AtomicUsize::new(0);

        #[derive(Debug, Clone, Copy)]
        struct CountedUnit;

        impl Arbitrary for CountedUnit {
            type Parameters = ();
            type Strategy = Just<Self>;

            fn arbitrary_with((): ()) -> Self::Strategy {
                BUILDS.fetch_add(1, Ordering::SeqCst);
                Just(Self)
            }
        }

        #[test]
        fn rejects_draws_of_the_greatest_length() {
            let mut runner = TestRunner::deterministic();
            for (min, max) in [
                (usize::MAX, usize::MAX),
                (usize::MAX - 1, usize::MAX - 1),
                (usize::MAX - 1, usize::MAX),
            ] {
                let unit_reason =
                    bounded_vec_strategy::<()>(min, max).new_tree(&mut runner).err().unwrap();
                assert_eq!(unit_reason.message(), "vec length too great to draw");

                let byte_reason =
                    bounded_vec_strategy::<u8>(min, max).new_tree(&mut runner).err().unwrap();
                assert_eq!(byte_reason.message(), "vec length too great to draw");

                let map_reason = super::super::bounded_map_strategy::<u8, u8>(min, max)
                    .new_tree(&mut runner)
                    .err()
                    .unwrap();
                assert_eq!(map_reason.message(), "vec length too great to draw");
            }

            let prefix_reason = super::super::PrefixVecStrategy {
                lens: proptest::strategy::Just(usize::MAX - 1).boxed(),
                items: proptest::strategy::Just(()).boxed(),
                min_len: usize::MAX - 1,
            }
            .new_tree(&mut runner)
            .err()
            .unwrap();
            assert_eq!(prefix_reason.message(), "vec length too great to draw");
            assert_eq!(
                super::super::PrefixVecStrategy {
                    lens: proptest::strategy::Just(1).boxed(),
                    items: proptest::strategy::Just(()).boxed(),
                    min_len: 1,
                }
                .new_tree(&mut runner)
                .unwrap()
                .current()
                .len(),
                1
            );
            assert!(
                super::super::PrefixVecStrategy {
                    lens: proptest::strategy::Just(1).boxed(),
                    items: super::super::rejecting_strategy::<()>("child failed"),
                    min_len: 1,
                }
                .new_tree(&mut runner)
                .is_err()
            );

            let distinct_by_reason = super::super::DistinctByVecStrategy {
                len_strat: proptest::strategy::Just(usize::MAX - 1).boxed(),
                elem_strat: proptest::strategy::Just(0_u8).boxed(),
                min_len: usize::MAX - 1,
                key_fn: core::borrow::Borrow::<u8>::borrow as fn(&u8) -> &u8,
                _key: core::marker::PhantomData::<fn(&u8) -> &u8>,
            }
            .new_tree(&mut runner)
            .err()
            .unwrap();
            assert_eq!(distinct_by_reason.message(), "vec length too great to draw");
            let mut distinct_ok = super::super::DistinctByVecStrategy {
                len_strat: proptest::strategy::Just(2).boxed(),
                elem_strat: proptest::sample::select(alloc::vec![0_u8, 1_u8]).boxed(),
                min_len: 2,
                key_fn: core::borrow::Borrow::<u8>::borrow as fn(&u8) -> &u8,
                _key: core::marker::PhantomData::<fn(&u8) -> &u8>,
            }
            .new_tree(&mut runner)
            .unwrap();
            assert_eq!(distinct_ok.current().len(), 2);
            let _ = distinct_ok.simplify();
            assert!(
                super::super::DistinctByVecStrategy {
                    len_strat: proptest::strategy::Just(1).boxed(),
                    elem_strat: super::super::rejecting_strategy::<u8>("child failed"),
                    min_len: 1,
                    key_fn: core::borrow::Borrow::<u8>::borrow as fn(&u8) -> &u8,
                    _key: core::marker::PhantomData::<fn(&u8) -> &u8>,
                }
                .new_tree(&mut runner)
                .is_err()
            );
            assert!(
                super::super::DistinctByVecStrategy {
                    len_strat: proptest::strategy::Just(2).boxed(),
                    elem_strat: proptest::strategy::Just(0_u8).boxed(),
                    min_len: 2,
                    key_fn: core::borrow::Borrow::<u8>::borrow as fn(&u8) -> &u8,
                    _key: core::marker::PhantomData::<fn(&u8) -> &u8>,
                }
                .new_tree(&mut runner)
                .is_err()
            );
        }

        #[test]
        fn draws_units_of_every_other_length() {
            let mut runner = TestRunner::deterministic();
            for (min, max) in [(0, 0), (2, 2), (1, 3)] {
                let tree = bounded_vec_strategy::<()>(min, max).new_tree(&mut runner).unwrap();

                assert!((min..=max).contains(&tree.current().len()));
            }

            let reason = bounded_vec_strategy::<()>(3, 1).new_tree(&mut runner).err().unwrap();

            assert_eq!(reason.message(), "empty vec length interval");
        }

        #[test]
        fn generates_vecs_within_bounded_and_capped_lengths() {
            let cfg = || Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Hits both ends of each length window in eight draws.
                rng_seed: RngSeed::Fixed(78),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            // Maxima through 64 use the full interval. Larger ones use a span of 16.
            for (lo, hi, expected_max) in
                [(1, 4, 4), (0, 17, 17), (2, 64, 64), (2, 65, 18), (2, 1000, 18)]
            {
                let mut runner = TestRunner::new(cfg());
                let strategy = bounded_vec_strategy::<u8>(lo, hi);
                let lengths: [usize; 8] = core::array::from_fn(|_| {
                    strategy.new_tree(&mut runner).unwrap().current().len()
                });
                assert!(lengths.contains(&lo));
                assert!(lengths.contains(&expected_max));
                assert!(lengths.iter().all(|n| (lo..=expected_max).contains(n)));
            }
            let mut runner = TestRunner::new(cfg());
            let mut empty_tree = proptest::strategy::Strategy::new_tree(
                &bounded_vec_strategy::<u8>(0, 0),
                &mut runner,
            )
            .unwrap();
            assert_eq!(
                proptest::strategy::ValueTree::current(&empty_tree),
                alloc::vec::Vec::<u8>::new()
            );
            assert!(!proptest::strategy::ValueTree::simplify(&mut empty_tree));
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &bounded_vec_strategy::<u8>(2, 1),
                    &mut runner,
                )
                .is_err()
            );
            // S15-13 (L136) & S15-14 (L149): fixed-length vec shrinks monotonically without
            // length-selector regrowth, and `Bounded` builds child strategy only once.
            let fixed = bounded_vec_strategy::<u8>(1, 1);
            let mut saw_descent = false;
            for seed in 0_u8..32_u8 {
                let mut r = TestRunner::new_with_rng(
                    Config { cases: 1, failure_persistence: None, ..Config::default() },
                    proptest::test_runner::TestRng::from_seed(
                        proptest::test_runner::RngAlgorithm::ChaCha,
                        &[seed; 32],
                    ),
                );
                let mut tree = proptest::strategy::Strategy::new_tree(&fixed, &mut r).unwrap();
                let first: [u8; 1] = tree.current().try_into().unwrap();
                let mut trace = alloc::vec![first];
                while tree.simplify() {
                    trace.push(tree.current().try_into().unwrap());
                    assert!(trace.len() <= 9);
                }
                assert_eq!(trace.last(), Some(&[0]));
                assert!(trace.windows(2).all(|w| w[0] > w[1]));
                saw_descent |= trace.len() > 1;
            }
            assert!(saw_descent);
            BUILDS.store(0, Ordering::SeqCst);
            let cap_one = bounded_vec_strategy::<CountedUnit>(0, 1);
            assert_eq!(BUILDS.load(Ordering::SeqCst), 0);
            let mut r = TestRunner::new(cfg());
            for _ in 0..16 {
                drop(proptest::strategy::Strategy::new_tree(&cap_one, &mut r).unwrap());
            }
            assert_eq!(BUILDS.load(Ordering::SeqCst), 1);
        }

        #[test]
        fn shrink_keeps_shortest_failure_seen() {
            let strategy = bounded_vec_strategy::<()>(0, 4);

            // Two and four items fail, so dropping one item cannot get from four
            // back to two.
            let lost = lost_minima(&strategy, Vec::len, |len| !matches!(len, 2 | 4));

            assert_eq!(lost, []);
        }

        #[test]
        fn shrink_reaches_shortest_failing_length_within_default_budget() {
            let strategy = bounded_vec_strategy::<()>(0, 64);

            let returned = returned_failures(&strategy, Vec::len, |&len| len < 63);

            assert_eq!(returned, [63]);
        }

        #[test]
        fn prefix_search_draws_each_item_once() {
            assert_eq!(super::super::test_support::prefix_draws(0, 64), (64, 63));
        }

        #[test]
        fn rejected_item_preserves_next_draw() {
            for seed in 0..64 {
                let (actual, expected) = super::super::test_support::draws_after_rejection(seed);
                assert_eq!(actual, expected);
            }
        }

        #[test]
        fn restoring_byte_does_not_read_vector() {
            use alloc::rc::Rc;
            use core::cell::Cell;

            use super::super::{FromTree, PrefixVecStrategy};

            let reads = Rc::new(Cell::new(0));
            let counter = Rc::clone(&reads);
            let items = FromTree(proptest::num::u8::BinarySearch::new(100)).prop_map(move |byte| {
                counter.set(counter.get() + 1);
                byte
            });
            let strategy = PrefixVecStrategy { lens: Just(1024).boxed(), items, min_len: 1024 };
            let mut runner = TestRunner::new(Config {
                cases: 1,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let mut tree = strategy.new_tree(&mut runner).unwrap();
            assert!(tree.simplify());
            assert!(tree.complicate());
            while tree.complicate() {}
            assert_eq!(reads.get(), 0);
            assert_eq!(tree.current(), [100; 1024]);
            assert_eq!(reads.get(), 1024);
        }

        #[test]
        fn shrink_reaches_first_byte_before_budget_runs_out() {
            let strategy = bounded_vec_strategy::<u8>(1023, 1024);
            let (tried, returned) = super::super::test_support::failures(
                0,
                &strategy,
                |items| (items.len(), items[0]),
                |&(len, _)| len < 1024,
            );
            assert_ne!(tried[0].1, 0);
            assert_eq!(returned, (1024, 0));
        }

        #[test]
        fn shrink_keeps_only_failing_item() {
            let strategy = bounded_vec_strategy::<u8>(0, 16);

            let returned =
                returned_failures(&strategy, Vec::clone, |items| items.iter().all(|&n| n < 100));

            assert_eq!(returned, [[100]]);
        }

        #[test]
        fn shrink_keeps_least_length() {
            let strategy = bounded_vec_strategy::<u8>(2, 16);

            let returned = returned_failures(&strategy, Vec::clone, |_| false);

            assert_eq!(returned, [[0, 0]]);
        }

        #[test]
        fn starts_and_later_draws_keep_their_weights() {
            let strategy = (bounded_vec_strategy::<u8>(0, 40), any::<u64>());
            let weighted = proptest::prop_oneof![
                32 => proptest::sample::select(alloc::vec![0, 16, 8, 40]),
                96 => 0_usize..=16,
                1 => 0_usize..=40,
            ]
            .prop_flat_map(|len| proptest::collection::vec(any::<u8>(), len..=len));

            let moved = first_moved_start(&strategy, &(weighted, any::<u64>()));

            assert_eq!(moved, None);
        }
    }

    mod vec_domain_strategy {
        use alloc::collections::BTreeSet;
        use alloc::vec::Vec;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::test_support::VecDom;
        use super::super::vec_domain_strategy;
        use crate::kernel::DomainType;

        #[test]
        fn generates_admissible_vec_domains() {
            let mut runner = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Covers every length, both byte endpoints and repeated elements in 16 draws.
                rng_seed: RngSeed::Fixed(1682),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let strategy = vec_domain_strategy::<VecDom, u8>(1, 4);
            let samples = core::array::from_fn::<_, 16, _>(|_| {
                strategy.new_tree(&mut runner).unwrap().current()
            });
            let vectors = samples.each_ref().map(DomainType::as_inner);
            assert_eq!(BTreeSet::from(vectors.map(Vec::len)), BTreeSet::from([1, 2, 3, 4]));
            assert!(vectors.iter().any(|v| v.contains(&u8::MIN)));
            assert!(vectors.iter().any(|v| v.contains(&u8::MAX)));
            // Ordinary vectors permit both adjacent and separated repeats.
            assert!(vectors.iter().any(|v| v.windows(2).any(|pair| pair[0] == pair[1])));
            assert!(vectors.iter().any(|v| v.len() > 2 && v.first() == v.last()));
        }
    }

    mod vec_distinct_domain_strategy {
        use alloc::collections::BTreeSet;
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::test_support::DistinctVecDom;
        use super::super::vec_distinct_domain_strategy;
        use crate::kernel::DomainType;

        #[test]
        fn generates_distinct_vec_domains() {
            let cfg = Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let strat = vec_distinct_domain_strategy::<DistinctVecDom, u16>(1, 4);
            assert!(alloc::format!("{strat:?}").contains("DistinctVecStrategy"));
            let mut runner = TestRunner::new(cfg.clone());
            let inverted = vec_distinct_domain_strategy::<DistinctVecDom, u16>(2, 1);
            let err = inverted.new_tree(&mut runner).err().unwrap();
            assert_eq!(err.message(), "empty distinct vec length interval");
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &vec_distinct_domain_strategy::<DistinctVecDom, u16>(0, 0),
                    &mut runner,
                )
                .is_err()
            );
            let mut fixed_tree = proptest::strategy::Strategy::new_tree(
                &vec_distinct_domain_strategy::<DistinctVecDom, u16>(2, 2),
                &mut runner,
            )
            .unwrap();
            let mut steps = 0_usize;
            while proptest::strategy::ValueTree::simplify(&mut fixed_tree) {
                let cur = proptest::strategy::ValueTree::current(&fixed_tree);
                assert_eq!(cur.as_inner().len(), 2);
                assert_ne!(cur.as_inner()[0], cur.as_inner()[1]);
                steps += 1;
                assert!(steps < 128, "fixed distinct vec shrink must terminate");
            }
            assert!(!proptest::strategy::ValueTree::complicate(&mut fixed_tree));
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &super::super::DistinctVecStrategy {
                        len_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            2_usize,
                        )),
                        elem_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            0_u16,
                        )),
                        min_len: 0,
                    },
                    &mut runner,
                )
                .is_ok()
            );
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &super::super::DistinctVecStrategy {
                        len_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            1_usize,
                        )),
                        elem_strat: super::super::rejecting_strategy::<u16>("fail child"),
                        min_len: 0,
                    },
                    &mut runner,
                )
                .is_err()
            );
            let mut panel = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Covers all lengths and all six orders of three elements.
                rng_seed: RngSeed::Fixed(271),
                ..cfg
            });
            let mut lengths = BTreeSet::new();
            let mut orders = BTreeSet::new();
            for _ in 0..20 {
                let sample = strat.new_tree(&mut panel).unwrap().current();
                let slice = sample.as_inner();
                lengths.insert(slice.len());
                let unique: BTreeSet<u16> = slice.iter().copied().collect();
                assert_eq!(unique.len(), slice.len());
                // The three pairwise comparisons identify the insertion order.
                if let [a, b, c] = slice.as_slice() {
                    orders.insert((a < b, a < c, b < c));
                }
            }
            assert_eq!(lengths, BTreeSet::from([1, 2, 3, 4]));
            assert_eq!(orders.len(), 6);
        }

        #[test]
        fn shrinks_monotonically_and_preserves_uniqueness_on_payload_shrink() {
            // Element simplify & complicate on [5, 10] (BinarySearch halves toward 0):
            let mut pair_tree = super::super::DistinctVecTree::new(
                alloc::vec![
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(5)),
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(10)),
                ],
                2,
                alloc::boxed::Box::new(super::super::all_distinct_ord),
            );
            assert!(proptest::strategy::ValueTree::simplify(&mut pair_tree));
            assert_eq!(proptest::strategy::ValueTree::current(&pair_tree), alloc::vec![2, 10]);
            while proptest::strategy::ValueTree::complicate(&mut pair_tree) {}
            assert_eq!(proptest::strategy::ValueTree::current(&pair_tree), alloc::vec![5, 10]);
            assert!(!proptest::strategy::ValueTree::complicate(&mut pair_tree));
            // Collision on complicate: [8, 10] -> 10 simplifies to 5 ([8, 5]), then complicate
            // skips colliding 8 and lands on 9 ([8, 9]).
            let mut pair_tree3 = super::super::DistinctVecTree::new(
                alloc::vec![
                    alloc::boxed::Box::new(proptest::strategy::Just(8_u16)),
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(10)),
                ],
                2,
                alloc::boxed::Box::new(super::super::all_distinct_ord),
            );
            assert!(proptest::strategy::ValueTree::simplify(&mut pair_tree3));
            assert_eq!(proptest::strategy::ValueTree::current(&pair_tree3), alloc::vec![8, 5]);
            assert!(proptest::strategy::ValueTree::complicate(&mut pair_tree3));
            assert_eq!(proptest::strategy::ValueTree::current(&pair_tree3), alloc::vec![8, 9]);
            while proptest::strategy::ValueTree::complicate(&mut pair_tree3) {}
            assert_eq!(proptest::strategy::ValueTree::current(&pair_tree3), alloc::vec![8, 10]);

            // Monotonic per-position deletion never repeats a rejected deletion:
            let mut shrink_tree = super::super::DistinctVecTree::new(
                alloc::vec![
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(10)),
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(20)),
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(30)),
                ],
                1,
                alloc::boxed::Box::new(super::super::all_distinct_ord),
            );
            assert_eq!(
                proptest::strategy::ValueTree::current(&shrink_tree),
                alloc::vec![10, 20, 30]
            );
            assert!(proptest::strategy::ValueTree::simplify(&mut shrink_tree));
            assert_eq!(proptest::strategy::ValueTree::current(&shrink_tree), alloc::vec![20, 30]);
            assert!(proptest::strategy::ValueTree::complicate(&mut shrink_tree));
            assert_eq!(
                proptest::strategy::ValueTree::current(&shrink_tree),
                alloc::vec![10, 20, 30]
            );
            assert!(!proptest::strategy::ValueTree::complicate(&mut shrink_tree));
            assert!(proptest::strategy::ValueTree::simplify(&mut shrink_tree));
            assert_eq!(proptest::strategy::ValueTree::current(&shrink_tree), alloc::vec![10, 30]);
            while proptest::strategy::ValueTree::simplify(&mut shrink_tree) {}
            assert_eq!(proptest::strategy::ValueTree::current(&shrink_tree), alloc::vec![0]);

            // Key collision on a multi-coordinate item restores the rejected key and continues
            // shrinking independent payload coordinates down to the minimal valid pair. As with
            // `prop_filter`, the value that complicate restores is offered once because the tree
            // cannot distinguish it from a smaller candidate between the collision and prior value.
            let mut runner = TestRunner::new(Config {
                cases: 8,
                failure_persistence: None,
                ..Config::default()
            });
            let mut payload_tree = super::super::DistinctVecTree::new(
                alloc::vec![
                    alloc::boxed::Box::new(proptest::strategy::Just((false, 0_u8))),
                    alloc::boxed::Box::new(proptest::tuple::TupleValueTree::new((
                        proptest::strategy::Strategy::new_tree(
                            &proptest::bool::weighted(1.0),
                            &mut runner,
                        )
                        .unwrap(),
                        proptest::num::u8::BinarySearch::new(10),
                    ))),
                ],
                2,
                alloc::boxed::Box::new(|items: &alloc::vec::Vec<(bool, u8)>| {
                    let mut seen = alloc::collections::BTreeSet::new();
                    items.iter().all(|(k, _)| seen.insert(*k))
                }),
            );
            assert!(proptest::strategy::ValueTree::simplify(&mut payload_tree));
            assert_eq!(
                proptest::strategy::ValueTree::current(&payload_tree),
                alloc::vec![(false, 0), (true, 10)]
            );
            assert!(proptest::strategy::ValueTree::simplify(&mut payload_tree));
            assert_eq!(
                proptest::strategy::ValueTree::current(&payload_tree),
                alloc::vec![(false, 0), (true, 5)]
            );
            while proptest::strategy::ValueTree::simplify(&mut payload_tree) {}
            assert_eq!(
                proptest::strategy::ValueTree::current(&payload_tree),
                alloc::vec![(false, 0), (true, 0)]
            );
        }

        #[test]
        fn transitions_to_item_shrinking_when_del_cursor_exhausted() {
            let mut cursor_tree = super::super::DistinctVecTree::new(
                alloc::vec![
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(10)),
                    alloc::boxed::Box::new(proptest::num::u16::BinarySearch::new(20)),
                ],
                0,
                alloc::boxed::Box::new(super::super::all_distinct_ord),
            );
            assert!(proptest::strategy::ValueTree::simplify(&mut cursor_tree));
            assert_eq!(proptest::strategy::ValueTree::current(&cursor_tree), alloc::vec![20]);
            assert!(proptest::strategy::ValueTree::complicate(&mut cursor_tree));
            assert!(proptest::strategy::ValueTree::simplify(&mut cursor_tree));
            assert_eq!(proptest::strategy::ValueTree::current(&cursor_tree), alloc::vec![10]);
            assert!(proptest::strategy::ValueTree::complicate(&mut cursor_tree));
            assert_eq!(proptest::strategy::ValueTree::current(&cursor_tree), alloc::vec![10, 20]);
            assert!(proptest::strategy::ValueTree::simplify(&mut cursor_tree));
            assert_eq!(proptest::strategy::ValueTree::current(&cursor_tree), alloc::vec![5, 20]);
        }

        struct StepTree {
            from: i8,
            to: i8,
            moved: bool,
        }

        impl StepTree {
            fn boxed(from: i8, to: i8) -> alloc::boxed::Box<dyn ValueTree<Value = i8>> {
                alloc::boxed::Box::new(Self { from, to, moved: false })
            }
        }

        impl ValueTree for StepTree {
            type Value = i8;

            fn current(&self) -> i8 {
                if self.moved { self.to } else { self.from }
            }

            fn simplify(&mut self) -> bool {
                !core::mem::replace(&mut self.moved, true)
            }

            fn complicate(&mut self) -> bool {
                core::mem::replace(&mut self.moved, false)
            }
        }

        #[test]
        fn shifts_colliding_vec_blockers_and_unwinds_cycles() {
            use alloc::boxed::Box;
            use proptest::strategy::{Just, ValueTree};

            // Vec shift: [-2, -1] -> [-1, 0], then complicate restores [-2, 0] -> [-2, -1] -> false.
            let mut neg_vec = super::super::DistinctVecTree::new(
                alloc::vec![
                    Box::new(proptest::num::i8::BinarySearch::new(-2)),
                    Box::new(proptest::num::i8::BinarySearch::new(-1)),
                ],
                2,
                Box::new(super::super::all_distinct_ord),
            )
            .with_same_key(Box::new(|a, b| a == b));
            assert!(!neg_vec.complicate());
            assert!(neg_vec.simplify());
            assert_eq!(neg_vec.current(), alloc::vec![-1, 0]);
            assert!(neg_vec.complicate());
            assert_eq!(neg_vec.current(), alloc::vec![-2, 0]);
            assert!(neg_vec.complicate());
            assert_eq!(neg_vec.current(), alloc::vec![-2, -1]);
            assert!(!neg_vec.complicate());

            // Vec stationary blocker: 1->2 collides with fixed 2 and unwinds.
            let mut blocked_vec = super::super::DistinctVecTree::new(
                alloc::vec![StepTree::boxed(1, 2), Box::new(Just(2_i8))],
                2,
                Box::new(super::super::all_distinct_ord),
            )
            .with_same_key(Box::new(|a, b| a == b));
            assert!(blocked_vec.simplify());
            assert_eq!(blocked_vec.current(), alloc::vec![1, 2]);

            // Vec cycle-break: 1->2, 2->3, 3->2 collides back into shifted chain and unwinds cleanly.
            let mut cyc_vec = super::super::DistinctVecTree::new(
                alloc::vec![StepTree::boxed(1, 2), StepTree::boxed(2, 3), StepTree::boxed(3, 2)],
                3,
                Box::new(super::super::all_distinct_ord),
            )
            .with_same_key(Box::new(|a, b| a == b));
            assert!(cyc_vec.simplify());
            assert_eq!(cyc_vec.current(), alloc::vec![1, 2, 3]);
        }

        #[test]
        fn shifts_colliding_map_blockers_and_unwinds_cycles() {
            use alloc::boxed::Box;
            use alloc::vec::Vec;
            use proptest::strategy::{Just, ValueTree};

            // Map shift: {-2: 0, -1: 0} -> {-1: 0, 0: 0}, then complicate restores {-2, 0} -> {-2, -1}.
            let mut neg_map = super::super::DistinctMapTree::new(
                alloc::vec![
                    (Box::new(proptest::num::i8::BinarySearch::new(-2)), Box::new(Just(0_u8))),
                    (Box::new(proptest::num::i8::BinarySearch::new(-1)), Box::new(Just(0_u8))),
                ],
                2,
            );
            assert!(!neg_map.complicate());
            assert!(neg_map.simplify());
            assert_eq!(neg_map.current().keys().copied().collect::<Vec<_>>(), alloc::vec![-1, 0]);
            assert!(neg_map.complicate());
            assert_eq!(neg_map.current().keys().copied().collect::<Vec<_>>(), alloc::vec![-2, 0]);
            assert!(neg_map.complicate());
            assert_eq!(neg_map.current().keys().copied().collect::<Vec<_>>(), alloc::vec![-2, -1]);
            assert!(!neg_map.complicate());

            // Single-entry map exercises `active <= 1` in `find_collision`.
            let mut one_map = super::super::DistinctMapTree::new(
                alloc::vec![(
                    Box::new(proptest::num::i8::BinarySearch::new(-2)),
                    Box::new(Just(0_u8)),
                )],
                1,
            );
            assert!(one_map.simplify());
            assert_eq!(one_map.current().keys().copied().collect::<Vec<_>>(), alloc::vec![-1]);

            // Map stationary blocker: 1->2 collides with fixed 2 and unwinds.
            let mut blocked_map = super::super::DistinctMapTree::new(
                alloc::vec![
                    (StepTree::boxed(1, 2), Box::new(Just(0_u8))),
                    (Box::new(Just(2_i8)), Box::new(Just(0_u8))),
                ],
                2,
            );
            assert!(blocked_map.simplify());
            assert_eq!(
                blocked_map.current().keys().copied().collect::<Vec<_>>(),
                alloc::vec![1, 2]
            );

            // Map cycle-break: 1->2, 2->3, 3->2 unwinds back to {1, 2, 3}.
            let mut cyc_map = super::super::DistinctMapTree::new(
                alloc::vec![
                    (StepTree::boxed(1, 2), Box::new(Just(0_u8))),
                    (StepTree::boxed(2, 3), Box::new(Just(0_u8))),
                    (StepTree::boxed(3, 2), Box::new(Just(0_u8))),
                ],
                3,
            );
            assert!(cyc_map.simplify());
            assert_eq!(cyc_map.current().keys().copied().collect::<Vec<_>>(), alloc::vec![1, 2, 3]);

            // Map complicate collision: 4 -> 2, then complicate hits 3 (taken) and skips to 4.
            let mut comp_map = super::super::DistinctMapTree::new(
                alloc::vec![
                    (Box::new(proptest::num::i8::BinarySearch::new(4)), Box::new(Just(0_u8))),
                    (Box::new(Just(3_i8)), Box::new(Just(0_u8))),
                ],
                2,
            );
            assert!(comp_map.simplify());
            assert_eq!(comp_map.current().keys().copied().collect::<Vec<_>>(), alloc::vec![2, 3]);
            assert!(comp_map.complicate());
            assert_eq!(comp_map.current().keys().copied().collect::<Vec<_>>(), alloc::vec![3, 4]);
        }
    }

    mod vec_distinct_by_domain_strategy {
        use alloc::collections::BTreeSet;
        use alloc::vec::Vec;

        use proptest::strategy::{Just, Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::test_support::{OpaqueSchema, TestDom};
        use super::super::vec_distinct_by_domain_strategy;
        use crate::composition::And;
        use crate::kernel::DomainType;
        use crate::primitive::{
            DistinctBy, DistinctChecker, DuplicateError, LenItems, check_distinct_by,
        };

        fn pair_key(pair: &(u16, u8)) -> &u16 {
            &pair.0
        }

        struct PairKeyChecker;

        impl DistinctChecker<(u16, u8)> for PairKeyChecker {
            fn check_distinct(items: &[(u16, u8)]) -> Result<(), DuplicateError> {
                check_distinct_by(items, pair_key)
            }
        }

        type DistinctByPairDom =
            TestDom<Vec<(u16, u8)>, And<LenItems<1, 4>, DistinctBy<PairKeyChecker>>, OpaqueSchema>;

        #[test]
        fn generates_distinct_by_vec_domains_with_zero_rejections() {
            let cfg = Config {
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let strat =
                vec_distinct_by_domain_strategy::<DistinctByPairDom, _, _, _>(1, 4, pair_key);
            assert!(alloc::format!("{strat:?}").contains("DistinctByVecStrategy"));
            let mut runner = TestRunner::new(cfg.clone());
            let inverted =
                vec_distinct_by_domain_strategy::<DistinctByPairDom, _, _, _>(2, 1, pair_key);
            let err = inverted.new_tree(&mut runner).err().unwrap();
            assert_eq!(err.message(), "empty distinct-by vec length interval");
            let empty =
                vec_distinct_by_domain_strategy::<DistinctByPairDom, _, _, _>(0, 0, pair_key);
            assert!(empty.new_tree(&mut runner).is_err());
            let pair =
                vec_distinct_by_domain_strategy::<DistinctByPairDom, _, _, _>(2, 2, pair_key);
            let mut by_tree = pair.new_tree(&mut runner).unwrap();
            let mut steps = 0_usize;
            while by_tree.simplify() {
                let cur = by_tree.current();
                assert_eq!(cur.as_inner().len(), 2);
                assert_ne!(cur.as_inner()[0].0, cur.as_inner()[1].0);
                steps += 1;
                assert!(steps < 128);
            }

            let mut panel = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Includes repeated payloads and all six orders of three keys.
                rng_seed: RngSeed::Fixed(1046),
                ..cfg
            });
            let mut lengths = BTreeSet::new();
            let mut orders = BTreeSet::new();
            let mut repeated_payload = false;
            for _ in 0..16 {
                let sample = strat.new_tree(&mut panel).unwrap().current();
                let items = sample.as_inner();
                lengths.insert(items.len());
                let keys: BTreeSet<_> = items.iter().map(pair_key).collect();
                assert_eq!(keys.len(), items.len());
                let payloads: BTreeSet<_> = items.iter().map(|(_, p)| p).collect();
                repeated_payload |= payloads.len() < items.len();
                if let [(a, _), (b, _), (c, _)] = items.as_slice() {
                    orders.insert((a < b, a < c, b < c));
                }
            }
            assert_eq!(lengths, BTreeSet::from([1, 2, 3, 4]));
            assert!(repeated_payload);
            assert_eq!(orders.len(), 6);

            // One key with different payloads can fill only one slot.
            let same_key = super::super::DistinctByVecStrategy {
                len_strat: Just(2_usize).boxed(),
                elem_strat: (Just(0_u16), proptest::arbitrary::any::<u8>()).boxed(),
                min_len: 0,
                key_fn: pair_key,
                _key: core::marker::PhantomData,
            };
            let retained = same_key.new_tree(&mut panel).unwrap().current();
            assert_eq!(retained.len(), 1);
            assert_eq!(retained[0].0, 0);

            let failed_child = super::super::DistinctByVecStrategy {
                len_strat: Just(1_usize).boxed(),
                elem_strat: super::super::rejecting_strategy::<(u16, u8)>("fail child"),
                min_len: 0,
                key_fn: pair_key,
                _key: core::marker::PhantomData,
            };
            assert!(failed_child.new_tree(&mut runner).is_err());
        }
    }

    mod distinct_vec_strategy {
        pub mod strategy {
            pub mod new_tree {
                use proptest::strategy::{Just, Strategy, ValueTree};
                use proptest::test_runner::TestRunner;

                use super::super::super::super::DistinctVecStrategy;
                use super::super::super::super::test_support::scripted::{
                    regression_draws, scripted_child,
                };

                #[test]
                fn stops_at_draw_limit() {
                    super::super::super::super::test_support::methods::distinct(7);
                }

                #[test]
                fn starts_with_first_occurrence_of_each_value_in_encounter_order() {
                    let draws = regression_draws();
                    let strat = DistinctVecStrategy {
                        len_strat: Just(5_usize).boxed(),
                        elem_strat: scripted_child(draws.clone()),
                        min_len: 5,
                    };

                    let start = strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                    assert_eq!(
                        start,
                        alloc::vec![draws[0], draws[1], draws[2], draws[4], draws[5]]
                    );
                }
            }
        }
    }

    mod distinct_by_vec_strategy {
        pub mod strategy {
            pub mod new_tree {
                use proptest::strategy::{Just, Strategy, ValueTree};
                use proptest::test_runner::TestRunner;

                use super::super::super::super::DistinctByVecStrategy;
                use super::super::super::super::test_support::scripted::{
                    probe_key, regression_draws, scripted_child,
                };

                #[test]
                fn checks_projected_keys_and_draw_limit() {
                    super::super::super::super::test_support::methods::by_key(7);
                }

                #[test]
                fn starts_with_first_payload_of_each_key_in_encounter_order() {
                    let draws = regression_draws();
                    let strat = DistinctByVecStrategy {
                        len_strat: Just(4_usize).boxed(),
                        elem_strat: scripted_child(draws.clone()),
                        min_len: 4,
                        key_fn: probe_key,
                        _key: core::marker::PhantomData,
                    };

                    let start = strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                    assert_eq!(start, alloc::vec![draws[0], draws[1], draws[2], draws[5]]);
                }
            }
        }
    }

    mod distinct_pred_vec_strategy {
        pub mod strategy {
            pub mod new_tree {
                use alloc::vec::Vec;

                use proptest::strategy::{Just, Strategy, ValueTree};
                use proptest::test_runner::TestRunner;

                use super::super::super::super::test_support::scripted::{
                    Probe, probe_keys_distinct, regression_draws, scripted_child,
                };
                use super::super::super::super::{DistinctPredVecStrategy, all_distinct_ord};
                use crate::algebra::PredicateSchema;
                use crate::primitive::Distinct;

                #[test]
                fn recovers_pair_from_rejected_draws() {
                    super::super::super::super::test_support::methods::partners(7);
                }

                #[test]
                fn distinct_starts_with_first_occurrence_of_each_value_in_encounter_order() {
                    let draws = regression_draws();
                    let strat = DistinctPredVecStrategy::<Probe> {
                        len_strat: Just(5_usize).boxed(),
                        elem_strat: scripted_child(draws.clone()),
                        min_len: 5,
                        multiple: false,
                        is_fresh: <Distinct as PredicateSchema<Vec<Probe>>>::__vec_last_is_fresh,
                        is_valid: all_distinct_ord,
                        order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                    };

                    let start = strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                    assert_eq!(
                        start,
                        alloc::vec![draws[0], draws[1], draws[2], draws[4], draws[5]]
                    );
                }

                #[test]
                fn distinct_by_starts_with_first_payload_of_each_key_in_encounter_order() {
                    let draws = regression_draws();
                    let strat = DistinctPredVecStrategy::<Probe> {
                        len_strat: Just(4_usize).boxed(),
                        elem_strat: scripted_child(draws.clone()),
                        min_len: 4,
                        multiple: false,
                        is_fresh: probe_keys_distinct,
                        is_valid: probe_keys_distinct,
                        order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                    };

                    let start = strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                    assert_eq!(start, alloc::vec![draws[0], draws[1], draws[2], draws[5]]);
                }
            }
        }
    }

    mod distinct_vec_tree {
        pub mod value_tree {
            pub mod current {
                #[test]
                fn omits_removed_items() {
                    super::super::super::super::test_support::methods::vec_current(7);
                }
            }

            pub mod complicate {
                #[test]
                fn restores_removals_and_items() {
                    super::super::super::super::test_support::methods::vec_complicate(7);
                }
            }

            pub mod simplify {
                use alloc::boxed::Box;

                use proptest::strategy::{Just, ValueTree};
                use proptest::test_runner::TestError;

                use super::super::super::super::test_support::collision::{
                    StepsOnce, fixed_five_and, high_key_pair, shrink,
                };
                use super::super::super::super::{DistinctVecTree, all_distinct_ord};

                #[test]
                fn advances_past_fixed_item() {
                    super::super::super::super::test_support::methods::vec_simplify(7);
                }

                #[test]
                fn frees_key_before_larger_item_needs_it() {
                    use super::super::super::super::test_support::bit_rows::{
                        Route, seeds, shrink,
                    };

                    let seeds = seeds();
                    for route in [Route::Whole, Route::LowBits, Route::Refined] {
                        let (mut seen, _) = shrink((route, &seeds), &[3, 1, 2], 3, &|_| true);
                        // A collision offers the last value again.
                        seen.dedup();
                        assert_eq!(seen, [[3, 1, 2], [3, 0, 2], [1, 0, 2]], "{route:?}");
                    }
                    let (mut seen, _) = shrink((Route::HighBits, &seeds), &[6, 2, 4], 3, &|_| true);
                    seen.dedup();
                    assert_eq!(seen, [[6, 2, 4], [6, 0, 4], [2, 0, 4]]);
                }

                #[test]
                fn refined_vectors_leave_no_single_bit_to_clear() {
                    use super::super::super::super::test_support::bit_rows::{
                        reductions, refined_shrink,
                    };
                    use crate::{And, Distinct, LenItems, PredicateSchema};

                    for seed in 0..256 {
                        let end = refined_shrink(seed);
                        assert_eq!(
                            reductions(&end, 7, &|_| true),
                            alloc::vec::Vec::<alloc::vec::Vec<u8>>::new(),
                            "{seed}"
                        );
                    }
                    let items = alloc::vec![3_u8, 1, 2];
                    assert_eq!(
                        And::<Distinct, LenItems<0, 8>>::__vec_order(&items).unwrap(),
                        [1, 2, 0]
                    );
                    assert_eq!(
                        And::<LenItems<0, 8>, Distinct>::__vec_order(&items).unwrap(),
                        [1, 2, 0]
                    );
                }

                #[test]
                fn keeps_draw_order_for_two_kinds_of_key() {
                    use super::super::super::super::test_support::bit_rows::{
                        Route, seeds, shrink,
                    };

                    // By whole rows the order would be 3, 5, 6. Then 3 stays, because
                    // 5 and 6 still have the low bits of its smaller values.
                    let (_, end) = shrink((Route::Both, &seeds()), &[5, 3, 6], 3, &|_| true);
                    assert_eq!(end, [0, 1, 2]);
                }

                #[test]
                fn leaves_no_single_bit_to_clear() {
                    use super::super::super::super::test_support::bit_rows::{
                        Route, legal, reductions, seeds, shrink,
                    };

                    let seeds = seeds();
                    for (route, len, starts) in [
                        (Route::Whole, 4, 1_680),
                        (Route::LowBits, 3, 192),
                        (Route::HighBits, 3, 192),
                        (Route::Refined, 3, 336),
                    ] {
                        let mut count = 0;
                        for packed in 0..1_usize << (3 * len) {
                            let start: alloc::vec::Vec<u8> = (0..len)
                                .map(|i| u8::try_from((packed >> (3 * i)) & 7).unwrap())
                                .collect();
                            if !legal(&start, route.mask()) {
                                continue;
                            }
                            count += 1;
                            let (seen, end) = shrink((route, &seeds), &start, len, &|_| true);
                            assert_eq!(seen[0], start);
                            assert!(seen.iter().all(|rows| legal(rows, route.mask())));
                            assert_eq!(
                                reductions(&end, route.mask(), &|_| true),
                                alloc::vec::Vec::<alloc::vec::Vec<u8>>::new(),
                                "{route:?} {start:?} {seen:?}"
                            );
                        }
                        assert_eq!(count, starts);
                    }
                }

                #[test]
                fn leaves_no_bit_that_selective_test_allows() {
                    use super::super::super::super::test_support::bit_rows::{
                        Route, legal, reductions, seeds, shrink,
                    };

                    let seeds = seeds();
                    let fails = |rows: &[u8]| rows.contains(&2);
                    let mut count = 0;
                    for packed in 0..64_u8 {
                        let start = [packed >> 4, (packed >> 2) & 3, packed & 3];
                        if !legal(&start, 3) || !fails(&start) {
                            continue;
                        }
                        count += 1;
                        let (seen, end) = shrink((Route::Whole, &seeds), &start, 3, &fails);
                        assert_eq!(
                            reductions(&end, 3, &fails),
                            alloc::vec::Vec::<alloc::vec::Vec<u8>>::new(),
                            "{start:?} {seen:?}"
                        );
                    }
                    assert_eq!(count, 18);
                }

                #[test]
                fn offers_values_between_collision_and_last_failure() {
                    let tree = high_key_pair(178, 52);

                    let (seen, result) = shrink(tree, |v| v.iter().any(|&n| n >= 80));

                    // 89 -> 44 collides with 52 (both < 64). Stepping back must offer
                    // intermediate values (67, 78 pass; 84 fails) and converge at 80.
                    assert_eq!(
                        seen,
                        [
                            [178, 52],
                            [89, 52],
                            [67, 52],
                            [78, 52],
                            [84, 52],
                            [81, 52],
                            [80, 52],
                            [79, 52],
                            [80, 52],
                            [80, 26],
                            [80, 13],
                            [80, 6],
                            [80, 3],
                            [80, 1],
                            [80, 0],
                        ]
                    );
                    assert_eq!(result, Err(TestError::Fail("fails".into(), alloc::vec![80, 0])));
                }

                #[test]
                fn offers_free_value_on_way_back_from_collision() {
                    let mut tree = fixed_five_and(10);

                    let simplified = tree.simplify();

                    // 10 -> 5 collides with fixed 5; complicating back lands on 8.
                    assert!(simplified);
                    assert_eq!(tree.current(), alloc::vec![5, 8]);
                }

                #[test]
                fn ends_at_smallest_free_value_when_every_step_is_accepted() {
                    let mut tree = fixed_five_and(10);

                    while tree.simplify() {}

                    assert_eq!(tree.current(), alloc::vec![5, 6]);
                }

                #[test]
                #[should_panic(
                    expected = "distinct vec item ran out of complicate steps with its key still taken"
                )]
                fn panics_when_colliding_child_cannot_step_back() {
                    let mut tree = DistinctVecTree::new(
                        alloc::vec![Box::new(Just(5_u16)), Box::new(StepsOnce { now: 10, to: 5 })],
                        2,
                        Box::new(all_distinct_ord),
                    );

                    tree.simplify();
                }
            }
        }
    }

    mod bounded_map_strategy {
        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::bounded_map_strategy;

        #[test]
        fn equal_keys() {
            super::super::test_support::equal_keys(8);
        }

        #[test]
        fn sampler_shrinks_keys_and_values() {
            use super::super::test_support::map_shrinks;

            for seed in 0..16 {
                map_shrinks(seed, 3);
            }
        }

        #[test]
        fn samples_finite_key_and_collection_lengths() {
            use crate::boundary::testing::test_support::sampling;

            sampling::finite_lengths(818_491);
        }

        #[test]
        fn samples_character_positions_in_trimmed_strings() {
            use crate::boundary::testing::test_support::sampling;

            sampling::placements(818_491);
        }

        #[test]
        fn draws_only_the_first_boolean_key() {
            use crate::boundary::testing::test_support::sampling;

            sampling::boolean_draws(818_491);
        }

        #[test]
        fn respects_boolean_cardinality() {
            use crate::boundary::testing::test_support::sampling;

            sampling::booleans(818_491);
        }

        #[test]
        fn samples_unicode_scalars_with_and_without_trimming() {
            use crate::boundary::testing::test_support::sampling;

            sampling::scalars(818_491);
            sampling::trimmed_scalars(818_491);
        }

        #[test]
        fn generates_maps_within_entry_bounds() {
            let cfg = || Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let strat_bool = bounded_map_strategy::<bool, u8>(2, 2);
            assert!(alloc::format!("{strat_bool:?}").contains("DistinctMapStrategy"));
            let mut runner = TestRunner::new(cfg());
            let mut map_tree =
                proptest::strategy::Strategy::new_tree(&strat_bool, &mut runner).unwrap();
            let mut steps = 0_usize;
            while proptest::strategy::ValueTree::simplify(&mut map_tree) {
                assert_eq!(proptest::strategy::ValueTree::current(&map_tree).len(), 2);
                steps += 1;
                assert!(steps < 128, "fixed distinct map shrink must terminate");
            }
            assert!(!proptest::strategy::ValueTree::complicate(&mut map_tree));
            let mut empty_map_tree = proptest::strategy::Strategy::new_tree(
                &bounded_map_strategy::<u8, u16>(0, 0),
                &mut runner,
            )
            .unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&empty_map_tree).len(), 0);
            assert!(!proptest::strategy::ValueTree::simplify(&mut empty_map_tree));
            let inverted = bounded_map_strategy::<u8, u16>(2, 1);
            let err = inverted.new_tree(&mut runner).err().unwrap();
            assert_eq!(err.message(), "empty map length interval");

            let mut panel = TestRunner::new(Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Includes both byte key endpoints and repeated values.
                rng_seed: RngSeed::Fixed(118),
                ..cfg()
            });
            let byte_keys = bounded_map_strategy::<u8, u16>(0, 3);
            let byte_values = bounded_map_strategy::<u16, u8>(2, 4);
            let mut keys = BTreeSet::new();
            let mut key_lengths = BTreeSet::new();
            let mut value_lengths = BTreeSet::new();
            let mut repeated_value = false;
            for _ in 0..1024 {
                let by_byte = byte_keys.new_tree(&mut panel).unwrap().current();
                let to_byte = byte_values.new_tree(&mut panel).unwrap().current();
                let both = strat_bool.new_tree(&mut panel).unwrap().current();
                assert_eq!(both.len(), 2);
                key_lengths.insert(by_byte.len());
                value_lengths.insert(to_byte.len());
                keys.extend(by_byte.into_keys());
                let distinct: BTreeSet<_> = to_byte.values().collect();
                repeated_value |= distinct.len() < to_byte.len();
            }
            assert_eq!(key_lengths, BTreeSet::from([0, 1, 2, 3]));
            assert_eq!(value_lengths, BTreeSet::from([2, 3, 4]));
            assert!(keys.contains(&u8::MIN));
            assert!(keys.contains(&u8::MAX));
            assert!(repeated_value);
            // Uninhabited min_len > carrier cardinality must reject instead of violating min_len.
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &bounded_map_strategy::<bool, u8>(3, 3),
                    &mut runner
                )
                .is_err()
            );
        }

        #[test]
        fn max_zero_collections_skip_child_strategy_setup() {
            use crate::kernel::DomainType;

            static CHILD_SETUPS: core::sync::atomic::AtomicUsize =
                core::sync::atomic::AtomicUsize::new(0);
            #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
            struct CountingKey(u8);
            impl crate::kernel::ValueSeal for CountingKey {}
            impl crate::kernel::Value for CountingKey {}
            impl proptest::arbitrary::Arbitrary for CountingKey {
                type Parameters = ();
                type Strategy = proptest::strategy::BoxedStrategy<Self>;
                fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
                    CHILD_SETUPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                    proptest::strategy::Strategy::boxed(proptest::strategy::Just(Self(0)))
                }
            }
            type EmptyDistinctDom = super::super::test_support::TestDom<
                alloc::vec::Vec<CountingKey>,
                crate::composition::And<
                    crate::primitive::LenItems<0, 0>,
                    crate::primitive::Distinct,
                >,
                super::super::test_support::OpaqueSchema,
            >;
            fn counting_key_id(k: &CountingKey) -> &u8 {
                &k.0
            }

            let mut runner = TestRunner::new(Config {
                cases: 8,
                failure_persistence: None,
                ..Config::default()
            });
            CHILD_SETUPS.store(0, core::sync::atomic::Ordering::SeqCst);
            let empty_map_strat = bounded_map_strategy::<CountingKey, CountingKey>(0, 0);
            let empty_vec_strat = super::super::bounded_vec_strategy::<CountingKey>(0, 0);
            let empty_ref_vec_strat =
                <alloc::vec::Vec<CountingKey> as super::super::RefinedSample>::refined_strategy::<
                    crate::composition::And<
                        crate::primitive::LenItems<0, 0>,
                        crate::primitive::Distinct,
                    >,
                >();
            let empty_dist_strat =
                super::super::vec_distinct_domain_strategy::<EmptyDistinctDom, CountingKey>(0, 0);
            assert_eq!(*counting_key_id(&CountingKey(7)), 7);
            let empty_dist_by_strat = super::super::vec_distinct_by_domain_strategy::<
                EmptyDistinctDom,
                CountingKey,
                _,
                _,
            >(0, 0, counting_key_id);
            assert_eq!(CHILD_SETUPS.load(core::sync::atomic::Ordering::SeqCst), 0);
            let mut m_tree =
                proptest::strategy::Strategy::new_tree(&empty_map_strat, &mut runner).unwrap();
            assert!(proptest::strategy::ValueTree::current(&m_tree).is_empty());
            assert!(!proptest::strategy::ValueTree::simplify(&mut m_tree));
            let v_tree =
                proptest::strategy::Strategy::new_tree(&empty_vec_strat, &mut runner).unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&v_tree).len(), 0);
            let rv_tree =
                proptest::strategy::Strategy::new_tree(&empty_ref_vec_strat, &mut runner).unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&rv_tree).as_inner().len(), 0);
            let dist_tree =
                proptest::strategy::Strategy::new_tree(&empty_dist_strat, &mut runner).unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&dist_tree).as_inner().len(), 0);
            let by_tree =
                proptest::strategy::Strategy::new_tree(&empty_dist_by_strat, &mut runner).unwrap();
            assert_eq!(proptest::strategy::ValueTree::current(&by_tree).as_inner().len(), 0);
            assert_eq!(CHILD_SETUPS.load(core::sync::atomic::Ordering::SeqCst), 0);

            // Positive control: `max_len == 1` builds both key and value strategies once.
            let pos_map = bounded_map_strategy::<CountingKey, CountingKey>(1, 1);
            assert_eq!(CHILD_SETUPS.load(core::sync::atomic::Ordering::SeqCst), 0);
            let pos_tree = proptest::strategy::Strategy::new_tree(&pos_map, &mut runner).unwrap();
            assert_eq!(CHILD_SETUPS.load(core::sync::atomic::Ordering::SeqCst), 2);
            assert_eq!(proptest::strategy::ValueTree::current(&pos_tree).len(), 1);
        }

        #[test]
        fn shrinks_maps_and_skips_duplicate_key_payload_draws() {
            let mut runner = TestRunner::new(Config {
                cases: 16,
                failure_persistence: None,
                ..Config::default()
            });
            let mut shrink_map = super::super::DistinctMapTree::new(
                alloc::vec![
                    (
                        alloc::boxed::Box::new(proptest::strategy::Just(1_u16)),
                        alloc::boxed::Box::new(proptest::num::u8::BinarySearch::new(10)),
                    ),
                    (
                        alloc::boxed::Box::new(proptest::strategy::Just(2_u16)),
                        alloc::boxed::Box::new(proptest::num::u8::BinarySearch::new(55)),
                    ),
                ],
                1,
            );
            assert!(proptest::strategy::ValueTree::simplify(&mut shrink_map));
            assert_eq!(proptest::strategy::ValueTree::current(&shrink_map).len(), 1);
            assert!(proptest::strategy::ValueTree::current(&shrink_map).contains_key(&2));
            assert!(proptest::strategy::ValueTree::complicate(&mut shrink_map));
            assert_eq!(proptest::strategy::ValueTree::current(&shrink_map).len(), 2);
            assert!(!proptest::strategy::ValueTree::complicate(&mut shrink_map));
            // Next simplify tries removing key 2 (monotonic, never repeats key 1!):
            assert!(proptest::strategy::ValueTree::simplify(&mut shrink_map));
            assert!(proptest::strategy::ValueTree::current(&shrink_map).contains_key(&1));
            assert!(!proptest::strategy::ValueTree::current(&shrink_map).contains_key(&2));
            // Phase 2 simplifies value 10 -> 5 and supports complicate():
            assert!(proptest::strategy::ValueTree::simplify(&mut shrink_map));
            assert_eq!(proptest::strategy::ValueTree::current(&shrink_map)[&1], 5);
            assert!(proptest::strategy::ValueTree::complicate(&mut shrink_map));
            assert!(proptest::strategy::ValueTree::current(&shrink_map)[&1] > 5);
            while proptest::strategy::ValueTree::simplify(&mut shrink_map) {}
            assert_eq!(proptest::strategy::ValueTree::current(&shrink_map)[&1], 6);
            // Duplicate keys must not draw payload values beyond the unique keys kept.
            let val_draws = alloc::rc::Rc::new(core::cell::Cell::new(0_usize));
            let val_draws_c = alloc::rc::Rc::clone(&val_draws);
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &super::super::DistinctMapStrategy {
                        len_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            2_usize,
                        )),
                        key_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            0_u16,
                        )),
                        val_strat: proptest::strategy::Strategy::boxed(
                            proptest::strategy::Strategy::prop_flat_map(
                                proptest::strategy::Just(0_u8),
                                move |v| {
                                    val_draws_c.set(val_draws_c.get() + 1);
                                    proptest::strategy::Just(v)
                                },
                            ),
                        ),
                        min_len: 0,
                    },
                    &mut runner,
                )
                .is_ok()
            );
            assert_eq!(val_draws.get(), 1);
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &super::super::DistinctMapStrategy {
                        len_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            1_usize,
                        )),
                        key_strat: super::super::rejecting_strategy::<u16>("fail key"),
                        val_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            0_u8,
                        )),
                        min_len: 0,
                    },
                    &mut runner,
                )
                .is_err()
            );
            assert!(
                proptest::strategy::Strategy::new_tree(
                    &super::super::DistinctMapStrategy {
                        len_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            1_usize,
                        )),
                        key_strat: proptest::strategy::Strategy::boxed(proptest::strategy::Just(
                            0_u16,
                        )),
                        val_strat: super::super::rejecting_strategy::<u8>("fail val"),
                        min_len: 0,
                    },
                    &mut runner,
                )
                .is_err()
            );
        }
    }

    mod map_domain_strategy {
        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};

        use super::super::test_support::MapDom;
        use super::super::{bounded_map_strategy, map_domain_strategy};
        use crate::kernel::DomainType;

        #[test]
        fn generates_admissible_map_domains() {
            let config = Config {
                rng_algorithm: RngAlgorithm::ChaCha,
                // Covers all lengths, both byte key endpoints and a collision.
                rng_seed: RngSeed::Fixed(6981),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let mut raw_runner = TestRunner::new(config.clone());
            let mut runner = TestRunner::new(config);
            let raw = bounded_map_strategy::<u8, u16>(1, 3);
            let wrapped = map_domain_strategy::<MapDom, u8, u16>(1, 3);
            let mut lengths = BTreeSet::new();
            let mut keys = BTreeSet::new();
            for _ in 0..8 {
                // Every raw map is admissible, so wrapping must preserve every entry.
                let expected = raw.new_tree(&mut raw_runner).unwrap().current();
                let sample = wrapped.new_tree(&mut runner).unwrap().current();
                let map = sample.as_inner();
                assert_eq!(map, &expected);
                lengths.insert(map.len());
                keys.extend(map.keys().copied());
            }
            assert_eq!(lengths, BTreeSet::from([1, 2, 3]));
            assert!(keys.contains(&u8::MIN));
            assert!(keys.contains(&u8::MAX));
        }
    }

    mod char_set {
        pub mod arbitrary {
            pub mod arbitrary_with {
                use proptest::arbitrary::Arbitrary;
                use proptest::test_runner::{Config, TestRunner};

                use crate::algebra::CharSet;

                #[test]
                fn generates_valid_char_sets_across_presets_literals_and_masks() {
                    let cfg = Config { cases: 64, failure_persistence: None, ..Config::default() };
                    TestRunner::new(cfg)
                        .run(&CharSet::arbitrary_with(()), |cs| {
                            assert_eq!(cs.is_empty(), cs.ascii_mask == 0 && !cs.allow_non_ascii);
                            Ok(())
                        })
                        .unwrap();
                }
            }
        }
    }

    mod schema {
        pub mod arbitrary {
            pub mod arbitrary_with {
                use proptest::arbitrary::Arbitrary;
                use proptest::test_runner::{Config, TestRunner};

                use crate::algebra::Schema;

                #[test]
                fn duplicate_labels_do_not_change_membership() {
                    let schema =
                        Schema::ClosedSet { variants: alloc::vec!["a", "a"], opaque: false };
                    assert!(schema.denotes_str("a"));
                    assert!(!schema.denotes_str("b"));
                }

                #[test]
                fn generates_well_formed_schemas_across_all_variants() {
                    use core::cell::Cell;
                    use proptest::test_runner::{RngAlgorithm, RngSeed};

                    let labels = ["a", "b", "c", "free", "pro", "enterprise"];
                    let saw_multiple = Cell::new(false);
                    let saw_shuffle = Cell::new(false);
                    let cfg = Config {
                        rng_algorithm: RngAlgorithm::ChaCha,
                        // Includes a closed set with several labels out of order.
                        rng_seed: RngSeed::Fixed(7),
                        cases: 128,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    TestRunner::new(cfg)
                        .run(&Schema::arbitrary_with(()), |schema| {
                            if let Schema::ClosedSet { variants, .. } = &schema {
                                saw_multiple.set(saw_multiple.get() | (variants.len() > 1));
                                let positions = variants
                                    .iter()
                                    .map(|v| labels.iter().position(|label| label == v).unwrap());
                                saw_shuffle.set(saw_shuffle.get() | !positions.is_sorted());
                                for (i, label) in variants.iter().enumerate() {
                                    assert!(!variants[..i].contains(label));
                                }
                            }
                            assert_eq!(schema.intersect(&Schema::Opaque), schema);
                            Ok(())
                        })
                        .unwrap();
                    assert!(saw_multiple.get());
                    assert!(saw_shuffle.get());
                }
            }
        }
    }

    mod total_map {
        pub mod arbitrary {
            pub mod arbitrary_with {
                #[test]
                fn samples_ordered_slots() {
                    super::super::super::super::test_support::sampling::ordered_slots(818_491);
                }

                use proptest::arbitrary::Arbitrary;
                use proptest::test_runner::{Config, TestRunner};

                use super::super::super::super::test_support::TestTier;
                use crate::primitive::TotalMap;

                #[test]
                fn generates_complete_total_maps_for_closed_set() {
                    let cfg = Config { cases: 32, failure_persistence: None, ..Config::default() };
                    TestRunner::new(cfg)
                        .run(&TotalMap::<TestTier, u16>::arbitrary_with(()), |map| {
                            assert_eq!(map.get(TestTier::Free), &map[TestTier::Free]);
                            assert_eq!(map.get(TestTier::Pro), &map[TestTier::Pro]);
                            Ok(())
                        })
                        .unwrap();
                }
            }
        }
    }

    mod vec {
        pub mod refined_sample {
            pub mod refined_strategy {
                use alloc::vec::Vec;

                use proptest::test_runner::{Config, TestRunner};

                use super::super::super::super::RefinedSample;
                use crate::algebra::{PredicateSchema, Schema};
                use crate::kernel::Predicate;
                use crate::primitive::{
                    Distinct, DistinctBy, DistinctChecker, DuplicateError, LenItems,
                    check_distinct_by,
                };

                #[test]
                fn rejects_unattainable_distinct_counts() {
                    use crate::boundary::testing::test_support::sampling;

                    sampling::single(818_492);
                    sampling::single(818_493);
                    sampling::single(818_491);
                }

                #[test]
                fn checks_distinct_projections_across_prefixes() {
                    use crate::boundary::testing::test_support::sampling;

                    sampling::pairs();
                    sampling::prefix(818_492);
                    sampling::prefix(818_493);
                    sampling::prefix(818_491);
                }

                struct U8Key;
                impl DistinctChecker<u8> for U8Key {
                    fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
                        check_distinct_by(items, |x| x)
                    }
                }

                struct OpaqueVecPred;
                impl Predicate<Vec<u8>> for OpaqueVecPred {
                    type Error = ();
                    fn check(_value: &Vec<u8>) -> Result<(), ()> {
                        Ok(())
                    }
                }
                impl PredicateSchema<Vec<u8>> for OpaqueVecPred {
                    fn schema() -> Schema {
                        Schema::Opaque
                    }
                }

                #[test]
                fn generates_admissible_refined_vecs_for_bounded_unbounded_and_opaque_schemas() {
                    let cfg =
                        || Config { cases: 16, failure_persistence: None, ..Config::default() };
                    TestRunner::new(cfg())
                        .run(&Vec::<u8>::refined_strategy::<LenItems<1, 4>>(), |v| {
                            assert!((1..=4).contains(&v.as_inner().len()));
                            Ok(())
                        })
                        .unwrap();
                    let distinct_strat = Vec::<u8>::refined_strategy::<Distinct>();
                    // Contradictory empty vec schema short-circuits with zero retries.
                    let mut zero_runner = TestRunner::new(Config {
                        cases: 1,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    let empty_err = proptest::strategy::Strategy::new_tree(
                        &Vec::<u8>::refined_strategy::<
                            crate::composition::And<LenItems<3, 4>, LenItems<0, 1>>,
                        >(),
                        &mut zero_runner,
                    )
                    .err()
                    .unwrap();
                    let zero_tree = proptest::strategy::Strategy::new_tree(
                        &Vec::<u8>::refined_strategy::<
                            crate::composition::And<LenItems<0, 0>, Distinct>,
                        >(),
                        &mut zero_runner,
                    )
                    .unwrap();
                    assert_eq!(
                        proptest::strategy::ValueTree::current(&zero_tree).as_inner().as_slice(),
                        &[] as &[u8],
                    );
                    assert_eq!(empty_err.message(), "empty vec length interval");
                    assert!(
                        alloc::format!("{distinct_strat:?}").contains("DistinctPredVecStrategy")
                    );
                    let mut refined_fixed_runner = TestRunner::new(cfg());
                    let mut refined_fixed = proptest::strategy::Strategy::new_tree(
                        &Vec::<u8>::refined_strategy::<
                            crate::composition::And<LenItems<1, 1>, Distinct>,
                        >(),
                        &mut refined_fixed_runner,
                    )
                    .unwrap();
                    while proptest::strategy::ValueTree::simplify(&mut refined_fixed) {}
                    assert_eq!(
                        proptest::strategy::ValueTree::current(&refined_fixed).as_inner(),
                        &[0]
                    );
                    TestRunner::new(cfg())
                        .run(&distinct_strat, |v| {
                            assert!(Distinct::check(v.as_inner()).is_ok());
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(
                            &Vec::<u8>::refined_strategy::<
                                crate::composition::And<Distinct, LenItems<32, 32>>,
                            >(),
                            |v| {
                                assert_eq!(v.as_inner().len(), 32);
                                assert!(Distinct::check(v.as_inner()).is_ok());
                                Ok(())
                            },
                        )
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(
                            &Vec::<u8>::refined_strategy::<
                                crate::composition::And<LenItems<32, 32>, Distinct>,
                            >(),
                            |v| {
                                assert_eq!(v.as_inner().len(), 32);
                                assert!(Distinct::check(v.as_inner()).is_ok());
                                Ok(())
                            },
                        )
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(
                            &Vec::<u8>::refined_strategy::<
                                crate::composition::And<LenItems<16, 16>, DistinctBy<U8Key>>,
                            >(),
                            |v| {
                                assert_eq!(v.as_inner().len(), 16);
                                assert!(DistinctBy::<U8Key>::check(v.as_inner()).is_ok());
                                Ok(())
                            },
                        )
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&Vec::<u8>::refined_strategy::<OpaqueVecPred>(), |v| {
                            assert!(v.as_inner().len() <= 16);
                            Ok(())
                        })
                        .unwrap();
                }

                #[test]
                fn rejects_inverted_schema_and_propagates_child_errors() {
                    let mut runner = TestRunner::new(Config {
                        cases: 16,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    assert!(
                        proptest::strategy::Strategy::new_tree(
                            &super::super::super::super::raw_vec_schema_strategy::<u8>(
                                &Schema::Seq {
                                    min_items: 2,
                                    max_items: Some(1),
                                    unique_items: true,
                                },
                                true,
                                false,
                                super::super::super::super::all_distinct_ord,
                                super::super::super::super::all_distinct_ord,
                                <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                            ),
                            &mut runner,
                        )
                        .is_err()
                    );
                    assert!(
                        proptest::strategy::Strategy::new_tree(
                            &super::super::super::super::DistinctPredVecStrategy::<u8> {
                                len_strat: proptest::strategy::Strategy::boxed(
                                    proptest::strategy::Just(2_usize),
                                ),
                                elem_strat: proptest::strategy::Strategy::boxed(
                                    proptest::strategy::Just(0_u8),
                                ),
                                min_len: 0,
                                multiple: false,
                                is_fresh: |items| items.len() <= 1,
                                is_valid: super::super::super::super::all_distinct_ord,
                                order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                            },
                            &mut runner,
                        )
                        .is_ok()
                    );
                    assert!(
                        proptest::strategy::Strategy::new_tree(
                            &super::super::super::super::DistinctPredVecStrategy::<u8> {
                                len_strat: proptest::strategy::Strategy::boxed(
                                    proptest::strategy::Just(1_usize),
                                ),
                                elem_strat: super::super::super::super::rejecting_strategy::<u8>(
                                    "fail pred child",
                                ),
                                min_len: 0,
                                multiple: false,
                                is_fresh: super::super::super::super::all_distinct_ord,
                                is_valid: super::super::super::super::all_distinct_ord,
                                order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                            },
                            &mut runner,
                        )
                        .is_err()
                    );
                }
            }
        }
    }

    mod b_tree_map {
        pub mod refined_sample {
            pub mod refined_strategy {
                use alloc::collections::BTreeMap;

                use proptest::test_runner::{Config, TestRunner};

                use super::super::super::super::RefinedSample;
                use crate::algebra::{PredicateSchema, Schema};
                use crate::kernel::Predicate;
                use crate::primitive::LenEntries;

                struct UnboundedMapPred;
                impl Predicate<BTreeMap<u16, u8>> for UnboundedMapPred {
                    type Error = ();
                    fn check(_value: &BTreeMap<u16, u8>) -> Result<(), ()> {
                        Ok(())
                    }
                }
                impl PredicateSchema<BTreeMap<u16, u8>> for UnboundedMapPred {
                    fn schema() -> Schema {
                        Schema::Map { min_entries: 1, max_entries: None }
                    }
                }

                struct OpaqueMapPred;
                impl Predicate<BTreeMap<u16, u8>> for OpaqueMapPred {
                    type Error = ();
                    fn check(_value: &BTreeMap<u16, u8>) -> Result<(), ()> {
                        Ok(())
                    }
                }
                impl PredicateSchema<BTreeMap<u16, u8>> for OpaqueMapPred {
                    fn schema() -> Schema {
                        Schema::Opaque
                    }
                }

                #[test]
                fn generates_admissible_refined_maps_for_bounded_unbounded_and_opaque_schemas() {
                    let mut zero_runner = TestRunner::new(Config {
                        cases: 1,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    let empty_err = proptest::strategy::Strategy::new_tree(
                        &BTreeMap::<u16, u8>::refined_strategy::<
                            crate::composition::And<LenEntries<3, 4>, LenEntries<0, 1>>,
                        >(),
                        &mut zero_runner,
                    )
                    .err()
                    .unwrap();
                    assert_eq!(empty_err.message(), "empty map length interval");
                    let cfg = || Config {
                        cases: 16,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    TestRunner::new(cfg())
                        .run(&BTreeMap::<u16, u8>::refined_strategy::<LenEntries<1, 4>>(), |m| {
                            assert!((1..=4).contains(&m.as_inner().len()));
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&BTreeMap::<u16, u8>::refined_strategy::<UnboundedMapPred>(), |m| {
                            assert!(!m.as_inner().is_empty());
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&BTreeMap::<u16, u8>::refined_strategy::<OpaqueMapPred>(), |m| {
                            assert!(m.as_inner().len() <= 16);
                            Ok(())
                        })
                        .unwrap();
                }
            }
        }
    }

    #[cfg(feature = "url")]
    mod url {
        pub mod refined_sample {
            pub mod refined_strategy {
                use proptest::test_runner::{Config, TestRunner};
                use url::Url;

                use super::super::super::super::RefinedSample;
                use crate::boundary::url::HttpUrl;

                #[test]
                fn generates_admissible_refined_http_urls_with_zero_rejections() {
                    let cfg = Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    };
                    TestRunner::new(cfg)
                        .run(&Url::refined_strategy::<HttpUrl>(), |u| {
                            assert!(matches!(u.as_inner().scheme(), "http" | "https"));
                            Ok(())
                        })
                        .unwrap();
                }
            }
        }
    }

    mod refined {
        pub mod arbitrary {
            pub mod arbitrary_with {
                use alloc::collections::BTreeMap;
                use alloc::string::String;
                use alloc::vec::Vec;
                use core::sync::atomic::{AtomicUsize, Ordering};

                use proptest::arbitrary::{Arbitrary, any};
                use proptest::strategy::Strategy;
                use proptest::test_runner::{Config, TestRunner};

                use crate::algebra::schema::{PredicateSchema, Schema};
                use crate::kernel::{Predicate, Refined};
                use crate::primitive::{IndexBelow, LenItems, NonEmpty, StrRule, Within};

                static SCHEMAS: AtomicUsize = AtomicUsize::new(0);

                #[derive(Debug)]
                struct Counted;

                impl<T> Predicate<T> for Counted {
                    type Error = ();

                    fn check(_: &T) -> Result<(), ()> {
                        Ok(())
                    }
                }

                impl<T> PredicateSchema<T> for Counted {
                    fn schema() -> Schema {
                        SCHEMAS.fetch_add(1, Ordering::SeqCst);
                        Schema::Opaque
                    }
                }

                #[test]
                fn computes_the_schema_once() {
                    let strategies = (
                        any::<Refined<u8, Counted>>(),
                        any::<Refined<String, Counted>>(),
                        any::<Refined<Vec<u8>, Counted>>(),
                        any::<Refined<BTreeMap<u8, u8>, Counted>>(),
                        any::<Refined<f32, Counted>>(),
                        any::<Refined<f64, Counted>>(),
                    );

                    assert!(strategies.new_tree(&mut TestRunner::deterministic()).is_ok());
                    assert_eq!(SCHEMAS.load(Ordering::SeqCst), 6);
                }

                #[test]
                fn generates_admissible_refined_values_for_all_supported_carriers() {
                    let cfg =
                        || Config { cases: 8, failure_persistence: None, ..Config::default() };
                    macro_rules! check_int {
                        ($($ty:ty),* $(,)?) => {
                            $(
                                TestRunner::new(cfg())
                                    .run(&Refined::<$ty, Within<1, 10>>::arbitrary_with(()), |v| {
                                        assert!((1..=10).contains(v.as_inner()));
                                        Ok(())
                                    })
                                    .unwrap();
                            )*
                        };
                    }
                    check_int!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);
                    TestRunner::new(cfg())
                        .run(&Refined::<usize, IndexBelow<8>>::arbitrary_with(()), |idx| {
                            assert!(*idx.as_inner() < 8);
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&Refined::<String, StrRule<NonEmpty>>::arbitrary_with(()), |s| {
                            assert_ne!(s.as_inner(), "");
                            Ok(())
                        })
                        .unwrap();
                    TestRunner::new(cfg())
                        .run(&Refined::<Vec<u8>, LenItems<1, 4>>::arbitrary_with(()), |v| {
                            assert!((1..=4).contains(&v.as_inner().len()));
                            Ok(())
                        })
                        .unwrap();
                }
            }
        }
    }

    mod model_leaf {
        use alloc::boxed::Box;

        use super::super::ModelLeaf;

        #[test]
        fn constructs_empty_values_for_box_carriers() {
            assert_eq!(<Option<u8> as ModelLeaf>::leaf(), None);
            assert_eq!(<Box<Option<u8>> as ModelLeaf>::leaf(), Box::new(None));
        }

        #[test]
        fn constructs_empty_values_for_box_slice_carriers() {
            assert!(<Box<[u8]> as ModelLeaf>::leaf().is_empty());
        }

        #[test]
        fn constructs_empty_values_for_btree_map_carriers() {
            use alloc::collections::BTreeMap;

            assert!(<BTreeMap<u8, u8> as ModelLeaf>::leaf().is_empty());
        }

        #[test]
        fn constructs_empty_values_for_btree_set_carriers() {
            use alloc::collections::BTreeSet;

            assert!(<BTreeSet<u8> as ModelLeaf>::leaf().is_empty());
        }

        #[test]
        fn constructs_empty_values_for_cow_carriers() {
            use alloc::borrow::Cow;

            assert_eq!(<Cow<'static, Option<u8>> as ModelLeaf>::leaf(), Cow::Owned(None));
        }

        #[test]
        fn constructs_empty_values_for_fixed_array_carriers() {
            assert_eq!(<[Option<u8>; 2] as ModelLeaf>::leaf(), [None, None]);
        }

        #[test]
        fn constructs_empty_values_for_vec_carriers() {
            use alloc::borrow::Cow;
            use alloc::vec::Vec;

            use super::super::TotalMap;
            use super::super::test_support::TestTier;

            assert_eq!(<Vec<u8> as ModelLeaf>::leaf(), [] as [u8; 0]);
            assert!(<Cow<'static, [u8]> as ModelLeaf>::leaf().is_empty());
            let total = <TotalMap<TestTier, Vec<u8>> as ModelLeaf>::leaf();
            assert_eq!(total.get(TestTier::Free).as_slice(), [] as [u8; 0]);
            assert_eq!(total.get(TestTier::Pro).as_slice(), [] as [u8; 0]);
        }
    }

    mod bounded_map_strategy_with {
        use alloc::boxed::Box;
        use alloc::collections::BTreeMap;

        use proptest::prelude::*;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;

        use super::super::{bounded_map_strategy_with, map_container_part};

        #[test]
        fn covers_reject_zero_bounded_and_fixed_map_plans() {
            fn key_part() -> (BoxedStrategy<u8>, Box<dyn Fn() -> bool>) {
                map_container_part(proptest::arbitrary::any::<u8>().boxed())
            }

            fn val_part() -> (BoxedStrategy<u8>, Box<dyn Fn() -> bool>) {
                map_container_part(proptest::strategy::Just(1_u8).boxed())
            }

            assert!(!key_part().1());
            assert!(!val_part().1());

            let mut rng = TestRunner::deterministic();
            assert!(
                bounded_map_strategy_with::<u8, u8>(3, 1, key_part, val_part)
                    .new_tree(&mut rng)
                    .is_err()
            );
            assert_eq!(
                bounded_map_strategy_with::<u8, u8>(0, 0, key_part, val_part)
                    .new_tree(&mut rng)
                    .unwrap()
                    .current(),
                BTreeMap::new()
            );
            let bounded = bounded_map_strategy_with::<u8, u8>(0, 2, key_part, val_part);
            let mut saw_non_empty = false;
            for _ in 0..16 {
                let drawn = bounded.new_tree(&mut rng).unwrap().current();
                assert!(drawn.len() <= 2);
                saw_non_empty |= !drawn.is_empty();
            }
            assert!(saw_non_empty);
            let fixed = bounded_map_strategy_with::<u8, u8>(1, 1, key_part, val_part);
            assert_eq!(fixed.new_tree(&mut rng).unwrap().current().len(), 1);
        }
    }

    mod lazy_result {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{
            Draw, FromTree, LazyResultStrategy, LazyStrategy, lazy_result_strategy, model_strategy,
            rejecting_strategy,
        };

        #[test]
        fn shrinks_within_arm_and_probes_leaf_when_limited() {
            let mut rng = TestRunner::deterministic();
            let lazy = LazyStrategy::new(|| proptest::strategy::Just(1_u8).boxed());
            assert_eq!(alloc::format!("{lazy:?}"), "LazyStrategy");
            assert_eq!(lazy.new_tree(&mut rng).unwrap().current(), 1);

            // Exercise both Ok and Err arms through `lazy_result_strategy` with
            // shrinkable payloads, pinning `simplify`, `complicate`, and full
            // `simplify` exhaustion without switching arms.
            let res_s = lazy_result_strategy(
                || FromTree(proptest::num::u8::BinarySearch::new(10)).boxed(),
                || FromTree(proptest::num::u8::BinarySearch::new(10)).boxed(),
            );
            let mut saw_ok = false;
            let mut saw_err = false;
            for _ in 0..64 {
                let mut tree = res_s.new_tree(&mut rng).unwrap();
                if tree.current().is_ok() {
                    assert_eq!(tree.current(), Ok(10));
                    assert!(tree.simplify());
                    assert_eq!(tree.current(), Ok(5));
                    assert!(tree.complicate());
                    assert_eq!(tree.current(), Ok(8));
                    let mut steps = 0_usize;
                    while tree.simplify() {
                        steps += 1;
                        assert!(steps <= 16);
                        assert!(tree.current().is_ok());
                    }
                    assert!(steps > 0);
                    assert!(tree.current().is_ok());
                    saw_ok = true;
                } else {
                    assert_eq!(tree.current(), Err(10));
                    assert!(tree.simplify());
                    assert_eq!(tree.current(), Err(5));
                    assert!(tree.complicate());
                    assert_eq!(tree.current(), Err(8));
                    let mut steps = 0_usize;
                    while tree.simplify() {
                        steps += 1;
                        assert!(steps <= 16);
                        assert!(tree.current().is_err());
                    }
                    assert!(steps > 0);
                    assert!(tree.current().is_err());
                    saw_err = true;
                }
            }
            assert!(saw_ok);
            assert!(saw_err);

            // Non-limited draw inside an active `Draw` frame (depth 1 -> limited = false).
            let tid = core::any::TypeId::of::<u8>();
            let _d0 = Draw::enter(&rng, tid, "u8").unwrap();
            let _d1 = Draw::enter(&rng, tid, "u8").unwrap();
            let plain_boxed = LazyResultStrategy {
                ok: proptest::strategy::Just(1_u8).boxed(),
                err: proptest::strategy::Just(2_u8).boxed(),
            };
            let _ = plain_boxed.new_tree(&mut rng).unwrap().current();

            // Limited draw at depth 4 probes leaf arm and covers all paths on one
            // `<BoxedStrategy<u8>, BoxedStrategy<u8>>` monomorphization.
            let _d2 = Draw::enter(&rng, tid, "u8").unwrap();
            let _d3 = Draw::enter(&rng, tid, "u8").unwrap();
            let _d4 = Draw::enter(&rng, tid, "u8").unwrap();

            // Non-recursive distinct model inside probe succeeds (`depth == 0 && probing`).
            let other_model = model_strategy(proptest::strategy::Just(9_u16));
            let other_in_probe = LazyResultStrategy {
                ok: other_model.prop_map(|_| 9_u8).boxed(),
                err: proptest::strategy::Just(2_u8).boxed(),
            };
            let _ = other_in_probe.new_tree(&mut rng).unwrap().current();

            // Both arms non-recursive -> succeeds immediately.
            let _ = plain_boxed.new_tree(&mut rng).unwrap().current();

            // One recursive arm + one leaf arm -> always selects the leaf arm at limit.
            let rec_arm = model_strategy(proptest::strategy::Just(0_u8));
            let one_leaf = LazyResultStrategy {
                ok: rec_arm.clone(),
                err: proptest::strategy::Just(7_u8).boxed(),
            };
            for _ in 0..32 {
                assert_eq!(one_leaf.new_tree(&mut rng).unwrap().current(), Err(7_u8));
            }

            // Both arms recursive -> falls back past probe and succeeds on single-level inner draw.
            let both_rec = LazyResultStrategy { ok: rec_arm.clone(), err: rec_arm.clone() };
            assert!(both_rec.new_tree(&mut rng).is_ok());

            // Non-probe error on primary or fallback arm propagates directly.
            let fail_both = LazyResultStrategy {
                ok: rejecting_strategy::<u8>("fail-a"),
                err: rejecting_strategy::<u8>("fail-b"),
            };
            assert!(fail_both.new_tree(&mut rng).is_err());

            let fail_fallback =
                LazyResultStrategy { ok: rec_arm, err: rejecting_strategy::<u8>("fail-other") };
            for _ in 0..32 {
                assert!(fail_fallback.new_tree(&mut rng).is_err());
            }
        }
    }

    mod lazy_any {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::lazy_any;

        #[test]
        fn draws_arbitrary_value_lazily() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_any::<u8>();
            let _val = strategy.new_tree(&mut rng).unwrap().current();
            drop(strategy);
        }
    }

    mod lazy_array {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{FromTree, LazyArrayStrategy, lazy_array_strategy, rejecting_strategy};

        #[test]
        fn draws_shrinks_and_propagates_item_errors() {
            let mut rng = TestRunner::deterministic();
            let lazy_arr = lazy_array_strategy::<u8, 2>(|| proptest::strategy::Just(3_u8).boxed());
            assert_eq!(lazy_arr.new_tree(&mut rng).unwrap().current(), [3, 3]);

            let arr_s =
                LazyArrayStrategy::<_, 2>(FromTree(proptest::num::u8::BinarySearch::new(10)));
            let mut tree = arr_s.new_tree(&mut rng).unwrap();
            let [orig_a, orig_b] = tree.current();
            assert!(!tree.complicate());
            assert!(tree.simplify());
            assert!(tree.current()[0] < orig_a);
            assert!(tree.complicate());
            while tree.complicate() {}
            assert_eq!(tree.current(), [orig_a, orig_b]);
            while tree.simplify() {}
            assert_eq!(tree.current(), [orig_a, 0]);
            assert!(!tree.simplify());
            assert!(!tree.complicate());

            let mut full = arr_s.new_tree(&mut rng).unwrap();
            while full.simplify() {}
            assert_eq!(full.current(), [0, 0]);

            let ok_arr = LazyArrayStrategy::<_, 2>(proptest::strategy::Just(7_u8).boxed());
            assert_eq!(ok_arr.new_tree(&mut rng).unwrap().current(), [7, 7]);
            let fail_arr = LazyArrayStrategy::<_, 2>(rejecting_strategy::<u8>("no item"));
            assert!(fail_arr.new_tree(&mut rng).is_err());
        }
    }

    mod lazy_box {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{lazy_any, lazy_box_strategy};

        #[test]
        fn draws_boxed_value_lazily() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_box_strategy(lazy_any::<u8>);
            let val = strategy.new_tree(&mut rng).unwrap().current();
            drop(val);
            drop(strategy);
        }
    }

    mod lazy_cow {
        use alloc::borrow::Cow;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{lazy_any, lazy_cow_strategy};

        #[test]
        fn draws_owned_cow_value_lazily() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_cow_strategy::<u8>(lazy_any::<u8>);
            let _val: Cow<'static, u8> = strategy.new_tree(&mut rng).unwrap().current();
            drop(strategy);
        }
    }

    mod lazy_map {
        use alloc::collections::BTreeMap;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{Draw, lazy_any, lazy_map_strategy, unconstrained_map_len_strategy};

        #[test]
        fn draws_honors_size_range_and_collapses_at_limit() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_map_strategy(lazy_any::<u8>, lazy_any::<u8>);
            let val = strategy.new_tree(&mut rng).unwrap().current();
            drop(val);

            let max_default = proptest::collection::SizeRange::default().end_incl();
            let u8_len = unconstrained_map_len_strategy(false);
            let bool_len = unconstrained_map_len_strategy(true);
            for _ in 0..16 {
                assert!(u8_len.new_tree(&mut rng).unwrap().current() <= max_default);
                assert!(bool_len.new_tree(&mut rng).unwrap().current() <= max_default.min(2));
            }

            let id = core::any::TypeId::of::<u8>();
            let _g1 = Draw::enter(&rng, id, "u8").unwrap();
            let _g2 = Draw::enter(&rng, id, "u8").unwrap();
            let _g3 = Draw::enter(&rng, id, "u8").unwrap();
            let _g4 = Draw::enter(&rng, id, "u8").unwrap();
            let _g5 = Draw::enter(&rng, id, "u8").unwrap();
            assert_eq!(strategy.new_tree(&mut rng).unwrap().current(), BTreeMap::<u8, u8>::new());
        }
    }

    mod lazy_option {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{Draw, lazy_any, lazy_option_strategy};

        #[test]
        fn draws_and_collapses_to_none_at_limit() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_option_strategy(lazy_any::<u8>);
            let _val = strategy.new_tree(&mut rng).unwrap().current();

            let id = core::any::TypeId::of::<u8>();
            let _g1 = Draw::enter(&rng, id, "u8").unwrap();
            let _g2 = Draw::enter(&rng, id, "u8").unwrap();
            let _g3 = Draw::enter(&rng, id, "u8").unwrap();
            let _g4 = Draw::enter(&rng, id, "u8").unwrap();
            let _g5 = Draw::enter(&rng, id, "u8").unwrap();
            assert_eq!(strategy.new_tree(&mut rng).unwrap().current(), None);
        }
    }

    mod lazy_set {
        use alloc::collections::BTreeSet;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{Draw, lazy_any, lazy_set_strategy};

        #[test]
        fn draws_and_collapses_to_empty_set_at_limit() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_set_strategy(lazy_any::<u8>);
            let val = strategy.new_tree(&mut rng).unwrap().current();
            drop(val);

            let id = core::any::TypeId::of::<u8>();
            let _g1 = Draw::enter(&rng, id, "u8").unwrap();
            let _g2 = Draw::enter(&rng, id, "u8").unwrap();
            let _g3 = Draw::enter(&rng, id, "u8").unwrap();
            let _g4 = Draw::enter(&rng, id, "u8").unwrap();
            let _g5 = Draw::enter(&rng, id, "u8").unwrap();
            assert_eq!(strategy.new_tree(&mut rng).unwrap().current(), BTreeSet::<u8>::new());
        }
    }

    mod lazy_total_map {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::test_support::TestTier;
        use super::super::{lazy_any, lazy_total_map_strategy};

        #[test]
        fn draws_total_map_values_lazily() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_total_map_strategy::<TestTier, u8>(lazy_any::<u8>);
            let val = strategy.new_tree(&mut rng).unwrap().current();
            drop(val);
            drop(strategy);
        }
    }

    mod lazy_vec {
        use alloc::borrow::Cow;
        use alloc::vec::Vec;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{Draw, lazy_any, lazy_cow_strategy, lazy_vec_strategy};

        #[test]
        fn draws_and_collapses_to_empty_vec_at_limit() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_vec_strategy(lazy_any::<u8>);
            let val = strategy.new_tree(&mut rng).unwrap().current();
            drop(val);

            let cow_s = lazy_cow_strategy::<[u8]>(|| lazy_vec_strategy(lazy_any::<u8>));
            let cow_val = cow_s.new_tree(&mut rng).unwrap().current();
            drop(cow_val);

            let id = core::any::TypeId::of::<u8>();
            let _g1 = Draw::enter(&rng, id, "u8").unwrap();
            let _g2 = Draw::enter(&rng, id, "u8").unwrap();
            let _g3 = Draw::enter(&rng, id, "u8").unwrap();
            let _g4 = Draw::enter(&rng, id, "u8").unwrap();
            let _g5 = Draw::enter(&rng, id, "u8").unwrap();
            assert_eq!(strategy.new_tree(&mut rng).unwrap().current(), Vec::<u8>::new());
            let cow_empty: Cow<'static, [u8]> = cow_s.new_tree(&mut rng).unwrap().current();
            assert!(cow_empty.is_empty());
        }
    }

    mod lazy_box_slice {
        use alloc::boxed::Box;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::{Draw, lazy_any, lazy_box_slice_strategy};

        #[test]
        fn draws_and_collapses_to_empty_box_slice_at_limit() {
            let mut rng = TestRunner::deterministic();
            let strategy = lazy_box_slice_strategy(lazy_any::<u8>);
            let val = strategy.new_tree(&mut rng).unwrap().current();
            drop(val);

            let id = core::any::TypeId::of::<u8>();
            let _g1 = Draw::enter(&rng, id, "u8").unwrap();
            let _g2 = Draw::enter(&rng, id, "u8").unwrap();
            let _g3 = Draw::enter(&rng, id, "u8").unwrap();
            let _g4 = Draw::enter(&rng, id, "u8").unwrap();
            let _g5 = Draw::enter(&rng, id, "u8").unwrap();
            assert_eq!(strategy.new_tree(&mut rng).unwrap().current(), Box::<[u8]>::default());
        }
    }

    mod recursive_field {
        use alloc::boxed::Box;
        use alloc::string::String;
        use core::marker::PhantomData;
        use core::num::{
            NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
            NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
        };
        use core::time::Duration;

        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        use super::super::RecursiveField;
        use crate::kernel::Refined;
        use crate::primitive::Within;

        fn draw_once<T: RecursiveField>(rng: &mut TestRunner) {
            drop(T::recursive_strategy().new_tree(rng).unwrap().current());
        }

        #[test]
        fn builds_and_draws_primitive_recursive_field_impls() {
            let mut rng = TestRunner::deterministic();
            assert!(!u8::is_known_empty());
            assert!(!Refined::<u8, Within<1, 5>>::is_known_empty());

            draw_once::<()>(&mut rng);
            draw_once::<bool>(&mut rng);
            draw_once::<i8>(&mut rng);
            draw_once::<i16>(&mut rng);
            draw_once::<i32>(&mut rng);
            draw_once::<i64>(&mut rng);
            draw_once::<i128>(&mut rng);
            draw_once::<isize>(&mut rng);
            draw_once::<u8>(&mut rng);
            draw_once::<u16>(&mut rng);
            draw_once::<u32>(&mut rng);
            draw_once::<u64>(&mut rng);
            draw_once::<u128>(&mut rng);
            draw_once::<usize>(&mut rng);
            draw_once::<NonZeroI8>(&mut rng);
            draw_once::<NonZeroI16>(&mut rng);
            draw_once::<NonZeroI32>(&mut rng);
            draw_once::<NonZeroI64>(&mut rng);
            draw_once::<NonZeroI128>(&mut rng);
            draw_once::<NonZeroIsize>(&mut rng);
            draw_once::<NonZeroU8>(&mut rng);
            draw_once::<NonZeroU16>(&mut rng);
            draw_once::<NonZeroU32>(&mut rng);
            draw_once::<NonZeroU64>(&mut rng);
            draw_once::<NonZeroU128>(&mut rng);
            draw_once::<NonZeroUsize>(&mut rng);
            draw_once::<char>(&mut rng);
            draw_once::<f32>(&mut rng);
            draw_once::<f64>(&mut rng);
            draw_once::<String>(&mut rng);
            draw_once::<Duration>(&mut rng);
            draw_once::<Box<str>>(&mut rng);
            draw_once::<PhantomData<u8>>(&mut rng);
            draw_once::<Refined<u8, Within<1, 5>>>(&mut rng);
        }

        #[test]
        fn builds_and_draws_array_recursive_field_impl() {
            let mut rng = TestRunner::deterministic();
            draw_once::<[u8; 2]>(&mut rng);
        }

        #[test]
        fn builds_and_draws_map_recursive_field_impls() {
            use alloc::collections::BTreeMap;

            use super::super::TotalMap;
            use super::super::test_support::TestTier;

            let mut rng = TestRunner::deterministic();
            draw_once::<BTreeMap<u8, u8>>(&mut rng);
            draw_once::<BTreeMap<bool, u8>>(&mut rng);
            draw_once::<TotalMap<TestTier, u8>>(&mut rng);
        }

        #[test]
        fn builds_and_draws_option_recursive_field_impl() {
            let mut rng = TestRunner::deterministic();
            draw_once::<Option<u8>>(&mut rng);
        }

        #[test]
        fn builds_and_draws_result_recursive_field_impl() {
            let mut rng = TestRunner::deterministic();
            draw_once::<Result<u8, u8>>(&mut rng);
        }

        #[test]
        fn builds_and_draws_set_recursive_field_impl() {
            use alloc::collections::BTreeSet;

            let mut rng = TestRunner::deterministic();
            draw_once::<BTreeSet<u8>>(&mut rng);
            draw_once::<BTreeSet<bool>>(&mut rng);
        }

        #[test]
        fn builds_and_draws_smart_pointer_recursive_field_impls() {
            use alloc::borrow::Cow;

            let mut rng = TestRunner::deterministic();
            draw_once::<Box<u8>>(&mut rng);
            draw_once::<Box<[u8]>>(&mut rng);
            draw_once::<Cow<'static, str>>(&mut rng);
            draw_once::<Cow<'static, u8>>(&mut rng);
            draw_once::<Result<Cow<'static, u8>, Box<u8>>>(&mut rng);
        }

        #[test]
        fn builds_and_draws_tuple_recursive_field_impls() {
            let mut rng = TestRunner::deterministic();
            draw_once::<(u8, u8)>(&mut rng);
            draw_once::<(u8, u8, u8)>(&mut rng);
            draw_once::<(u8, u8, u8, u8)>(&mut rng);
            draw_once::<(u8, u8, u8, u8, u8)>(&mut rng);
            draw_once::<(u8, u8, u8, u8, u8, u8)>(&mut rng);
            draw_once::<(u8, u8, u8, u8, u8, u8, u8)>(&mut rng);
            draw_once::<(u8, u8, u8, u8, u8, u8, u8, u8)>(&mut rng);
        }

        #[test]
        fn builds_and_draws_vec_recursive_field_impl() {
            use alloc::borrow::Cow;
            use alloc::vec::Vec;

            let mut rng = TestRunner::deterministic();
            draw_once::<Vec<u8>>(&mut rng);
            draw_once::<Cow<'static, [u8]>>(&mut rng);
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        struct PlainArb(u8);

        impl proptest::arbitrary::Arbitrary for PlainArb {
            type Parameters = ();
            type Strategy = proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with((): ()) -> Self::Strategy {
                use proptest::strategy::Strategy as _;
                proptest::arbitrary::any::<u8>().prop_map(Self).boxed()
            }
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        struct LeafArb(u8);

        impl proptest::arbitrary::Arbitrary for LeafArb {
            type Parameters = ();
            type Strategy = proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with((): ()) -> Self::Strategy {
                use proptest::strategy::Strategy as _;
                proptest::arbitrary::any::<u8>().prop_map(Self).boxed()
            }
        }

        impl super::super::ModelLeaf for LeafArb {
            fn leaf() -> Self {
                Self(0)
            }
        }

        #[test]
        fn sequence_projections_build_leaf_and_fallback_strategies() {
            use alloc::vec::Vec;

            use proptest::strategy::BoxedStrategy;

            use super::super::{
                Draw, FieldLeaf, ModelField, field_bounded_vec, field_bounded_vec_on,
                field_item_part, field_item_part_on, field_leaf, field_on,
            };

            struct Holder {
                vec: Vec<u8>,
            }
            fn holder_vec(h: &Holder) -> &Vec<u8> {
                &h.vec
            }
            fn draw_strat<T: core::fmt::Debug>(s: BoxedStrategy<T>, rng: &mut TestRunner) {
                drop(s.new_tree(rng).unwrap().current());
                drop(s);
            }

            let holder = Holder { vec: Vec::new() };
            assert_eq!(holder_vec(&holder).len(), 0);

            let mut rng = TestRunner::deterministic();
            let vf = ModelField::of_field(holder_vec);
            let ef = ModelField::elem(&vf);
            let (es, ee) = field_item_part(
                &field_item_part_on(&ef)[()],
                field_leaf(&field_on(&ef, FieldLeaf)[()]),
            );
            assert!(!ee());
            draw_strat(es, &mut rng);

            let leaf_f = ModelField::<LeafArb>::SELECT;
            let plain_f = ModelField::<PlainArb>::SELECT;
            draw_strat(field_leaf(&field_on(&leaf_f, FieldLeaf)[()]), &mut rng);
            let (ps, pe) = field_item_part(
                &field_item_part_on(&plain_f)[()],
                field_leaf(&field_on(&plain_f, FieldLeaf)[()]),
            );
            assert!(!pe());
            draw_strat(ps, &mut rng);

            let leaf_vec = field_bounded_vec(&field_bounded_vec_on(&leaf_f)[()], 1, 2, || {
                field_item_part(
                    &field_item_part_on(&leaf_f)[()],
                    field_leaf(&field_on(&leaf_f, FieldLeaf)[()]),
                )
            });
            assert!((1..=2).contains(&leaf_vec.new_tree(&mut rng).unwrap().current().len()));
            let plain_vec = field_bounded_vec(&field_bounded_vec_on(&plain_f)[()], 1, 2, || {
                field_item_part(
                    &field_item_part_on(&plain_f)[()],
                    field_leaf(&field_on(&plain_f, FieldLeaf)[()]),
                )
            });
            assert!((1..=2).contains(&plain_vec.new_tree(&mut rng).unwrap().current().len()));

            let tid = core::any::TypeId::of::<LeafArb>();
            let _d0 = Draw::enter(&rng, tid, "LeafArb").unwrap();
            let _d1 = Draw::enter(&rng, tid, "LeafArb").unwrap();
            let _d2 = Draw::enter(&rng, tid, "LeafArb").unwrap();
            let _d3 = Draw::enter(&rng, tid, "LeafArb").unwrap();
            let _d4 = Draw::enter(&rng, tid, "LeafArb").unwrap();
            assert_eq!(
                field_leaf(&field_on(&leaf_f, FieldLeaf)[()]).new_tree(&mut rng).unwrap().current(),
                LeafArb(0)
            );
            assert_eq!(leaf_vec.new_tree(&mut rng).unwrap().current(), [LeafArb(0)]);
        }

        #[test]
        fn map_projections_build_key_and_value_parts() {
            use alloc::collections::BTreeMap;

            use proptest::strategy::BoxedStrategy;

            use super::super::{
                FieldLeaf, ModelField, field_item_part, field_item_part_on, field_leaf, field_on,
            };

            struct MapHolder {
                map: BTreeMap<u8, PlainArb>,
            }
            fn holder_map(h: &MapHolder) -> &BTreeMap<u8, PlainArb> {
                &h.map
            }
            fn draw_strat<T: core::fmt::Debug>(s: BoxedStrategy<T>, rng: &mut TestRunner) {
                drop(s.new_tree(rng).unwrap().current());
                drop(s);
            }

            let holder = MapHolder { map: BTreeMap::new() };
            assert_eq!(holder_map(&holder).len(), 0);

            let mut rng = TestRunner::deterministic();
            let mf = ModelField::of_field(holder_map);
            let kf = ModelField::key(&mf);
            let valf = ModelField::val(&mf);
            let (ks, ke) = field_item_part(
                &field_item_part_on(&kf)[()],
                field_leaf(&field_on(&kf, FieldLeaf)[()]),
            );
            assert!(!ke());
            draw_strat(ks, &mut rng);
            let (vs, ve) = field_item_part(
                &field_item_part_on(&valf)[()],
                field_leaf(&field_on(&valf, FieldLeaf)[()]),
            );
            assert!(!ve());
            draw_strat(vs, &mut rng);
        }

        #[test]
        fn index_field_dispatch_core_exercises_all_fallback_tiers() {
            use proptest::strategy::BoxedStrategy;

            use super::super::{
                FieldLeaf, FieldTag, FieldTag2, ModelField, NoMatchField, field_leaf, field_on,
                field_run, field_run2,
            };

            struct TestTag1;
            impl FieldTag for TestTag1 {
                type Fallback = NoMatchField;
            }
            struct TestTag2;
            impl FieldTag2 for TestTag2 {}

            fn draw_strat<T: core::fmt::Debug>(s: BoxedStrategy<T>, rng: &mut TestRunner) {
                drop(s.new_tree(rng).unwrap().current());
                drop(s);
            }

            let mut rng = TestRunner::deterministic();
            let leaf_dead = |d: NoMatchField| field_leaf(&field_on(&d, FieldLeaf)[()]);
            leaf_dead(NoMatchField);
            field_leaf(&field_on(&NoMatchField, FieldLeaf)[()]);
            field_run(&field_on(&NoMatchField, TestTag1)[()], leaf_dead);
            field_run2(&field_on(&NoMatchField, TestTag2)[()], leaf_dead, leaf_dead);

            let plain = ModelField::<PlainArb>::SELECT;
            draw_strat(field_run(&field_on(&plain, TestTag1)[()], leaf_dead), &mut rng);
            draw_strat(field_run2(&field_on(&plain, TestTag2)[()], leaf_dead, leaf_dead), &mut rng);

            let leaf = ModelField::<LeafArb>::SELECT;
            draw_strat(field_run(&field_on(&leaf, TestTag1)[()], leaf_dead), &mut rng);
            draw_strat(field_run2(&field_on(&leaf, TestTag2)[()], leaf_dead, leaf_dead), &mut rng);

            let rec = ModelField::<u8>::SELECT;
            draw_strat(field_run(&field_on(&rec, TestTag1)[()], leaf_dead), &mut rng);
            draw_strat(field_run2(&field_on(&rec, TestTag2)[()], leaf_dead, leaf_dead), &mut rng);
        }

        #[test]
        fn array_field_tag_dispatches_matched_array_and_falls_back_on_mismatch() {
            use super::super::{
                FieldLeaf, FieldTagArr, ModelField, NoMatchField, field_leaf, field_on, field_run,
            };

            let mut rng = TestRunner::deterministic();
            let arr = ModelField::<[u8; 2]>::SELECT;
            let strat = field_run(&field_on(&arr, FieldTagArr)[()], |d| {
                field_leaf(&field_on(&d, FieldLeaf)[()])
            });
            let _ = strat.new_tree(&mut rng).unwrap().current();

            let dead = |d: NoMatchField| field_leaf(&field_on(&d, FieldLeaf)[()]);
            dead(NoMatchField);
            let mismatch = ModelField::<PlainArb>::SELECT;
            let fb = field_run(&field_on(&mismatch, FieldTagArr)[()], dead);
            let _ = fb.new_tree(&mut rng).unwrap().current();
        }

        #[test]
        fn map_field_tags_dispatch_btree_map_and_total_map() {
            use alloc::collections::BTreeMap;

            use super::super::test_support::TestTier;
            use super::super::{
                FieldLeaf, FieldTagMap, FieldTagTotalMap, ModelField, TotalMap, field_leaf,
                field_on, field_run, field_run2,
            };

            let mut rng = TestRunner::deterministic();
            let map = ModelField::<BTreeMap<u8, PlainArb>>::SELECT;
            let ms = field_run2(
                &field_on(&map, FieldTagMap)[()],
                |dk| field_leaf(&field_on(&dk, FieldLeaf)[()]),
                |dv| field_leaf(&field_on(&dv, FieldLeaf)[()]),
            );
            drop(ms.new_tree(&mut rng).unwrap().current());

            let total = ModelField::<TotalMap<TestTier, PlainArb>>::SELECT;
            let ts = field_run(&field_on(&total, FieldTagTotalMap)[()], |dv| {
                field_leaf(&field_on(&dv, FieldLeaf)[()])
            });
            drop(ts.new_tree(&mut rng).unwrap().current());
        }

        #[test]
        fn option_field_tag_dispatches_option_fields() {
            use super::super::{
                FieldLeaf, FieldTagOpt, ModelField, field_leaf, field_on, field_run,
            };

            let mut rng = TestRunner::deterministic();
            let opt = ModelField::<Option<PlainArb>>::SELECT;
            let strat = field_run(&field_on(&opt, FieldTagOpt)[()], |d| {
                field_leaf(&field_on(&d, FieldLeaf)[()])
            });
            let _ = strat.new_tree(&mut rng).unwrap().current();
        }

        #[test]
        fn result_field_tag_dispatches_result_fields() {
            use super::super::{
                FieldLeaf, FieldTagRes, ModelField, field_leaf, field_on, field_run2,
            };

            let mut rng = TestRunner::deterministic();
            let res = ModelField::<Result<PlainArb, u8>>::SELECT;
            let strat = field_run2(
                &field_on(&res, FieldTagRes)[()],
                |dt| field_leaf(&field_on(&dt, FieldLeaf)[()]),
                |de| field_leaf(&field_on(&de, FieldLeaf)[()]),
            );
            let mut saw_ok = false;
            let mut saw_err = false;
            for _ in 0..32 {
                match strat.new_tree(&mut rng).unwrap().current() {
                    Ok(_) => saw_ok = true,
                    Err(_) => saw_err = true,
                }
            }
            assert!(saw_ok);
            assert!(saw_err);
        }

        #[test]
        fn set_field_tag_dispatches_btree_set_fields() {
            use alloc::collections::BTreeSet;

            use super::super::{
                FieldLeaf, FieldTagSet, ModelField, field_leaf, field_on, field_run,
            };

            let mut rng = TestRunner::deterministic();
            let set = ModelField::<BTreeSet<u8>>::SELECT;
            let strat = field_run(&field_on(&set, FieldTagSet)[()], |d| {
                field_leaf(&field_on(&d, FieldLeaf)[()])
            });
            drop(strat.new_tree(&mut rng).unwrap().current());
        }

        #[test]
        fn smart_pointer_field_tags_dispatch_box_slice_cow_and_unsized_box_str() {
            use alloc::borrow::Cow;

            use super::super::{
                FieldLeaf, FieldTagBox, FieldTagBoxSlice, FieldTagCow, ModelField, NoMatchField,
                field_leaf, field_on, field_run,
            };

            let mut rng = TestRunner::deterministic();
            let bx = ModelField::<Box<PlainArb>>::SELECT;
            drop(
                field_run(&field_on(&bx, FieldTagBox)[()], |d| {
                    field_leaf(&field_on(&d, FieldLeaf)[()])
                })
                .new_tree(&mut rng)
                .unwrap()
                .current(),
            );

            let bs = ModelField::<Box<[PlainArb]>>::SELECT;
            drop(
                field_run(&field_on(&bs, FieldTagBoxSlice)[()], |d| {
                    field_leaf(&field_on(&d, FieldLeaf)[()])
                })
                .new_tree(&mut rng)
                .unwrap()
                .current(),
            );

            let cw = ModelField::<Cow<'static, str>>::SELECT;
            drop(
                field_run(&field_on(&cw, FieldTagCow)[()], |d| {
                    field_leaf(&field_on(&d, FieldLeaf)[()])
                })
                .new_tree(&mut rng)
                .unwrap()
                .current(),
            );

            // Unsized `Box<str>` misses `FieldTagBox` and derefs cleanly to `ArbRecursive`.
            let dead = |d: NoMatchField| field_leaf(&field_on(&d, FieldLeaf)[()]);
            dead(NoMatchField);
            let bstr = ModelField::<Box<str>>::SELECT;
            drop(
                field_run(&field_on(&bstr, FieldTagBox)[()], dead)
                    .new_tree(&mut rng)
                    .unwrap()
                    .current(),
            );
        }

        #[test]
        fn tuple_field_tags_dispatch_all_supported_widths() {
            use proptest::strategy::BoxedStrategy;

            use super::super::{
                FieldLeaf, FieldTagTup2, FieldTagTup3, FieldTagTup4, FieldTagTup5, FieldTagTup6,
                FieldTagTup7, FieldTagTup8, ModelField, field_leaf, field_on, field_run,
            };

            fn u(d: &ModelField<u8>) -> BoxedStrategy<u8> {
                field_leaf(&field_on(d, FieldLeaf)[()])
            }
            fn p(d: &ModelField<PlainArb>) -> BoxedStrategy<PlainArb> {
                field_leaf(&field_on(d, FieldLeaf)[()])
            }
            fn draw<T: core::fmt::Debug>(s: &BoxedStrategy<T>, rng: &mut TestRunner) {
                drop(s.new_tree(rng).unwrap().current());
            }

            let mut rng = TestRunner::deterministic();
            let t2 = ModelField::<(u8, PlainArb)>::SELECT;
            draw(&field_run(&field_on(&t2, FieldTagTup2)[()], |(a, b)| (u(&a), p(&b))), &mut rng);
            let t3 = ModelField::<(u8, u8, PlainArb)>::SELECT;
            draw(
                &field_run(&field_on(&t3, FieldTagTup3)[()], |(a, b, c)| (u(&a), u(&b), p(&c))),
                &mut rng,
            );
            let t4 = ModelField::<(u8, u8, u8, PlainArb)>::SELECT;
            draw(
                &field_run(&field_on(&t4, FieldTagTup4)[()], |(a, b, c, d)| {
                    (u(&a), u(&b), u(&c), p(&d))
                }),
                &mut rng,
            );
            let t5 = ModelField::<(u8, u8, u8, u8, PlainArb)>::SELECT;
            draw(
                &field_run(&field_on(&t5, FieldTagTup5)[()], |(a, b, c, d, e)| {
                    (u(&a), u(&b), u(&c), u(&d), p(&e))
                }),
                &mut rng,
            );
            let t6 = ModelField::<(u8, u8, u8, u8, u8, PlainArb)>::SELECT;
            draw(
                &field_run(&field_on(&t6, FieldTagTup6)[()], |(a, b, c, d, e, f)| {
                    (u(&a), u(&b), u(&c), u(&d), u(&e), p(&f))
                }),
                &mut rng,
            );
            let t7 = ModelField::<(u8, u8, u8, u8, u8, u8, PlainArb)>::SELECT;
            draw(
                &field_run(&field_on(&t7, FieldTagTup7)[()], |(a, b, c, d, e, f, g)| {
                    (u(&a), u(&b), u(&c), u(&d), u(&e), u(&f), p(&g))
                }),
                &mut rng,
            );
            let t8 = ModelField::<(u8, u8, u8, u8, u8, u8, u8, PlainArb)>::SELECT;
            draw(
                &field_run(&field_on(&t8, FieldTagTup8)[()], |(a, b, c, d, e, f, g, h)| {
                    (u(&a), u(&b), u(&c), u(&d), u(&e), u(&f), u(&g), p(&h))
                }),
                &mut rng,
            );
        }

        #[test]
        fn vec_field_tag_dispatches_vec_and_cow_slice_fields() {
            use alloc::borrow::Cow;
            use alloc::vec::Vec;

            use super::super::{
                FieldLeaf, FieldTagCow, FieldTagVec, ModelField, field_leaf, field_on, field_run,
            };

            let mut rng = TestRunner::deterministic();
            let v = ModelField::<Vec<PlainArb>>::SELECT;
            drop(
                field_run(&field_on(&v, FieldTagVec)[()], |d| {
                    field_leaf(&field_on(&d, FieldLeaf)[()])
                })
                .new_tree(&mut rng)
                .unwrap()
                .current(),
            );

            let cs = ModelField::<Cow<'static, [PlainArb]>>::SELECT;
            drop(
                field_run(&field_on(&cs, FieldTagCow)[()], |d| {
                    field_run(&field_on(&d, FieldTagVec)[()], |inner| {
                        field_leaf(&field_on(&inner, FieldLeaf)[()])
                    })
                })
                .new_tree(&mut rng)
                .unwrap()
                .current(),
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod empty_plan_strategy {
        pub mod strategy {
            pub mod new_tree {
                #[test]
                fn reports_plan_reason() {
                    use super::super::super::super::test_support::{check, methods};
                    check(
                        &proptest::sample::select(alloc::vec!["no lengths", "no keys", "empty"]),
                        |input| {
                            methods::empty_plan(input);
                            Ok(())
                        },
                    );
                }
            }
        }
    }

    mod dp_string_strategy {
        pub mod strategy {
            pub mod new_tree {
                #[test]
                fn draws_only_feasible_words() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&proptest::char::range('a', 'z'), |input| {
                        methods::words(input);
                        Ok(())
                    });
                }
            }
        }
    }

    mod dp_string_tree {
        pub mod value_tree {
            pub mod current {
                #[test]
                fn returns_visible_word() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&proptest::char::range('ê', 'ÿ'), |input| {
                        methods::word_current(input);
                        Ok(())
                    });
                }
            }

            pub mod simplify {
                #[test]
                fn shrinks_after_wide_prefix() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&proptest::char::range('ê', 'ÿ'), |input| {
                        methods::word_simplify(input);
                        Ok(())
                    });
                }
            }

            pub mod complicate {
                #[test]
                fn restores_character_once() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&proptest::char::range('ê', 'ÿ'), |input| {
                        methods::word_complicate(input);
                        Ok(())
                    });
                }
            }
        }
    }

    mod distinct_map_strategy {
        pub mod strategy {
            pub mod new_tree {
                #[test]
                fn draws_one_value_per_new_key() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(0..=u8::MAX), |input| {
                        methods::entries(input);
                        Ok(())
                    });
                }
            }
        }
    }

    mod distinct_map_tree {
        pub mod value_tree {
            pub mod current {
                #[test]
                fn omits_removed_entries() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(0..=u8::MAX), |input| {
                        methods::map_current(input);
                        Ok(())
                    });
                }
            }

            pub mod simplify {
                #[test]
                fn visits_values_even_after_key_collisions() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(0..=u8::MAX), |input| {
                        methods::map_simplify(input);
                        Ok(())
                    });
                }
            }

            pub mod complicate {
                #[test]
                fn restores_removals_keys_and_values() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(0..=u8::MAX), |input| {
                        methods::map_complicate(input);
                        Ok(())
                    });
                }
            }
        }
    }

    mod refined_strategy {
        use proptest::prelude::*;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::{
            all_distinct_ord, raw_f32_schema_strategy, raw_f64_schema_strategy,
            raw_int_schema_strategy, raw_map_schema_strategy, raw_vec_schema_strategy,
            test_support::check,
        };
        use crate::algebra::Schema;

        fn sample<T: core::fmt::Debug>(
            strategy: &BoxedStrategy<T>,
        ) -> Result<T, proptest::test_runner::Reason> {
            let mut runner = TestRunner::new(Config {
                cases: 1,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            strategy.new_tree(&mut runner).map(|tree| tree.current())
        }

        #[test]
        fn disjoint_bounds_reject_and_touching_bounds_sample_the_contact_point() {
            check(&(1_u8..=8, 1_u8..=8), |(end, gap)| {
                let int = |min, max| Schema::IntInterval { min, max };
                let float = |min, max| Schema::FloatInterval { min, max };
                let seq = |min_items, max| Schema::Seq {
                    min_items,
                    max_items: Some(max),
                    unique_items: false,
                };
                let map = |min_entries, max| Schema::Map { min_entries, max_entries: Some(max) };
                let vec_strategy = |schema: &Schema| {
                    raw_vec_schema_strategy::<u8>(
                        schema,
                        false,
                        false,
                        all_distinct_ord,
                        all_distinct_ord,
                        <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                    )
                };
                let point = f64::from(end);
                let length = usize::from(end);
                let start = end + gap;
                let bounds =
                    |left: Schema, right: Schema| [left.intersect(&right), right.intersect(&left)];
                for schema in bounds(int(0, end.into()), int(start.into(), 16)) {
                    let err = sample(&raw_int_schema_strategy::<u8>(&schema)).unwrap_err();
                    prop_assert_eq!(err.message(), "empty bounded integer interval");
                }
                for schema in bounds(float(0.0, point), float(start.into(), 16.0)) {
                    let err = sample(&raw_f32_schema_strategy(&schema)).unwrap_err();
                    prop_assert_eq!(err.message(), "empty finite f32 interval");
                    let err = sample(&raw_f64_schema_strategy(&schema)).unwrap_err();
                    prop_assert_eq!(err.message(), "empty finite f64 interval");
                }
                for schema in bounds(seq(0, length), seq(start.into(), 16)) {
                    let err = sample(&vec_strategy(&schema)).unwrap_err();
                    prop_assert_eq!(err.message(), "empty vec length interval");
                }
                for schema in bounds(map(0, length), map(start.into(), 16)) {
                    let err = sample(&raw_map_schema_strategy::<u16, u8>(&schema)).unwrap_err();
                    prop_assert_eq!(err.message(), "empty map length interval");
                }

                // Halfway between adjacent f32 values only f64 has a sample.
                let mid = point.midpoint(f64::from(f32::from_bits(f32::from(end).to_bits() + 1)));
                for schema in bounds(float(0.0, mid), float(mid, 16.0)) {
                    let err = sample(&raw_f32_schema_strategy(&schema)).unwrap_err();
                    prop_assert_eq!(err.message(), "empty finite f32 interval");
                    prop_assert_eq!(
                        sample(&raw_f64_schema_strategy(&schema)).unwrap().to_bits(),
                        mid.to_bits()
                    );
                }
                for schema in bounds(float(0.0, point), float(point, 16.0)) {
                    prop_assert_eq!(
                        sample(&raw_f32_schema_strategy(&schema)).unwrap().to_bits(),
                        f32::from(end).to_bits()
                    );
                }
                for schema in bounds(int(0, end.into()), int(end.into(), 16)) {
                    prop_assert_eq!(sample(&raw_int_schema_strategy::<u8>(&schema)).unwrap(), end);
                }
                for schema in bounds(seq(0, length), seq(length, 16)) {
                    prop_assert_eq!(sample(&vec_strategy(&schema)).unwrap().len(), length);
                }
                // Zero or one key cannot collide, regardless of the seed.
                let keys = length % 2;
                for schema in bounds(map(0, keys), map(keys, start.into())) {
                    prop_assert_eq!(
                        sample(&raw_map_schema_strategy::<u16, u8>(&schema)).unwrap().len(),
                        keys
                    );
                }
                Ok(())
            });
        }
    }

    mod int_domain_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::int_domain_strategy;
        use super::super::test_support::{DomU8, OpaqueIntU8};
        use crate::kernel::DomainType;

        #[test]
        fn sampler_preserves_nonzero_schema() {
            use super::super::test_support::{check, nonzero_start};

            check(&any::<u8>(), |seed| {
                prop_assert!(matches!(nonzero_start(seed), -5..=-1 | 1..=5));
                Ok(())
            });
        }

        #[test]
        fn sampled_values_always_satisfy_domain_invariant() {
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(4_u32..=8_u32, any::<u64>()), |(cases, seed)| {
                type HighBand = super::super::test_support::TestDom<
                    u64,
                    crate::primitive::Within<100, 200>,
                    super::super::test_support::PredSchema,
                >;
                let cfg = || Config {
                    cases,
                    rng_seed: RngSeed::Fixed(seed),
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                let bounded = || Config { max_local_rejects: 0, ..cfg() };
                TestRunner::new(bounded())
                    .run(&int_domain_strategy::<HighBand>(), |v| {
                        prop_assert!((100..=200).contains(v.as_inner()));
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(bounded())
                    .run(&int_domain_strategy::<DomU8>(), |v| {
                        prop_assert!((1..=10).contains(v.as_inner()));
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(bounded())
                    .run(&(1_u8..=5), |raw| {
                        let v = OpaqueIntU8::try_new(raw).unwrap();
                        prop_assert_eq!(v.into_inner(), raw);
                        Ok(())
                    })
                    .unwrap();
                Ok(())
            })
            .unwrap();
        }
    }

    mod str_domain_strategy {
        use proptest::prelude::*;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::str_domain_strategy;
        use super::super::test_support::{
            AsciiBoundedStr, BothBoundedOptStr, ByteBoundedStr, EmptyCharsetStr, OpaqueSchemaStr,
            UnboundedNonEmptyStr, Utf8DenseStr,
        };
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_strings_satisfy_schema_across_all_variants(
                cases in 1_u32..=2_u32,
                seed in any::<u64>(),
            ) {
                // Reusing the outer runner's default seed replays the same first draw per case.
                let cfg = || Config {
                    cases,
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg()).run(&str_domain_strategy::<Utf8DenseStr>(), |s| {
                    prop_assert!((1..=2).contains(&s.as_inner().chars().count()));
                    prop_assert!((3..=8).contains(&s.as_inner().len()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<AsciiBoundedStr>(), |s| {
                    prop_assert!((2..=4).contains(&s.as_inner().len()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<ByteBoundedStr>(), |s| {
                    prop_assert!((1..=6).contains(&s.as_inner().len()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<BothBoundedOptStr>(), |s| {
                    prop_assert!(s.as_inner().len() <= 4);
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<UnboundedNonEmptyStr>(), |s| {
                    prop_assert!(!s.as_inner().is_empty());
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<EmptyCharsetStr>(), |s| {
                    prop_assert!(s.as_inner().is_empty());
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<super::super::test_support::Utf8NormalStr>(), |s| {
                    prop_assert!((1..=4).contains(&s.as_inner().chars().count()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<OpaqueSchemaStr>(), |s| {
                    prop_assert!(!s.as_inner().is_empty());
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg())
                    .run(&str_domain_strategy::<super::super::test_support::WideByteStr>(), |s| {
                        prop_assert!((1..=4096).contains(&s.as_inner().len()));
                        Ok(())
                    })
                    .unwrap();
            }
        }

        #[test]
        fn shrinks_one_lowercase_letter_to_a() {
            let letter_plan = super::super::utf8_pools(
                crate::algebra::CharSet::ASCII_LOWERCASE,
                None,
                false,
                crate::algebra::schema::StrTrimMode::None,
            );
            let letters =
                super::super::dp_fixed_len_strategy(1, 1, alloc::sync::Arc::new(letter_plan));
            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            for _ in 0..runner.config().cases {
                let mut tree = letters.new_tree(&mut runner).unwrap();
                let mut previous = tree.current();
                assert!(matches!(previous.as_bytes(), [b'a'..=b'z']));
                while tree.simplify() {
                    let next = tree.current();
                    assert!(matches!(next.as_bytes(), [b'a'..=b'z']));
                    assert!(next < previous);
                    previous = next;
                }
                assert_eq!(previous, "a");
            }
        }
    }

    mod str_domain_strategy_trimmed {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::str_domain_strategy_trimmed;
        use super::super::test_support::{AsciiBoundedStr, SpaceOnlyStr, XOrSpaceStr};
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_trimmed_strings_have_zero_rejections(
                cases in 2_u32..=4_u32,
                seed in any::<u64>(),
            ) {
                let cfg = || Config {
                    cases,
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_trimmed::<AsciiBoundedStr>(), |s| {
                        let raw = s.as_inner();
                        prop_assert!((2..=4).contains(&raw.len()));
                        prop_assert!(raw.bytes().all(|b| b.is_ascii_uppercase()));
                        Ok(())
                    })
                    .unwrap();
                // One to six interior positions yield 126 legal trimmed strings.
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_trimmed::<XOrSpaceStr<8>>(), |s| {
                        let raw = s.as_inner();
                        prop_assert!((3..=8).contains(&raw.len()));
                        prop_assert_eq!(raw.trim(), raw);
                        Ok(())
                    })
                    .unwrap();
                let mut runner = TestRunner::new(cfg());
                let err = str_domain_strategy_trimmed::<SpaceOnlyStr>()
                    .new_tree(&mut runner)
                    .err()
                    .unwrap();
                prop_assert_eq!(err.message(), "no admissible characters for string strategy");
            }
        }
    }

    mod str_domain_strategy_from_pred {
        use alloc::collections::BTreeSet;
        use alloc::string::{String, ToString};
        use alloc::sync::Arc;
        use alloc::vec::Vec;

        use proptest::prelude::*;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::{Config, RngSeed, TestError, TestRunner};

        use super::super::test_support::{PredSchema, TestDom, check, witnessed_minimum};

        #[test]
        fn sampler_preserves_payload_budget() {
            check(&any::<u8>(), |seed| {
                super::super::test_support::normalized_step(seed);
                Ok(())
            });
        }

        #[test]
        fn samples_hex_words() {
            use super::super::test_support::sampling;
            sampling::vary(sampling::hex_words);
        }
        use super::super::{
            CountPlan, StrSampleHint, StrTrimMode, Utf8Pools, discrete_count_plans,
            dp_str_strategy, raw_str_strategy_with_hint, str_count_plan,
            str_domain_strategy_from_pred, tail_choices, utf8_pools,
        };
        use crate::algebra::{CharSet, Schema};
        use crate::composition::And;
        use crate::kernel::{DomainType, Predicate};
        use crate::primitive::{
            CharLiteral, CharOr, EachChar, LenBytes, LenBytesEither, LenChars, NormalRelativePath,
            StrRule,
        };

        type SingleWidePred = StrRule<And<LenChars<1, 1>, LenBytesEither<2, 3>>>;
        type SingleWideDom = TestDom<String, SingleWidePred, PredSchema>;
        type MixedLitPred = StrRule<
            And<
                LenChars<1, 1>,
                And<LenBytes<2, 2>, EachChar<CharOr<CharLiteral<'a'>, CharLiteral<'ß'>>>>,
            >,
        >;
        type MixedLitDom = TestDom<String, MixedLitPred, PredSchema>;
        type ShortPathPred = StrRule<And<LenChars<1, 1>, And<LenBytes<2, 2>, NormalRelativePath>>>;
        type ShortPathDom = TestDom<String, ShortPathPred, PredSchema>;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn path_byte_lengths_match_enumerated_words(
                letter in proptest::char::range('a', 'z'),
                wide in prop_oneof![proptest::char::range('一', '龥'), proptest::char::range('🚀', '🛴')],
                max_chars in 4..=5_usize,
                max_bytes in 9..=20_usize,
            ) {
                // A slash is the only one-byte option in the second alphabet.
                for alphabet in [&['.', '/', wide][..], &['/', wide], &[letter, wide]] {
                    let charset = alphabet.iter().fold(CharSet::EMPTY, |set, &ch| {
                        set.union(CharSet::literal(ch))
                    });
                    let plan = utf8_pools(charset, Some(&[wide]), true, StrTrimMode::None);
                    let mut words = alloc::vec![String::new()];
                    for nc in 1..=max_chars {
                        let mut longer = alloc::vec::Vec::new();
                        let mut lengths = BTreeSet::new();
                        for word in &words {
                            for &ch in alphabet {
                                let mut next = word.clone();
                                next.push(ch);
                                if next.split('/').all(|part| !["", ".", ".."].contains(&part)) {
                                    lengths.insert(next.len());
                                }
                                longer.push(next);
                            }
                        }
                        words = longer;
                        // A complete path and a suffix following '/' obey the same segment rules.
                        for nb in 0..=max_bytes {
                            let possible = lengths.contains(&nb);
                            prop_assert_eq!(plan.spans(nc, nb), possible);
                            prop_assert_eq!(plan.suffix_spans(nc, nb, true), possible);
                        }
                    }
                }
            }

            #[test]
            fn random_discrete_length_lists_shrink_to_shortest_declared_word(
                letter in proptest::char::range('a', 'z'),
                lens in proptest::collection::vec(1_usize..=16, 1..=8),
                seed in any::<u64>(),
            ) {
                let shortest = *lens.iter().min().unwrap();
                let schema = Schema::Str {
                    min_chars: 1,
                    max_chars: Some(16),
                    min_bytes: 1,
                    max_bytes: Some(16),
                    charset: CharSet::literal(letter),
                    opaque: false,
                };
                let hint = StrSampleHint {
                    discrete_byte_lens: Some(lens),
                    ..StrSampleHint::default()
                };
                let mut runner = TestRunner::new(Config {
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let tree = raw_str_strategy_with_hint(&schema, &hint).new_tree(&mut runner).unwrap();

                let shrunk = runner.run_one(tree, |_| Err(TestCaseError::fail("always fails")));

                prop_assert_eq!(
                    shrunk,
                    Err(TestError::Fail("always fails".into(), letter.to_string().repeat(shortest)))
                );
            }

            #[test]
            fn hinted_plans_respect_length_and_alphabet_constraints(
                letter in proptest::char::range('a', 'z'),
                wide in prop_oneof![
                    proptest::char::range('é', 'Ω'),
                    proptest::char::range('一', '龥'),
                    proptest::char::range('🚀', '🛴'),
                ],
                seed in any::<u64>(),
            ) {
                let mut runner = TestRunner::new(Config {
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let mut draw = |schema: &Schema, hint: &StrSampleHint| {
                    raw_str_strategy_with_hint(schema, hint)
                        .new_tree(&mut runner)
                        .map(|tree| tree.current())
                };
                let width = wide.len_utf8();
                let schema = |charset, min_chars, max_chars, min_bytes| Schema::Str {
                    min_chars,
                    max_chars: Some(max_chars),
                    min_bytes,
                    max_bytes: Some(width),
                    charset,
                    opaque: false,
                };
                let hint = StrSampleHint {
                    non_ascii_literals: Some(alloc::vec![wide]),
                    ..StrSampleHint::default()
                };
                let exact = StrSampleHint {
                    discrete_byte_lens: Some(alloc::vec![width]),
                    ..hint.clone()
                };
                let ascii = CharSet::literal(letter);
                let both = ascii.union(CharSet::literal(wide));
                let scalar = draw(&schema(both, 1, 1, 1), &hint).unwrap();
                prop_assert!([letter.to_string(), wide.to_string()].contains(&scalar));
                let word = draw(&schema(both, 1, width, 1), &exact).unwrap();
                prop_assert!([letter.to_string().repeat(width), wide.to_string()].contains(&word));

                // A single ASCII letter cannot fill the same byte budget.
                let too_short = schema(ascii, 1, 1, width);
                let no_length = "empty string length plan";
                prop_assert_eq!(draw(&too_short, &hint), Err(no_length.into()));
                prop_assert_eq!(draw(&too_short, &exact), Err(no_length.into()));

                let empty = |chars, bytes| schema(CharSet::EMPTY, chars, width, bytes);
                let allow_zero = StrSampleHint {
                    discrete_byte_lens: Some(alloc::vec![0, width]),
                    ..hint
                };
                let no_chars = "no admissible characters for string strategy";
                prop_assert_eq!(draw(&empty(0, 0), &allow_zero), Ok(String::new()));
                prop_assert_eq!(draw(&empty(0, 0), &exact), Err(no_chars.into()));
                prop_assert_eq!(draw(&empty(width, 0), &allow_zero), Err(no_chars.into()));
                prop_assert_eq!(draw(&empty(0, width), &allow_zero), Err(no_chars.into()));

                let plain = draw(&Schema::Opaque, &exact).unwrap();
                prop_assert_eq!(plain.len(), width);
                prop_assert!(plain.bytes().all(|b| b.is_ascii_lowercase()));
                let path_hint = StrSampleHint { is_normal_relative_path: true, ..exact };
                let path = draw(&Schema::Opaque, &path_hint).unwrap();
                prop_assert_eq!(path.len(), width);
                prop_assert!(NormalRelativePath::check(&path).is_ok());
                prop_assert_eq!(draw(&Schema::Empty, &path_hint), Err("empty string schema".into()));
            }

            #[test]
            fn sampled_pred_hint_strings_have_zero_rejections(
                mask in 0_u8..=15_u8,
                nc in 1_usize..=4_usize,
                nb in 0_usize..=16_usize,
                raw_strings in {
                    let non_ascii_schema = Schema::Str {
                        min_chars: 1,
                        max_chars: Some(2),
                        min_bytes: 2,
                        max_bytes: Some(8),
                        charset: CharSet { ascii_mask: 0, allow_non_ascii: true },
                        opaque: false,
                    };
                    proptest::collection::vec(
                        raw_str_strategy_with_hint(&non_ascii_schema, &StrSampleHint::default()),
                        2..=4,
                    )
                },
                wide_strings in proptest::collection::vec(
                    str_domain_strategy_from_pred::<SingleWideDom>(false),
                    2..=4,
                ),
                literals in proptest::collection::vec(
                    str_domain_strategy_from_pred::<MixedLitDom>(false),
                    2..=4,
                ),
                paths in proptest::collection::vec(
                    str_domain_strategy_from_pred::<ShortPathDom>(false),
                    2..=4,
                ),
            ) {
                let mut lits = alloc::vec::Vec::new();
                if (mask & 0b0010) != 0 {
                    lits.push('é');
                }
                if (mask & 0b0100) != 0 {
                    lits.push('中');
                }
                if (mask & 0b1000) != 0 {
                    lits.push('🦀');
                }
                let charset = CharSet {
                    ascii_mask: if (mask & 0b0001) != 0 { 1u128 << b'a' } else { 0 },
                    allow_non_ascii: !lits.is_empty(),
                };
                let plan = utf8_pools(charset, Some(&lits), false, StrTrimMode::None);
                let mut ref_dp = [false; 17];
                ref_dp[0] = true;
                for _ in 0..nc {
                    let mut next = [false; 17];
                    for (cur, &ok) in ref_dp.iter().enumerate() {
                        if ok {
                            for w in 1..=4 {
                                if (mask & (1 << (w - 1))) != 0 && cur + w <= 16 {
                                    next[cur + w] = true;
                                }
                            }
                        }
                    }
                    ref_dp = next;
                }
                prop_assert_eq!(plan.spans(nc, nb), ref_dp[nb]);

                raw_strings.into_iter().try_for_each(|s| {
                    prop_assert!((1..=2).contains(&s.chars().count()));
                    prop_assert!((2..=8).contains(&s.len()));
                    prop_assert!(s.chars().all(|c| !c.is_ascii()));
                    Ok(())
                })?;
                wide_strings.into_iter().try_for_each(|s| {
                    prop_assert_eq!(s.as_inner().chars().count(), 1);
                    prop_assert!((2..=3).contains(&s.as_inner().len()));
                    Ok(())
                })?;
                literals.into_iter().try_for_each(|s| {
                    prop_assert_eq!(s.as_inner(), "ß");
                    Ok(())
                })?;
                paths.into_iter().try_for_each(|s| {
                    prop_assert_eq!(s.as_inner().chars().count(), 1);
                    prop_assert_eq!(s.as_inner().len(), 2);
                    Ok(())
                })?;
            }
        }

        fn width_plan(widths: u8) -> Arc<Utf8Pools> {
            let lits: Vec<char> = ['é', '中', '🦀']
                .into_iter()
                .filter(|ch| widths & (1 << (ch.len_utf8() - 1)) != 0)
                .collect();
            let charset = CharSet {
                ascii_mask: if widths & 1 != 0 { 1 << b'a' } else { 0 },
                allow_non_ascii: !lits.is_empty(),
            };
            Arc::new(utf8_pools(charset, Some(&lits), false, StrTrimMode::None))
        }

        fn oracle_pairs(
            widths: u8,
            (min_c, max_c): (usize, usize),
            (min_b, max_b): (usize, usize),
        ) -> BTreeSet<(usize, usize)> {
            let mut pairs = BTreeSet::new();
            let mut totals = BTreeSet::from([0_usize]);
            for nc in 0..=max_c {
                if nc >= min_c {
                    pairs.extend(totals.range(min_b..=max_b).map(|&nb| (nc, nb)));
                }
                totals = totals
                    .iter()
                    .flat_map(|&total| {
                        (1..=4).filter(|w| widths & (1 << (w - 1)) != 0).map(move |w| total + w)
                    })
                    .collect();
            }
            pairs
        }

        fn planned_pairs(
            plans: impl IntoIterator<Item = Arc<CountPlan>>,
        ) -> BTreeSet<(usize, usize)> {
            let mut runner = TestRunner::new(Config::default());
            let mut pairs = BTreeSet::new();
            for plan in plans {
                let tail = (plan.hi > plan.span_hi).then(|| tail_choices(plan.span_hi, plan.hi));
                let starts: BTreeSet<usize> = plan
                    .window
                    .iter()
                    .copied()
                    .chain(tail.into_iter().flatten().flatten())
                    .collect();
                for start in starts {
                    let drawn = plan.clone().counts_from(Just(start).boxed());
                    let nc = drawn.new_tree(&mut runner).unwrap().current();
                    let nbs: BTreeSet<usize> = plan.byte_lens(nc).collect();
                    assert_ne!(nbs.len(), 0);
                    pairs.extend(nbs.into_iter().map(|nb| (nc, nb)));
                }
            }
            pairs
        }

        #[test]
        fn plan_spans_match_every_short_width_sequence() {
            for widths in 1_u8..=15 {
                let plan = width_plan(widths);
                let expected = oracle_pairs(widths, (0, 8), (0, 32));

                let spans: BTreeSet<(usize, usize)> = (0..=8)
                    .flat_map(|nc| (0..=32).map(move |nb| (nc, nb)))
                    .filter(|&(nc, nb)| plan.spans(nc, nb))
                    .collect();

                assert_eq!(spans, expected, "widths={widths:#b}");
            }
        }

        #[test]
        fn path_spans_match_every_short_slash_placement() {
            for widths in 1_u8..=15 {
                let charset = CharSet {
                    ascii_mask: (1 << b'/') | if widths & 1 != 0 { 1 << b'a' } else { 0 },
                    allow_non_ascii: widths != 1,
                };
                let lits: Vec<char> = ['é', '中', '🦀']
                    .into_iter()
                    .filter(|ch| widths & (1 << (ch.len_utf8() - 1)) != 0)
                    .collect();
                let plan = utf8_pools(charset, Some(&lits), true, StrTrimMode::None);
                let expected: BTreeSet<(usize, usize)> = (1..=8)
                    .flat_map(|nc| (0..=(nc - 1) / 2).map(move |slashes| (nc, slashes)))
                    .flat_map(|(nc, slashes)| {
                        oracle_pairs(widths, (nc - slashes, nc - slashes), (0, 32))
                            .into_iter()
                            .map(move |(_, nb)| (nc, nb + slashes))
                    })
                    .collect();

                let spans: BTreeSet<(usize, usize)> = (1..=8)
                    .flat_map(|nc| (0..=35).map(move |nb| (nc, nb)))
                    .filter(|&(nc, nb)| plan.spans(nc, nb))
                    .collect();

                assert_eq!(spans, expected, "widths={widths:#b}");
            }
        }

        #[test]
        fn path_byte_limit_alone_plans_all_1871_char_and_byte_pairs() {
            let charset = CharSet { allow_non_ascii: true, ..CharSet::PATH_SEGMENT_SAFE }
                .union(CharSet::literal('/'));
            let plan = Arc::new(utf8_pools(charset, None, true, StrTrimMode::None));
            let expected = oracle_pairs(0b1111, (1, 80), (40, 80));
            assert_eq!(expected.len(), 1871);

            let planned = planned_pairs(str_count_plan(1, None, 40, Some(80), &plan));

            assert_eq!(planned, expected);
        }

        #[test]
        fn byte_limit_bounds_counts_before_default_span() {
            let inputs = (
                1_u8..=15,
                0_usize..=3,
                proptest::option::of(0_usize..=80),
                0_usize..=8,
                0_usize..=120,
            );
            check(&inputs, |(widths, min_c, extra_c, min_b, extra_b)| {
                let plan = width_plan(widths);
                let max_c = extra_c.map(|extra| min_c + extra);
                let max_b = min_b + extra_b;
                let chars = (min_c, max_c.unwrap_or(max_b));
                let expected = oracle_pairs(widths, chars, (min_b, max_b));

                let planned =
                    planned_pairs(str_count_plan(min_c, max_c, min_b, Some(max_b), &plan));

                prop_assert_eq!(planned, expected);
                Ok(())
            });
        }

        #[test]
        fn count_plan_spans_every_feasible_char_and_byte_pair() {
            let inputs = (
                1_u8..=15,
                0_usize..=3,
                0_usize..=80,
                0_usize..=8,
                proptest::option::of(0_usize..=320),
            );
            check(&inputs, |(widths, min_c, extra_c, min_b, extra_b)| {
                let plan = width_plan(widths);
                let max_c = min_c + extra_c;
                let max_b = extra_b.map(|extra| min_b + extra);
                let bytes = (min_b, max_b.unwrap_or(usize::MAX));
                let expected = oracle_pairs(widths, (min_c, max_c), bytes);

                let planned =
                    planned_pairs(str_count_plan(min_c, Some(max_c), min_b, max_b, &plan));

                prop_assert_eq!(planned, expected);
                Ok(())
            });
        }

        #[test]
        fn discrete_plans_span_every_feasible_count() {
            let inputs = (
                1_u8..=15,
                0_usize..=3,
                proptest::option::of(0_usize..=90),
                proptest::collection::vec(0_usize..=100, 1..=2),
            );
            check(&inputs, |(widths, min_c, extra_c, lens)| {
                let max_c = extra_c.map(|extra| min_c + extra);
                let expected: BTreeSet<(usize, usize)> = lens
                    .iter()
                    .flat_map(|&nb| oracle_pairs(widths, (min_c, max_c.unwrap_or(nb)), (nb, nb)))
                    .collect();

                let planned = planned_pairs(discrete_count_plans(
                    min_c,
                    max_c,
                    0,
                    None,
                    &lens,
                    &width_plan(widths),
                ));

                prop_assert_eq!(planned, expected);
                Ok(())
            });
        }

        #[test]
        fn every_count_resolves_to_nearest_feasible_count_below() {
            let inputs = (1_u8..=15, 8_usize..=10, 0_usize..=120);
            check(&inputs, |(widths, dozens, steps)| {
                let nb = dozens * 12;
                let feasible: BTreeSet<usize> =
                    oracle_pairs(widths, (0, nb), (nb, nb)).into_iter().map(|(nc, _)| nc).collect();
                let (least, greatest) = (*feasible.first().unwrap(), *feasible.last().unwrap());
                let proposal = least + steps % (greatest - least + 1);
                let counts =
                    discrete_count_plans(0, None, 0, None, &[nb], &width_plan(widths)).remove(0);

                let nc = counts.resolve(proposal);

                prop_assert_eq!(Some(&nc), feasible.range(..=proposal).next_back());
                Ok(())
            });
        }

        #[test]
        fn detects_growth_even_when_final_value_recovers() {
            check(&(any::<u64>(), 0_usize..100), |(seed, first)| {
                for middle in [first, first + 1] {
                    let tree = super::super::FromTree(proptest::num::usize::BinarySearch::new(2));
                    let trace = tree.prop_map(move |n| [first, middle, first][n]);
                    let lost = witnessed_minimum(seed, &trace, |&n| n, |_| false);
                    prop_assert_eq!(lost, (middle > first).then_some((seed, first, middle)));
                }
                Ok(())
            });
        }

        #[test]
        fn byte_length_shrink_never_loses_shortest_failure_seen() {
            use super::super::test_support::{failures, start};

            let inputs = (any::<u64>(), 1_u8..=15, 1_usize..=4, any::<u32>());
            check(&inputs, |(seed, widths, floor, passing)| {
                let mut alphabet = ['a', 'é', '中', '🦀']
                    .into_iter()
                    .filter(|ch| widths & (1 << (ch.len_utf8() - 1)) != 0)
                    .collect::<Vec<_>>();
                for path in [false, true] {
                    if path {
                        alphabet.extend(['/', '.']);
                    }
                    let charset = alphabet
                        .iter()
                        .fold(CharSet::EMPTY, |set, &ch| set.union(CharSet::literal(ch)));
                    let wide =
                        alphabet.iter().copied().filter(|ch| !ch.is_ascii()).collect::<Vec<_>>();
                    // Four copies of any selected letter fit both plans.
                    let lens = [2, 4, 5, 6, 8, 12, 16];
                    for discrete in [None, Some(lens.as_slice())] {
                        let plan = utf8_pools(charset, Some(&wide), path, StrTrimMode::None);
                        let strategy = dp_str_strategy(1, Some(4), floor, Some(16), discrete, plan);
                        let first = start(seed, &strategy);
                        let measure = |word: &String| {
                            let nc = word.chars().count();
                            assert!((1..=4).contains(&nc));
                            assert!((floor..=16).contains(&word.len()));
                            assert!(discrete.is_none_or(|allowed| allowed.contains(&word.len())));
                            assert!(word.chars().all(|ch| alphabet.contains(&ch)));
                            if path {
                                assert!(
                                    word.split('/').all(|part| !["", ".", ".."].contains(&part))
                                );
                            }
                            (nc, word.len())
                        };
                        let initial = measure(&first);
                        let (mut tried, end) = failures(seed, &strategy, measure, |&size| {
                            size != initial && passing >> size.1 & 1 == 1
                        });
                        tried.push(end);
                        for pair in tried.windows(2) {
                            prop_assert!(pair[1].0 <= pair[0].0);
                            prop_assert!(pair[1].1 <= pair[0].1);
                        }
                    }
                }
                Ok(())
            });
        }
    }

    mod str_domain_strategy_with_lens {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::str_domain_strategy_with_lens;
        use super::super::test_support::{
            AsciiBoundedStr, EmptyCharsetStr, OpaqueSchemaStr, UnboundedNonEmptyStr,
        };
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_strings_have_allowed_byte_lengths(
                cases in 1_u32..=2_u32,
                seed in any::<u64>(),
            ) {
                let cfg = || Config {
                    cases,
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[0, 2, 20]), |s| {
                        prop_assert!(matches!(s.as_inner().len(), 2 | 20));
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_with_lens::<AsciiBoundedStr>(&[0, 2, 20]), |s| {
                        prop_assert_eq!(s.as_inner().len(), 2);
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[20]), |s| {
                        prop_assert_eq!(s.as_inner().len(), 20);
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_with_lens::<OpaqueSchemaStr>(&[3, 5]), |s| {
                        prop_assert!(matches!(s.as_inner().len(), 3 | 5));
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_with_lens::<EmptyCharsetStr>(&[0]), |s| {
                        prop_assert_eq!(s.as_inner(), "");
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    mod normal_relative_path_strategy_with_lens {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::normal_relative_path_strategy_with_lens;
        use super::super::test_support::RelPathStr;
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_discrete_paths_honor_lengths_with_zero_rejections(
                cases in 2_u32..=4_u32,
                seed in any::<u64>(),
            ) {
                let cfg = Config {
                    cases,
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg)
                    .run(&normal_relative_path_strategy_with_lens::<RelPathStr>(&[4, 8]), |path| {
                        prop_assert!(matches!(path.as_inner().len(), 4 | 8));
                        prop_assert!(!path.as_inner().starts_with('/'));
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    mod normal_relative_path_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::normal_relative_path_strategy;
        use super::super::test_support::{
            EmptyCharsetRelPathStr, LongRelPathStr, NoSlashRelPathStr, OpaqueRelPathStr,
            RelPathStr, ShortRelPathStr, UpperRelPathStr,
        };
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_paths_are_non_empty_and_relative(
                cases in 2_u32..=4_u32,
                seed in any::<u64>(),
            ) {
                let cfg = || Config {
                    cases,
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg()).run(&normal_relative_path_strategy::<RelPathStr>(), |path| {
                    let s = path.as_inner();
                    prop_assert!(!s.is_empty());
                    prop_assert!(!s.starts_with('/'));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&normal_relative_path_strategy::<ShortRelPathStr>(), |path| {
                    prop_assert!((1..=5).contains(&path.as_inner().len()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&normal_relative_path_strategy::<LongRelPathStr>(), |path| {
                    prop_assert!((40..=80).contains(&path.as_inner().len()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&normal_relative_path_strategy::<UpperRelPathStr>(), |path| {
                    prop_assert!(
                        path.as_inner()
                            .split('/')
                            .all(|seg| seg.chars().all(|c| c.is_ascii_uppercase()))
                    );
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&normal_relative_path_strategy::<NoSlashRelPathStr>(), |path| {
                    prop_assert!(path.as_inner().chars().all(|c| c.is_ascii_lowercase()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&normal_relative_path_strategy::<OpaqueRelPathStr>(), |path| {
                    prop_assert!(!path.as_inner().is_empty());
                    Ok(())
                }).unwrap();
                let mut runner = TestRunner::new(cfg());
                prop_assert!(
                    normal_relative_path_strategy::<EmptyCharsetRelPathStr>()
                        .new_tree(&mut runner)
                        .is_err()
                );
            }
        }
    }

    mod closed_set_strategy {
        use proptest::prelude::*;

        use super::super::closed_set_strategy;
        use super::super::test_support::TestTier;
        use crate::primitive::ClosedSet;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_values_belong_to_closed_set(
                tiers in proptest::collection::vec(closed_set_strategy::<TestTier>(), 1..=4),
            ) {
                for tier in tiers {
                    prop_assert_eq!(TestTier::members().get(tier.index()), Some(&tier));
                }
            }
        }
    }

    mod string {
        pub mod boundary_probe {
            pub mod assert_domain_boundaries {
                use alloc::string::String;

                use super::super::super::super::BoundaryProbe;

                #[test]
                #[should_panic(expected = "must be accepted")]
                fn panics_when_proptest_string_domain_contradicts_schema() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AlwaysRejectPropStr;
                    impl Predicate<String> for AlwaysRejectPropStr {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Err(())
                        }
                    }
                    impl PredicateSchema<String> for AlwaysRejectPropStr {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AlwaysRejectPropStr, PredSchema>,
                    >();
                }

                #[test]
                #[should_panic(expected = "min - 1 must be rejected")]
                fn panics_when_proptest_string_domain_accepts_below_min() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsEmptyPropPred;
                    impl Predicate<String> for AcceptsEmptyPropPred {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Ok(())
                        }
                    }
                    impl PredicateSchema<String> for AcceptsEmptyPropPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AcceptsEmptyPropPred, PredSchema>,
                    >();
                }

                #[test]
                #[should_panic(expected = "max + 1 must be rejected")]
                fn panics_when_proptest_string_domain_accepts_above_max() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsOverMaxPropPred;
                    impl Predicate<String> for AcceptsOverMaxPropPred {
                        type Error = ();
                        fn check(value: &String) -> Result<(), ()> {
                            if value.is_empty() { Err(()) } else { Ok(()) }
                        }
                    }
                    impl PredicateSchema<String> for AcceptsOverMaxPropPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(3),
                                min_bytes: 1,
                                max_bytes: Some(3),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AcceptsOverMaxPropPred, PredSchema>,
                    >();
                }
            }
        }

        pub mod refined_sample {
            pub mod refined_strategy {
                use alloc::string::String;

                use proptest::prelude::*;

                use super::super::super::super::RefinedSample;
                use crate::composition::And;
                use crate::primitive::{
                    CharLiteral, CharOr, EachChar, LenBytes, LenBytesEither, LenChars, NonEmpty,
                    NormalRelativePath, StrRule,
                };

                #[cfg(feature = "unicode")]
                #[test]
                fn samples_normalized_strings_and_paths() {
                    use crate::boundary::testing::test_support::sampling;

                    sampling::vary(sampling::composition);
                }

                type TrimPath = StrRule<
                    And<
                        And<LenChars<5, 5>, NormalRelativePath>,
                        And<
                            EachChar<
                                CharOr<
                                    CharLiteral<' '>,
                                    CharOr<CharLiteral<'.'>, CharLiteral<'/'>>,
                                >,
                            >,
                            crate::primitive::IsTrimmed,
                        >,
                    >,
                >;
                #[cfg(feature = "unicode")]
                type NfcOnly = StrRule<
                    And<
                        LenChars<4, 4>,
                        And<
                            EachChar<CharOr<CharLiteral<'\u{212a}'>, CharLiteral<'中'>>>,
                            crate::boundary::unicode::IsNfc,
                        >,
                    >,
                >;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn samples_valid_refined_strings(
                        non_empty in String::refined_strategy::<StrRule<NonEmpty>>(),
                        bounded in String::refined_strategy::<StrRule<LenBytes<2, 5>>>(),
                        path in String::refined_strategy::<StrRule<NormalRelativePath>>(),
                        either in String::refined_strategy::<StrRule<LenBytesEither<4, 8>>>(),
                        path_either in String::refined_strategy::<
                            StrRule<And<NormalRelativePath, LenBytesEither<4, 8>>>,
                        >(),
                        non_ascii in String::refined_strategy::<
                            StrRule<
                                And<
                                    EachChar<CharOr<CharLiteral<'é'>, CharLiteral<'中'>>>,
                                    LenChars<1, 4>,
                                >,
                            >,
                        >(),
                        wide in String::refined_strategy::<
                            StrRule<And<LenChars<1, 4>, LenBytes<8, 8>>>,
                        >(),
                    ) {
                        prop_assert!(!non_empty.as_inner().is_empty());
                        prop_assert!((2..=5).contains(&bounded.as_inner().len()));
                        prop_assert!(!path.as_inner().is_empty());
                        prop_assert!(!path.as_inner().starts_with('/'));
                        prop_assert!(matches!(either.as_inner().len(), 4 | 8));
                        prop_assert!(matches!(path_either.as_inner().len(), 4 | 8));
                        prop_assert!((1..=4).contains(&non_ascii.as_inner().chars().count()));
                        prop_assert!(non_ascii.as_inner().chars().all(|c| matches!(c, 'é' | '中')));
                        prop_assert!((1..=4).contains(&wide.as_inner().chars().count()));
                        prop_assert_eq!(wide.as_inner().len(), 8);
                        let mut zero_runner = proptest::test_runner::TestRunner::new(
                            proptest::test_runner::Config {
                                cases: 4,
                                max_local_rejects: 0,
                                max_global_rejects: 0,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            },
                        );
                        let tree = proptest::strategy::Strategy::new_tree(
                            &String::refined_strategy::<TrimPath>(),
                            &mut zero_runner,
                        )
                        .unwrap();
                        prop_assert_eq!(tree.current().into_inner().len(), 5);
                        #[cfg(feature = "unicode")]
                        {
                            let nfc_tree = proptest::strategy::Strategy::new_tree(
                                &String::refined_strategy::<NfcOnly>(),
                                &mut zero_runner,
                            )
                            .unwrap();
                            prop_assert_eq!(nfc_tree.current().into_inner(), "中中中中");
                        }
                    }
                }
            }
        }
    }

    mod assert_boundaries {
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

        use proptest::prelude::*;

        use super::super::assert_boundaries;
        use super::super::test_support::{
            AsciiBoundedStr, DomI8, DomI16, DomI32, DomI64, DomI128, DomIsize, DomU8, DomU16,
            DomU32, DomU64, DomUsize, FullI128, MaxCeilU8, OpaqueIntU8, WideAtLeastI128,
            WideAtMostI128, ZeroFloorU8,
        };
        use crate::algebra::Schema;
        use crate::kernel::{DomainType, Predicate, Refined, Value};

        #[test]
        fn huge_bounds() {
            super::super::test_support::check(&(0_usize..=4), |n| {
                super::super::test_support::huge_bounds(n);
                Ok(())
            });
        }

        #[test]
        fn uneven_bounds() {
            super::super::test_support::check(&(2_usize..=7), |n| {
                super::super::test_support::uneven_bounds(n);
                Ok(())
            });
        }

        static PROP_MIN: AtomicI32 = AtomicI32::new(0);
        static PROP_MAX: AtomicI32 = AtomicI32::new(0);
        static PROP_SEEN: [AtomicI32; 8] = [const { AtomicI32::new(0) }; 8];
        static PROP_LEN: AtomicUsize = AtomicUsize::new(0);

        struct PropRecordPred;

        impl Predicate<i32> for PropRecordPred {
            type Error = ();

            fn check(value: &i32) -> Result<(), ()> {
                let idx = PROP_LEN.fetch_add(1, Ordering::Relaxed);
                PROP_SEEN[idx % PROP_SEEN.len()].store(*value, Ordering::Relaxed);
                let min = PROP_MIN.load(Ordering::Relaxed);
                let max = PROP_MAX.load(Ordering::Relaxed);
                if (min..=max).contains(value) { Ok(()) } else { Err(()) }
            }
        }

        #[derive(Debug)]
        struct PropRecordingInt(Refined<i32, PropRecordPred>);

        impl crate::kernel::ValueSeal for PropRecordingInt {}
        impl Value for PropRecordingInt {}

        impl DomainType for PropRecordingInt {
            type Raw = i32;
            type Predicate = PropRecordPred;
            type Error = ();

            fn try_new(value: i32) -> Result<Self, ()> {
                Refined::try_new(value).map(Self)
            }
            fn as_inner(&self) -> &i32 {
                self.0.as_inner()
            }
            fn into_inner(self) -> i32 {
                self.0.into_inner()
            }
            fn as_refined(&self) -> &Refined<i32, PropRecordPred> {
                &self.0
            }
            fn into_refined(self) -> Refined<i32, PropRecordPred> {
                self.0
            }
            fn from_refined(refined: Refined<i32, PropRecordPred>) -> Self {
                Self(refined)
            }
            fn schema() -> Schema {
                Schema::IntInterval {
                    min: i128::from(PROP_MIN.load(Ordering::Relaxed)),
                    max: i128::from(PROP_MAX.load(Ordering::Relaxed)),
                }
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn probes_midpoint_and_all_carrier_boundaries(
                min in -1000_i32..=0_i32,
                span in 0_i32..=1000_i32,
            ) {
                for step in [0, 1, span] {
                    let max = min + step;
                    PROP_MIN.store(min, Ordering::Relaxed);
                    PROP_MAX.store(max, Ordering::Relaxed);
                    PROP_LEN.store(0, Ordering::Relaxed);
                    assert_boundaries::<PropRecordingInt>();
                    let len = PROP_LEN.load(Ordering::Relaxed);
                    let seen: Vec<i32> =
                        (0..len).map(|i| PROP_SEEN[i].load(Ordering::Relaxed)).collect();
                    let mid = min.wrapping_add_unsigned(max.abs_diff(min) / 2);
                    let mut expected = alloc::vec::Vec::with_capacity(5);
                    for point in [min, max, mid] {
                        if !expected.contains(&point) {
                            expected.push(point);
                        }
                    }
                    expected.extend([min - 1, max + 1]);
                    prop_assert_eq!(seen, expected);
                }
                let sample = PropRecordingInt::try_new(min).unwrap();
                prop_assert_eq!(*sample.as_inner(), min);
                prop_assert_eq!(*sample.as_refined().as_inner(), min);
                let rebuilt = PropRecordingInt::from_refined(sample.into_refined());
                prop_assert_eq!(rebuilt.into_inner(), min);

                assert_boundaries::<DomI8>();
                assert_boundaries::<DomI16>();
                assert_boundaries::<DomI32>();
                assert_boundaries::<DomI64>();
                assert_boundaries::<DomI128>();
            assert_boundaries::<FullI128>();
            assert_boundaries::<WideAtLeastI128>();
            assert_boundaries::<WideAtMostI128>();
                assert_boundaries::<DomIsize>();
                assert_boundaries::<DomU8>();
                assert_boundaries::<DomU16>();
                assert_boundaries::<DomU32>();
                assert_boundaries::<DomU64>();
                assert_boundaries::<DomUsize>();
                assert_boundaries::<ZeroFloorU8>();
                assert_boundaries::<MaxCeilU8>();
                assert_boundaries::<OpaqueIntU8>();
                assert_boundaries::<AsciiBoundedStr>();
                assert_boundaries::<super::super::test_support::Utf8DenseStr>();
                assert_boundaries::<super::super::test_support::Utf8WideStr>();
                assert_boundaries::<super::super::test_support::SpaceOnlyStr>();
            }
        }
    }

    mod prop_total {
        use proptest::prelude::*;

        use super::super::prop_total;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_check_for_any_constant_strategy(val in any::<u16>()) {
                let count = core::cell::Cell::new(0_usize);
                prop_total(proptest::strategy::Just(val), |sample| {
                    assert_eq!(sample, val);
                    count.set(count.get() + 1);
                });
                prop_assert!(count.get() >= 64);
            }
        }
    }

    mod bounded_int_strategy {
        use core::num::{NonZeroI16, NonZeroU16};

        use proptest::prelude::*;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::test_support::{check, witnessed_minimum};
        use super::super::{bounded_i128_strategy, bounded_int_strategy};

        #[test]
        fn sampler_weights_asymmetric_ranges() {
            use super::super::test_support::{hits_midpoint, mirrored_weights};

            mirrored_weights();
            check(&(100_000_i64..1_000_000), |n| {
                prop_assert!(hits_midpoint(-10 * n, n));
                prop_assert!(hits_midpoint(-n, 10 * n + 1));
                prop_assert!(hits_midpoint(-n - 1, n));
                prop_assert!(!hits_midpoint(-n, n));
                Ok(())
            });
        }

        proptest! {
            #![proptest_config(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })]

            #[test]
            fn samples_stay_within_clamped_bounds(
                (lo, hi, values) in (-1000_i128..=1000, -1000_i128..=1000).prop_flat_map(|(a, b)| {
                    let (lo, hi) = (a.min(b), a.max(b));
                    let samples = proptest::array::uniform4(bounded_int_strategy::<i16>(lo, hi));
                    (Just(lo), Just(hi), samples)
                }),
                nonzero in proptest::array::uniform4((
                    bounded_int_strategy::<NonZeroI16>(-10, 10),
                    bounded_int_strategy::<NonZeroI16>(0, 10),
                    bounded_int_strategy::<NonZeroI16>(-10, 0),
                    bounded_int_strategy::<NonZeroU16>(1, 10),
                )),
                point in any::<i128>(),
            ) {
                values.into_iter().try_for_each(|value| {
                    prop_assert!((lo..=hi).contains(&i128::from(value)));
                    Ok(())
                })?;
                nonzero.into_iter().try_for_each(|(mixed, positive, negative, unsigned)| {
                    prop_assert!((1..=10).contains(&mixed.get().unsigned_abs()));
                    prop_assert!((1..=10).contains(&positive.get()));
                    prop_assert!((-10..=-1).contains(&negative.get()));
                    prop_assert!((1..=10).contains(&unsigned.get()));
                    Ok(())
                })?;

                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let singleton = bounded_int_strategy::<i128>(point, point);
                prop_assert_eq!(singleton.new_tree(&mut runner).unwrap().current(), point);

                let inverted = bounded_int_strategy::<i16>(hi + 1, hi);
                let zero = bounded_int_strategy::<NonZeroI16>(0, 0);
                for err in [inverted.new_tree(&mut runner).err(), zero.new_tree(&mut runner).err()] {
                    let reason = err.unwrap();
                    prop_assert_eq!(reason.message(), "empty bounded integer interval");
                }
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn wide_bounds_probe_near_zero_and_midpoint(seed_byte in 0_u8..=7_u8) {
                let mut runner = TestRunner::new_with_rng(
                    Config { failure_persistence: None, ..Config::default() },
                    proptest::test_runner::TestRng::from_seed(
                        proptest::test_runner::RngAlgorithm::ChaCha,
                        &[seed_byte; 32],
                    ),
                );
                let asym_i64 = bounded_int_strategy::<i64>(-1_000_000_000, 100_000_000);
                let (mut saw_neg1, mut saw_zero, mut saw_pos1) = (false, false, false);
                for _ in 0..256 {
                    let v = proptest::strategy::ValueTree::current(
                        &proptest::strategy::Strategy::new_tree(&asym_i64, &mut runner).unwrap(),
                    );
                    saw_neg1 |= v == -1;
                    saw_zero |= v == 0;
                    saw_pos1 |= v == 1;
                }
                prop_assert!(saw_neg1);
                prop_assert!(saw_zero);
                prop_assert!(saw_pos1);
                let wide_pos = bounded_int_strategy::<i64>(0, 1_000_000_000);
                let mut saw_mid = false;
                for _ in 0..256 {
                    let v = proptest::strategy::ValueTree::current(
                        &proptest::strategy::Strategy::new_tree(&wide_pos, &mut runner).unwrap(),
                    );
                    saw_mid |= v == 500_000_000;
                }
                prop_assert!(saw_mid);
            }
        }

        #[test]
        fn shrink_never_loses_failure_seen_nearest_zero() {
            let inputs = (any::<u64>(), any::<bool>(), -9_i128..=5, 2_i128..=9, any::<u16>());
            check(&inputs, |(seed, allows_zero, lo, extra, passing)| {
                let hi = lo + extra;
                let strategy = bounded_i128_strategy(lo, hi, allows_zero);
                let size = |value: &i128| usize::try_from(value.unsigned_abs()).unwrap();
                let least = (lo..=hi).filter(|&value| allows_zero || value != 0);
                let least = least.map(|value| size(&value)).min().unwrap();

                let lost = witnessed_minimum(seed, &strategy, size, |distance| {
                    (u8::from(distance != least) & u8::from((passing >> distance) & 1 == 1)) == 1
                });

                prop_assert_eq!(lost, None);
                Ok(())
            });
        }
    }

    mod bounded_str_strategy {
        use alloc::string::String;

        use proptest::prelude::*;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::bounded_str_strategy;
        use super::super::test_support::{check, failures};

        #[test]
        fn sampler_makes_visible_progress() {
            use super::super::test_support::word_steps;

            check(&any::<u8>(), |seed| {
                prop_assert_eq!(word_steps(seed), ["aé", "aéé", ".a", "aaa"]);
                Ok(())
            });
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn samples_respect_both_bounded_and_unbounded_limits(
                lo in 0_usize..=4_usize,
                span in 0_usize..=4_usize,
                seed in any::<u64>(),
            ) {
                let hi = lo + span;
                let cfg = || Config {
                    cases: 4,
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg())
                    .run(&bounded_str_strategy(lo, Some(hi), lo, Some(hi + 2)), |s| {
                        prop_assert!((lo..=hi).contains(&s.len()));
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&bounded_str_strategy(lo, None, lo, None), |s| {
                        prop_assert!(s.len() >= lo);
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&bounded_str_strategy(lo, Some(128), lo, Some(128)), |s| {
                        prop_assert!((lo..=128).contains(&s.len()));
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&bounded_str_strategy(lo, Some(4096), lo, Some(4096)), |s| {
                        prop_assert!((lo..=4096).contains(&s.len()));
                        Ok(())
                    })
                    .unwrap();
                let mut runner = TestRunner::new(cfg());
                let empty_tree = proptest::strategy::Strategy::new_tree(
                    &bounded_str_strategy(0, Some(0), 0, Some(0)),
                    &mut runner,
                )
                .unwrap();
                prop_assert_eq!(proptest::strategy::ValueTree::current(&empty_tree), "");
                prop_assert!(
                    proptest::strategy::Strategy::new_tree(
                        &bounded_str_strategy(lo + 2, Some(lo + 2), lo + 1, Some(lo + 1)),
                        &mut runner,
                    )
                    .is_err()
                );
                // S15-12: fixed-length ASCII string shrinks strictly monotonically.
                let fixed_s = bounded_str_strategy(1, Some(1), 0, None);
                let mut tree = fixed_s.new_tree(&mut runner).unwrap();
                let mut previous = tree.current();
                prop_assert!(matches!(previous.as_bytes(), [b'a'..=b'z']));
                while tree.simplify() {
                    let next = tree.current();
                    prop_assert!(matches!(next.as_bytes(), [b'a'..=b'z']));
                    prop_assert!(next < previous, "{previous:?} shrank to {next:?}");
                    previous = next;
                }
                prop_assert_eq!(previous, "a");
            }
        }

        #[test]
        fn shrink_reaches_shortest_failing_length_within_default_budget() {
            check(&(any::<u64>(), 0_usize..=100, 200_usize..=256), |(seed, min, least)| {
                let strategy = bounded_str_strategy(min, Some(256), 0, None);
                let least = least.min(super::super::test_support::start(seed, &strategy).len());

                let (_, returned) = failures(seed, &strategy, String::len, |&len| len < least);

                prop_assert_eq!(returned, least);
                Ok(())
            });
        }
    }

    mod duration_domain_strategy {
        use core::time::Duration;

        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::duration_domain_strategy;
        use super::super::test_support::{
            DurDom, PredSchema, SubsecDurDom, TestDom, check, failures, witnessed_minimum,
        };
        use crate::kernel::DomainType;
        use crate::primitive::DurationInRange;

        proptest! {
            #![proptest_config(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })]

            #[test]
            fn samples_satisfy_duration_bounds(
                samples in proptest::collection::vec((
                    duration_domain_strategy::<DurDom>(1_000_000, 5_000_000_000),
                    duration_domain_strategy::<SubsecDurDom>(1_000_000, 999_999_999),
                ), 2..=6),
            ) {
                let hi = samples[0].1.as_inner().as_nanos();
                for (wide, subsecond) in samples {
                    prop_assert!((1_000_000..=5_000_000_000).contains(&wide.as_inner().as_nanos()));
                    prop_assert!((1_000_000..=999_999_999).contains(&subsecond.as_inner().as_nanos()));
                }
                // Both endpoints fit the wider domain, but their order is inverted.
                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let inverted = duration_domain_strategy::<DurDom>(hi + 1, hi);
                let error = inverted.new_tree(&mut runner).err();
                prop_assert_eq!(error, Some("empty duration interval".into()));
            }
        }

        type NanosPropDom = TestDom<Duration, DurationInRange<0, 100>, PredSchema>;

        #[test]
        fn shrink_ends_at_shortest_duration_when_every_one_fails() {
            check(&(any::<u64>(), 0_u128..=50, 1_u128..=50), |(seed, lo, extra)| {
                let strategy = duration_domain_strategy::<NanosPropDom>(lo, lo + extra);
                let nanos = |value: &NanosPropDom| value.as_inner().as_nanos();

                let (_, returned) = failures(seed, &strategy, nanos, |_| false);

                prop_assert_eq!(returned, lo);
                Ok(())
            });
        }

        #[test]
        fn shrink_never_loses_shortest_failure_seen() {
            let inputs = (any::<u64>(), 0_u8..=9, 1_u8..=6, any::<u16>());
            check(&inputs, |(seed, lo, extra, passing)| {
                let strategy = duration_domain_strategy::<NanosPropDom>(
                    u128::from(lo),
                    u128::from(lo + extra),
                );
                let size =
                    |value: &NanosPropDom| usize::try_from(value.as_inner().as_nanos()).unwrap();

                let lost = witnessed_minimum(seed, &strategy, size, |nanos| {
                    (u8::from(nanos != usize::from(lo)) & u8::from((passing >> nanos) & 1 == 1))
                        == 1
                });

                prop_assert_eq!(lost, None);
                Ok(())
            });
        }
    }

    fn check_float_ranges<F: super::FloatSample + Into<f64>>(
        seed: u64,
        valid: [(f64, f64); 4],
        empty: &[(f64, f64)],
        reason: &'static str,
    ) -> proptest::test_runner::TestCaseResult {
        use proptest::strategy::{BoxedStrategy, Strategy, ValueTree};
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        let mut runner = TestRunner::new(Config {
            rng_seed: RngSeed::Fixed(seed),
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        });
        let mut draw = |strategy: &BoxedStrategy<F>| {
            strategy.new_tree(&mut runner).map(|tree| Into::<f64>::into(tree.current()))
        };
        // Keep eight valid draws per case, split evenly across the four interval shapes.
        for (lo, hi) in valid {
            let strategy = F::range_strategy(lo, hi);
            for _ in 0..2 {
                let sample = draw(&strategy);
                // Both bounds are finite, so membership also excludes infinities and NaN.
                let in_range = sample.as_ref().is_ok_and(|v| (lo..=hi).contains(v));
                let violation = (!in_range).then_some((lo..=hi, sample));
                proptest::prop_assert_eq!(violation, None, "expected a sample in range");
            }
        }
        for &(lo, hi) in empty {
            let sample = draw(&F::range_strategy(lo, hi));
            let expected = Err(reason.into());
            let violation = (sample != expected).then_some((lo..=hi, sample, expected));
            proptest::prop_assert_eq!(violation, None, "expected an empty interval");
        }
        Ok(())
    }

    mod f32 {
        pub mod float_sample {
            pub mod finite_strategy {
                use proptest::prelude::*;

                use super::super::super::super::FloatSample;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_produces_finite_f32(
                        samples in proptest::collection::vec(f32::finite_strategy(), 2..=6),
                    ) {
                        samples.into_iter().try_for_each(|value| {
                            let nonfinite_bits = (!value.is_finite()).then_some(value.to_bits());
                            prop_assert_eq!(nonfinite_bits, None, "unexpected f32 bits");
                            Ok(())
                        })?;
                    }
                }

                #[test]
                fn shrink_never_loses_failure_seen_nearest_zero() {
                    super::super::super::super::test_support::check(
                        &(any::<u64>(), 0_usize..=2),
                        |(seed, passing)| {
                            let (tried, end) = super::super::super::super::test_support::failures(
                                seed,
                                &f32::finite_strategy(),
                                |x| *x,
                                |_| false,
                            );
                            let negative = tried[0].is_sign_negative();
                            prop_assert!(tried.iter().all(|x| x.to_bits() != (-0.0_f32).to_bits()));
                            prop_assert!(
                                tried.iter().all(|x| *x == 0.0 || x.is_sign_negative() == negative)
                            );
                            prop_assert_eq!(end.to_bits(), 0.0_f32.to_bits());
                            let lost = super::super::super::super::test_support::witnessed_minimum(
                                seed,
                                &f32::finite_strategy(),
                                |x| usize::from(x.abs() > 0.0) + usize::from(x.abs() >= f32::MAX),
                                |class| (u8::from(class != 0) & u8::from(class == passing)) == 1,
                            );

                            prop_assert_eq!(lost, None);
                            Ok(())
                        },
                    );
                }
            }

            pub mod range_strategy {
                use proptest::prelude::*;

                use super::super::super::super::FloatSample;
                use super::super::super::check_float_ranges;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn produces_finite_f32_in_range(
                        a in -100_i16..=100_i16,
                        span in 1_i16..=50_i16,
                        bits in 1_u32..f32::MAX.to_bits(),
                        seed in any::<u64>(),
                    ) {
                        let lo = f64::from(a);
                        let hi = f64::from(a + span);
                        let edge = if a == 0 { hi } else { lo };

                        // Strictly inside the gap between adjacent f32 values, only f64 fits.
                        let x = f64::from(f32::from_bits(bits));
                        let y = f64::from(f32::from_bits(bits + 1));
                        let (x, y) = if a < 0 { (-y, -x) } else { (x, y) };
                        let quarter = (y - x) / 4.0;
                        // Only signed zeros fit inside this narrower-than-one-subnormal radius.
                        let radius = f64::from(f32::from_bits(1)) / f64::from(span + 1);
                        check_float_ranges::<f32>(
                            seed,
                            [(lo, hi), (edge, edge), (edge.min(0.0), edge.max(0.0)), (-radius, radius)],
                            &[(x + quarter, y - quarter)],
                            "empty finite f32 interval",
                        )?;
                    }
                }

                #[test]
                fn singleton_zero_keeps_drawn_bits() {
                    super::super::super::super::test_support::check(&any::<u64>(), |seed| {
                        let strategy = f32::range_strategy(-0.0, 0.0);
                        let (tried, returned) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |x| x.to_bits(),
                            |_| false,
                        );
                        prop_assert_eq!(returned, tried[0]);
                        Ok(())
                    });
                }

                #[test]
                fn shrink_ends_nearest_zero_when_every_value_fails() {
                    super::super::super::super::test_support::check(
                        &(any::<u64>(), -4_i8..=3),
                        |(seed, lo)| {
                            let (lo, hi) = (f32::from(lo), f32::from(lo) + 1.0);
                            let strategy = f32::range_strategy(lo.into(), hi.into());
                            let (tried, returned) =
                                super::super::super::super::test_support::failures(
                                    seed,
                                    &strategy,
                                    |&x| x,
                                    |_| false,
                                );

                            prop_assert!(tried.iter().all(|x| (lo..=hi).contains(x)));
                            prop_assert!(tried.iter().all(|x| x.to_bits() != (-0.0_f32).to_bits()));
                            let clamped = 0.0_f32.clamp(lo, hi);
                            let expected =
                                if clamped == 0.0 { 0.0_f32 } else { clamped.copysign(tried[0]) };
                            prop_assert_eq!(returned.to_bits(), expected.to_bits());
                            Ok(())
                        },
                    );
                }

                #[test]
                fn shrink_never_loses_failure_seen_nearest_zero() {
                    let inputs = (any::<u64>(), -4_i8..=3, 0_usize..=2);
                    super::super::super::super::test_support::check(
                        &inputs,
                        |(seed, lo, passing)| {
                            // One unit wide, so each end is the nearest to zero in turn.
                            let (lo, hi) = (f32::from(lo), f32::from(lo) + 1.0);
                            let (near, far) = (lo.abs().min(hi.abs()), lo.abs().max(hi.abs()));

                            let lost = super::super::super::super::test_support::witnessed_minimum(
                                seed,
                                &f32::range_strategy(lo.into(), hi.into()),
                                |x| usize::from(x.abs() > near) + usize::from(x.abs() >= far),
                                |class| (u8::from(class != 0) & u8::from(class == passing)) == 1,
                            );

                            prop_assert_eq!(lost, None);
                            Ok(())
                        },
                    );
                }
            }
        }

        pub mod refined_sample {
            pub mod refined_strategy {
                use proptest::prelude::*;

                use super::super::super::super::RefinedSample;
                use crate::boundary::float::{Finite, FloatInRange};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn samples_valid_refined_f32_values(
                        finite in f32::refined_strategy::<Finite>(),
                        ranged in f32::refined_strategy::<FloatInRange<0, 1, 1, 10>>(),
                    ) {
                        prop_assert!(finite.as_inner().is_finite());
                        prop_assert!(ranged.as_inner().is_finite());
                        prop_assert!((0.0_f64..=0.1_f64).contains(&f64::from(*ranged.as_inner())));
                    }
                }
            }
        }
    }

    mod f64 {
        pub mod float_sample {
            pub mod finite_strategy {
                use proptest::prelude::*;

                use super::super::super::super::FloatSample;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_produces_finite_f64(
                        samples in proptest::collection::vec(f64::finite_strategy(), 2..=6),
                    ) {
                        samples.into_iter().try_for_each(|value| {
                            let nonfinite_bits = (!value.is_finite()).then_some(value.to_bits());
                            prop_assert_eq!(nonfinite_bits, None, "unexpected f64 bits");
                            Ok(())
                        })?;
                    }
                }

                #[test]
                fn shrink_never_loses_failure_seen_nearest_zero() {
                    super::super::super::super::test_support::check(
                        &(any::<u64>(), 0_usize..=2),
                        |(seed, passing)| {
                            let (tried, end) = super::super::super::super::test_support::failures(
                                seed,
                                &f64::finite_strategy(),
                                |x| *x,
                                |_| false,
                            );
                            let negative = tried[0].is_sign_negative();
                            prop_assert!(tried.iter().all(|x| x.to_bits() != (-0.0_f64).to_bits()));
                            prop_assert!(
                                tried.iter().all(|x| *x == 0.0 || x.is_sign_negative() == negative)
                            );
                            prop_assert_eq!(end.to_bits(), 0.0_f64.to_bits());
                            let lost = super::super::super::super::test_support::witnessed_minimum(
                                seed,
                                &f64::finite_strategy(),
                                |x| usize::from(x.abs() > 0.0) + usize::from(x.abs() >= f64::MAX),
                                |class| (u8::from(class != 0) & u8::from(class == passing)) == 1,
                            );

                            prop_assert_eq!(lost, None);
                            Ok(())
                        },
                    );
                }
            }

            pub mod range_strategy {
                use proptest::prelude::*;

                use super::super::super::super::FloatSample;
                use super::super::super::check_float_ranges;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn produces_finite_f64_in_range(
                        a in -100_i16..=100_i16,
                        span in 1_i16..=50_i16,
                        bits in any::<u64>(),
                        seed in any::<u64>(),
                    ) {
                        let lo = f64::from(a);
                        let hi = f64::from(a + span);
                        let edge = if a == 0 { hi } else { lo };

                        let nan = f64::from_bits(bits | f64::NAN.abs().to_bits());
                        let zero = 0.0_f64.copysign(nan);
                        let infinity = f64::INFINITY.copysign(nan);
                        check_float_ranges::<f64>(
                            seed,
                            [(lo, hi), (edge, edge), (edge.min(0.0), edge.max(0.0)), (zero, zero)],
                            &[(nan, hi), (lo, nan), (hi, lo), (infinity, infinity)],
                            "empty finite f64 interval",
                        )?;
                    }
                }

                #[test]
                fn singleton_zero_keeps_drawn_bits() {
                    super::super::super::super::test_support::check(&any::<u64>(), |seed| {
                        let strategy = f64::range_strategy(-0.0, 0.0);
                        let (tried, returned) = super::super::super::super::test_support::failures(
                            seed,
                            &strategy,
                            |x| x.to_bits(),
                            |_| false,
                        );
                        prop_assert_eq!(returned, tried[0]);
                        Ok(())
                    });
                }

                #[test]
                fn shrink_ends_nearest_zero_when_every_value_fails() {
                    super::super::super::super::test_support::check(
                        &(any::<u64>(), -4_i8..=3),
                        |(seed, lo)| {
                            let (lo, hi) = (f64::from(lo), f64::from(lo) + 1.0);
                            let strategy = f64::range_strategy(lo, hi);
                            let (tried, returned) =
                                super::super::super::super::test_support::failures(
                                    seed,
                                    &strategy,
                                    |&x| x,
                                    |_| false,
                                );

                            prop_assert!(tried.iter().all(|x| (lo..=hi).contains(x)));
                            prop_assert!(tried.iter().all(|x| x.to_bits() != (-0.0_f64).to_bits()));
                            let clamped = 0.0_f64.clamp(lo, hi);
                            let expected =
                                if clamped == 0.0 { 0.0_f64 } else { clamped.copysign(tried[0]) };
                            prop_assert_eq!(returned.to_bits(), expected.to_bits());
                            Ok(())
                        },
                    );
                }

                #[test]
                fn shrink_never_loses_failure_seen_nearest_zero() {
                    let inputs = (any::<u64>(), -4_i8..=3, 0_usize..=2);
                    super::super::super::super::test_support::check(
                        &inputs,
                        |(seed, lo, passing)| {
                            // One unit wide, so each end is the nearest to zero in turn.
                            let (lo, hi) = (f64::from(lo), f64::from(lo) + 1.0);
                            let (near, far) = (lo.abs().min(hi.abs()), lo.abs().max(hi.abs()));

                            let lost = super::super::super::super::test_support::witnessed_minimum(
                                seed,
                                &f64::range_strategy(lo, hi),
                                |x| usize::from(x.abs() > near) + usize::from(x.abs() >= far),
                                |class| (u8::from(class != 0) & u8::from(class == passing)) == 1,
                            );

                            prop_assert_eq!(lost, None);
                            Ok(())
                        },
                    );
                }
            }
        }

        pub mod refined_sample {
            pub mod refined_strategy {
                use proptest::prelude::*;

                use super::super::super::super::RefinedSample;
                use crate::boundary::float::{Finite, FloatInRange};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn samples_valid_refined_f64_values(
                        finite in f64::refined_strategy::<Finite>(),
                        ranged in f64::refined_strategy::<FloatInRange<-3, 2, 9, 4>>(),
                    ) {
                        prop_assert!(finite.as_inner().is_finite());
                        prop_assert!(ranged.as_inner().is_finite());
                        prop_assert!((-1.5_f64..=2.25_f64).contains(ranged.as_inner()));
                    }
                }
            }
        }
    }

    mod float_finite_strategy {
        use proptest::prelude::*;

        use super::super::float_finite_strategy;
        use super::super::test_support::{FloatFiniteF32Dom, FloatFiniteF64Dom};
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_finite_domains(
                samples in proptest::collection::vec((
                    float_finite_strategy::<FloatFiniteF32Dom>(),
                    float_finite_strategy::<FloatFiniteF64Dom>(),
                ), 2..=4),
            ) {
                samples.into_iter().try_for_each(|(left, right)| {
                    prop_assert!(left.as_inner().is_finite());
                    prop_assert!(right.as_inner().is_finite());
                    Ok(())
                })?;
            }
        }
    }

    mod float_range_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::float_range_strategy;
        use super::super::test_support::{FloatRangeF32Dom, FloatRangeF64Dom};
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_ranged_domains(
                samples in proptest::collection::vec((
                    float_range_strategy::<FloatRangeF32Dom>(0, 1, 1, 1),
                    float_range_strategy::<FloatRangeF64Dom>(1, 4, 3, 4),
                    float_range_strategy::<FloatRangeF32Dom>(0, 1, 0, 1),
                    float_range_strategy::<FloatRangeF32Dom>(3, 5, 2, 3),
                ), 2..=4),
                n in (1_i64 << 53)..i64::MAX,
            ) {
                samples.into_iter().try_for_each(|(unit, middle, zero, ratio)| {
                    prop_assert!((0.0..=1.0).contains(unit.as_inner()));
                    prop_assert!((0.25..=0.75).contains(middle.as_inner()));
                    prop_assert!((0.0..=0.0).contains(zero.as_inner()));
                    // Widening first makes both products exact for every f32.
                    let x = f64::from(*ratio.as_inner());
                    prop_assert!(x * 5.0 >= 3.0);
                    prop_assert!(x * 3.0 <= 2.0);
                    Ok(())
                })?;

                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let zero = "zero denominator in rational float interval";
                let inverted = "inverted rational float interval";
                [
                    (n, 0, n, 1, zero),
                    (n, 1, n, 0, zero),
                    (n + 1, 1, n, 1, inverted),
                    (n + 1, 2 * n.unsigned_abs(), 1, 2, inverted),
                ].into_iter().try_for_each(|(a, b, c, d, reason)| {
                    let err = float_range_strategy::<FloatRangeF32Dom>(a, b, c, d)
                        .new_tree(&mut runner)
                        .err()
                        .unwrap();
                    prop_assert_eq!(err.message(), reason);
                    let err = float_range_strategy::<FloatRangeF64Dom>(a, b, c, d)
                        .new_tree(&mut runner)
                        .err()
                        .unwrap();
                    prop_assert_eq!(err.message(), reason);
                    Ok(())
                })?;
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_domain_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};
        use rust_decimal::Decimal;

        use super::super::decimal_domain_strategy;
        use super::super::test_support::{DecDom, OpaqueSchema, TestDom, check, witnessed_minimum};
        use crate::boundary::decimal::DecimalMaxScale;
        use crate::kernel::DomainType;

        type AnyDecPropDom = TestDom<Decimal, DecimalMaxScale<28>, OpaqueSchema>;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_decimals(
                samples in proptest::collection::vec((
                    decimal_domain_strategy::<DecDom>(1, 2, 10_000, 2, 2),
                    decimal_domain_strategy::<AnyDecPropDom>(1, 3, 999, 3, 2),
                    decimal_domain_strategy::<AnyDecPropDom>(-999, 3, -1, 3, 2),
                    decimal_domain_strategy::<AnyDecPropDom>(10, 0, 20, 0, 28),
                    decimal_domain_strategy::<AnyDecPropDom>(-20, 0, -10, 0, 28),
                    decimal_domain_strategy::<AnyDecPropDom>(0, 40, 0, 40, 28),
                ), 2..=6),
                index in any::<i64>(),
                scale in 0_u32..=27,
            ) {
                samples.into_iter().try_for_each(|(amount, pos, neg, wide_pos, wide_neg, zero)| {
                    prop_assert!((Decimal::new(1, 2)..=Decimal::from(100)).contains(amount.as_inner()));
                    prop_assert!(amount.as_inner().normalize().scale() <= 2);
                    prop_assert!(amount.as_inner().scale() <= 28);
                    prop_assert!((Decimal::new(1, 3)..=Decimal::new(999, 3)).contains(pos.as_inner()));
                    prop_assert!(pos.as_inner().normalize().scale() <= 2);
                    prop_assert!((Decimal::new(-999, 3)..=Decimal::new(-1, 3)).contains(neg.as_inner()));
                    prop_assert!(neg.as_inner().normalize().scale() <= 2);
                    prop_assert!((Decimal::from(10)..=Decimal::from(20)).contains(wide_pos.as_inner()));
                    prop_assert!((Decimal::from(-20)..=Decimal::from(-10)).contains(wide_neg.as_inner()));
                    prop_assert!(zero.as_inner().is_zero());
                    Ok(())
                })?;

                // At one extra decimal place, digits 1..=9 lie strictly between adjacent grid points.
                let base = i128::from(index) * 10;
                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let err = decimal_domain_strategy::<AnyDecPropDom>(
                    base + 1, scale + 1, base + 9, scale + 1, scale,
                ).new_tree(&mut runner).err().unwrap();
                prop_assert_eq!(err.message(), "empty decimal grid within max_allowed_scale");
            }
        }

        #[test]
        fn shrink_never_loses_failure_seen_nearest_zero() {
            let inputs = (any::<u64>(), -9_i128..=5, 1_i128..=9, any::<u16>());
            check(&inputs, |(seed, lo, extra, passing)| {
                let hi = lo + extra;
                let strategy = decimal_domain_strategy::<AnyDecPropDom>(lo, 1, hi, 1, 1);
                let least = usize::try_from(0.clamp(lo, hi).unsigned_abs()).unwrap();

                let lost = witnessed_minimum(
                    seed,
                    &strategy,
                    |value| {
                        let d = value.as_inner().normalize();
                        usize::try_from(d.mantissa().unsigned_abs() * 10_u128.pow(1 - d.scale()))
                            .unwrap()
                    },
                    |distance| {
                        (u8::from(distance != least) & u8::from((passing >> distance) & 1 == 1))
                            == 1
                    },
                );

                prop_assert_eq!(lost, None);
                Ok(())
            });
        }
    }

    #[cfg(feature = "chrono")]
    mod date_range_strategy {
        use chrono::Datelike;
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::date_range_strategy;
        use super::super::test_support::{check, witnessed_minimum};
        use crate::boundary::date::ymd_to_ce_days;

        proptest! {
            #![proptest_config(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })]

            #[test]
            fn produces_dates_within_range(
                (lo, hi, dates, singleton) in (0_i32..=3650).prop_flat_map(|span| {
                    let lo = ymd_to_ce_days(2025, 1, 1).unwrap();
                    let hi = lo + span;
                    let dates = proptest::array::uniform4(date_range_strategy(lo, hi));
                    (Just(lo), Just(hi), dates, date_range_strategy(hi, hi))
                }),
            ) {
                dates.into_iter().try_for_each(|date| {
                    prop_assert!((lo..=hi).contains(&date.num_days_from_ce()));
                    Ok(())
                })?;
                prop_assert_eq!(singleton.num_days_from_ce(), hi);

                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let inverted = date_range_strategy(hi + 1, lo);
                let reason = inverted.new_tree(&mut runner).err().unwrap();
                prop_assert_eq!(reason.message(), "empty NaiveDate interval");
            }
        }

        #[test]
        fn shrink_reaches_day_nearest_zero_when_every_day_fails() {
            check(&any::<u64>(), |seed| {
                for (lo, hi, expected) in [(1, 3, 1), (-8, -5, -5), (-3, 2, 0)] {
                    let strategy = date_range_strategy(lo, hi);
                    let (_, returned) = super::super::test_support::failures(
                        seed,
                        &strategy,
                        Datelike::num_days_from_ce,
                        |_| false,
                    );
                    prop_assert_eq!(returned, expected);
                }
                Ok(())
            });
        }

        #[test]
        fn shrink_never_loses_failure_seen_nearest_day_zero() {
            let inputs = (any::<u64>(), -9_i32..=5, 1_i32..=9, any::<u16>());
            check(&inputs, |(seed, lo, extra, passing)| {
                let hi = lo + extra;
                let strategy = date_range_strategy(lo, hi);
                let least = usize::try_from(0.clamp(lo, hi).unsigned_abs()).unwrap();

                let lost = witnessed_minimum(
                    seed,
                    &strategy,
                    |date| usize::try_from(date.num_days_from_ce().unsigned_abs()).unwrap(),
                    |distance| {
                        (u8::from(distance != least) & u8::from((passing >> distance) & 1 == 1))
                            == 1
                    },
                );

                prop_assert_eq!(lost, None);
                Ok(())
            });
        }
    }

    #[cfg(feature = "url")]
    mod http_url_strategy {
        #[test]
        fn samples_url_shapes() {
            use super::super::test_support::sampling;
            sampling::vary(sampling::url_shapes);
            sampling::vary(|seed| {
                sampling::url_path_shrinks(seed);
            });
        }

        use proptest::prelude::*;

        use super::super::http_url_strategy;
        use super::super::test_support::UrlDom;
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_http_urls(
                urls in proptest::collection::vec(http_url_strategy::<UrlDom>(), 2..=6),
            ) {
                urls.into_iter().try_for_each(|u| {
                    let url = u.as_inner();
                    prop_assert!(["http", "https"].contains(&url.scheme()));
                    prop_assert!(url.host_str().is_some());
                    Ok(())
                })?;
            }
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version_strategy {
        use proptest::prelude::*;
        use uuid::Variant;

        use super::super::test_support::UuidDom;
        use super::super::uuid_version_strategy;
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_rfc9562_uuids(
                ids in proptest::collection::vec(uuid_version_strategy::<UuidDom, 7>(), 2..=6),
            ) {
                ids.into_iter().try_for_each(|id| {
                    prop_assert_eq!(id.as_inner().get_variant(), Variant::RFC4122);
                    prop_assert_eq!(id.as_inner().get_version_num(), 7);
                    Ok(())
                })?;
            }
        }
    }

    mod bounded_vec_strategy {
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicUsize, Ordering};

        use proptest::prelude::*;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        use super::super::bounded_vec_strategy;
        use super::super::test_support::{check, failures, witnessed_minimum};

        #[test]
        fn empty_float_intersections_yield_empty_vectors() {
            use crate::boundary::testing::test_support::sampling;

            sampling::vary(sampling::floats);
        }

        #[test]
        fn distinguishes_empty_domains_from_child_errors() {
            use crate::boundary::testing::test_support::sampling;

            sampling::vary(sampling::empty_child);
        }

        static PROP_BUILDS: AtomicUsize = AtomicUsize::new(0);

        #[derive(Debug, Clone, Copy)]
        struct PropCounted;

        impl Arbitrary for PropCounted {
            type Parameters = ();
            type Strategy = Just<Self>;

            fn arbitrary_with((): ()) -> Self::Strategy {
                PROP_BUILDS.fetch_add(1, Ordering::SeqCst);
                Just(Self)
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_vecs_within_bounds(
                lo in 0_usize..=3_usize,
                span in 0_usize..=4_usize,
                seed in any::<u64>(),
            ) {
                let hi = lo + span;
                let cfg = || Config {
                    cases: 4,
                    rng_seed: RngSeed::Fixed(seed),
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg())
                    .run(&bounded_vec_strategy::<u8>(lo, hi), |v| {
                        prop_assert!((lo..=hi).contains(&v.len()));
                        Ok(())
                    })
                    .unwrap();
                let mut runner = TestRunner::new(cfg());
                let empty_tree = proptest::strategy::Strategy::new_tree(
                    &bounded_vec_strategy::<u8>(0, 0),
                    &mut runner,
                )
                .unwrap();
                prop_assert_eq!(
                    proptest::strategy::ValueTree::current(&empty_tree),
                    alloc::vec::Vec::<u8>::new()
                );
                prop_assert!(
                    proptest::strategy::Strategy::new_tree(
                        &bounded_vec_strategy::<u8>(lo + 1, lo),
                        &mut runner,
                    )
                    .is_err()
                );
                // S15-13: fixed-length vec shrinks strictly monotonically without length regrowth.
                let fixed_v = bounded_vec_strategy::<u8>(1, 1);
                let mut tree = fixed_v.new_tree(&mut runner).unwrap();
                let mut previous: [u8; 1] = tree.current().try_into().unwrap();
                while tree.simplify() {
                    let next: [u8; 1] = tree.current().try_into().unwrap();
                    prop_assert!(next < previous, "{previous:?} shrank to {next:?}");
                    previous = next;
                }
                prop_assert_eq!(previous, [0]);
                PROP_BUILDS.store(0, Ordering::SeqCst);
                let cap_one = bounded_vec_strategy::<PropCounted>(0, 1);
                prop_assert_eq!(PROP_BUILDS.load(Ordering::SeqCst), 0);
                let mut demanded = false;
                for _ in 0..4 {
                    demanded |= !cap_one.new_tree(&mut runner).unwrap().current().is_empty();
                    prop_assert_eq!(PROP_BUILDS.load(Ordering::SeqCst), usize::from(demanded));
                }

                // Both maxima exceed the ordinary span, on opposite sides of the cutoff.
                [64 - span, 65 + span].into_iter().try_for_each(|max| {
                    let len = bounded_vec_strategy::<u8>(lo, max)
                        .new_tree(&mut runner).unwrap().current().len();
                    let upper = if max <= 64 { max } else { lo + 16 };
                    prop_assert!((lo..=upper).contains(&len));
                    Ok(())
                })?;
            }
        }

        #[test]
        fn shrink_never_loses_shortest_failure_seen() {
            let inputs = (any::<u64>(), 0_usize..=3, 1_usize..=20, any::<u32>());
            check(&inputs, |(seed, min, extra, passing)| {
                let strategy = bounded_vec_strategy::<()>(min, min + extra);

                let lost = witnessed_minimum(seed, &strategy, Vec::len, |len| {
                    (u8::from(len != min) & u8::from((passing >> len) & 1 == 1)) == 1
                });

                prop_assert_eq!(lost, None);
                Ok(())
            });
        }

        #[test]
        fn shrink_reaches_shortest_failing_length_within_default_budget() {
            check(&(any::<u64>(), 0_usize..=40, 57_usize..=64), |(seed, min, least)| {
                let strategy = bounded_vec_strategy::<()>(min, 64);
                let least = least.min(super::super::test_support::start(seed, &strategy).len());

                let (_, returned) = failures(seed, &strategy, Vec::len, |&len| len < least);

                prop_assert_eq!(returned, least);
                Ok(())
            });
        }

        #[test]
        fn prefix_search_draws_each_item_once() {
            check(&(any::<u64>(), 2_usize..=128), |(seed, count)| {
                let found = super::super::test_support::prefix_draws(seed, count);
                prop_assert_eq!(found, (count, count - 1));
                Ok(())
            });
        }

        #[test]
        fn rejected_item_preserves_next_draw() {
            check(&any::<u64>(), |seed| {
                let (actual, expected) = super::super::test_support::draws_after_rejection(seed);
                prop_assert_eq!(actual, expected);
                Ok(())
            });
        }

        #[test]
        fn shrink_keeps_only_failing_item() {
            check(&(any::<u64>(), 1_usize..=20, 1_u8..=250), |(seed, max, least)| {
                let strategy = bounded_vec_strategy::<u8>(1, max);
                let first = super::super::test_support::start(seed, &strategy);
                let least = least.min(*first.iter().max().unwrap());
                let passes = |items: &Vec<u8>| items.iter().all(|&n| n < least);

                let (_, returned) = failures(seed, &strategy, Vec::clone, passes);

                prop_assert_eq!(returned, [least]);
                Ok(())
            });
        }
    }

    mod vec_domain_strategy {
        use proptest::prelude::*;

        use super::super::test_support::VecDom;
        use super::super::vec_domain_strategy;
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_vec_domains(
                samples in proptest::collection::vec(vec_domain_strategy::<VecDom, u8>(1, 4), 2..=4),
            ) {
                samples.into_iter().try_for_each(|v| {
                    prop_assert!((1..=4).contains(&v.as_inner().len()));
                    Ok(())
                })?;
            }
        }
    }

    mod vec_distinct_domain_strategy {
        use alloc::collections::BTreeSet;
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::test_support::DistinctVecDom;
        use super::super::vec_distinct_domain_strategy;
        use crate::kernel::DomainType;

        #[test]
        fn restoring_distinct_items_skips_occupied_key() {
            use alloc::boxed::Box;

            use proptest::strategy::ValueTree;

            use super::super::test_support::check;
            use super::super::{DistinctVecTree, all_distinct_ord};

            check(&(1_u16..=1000), |n| {
                let mut tree = DistinctVecTree::new(
                    alloc::vec![
                        Box::new(Just(3 * n)),
                        Box::new(proptest::num::u16::BinarySearch::new(4 * n)),
                    ],
                    1,
                    Box::new(all_distinct_ord),
                );
                prop_assert!(!tree.complicate());
                for remaining in [4 * n, 3 * n] {
                    prop_assert!(tree.simplify());
                    prop_assert_eq!(tree.current(), [remaining]);
                    prop_assert!(tree.complicate());
                    prop_assert_eq!(tree.current(), [3 * n, 4 * n]);
                }
                prop_assert!(tree.simplify());
                prop_assert_eq!(tree.current(), [3 * n, 2 * n]);
                // The first step back lands on the occupied key 3n.
                prop_assert!(tree.complicate());
                let restored = tree.current();
                prop_assert_eq!(restored[0], 3 * n);
                prop_assert!((3 * n + 1..=4 * n).contains(&restored[1]));
                Ok(())
            });
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_distinct_vec_domains(
                samples in proptest::collection::vec(
                    vec_distinct_domain_strategy::<DistinctVecDom, u16>(1, 4), 2..=4,
                ),
            ) {
                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let hi = samples.len();
                let inverted = vec_distinct_domain_strategy::<DistinctVecDom, u16>(hi + 1, hi);
                let err = inverted.new_tree(&mut runner).err().unwrap();
                prop_assert_eq!(err.message(), "empty distinct vec length interval");
                let empty = vec_distinct_domain_strategy::<DistinctVecDom, u16>(0, 0);
                prop_assert!(empty.new_tree(&mut runner).is_err());

                samples.into_iter().try_for_each(|v| {
                    let slice = v.as_inner();
                    prop_assert!((1..=4).contains(&slice.len()));
                    let unique: BTreeSet<u16> = slice.iter().copied().collect();
                    prop_assert_eq!(unique.len(), slice.len());
                    Ok(())
                })?;
            }
        }
    }

    mod vec_distinct_by_domain_strategy {
        use alloc::collections::BTreeSet;
        use alloc::vec::Vec;

        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::test_support::{OpaqueSchema, TestDom};
        use super::super::vec_distinct_by_domain_strategy;
        use crate::composition::And;
        use crate::kernel::DomainType;
        use crate::primitive::{
            DistinctBy, DistinctChecker, DuplicateError, LenItems, check_distinct_by,
        };

        fn pair_key(pair: &(u16, u8)) -> &u16 {
            &pair.0
        }

        struct PairKeyPropChecker;

        impl DistinctChecker<(u16, u8)> for PairKeyPropChecker {
            fn check_distinct(items: &[(u16, u8)]) -> Result<(), DuplicateError> {
                check_distinct_by(items, pair_key)
            }
        }

        type DistinctByPairPropDom = TestDom<
            Vec<(u16, u8)>,
            And<LenItems<1, 4>, DistinctBy<PairKeyPropChecker>>,
            OpaqueSchema,
        >;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_distinct_by_vec_domains(
                samples in proptest::collection::vec(
                    vec_distinct_by_domain_strategy::<DistinctByPairPropDom, _, _, _>(
                        1, 4, pair_key,
                    ), 2..=4,
                ),
            ) {
                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let hi = samples.len();
                let inverted = vec_distinct_by_domain_strategy::<DistinctByPairPropDom, _, _, _>(
                    hi + 1, hi, pair_key,
                );
                let err = inverted.new_tree(&mut runner).err().unwrap();
                prop_assert_eq!(err.message(), "empty distinct-by vec length interval");
                let empty = vec_distinct_by_domain_strategy::<DistinctByPairPropDom, _, _, _>(
                    0, 0, pair_key,
                );
                prop_assert!(empty.new_tree(&mut runner).is_err());

                samples.into_iter().try_for_each(|v| {
                    let slice = v.as_inner();
                    prop_assert!((1..=4).contains(&slice.len()));
                    let unique: BTreeSet<u16> = slice.iter().map(|(k, _)| *k).collect();
                    prop_assert_eq!(unique.len(), slice.len());
                    Ok(())
                })?;
            }
        }
    }

    mod distinct_vec_strategy {
        pub mod strategy {
            pub mod new_tree {
                use proptest::prelude::*;
                use proptest::strategy::ValueTree;
                use proptest::test_runner::TestRunner;

                use super::super::super::super::DistinctVecStrategy;
                use super::super::super::super::test_support::scripted::{
                    expected_start, scripted_child, scripted_draws,
                };

                #[test]
                fn stops_at_draw_limit() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(2..=u8::MAX), |input| {
                        methods::distinct(input);
                        Ok(())
                    });
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn starts_with_first_occurrence_of_each_scripted_value(
                        (draws, pick) in scripted_draws(),
                    ) {
                        let (target, expected) = expected_start(&draws, pick, |probe| *probe);
                        let strat = DistinctVecStrategy {
                            len_strat: Just(target).boxed(),
                            elem_strat: scripted_child(draws),
                            min_len: target,
                        };

                        let start =
                            strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                        prop_assert_eq!(start, expected);
                    }
                }
            }
        }
    }

    mod distinct_by_vec_strategy {
        pub mod strategy {
            pub mod new_tree {
                use proptest::prelude::*;
                use proptest::strategy::ValueTree;
                use proptest::test_runner::TestRunner;

                use super::super::super::super::DistinctByVecStrategy;
                use super::super::super::super::test_support::scripted::{
                    expected_start, probe_key, scripted_child, scripted_draws,
                };

                #[test]
                fn checks_projected_keys_and_draw_limit() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(2..=u8::MAX), |input| {
                        methods::by_key(input);
                        Ok(())
                    });
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn starts_with_first_payload_of_each_scripted_key(
                        (draws, pick) in scripted_draws(),
                    ) {
                        let (target, expected) =
                            expected_start(&draws, pick, |probe| probe.cells[probe.axis]);
                        let strat = DistinctByVecStrategy {
                            len_strat: Just(target).boxed(),
                            elem_strat: scripted_child(draws),
                            min_len: target,
                            key_fn: probe_key,
                            _key: core::marker::PhantomData,
                        };

                        let start =
                            strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                        prop_assert_eq!(start, expected);
                    }
                }
            }
        }
    }

    mod distinct_pred_vec_strategy {
        pub mod strategy {
            pub mod new_tree {
                use alloc::vec::Vec;

                use proptest::prelude::*;
                use proptest::strategy::ValueTree;
                use proptest::test_runner::TestRunner;

                use super::super::super::super::test_support::scripted::{
                    Probe, expected_start, probe_keys_distinct, scripted_child, scripted_draws,
                };
                use super::super::super::super::{DistinctPredVecStrategy, all_distinct_ord};
                use crate::algebra::PredicateSchema;
                use crate::primitive::Distinct;

                #[test]
                fn recovers_pair_from_rejected_draws() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(2..=u8::MAX), |input| {
                        methods::partners(input);
                        Ok(())
                    });
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn distinct_starts_with_first_occurrence_of_each_scripted_value(
                        (draws, pick) in scripted_draws(),
                    ) {
                        let (target, expected) = expected_start(&draws, pick, |probe| *probe);
                        let strat = DistinctPredVecStrategy::<Probe> {
                            len_strat: Just(target).boxed(),
                            elem_strat: scripted_child(draws),
                            min_len: target,
                            multiple: false,
                            is_fresh: <Distinct as PredicateSchema<Vec<Probe>>>::__vec_last_is_fresh,
                            is_valid: all_distinct_ord,
                            order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                        };

                        let start =
                            strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                        prop_assert_eq!(start, expected);
                    }

                    #[test]
                    fn distinct_by_starts_with_first_payload_of_each_scripted_key(
                        (draws, pick) in scripted_draws(),
                    ) {
                        let (target, expected) =
                            expected_start(&draws, pick, |probe| probe.cells[probe.axis]);
                        let strat = DistinctPredVecStrategy::<Probe> {
                            len_strat: Just(target).boxed(),
                            elem_strat: scripted_child(draws),
                            min_len: target,
                            multiple: false,
                            is_fresh: probe_keys_distinct,
                            is_valid: probe_keys_distinct,
                            order: <crate::LenItems<0, 1> as crate::PredicateSchema<_>>::__vec_order,
                        };

                        let start =
                            strat.new_tree(&mut TestRunner::deterministic()).unwrap().current();

                        prop_assert_eq!(start, expected);
                    }
                }
            }
        }
    }

    mod distinct_vec_tree {
        pub mod value_tree {
            pub mod current {
                #[test]
                fn omits_removed_items() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(2..=u8::MAX), |input| {
                        methods::vec_current(input);
                        Ok(())
                    });
                }
            }

            pub mod complicate {
                #[test]
                fn restores_removals_and_items() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(2..=u8::MAX), |input| {
                        methods::vec_complicate(input);
                        Ok(())
                    });
                }
            }

            pub mod simplify {
                use proptest::prelude::*;
                use proptest::sample::Index;
                use proptest::test_runner::TestError;

                use super::super::super::super::test_support::bit_rows::{
                    self, Route, legal, reductions, seeds,
                };
                use super::super::super::super::test_support::collision::{high_key_pair, shrink};

                #[test]
                fn advances_past_fixed_item() {
                    use super::super::super::super::test_support::{check, methods};
                    check(&(2..=u8::MAX), |input| {
                        methods::vec_simplify(input);
                        Ok(())
                    });
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn leaves_no_single_bit_to_clear_after_removals(
                        draws in Just([0_u8, 1, 2, 3, 4, 5, 6, 7]).prop_shuffle(),
                        len in 2_usize..=6,
                        keep in 1_usize..=6,
                        route in proptest::sample::select(&Route::ALL[..]),
                    ) {
                        let mut start = alloc::vec::Vec::new();
                        for row in draws.into_iter().take(len) {
                            start.push(row);
                            start.truncate(start.len() - usize::from(!legal(&start, route.mask())));
                        }
                        let keep = keep.min(start.len());
                        let fails = |rows: &[u8]| rows.len() >= keep;
                        let (seen, end) = bit_rows::shrink((route, &seeds()), &start, 1, &fails);
                        prop_assert!(seen.iter().all(|rows| legal(rows, route.mask())));
                        prop_assert_eq!(end.len(), keep);
                        prop_assert_eq!(reductions(&end, route.mask(), &fails).len(), 0);
                    }

                    /// Failing pairs have a high item at least `threshold`, so the
                    /// minimal valid counterexample has high item `max(threshold, 64)`
                    /// and low item `0`.
                    #[test]
                    fn stops_at_failure_boundary_past_collisions(
                        low in 0_u8..64,
                        high in 64_u8..=255,
                        high_first in any::<bool>(),
                        pick in any::<Index>(),
                    ) {
                        let threshold = u8::try_from(pick.index(usize::from(high) + 1)).unwrap();
                        let (start, expected) = if high_first {
                            ([high, low], alloc::vec![threshold.max(64), 0])
                        } else {
                            ([low, high], alloc::vec![0, threshold.max(64)])
                        };
                        let fails = |v: &alloc::vec::Vec<u8>| v.iter().any(|&n| n >= threshold);

                        let (seen, result) = shrink(high_key_pair(start[0], start[1]), fails);

                        prop_assert!(seen
                            .iter()
                            .all(|v| (v.len(), v.iter().filter(|&&n| n < 64).count()) == (2, 1)));
                        prop_assert_eq!(seen.iter().rev().find(|v| fails(v)), Some(&expected));
                        prop_assert_eq!(result, Err(TestError::Fail("fails".into(), expected)));
                    }
                }
            }
        }
    }

    mod bounded_map_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::bounded_map_strategy;

        #[test]
        fn equal_keys() {
            super::super::test_support::check(&(1_u8..=255), |n| {
                super::super::test_support::equal_keys(n);
                Ok(())
            });
        }

        #[test]
        fn sampler_restores_unique_keys() {
            use super::super::test_support::{check, map_shrinks};

            check(&(any::<u8>(), 2_usize..=6), |(seed, len)| {
                map_shrinks(seed, len);
                Ok(())
            });
        }

        #[test]
        fn samples_finite_key_and_collection_lengths() {
            use crate::boundary::testing::test_support::sampling;

            sampling::vary(sampling::finite_lengths);
        }

        #[test]
        fn samples_character_positions_in_trimmed_strings() {
            use crate::boundary::testing::test_support::sampling;

            sampling::vary(sampling::placements);
        }

        #[test]
        fn draws_only_the_first_boolean_key() {
            use crate::boundary::testing::test_support::sampling;

            sampling::vary(sampling::boolean_draws);
        }

        #[test]
        fn respects_boolean_cardinality() {
            use crate::boundary::testing::test_support::sampling;

            sampling::vary(sampling::booleans);
        }

        #[test]
        fn samples_unicode_scalars_with_and_without_trimming() {
            use crate::boundary::testing::test_support::sampling;

            sampling::vary(sampling::scalars);
            sampling::vary(sampling::trimmed_scalars);
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_maps_within_bounds(
                (lo, hi, ranged) in (0_usize..=2, 1_usize..=3).prop_flat_map(|(lo, span)| {
                    let hi = lo + span;
                    let maps = proptest::array::uniform3(bounded_map_strategy::<u8, u16>(lo, hi));
                    (Just(lo), Just(hi), maps)
                }),
                (size, fixed) in (1_usize..=16).prop_flat_map(|size| {
                    (Just(size), bounded_map_strategy::<u8, u16>(size, size))
                }),
                empty in bounded_map_strategy::<u8, u16>(0, 0),
                invalid_hi in 0_usize..=5,
            ) {
                ranged.into_iter()
                    .map(|map| (lo..=hi, map))
                    .chain([(size..=size, fixed), (0..=0, empty)])
                    .try_for_each(|(bounds, map)| {
                        prop_assert!(bounds.contains(&map.len()));
                        Ok(())
                    })?;

                let mut runner = TestRunner::new(Config {
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let inverted = bounded_map_strategy::<u8, u16>(invalid_hi + 1, invalid_hi);
                let err = inverted.new_tree(&mut runner).err().unwrap();
                prop_assert_eq!(err.message(), "empty map length interval");
            }
        }
    }

    mod map_domain_strategy {
        use proptest::prelude::*;

        use super::super::map_domain_strategy;
        use super::super::test_support::MapDom;
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn produces_admissible_map_domains(
                samples in proptest::collection::vec(
                    map_domain_strategy::<MapDom, u8, u16>(1, 3), 2..=4,
                ),
            ) {
                samples.into_iter().try_for_each(|m| {
                    prop_assert!((1..=3).contains(&m.as_inner().len()));
                    Ok(())
                })?;
            }
        }
    }

    mod char_set {
        pub mod arbitrary {
            pub mod arbitrary_with {
                use proptest::prelude::*;

                use crate::algebra::CharSet;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 64,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn generates_valid_char_sets(cs in any::<CharSet>()) {
                        prop_assert_eq!(cs.is_empty(), cs.ascii_mask == 0 && !cs.allow_non_ascii);
                    }
                }
            }
        }
    }

    mod schema {
        pub mod arbitrary {
            pub mod arbitrary_with {
                use proptest::prelude::*;

                use crate::algebra::Schema;

                #[test]
                fn generates_well_formed_schemas() {
                    use proptest::test_runner::{Config, TestRunner};

                    TestRunner::new(Config {
                        cases: 128,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    })
                    .run(&any::<Schema>(), |schema| {
                        if let Schema::ClosedSet { variants, .. } = &schema {
                            for (i, label) in variants.iter().enumerate() {
                                prop_assert!(!variants[..i].contains(label));
                            }
                        }
                        prop_assert_eq!(schema.intersect(&Schema::Opaque), schema);
                        Ok(())
                    })
                    .unwrap();
                }
            }
        }
    }

    mod total_map {
        pub mod arbitrary {
            pub mod arbitrary_with {
                #[test]
                fn samples_ordered_slots() {
                    use super::super::super::super::test_support::sampling;
                    sampling::vary(sampling::ordered_slots);
                }

                use proptest::prelude::*;

                use super::super::super::super::test_support::TestTier;
                use crate::primitive::TotalMap;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn generates_complete_total_maps(map in any::<TotalMap<TestTier, u16>>()) {
                        prop_assert_eq!(map.get(TestTier::Free), &map[TestTier::Free]);
                        prop_assert_eq!(map.get(TestTier::Pro), &map[TestTier::Pro]);
                    }
                }
            }
        }
    }

    mod vec {
        pub mod refined_sample {
            pub mod refined_strategy {
                use alloc::vec::Vec;

                use proptest::prelude::*;

                use super::super::super::super::RefinedSample;
                use crate::algebra::{PredicateSchema, Schema};
                use crate::kernel::Predicate;
                use crate::primitive::{
                    Distinct, DistinctBy, DistinctChecker, DuplicateError, LenItems,
                    check_distinct_by,
                };

                #[test]
                fn rejects_unattainable_distinct_counts() {
                    use crate::boundary::testing::test_support::sampling;

                    sampling::vary(sampling::single);
                }

                #[test]
                fn checks_distinct_projections_across_prefixes() {
                    use crate::boundary::testing::test_support::sampling;

                    sampling::vary(sampling::prefix);
                }

                struct U8Key;
                impl DistinctChecker<u8> for U8Key {
                    fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
                        check_distinct_by(items, |x| x)
                    }
                }

                struct OpaqueVecPropPred;
                impl Predicate<Vec<u8>> for OpaqueVecPropPred {
                    type Error = ();
                    fn check(_value: &Vec<u8>) -> Result<(), ()> {
                        Ok(())
                    }
                }
                impl PredicateSchema<Vec<u8>> for OpaqueVecPropPred {
                    fn schema() -> Schema {
                        Schema::Opaque
                    }
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn samples_valid_refined_vecs(
                        bounded in Vec::<u8>::refined_strategy::<LenItems<1, 4>>(),
                        distinct in Vec::<u8>::refined_strategy::<Distinct>(),
                        distinct_by in Vec::<u8>::refined_strategy::<
                            crate::composition::And<LenItems<3, 3>, DistinctBy<U8Key>>,
                        >(),
                        opaque in Vec::<u8>::refined_strategy::<OpaqueVecPropPred>(),
                    ) {
                        prop_assert!((1..=4).contains(&bounded.as_inner().len()));
                        prop_assert!(Distinct::check(distinct.as_inner()).is_ok());
                        prop_assert_eq!(distinct_by.as_inner().len(), 3);
                        prop_assert!(DistinctBy::<U8Key>::check(distinct_by.as_inner()).is_ok());
                        prop_assert!(opaque.as_inner().len() <= 16);
                        let mut runner = proptest::test_runner::TestRunner::new(
                            proptest::test_runner::Config {
                                cases: 2,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            },
                        );
                        let mut tree = proptest::strategy::Strategy::new_tree(
                            &Vec::<u8>::refined_strategy::<
                                crate::composition::And<LenItems<1, 1>, Distinct>,
                            >(),
                            &mut runner,
                        )
                        .unwrap();
                        while proptest::strategy::ValueTree::simplify(&mut tree) {}
                        let shrunk = proptest::strategy::ValueTree::current(&tree);
                        prop_assert_eq!(shrunk.as_inner(), &[0]);
                    }
                }
            }
        }
    }

    mod b_tree_map {
        pub mod refined_sample {
            pub mod refined_strategy {
                use alloc::collections::BTreeMap;

                use proptest::prelude::*;

                use super::super::super::super::RefinedSample;
                use crate::algebra::{PredicateSchema, Schema};
                use crate::kernel::Predicate;
                use crate::primitive::LenEntries;

                struct UnboundedMapPropPred;
                impl Predicate<BTreeMap<u16, u8>> for UnboundedMapPropPred {
                    type Error = ();
                    fn check(_value: &BTreeMap<u16, u8>) -> Result<(), ()> {
                        Ok(())
                    }
                }
                impl PredicateSchema<BTreeMap<u16, u8>> for UnboundedMapPropPred {
                    fn schema() -> Schema {
                        Schema::Map { min_entries: 1, max_entries: None }
                    }
                }

                struct OpaqueMapPropPred;
                impl Predicate<BTreeMap<u16, u8>> for OpaqueMapPropPred {
                    type Error = ();
                    fn check(_value: &BTreeMap<u16, u8>) -> Result<(), ()> {
                        Ok(())
                    }
                }
                impl PredicateSchema<BTreeMap<u16, u8>> for OpaqueMapPropPred {
                    fn schema() -> Schema {
                        Schema::Opaque
                    }
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn samples_valid_refined_maps(
                        bounded in BTreeMap::<u16, u8>::refined_strategy::<LenEntries<1, 4>>(),
                        unbounded in BTreeMap::<u16, u8>::refined_strategy::<UnboundedMapPropPred>(),
                        opaque in BTreeMap::<u16, u8>::refined_strategy::<OpaqueMapPropPred>(),
                    ) {
                        prop_assert!((1..=4).contains(&bounded.as_inner().len()));
                        prop_assert!(!unbounded.as_inner().is_empty());
                        prop_assert!(opaque.as_inner().len() <= 16);
                    }
                }
            }
        }
    }

    #[cfg(feature = "url")]
    mod url {
        pub mod refined_sample {
            pub mod refined_strategy {
                use proptest::prelude::*;
                use url::Url;

                use super::super::super::super::RefinedSample;
                use crate::boundary::url::HttpUrl;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn samples_valid_refined_urls(url in Url::refined_strategy::<HttpUrl>()) {
                        prop_assert!(matches!(url.as_inner().scheme(), "http" | "https"));
                    }
                }
            }
        }
    }

    mod refined {
        pub mod arbitrary {
            pub mod arbitrary_with {
                use alloc::string::String;
                use alloc::vec::Vec;

                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::{IndexBelow, LenItems, NonEmpty, StrRule, Within};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 16,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn generates_valid_refined_signed_integers(
                        a in any::<Refined<i8, Within<1, 10>>>(),
                        b in any::<Refined<i16, Within<1, 10>>>(),
                        c in any::<Refined<i32, Within<1, 10>>>(),
                        d in any::<Refined<i64, Within<1, 10>>>(),
                        e in any::<Refined<i128, Within<1, 10>>>(),
                        f in any::<Refined<isize, Within<1, 10>>>(),
                    ) {
                        prop_assert!((1..=10).contains(a.as_inner()));
                        prop_assert!((1..=10).contains(b.as_inner()));
                        prop_assert!((1..=10).contains(c.as_inner()));
                        prop_assert!((1..=10).contains(d.as_inner()));
                        prop_assert!((1..=10).contains(e.as_inner()));
                        prop_assert!((1..=10).contains(f.as_inner()));
                    }

                    #[test]
                    fn generates_valid_refined_unsigned_and_collection_carriers(
                        g in any::<Refined<u8, Within<1, 10>>>(),
                        h in any::<Refined<u16, Within<1, 10>>>(),
                        i in any::<Refined<u32, Within<1, 10>>>(),
                        j in any::<Refined<u64, Within<1, 10>>>(),
                        k in any::<Refined<usize, Within<1, 10>>>(),
                        idx in any::<Refined<usize, IndexBelow<8>>>(),
                        s in any::<Refined<String, StrRule<NonEmpty>>>(),
                        v in any::<Refined<Vec<u8>, LenItems<1, 4>>>(),
                    ) {
                        prop_assert!((1..=10).contains(g.as_inner()));
                        prop_assert!((1..=10).contains(h.as_inner()));
                        prop_assert!((1..=10).contains(i.as_inner()));
                        prop_assert!((1..=10).contains(j.as_inner()));
                        prop_assert!((1..=10).contains(k.as_inner()));
                        prop_assert!(*idx.as_inner() < 8);
                        prop_assert!(!s.as_inner().is_empty());
                        prop_assert!((1..=4).contains(&v.as_inner().len()));
                    }
                }
            }
        }
    }
}
