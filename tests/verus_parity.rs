//! Plain-Cargo parity test table comparing `verin::verus!` against Verus's own
//! `verin::__private::verus!` macro on identical inputs.

#![cfg(feature = "verus")]
#![forbid(unsafe_code)]
#![allow(
    dead_code,
    missing_docs,
    unused_macros,
    unused_variables,
    clippy::cast_sign_loss,
    clippy::items_after_statements,
    clippy::let_unit_value,
    clippy::match_bool,
    clippy::needless_pass_by_value,
    clippy::no_effect_underscore_binding,
    clippy::nonminimal_bool,
    clippy::single_match,
    clippy::trivially_copy_pass_by_ref
)]

macro_rules! parity_case {
    ($name:ident, $expected:expr, { $($body:tt)* }) => {
        mod $name {
            pub mod verin_side {
                #[allow(unused_imports)]
                use ::verin::__private::vstd::prelude::*;
                ::verin::verus! { $($body)* }
            }
            #[allow(clippy::panic, clippy::unreachable)]
            pub mod native_side {
                #[allow(unused_imports)]
                use ::verin::__private::vstd::prelude::*;
                ::verin::__private::verus! { $($body)* }
            }
            #[test]
            fn matches_native_verus() {
                let actual = verin_side::run();
                let native = native_side::run();
                assert_eq!(actual, native);
                assert_eq!(actual, $expected);
            }
        }
    };
}

macro_rules! parity_macro_case {
    ($name:ident, $expected:expr, $invoke:ident) => {
        mod $name {
            pub mod verin_side {
                #[allow(unused_imports)]
                use ::verin::__private::vstd::prelude::*;
                $invoke!(::verin::verus);
            }
            #[allow(clippy::panic, clippy::unreachable)]
            pub mod native_side {
                #[allow(unused_imports)]
                use ::verin::__private::vstd::prelude::*;
                $invoke!(::verin::__private::verus);
            }
            #[test]
            fn matches_native_verus() {
                let actual = verin_side::run();
                let native = native_side::run();
                assert_eq!(actual, native);
                assert_eq!(actual, $expected);
            }
        }
    };
}

macro_rules! invoke_scale_paren_ctl {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($n:expr) => {
                $verus_mac! {
                    pub fn dbl() -> (r: u8) ensures r == 6 { ($n) * 2 }
                    pub fn run() -> (r: u8) ensures r == 7 {
                        let r = dbl();
                        assert(r == 6);
                        if r == 6 { 7 } else { 9 }
                    }
                }
            };
        }
        inner!(1 + 2);
    };
}
parity_macro_case!(raw_scale_paren_ctl, 7u8, invoke_scale_paren_ctl);

macro_rules! invoke_scale_ident_ctl {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($n:expr) => {
                $verus_mac! {
                    pub fn dbl() -> (r: u8) ensures r == 6 { $n * 2 }
                    pub fn run() -> (r: u8) ensures r == 7 {
                        let r = dbl();
                        assert(r == 6);
                        if r == 6 { 7 } else { 9 }
                    }
                }
            };
        }
        inner!(3);
    };
}
parity_macro_case!(raw_scale_ident_ctl, 7u8, invoke_scale_ident_ctl);

macro_rules! invoke_neg_range_literal_pattern {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($lo:expr) => {
                $verus_mac! {
                    pub fn run() -> (r: u8) ensures r == 7 {
                        match 0i8 {
                            $lo..=5 => 7,
                            _ => 9,
                        }
                    }
                }
            };
        }
        inner!(-1);
    };
}
parity_macro_case!(neg_range_literal_pattern, 7u8, invoke_neg_range_literal_pattern);

#[test]
fn neg_literal_method_and_cast_preserve_grouping() {
    macro_rules! inner {
        ($n:expr) => {
            ::verin::verus! {
                pub fn run() -> (r: u8) ensures r == 7 {
                    let abs_ok = $n.abs() == 1i8;
                    let cast_ok = $n as u8 == 255u8;
                    if abs_ok && cast_ok { 7 } else { 9 }
                }
            }
        };
    }
    inner!(-1i8);
    assert_eq!(run(), 7u8);
}

