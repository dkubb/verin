//! Total map [`TotalMap<K, V>`] storing exactly one `V` per member of a
//! [`ClosedSet`] `K` with O(1), panic-free indexing.

use alloc::vec::Vec;
use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};
use core::hash::{Hash, Hasher};
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
use core::marker::PhantomData;
use core::ops::Index;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

#[cfg(all(feature = "verus", verus_keep_ghost))]
use crate::kernel::PredMarker;
use crate::kernel::Value;
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
use crate::primitive::ClosedSet;

/// Structured rejection error returned by [`TotalMap::try_new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TotalMapError<K> {
    /// Same key appeared more than once in the input iterator.
    DuplicateKey(K),
    /// Required key was missing from the input iterator.
    MissingKey(K),
}

impl<K: Debug> Display for TotalMapError<K> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateKey(key) => write!(f, "duplicate closed-set key {key:?}"),
            Self::MissingKey(key) => write!(f, "missing closed-set key {key:?}"),
        }
    }
}

impl<K: Debug> Error for TotalMapError<K> {}

/// Total mapping from every member of `K: ClosedSet` to a value `V`.
///
/// Guarantees every variant of `K` is present exactly once, enabling O(1)
/// panic-free lookups via [`TotalMap::get`] and `map[key]`.
///
/// # Contract
///
/// Plain builds rely on [`ClosedSet`] (`COUNT`, `index`, `members`), while
/// Verus verification relies on `VerusClosedSet`. Always derive both via
/// `#[verin::closed_set]` (or ensure a manual implementation satisfies the full
/// [`ClosedSet`] bijection and plain/Verus agreement contract).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct TotalMap<K: ClosedSet, V> {
    values: Vec<V>,
    _key: PhantomData<fn(K) -> K>,
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: Clone> Clone for TotalMap<K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { values: self.values.clone(), _key: PhantomData }
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: Debug> Debug for TotalMap<K, V> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotalMap").field("values", &self.values).finish()
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: PartialEq> PartialEq for TotalMap<K, V> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: Eq> Eq for TotalMap<K, V> {}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: Hash> Hash for TotalMap<K, V> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.values.hash(state);
    }
}

