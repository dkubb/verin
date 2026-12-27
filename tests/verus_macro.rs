//! Integration tests for `verin::verus!` under plain `cargo` (zero Verus dependency).

#![forbid(unsafe_code)]

/// Percentage discount in `0..=100`.
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

/// Fixed ledger bucket index in `0..4`.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerBucket(usize);

verin::verus! {
    type BytePair = (u8, u8);

    fn larger_byte(pair: BytePair) -> (out: u8)
        ensures
            out >= pair.0,
            out >= pair.1,
    {
        if pair.0 < pair.1 { pair.1 } else { pair.0 }
    }

    fn ghost_statements(start: u8) -> (out: u8)
        requires
            start < 255,
        ensures
            out == start + 1,
    {
        let mut next = start;
        let ghost before = next;
        let tracked _token = ();
        next += 1;
        assert(next == before + 1);
        assert(next > before) by {
            assert(before < before + 1);
        }
        let mut steps: u8 = 0;
        while steps < 2
            invariant
                steps <= 2,
                next == before + 1,
            decreases 2 - steps,
        {
            let ghost seen = steps;
            steps += 1;
            assert(steps == seen + 1);
        }
        next
    }

    spec(checked) fn is_positive(x: u8) -> bool {
        x > 0
    }

    fn clamp_positive(x: u8) -> (out: u8)
        ensures
            is_positive(out),
    {
        if x == 0 { 1 } else { x }
    }

    ghost struct GhostCounter {
        value: int,
    }

    impl GhostCounter {
        spec fn next(self) -> int {
            self.value + 1
        }
    }

    fn step_counter(x: u8) -> (out: u8)
        requires
            x < 255,
        ensures
            out == (GhostCounter { value: x as int }).next(),
    {
        x + 1
    }

    struct Gauge {
        exec level: u8,
    }

    struct Rise(exec ::core::primitive::u8);

    fn raised(gauge: &Gauge, rise: &Rise) -> (out: u8)
        requires
            gauge.level + rise.0 <= 255,
        ensures
            out == gauge.level + rise.0,
    {
        gauge.level + rise.0
    }

    fn selected_len(first: bool, a: &[u8], b: &[u8]) -> (out: usize)
        ensures
            out == if first { a } else { b }@.len(),
    {
        if first { a.len() } else { b.len() }
    }

    fn one_or_two(first: bool) -> (out: u8)
        ensures
            if first { Some(out) } else { None } isnt None <==> first,
            if first { Set::empty().insert(1u8) } else { Set::empty().insert(2u8) } has out,
            if first { Set::empty().insert(2u8) } else { Set::empty().insert(1u8) } hasnt out,
    {
        if first { 1 } else { 2 }
    }

    fn split_halves(x: u8) -> ((low, high): (u8, u8))
        ensures
            low + high == x,
            low <= high,
    {
        (x / 2, x - x / 2)
    }

    fn add_one_twice(x: u8) -> (out: u8)
        requires
            x < 254,
        ensures
            out == x + 2,
    {
        let add_one = |n: u8| -> (sum: u8)
            requires
                n < 255,
            ensures
                sum == n + 1,
        {
            n + 1
        };
        let once = add_one(x);
        add_one(once)
    }

    fn apply_discount(rate: DiscountRate, price_cents: u64) -> (out: u64)
        ensures
            out <= price_cents,
    {
        let pct = u128::from(*rate.as_inner());
        proof {
            assert((u128::from(price_cents) * pct) / 100 <= u128::from(price_cents)) by (nonlinear_arith)
                requires
                    pct <= 100,
            ;
        }
        let discount = u64::try_from((u128::from(price_cents) * pct) / 100).unwrap_or(0);
        price_cents - discount
    }

    fn bucket_total(totals: &[u64; 4], bucket: LedgerBucket) -> (out: u64)
        ensures
            out == totals[bucket@],
    {
        *bucket.get_from(totals)
    }

    fn pair_sum_diff(a: u64, b: u64) -> (u64, u64)
        requires
            a >= b,
        ensures
            true,
    {
        (a + b, a - b)
    }
}

#[test]
fn verus_macro_executes_cleanly_under_plain_cargo() {
    let rate = DiscountRate::const_new::<25>();
    assert_eq!(apply_discount(rate, 400), 300);

    let totals = [10, 20, 30, 40];
    let bucket = LedgerBucket::const_new::<3>();
    assert_eq!(bucket_total(&totals, bucket), 40);

    assert_eq!(pair_sum_diff(10, 4), (14, 6));
}

#[test]
#[allow(non_camel_case_types)]
fn verus_macro_preserves_nested_macros_ordinary_rust_proof_and_clause_aliases() {
    use core::cell::Cell;

    macro_rules! count_proof_tokens {
        (proof { $v:expr }) => {
            $v
        };
        () => {
            0
        };
    }

    struct proof {
        x: u64,
    }

    type returns = u64;
    type requires = u64;
    type ensures = u64;
    type default_ensures = u64;
    type decreases = u64;
    type recommends = u64;
    type opens_invariants = u64;
    type no_unwind = u64;

    verin::verus! {
        fn nested_macro_delims() -> (u64, u64, u64) {
            (
                count_proof_tokens!(proof { 7 }),
                count_proof_tokens![proof { 7 }],
                count_proof_tokens! { proof { 7 } },
            )
        }

        fn if_proof_and_struct_lit(proof: bool, hits: &Cell<u64>) -> u64 {
            let bump = || {
                hits.set(hits.get() + 1);
                42
            };
            let _ = proof { x: bump() };
            if proof {
                proof { x: bump() }.x
            } else {
                0
            }
        }

        fn ret_returns() -> returns { 1 }
        fn ret_requires() -> requires { 2 }
        fn ret_ensures() -> ensures { 3 }
        fn ret_default_ensures() -> default_ensures { 4 }
        fn ret_decreases() -> decreases { 5 }
        fn ret_recommends() -> recommends { 6 }
        fn ret_opens_invariants() -> opens_invariants { 7 }
        fn ret_no_unwind() -> no_unwind { 8 }
    }

    assert_eq!(count_proof_tokens!(), 0);
    assert_eq!(nested_macro_delims(), (7, 7, 7));

    let hits = Cell::new(0);
    assert_eq!(if_proof_and_struct_lit(true, &hits), 42);
    assert_eq!(hits.get(), 2);
    assert_eq!(if_proof_and_struct_lit(false, &hits), 0);
    assert_eq!(hits.get(), 3);

    assert_eq!(
        (
            ret_returns(),
            ret_requires(),
            ret_ensures(),
            ret_default_ensures(),
            ret_decreases(),
            ret_recommends(),
            ret_opens_invariants(),
            ret_no_unwind(),
        ),
        (1, 2, 3, 4, 5, 6, 7, 8)
    );
}