macro_rules! invoke_drop_call_block {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($b:block) => {
                $verus_mac! {
                    pub fn set(a: &mut u8) ensures *final(a) == 7 { *a = 7; }
                    pub fn run() -> (r: u8) ensures r == 7 {
                        let mut a = 1u8;
                        let x = 7u8;
                        assert(x * 1 == x) by (nonlinear_arith) requires x == 7 $b
                        set(&mut a);
                        a
                    }
                }
            };
        }
        inner!({});
    };
}
parity_macro_case!(raw_drop_call_block, 7u8, invoke_drop_call_block);

macro_rules! invoke_by_block_fragment {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($b:block) => {
                $verus_mac! {
                    pub fn run() -> (r: u8) ensures r == 7 {
                        assert(true) by $b
                        assert forall|k: int| k == k by $b
                        if true $b
                        assert(true);
                        7
                    }
                }
            };
        }
        inner!({});
    };
}
parity_macro_case!(raw_by_block_fragment, 7u8, invoke_by_block_fragment);

macro_rules! invoke_drop_call_tt_ctl {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($b:tt) => {
                $verus_mac! {
                    pub fn set(a: &mut u8) ensures *final(a) == 7 { *a = 7; }
                    pub fn run() -> (r: u8) ensures r == 7 {
                        let mut a = 1u8;
                        let x = 7u8;
                        assert(x * 1 == x) by (nonlinear_arith) requires x == 7 $b
                        set(&mut a);
                        a
                    }
                }
            };
        }
        inner!({});
    };
}
parity_macro_case!(raw_drop_call_tt_ctl, 7u8, invoke_drop_call_tt_ctl);

macro_rules! invoke_by_block_tt_ctl {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($b:tt) => {
                $verus_mac! {
                    pub fn run() -> (r: u8) ensures r == 7 {
                        assert(true) by $b
                        7
                    }
                }
            };
        }
        inner!({});
    };
}
parity_macro_case!(raw_by_block_tt_ctl, 7u8, invoke_by_block_tt_ctl);

macro_rules! invoke_stmt_fragment {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($s:stmt) => {
                $verus_mac! {
                    pub fn run() -> (r: u8) ensures r == 7 {
                        $s;
                        7
                    }
                }
            };
        }
        inner!(let x = 3u8);
    };
}
parity_macro_case!(raw_stmt_fragment, 7u8, invoke_stmt_fragment);

#[test]
fn if_stmt_fragment_plain() {
    macro_rules! wrap_if {
        ($s:stmt) => {
            verin::verus! {
                pub fn run() -> u8 {
                    $s
                    7
                }
            }
        };
    }
    wrap_if!(if false {
        return 0;
    });
    assert_eq!(run(), 7);
}

macro_rules! invoke_stmt_tt_ctl {
    ($verus_mac:path) => {
        macro_rules! inner {
            ($k:ident $v:ident = $val:expr) => {
                $verus_mac! {
                    pub fn run() -> (r: u8) ensures r == 7 {
                        $k $v = $val;
                        7
                    }
                }
            };
        }
        inner!(let x = 3u8);
    };
}
parity_macro_case!(raw_stmt_tt_ctl, 7u8, invoke_stmt_tt_ctl);

macro_rules! invoke_assert_match_arm {
    ($verus_mac:path) => {
        #[allow(clippy::panic)]
        fn assert(_: bool) {
            panic!("ran local assert");
        }
        $verus_mac! {
            pub fn direct(x: bool) -> (r: u8)
                requires x
                ensures r == 7
            {
                match x {
                    true => assert(x),
                    false => assume(true),
                }
                match x {
                    true => assert(x) by {}
                    false => (),
                }
                match x {
                    false => (),
                    true => assert(x)
                }
                7
            }
            pub fn run() -> u8 {
                direct(true)
            }
        }
    };
}
parity_macro_case!(assert_in_expr_position, 7u8, invoke_assert_match_arm);

parity_case!(proof_block_in_expr_positions, 7u8, {
    proof fn lemma() {}
    pub fn run() -> (r: u8) ensures r == 7 {
        match true {
            true => proof { lemma(); },
            false => (),
        }
        match true {
            true => proof { lemma(); }
            false => (),
        }
        let g = || proof { lemma(); };
        g();
        let _y = proof { lemma(); };
        7
    }
});

parity_case!(proof_arm_assert_ctl, 7u8, {
    pub fn run() -> (r: u8) ensures r == 7 {
        match true {
            true => proof { assert(true); },
            false => (),
        }
        7
    }
});