macro_rules! emit_total_map_boundary_flag {
    ($level:ident) => {
        const $level: u8 = V::$level & !crate::kernel::VALUE_FLAG_NULLABLE_WIRE;
    };
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: Value> crate::kernel::ValueSeal for TotalMap<K, V> {}
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: Value> Value for TotalMap<K, V> {
    crate::kernel::for_all_boundary_flag_levels!(emit_total_map_boundary_flag);
    const __VERIN_JSON_UNIQUE: bool = V::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = V::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_JSON_MAP_KEY: bool = true;
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V> TotalMap<K, V> {
    /// Fixed-size generation already produces one value per declaration index.
    #[cfg(any(test, feature = "proptest", feature = "serde"))]
    pub(crate) fn from_ordered_values(values: Vec<V>) -> Self {
        assert_eq!(values.len(), K::COUNT);
        Self { values, _key: PhantomData }
    }

    /// Construct a total map from an exact set of `(K, V)` pairs.
    ///
    /// Rejects duplicate keys immediately and missing keys after draining
    /// all `K::COUNT` slots.
    ///
    /// # Errors
    ///
    /// Returns [`TotalMapError::DuplicateKey`] or [`TotalMapError::MissingKey`].
    pub fn try_new<I>(entries: I) -> Result<Self, TotalMapError<K>>
    where
        I: IntoIterator<Item = (K, V)>,
    {
        Self::try_from_iter(&mut entries.into_iter())
    }

    /// Construct a total map from an exact `Vec<(K, V)>` of pairs.
    ///
    /// Mirrors the Verus-verified [`TotalMap::verus_try_from_pairs`] entry point
    /// so code inside `verin::verus!` compiles identically under plain `cargo`.
    ///
    /// # Errors
    ///
    /// Returns [`TotalMapError::DuplicateKey`] or [`TotalMapError::MissingKey`].
    #[inline]
    pub fn verus_try_from_pairs(pairs: Vec<(K, V)>) -> Result<Self, TotalMapError<K>> {
        Self::try_new(pairs)
    }

    fn try_from_iter(entries: &mut dyn Iterator<Item = (K, V)>) -> Result<Self, TotalMapError<K>> {
        let mut slots: Vec<Option<V>> = (0..K::COUNT).map(|_| None).collect();

        for (key, value) in entries {
            let idx = key.index();
            if slots[idx].is_some() {
                return Err(TotalMapError::DuplicateKey(key));
            }
            slots[idx] = Some(value);
        }

        let mut values = Vec::with_capacity(K::COUNT);
        for (&member, slot) in K::members().iter().zip(slots) {
            match slot {
                Some(value) => values.push(value),
                None => return Err(TotalMapError::MissingKey(member)),
            }
        }

        Ok(Self { values, _key: PhantomData })
    }

    /// Construct a total map by evaluating `f` once for every member of `K`.
    #[must_use]
    pub fn from_fn<F: FnMut(K) -> V>(mut f: F) -> Self {
        let mut values = Vec::with_capacity(K::COUNT);
        for &member in K::members() {
            values.push(f(member));
        }
        Self { values, _key: PhantomData }
    }

    /// O(1) panic-free shared lookup.
    #[inline]
    #[must_use]
    pub fn get(&self, key: K) -> &V {
        &self.values[key.index()]
    }

    /// Consume this map and transform every value in key declaration order,
    /// preserving each key's position and totality.
    #[must_use]
    pub fn map<U, F: FnMut(V) -> U>(self, f: F) -> TotalMap<K, U> {
        TotalMap { values: self.values.into_iter().map(f).collect(), _key: PhantomData }
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V> Index<K> for TotalMap<K, V> {
    type Output = V;

    #[inline]
    fn index(&self, key: K) -> &Self::Output {
        self.get(key)
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Verified finite closed-set trait automatically implemented by `#[verin::closed_set]`.
    ///
    /// # Contract
    ///
    /// Prefer `#[verin::closed_set]`, which generates both `ClosedSet` (used in
    /// plain builds) and `VerusClosedSet` (used during Verus verification) from
    /// the same variant declaration order. Any hand-written implementation must
    /// keep `spec_count`/`verus_count`, `spec_index`/`verus_index`,
    /// `spec_member`/`verus_member`, and `spec_wire_bytes` identical to the
    /// corresponding `ClosedSet` methods so plain `TotalMap` execution matches
    /// verified Verus specifications.
    pub trait VerusClosedSet: Sized + Copy + Eq {
        /// Total variant count (`>= 1`).
        spec fn spec_count() -> nat;

        /// Zero-based declaration index in `0..Self::spec_count()`.
        spec fn spec_index(self) -> nat;

        /// Inverse lookup from declaration index to variant.
        spec fn spec_member(idx: nat) -> Self;

        /// Mathematical wire byte sequence for this variant.
        spec fn spec_wire_bytes(self) -> Seq<u8>;

        /// Executable total variant count.
        fn verus_count() -> (out: usize)
            ensures
                out as nat == Self::spec_count(),
                out > 0;

        /// Executable zero-based declaration index.
        fn verus_index(self) -> (out: usize)
            ensures
                out as nat == self.spec_index(),
                (out as nat) < Self::spec_count(),
                Self::spec_member(out as nat) == self;

        /// Executable member lookup by index.
        fn verus_member(idx: usize) -> (out: Self)
            requires
                (idx as nat) < Self::spec_count(),
            ensures
                out == Self::spec_member(idx as nat),
                out.spec_index() == idx as nat;
    }

    /// Count how many `Some(_)` entries exist in `slots`.
    spec fn spec_count_some<V>(slots: Seq<Option<V>>) -> int
        decreases slots.len(),
    {
        if slots.len() == 0 {
            0
        } else {
            spec_count_some(slots.drop_last()) + if slots.last().is_some() { 1int } else { 0int }
        }
    }

    proof fn lemma_count_some_all_none<V>(slots: Seq<Option<V>>)
        requires
            forall|i: int| 0 <= i && i < slots.len() ==> (#[trigger] slots[i]).is_none(),
        ensures
            spec_count_some(slots) == 0,
        decreases slots.len(),
    {
        if slots.len() > 0 {
            lemma_count_some_all_none(slots.drop_last());
        }
    }

    proof fn lemma_count_some_all_some<V>(slots: Seq<Option<V>>)
        requires
            forall|i: int| 0 <= i && i < slots.len() ==> (#[trigger] slots[i]).is_some(),
        ensures
            spec_count_some(slots) == slots.len(),
        decreases slots.len(),
    {
        if slots.len() > 0 {
            lemma_count_some_all_some(slots.drop_last());
        }
    }

    proof fn lemma_count_some_le_len<V>(slots: Seq<Option<V>>)
        ensures
            spec_count_some(slots) <= slots.len(),
        decreases slots.len(),
    {
        if slots.len() > 0 {
            lemma_count_some_le_len(slots.drop_last());
        }
    }

    proof fn lemma_count_some_full<V>(slots: Seq<Option<V>>)
        requires
            spec_count_some(slots) == slots.len(),
        ensures
            forall|i: int| 0 <= i && i < slots.len() ==> (#[trigger] slots[i]).is_some(),
        decreases slots.len(),
    {
        if slots.len() > 0 {
            lemma_count_some_le_len(slots.drop_last());
            lemma_count_some_full(slots.drop_last());
            assert forall|i: int| 0 <= i && i < slots.len() implies (#[trigger] slots[i]).is_some() by {
                if i < slots.len() - 1 {
                    assert(slots[i] == slots.drop_last()[i]);
                }
            };
        }
    }

    proof fn lemma_count_some_set<V>(slots: Seq<Option<V>>, idx: int, val: V)
        requires
            0 <= idx && idx < slots.len(),
            slots[idx].is_none(),
        ensures
            spec_count_some(slots.update(idx, Some(val))) == spec_count_some(slots) + 1,
        decreases slots.len(),
    {
        let next = slots.update(idx, Some(val));
        if idx == slots.len() - 1 {
            assert(next.drop_last() =~= slots.drop_last());
        } else {
            assert(next.drop_last() =~= slots.drop_last().update(idx, Some(val)));
            assert(next.last() == slots.last());
            lemma_count_some_set(slots.drop_last(), idx, val);
        }
    }

    /// Verified total mapping from every member of `K: VerusClosedSet` to `V`.
    ///
    /// Plain builds execute against `ClosedSet`, so `K` should be derived with
    /// `#[verin::closed_set]` (or uphold identical `ClosedSet` and
    /// `VerusClosedSet` mappings).
    #[verifier::reject_recursive_types(K)]
    pub struct TotalMap<K: VerusClosedSet, V> {
        pub(crate) values: Vec<V>,
        _key: PredMarker<K>,
    }

    impl<K: VerusClosedSet, V: Clone> Clone for TotalMap<K, V> {
        #[inline]
        fn clone(&self) -> (out: Self)
            ensures
                out@.len() == self@.len(),
                forall|i: int| 0 <= i && i < self@.len() ==>
                    vstd::pervasive::cloned(#[trigger] self@[i], out@[i]),
        {
            proof {
                use_type_invariant(self);
            }
            Self { values: self.values.clone(), _key: PredMarker::new() }
        }
    }

    impl<K: VerusClosedSet, V> View for TotalMap<K, V> {
        type V = Seq<V>;

        closed spec fn view(&self) -> Seq<V> {
            self.values@
        }
    }

    impl<K: VerusClosedSet, V> TotalMap<K, V> {
        /// Spec predicate asserting that `pairs` contains some entry for slot `s`.
        pub open spec fn spec_pairs_cover_slot(pairs: Seq<(K, V)>, s: int) -> bool {
            exists|j: int| 0 <= j && j < pairs.len()
                && (#[trigger] pairs[j]).0.spec_index() == s as nat
        }

        #[verifier::type_invariant]
        spec fn inv(self) -> bool {
            self.values@.len() == K::spec_count() as int
        }

        /// Construct a verified total map from `(K, V)` pairs, rejecting
        /// duplicate keys and missing keys with a pigeonhole cardinality proof.
        pub fn verus_try_from_pairs(pairs: Vec<(K, V)>) -> (out: Result<Self, TotalMapError<K>>)
            ensures
                out matches Ok(tbl) ==> (
                    tbl@.len() == K::spec_count() as int
                    && pairs@.len() == K::spec_count() as int
                    && (forall|a: int, b: int| 0 <= a && a < b && b < pairs@.len() ==>
                        (#[trigger] pairs@[a]).0.spec_index() != (#[trigger] pairs@[b]).0.spec_index())
                    && (forall|k: int| 0 <= k && k < pairs@.len() ==> (
                        (#[trigger] pairs@[k]).0.spec_index() < K::spec_count()
                        && tbl@[pairs@[k].0.spec_index() as int] == pairs@[k].1
                    ))
                    && (forall|s: int| 0 <= s && s < K::spec_count() as int ==>
                        #[trigger] Self::spec_pairs_cover_slot(pairs@, s))
                ),
                out matches Err(TotalMapError::DuplicateKey(dup)) ==> (
                    exists|i: int, j: int|
                        0 <= i && i < j && j < pairs@.len()
                        && (#[trigger] pairs@[i]).0.spec_index() == dup.spec_index()
                        && (#[trigger] pairs@[j]).0.spec_index() == dup.spec_index()
                        && (forall|a: int, b: int| 0 <= a && a < b && b < j ==>
                            (#[trigger] pairs@[a]).0.spec_index() != (#[trigger] pairs@[b]).0.spec_index())
                ),
                out matches Err(TotalMapError::MissingKey(miss)) ==> (
                    (forall|a: int, b: int| 0 <= a && a < b && b < pairs@.len() ==>
                        (#[trigger] pairs@[a]).0.spec_index() != (#[trigger] pairs@[b]).0.spec_index())
                    && (forall|i: int| 0 <= i && i < pairs@.len()
                        ==> (#[trigger] pairs@[i]).0.spec_index() != miss.spec_index())
                    && (forall|s: int| 0 <= s && s < miss.spec_index() as int ==>
                        #[trigger] Self::spec_pairs_cover_slot(pairs@, s))
                ),
        {
            let count = K::verus_count();
            let mut slots: Vec<Option<V>> = Vec::new();
            let mut i: usize = 0;
            while i < count
                invariant
                    0 <= i <= count,
                    count as nat == K::spec_count(),
                    slots@.len() == i as int,
                    forall|j: int| 0 <= j && j < i ==> (#[trigger] slots@[j]).is_none(),
                decreases count - i,
            {
                slots.push(None);
                i += 1;
            }
            proof {
                lemma_count_some_all_none(slots@);
            }

            let mut filled: usize = 0;
            let plen = pairs.len();
            let mut p: usize = 0;
            let mut pairs_mut = pairs;
            let mut boxed_pairs: Vec<Option<(K, V)>> = Vec::new();
            while p < plen
                invariant
                    0 <= p <= plen,
                    plen == pairs@.len(),
                    boxed_pairs@.len() == p as int,
                    pairs_mut@.len() == (plen - p) as int,
                    forall|j: int| 0 <= j && j < p ==>
                        #[trigger] boxed_pairs@[j] == Some(pairs@[plen - 1 - j]),
                    forall|j: int| 0 <= j && j < pairs_mut@.len() ==>
                        #[trigger] pairs_mut@[j] == pairs@[j],
                decreases plen - p,
            {
                let pair = pairs_mut.pop().unwrap();
                boxed_pairs.push(Some(pair));
                p += 1;
            }

            let mut idx_p: usize = 0;
            while idx_p < plen
                invariant
                    0 <= idx_p <= plen,
                    plen == pairs@.len(),
                    count as nat == K::spec_count(),
                    slots@.len() == count as int,
                    boxed_pairs@.len() == plen as int,
                    filled <= count,
                    filled == idx_p,
                    spec_count_some(slots@) == filled as int,
                    forall|j: int| 0 <= j && j < plen - idx_p ==>
                        #[trigger] boxed_pairs@[j] == Some(pairs@[plen - 1 - j]),
                    forall|j: int| 0 <= j && j < idx_p ==> {
                        let orig = #[trigger] pairs@[j];
                        orig.0.spec_index() < K::spec_count()
                            && slots@[orig.0.spec_index() as int] == Some(orig.1)
                    },
                    forall|a: int, b: int| 0 <= a && a < b && b < idx_p ==>
                        (#[trigger] pairs@[a]).0.spec_index() != (#[trigger] pairs@[b]).0.spec_index(),
                    forall|s: int| 0 <= s && s < count && (#[trigger] slots@[s]).is_some() ==> (
                        exists|j: int| 0 <= j && j < idx_p
                            && (#[trigger] pairs@[j]).0.spec_index() == s as nat
                    ),
                decreases plen - idx_p,
            {
                let ghost prev_slots = slots@;
                let rev_slot = plen - 1 - idx_p;
                let mut tmp_pair: Option<(K, V)> = None;
                boxed_pairs.set_and_swap(rev_slot, &mut tmp_pair);
                let (key, val) = tmp_pair.unwrap();
                let idx = key.verus_index();
                proof {
                    assert(0 <= rev_slot && rev_slot < plen - idx_p);
                    assert(plen - 1 - (rev_slot as int) == idx_p as int);
                    assert(key == pairs@[idx_p as int].0);
                }
                if slots[idx].is_some() {
                    proof {
                        assert(prev_slots[idx as int].is_some());
                        let prev_j = choose|j: int|
                            0 <= j && j < idx_p
                            && (#[trigger] pairs@[j]).0.spec_index() == (idx as nat);
                        assert(0 <= prev_j && prev_j < (idx_p as int) && (idx_p as int) < pairs@.len());
                        assert(pairs@[prev_j].0.spec_index() == key.spec_index());
                        assert(pairs@[idx_p as int].0.spec_index() == key.spec_index());
                    }
                    return Err(TotalMapError::DuplicateKey(key));
                }
                proof {
                    if filled == count {
                        lemma_count_some_full(slots@);
                        assert(slots@[idx as int].is_some());
                        assert(false);
                    }
                }
                slots.set(idx, Some(val));
                filled += 1;
                proof {
                    lemma_count_some_set(prev_slots, idx as int, val);
                    assert(slots@ =~= prev_slots.update(idx as int, Some(val)));
                    assert forall|j: int| 0 <= j && j < idx_p + 1 implies ({
                        let orig = #[trigger] pairs@[j];
                        orig.0.spec_index() < K::spec_count()
                            && slots@[orig.0.spec_index() as int] == Some(orig.1)
                    }) by {
                        if j < idx_p {
                            let orig = pairs@[j];
                            if orig.0.spec_index() == key.spec_index() {
                                assert(prev_slots[idx as int] == Some(orig.1));
                                assert(false);
                            }
                        }
                    };
                    assert forall|a: int, b: int| 0 <= a && a < b && b < idx_p + 1 implies
                        (#[trigger] pairs@[a]).0.spec_index() != (#[trigger] pairs@[b]).0.spec_index()
                    by {
                        if b == idx_p as int {
                            let orig_a = pairs@[a];
                            if orig_a.0.spec_index() == key.spec_index() {
                                assert(prev_slots[idx as int] == Some(orig_a.1));
                                assert(false);
                            }
                        }
                    };
                    assert forall|s: int|
                        0 <= s && s < count && (#[trigger] slots@[s]).is_some()
                        implies (
                            exists|j: int| 0 <= j && j < idx_p + 1
                                && (#[trigger] pairs@[j]).0.spec_index() == s as nat
                        )
                    by {
                        if s == idx as int {
                            assert(pairs@[idx_p as int].0.spec_index() == s as nat);
                        } else {
                            assert(prev_slots[s].is_some());
                            let prev_j = choose|j: int|
                                0 <= j && j < idx_p
                                && (#[trigger] pairs@[j]).0.spec_index() == s as nat;
                            assert(pairs@[prev_j].0.spec_index() == s as nat);
                        }
                    };
                }
                idx_p += 1;
            }

            let ghost final_slots = slots@;
            let mut values: Vec<V> = Vec::new();
            let mut k: usize = 0;
            while k < count
                invariant
                    0 <= k <= count,
                    count as nat == K::spec_count(),
                    slots@.len() == count as int,
                    final_slots.len() == count as int,
                    values@.len() == k as int,
                    forall|j: int| 0 <= j && j < k ==> Some(#[trigger] values@[j]) == final_slots[j],
                    forall|j: int| 0 <= j && j < k ==> (#[trigger] final_slots[j]).is_some(),
                    forall|j: int| k <= j && j < count ==> #[trigger] slots@[j] == final_slots[j],
                    forall|a: int, b: int| 0 <= a && a < b && b < pairs@.len() ==>
                        (#[trigger] pairs@[a]).0.spec_index() != (#[trigger] pairs@[b]).0.spec_index(),
                    forall|j: int| 0 <= j && j < pairs@.len() ==> {
                        let orig = #[trigger] pairs@[j];
                        orig.0.spec_index() < K::spec_count()
                            && final_slots[orig.0.spec_index() as int] == Some(orig.1)
                    },
                    forall|s: int| 0 <= s && s < count && (#[trigger] final_slots[s]).is_some() ==> (
                        exists|j: int| 0 <= j && j < pairs@.len()
                            && (#[trigger] pairs@[j]).0.spec_index() == s as nat
                    ),
                decreases count - k,
            {
                let mut tmp_slot: Option<V> = None;
                slots.set_and_swap(k, &mut tmp_slot);
                match tmp_slot {
                    Some(v) => values.push(v),
                    None => {
                        let miss = K::verus_member(k);
                        proof {
                            assert(final_slots[k as int].is_none());
                            assert forall|p_idx: int| 0 <= p_idx && p_idx < pairs@.len() implies
                                (#[trigger] pairs@[p_idx]).0.spec_index() != miss.spec_index()
                            by {
                                let orig = pairs@[p_idx];
                                assert(final_slots[orig.0.spec_index() as int] == Some(orig.1));
                            };
                            assert forall|s: int| 0 <= s && s < miss.spec_index() as int implies
                                #[trigger] Self::spec_pairs_cover_slot(pairs@, s)
                            by {
                                assert(final_slots[s].is_some());
                            };
                        }
                        return Err(TotalMapError::MissingKey(miss));
                    }
                }
                k += 1;
            }
            proof {
                lemma_count_some_all_some(final_slots);
                assert(spec_count_some(final_slots) == count as int);
                assert(plen as int == count as int);
                assert forall|p_idx: int| 0 <= p_idx && p_idx < pairs@.len() implies (
                    (#[trigger] pairs@[p_idx]).0.spec_index() < K::spec_count()
                    && values@[pairs@[p_idx].0.spec_index() as int] == pairs@[p_idx].1
                ) by {
                    let orig = pairs@[p_idx];
                    assert(orig.0.spec_index() < K::spec_count());
                    assert(final_slots[orig.0.spec_index() as int] == Some(orig.1));
                    assert(Some(values@[orig.0.spec_index() as int]) == final_slots[orig.0.spec_index() as int]);
                };
                assert forall|s: int| 0 <= s && s < K::spec_count() as int implies
                    #[trigger] Self::spec_pairs_cover_slot(pairs@, s)
                by {
                    assert(final_slots[s].is_some());
                };
            }
            Ok(Self { values, _key: PredMarker::new() })
        }

        /// O(1) panic-free verified lookup returning the exact stored value.
        #[inline]
        #[must_use]
        pub fn get(&self, key: K) -> (out: &V)
            ensures
                *out == self@[key.spec_index() as int],
        {
            proof {
                use_type_invariant(self);
            }
            let idx = key.verus_index();
            &self.values[idx]
        }

        /// Construct a verified total map by evaluating `f` once for every member of `K`.
        ///
        /// Under Verus verification (`cfg(verus_keep_ghost)`), `f` requires `Fn(K) -> V`
        /// (rather than plain Rust's `FnMut(K) -> V`, including plain builds with
        /// `--features verus`) so the loop invariant can preserve `f.requires`/`f.ensures`
        /// across every member of `K`.
        #[must_use]
        pub fn from_fn<F: Fn(K) -> V>(f: F) -> (out: Self)
            requires
                forall|i: nat| i < K::spec_count() ==> f.requires((#[trigger] K::spec_member(i),)),
            ensures
                out@.len() == K::spec_count() as int,
                forall|i: int| 0 <= i && i < out@.len() ==>
                    f.ensures((K::spec_member(i as nat),), #[trigger] out@[i]),
        {
            let count = K::verus_count();
            let mut values: Vec<V> = Vec::new();
            let mut i: usize = 0;
            while i < count
                invariant
                    0 <= i <= count,
                    count as nat == K::spec_count(),
                    values@.len() == i as int,
                    forall|k: nat| k < K::spec_count() ==> f.requires((#[trigger] K::spec_member(k),)),
                    forall|j: int| 0 <= j && j < i ==>
                        f.ensures((K::spec_member(j as nat),), #[trigger] values@[j]),
                decreases count - i,
            {
                let member = K::verus_member(i);
                values.push(f(member));
                i += 1;
            }
            Self { values, _key: PredMarker::new() }
        }

        /// Map every stored value while preserving totality and key order.
        ///
        /// Under Verus verification (`cfg(verus_keep_ghost)`), `f` requires `Fn(V) -> U`
        /// (rather than plain Rust's `FnMut(V) -> U`, including plain builds with
        /// `--features verus`) and need only satisfy `f.requires` on the stored values
        /// `self@[0..self@.len()]`.
        #[must_use]
        pub fn map<U, F: Fn(V) -> U>(self, f: F) -> (out: TotalMap<K, U>)
            requires
                forall|k: int| 0 <= k && k < self@.len() ==> f.requires((#[trigger] self@[k],)),
            ensures
                out@.len() == K::spec_count() as int,
                forall|i: int| 0 <= i && i < out@.len() ==>
                    f.ensures((self@[i],), #[trigger] out@[i]),
        {
            proof {
                use_type_invariant(&self);
            }
            let count = K::verus_count();
            let mut src = self.values;
            let mut rev: Vec<V> = Vec::new();
            let mut i: usize = 0;
            while i < count
                invariant
                    0 <= i <= count,
                    self@.len() == count,
                    count as nat == K::spec_count(),
                    src@.len() == (count - i) as int,
                    rev@.len() == i as int,
                    forall|k: int| 0 <= k && k < src@.len() ==> #[trigger] src@[k] == self@[k],
                    forall|k: int| 0 <= k && k < i ==> #[trigger] rev@[k] == self@[count - 1 - k],
                decreases count - i,
            {
                let v = src.pop().unwrap();
                rev.push(v);
                i += 1;
            }
            let mut out_vals: Vec<U> = Vec::new();
            let mut j: usize = 0;
            while j < count
                invariant
                    0 <= j <= count,
                    self@.len() == count,
                    count as nat == K::spec_count(),
                    rev@.len() == (count - j) as int,
                    out_vals@.len() == j as int,
                    forall|k: int| 0 <= k && k < self@.len() ==> f.requires((#[trigger] self@[k],)),
                    forall|k: int| 0 <= k && k < rev@.len() ==>
                        #[trigger] rev@[k] == self@[count - 1 - k],
                    forall|k: int| 0 <= k && k < j ==>
                        f.ensures((self@[k],), #[trigger] out_vals@[k]),
                decreases count - j,
            {
                let v = rev.pop().unwrap();
                proof {
                    assert(v == self@[j as int]);
                }
                out_vals.push(f(v));
                j += 1;
            }
            TotalMap { values: out_vals, _key: PredMarker::new() }
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<K: VerusClosedSet, V: Value> crate::kernel::ValueSeal for TotalMap<K, V> {}
#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<K: VerusClosedSet, V: Value> Value for TotalMap<K, V> {
    crate::kernel::for_all_boundary_flag_levels!(emit_total_map_boundary_flag);
    const __VERIN_JSON_UNIQUE: bool = V::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = V::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_JSON_MAP_KEY: bool = true;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::format;

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Axis {
        X,
        Y,
        Z,
    }

    impl crate::kernel::ValueSeal for Axis {}
    impl Value for Axis {}

    impl ClosedSet for Axis {
        const COUNT: usize = 3;

        fn index(self) -> usize {
            match self {
                Self::X => 0,
                Self::Y => 1,
                Self::Z => 2,
            }
        }

        fn as_str(self) -> &'static str {
            match self {
                Self::X => "x",
                Self::Y => "y",
                Self::Z => "z",
            }
        }

        fn members() -> &'static [Self] {
            &[Self::X, Self::Y, Self::Z]
        }
    }

    mod total_map {
        mod from_fn {
            use super::super::{Axis, ClosedSet, TotalMap};

            #[test]
            fn populates_every_member_in_declaration_order() {
                let map = TotalMap::from_fn(|axis: Axis| (axis.index() * 10, axis.as_str()));
                assert_eq!(*map.get(Axis::X), (0, "x"));
                assert_eq!(*map.get(Axis::Y), (10, "y"));
                assert_eq!(*map.get(Axis::Z), (20, "z"));
                const {
                    assert!(<TotalMap<Axis, u8> as super::super::Value>::__VERIN_JSON_UNIQUE);
                    assert!(
                        <TotalMap<Axis, u8> as super::super::Value>::__VERIN_NON_NULL_JSON_UNIQUE
                    );
                    assert!(!<TotalMap<Axis, u8> as super::super::Value>::__VERIN_JSON_KEY_UNIQUE);
                    assert!(<TotalMap<Axis, u8> as super::super::Value>::__VERIN_NON_JSON_MAP_KEY);
                    assert!(
                        <alloc::collections::BTreeMap<TotalMap<Axis, u8>, u8> as super::super::Value>::__VERIN_BOUNDARY_FLAGS
                            == crate::kernel::VALUE_FLAG_NON_JSON_MAP_KEY
                    );
                    assert!(
                        <TotalMap<Axis, alloc::collections::BTreeMap<Option<u8>, u8>> as super::super::Value>::__VERIN_BOUNDARY_FLAGS
                            == crate::kernel::VALUE_FLAG_NON_JSON_MAP_KEY
                    );
                    assert!(!<TotalMap<Axis, f64> as super::super::Value>::__VERIN_JSON_UNIQUE);
                }
            }
        }

        mod get {
            use super::super::{Axis, TotalMap};

            #[test]
            fn returns_value_associated_with_each_key() {
                let map = TotalMap::try_new([(Axis::Z, 3), (Axis::X, 1), (Axis::Y, 2)]).unwrap();
                assert_eq!(*map.get(Axis::X), 1);
                assert_eq!(*map.get(Axis::Y), 2);
                assert_eq!(*map.get(Axis::Z), 3);
            }
        }

        mod index {
            mod k {
                use super::super::super::{Axis, TotalMap};

                #[test]
                fn indexes_every_closed_set_member() {
                    let map =
                        TotalMap::try_new([(Axis::Y, 20), (Axis::Z, 30), (Axis::X, 10)]).unwrap();
                    assert_eq!(map[Axis::X], 10);
                    assert_eq!(map[Axis::Y], 20);
                    assert_eq!(map[Axis::Z], 30);
                }
            }
        }

        mod map {
            use super::super::{Axis, TotalMap};

            #[test]
            fn transforms_every_entry_preserving_keys() {
                let map = TotalMap::try_new([(Axis::X, 2), (Axis::Y, 3), (Axis::Z, 4)]).unwrap();
                let mapped = map.map(|v| v * v);
                assert_eq!(mapped[Axis::X], 4);
                assert_eq!(mapped[Axis::Y], 9);
                assert_eq!(mapped[Axis::Z], 16);
            }
        }

        mod try_new {
            use super::super::{Axis, TotalMap, TotalMapError};

            #[test]
            fn accepts_exact_bijection_and_rejects_duplicate_or_missing() {
                let ok = TotalMap::try_new([(Axis::Z, 3), (Axis::X, 1), (Axis::Y, 2)]).unwrap();
                assert_eq!(ok[Axis::X], 1);
                assert_eq!(ok[Axis::Y], 2);
                assert_eq!(ok[Axis::Z], 3);

                assert_eq!(
                    TotalMap::try_new([(Axis::X, 1), (Axis::X, 2), (Axis::Y, 3)]),
                    Err(TotalMapError::DuplicateKey(Axis::X))
                );
                assert_eq!(
                    TotalMap::try_new([(Axis::X, 1), (Axis::Z, 3)]),
                    Err(TotalMapError::MissingKey(Axis::Y))
                );
                assert_eq!(
                    TotalMap::<Axis, i32>::try_new([]),
                    Err(TotalMapError::MissingKey(Axis::X))
                );
            }
        }
        mod verus_try_from_pairs {
            use alloc::vec;

            use super::super::{Axis, TotalMap, TotalMapError};

            #[test]
            fn accepts_exact_pairs_vec_and_rejects_duplicate_or_missing() {
                let ok =
                    TotalMap::verus_try_from_pairs(vec![(Axis::Z, 3), (Axis::X, 1), (Axis::Y, 2)])
                        .unwrap();
                assert_eq!(ok[Axis::X], 1);
                assert_eq!(ok[Axis::Y], 2);
                assert_eq!(ok[Axis::Z], 3);

                assert_eq!(
                    TotalMap::verus_try_from_pairs(vec![(Axis::X, 1), (Axis::X, 2)]),
                    Err(TotalMapError::DuplicateKey(Axis::X))
                );
                assert_eq!(
                    TotalMap::verus_try_from_pairs(vec![(Axis::X, 1)]),
                    Err(TotalMapError::MissingKey(Axis::Y))
                );
            }
        }

        mod clone {
            use super::super::{Axis, TotalMap};

            #[test]
            fn clones_preserving_all_entries() {
                let map = TotalMap::from_fn(|a: Axis| a as u8);
                assert_eq!(map.clone(), map);
            }
        }

        mod debug {
            pub(super) mod fmt {
                use super::super::super::{Axis, TotalMap, format};

                #[test]
                fn formats_total_map_values() {
                    let map = TotalMap::from_fn(|a: Axis| a as u8);
                    assert_eq!(format!("{map:?}"), "TotalMap { values: [0, 1, 2] }");
                }
            }
        }

        mod partial_eq {
            pub(super) mod eq {
                use super::super::super::{Axis, TotalMap};

                #[test]
                fn compares_entries_for_equality() {
                    let a = TotalMap::from_fn(|k: Axis| k as u8);
                    let b = TotalMap::from_fn(|k: Axis| k as u8);
                    assert_eq!(a, b);
                    let changed = TotalMap::from_fn(|k: Axis| a[k] + 1);
                    assert_ne!(a, changed);
                    for slot in [Axis::X, Axis::Y, Axis::Z] {
                        let c = TotalMap::from_fn(|k: Axis| a[k] + u8::from(k == slot));
                        assert_ne!(a, c);
                    }
                }
            }
        }

        mod hash {
            use core::hash::{Hash, Hasher};

            use super::super::{Axis, TotalMap};

            struct SumHasher(u64);
            impl Hasher for SumHasher {
                fn finish(&self) -> u64 {
                    self.0
                }
                fn write(&mut self, bytes: &[u8]) {
                    for &b in bytes {
                        self.0 = self.0.wrapping_mul(31).wrapping_add(u64::from(b));
                    }
                }
            }

            #[test]
            fn hashes_equal_maps_identically() {
                let a = TotalMap::from_fn(|k: Axis| k as u8);
                let b = TotalMap::from_fn(|k: Axis| k as u8);
                let (mut ha, mut hb) = (SumHasher(0), SumHasher(0));
                a.hash(&mut ha);
                b.hash(&mut hb);
                assert_eq!(ha.finish(), hb.finish());
            }
        }
    }

    mod total_map_error {
        mod display {
            mod fmt {
                use super::super::super::{Axis, TotalMapError, format};

                #[test]
                fn formats_duplicate_and_missing_variants() {
                    assert_eq!(
                        format!("{}", TotalMapError::DuplicateKey(Axis::Y)),
                        "duplicate closed-set key Y"
                    );
                    assert_eq!(
                        format!("{}", TotalMapError::MissingKey(Axis::Z)),
                        "missing closed-set key Z"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use alloc::format;

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Axis {
        X,
        Y,
        Z,
    }

    impl crate::kernel::ValueSeal for Axis {}
    impl Value for Axis {}

    impl ClosedSet for Axis {
        const COUNT: usize = 3;

        fn index(self) -> usize {
            match self {
                Self::X => 0,
                Self::Y => 1,
                Self::Z => 2,
            }
        }

        fn as_str(self) -> &'static str {
            match self {
                Self::X => "x",
                Self::Y => "y",
                Self::Z => "z",
            }
        }

        fn members() -> &'static [Self] {
            &[Self::X, Self::Y, Self::Z]
        }
    }

    mod total_map {
        mod from_fn {
            use proptest::prelude::*;

            use super::super::{Axis, ClosedSet, TotalMap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn evaluates_function_for_each_member(x in any::<i32>(), y in any::<i32>(), z in any::<i32>()) {
                    let map = TotalMap::from_fn(|axis: Axis| match axis {
                        Axis::X => (x, axis.as_str()),
                        Axis::Y => (y, axis.as_str()),
                        Axis::Z => (z, axis.as_str()),
                    });
                    prop_assert_eq!(*map.get(Axis::X), (x, "x"));
                    prop_assert_eq!(*map.get(Axis::Y), (y, "y"));
                    prop_assert_eq!(*map.get(Axis::Z), (z, "z"));
                }
            }
        }

        mod get {
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn retrieves_exact_value_per_key(x in any::<i32>(), y in any::<i32>(), z in any::<i32>()) {
                    let map = TotalMap::try_new([(Axis::Z, z), (Axis::X, x), (Axis::Y, y)]).unwrap();
                    prop_assert_eq!(*map.get(Axis::X), x);
                    prop_assert_eq!(*map.get(Axis::Y), y);
                    prop_assert_eq!(*map.get(Axis::Z), z);
                }
            }
        }

        mod index {
            mod k {
                use proptest::prelude::*;

                use super::super::super::{Axis, TotalMap};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_get_for_all_keys(map in any::<TotalMap<Axis, i32>>()) {
                        prop_assert_eq!(map[Axis::X], *map.get(Axis::X));
                        prop_assert_eq!(map[Axis::Y], *map.get(Axis::Y));
                        prop_assert_eq!(map[Axis::Z], *map.get(Axis::Z));
                    }
                }
            }
        }

        mod map {
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn commutes_with_lookup(
                    map in any::<TotalMap<Axis, i32>>(),
                    delta in any::<i32>(),
                ) {
                    let x = map[Axis::X];
                    let y = map[Axis::Y];
                    let z = map[Axis::Z];
                    let shifted = map.map(|v| v.wrapping_add(delta));
                    prop_assert_eq!(shifted[Axis::X], x.wrapping_add(delta));
                    prop_assert_eq!(shifted[Axis::Y], y.wrapping_add(delta));
                    prop_assert_eq!(shifted[Axis::Z], z.wrapping_add(delta));
                }
            }
        }

        mod try_new {
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap, TotalMapError};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn validates_completeness_and_uniqueness(
                    x in any::<i32>(),
                    y in any::<i32>(),
                    z in any::<i32>(),
                ) {
                    let ok = TotalMap::try_new([(Axis::Y, y), (Axis::Z, z), (Axis::X, x)]).unwrap();
                    prop_assert_eq!(ok[Axis::X], x);
                    prop_assert_eq!(ok[Axis::Y], y);
                    prop_assert_eq!(ok[Axis::Z], z);

                    prop_assert_eq!(
                        TotalMap::try_new([(Axis::Y, y), (Axis::Y, x)]),
                        Err(TotalMapError::DuplicateKey(Axis::Y))
                    );
                    prop_assert_eq!(
                        TotalMap::try_new([(Axis::X, x), (Axis::Z, z)]),
                        Err(TotalMapError::MissingKey(Axis::Y))
                    );
                    prop_assert_eq!(
                        TotalMap::<Axis, i32>::try_new([]),
                        Err(TotalMapError::MissingKey(Axis::X))
                    );
                }
            }
        }

        mod verus_try_from_pairs {
            use alloc::vec;
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap, TotalMapError};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn validates_pairs_vec_completeness_and_uniqueness(
                    x in any::<i32>(),
                    y in any::<i32>(),
                    z in any::<i32>(),
                ) {
                    let ok = TotalMap::verus_try_from_pairs(vec![
                        (Axis::Y, y),
                        (Axis::Z, z),
                        (Axis::X, x),
                    ])
                    .unwrap();
                    prop_assert_eq!(ok[Axis::X], x);
                    prop_assert_eq!(ok[Axis::Y], y);
                    prop_assert_eq!(ok[Axis::Z], z);

                    prop_assert_eq!(
                        TotalMap::verus_try_from_pairs(vec![(Axis::Y, y), (Axis::Y, x)]),
                        Err(TotalMapError::DuplicateKey(Axis::Y))
                    );
                    prop_assert_eq!(
                        TotalMap::verus_try_from_pairs(vec![(Axis::X, x), (Axis::Z, z)]),
                        Err(TotalMapError::MissingKey(Axis::Y))
                    );
                }
            }
        }

        mod clone {
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn clones_equal_map(map in any::<TotalMap<Axis, i32>>()) {
                    prop_assert_eq!(map.clone(), map);
                }
            }
        }

        mod debug {
            pub(super) mod fmt {
                use proptest::prelude::*;

                use super::super::super::{Axis, TotalMap, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn debug_includes_all_values(map in any::<TotalMap<Axis, i32>>()) {
                        let (x, y, z) = (map[Axis::X], map[Axis::Y], map[Axis::Z]);
                        prop_assert_eq!(format!("{map:?}"), format!("TotalMap {{ values: [{x}, {y}, {z}] }}"));
                    }
                }
            }
        }

        mod partial_eq {
            pub(super) mod eq {
                use proptest::prelude::*;

                use super::super::super::{Axis, TotalMap};

                #[test]
                fn eq_matches_value_tuple() {
                    use proptest::test_runner::{Config, TestRunner};

                    TestRunner::new(Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    })
                    .run(
                        &(
                            any::<TotalMap<Axis, i32>>(),
                            proptest::sample::select(alloc::vec![Axis::X, Axis::Y, Axis::Z]),
                        ),
                        |(a, slot)| {
                            let b = a.clone();
                            let c = TotalMap::from_fn(|k: Axis| {
                                if k == slot { a[k].wrapping_add(1) } else { a[k] }
                            });
                            prop_assert_eq!(&a, &b);
                            prop_assert_ne!(&a, &c);
                            let changed = TotalMap::from_fn(|k: Axis| a[k].wrapping_add(1));
                            prop_assert_ne!(&a, &changed);
                            Ok(())
                        },
                    )
                    .unwrap();
                }
            }
        }

        mod hash {
            use core::hash::{Hash, Hasher};

            use proptest::prelude::*;

            use super::super::{Axis, TotalMap};

            struct SumHasher(u64);
            impl Hasher for SumHasher {
                fn finish(&self) -> u64 {
                    self.0
                }
                fn write(&mut self, bytes: &[u8]) {
                    for &b in bytes {
                        self.0 = self.0.wrapping_mul(31).wrapping_add(u64::from(b));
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
                fn equal_maps_produce_equal_hashes(a in any::<TotalMap<Axis, i32>>()) {
                    let b = a.clone();
                    let (mut ha, mut hb) = (SumHasher(0), SumHasher(0));
                    a.hash(&mut ha);
                    b.hash(&mut hb);
                    prop_assert_eq!(ha.finish(), hb.finish());
                }
            }
        }
    }

    mod total_map_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{Axis, TotalMapError, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_both_error_variants(
                        key in crate::boundary::testing::closed_set_strategy::<Axis>(),
                    ) {
                        let dup = TotalMapError::DuplicateKey(key);
                        let miss = TotalMapError::MissingKey(key);
                        prop_assert_eq!(format!("{dup}"), format!("duplicate closed-set key {key:?}"));
                        prop_assert_eq!(format!("{miss}"), format!("missing closed-set key {key:?}"));
                    }
                }
            }
        }
    }
}