#[test]
#[allow(
    non_camel_case_types,
    dead_code,
    unused_braces,
    unused_parens,
    unused_macros,
    clippy::too_many_lines,
    clippy::elidable_lifetime_names,
    clippy::init_numbered_fields,
    clippy::unnecessary_operation,
    clippy::drop_non_drop,
    clippy::match_single_binding,
    clippy::unnecessary_wraps
)]
fn verus_macro_preserves_macro_defs_rust_types_where_bounds_and_proof_exprs() {
    use core::cell::Cell;

    struct Holder<const N: usize>;
    struct Container<T>(T);
    trait Approved {}
    struct Tagged;
    impl Approved for Tagged {}
    trait returns<'a> {}
    impl<'a> returns<'a> for u8 {}

    macro_rules! ty_brace {
        ($t:ty) => {
            $t
        };
    }

    struct EmptyProof {}
    struct proof {
        n: u8,
    }
    fn bump(t: &Cell<u8>) -> u8 {
        t.set(t.get() + 7);
        3
    }

    mod tuple_proof {
        use core::cell::Cell;
        pub struct proof(pub u8);
        pub fn bump_tuple(t: &Cell<u8>) -> u8 {
            t.set(t.get() + 5);
            1
        }
        verin::verus! {
            pub fn run(t: &Cell<u8>) {
                let _ = proof { 0: bump_tuple(t) };
                proof { 0: bump_tuple(t) };
            }
        }
    }

    mod empty_proof {
        pub struct proof {}
        macro_rules! forward_expr {
            ($e:expr) => {
                verin::verus! {
                    pub fn from_expr() -> proof { $e }
                }
            };
        }
        macro_rules! forward_block {
            ($b:block) => {
                verin::verus! {
                    pub fn from_block() -> proof { $b }
                }
            };
        }
        forward_expr!(r#proof {});
        forward_block!({ r#proof {} });

        verin::verus! {
            #[allow(clippy::needless_pass_by_value)]
            pub fn exercise(unit: proof) -> u8 {
                let _: [proof; 1] = [r#proof {}];
                drop(r#proof {});
                let _: proof = (r#proof {});
                match unit {
                    proof {} => 7,
                }
            }
        }
    }

    verin::verus! {
        fn empty_proof_stmt() -> u8 {
            proof {}
            7
        }

        proof fn tracked_return(x: u8) -> (tracked y: u8)
            ensures y == x,
        {
            x
        }

        spec fn higher_order_spec() -> spec_fn(int) -> int {
            |x: int| x
        }

        broadcast proof fn broadcast_lemma()
            ensures true,
        {}

        extern "C" fn extern_c_add(a: u8, b: u8) -> u8 {
            a + b
        }

        #[allow(missing_abi)]
        extern fn extern_rust_id(a: u8) -> u8 {
            a
        }

        fn const_generic_ret() -> Holder<{ 1 + 2 }> {
            Holder
        }

        fn macro_brace_ret() -> ty_brace! { u8 } {
            7
        }

        fn named_absolute_ret() -> (result: ::core::option::Option<u8>)
            ensures result.is_some(),
        {
            Some(7)
        }

        fn clause_lifetimes<'requires, 'returns, 'b>(
            s: &'requires str,
            _t: &'returns str,
        ) -> &'b str
            where 'requires: 'b,
        {
            s
        }

        fn hrtb_clause_trait<T>(x: T) -> T
            where T: for<'a> returns<'a>
        {
            x
        }

        fn fn_trait_then_clause_generic<F: Fn() -> u8, requires: Copy>(
            f: F,
            v: requires,
        ) -> (u8, requires) {
            (f(), v)
        }

        fn where_preserves_trailing_bounds<K, returns, V>(_k: K, reply: returns, v: V) -> (returns, returns, V)
            where K: Copy, returns: Copy, V: Approved,
        {
            (reply, reply, v)
        }

        fn local_macro_defs_are_opaque(t: &Cell<u8>) -> ((u8, u8), (u8, u8), (u8, u8)) {
            macro_rules! m_paren ( (proof { 7 }) => { 7 }; () => { 0 }; );
            macro_rules! m_bracket [ (proof { 7 }) => { 7 }; () => { 0 }; ];
            macro_rules! m_brace { (proof { 7 }) => { 7 }; () => { 0 }; }
            macro_rules! m_body {
                () => {
                    proof { #[cfg(all())] n: bump(t) }
                };
            }
            let _ = m_body!();
            (
                (m_paren!(), m_paren!(proof { 7 })),
                (m_bracket!(), m_bracket!(proof { 7 })),
                (m_brace!(), m_brace!(proof { 7 })),
            )
        }

        fn proof_field_variants(t: &Cell<u8>) {
            proof { #[cfg(all())] n: bump(t) };
            proof { #[allow(non_snake_case)] n: bump(t) };
            proof { n: ::core::convert::identity(bump(t)) };
            #[cfg(all())]
            proof { #[cfg(all())] n: bump(t) };
            let _ = [proof { #[cfg(all())] n: bump(t) }];
            drop(proof { #[cfg(all())] n: bump(t) });
            let _ = (proof { #[cfg(all())] n: bump(t) },);
            let f = || {
                proof { #[cfg(all())] n: bump(t) };
            };
            f();
        }

        impl Holder<{ 1 + 2 }> {
            fn value() -> u8 { 7 }
        }

        impl Container<fn(u8) -> u8> {
            fn seven() -> (out: u8) ensures out == 7, { 7 }
        }
    }

    assert_eq!(empty_proof_stmt(), 7);
    assert_eq!(extern_c_add(3, 4), 7);
    assert_eq!(extern_rust_id(9), 9);
    let _: Holder<3> = const_generic_ret();
    assert_eq!(Holder::<3>::value(), 7);
    assert_eq!(Container::<fn(u8) -> u8>::seven(), 7);
    assert_eq!(macro_brace_ret(), 7);
    assert_eq!(named_absolute_ret(), Some(7));
    assert_eq!(clause_lifetimes("ok", "ok"), "ok");
    assert_eq!(hrtb_clause_trait(7u8), 7);
    assert_eq!(fn_trait_then_clause_generic(|| 7, 3u8), (7, 3));
    let (r1, r2, _) = where_preserves_trailing_bounds(1u8, 2u8, Tagged);
    assert_eq!((r1, r2), (2, 2));

    let t = Cell::new(0);
    assert_eq!(local_macro_defs_are_opaque(&t), ((0, 7), (0, 7), (0, 7)));
    assert_eq!(t.get(), 7);

    let t2 = Cell::new(0);
    proof_field_variants(&t2);
    assert_eq!(t2.get(), 56);

    let t3 = Cell::new(0);
    tuple_proof::run(&t3);
    assert_eq!(t3.get(), 10);

    let _ = empty_proof::from_expr();
    let _ = empty_proof::from_block();
    assert_eq!(empty_proof::exercise(empty_proof::proof {}), 7);
}

#[test]
#[allow(
    non_camel_case_types,
    clippy::needless_else,
    clippy::if_same_then_else,
    clippy::too_many_lines
)]
fn verus_macro_preserves_empty_proof_operands_and_strips_standalone_unit_proofs() {
    struct proof {}

    impl core::ops::Sub<i8> for proof {
        type Output = i8;
        fn sub(self, _: i8) -> i8 {
            23
        }
    }

    impl core::ops::Mul<&i8> for proof {
        type Output = i8;
        fn mul(self, _: &i8) -> i8 {
            32
        }
    }

    impl core::ops::Index<usize> for proof {
        type Output = [i8; 1];
        fn index(&self, _: usize) -> &[i8; 1] {
            &[42]
        }
    }

    fn plain_sub() -> i8 {
        proof {} - 1
    }
    fn plain_mul() -> i8 {
        proof {} * &7
    }
    fn plain_idx() -> [i8; 1] {
        proof {}[0]
    }

    verin::verus! {
        fn wrapped_sub() -> i8 {
            r#proof {} - 1
        }
        fn wrapped_mul() -> i8 {
            r#proof {} * &7
        }
        fn wrapped_idx() -> [i8; 1] {
            r#proof {}[0]
        }
    }

    mod no_proof_struct_in_scope {
        verin::verus! {
            pub fn trailing_unit_proof() {
                proof {}
            }
            pub fn semicolon_unit_proof() {
                proof {};
            }
            pub fn semicolon_before_val() -> u8 {
                proof {};
                9
            }
            #[allow(clippy::unused_unit)]
            pub fn explicit_unit_ret() -> () {
                proof {}
            }
            pub fn nested_if_unit_proof(flag: bool) {
                if flag {
                    proof {}
                }
            }
            pub fn attributed_proof_does_not_skip_next() -> u8 {
                let mut n = 0_u8;
                #[cfg(any())]
                proof {};
                n += 1;
                n
            }
            pub fn nonterminal_if_else_proof_branches(c: bool) -> u8 {
                if c {
                    proof {}
                } else {
                    proof {}
                }
                7
            }
            spec fn ghost_static_lifetime(x: &'static u8) -> &'static u8 {
                x
            }
            spec fn id_spec(x: int) -> int {
                x
            }
            pub fn trigger_in_ensures() -> (v: u32)
                ensures forall|x: int| #[trigger] id_spec(x) == x,
            {
                1
            }
        }
    }

    mod drop_proof_initializers {
        use core::cell::Cell;

        thread_local! {
            static UNIT_DROPS: Cell<usize> = const { Cell::new(0) };
        }
        pub fn reset_drops() {
            UNIT_DROPS.with(|c| c.set(0));
        }
        pub fn get_drops() -> usize {
            UNIT_DROPS.with(Cell::get)
        }

        #[allow(
            non_camel_case_types,
            unused_braces,
            unused_parens,
            let_underscore_drop,
            irrefutable_let_patterns,
            clippy::never_loop
        )]
        mod inner {
            use super::UNIT_DROPS;
            pub struct proof {}
            impl Drop for proof {
                fn drop(&mut self) {
                    UNIT_DROPS.with(|c| c.set(c.get() + 1));
                }
            }
            pub fn reference() {
                let _ = { proof {} };
            }
            pub fn reference_if_let() {
                if let _ = { proof {} } {}
            }
            pub fn reference_while_let() {
                while let _ = { proof {} } {
                    break;
                }
            }
            verin::verus! {
                pub fn wrapped() {
                    let _ = { r#proof {} };
                }
                pub fn direct() {
                    let _ = r#proof {};
                }
                pub fn grouped() {
                    let _ = ({ r#proof {} });
                }
                pub fn if_let_wrapped() {
                    if let _ = { r#proof {} } {}
                }
                pub fn if_let_parens() {
                    if let _ = ({ r#proof {} }) {}
                }
                pub fn while_let_wrapped() {
                    while let _ = { r#proof {} } {
                        break;
                    }
                }
                pub fn while_let_parens() {
                    while let _ = ({ r#proof {} }) {
                        break;
                    }
                }
                #[allow(clippy::needless_pass_by_value)]
                pub fn guarded_match_pat(p: proof, c: bool) -> u8 {
                    match p {
                        proof {} if c => 1,
                        _ => 0,
                    }
                }
                pub fn typed() -> proof {
                    let p: proof = { r#proof {} };
                    p
                }
            }
        }

        pub fn verify_all() {
            for f in [
                inner::reference as fn(),
                inner::reference_if_let,
                inner::reference_while_let,
                inner::wrapped,
                inner::direct,
                inner::grouped,
                inner::if_let_wrapped,
                inner::if_let_parens,
                inner::while_let_wrapped,
                inner::while_let_parens,
            ] {
                reset_drops();
                f();
                assert_eq!(get_drops(), 1);
            }
            reset_drops();
            assert_eq!(inner::guarded_match_pat(inner::proof {}, true), 1);
            assert_eq!(inner::guarded_match_pat(inner::proof {}, false), 0);
            assert_eq!(get_drops(), 2);
            reset_drops();
            let p = inner::typed();
            drop(p);
            assert_eq!(get_drops(), 1);
        }
    }

    #[allow(clippy::match_bool, clippy::single_match)]
    mod unit_match_arm_proofs {
        verin::verus! {
            pub fn empty_proof_in_match_arm(b: bool) -> u8 {
                match b {
                    true => {
                        proof {}
                    }
                    false => {}
                }
                7
            }

            pub fn nonempty_proof_in_match_arm(b: bool) -> u8 {
                match b {
                    true => {
                        proof {
                            assert(true);
                        }
                    }
                    false => {}
                }
                7
            }
        }
    }

    macro_rules! verus_fwd_mul {
        ($e:expr) => {
            verin::verus! {
                fn forwarded_mul() -> u8 {
                    $e * 2
                }
            }
        };
    }
    verus_fwd_mul!(1 + 2);

    assert_eq!(wrapped_sub(), plain_sub());
    assert_eq!(wrapped_mul(), plain_mul());
    assert_eq!(wrapped_idx(), plain_idx());
    no_proof_struct_in_scope::trailing_unit_proof();
    no_proof_struct_in_scope::semicolon_unit_proof();
    no_proof_struct_in_scope::explicit_unit_ret();
    no_proof_struct_in_scope::nested_if_unit_proof(true);
    assert_eq!(no_proof_struct_in_scope::nonterminal_if_else_proof_branches(true), 7);
    assert_eq!(no_proof_struct_in_scope::nonterminal_if_else_proof_branches(false), 7);
    assert_eq!(no_proof_struct_in_scope::trigger_in_ensures(), 1);
    assert_eq!(no_proof_struct_in_scope::attributed_proof_does_not_skip_next(), 1);
    assert_eq!(no_proof_struct_in_scope::semicolon_before_val(), 9);
    assert_eq!(forwarded_mul(), 6);
    drop_proof_initializers::verify_all();
    assert_eq!(unit_match_arm_proofs::empty_proof_in_match_arm(true), 7);
    assert_eq!(unit_match_arm_proofs::empty_proof_in_match_arm(false), 7);
    assert_eq!(unit_match_arm_proofs::nonempty_proof_in_match_arm(true), 7);
    assert_eq!(unit_match_arm_proofs::nonempty_proof_in_match_arm(false), 7);
}

/// Verified items (`struct`, `enum`, `const`, `ghost struct`) and iterative loops
/// execute cleanly under plain `cargo` with `#[deny(missing_docs)]`.
#[deny(missing_docs)]
mod verus_items_and_loops_runtime {
    verin::verus! {
        /// Maximum step ceiling.
        pub const MAX_STEPS: usize = 8;

        /// Ghost-only model struct stripped under plain `cargo`.
        pub ghost struct GhostModel {
            /// Logical counter.
            pub count: int,
        }

        /// Spec-only constant stripped under plain `cargo`.
        pub open spec const SPEC_CEILING: int = 8;

        /// Action enum.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Action {
            /// Do nothing.
            Idle,
            /// Advance by delta.
            Step(u8),
            /// Stop with code.
            Halt {
                /// Halt code.
                code: u8,
            },
        }

        /// Outcome struct.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Outcome {
            /// Chosen action.
            pub action: Action,
            /// Step count.
            pub steps: usize,
        }

        /// Iterative `while` loop with `invariant` and `decreases`.
        pub fn sum_up_to(n: u32) -> (out: u32)
            requires n <= 100,
            ensures out <= n * n,
        {
            let mut i = 0;
            let mut acc = 0;
            #[verifier::loop_isolation(false)]
            while i < n
                invariant
                    i <= n,
                decreases
                    n - i,
            {
                proof { assert(i < n); }
                acc += i;
                i += 1;
            }
            acc
        }

        /// Iterative `for` loop with named iterator and `invariant`.
        #[allow(clippy::needless_range_loop)]
        pub fn count_zeros(slice: &[u8]) -> (out: usize)
            ensures out <= slice.len(),
        {
            let mut count = 0;
            for idx in it: 0..slice.len()
                invariant
                    count <= idx,
                    it.index == idx,
            {
                if slice[idx] == 0 {
                    count += 1;
                }
            }
            count
        }

        /// Iterative `loop` with `invariant_except_break`, `ensures`, and `decreases`.
        pub fn advance_until(start: u32, limit: u32) -> (out: u32)
            requires start <= limit,
            ensures out == limit,
        {
            let mut cur = start;
            loop
                invariant_except_break
                    cur <= limit,
                ensures
                    cur == limit,
                decreases
                    limit - cur,
            {
                if cur == limit {
                    break;
                }
                cur += 1;
            }
            cur
        }
    }
}

#[test]
fn verus_macro_supports_structs_enums_consts_and_loop_clauses_at_runtime() {
    use verus_items_and_loops_runtime::{
        Action, MAX_STEPS, Outcome, advance_until, count_zeros, sum_up_to,
    };

    assert_eq!(MAX_STEPS, 8);
    let outcome = Outcome { action: Action::Step(3), steps: MAX_STEPS };
    assert_eq!(outcome.action, Action::Step(3));
    assert_eq!(Action::Halt { code: 7 }, Action::Halt { code: 7 });
    assert_eq!(Action::Idle, Action::Idle);
    assert_eq!(sum_up_to(5), 10);
    assert_eq!(count_zeros(&[0, 1, 0, 2, 0]), 3);
    assert_eq!(advance_until(2, 7), 7);
}

#[allow(
    clippy::needless_range_loop,
    clippy::used_underscore_binding,
    non_camel_case_types,
    unused_braces,
    unused_variables
)]
mod verus_s14_1_soundness_regressions {
    macro_rules! ghost {
        ($t:ty) => {
            $t
        };
    }
    macro_rules! tracked {
        ($t:ty) => {
            $t
        };
    }

    pub const CAP: usize = 6;
    pub const N: u16 = 42;
    pub const SLOT_N: usize = 4;

    #[verin::domain(1..=N)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct NamedNBound(u16);

    #[verin::domain(index_below(SLOT_N))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct NamedSlotN(usize);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct r#type {
        bound: NamedNBound,
    }

    pub mod raw_enum {
        verin::verus! {
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum r#type {
                /// Variant A.
                A(u8),
            }
        }
    }

    pub mod nested {
        #[allow(dead_code)]
        pub const CAP: usize = 4;

        verin::verus! {
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum NestedBuf {
                /// Payload sized by parent `super::CAP` (6), not local `CAP` (4).
                Buf([u8; super::CAP]),
            }
        }
    }

    verin::verus! {
        #[cfg(false)]
        pub enum DisabledEnum {
            /// Never enabled.
            Never,
        }

        #[cfg(all())]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum AltEnum {
            /// Active branch.
            Active,
        }

        #[cfg(any())]
        pub enum AltEnum {
            /// Inactive branch.
            Inactive,
        }

        pub const extern "C" fn const_extern_c(x: u8) -> u8 {
            x + 1
        }

        const _: () = ();

        pub struct MacroTupleFields(pub ghost!(u8), pub tracked!(u8));

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum MacroVariantFields {
            /// Two 1-byte fields from `ghost!` and `tracked!` type macros.
            Pair(ghost!(u8), tracked!(u8)),
        }

        pub fn loop_clause_expr_block() -> usize {
            let mut n = 0;
            for _ in 0..2
                invariant () == { () }
            {
                n += 1;
            }
            n
        }

        pub fn loop_indexed_block_clause(mut i: u64, n: u64, arr: [u8; 1]) -> u64 {
            while i < n
                invariant { arr }[0] == 1
            {
                i += 1;
            }
            i
        }

        pub fn loop_followed_by_deref(sink: &mut usize) -> usize {
            let mut n = 0;
            for _ in 0..2
                invariant true,
            {
                n += 1;
            }
            *sink = 9;
            {
                n += 10;
            }
            n
        }

        pub fn loop_followed_by_matches() -> usize {
            let mut n = 0;
            for _ in 0..2
                invariant true,
            {
                n += 1;
            }
            let _ = matches!(n, 2);
            {
                n += 10;
            }
            n
        }

        pub fn loop_for_bounded_by_clause_names(
            invariant: usize,
            ensures: usize,
            decreases: usize,
            invariant_except_break: usize,
            invariant_ensures: usize,
        ) -> [usize; 5] {
            let mut c0 = 0;
            for i in 0..invariant {
                if i == 5 { break; }
                c0 += 1;
            }
            let mut c1 = 0;
            for i in 0..ensures {
                if i == 5 { break; }
                c1 += 1;
            }
            let mut c2 = 0;
            for i in 0..decreases {
                if i == 5 { break; }
                c2 += 1;
            }
            let mut c3 = 0;
            for i in 0..invariant_except_break {
                if i == 5 { break; }
                c3 += 1;
            }
            let mut c4 = 0;
            for i in 0..invariant_ensures {
                if i == 5 { break; }
                c4 += 1;
            }
            [c0, c1, c2, c3, c4]
        }

        pub fn loop_for_bounded_by_invariant_with_clause(invariant: usize) -> usize {
            let mut c = 0;
            for i in 0..invariant
                invariant i <= invariant,
            {
                c += 1;
            }
            c
        }

        pub fn loop_open_range_with_clause() -> usize {
            let mut c = 0;
            for i in 0..
                invariant i >= 0,
            {
                if i == 3 {
                    break;
                }
                c += 1;
            }
            c
        }
    }
}

#[test]
fn verus_s14_1_regressions_execute_identically_to_plain_rust() {
    use verus_s14_1_soundness_regressions as m;

    // Named `const N` in `1..=N` and `index_below` works with `const_new`.
    let b = m::NamedNBound::const_new::<42>();
    assert_eq!(*b.as_inner(), 42);
    assert!(m::NamedNBound::try_new(43).is_err());
    let slot = m::NamedSlotN::const_new::<3>();
    assert_eq!(*slot.get_from(&[10, 20, 30, 40]), 40);

    // Composite `r#type` and `pub enum r#type` compile and work.
    let raw_model = m::r#type::new(b);
    assert_eq!(*raw_model.bound(), b);
    let _ = m::raw_enum::r#type::A(1);
    let _ = m::AltEnum::Active;

    // `nested::NestedBuf` uses `super::CAP == 6`.
    let m::nested::NestedBuf::Buf(arr) = m::nested::NestedBuf::Buf([0u8; 6]);
    assert_eq!(arr.len(), 6);

    // `const extern "C" fn` and `ghost!()`/`tracked!()` tuple fields preserve full layout.
    assert_eq!(m::const_extern_c(7), 8);
    assert_eq!(core::mem::size_of::<m::MacroTupleFields>(), 2);
    let pair = m::MacroTupleFields(1, 2);
    assert_eq!((pair.0, pair.1), (1, 2));
    assert_eq!(m::MacroVariantFields::Pair(3, 4), m::MacroVariantFields::Pair(3, 4));

    // Loop clause expression blocks, post-loop statements, and clause-named bounds.
    assert_eq!(m::loop_clause_expr_block(), 2);
    assert_eq!(m::loop_indexed_block_clause(0, 3, [1]), 3);
    let mut sink = 0;
    assert_eq!(m::loop_followed_by_deref(&mut sink), 12);
    assert_eq!(sink, 9);
    assert_eq!(m::loop_followed_by_matches(), 12);
    assert_eq!(m::loop_for_bounded_by_clause_names(2, 2, 2, 2, 2), [2, 2, 2, 2, 2]);
    assert_eq!(m::loop_for_bounded_by_invariant_with_clause(4), 4);
    assert_eq!(m::loop_open_range_with_clause(), 3);
}

mod verus_s15_1_impl_items {
    macro_rules! emit_getter {
        () => {
            pub fn macro_value(&self) -> u8 {
                self.0
            }
        };
    }

    macro_rules! emit_braced_getter {
        ($name:ident) => {
            pub fn $name(&self) -> u8 {
                self.0 + 1
            }
        };
    }

    pub trait Get {
        type Value;
        fn value(&self) -> Self::Value;
    }

    pub trait GenericAssoc {
        type Out<T>
        where
            T: Copy;
        fn wrap<T: Copy>(&self, x: T) -> Self::Out<T>;
    }

    verin::verus! {
        pub struct Boxed(pub u8);

        impl Boxed {
            #![allow(dead_code)]
            #![verifier::inline]

            emit_getter!();
            emit_braced_getter! { braced_value }
        }

        impl Get for Boxed {
            #[cfg(all())]
            type Value = u8;

            fn value(&self) -> u8 {
                self.0
            }
        }

        impl GenericAssoc for Boxed {
            type Out<T> = (u8, T) where T: Copy;

            fn wrap<T: Copy>(&self, x: T) -> (u8, T) {
                (self.0, x)
            }
        }
    }
}

#[test]
fn verus_s15_1_impl_inner_attrs_assoc_types_and_macros() {
    use verus_s15_1_impl_items::{Boxed, GenericAssoc, Get};

    let b = Boxed(7);
    assert_eq!(b.value(), 7);
    assert_eq!(b.macro_value(), 7);
    assert_eq!(b.braced_value(), 8);
    assert_eq!(b.wrap(true), (7, true));
}

#[allow(dead_code, unused_braces, clippy::too_many_lines)]
mod verus_s16_b1_regressions {
    macro_rules! emit_forwarded {
        ($n:expr) => {
            verin::verus! {
                pub struct FwdTuple(pub [u8; $n * 2]);
                pub struct FwdRecord { pub value: [u8; $n * 2] }
                pub enum FwdState { A = $n * 2, B }
                pub const FWD_LIMIT: usize = $n * 2;
                pub struct FwdDefault<const N: usize = { $n * 2 }>(pub [u8; N]);
                pub fn fwd_ret() -> [u8; $n * 2] { [0u8; $n * 2] }
                pub fn fwd_val() -> usize { $n * 2 }
            }
        };
    }

    macro_rules! wrap_loop_block {
        ($n:ident, $seen:ident, $body:block) => {
            verin::verus! {
                pub fn count_fwd(mut $n: u8) -> u16 {
                    let mut $seen = 0;
                    while $n > 0 invariant true, $body
                    { $seen += 1; $n = 0; }
                    $seen + u16::from($n)
                }
            }
        };
    }

    macro_rules! wrap_fn_block {
        ($body:block) => {
            verin::verus! {
                pub fn fwd_fn_body() -> u8 $body
            }
        };
    }

    emit_forwarded!(1 + 1);
    wrap_loop_block!(n, seen, {
        seen += 1;
        n -= 1;
    });
    wrap_fn_block!({ 42 });

    pub trait AssocArray {
        type Bytes;
        fn bytes_len() -> usize;
    }

    verin::verus! {
        #[cfg_attr(all(), verifier::ext_equal)]
        #[cfg_attr(all(), cfg_attr(all(), r#verifier::inline))]
        #[r#cfg_attr(all(), ::verifier::inline, allow(dead_code))]
        #[r#verifier::inline]
        #[::verifier::inline]
        pub struct ProofSizedTuple(pub [u8; { proof {}; 7 }]);

        pub struct ProofSizedNamed {
            #[cfg_attr(all(), verifier::inline)]
            pub raw: [u8; { proof {}; 7 }],
        }

        pub enum ProofDisc {
            Ready = { proof {}; 7 },
        }

        pub enum ProofVariant {
            Raw([u8; { proof {}; 7 }]),
        }

        pub struct ProofDefault<const N: usize = { proof {}; 7 }>(pub [u8; N]);

        pub const PROOF_TY_CONST: [u8; { proof {}; 7 }] = [0; { proof {}; 7 }];

        pub const fn seven_arg(x: [u8; { proof {}; 7 }]) -> usize {
            x.len()
        }

        pub fn seven_ret() -> [u8; { proof {}; 7 }] {
            [0; { proof {}; 7 }]
        }

        pub fn seven_bound<T>(x: T) -> usize
        where
            T: Into<[u8; { proof {}; 7 }]>,
        {
            x.into().len()
        }

        impl ProofDefault<{ proof {}; 7 }> {
            #![cfg_attr(all(), verifier::inline)]
            #![r#verifier::inline]
            #![allow(dead_code)]

            pub const exec fn check_len() -> usize {
                7
            }
        }

        impl AssocArray for ProofSizedTuple {
            #[cfg_attr(all(), verifier::inline)]
            type Bytes = [u8; { proof {}; 7 }];

            fn bytes_len() -> usize {
                core::mem::size_of::<Self::Bytes>()
            }
        }

        spec fn union() -> int { 1 }
        spec const ONE: int = union();
        spec const TWO: int = union!();
        spec const FUN: spec_fn(int) -> int = |v: int| v;
        spec const OPT: Option<spec_fn(int) -> int> = None;
        pub uninterp spec fn abstract_metric(x: int) -> int;
        pub open(crate) spec fn open_crate_metric(union: int) -> int
            requires union > 0,
        {
            union
        }
        pub broadcast group metrics_group { open_crate_metric };
        pub const SAVED_AFTER_SPECS: u8 = 6;
    }
}

#[test]
fn verus_s16_b1_attrs_items_const_exprs_and_forwarded_blocks() {
    use verus_s16_b1_regressions as m;

    assert_eq!(core::mem::size_of::<m::FwdTuple>(), 4);
    assert_eq!(core::mem::size_of::<m::FwdRecord>(), 4);
    assert_eq!(m::FwdState::A as usize, 4);
    assert_eq!(m::FwdState::B as usize, 5);
    assert_eq!(m::FWD_LIMIT, 4);
    assert_eq!(core::mem::size_of::<m::FwdDefault>(), 4);
    assert_eq!(m::fwd_ret().len(), 4);
    assert_eq!(m::fwd_val(), 4);

    assert_eq!(m::count_fwd(0), 1);
    assert_eq!(m::count_fwd(5), 6);
    assert_eq!(m::fwd_fn_body(), 42);

    assert_eq!(m::ProofSizedTuple([0; 7]).0.len(), 7);
    assert_eq!(m::ProofSizedNamed { raw: [0; 7] }.raw.len(), 7);
    assert_eq!(m::ProofDisc::Ready as usize, 7);
    let m::ProofVariant::Raw(raw) = m::ProofVariant::Raw([0; 7]);
    assert_eq!(raw.len(), 7);
    let def: m::ProofDefault = m::ProofDefault([0; 7]);
    assert_eq!(def.0.len(), 7);
    assert_eq!(m::PROOF_TY_CONST.len(), 7);
    assert_eq!(m::seven_arg([0; 7]), 7);
    assert_eq!(m::seven_ret().len(), 7);
    assert_eq!(m::seven_bound([0u8; 7]), 7);
    assert_eq!(m::ProofDefault::<7>::check_len(), 7);
    assert_eq!(<m::ProofSizedTuple as m::AssocArray>::bytes_len(), 7);
    assert_eq!(m::SAVED_AFTER_SPECS, 6);
}

#[deny(unused_braces, redundant_semicolons)]
mod verus_s16_b2_warning_free {
    verin::verus! {
        pub const SEVEN: u8 = {
            proof {
                assert(true);
            }
            7
        };

        pub const SEVEN_SEMI: u8 = {
            proof {
                assert(true);
            };
            7
        };

        pub fn if_cond_proof(b: bool) -> bool {
            proof {
                assert(true);
            };
            if {
                proof {
                    assert(true);
                }
                b
            } {
                b
            } else {
                false
            }
        }

        pub struct ArrayProofLen(pub [u8; { proof {}; 7 }]);

        pub fn block_braces_span(erased: bool) -> u8 {
            if erased {
                return {
                    proof {
                        assert(true);
                    }
                    7u8
                };
            }
            1u8
        }

        pub fn nested_spec_fn_braces_span(flag: bool) -> u8 {
            if flag {
                return {
                    spec fn helper() -> int {
                        1
                    }
                    9u8
                };
            }
            0u8
        }
    }
}

#[allow(
    non_camel_case_types,
    dead_code,
    unused_parens,
    clippy::too_many_lines,
    clippy::struct_excessive_bools,
    clippy::match_bool,
    clippy::single_match,
    clippy::match_same_arms,
    clippy::if_same_then_else,
    clippy::blocks_in_conditions
)]
mod verus_s16_b2_loops_and_erasure {
    use core::cell::Cell;
    use core::sync::atomic::{AtomicUsize, Ordering};

    pub static DROPS: AtomicUsize = AtomicUsize::new(0);

    pub struct proof {}

    impl Drop for proof {
        fn drop(&mut self) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
    }

    pub trait Touch {
        fn touch(self, tag: &Cell<u8>);
    }

    impl Touch for proof {
        fn touch(self, tag: &Cell<u8>) {
            tag.set(1);
        }
    }

    impl Touch for () {
        fn touch(self, tag: &Cell<u8>) {
            tag.set(2);
        }
    }

    type Id<T> = T;

    pub struct Config {
        pub matches: bool,
        pub is: bool,
        pub forall: bool,
        pub exists: bool,
        pub choose: bool,
    }

    macro_rules! invariant {
        ($dst:ident) => {
            $dst += 3;
        };
    }

    macro_rules! decreases {
        ($dst:ident) => {
            $dst += 4;
        };
    }

    macro_rules! is {
        ($dst:ident) => {
            $dst += 5;
        };
    }

    macro_rules! id {
        ($p:expr) => {
            $p
        };
    }

    fn make_proof() -> proof {
        proof {}
    }

    verin::verus! {
        pub fn open_range_grouped() -> usize {
            let mut n = 0usize;
            for i in 0.. invariant (i <= 3), {
                if i == 3 {
                    break;
                }
                n += 1;
            }
            n
        }

        pub fn open_range_braced() -> usize {
            let mut n = 0usize;
            for i in 0.. invariant { i <= 3 }, {
                if i == 3 {
                    break;
                }
                n += 1;
            }
            n
        }

        pub fn open_range_negated() -> usize {
            let mut n = 0usize;
            for i in 0.. invariant !(i > 3), {
                if i == 3 {
                    break;
                }
                n += 1;
            }
            n
        }

        pub fn post_loop_clause_macros() -> [usize; 3] {
            let mut a = 0usize;
            for _ in 0..2 invariant true, { a += 1; } invariant! { a } { a += 10; }
            let mut b = 0usize;
            for _ in 0..2 invariant true, { b += 1; } decreases! { b } { b += 10; }
            let mut c = 0usize;
            for _ in 0..2 invariant true, { c += 1; } is! { c } { c += 10; }
            [a, b, c]
        }

        pub fn generic_cast_and_keyword_fields(cfg: &Config) -> [usize; 6] {
            assert!(cfg.matches && cfg.is && cfg.forall && cfg.exists && cfg.choose);
            let mut n: Id<usize> = 0;
            for _ in 0..2 invariant n <= 2 as Id<usize> { n += 1; } { n += 10; }
            let c1 = n;
            n = 0;
            while n < 2 invariant n <= 2 as Id<usize> { n += 1; } { n += 10; }
            let c2 = n;
            n = 0;
            loop invariant n <= 2 as Id<usize> { n += 1; if n >= 2 { break; } } { n += 10; }
            let c3 = n;
            n = 0;
            for _ in 0..2 invariant cfg.matches { n += 1; } { n += 10; }
            let f1 = n;
            n = 0;
            while n < 2 invariant cfg.is && cfg.forall && cfg.exists { n += 1; } { n += 10; }
            let f2 = n;
            n = 0;
            loop invariant cfg.choose { n += 1; if n >= 2 { break; } } { n += 10; }
            [c1, c2, c3, f1, f2, n]
        }

        pub fn match_arm_receiver(b: bool, tag: &Cell<u8>) {
            match b {
                true => { r#proof {} }.touch(tag),
                false => (),
            }
        }

        #[allow(unused_braces)]
        pub fn else_if_braced_cond(c: bool) -> proof {
            if c {
                r#proof {}
            } else if { true } {
                r#proof {}
            } else {
                r#proof {}
            }
        }

        pub fn bound_loop_empty_proof(mut ready: bool) -> u8 {
            let out = loop {
                if ready {
                    break 7;
                }
                ready = true;
                proof {}
            };
            out
        }

        pub fn match_semi_drops() {
            match true {
                true => { r#proof {} },
                false => { r#proof {} },
            };
        }

        pub fn match_semi_mixed_arm() {
            match true {
                true => { r#proof {} },
                false => make_proof(),
            };
        }

        #[allow(clippy::needless_pass_by_value)]
        pub fn guarded_match_generic_and_macro(p1: proof, p2: proof, c: bool) -> (u8, u8) {
            let a = match Result::<proof, ()>::Ok(p1) {
                Ok(proof {}) if c => 1,
                _ => 0,
            };
            let b = match id! { p2 } {
                proof {} if c => 2,
                _ => 0,
            };
            (a, b)
        }
    }
}

#[test]
fn verus_s16_b2_warning_free_loops_and_proof_erasure() {
    use core::cell::Cell;
    use core::sync::atomic::Ordering;

    use verus_s16_b2_loops_and_erasure as m;

    assert_eq!(verus_s16_b2_warning_free::SEVEN, 7);
    assert_eq!(verus_s16_b2_warning_free::SEVEN_SEMI, 7);
    assert!(verus_s16_b2_warning_free::if_cond_proof(true));
    assert!(!verus_s16_b2_warning_free::if_cond_proof(false));
    assert_eq!(verus_s16_b2_warning_free::ArrayProofLen([0; 7]).0.len(), 7);
    assert_eq!(verus_s16_b2_warning_free::block_braces_span(true), 7);
    assert_eq!(verus_s16_b2_warning_free::block_braces_span(false), 1);
    assert_eq!(verus_s16_b2_warning_free::nested_spec_fn_braces_span(true), 9);
    assert_eq!(verus_s16_b2_warning_free::nested_spec_fn_braces_span(false), 0);

    assert_eq!(m::open_range_grouped(), 3);
    assert_eq!(m::open_range_braced(), 3);
    assert_eq!(m::open_range_negated(), 3);
    assert_eq!(m::post_loop_clause_macros(), [15, 16, 17]);
    let cfg = m::Config { matches: true, is: true, forall: true, exists: true, choose: true };
    assert_eq!(m::generic_cast_and_keyword_fields(&cfg), [12, 12, 12, 12, 12, 12]);

    let tag = Cell::new(0);
    m::match_arm_receiver(true, &tag);
    assert_eq!(tag.get(), 1);
    drop(m::else_if_braced_cond(true));
    assert_eq!(m::bound_loop_empty_proof(false), 7);

    m::DROPS.store(0, Ordering::SeqCst);
    m::match_semi_drops();
    assert_eq!(m::DROPS.load(Ordering::SeqCst), 1);

    m::DROPS.store(0, Ordering::SeqCst);
    m::match_semi_mixed_arm();
    assert_eq!(m::DROPS.load(Ordering::SeqCst), 1);

    assert_eq!(m::guarded_match_generic_and_macro(m::proof {}, m::proof {}, true), (1, 2));
}

mod verus_s16_c2_caller_scope {
    pub const CAP: usize = 3;

    pub mod child {
        #[allow(dead_code)]
        pub const CAP: usize = 9;
        #[allow(dead_code)]
        pub const LEN: usize = 1;

        macro_rules! choose {
            (self::LEN) => {
                1usize
            };
            (super::LEN) => {
                2usize
            };
        }

        pub const SUPER_LEN_CONTROL: usize = choose!(super::LEN);

        verin::verus! {
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum Count {
                A([u8; choose!(self::LEN)]),
            }

            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum Packet {
                Buf([u8; super::CAP]),
            }

            #[cfg_attr(all(), cfg(any()))]
            pub enum DisabledCondEnum {
                Never,
            }

            #[cfg_attr(all(), cfg(all()))]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum CondAltEnum {
                Active,
            }

            #[cfg_attr(all(), cfg(any()))]
            pub enum CondAltEnum {
                Inactive,
            }

            pub fn count_width() -> usize {
                let c = Count::A([0u8; choose!(self::LEN)]);
                match c {
                    Count::A(buf) => buf.len(),
                }
            }

            pub fn packet_size() -> usize {
                let p = Packet::Buf([0u8; super::CAP]);
                match p {
                    Packet::Buf(buf) => buf.len(),
                }
            }
        }
    }
}

#[test]
fn verus_s16_c2_caller_scope_matches_plain_rust() {
    assert_eq!(verus_s16_c2_caller_scope::child::SUPER_LEN_CONTROL, 2);
    assert_eq!(verus_s16_c2_caller_scope::child::count_width(), 1);
    assert_eq!(verus_s16_c2_caller_scope::child::packet_size(), 3);
    assert_eq!(
        verus_s16_c2_caller_scope::child::CondAltEnum::Active,
        verus_s16_c2_caller_scope::child::CondAltEnum::Active,
    );
}

#[allow(
    non_camel_case_types,
    unused_assignments,
    unused_braces,
    unused_must_use,
    unused_parens,
    unused_variables,
    clippy::blocks_in_conditions,
    clippy::if_same_then_else,
    clippy::match_bool,
    clippy::match_same_arms,
    clippy::never_loop,
    clippy::no_effect,
    clippy::range_plus_one,
    clippy::single_match,
    clippy::unit_arg
)]
mod verus_s16_d1_loops_and_erasure {
    use core::sync::atomic::{AtomicUsize, Ordering};

    pub static DROPS: AtomicUsize = AtomicUsize::new(0);

    pub struct proof {}

    impl Drop for proof {
        fn drop(&mut self) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
    }

    pub struct Bounds {
        pub upper: usize,
    }

    pub fn unit(_: ()) {}

    pub trait HasAssoc {
        type Out;
    }

    verin::verus! {
        pub fn invariant(x: usize) -> usize {
            x
        }

        // L65 & L33: bounded iterators with clause-named compound endpoints and adjacent blocks.
        #[allow(clippy::needless_pass_by_value)]
        pub fn bounded_clause_endpoints(invariant: Bounds, decreases: [usize; 1], ensures: usize) -> [usize; 3] {
            let mut a = 0usize;
            for i in 0usize..invariant.upper {
                a += 1;
                if i >= 5 { break; }
            }
            let mut d = 0usize;
            for i in 0usize..decreases[0] {
                d += 1;
                if i >= 5 { break; }
            }
            let mut e = 0usize;
            for i in 0usize..ensures + 1 {
                e += 1;
                if i >= 5 { break; }
            }
            [a, d, e]
        }

        pub fn bounded_clause_calls() -> [usize; 2] {
            let mut b = 0usize;
            for i in 0usize..invariant(2) {
                b += 1;
                if i >= 5 { break; }
            }
            let mut c = 0usize;
            for i in 0usize..invariant(0) {
                c += 1;
                if i >= 5 { break; }
            }
            [b, c]
        }

        pub fn adjacent_block_after_bounded_loop(invariant: usize) -> usize {
            let mut n = 0usize;
            for _ in 0usize..invariant {
                n += 1;
            }
            {
                n += 10;
            }
            n
        }

        // L29: trailing invariant comma followed by deref assignment or closure.
        pub fn trailing_comma_assign_and_closure() -> [usize; 4] {
            let mut n1 = 0usize;
            let mut slot = ();
            let dst = &mut slot;
            for _ in 0usize..2 invariant true, {
                n1 += 1;
            }
            *dst = loop {
                n1 += 10;
                break;
            };

            let mut n2 = 0usize;
            for _ in 0usize..2 invariant true, {
                n2 += 1;
            }
            || loop {
                n2 += 10;
                break;
            };

            let mut n3 = 0usize;
            while n3 < 2 invariant true, {
                n3 += 1;
            }
            *dst = loop {
                n3 += 10;
                break;
            };

            let mut n4 = 0usize;
            loop invariant true, {
                n4 += 1;
                break;
            }
            || loop {
                n4 += 10;
                break;
            };

            [n1, n2, n3, n4]
        }

        // L59: bare operand named matches/is/forall/exists/choose followed by `if`.
        #[allow(clippy::fn_params_excessive_bools, clippy::many_single_char_names)]
        pub fn bare_keyword_operands(
            matches: bool,
            is: bool,
            forall: bool,
            exists: bool,
            choose: bool,
        ) -> [usize; 5] {
            let mut a = 0usize;
            for _ in 0usize..2 invariant matches { a += 1; }
            if true { a += 10; }

            let mut b = 0usize;
            while b < 2 invariant is { b += 1; }
            if true { b += 10; }

            let mut c = 0usize;
            loop invariant forall { c += 1; if c == 2 { break; } }
            if true { c += 10; }

            let mut d = 0usize;
            for _ in 0usize..2 invariant exists { d += 1; }
            if true { d += 10; }

            let mut e = 0usize;
            while e < 2 invariant choose { e += 1; }
            if true { e += 10; }

            [a, b, c, d, e]
        }

        // L31 & L57: explicit unit proof positions and no-else `if` with semicolon/binding/arg.
        pub fn explicit_unit_and_no_else_if(b: bool) -> u8 {
            let () = { proof {} };
            let _: () = { proof {} };
            let f = || -> () { proof {} };
            f();
            match b {
                true => match b {
                    true => { proof {} },
                    false => {},
                },
                false => {},
            }
            if b { proof {} };
            let () = if b { proof {} };
            unit(if b { proof {} });
            if !b { proof {} } else if b { proof {} };
            7
        }

        pub fn value_binding_proof_drops() {
            let _p = { r#proof {} };
        }

        // L61: guarded `proof {}` pattern after compound scrutinees.
        #[allow(clippy::many_single_char_names)]
        pub fn guarded_compound_scrutinees(p1: proof, p2: proof, p3: proof, p4: proof, c: bool) -> [u8; 4] {
            let a = match if c { p1 } else { p1 } {
                proof {} if c => 1,
                _ => 0,
            };
            let b = match match c { true => p2, false => p2 } {
                proof {} if c => 2,
                _ => 0,
            };
            let d = match 'blk: loop { break 'blk p3; } {
                proof {} if c => 3,
                _ => 0,
            };
            let e = match { p4 } {
                proof {} if c => 4,
                _ => 0,
            };
            [a, b, d, e]
        }

        // L63: nonempty and unterminated empty proof blocks across all type-level const positions.
        pub enum DiscFilled {
            Ready = { proof { assert(true); } 7 },
            Empty = { proof {} 8 },
        }
        pub struct TupleFilled(pub [u8; { proof { assert(true); } 7 }]);
        pub struct TupleEmpty(pub [u8; { proof {} 7 }]);
        pub struct NamedFilled {
            pub raw: [u8; { proof { assert(true); } 7 }],
        }
        pub enum VariantFilled {
            Raw([u8; { proof { assert(true); } 7 }]),
        }
        pub const CONST_FILLED: [u8; { proof { assert(true); } 7 }] = [0; { proof { assert(true); } 7 }];
        pub struct ConstRow<const N: usize = { proof { assert(true); } 7 }>(pub [u8; N]);
        impl ConstRow<{ proof { assert(true); } 7 }> {
            pub fn check() -> usize { 7 }
        }
        impl HasAssoc for ConstRow<7> {
            type Out = [u8; { proof { assert(true); } 7 }];
        }
        pub fn fn_positions_filled<T>(x: [u8; { proof { assert(true); } 7 }], y: T) -> [u8; { proof { assert(true); } 7 }]
        where
            T: Into<[u8; { proof { assert(true); } 7 }]>,
        {
            let _local: [u8; { proof { assert(true); } 7 }] = y.into();
            x
        }
        pub fn named_ret_filled() -> (out: [u8; { proof { assert(true); } 7 }]) {
            [0; 7]
        }
    }
}

#[test]
fn verus_s16_d1_loops_erasure_and_type_const_proofs() {
    use core::sync::atomic::Ordering;
    use verus_s16_d1_loops_and_erasure as m;

    assert_eq!(m::bounded_clause_endpoints(m::Bounds { upper: 2 }, [2], 1), [2, 2, 2]);
    assert_eq!(m::bounded_clause_calls(), [2, 0]);
    assert_eq!(m::adjacent_block_after_bounded_loop(2), 12);
    assert_eq!(m::trailing_comma_assign_and_closure(), [12, 2, 12, 1]);
    assert_eq!(m::bare_keyword_operands(true, true, true, true, true), [12, 12, 12, 12, 12]);
    assert_eq!(m::explicit_unit_and_no_else_if(true), 7);
    assert_eq!(m::explicit_unit_and_no_else_if(false), 7);

    m::DROPS.store(0, Ordering::SeqCst);
    m::value_binding_proof_drops();
    assert_eq!(m::DROPS.load(Ordering::SeqCst), 1);

    assert_eq!(
        m::guarded_compound_scrutinees(m::proof {}, m::proof {}, m::proof {}, m::proof {}, true),
        [1, 2, 3, 4],
    );
    assert_eq!(
        m::guarded_compound_scrutinees(m::proof {}, m::proof {}, m::proof {}, m::proof {}, false),
        [0, 0, 0, 0],
    );

    assert_eq!(m::DiscFilled::Ready as usize, 7);
    assert_eq!(m::DiscFilled::Empty as usize, 8);
    assert_eq!(m::TupleFilled([0; 7]).0.len(), 7);
    assert_eq!(m::TupleEmpty([0; 7]).0.len(), 7);
    assert_eq!(m::NamedFilled { raw: [0; 7] }.raw.len(), 7);
    let m::VariantFilled::Raw(v) = m::VariantFilled::Raw([0; 7]);
    assert_eq!(v.len(), 7);
    assert_eq!(m::CONST_FILLED.len(), 7);
    let r: m::ConstRow = m::ConstRow([0; 7]);
    assert_eq!(r.0.len(), 7);
    assert_eq!(m::ConstRow::<7>::check(), 7);
    let assoc: <m::ConstRow<7> as m::HasAssoc>::Out = [0; 7];
    assert_eq!(assoc.len(), 7);
    assert_eq!(m::fn_positions_filled([0; 7], [0u8; 7]).len(), 7);
    assert_eq!(m::named_ret_filled().len(), 7);
}

#[allow(dead_code, non_upper_case_globals, unused_macros)]
mod verus_s16_d2_spec_types_and_modifiers {
    pub type Alias = u8;

    macro_rules! byte {
        () => {
            u8
        };
    }

    macro_rules! wrap_spec {
        ($ty:ty) => {
            verin::verus! {
                spec fn project(x: $ty) -> $ty { x }
                spec fn nested() -> spec_fn(int) -> $ty { |_: int| unimplemented!() }
                pub const KEEP: u8 = 7;
            }
        };
    }

    pub mod fwd_pair {
        wrap_spec!((u8, u8));
    }

    pub mod fwd_arr {
        wrap_spec!([u8; 2]);
    }

    pub mod child {
        pub type LocalAlias = u8;

        verin::verus! {
            pub struct S {
                pub v: u8,
            }

            impl S {
                spec fn ret_self() -> Self { S { v: 1 } }
                spec fn ret_ref(x: &Self) -> &Self { x }
                spec fn ret_double_ref(x: &&Self) -> &&Self { x }
                spec fn ret_self_mod() -> self::LocalAlias { 1 }
                spec fn ret_super_mod() -> super::Alias { 1 }
                spec fn ret_crate_mod() -> crate::verus_s16_d2_spec_types_and_modifiers::Alias { 1 }
                spec const SELF_C: Self = S { v: 1 };
            }

            spec fn mac_p() -> byte!() { 7u8 }
            spec fn mac_b() -> byte![] { 7u8 }
            spec fn mac_c() -> byte! {} { 7u8 }
            spec const MAC_CONST: byte!() = 7u8;

            pub const open: u8 = 1;
            pub const closed: u8 = 2;
            pub const exec: u8 = 3;
            pub const proof: u8 = 4;
            pub const spec: u8 = 5;
            pub const uninterp: u8 = 6;
            pub const broadcast: u8 = 7;

            spec fn open() -> int { 1 }
            spec fn closed() -> int { 2 }
            spec fn exec() -> int { 3 }
            spec fn proof() -> int { 4 }
            spec fn spec() -> int { 5 }
            spec fn uninterp() -> int { 6 }
            spec fn broadcast() -> int { 7 }

            spec const CALLS: int =
                open() + closed() + exec() + proof() + spec() + uninterp() + broadcast();

            pub const SAVED: u8 = 6;
        }

        pub mod param_scope {
            verin::verus! {
                pub fn check_open_param(open: bool) -> bool
                    ensures open,
                {
                    open
                }
            }
        }
    }
}

#[test]
fn verus_s16_d2_spec_types_modifiers_and_paths() {
    use verus_s16_d2_spec_types_and_modifiers as m;

    assert_eq!(m::fwd_pair::KEEP, 7);
    assert_eq!(m::fwd_arr::KEEP, 7);
    assert_eq!(
        [
            m::child::open,
            m::child::closed,
            m::child::exec,
            m::child::proof,
            m::child::spec,
            m::child::uninterp,
            m::child::broadcast,
            m::child::SAVED,
        ],
        [1, 2, 3, 4, 5, 6, 7, 6],
    );
    assert!(m::child::param_scope::check_open_param(true));
}

#[allow(
    non_camel_case_types,
    non_upper_case_globals,
    unused_braces,
    unused_macros,
    unused_must_use,
    unused_parens,
    unused_variables,
    clippy::all,
    clippy::pedantic
)]
mod verus_s16_e2_regressions {
    macro_rules! wrap_turbo {
        ($m:ty) => {
            verin::verus! {
                spec fn v(x: $m) -> $m { x }
                pub const KEEP: u8 = 7;
            }
        };
    }

    macro_rules! emit_saved {
        () => {
            pub const SAVED: u8 = 7;
        };
    }

    macro_rules! yes {
        () => {
            true
        };
    }

    pub mod fwd_turbo {
        wrap_turbo!(Option::<u8>);
    }

    pub struct proof {}

    impl proof {
        pub fn touch(self) {}
    }

    impl core::ops::Index<usize> for proof {
        type Output = usize;
        fn index(&self, idx: usize) -> &usize {
            &[7usize, 11][idx]
        }
    }

    fn id_p(p: proof) -> proof {
        p
    }

    fn id_b(b: bool) -> bool {
        b
    }

    verin::verus! {
        pub struct HasUnion {
            pub union: bool,
        }

        pub fn exec_union_bare(union: bool) -> (v: bool)
            requires union
            ensures v
        {
            union
        }

        pub fn member_union(x: HasUnion) -> (v: bool)
            requires x.union
            ensures v
        {
            x.union
        }

        proof fn proof_union_bare(union: bool)
            requires union
            ensures union
        {}

        spec fn spec_union_bare(union: bool) -> bool
            recommends union
            decreases 1
        {
            union
        }

        spec const union: Option<u8> = Some(7u8);
        spec const TEST_UNION_IS: bool = union is Some;
        spec const TURBO_DIRECT: Option::<u8> = None;

        pub struct MacroHost;
        impl MacroHost {
            spec const TEST: bool = 1 < 2;
            emit_saved!();
        }

        pub struct MacroExprHost;
        impl MacroExprHost {
            spec const TEST: bool = yes!();
            emit_saved!();
        }

        pub struct TypeParenBare(pub [u8; { proof {} (7) }]);
        pub struct TypeIndexBare(pub [u8; { proof {} [7usize][0] }]);

        pub fn tail_paren_bare() -> usize { proof {} (7) }
        pub fn tail_index_bare() -> usize { proof {} [7usize][0] }
        pub fn tail_index_struct() -> usize { r#proof {} [1usize] }

        pub fn ending_assignment_check() -> usize {
            let mut n = 0;
            for _ in 0usize..2 invariant true, { n += 1; () }
            [n] = { [n + 10] };
            n
        }

        pub fn bare_unit_loop_check() -> (hit: bool)
            ensures !hit
        {
            let invariant = 1usize;
            for _ in 0usize..invariant { () }
            && for _ in 0usize..0 { return true; };
            false
        }

        pub fn bare_unit_annotated_loop_check() -> (hit: bool)
            ensures !hit
        {
            let invariant = 1usize;
            for _ in it: 0usize..invariant { () }
            && for _ in 0usize..0 { return true; };
            false
        }

        pub fn if_inner_assert_bare(b: bool) -> u8 {
            if ({ proof { assert(true); } b }) { proof {} };
            7
        }

        pub fn guard_call_assert(p: proof, b: bool) -> u8 {
            match id_p({ proof { assert(true); } p }) {
                proof {} if b => 1,
                _ => 0,
            }
        }

        pub fn guard_paren_assert(p: proof, b: bool) -> u8 {
            match ({ proof { assert(true); } p }) {
                proof {} if b => 1,
                _ => 0,
            }
        }

        pub fn guard_call_condition_assert(p: proof, b: bool) -> u8 {
            match if id_b({ proof { assert(true); } b }) { p } else { p } {
                proof {} if b => 1,
                _ => 0,
            }
        }

        pub fn explicit_unit_positions(b: bool) -> u8 {
            let () = if b { proof {} } else {};
            let () = if b {} else { proof {} };
            let _: () = if b { proof {} } else {};
            let () = match b {
                true => if b { proof {} } else {},
                false => {},
            };
            let () = ({ proof {} });
            let f = || -> (()) { proof {} };
            f();
            let () = { r#proof {} }.touch();
            let _ = ({ r#proof {} });
            7
        }
    }
}

#[test]
fn verus_s16_e2_parser_loops_and_proof_erasure() {
    use verus_s16_e2_regressions as m;

    assert_eq!(m::fwd_turbo::KEEP, 7);
    assert!(m::exec_union_bare(true));
    assert!(m::member_union(m::HasUnion { union: true }));
    assert_eq!(m::MacroHost::SAVED, 7);
    assert_eq!(m::MacroExprHost::SAVED, 7);
    assert_eq!(m::TypeParenBare([0; 7]).0.len(), 7);
    assert_eq!(m::TypeIndexBare([0; 7]).0.len(), 7);
    assert_eq!(m::tail_paren_bare(), 7);
    assert_eq!(m::tail_index_bare(), 7);
    assert_eq!(m::tail_index_struct(), 11);
    assert_eq!(m::ending_assignment_check(), 12);
    assert!(!m::bare_unit_loop_check());
    assert!(!m::bare_unit_annotated_loop_check());
    assert_eq!(m::if_inner_assert_bare(true), 7);
    assert_eq!(m::if_inner_assert_bare(false), 7);
    assert_eq!(m::guard_call_assert(m::proof {}, true), 1);
    assert_eq!(m::guard_call_assert(m::proof {}, false), 0);
    assert_eq!(m::guard_paren_assert(m::proof {}, true), 1);
    assert_eq!(m::guard_paren_assert(m::proof {}, false), 0);
    assert_eq!(m::guard_call_condition_assert(m::proof {}, true), 1);
    assert_eq!(m::guard_call_condition_assert(m::proof {}, false), 0);
    assert_eq!(m::explicit_unit_positions(true), 7);
    assert_eq!(m::explicit_unit_positions(false), 7);
}

#[allow(
    unused_must_use,
    unused_variables,
    clippy::match_single_binding,
    clippy::never_loop,
    clippy::no_effect,
    clippy::reversed_empty_ranges,
    clippy::single_match,
    clippy::unnecessary_operation
)]
mod loop_boundaries {
    fn ordinary(b: bool) -> bool {
        let invariant = 1usize;
        for i in 0usize..invariant {
            match i {
                _ => (),
            }
        }
        &&if b {
            return false;
        };
        true
    }

    verin::verus! {
        #[allow(unused)]
        fn bounded(b: bool) -> (hit: bool) ensures hit == !b {
            let invariant = 1usize;
            for i in 0usize..invariant { match i { _ => () } }
            && if b { return false; };
            true
        }

        fn empty() -> (hit: bool) ensures hit {
            let valid = true;
            for _ in 0usize..0 invariant valid {}
            && if true { return true; };
            false
        }

        fn shorthand() -> (hit: bool) ensures hit {
            let valid = true;
            let unit = ();
            for _ in 0usize..0 invariant valid { unit }
            && if true { return true; };
            false
        }

        struct Empty {}
        fn matched() -> (hit: bool) ensures hit {
            for i in 0usize..1 invariant i == 0, {
                match i { 0 => return true, _ => () }
            }
            && Empty {};
            false
        }
    }

    #[test]
    fn preserves_finite_ranges() {
        for b in [false, true] {
            assert_eq!(bounded(b), ordinary(b));
        }
    }

    #[test]
    fn preserves_zero_iteration_bodies() {
        assert!(empty());
        assert!(shorthand());
    }

    #[test]
    fn preserves_match_return_body() {
        assert!(matched());
    }
}

#[allow(non_camel_case_types, unused_parens, unused_braces)]
mod empty_proof_positions {
    struct proof {}

    impl core::ops::Index<usize> for proof {
        type Output = [usize; 2];
        fn index(&self, _: usize) -> &Self::Output {
            &[11, 13]
        }
    }

    fn pick<A, B>() -> usize {
        core::mem::size_of::<(A, B)>()
    }

    verin::verus! {
        #[allow(unused_parens, clippy::unused_unit)]
        fn grouped() -> () { ({ proof {} }) }

        #[allow(clippy::let_unit_value)]
        fn values() -> (usize, usize, usize, usize) {
            let a = { proof {} };
            let b = ({ proof {} });
            let c = (proof {});
            let _: ((), (), ()) = (a, b, c);
            let f = || -> () { ({ proof {} }) };
            f();
            let _: [u8; { proof {} [7usize].len() }] = [0];
            let _: [usize; 1] = { proof {} [7usize] };
            let len = { proof {} [7usize].len() };
            let first = { proof {} [7usize][0] };
            let generic = { proof {} [pick::<u8, u16>()].len() };
            (len, first, generic, (r#proof {})[7usize][0])
        }
    }

    #[test]
    fn empty_proof_positions() {
        grouped();
        assert_eq!(values(), ([7].len(), 7, [pick::<u8, u16>()].len(), proof {}[7][0]));
    }
}

#[test]
fn erases_ghost_statements_in_body() {
    assert_eq!([0, 7, 254].map(ghost_statements), [1, 8, 255]);
}

#[test]
fn erases_checked_spec_function() {
    assert_eq!([0, 1, 9].map(clamp_positive), [1, 1, 9]);
}

#[test]
fn erases_ghost_struct_impl() {
    assert_eq!([0, 254].map(step_counter), [1, 255]);
}

#[test]
fn keeps_exec_fields() {
    assert_eq!([0, 7].map(|level| raised(&Gauge { level }, &Rise(2))), [2, 9]);
}

#[test]
fn finds_body_after_conditional_view_in_clause() {
    assert_eq!([true, false].map(|first| selected_len(first, &[1], &[2, 3])), [1, 2]);
}

#[test]
fn finds_body_after_word_operator_in_clause() {
    assert_eq!([true, false].map(one_or_two), [1, 2]);
}

#[test]
fn strips_names_in_tuple_return() {
    assert_eq!([0, 7, 255].map(split_halves), [(0, 0), (3, 4), (127, 128)]);
}

#[test]
fn strips_closure_contract() {
    assert_eq!([0, 7, 253].map(add_one_twice), [2, 9, 255]);
}

#[test]
fn preserves_top_level_type_alias() {
    assert_eq!([larger_byte((1, 2)), larger_byte((2, 1))], [2, 2]);
}

#[test]
fn lowers_spec_fn_types_without_verus_feature() {
    verin::verus! {
        type Pred = spec_fn(u8) -> bool;
        type Nested = spec_fn(u8) -> spec_fn(u8) -> u8;
        type UnitSpec = spec_fn(u8);
        type NamedArgs = spec_fn(x: ::core::primitive::u8, y:&'static u8) -> bool;

        struct Holder {
            pred: Option<Pred>,
            nested: Option<Nested>,
            unit: Option<UnitSpec>,
            named: Option<NamedArgs>,
        }

        fn make_holder() -> Holder {
            let pred: Option<spec_fn(u8) -> bool> = None;
            Holder { pred, nested: None, unit: None, named: None }
        }
    }

    let h = make_holder();
    assert!(h.pred.is_none());
    assert!(h.nested.is_none());
    assert!(h.unit.is_none());
    assert!(h.named.is_none());
}

#[deny(unfulfilled_lint_expectations)]
mod expect_dead_code_plain {
    verin::verus! {
        #[expect(dead_code)]
        fn unused_free_fn() -> u64 {
            1
        }

        pub struct Host(pub u64);

        impl Host {
            #[expect(dead_code)]
            fn unused_method(&self) -> u64 {
                self.0
            }
        }
    }

    #[test]
    fn fulfills_expect_dead_code_on_free_fn_and_method() {
        let host = Host(7);
        assert_eq!(host.0, 7);
    }
}

#[allow(
    dead_code,
    clippy::type_complexity,
    clippy::unused_self,
    clippy::needless_pass_by_value,
    clippy::no_effect_underscore_binding
)]
mod spec_fn_positions_plain {
    use core::marker::PhantomData;

    pub struct GhostBox<T>(PhantomData<fn() -> T>);
    pub trait OutsideAssoc {
        type A;
    }
    pub struct AssocTarget;

    verin::verus! {
        // Primary exec positions with single-arg, multi-arg, zero-arg, and nested spec_fn.
        pub struct FieldS {
            pub single: GhostBox<spec_fn(u8) -> u8>,
            pub multi: GhostBox<spec_fn(u8, u16) -> bool>,
            pub zero: GhostBox<spec_fn() -> u8>,
            pub nested: GhostBox<Option<spec_fn(u8) -> u8>>,
        }
        pub struct TupleS(pub GhostBox<spec_fn(u8) -> u8>);
        pub enum TupleEnum {
            A(GhostBox<spec_fn(u8) -> u8>),
            B,
        }
        pub enum StructEnum {
            A { x: GhostBox<spec_fn(u8) -> u8> },
            B,
        }
        pub type Alias = GhostBox<spec_fn(u8) -> u8>;
        pub struct Wrap<X>(pub Option<X>);
        pub struct GenericField {
            pub w: Wrap<GhostBox<spec_fn(u8) -> u8>>,
        }
        impl Wrap<GhostBox<spec_fn(u8) -> u8>> {
            pub fn tag(&self) -> u64 {
                1
            }
        }
        fn take_param(_x: GhostBox<spec_fn(u8) -> u8>) -> u64 {
            1
        }
        fn id_ret(x: GhostBox<spec_fn(u8) -> u8>) -> GhostBox<spec_fn(u8) -> u8> {
            x
        }
        fn local_let(y: GhostBox<spec_fn(u8) -> u8>) -> u64 {
            let _x: GhostBox<spec_fn(u8) -> u8> = y;
            1
        }
        fn local_let_opt() -> u64 {
            let _x: Option<GhostBox<spec_fn(u8) -> u8>> = None;
            1
        }
        fn turbofish_none() -> u64 {
            let _x = None::<GhostBox<spec_fn(u8) -> u8>>;
            1
        }
        fn closure_param() -> u64 {
            let _c = |_x: GhostBox<spec_fn(u8) -> u8>| 1u64;
            1
        }

        // Extended exec positions.
        impl OutsideAssoc for AssocTarget {
            type A = GhostBox<(spec_fn(u8) -> u8, u8)>;
        }
        fn take_ref(_x: &GhostBox<[spec_fn(u8) -> u8; 2]>) -> u64 {
            1
        }
        fn take_mutref(_x: &mut GhostBox<[spec_fn(u8) -> u8; 2]>) -> u64 {
            1
        }
        fn take_tuple(_x: (GhostBox<spec_fn(u8) -> u8>, u8)) -> u64 {
            1
        }
        fn opt_ret() -> Option<GhostBox<spec_fn(u8) -> u8>> {
            None
        }
        fn where_bound<X>(_x: X) -> u64
        where
            Option<GhostBox<spec_fn(u8) -> u8>>: Sized,
        {
            1
        }
        fn impl_fn(_c: impl Fn(GhostBox<spec_fn(u8) -> u8>) -> u64) -> u64 {
            1
        }
        fn dyn_fn(_c: &dyn Fn(GhostBox<spec_fn(u8) -> u8>) -> u64) -> u64 {
            1
        }
        fn fnptr_arg(_c: fn(GhostBox<spec_fn(u8) -> u8>) -> u64) -> u64 {
            1
        }
        pub struct GenericDefault<X = GhostBox<spec_fn(u8) -> u8>>(pub Option<X>);
        pub enum GenericEnum<X> {
            A(X),
            B,
        }
        fn take_generic_enum(_e: GenericEnum<GhostBox<spec_fn(u8) -> u8>>) -> u64 {
            1
        }
        pub const CONST_OPT: Option<GhostBox<spec_fn(u8) -> u8>> = None;

        // Spec/proof positions erased cleanly in plain Rust.
        pub open spec fn s_param(_x: spec_fn(int) -> int) -> bool {
            true
        }
        pub uninterp spec fn s_ret() -> spec_fn(int) -> spec_fn(int) -> int;
        proof fn p_param(_x: (int, spec_fn(nat) -> bool)) {}
        proof fn p_tracked(tracked x: Option<spec_fn(int) -> int>) -> (tracked r: Option<spec_fn(int) -> int>) {
            x
        }
        pub ghost struct GhostS {
            pub x: spec_fn(int) -> int,
        }
        pub ghost enum GhostE {
            A(spec_fn(int) -> int),
            B,
        }
        pub open spec fn s_let() -> bool {
            let _x: spec_fn(int) -> spec_fn(int) -> int = s_ret();
            true
        }
        pub open spec fn s_closure() -> bool {
            let _c = |_x: spec_fn(int) -> int| true;
            true
        }
        pub open spec fn s_gen_id<X>(_x: X) -> bool {
            true
        }
        pub open spec fn s_gen() -> bool {
            s_gen_id::<spec_fn(int) -> spec_fn(int) -> int>(s_ret())
        }
        fn f_ghost_and_proof_let() -> u64 {
            let ghost _x: spec_fn(int) -> spec_fn(int) -> int = s_ret();
            proof {
                let _y: spec_fn(int) -> spec_fn(int) -> int = s_ret();
            }
            1
        }
    }

    #[test]
    fn lowers_all_spec_fn_positions_without_verus_feature() {
        let gf = GenericField { w: Wrap(None) };
        let _ = GenericDefault::<Alias>(None);
        assert_eq!(gf.w.tag(), 1);
        assert_eq!(local_let_opt(), 1);
        assert_eq!(turbofish_none(), 1);
        assert_eq!(closure_param(), 1);
        assert!(opt_ret().is_none());
        assert_eq!(where_bound(0u8), 1);
        assert_eq!(take_generic_enum(GenericEnum::B), 1);
        assert!(CONST_OPT.is_none());
        assert_eq!(f_ghost_and_proof_let(), 1);
    }
}