parity_case!(proof_arm_braced_ctl, 7u8, {
    proof fn lemma() {}
    pub fn run() -> (r: u8) ensures r == 7 {
        match true {
            true => { proof { lemma(); } }
            false => (),
        }
        7
    }
});

parity_case!(inline_reveal_and_hide_directives, 7u8, {
    #[verifier::opaque]
    spec fn fact() -> bool { true }
    spec fn s(n: nat) -> nat decreases n { if n == 0 { 0 } else { s((n - 1) as nat) } }
    pub fn run() -> (r: u8) ensures r == 7 {
        reveal(fact);
        assert(fact());
        reveal_with_fuel(s, 3);
        hide(s);
        match true {
            true => reveal(fact),
            false => hide(s),
        }
        7
    }
});

parity_case!(broadcast_use_module_and_body, 7u8, {
    broadcast use ::verin::__private::vstd::laws_eq::group_laws_eq;
    broadcast use {
        ::verin::__private::vstd::seq_lib::group_seq_properties,
        ::verin::__private::vstd::laws_eq::group_laws_eq,
    };
    pub fn run() -> (r: u8) ensures r == 7 {
        broadcast use ::verin::__private::vstd::seq_lib::group_seq_properties;
        broadcast use { ::verin::__private::vstd::laws_eq::group_laws_eq };
        7
    }
});

parity_case!(bcast_in_proof_ctl, 7u8, {
    pub fn run() -> (r: u8) ensures r == 7 {
        proof {
            broadcast use ::verin::__private::vstd::seq_lib::group_seq_properties;
        }
        7
    }
});

parity_case!(wrapper_param_ctl, 7u8, {
    pub fn sink(_g: Ghost<u8>, _t: Tracked<()>) -> (r: u8) ensures r == 7 { 7 }
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

parity_case!(tracked_let_ctl, 7u8, {
    pub fn g(t: Tracked<()>) -> (r: u8) ensures r == 7 {
        let _u = t;
        7
    }
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

parity_case!(nested_plain_fn_ctl, 7u8, {
    pub fn run() -> (r: u8) ensures r == 7 {
        fn h() -> u8 { 7 }
        h()
    }
});

parity_case!(matches_bigand_ctl, 7u8, {
    pub fn run() -> (r: u8) ensures r == 7 {
        let a = true;
        let o = Some(7u8);
        let b = { a && true };
        if b && core::matches!(o, Some(_v)) { 7 } else { 9 }
    }
});

parity_case!(tracked_unnamed_return, 7u8, {
    pub proof fn identity(tracked x: u8) -> tracked u8 { x }
    pub proof fn opt(tracked x: Option<u8>) -> tracked Option<u8> { x }
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

parity_case!(tracked_named_return_ctl, 7u8, {
    pub proof fn identity(tracked x: u8) -> (tracked r: u8) ensures r == x { x }
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

parity_case!(prover_on_proof_fn_signature, 7u8, {
    pub proof fn mul(x: int, y: int) by (nonlinear_arith)
        requires x >= 0, y >= 0
        ensures x * y >= 0
    {}
    pub proof fn bv(x: u8) by (bit_vector)
        ensures x & 0 == 0
    {}
    pub broadcast proof fn bmul(x: int) by (nonlinear_arith)
        ensures #[trigger] (x * 0) == 0
    {}
    pub struct S;
    impl S {
        pub proof fn method_bv(x: u8) by (bit_vector) {}
    }
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

parity_case!(prover_in_body_ctl, 7u8, {
    pub proof fn mul(x: int, y: int)
        requires x >= 0, y >= 0
        ensures x * y >= 0
    {
        assert(x * y >= 0) by (nonlinear_arith) requires x >= 0, y >= 0;
    }
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

parity_case!(xor_after_match_in_clause, 7u8, {
    pub fn xor_exec(x: bool) -> (r: u8)
        ensures
            match x { true => false, false => false } ^ true,
            r == 7,
    { 7 }
    pub proof fn xor_ghost(x: bool)
        ensures match x { true => false, false => false } ^ true
    {}
    pub fn run() -> u8 {
        xor_exec(true)
    }
});

parity_case!(when_and_via_after_block_in_decreases, 7u8, {
    pub open spec fn down(n: int) -> int
        decreases if n > 0 { n } else { 0 } when n >= 0 via down_dec
    {
        if n <= 0 { 0 } else { down(n - 1) }
    }
    #[via_fn]
    proof fn down_dec(n: int) {}
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

parity_case!(when_paren_ctl, 7u8, {
    pub open spec fn down(n: int) -> int
        decreases (if n > 0 { n } else { 0 }) when n >= 0
    {
        if n <= 0 { 0 } else { down(n - 1) }
    }
    pub fn run() -> (r: u8) ensures r == 7 { 7 }
});

macro_rules! invoke_associated_ensures_macro {
    ($verus_mac:path) => {
        macro_rules! ensures {
            (9) => {
                pub const LAST: u8 = 9;
            };
        }
        $verus_mac! {
            pub struct S;
            impl S {
                pub fn contracted() -> (r: u8)
                    ensures r == 7
                    no_unwind
                { 7 }
                ensures! { 9 }
                pub fn neg_block(x: bool) -> (r: u8)
                    requires if x { true } else { false }
                    ensures !{ false }
                { 7 }
            }
            pub fn run() -> (u8, u8, u8) {
                (S::contracted(), S::LAST, S::neg_block(true))
            }
        }
    };
}
parity_macro_case!(
    associated_ensures_macro_after_no_unwind,
    (7u8, 9u8, 7u8),
    invoke_associated_ensures_macro
);

macro_rules! invoke_body_block_fragment {
    ($verus_mac:path) => {
        macro_rules! wrap_body {
            ($b:block) => {
                $verus_mac! {
                    pub fn run() -> u8
                        requires if true { true } else { false }
                    $b
                }
            };
        }
        wrap_body!({ 7 });
    };
}
parity_macro_case!(body_block_fragment, 7u8, invoke_body_block_fragment);

parity_case!(clauses_and_broadcast_group_ctl, 7u8, {
    pub open spec fn p(_x: int) -> bool { true }
    pub broadcast proof fn lem(x: int) ensures #[trigger] p(x) {}
    pub broadcast group g { lem, }
    pub fn a(x: u8) -> (r: u8)
        ensures r == x
        opens_invariants none
        no_unwind when x > 0
    { x }
    pub fn b(x: u8) -> (r: u8)
        returns x
        opens_invariants any
        no_unwind
    { x }
    pub fn run() -> (r: u8) ensures r == 7 {
        a(b(7))
    }
});

parity_case!(loops_closures_and_ghost_lets_ctl, 7u8, {
    pub fn run() -> (r: u8) ensures r == 7 {
        let mut acc: u8 = 0;
        let ghost init = acc;
        let tracked _tok = ();
        while acc < 7
            invariant acc <= 7, acc >= init
            decreases 7 - acc
        {
            acc += 1;
        }
        let f = |x: u8| -> (y: u8)
            requires x == 7
            ensures y == 7
        { x };
        assert(acc == 7);
        assume(true);
        assert forall|k: int| k >= 0 implies k >= 0 by {}
        f(acc)
    }
});

#[allow(clippy::enum_glob_use)]
mod plain_rust_names_in_verus {
    fn hide(a: &mut u8) {
        *a = 7;
    }
    fn reveal(a: &mut u8) {
        *a = 7;
    }
    fn reveal_with_fuel(a: &mut u8, n: u8) {
        *a = n;
    }
    fn matches(x: u8) -> u8 {
        x
    }
    fn open(x: u8) -> u8 {
        x
    }
    fn broadcast(x: u8) -> u8 {
        x
    }

    ::verin::verus! {
        pub fn by_hide() -> u8 {
            let mut a = 1u8;
            hide(&mut a);
            a
        }
        pub fn by_reveal() -> u8 {
            let mut a = 1u8;
            reveal(&mut a);
            a
        }
        pub fn by_fuel() -> u8 {
            let mut a = 1u8;
            reveal_with_fuel(&mut a, 7);
            a
        }
        pub fn by_arm() -> u8 {
            let mut a = 1u8;
            match a {
                1 => reveal(&mut a),
                _ => (),
            }
            a
        }
        pub fn other_names(proof: u8) -> u8 {
            let a = matches(proof);
            let b = open(a);
            broadcast(b)
        }
    }

    #[test]
    fn ordinary_rust_names_keep_plain_behavior() {
        assert_eq!(by_hide(), 7);
        assert_eq!(by_reveal(), 7);
        assert_eq!(by_fuel(), 7);
        assert_eq!(by_arm(), 7);
        assert_eq!(other_names(7), 7);
    }
}
