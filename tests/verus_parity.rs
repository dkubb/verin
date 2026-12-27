//! Plain-Cargo parity test table comparing `verin::verus!` against Verus's own
//! `verin::__private::verus!` macro on identical inputs.

#![cfg(feature = "verus")]
#![forbid(unsafe_code)]
#![allow(
    dead_code,
    missing_docs,
    redundant_semicolons,
    unused_assignments,
    unused_braces,
    unused_macros,
    unused_must_use,
    unused_parens,
    unused_variables,
    clippy::cast_sign_loss,
    clippy::items_after_statements,
    clippy::let_unit_value,
    clippy::match_bool,
    clippy::needless_pass_by_value,
    clippy::needless_return,
    clippy::never_loop,
    clippy::no_effect,
    clippy::no_effect_underscore_binding,
    clippy::nonminimal_bool,
    clippy::single_match,
    clippy::trivially_copy_pass_by_ref,
    clippy::unnecessary_operation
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

parity_case!(ghost_and_tracked_wrapper_patterns, 7u8, {
    pub fn sink(Ghost(_g): Ghost<u8>, Tracked(_t): Tracked<()>) -> (r: u8) ensures r == 7 { 7 }
    pub fn unwrap_let(g: Ghost<u8>, t: Tracked<()>) -> (r: u8) ensures r == 7 {
        let Ghost(_gv) = g;
        let Tracked(_tv) = t;
        7
    }
    pub fn run() -> (r: u8) ensures r == 7 {
        let _x = sink(Ghost::assume_new(), Tracked::assume_new());
        unwrap_let(Ghost::assume_new(), Tracked::assume_new())
    }
});

mod ghost_and_tracked_wrapper_calls {
    #[allow(unused_imports)]
    use ::verin::__private::vstd::prelude::*;

    ::verin::verus! {
        pub fn sink(Ghost(_g): Ghost<u8>, Tracked(_t): Tracked<()>) -> (r: u8) ensures r == 7 { 7 }
        pub fn unwrap_let(g: Ghost<(u8, u8)>, t: Tracked<()>) -> (r: u8) ensures r == 7 {
            let Ghost((_ga, _gb)) = g;
            let Tracked(ref _tv) = t;
            7
        }
        pub fn run() -> (r: u8) ensures r == 7 {
            let a = 1u8;
            let _x = sink(Ghost(a), Tracked(()));
            let _y = sink(Ghost(1u8), Tracked(()));
            let _z = sink(Ghost::<u8>(a), Tracked(()));
            unwrap_let(Ghost((a, 2u8)), Tracked(()))
        }
    }

    #[test]
    fn erases_ghost_and_tracked_calls() {
        assert_eq!(run(), 7u8);
    }
}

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

parity_case!(clause_scanner_loops_closures_and_match_arms, 7u8, {
    pub fn cl_loop_and_ghost_spec_exprs() -> (r: u8) ensures r == 7 {
        #[allow(non_snake_case)]
        fn FnSpec(v: u8) -> u8 {
            v
        }
        enum FnEnum {
            FnSpec(u8),
        }
        struct SpecCaller(u8);
        impl SpecCaller {
            fn spec_fn(&self, v: u8) -> u8 {
                self.0 + v
            }
        }
        fn spec_fn(v: u8) -> u8 {
            v
        }
        enum Flag {
            A {},
            B {},
        }
        struct Pair {
            a: u8,
        }
        mod m {
            #[allow(non_camel_case_types)]
            pub struct proof {
                pub a: u8,
            }
        }
        let ghost _p = m::proof { a: 1 };
        let ghost _sf = |k: spec_fn(int) -> bool| k(0);
        let ghost _fs = FnSpec(1);
        let ghost _efs = FnEnum::FnSpec(1);
        let ghost _lbl = 'a: { break 'a true };
        let tracked _pf = proof_fn |v: u8| requires v > 0, { v };
        let tracked _pf1 = proof_fn || return { () };
        let tracked _pf2 = proof_fn || return Flag::A {};
        let tracked _pf3 = proof_fn || return proof { () };
        let ensures = 7u8;
        let tracked _pf4 = proof_fn || return ensures;
        let ghost _raw_s = &raw const Flag::A {};
        let ghost _rng_s = Flag::A {}..Flag::B {};
        let ghost _rng_inc = Flag::A {}..=Flag::B {};
        let ghost _rng_blk = 0u8..{ 5u8 };
        let requires = 7u8;
        let g = |v: u8| -> (r: u8)
            ensures requires == v
        { v };
        assert(true) by (nonlinear_arith)
            requires (proof_fn || return Pair { a: 1 }) == proof_fn || return Pair { a: 1 }
        { return; }
        let mut loop_i = 0u8;
        while loop_i < 1
            invariant (|k: spec_fn(int) -> bool| k(0)) == |k: spec_fn(int) -> bool| k(0)
                && spec_fn(loop_i) == loop_i
                && SpecCaller(0).spec_fn(loop_i) == loop_i,
            decreases 1 - loop_i
        {
            loop_i += 1;
        }
        if loop_i == 1 { g(7) } else { 0 }
    }
    pub fn cl_curried_and_labeled_closures() -> (r: u8) ensures r == 7 {
        enum Flag {
            A {},
            B {},
        }
        let curried = |_a: u8||b: u8| requires b > 0 { b };
        let brk_cl = 'a: loop {
            break 'a |x: u8| -> (r: u8) ensures r == x { x };
        };
        let brk_curried = 'a: loop {
            break 'a |_a: u8||b: u8| -> (r: u8) ensures r == b { b };
        };
        fn call_cl<F: Fn(u8) -> u8>(f: F) -> u8 {
            f(7)
        }
        let mut_cl = &mut |x: u8| -> (r: u8) requires x > 0 { x };
        let attr_val = call_cl(#[allow(unused_variables)] |x: u8| -> (r: u8) requires x > 0 { x });
        #[allow(clippy::redundant_closure_call)]
        let gt_ok = 10u8 > |y: u8| -> (out: u8) ensures out == y { y }(7);
        #[allow(clippy::redundant_closure_call)]
        let shr_val = 28u8 >> |y: u8| -> (out: u8) ensures out == y { y }(2);
        #[allow(non_camel_case_types)]
        struct ensures {
            v: bool,
        }
        impl core::ops::BitOr<ensures> for bool {
            type Output = bool;
            fn bitor(self, rhs: ensures) -> bool {
                self | rhs.v
            }
        }
        let spaced_zero = | | false || false | ensures { v: true };
        let spaced_curried = | | |_a: u8||b: u8| requires b > 0 { b };
        let match_cl = match |x: u8| -> (r: u8) { x } {
            g if g(0) == 0 => g(7),
            _ => 0,
        };
        let ghost _g_curried = |a: u8||b: Seq<u8>| b@;
        let mut wi = 0u8;
        while wi < 1
            invariant (|mut y: u8| y += 1) == |mut y: u8| y += 1,
                (|a: u8||b: u8| requires b > 0 { a + b })
                    == |a: u8||b: u8| requires b > 0 { a + b },
        {
            wi += 1;
        }
        let requires = true;
        let mut flag_loop = Flag::B {};
        let slot_loop = &mut flag_loop;
        let mut c = true;
        while c
            invariant 2u8 matches 1.. || requires
        {
            c = false;
        }
        *slot_loop = Flag::A {};
        let ghost _g_rp = 2u8 matches 1.. || requires;
        let cl_rp = |v: u8| -> (r: u8) requires v matches 1.. || requires { v };
        if wi == 1
            && curried(3)(7) == 7
            && brk_cl(7) == 7
            && brk_curried(3)(7) == 7
            && mut_cl(7) == 7
            && attr_val == 7
            && gt_ok
            && shr_val == 7
            && spaced_zero()
            && spaced_curried()(1)(7) == 7
            && cl_rp(7) == 7
            && matches!(flag_loop, Flag::A {})
        {
            match_cl
        } else {
            0
        }
    }
    pub fn cl_angle_and_or_bar_closures() -> (r: u8) ensures r == 7 {
        type Id<T> = T;
        fn cast_silent(c: bool, requires: bool, y: &mut u8) {
            if c as Id<bool> || requires { return; }
            { *y = 7; }
        }
        let mut s_early = 1u8;
        cast_silent(true, false, &mut s_early);
        let mut s_fall = 1u8;
        cast_silent(false, false, &mut s_fall);
        let requires_false = false;
        let requires = requires_false;
        let cast_else: u8 = if true as Id<bool> || requires { 7 } else { 0 };
        let gen_param = |v: Option<u8>| if v.is_some() | requires { 7u8 } else { 0u8 };
        let or_or = |a: bool, b: bool, c: bool, requires: bool| -> u8 {
            if a || b || c | requires { 1 } else { 7 }
        };
        let glued_side = {
            fn requires(v: bool) -> bool {
                v
            }
            let flag = false;
            let mut side = 1u8;
            let _glued = (|_a: bool|| | flag || false | requires(true), {
                side = 7;
                true
            });
            side
        };
        let curried3 = |_a: u8||_b: u8||c: u8| -> (r: u8) ensures r == c { c };
        if s_early == 1
            && s_fall == 7
            && cast_else == 7
            && gen_param(Some(7)) == 7
            && or_or(false, false, false, false) == 7
            && glued_side == 7
            && curried3(1)(2)(7) == 7
        {
            7
        } else {
            0
        }
    }
    pub fn cl_non_opening_bars_and_type_angles() -> (r: u8) ensures r == 7 {
        let a = false;
        let requires = true;
        let spaced = | | if a | requires { 7u8 } else { 1u8 };
        let trailing = |v: u8,| if a | requires { v } else { 1u8 };
        let lead_arm = match 0u8 { | 0 => if a | requires { 7u8 } else { 1u8 }, _ => 0u8 };
        let cross_stmt = {
            let g = | | 7u8;
            if a | requires { g() } else { 1u8 }
        };
        let cross_arm = match 1u8 { | 0 => 0u8, _ => if a | requires { 7u8 } else { 1u8 } };
        let nested_spaced = | | |x: u8| requires true { x };
        let nested_trailing = |_a: u8,| |x: u8| requires true { x };
        let lead_arm_cl = {
            struct Wrap;
            impl<F: FnOnce() -> u8> core::ops::BitOr<F> for Wrap {
                type Output = u8;
                fn bitor(self, f: F) -> u8 {
                    f()
                }
            }
            match 0u8 {
                | 0 => Wrap | || requires true { 7u8 },
                _ => 0u8,
            }
        };
        let silent_ok = {
            #[allow(non_camel_case_types)]
            struct requires {
                v: bool,
            }
            impl core::ops::BitOr<requires> for bool {
                type Output = bool;
                fn bitor(self, r: requires) -> bool {
                    self || !r.v
                }
            }
            let v = true;
            let g1 = | | a | requires { v };
            let g2 = |_x: u8,| a | requires { v };
            let g3 = match 0u8 { | 0 => a | requires { v }, _ => true };
            let g4 = {
                let _g = | | 7u8;
                a | requires { v }
            };
            let _never = |_: fn() -> !| a | requires { v };
            let _never_nested = |_: fn() -> !| |x: u8| requires true { x };
            let _hrtb_param = |_: for<'a> fn(&'a u8)| a | requires { v };
            let x = 7u8;
            if let 9.. | 0 = x {}
            let g5 = a || false | requires { v };
            !g1() && !g2(1) && !g3 && !g4 && !g5
        };
        if spaced() == 7
            && trailing(7) == 7
            && lead_arm == 7
            && cross_stmt == 7
            && cross_arm == 7
            && nested_spaced()(7) == 7
            && nested_trailing(1)(7) == 7
            && lead_arm_cl == 7
            && silent_ok
        {
            7
        } else {
            0
        }
    }
    #[allow(clippy::redundant_closure_call, clippy::precedence)]
    pub fn cl_range_patterns_and_closure_postfixes() -> (r: u8) ensures r == 7 {
        let x = 7u8;
        if let 2.. | 0 = x {}
        let named_cl = |v: u8| -> (r: u8) ensures r == v { v };
        if let 2..=3 | 0 = x {}
        let req_cl = |v: u8| requires v == 7 { v };
        let mut n = 0u8;
        while let 5.. | 0 = x {
            n = 1;
            break;
        }
        let while_cl = |v: u8| requires v == 7 { v };
        let call_direct = |v: u8| requires v == 7 { v }(7);
        let cast_fn = |v: u8| requires v == 7 { v } as fn(u8) -> u8;
        let cell = core::cell::Cell::new(0u8);
        || requires true {
            cell.set(7);
            || ()
        }();
        let ref_call = |r: &u8| requires true { *r }(&7u8);
        let impl_and_qpath_ok = {
            trait Apply {
                fn apply(self) -> u8;
            }
            impl<F: FnOnce(u8) -> u8> Apply for F {
                fn apply(self) -> u8 {
                    self(7)
                }
            }
            trait ApplyArr {
                fn apply_arr(self) -> [u8; 1];
            }
            impl<F: FnOnce(u8) -> [u8; 1]> ApplyArr for F {
                fn apply_arr(self) -> [u8; 1] {
                    self(7)
                }
            }
            trait BoundConst {
                const A: u8;
            }
            struct Marker;
            impl BoundConst for Marker {
                const A: u8 = 2;
            }
            let after_impl = {
                trait Empty {}
                impl Empty for Marker {}
                |z: u8| requires z > 0 { z }
            };
            fn after_inner_attr_impl() -> impl Fn(u8) -> u8 {
                #![allow(unused)]
                trait EmptyAttr {}
                struct LocalMarker {}
                impl EmptyAttr for LocalMarker {}
                move |z: u8| requires z > 0 { z }
            }
            fn after_inner_attr_if(flag: bool) -> impl Fn(u8) -> u8 {
                #![allow(unused)]
                if flag {
                    let _ = flag;
                }
                |z: u8| requires z > 0 { z }
            }
            let 0u8.. = |z: u8| requires z > 0 { z }.apply();
            let mut qpath_matched = false;
            if let <Marker as BoundConst>::A.. | 0u8 = |z: u8| requires z > 0 { z }.apply() {
                qpath_matched = true;
            }
            let mut looped = 0u8;
            for <Marker as BoundConst>::A.. | 0u8 | 1u8 in
                |z: u8| requires z > 0 { [z] }.apply_arr()
            {
                looped = 7;
            }
            after_impl(7) == 7
                && after_inner_attr_impl()(7) == 7
                && after_inner_attr_if(true)(7) == 7
                && qpath_matched
                && looped == 7
        };
        if named_cl(7) == 7
            && req_cl(7) == 7
            && n == 1
            && while_cl(7) == 7
            && call_direct == 7
            && cast_fn(7) == 7
            && cell.get() == 7
            && ref_call == 7
            && impl_and_qpath_ok
        {
            7
        } else {
            0
        }
    }
    #[allow(clippy::redundant_closure_call, clippy::match_bool)]
    pub fn cl_leading_bar_patterns_and_match_arms() -> (r: u8) ensures r == 7 {
        #[allow(non_camel_case_types)]
        enum Ev {
            A { x: u8 },
            B,
            ensures { x: u8 },
            requires { x: u8 },
        }
        struct Boxed {
            f: Ev,
        }
        use Ev::{A, B, ensures, requires};
        let m1 = match (ensures { x: 7 }) {
            | A { x } | ensures { x } => x,
            B | requires { x: _ } => 0,
        };
        let m2 = match (requires { x: 7 }) {
            B => 1,
            | A { x } | requires { x } if x > 0 => x,
            _ => 0,
        };
        let m3 = match Some(ensures { x: 7 }) {
            None => {
                1
            }
            Some(| A { x } | ensures { x }) => x,
            _ => 0,
        };
        let m4 = if let Some(| A { x } | ensures { x }) = Some(ensures { x: 7 }) { x } else { 0 };
        let m5 = if let (| A { x } | ensures { x }) = (ensures { x: 7 }) { x } else { 0 };
        let m6 = if let [| A { x } | ensures { x }] = [ensures { x: 7 }] { x } else { 0 };
        let m7 = if let Boxed { f: | A { x } | ensures { x } } = (Boxed { f: ensures { x: 7 } }) {
            x
        } else {
            0
        };
        #[allow(clippy::extra_unused_type_parameters)]
        fn tf<A, B, F: FnOnce(u8) -> u8>(f: F) -> u8 {
            f(7)
        }
        let m8 = match 0u8 {
            0 => tf::<Option<u8>, fn() -> u8, _>(|v: u8| requires v > 0 { v }),
            _ => 0,
        };
        let m9 = match true {
            true => {
                if true {
                    7
                } else {
                    (|v: u8| requires v > 0 { v })(1)
                }
            }
            false => 0,
        };
        if m1 == 7
            && m2 == 7
            && m3 == 7
            && m4 == 7
            && m5 == 7
            && m6 == 7
            && m7 == 7
            && m8 == 7
            && m9 == 7
        {
            7
        } else {
            0
        }
    }
    pub fn cl_match_arm_continuations() -> (r: u8) ensures r == 7 {
        macro_rules! val {
            ($($t:tt)*) => { $($t)* };
        }
        fn app<F: Fn(u8) -> u8>(f: F) -> u8 {
            f(7)
        }
        struct Pair<A, B>(core::marker::PhantomData<(A, B)>);
        impl<A, B> Pair<A, B> {
            fn ap<F: Fn(u8) -> u8>(f: F) -> u8 {
                f(7)
            }
        }
        fn try_arm(o: Option<u8>) -> Option<u8> {
            match 1u8 {
                1 => { Some(o) }?.map(|v: u8| requires v == 7 { v }),
                _ => None,
            }
        }
        let o = Some(7u8);
        let a1 = match 1u8 {
            1 => { o }.map(|v: u8| {
                proof { assert(v == v); }
                v + 1
            }),
            _ => None,
        };
        let a2 = try_arm(o);
        let a3 = match 1u8 {
            1 => val! { 3u8 } + app(|v: u8| requires v == 7 { v }),
            _ => 0,
        };
        let a4 = match 1u8 {
            1 => |v: u8| -> Result<u8, u8> {
                proof { assert(true); }
                Ok(v)
            },
            _ => |v: u8| -> Result<u8, u8> { Err(v) },
        };
        let a5 = match 7u8 {
            y if <Pair<u8, u8>>::ap(|v: u8| requires v == 7 { v }) == y => {
                <Pair<u8, u8>>::ap(|v: u8| requires v == 7 { v })
            }
            _ => 0,
        };
        let a6 = match 4u8 {
            1 => {
                1
            }
            ..=5 => 7,
            _ => 0,
        };
        if a1 == Some(8) && a2 == Some(7) && a3 == 10 && a4(7) == Ok(7) && a5 == 7 && a6 == 7 {
            7
        } else {
            0
        }
    }
    pub fn run() -> u8 {
        if cl_loop_and_ghost_spec_exprs() == 7
            && cl_curried_and_labeled_closures() == 7
            && cl_angle_and_or_bar_closures() == 7
            && cl_non_opening_bars_and_type_angles() == 7
            && cl_range_patterns_and_closure_postfixes() == 7
            && cl_leading_bar_patterns_and_match_arms() == 7
            && cl_match_arm_continuations() == 7
        {
            7
        } else {
            0
        }
    }
});

parity_case!(nested_contracted_spec_and_proof_fns, 7u8, {
    pub fn run() -> (r: u8) ensures r == 7 {
        fn h() -> (r: u8) ensures r == 7 { 7 }
        spec fn s() -> int { 1 }
        proof fn p() {}
        spec const C: int = 1;
        ghost struct Gs { x: int }
        ghost enum Ge { A }
        ghost struct LocalConstGhost<T = fn() -> u8, const N: usize = { 1 }> {
            x: int,
            t: T,
        }
        ghost enum LocalConstGhostEnum<const N: usize = { 1 }> {
            A,
        }
        tracked struct LocalConstTracked<const N: usize = { 1 }>(int);
        proof { p(); }
        assert(s() == C);
        h()
    }
});

parity_case!(nested_fn_followed_by_attr_and_punct_stmts, 7u8, {
    pub fn with_attr() -> (r: u8) ensures r == 7 {
        spec fn s() -> int { 7 }
        #[allow(unused_variables)]
        let y = 1u8;
        assert(s() == 7);
        7
    }
    pub fn with_deref(x: &mut u8) ensures *final(x) == 7 {
        fn h() -> (r: u8) ensures r == 7 { 7 }
        *x = h();
    }
    pub fn with_punct_tails() -> (r: u8) ensures r == 7 {
        let mut out = 0u8;
        let flag = false;
        let tup = {
            fn h() -> (r: u8) ensures r == 7 { 7 }
            (h(),).0
        };
        let arr = {
            fn h() -> (r: u8) ensures r == 7 { 7 }
            [h()][0]
        };
        let _r = {
            fn h() -> (r: u8) ensures r == 7 { 7 }
            &tup
        };
        let ok = {
            fn h() -> (r: bool) ensures !r { false }
            !flag && !h()
        };
        let qual = {
            fn h() -> (r: u8) ensures r == 7 { 7 }
            <u16 as core::convert::From<u8>>::from(h())
        };
        with_deref(&mut out);
        if ok && out == 7 && tup == 7 && arr == 7 && qual == 7u16 { with_attr() } else { 0 }
    }
    pub fn run() -> (r: u8) ensures r == 7 {
        with_punct_tails()
    }
});

parity_case!(nested_fn_followed_by_block_and_punct_stmts, 7u8, {
    pub fn st_block(x: &mut u8) { fn h() -> (r: u8) ensures r == 7 { 7 } *x = { 7 }; *x = 7; }
    pub fn st_block_val(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 7 { 7 }
        *x = { 9 };
        if h() == 9 { *x = 1; } else { *x = 7; }
    }
    pub fn st_lost(x: &mut u8) { fn h() -> (r: u8) ensures r == 3 { 3 } *x = { 7 }; }
    pub fn st_if(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x = if true { 7 } else { 9 };
    }
    pub fn st_req_comma(x: &mut u8) { fn h() -> (r: u8) ensures r == 3, { 3 } *x = { 7 }; }
    pub fn st_noclause(x: &mut u8) { fn h() -> (r: u8) { 3 } *x = { 7 }; }
    pub fn st_proof(x: &mut u8) { proof fn h() ensures 1 + 1 == 2 { } *x = { 7 }; }
    pub fn st_proof_if(x: &mut u8) {
        proof fn h() ensures 1 + 1 == 2 { }
        *x = if true { 7 } else { 9 };
    }
    pub fn st_spec_dec(x: &mut u8) { spec fn s(n: nat) -> int decreases n { 3 } *x = { 7 }; }
    pub fn st_index() -> (r: u8) ensures r == 7 {
        let mut v = 1u8;
        fn h() -> (r: u8) ensures r == 7 { 7 }
        (v = { 7 });
        v
    }
    pub fn st_ref_block() -> (r: u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        -{ 1i8 };
        h() + 4
    }
    pub fn st_plain(x: &mut u8) { fn h() -> u8 { 3 } *x = { 7 }; }
    pub fn run() -> u8 {
        let mut ok = true;
        for f in [
            st_block as fn(&mut u8),
            st_block_val,
            st_lost,
            st_if,
            st_req_comma,
            st_noclause,
            st_proof,
            st_proof_if,
            st_spec_dec,
            st_plain,
        ] {
            let mut a = 1u8;
            f(&mut a);
            ok = ok && a == 7;
        }
        if ok && st_index() == 7 && st_ref_block() == 7 {
            7
        } else {
            0
        }
    }
});

// Native Verus (`verus_syn::Specification::parse_in`) rejects a bare block
// immediately following a specification clause's body brace (`ensures ... { b } { s }`),
// so these shapes stay plain-only to verify `verin::verus!` preserves the following block.
#[test]
fn nested_fn_followed_by_bare_block_keeps_block_plain() {
    ::verin::verus! {
        pub fn st_bare_block() -> (r: u8) ensures r == 7 {
            fn h() -> (r: u8) ensures r == 3 { 3 }
            { 7 }
        }
        pub fn st_spec_bare_block() -> (r: u8) ensures r == 7 {
            spec fn s() -> int ensures true { 3 }
            { 7 }
        }
        pub fn st_empty_req_bare_block(x: &mut u8) {
            proof fn p() requires {}
            { *x = 7; }
        }
        pub fn st_ident_and_proof_body(x: &mut u8, n: u8) -> u8 {
            proof fn p_ident(n: u8) ensures n == n {}
            { *x = 7; }
            fn h_proof(n: u8) ensures n == n { proof {} }
            { *x += 0; }
            fn h_ident(n: u8) -> (r: u8) ensures r == n { n }
            { 7 }
        }
        pub fn st_view_postfix(s: u8) -> u8 {
            fn h(s: u8) -> (r: u8) ensures r == s@ { 3 }
            { 7 }
        }
        // Native Verus rejects `uninterp spec fn` nested inside a function body.
        pub fn st_uninterp_block() -> (r: u8) ensures r == 7 {
            uninterp spec fn u_blk(b: bool) -> int recommends match b { _ => true };
            uninterp spec fn u_braced(n: int) -> int recommends { n > 0 } && n < 10;
            7
        }
    }
    let mut b = 1u8;
    st_empty_req_bare_block(&mut b);
    assert_eq!(b, 7);
    let mut d = 1u8;
    assert_eq!(st_ident_and_proof_body(&mut d, 3), 7);
    assert_eq!(d, 7);
    assert_eq!(st_view_postfix(3), 7);
    assert_eq!(st_bare_block(), 7);
    assert_eq!(st_spec_bare_block(), 7);
    assert_eq!(st_uninterp_block(), 7);
}

parity_case!(nested_fn_followed_by_verus_stmts_and_closures, 7u8, {
    proof fn noop() {}
    pub fn st_proof_block(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x = { proof { assert(true); } 7 };
    }
    pub fn st_let_ghost(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x = { let ghost k = true ==> true; 7 };
    }
    pub fn st_proof_implies(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x = { proof { assert(true ==> true); } 7 };
    }
    pub fn st_assert_by(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x = { assert(true) by {} 7 };
    }
    pub fn st_after_proof_fn(x: &mut u8) {
        proof fn p() ensures true {}
        *x = { proof { assert(true); } 7 };
    }
    pub fn st_paren_index(q: &mut [u8; 1]) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        (*q)[0] = { proof { assert(true); } 7 };
    }
    pub fn st_add_assign(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x += { proof { assert(true); } 6 };
    }
    pub fn st_loop_invariant(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x = loop invariant true { break 7; };
    }
    pub fn st_if_verus_stmt(x: &mut u8, c: bool) {
        fn h() -> (r: u8) ensures r == 3 { 3 }
        *x = if c { assert(forall|i: int| i == i); 7 } else { 9 };
    }
    pub fn st_no_unwind_block(x: &mut u8) {
        proof fn p() no_unwind {}
        { *x = 7; }
    }
    pub fn st_exec_no_unwind_return(x: &mut u8) {
        fn h() no_unwind {}
        { return; }
        #[allow(unreachable_code)]
        { *x = 9; }
    }
    pub fn st_exec_no_unwind_val() -> u8 {
        fn h() -> u8 no_unwind { 3 }
        { 7 }
    }
    pub fn st_opens_invariants_block(x: &mut u8) {
        proof fn p() opens_invariants none, { noop(); }
        { *x = 7; }
    }
    pub fn st_decreases_when_block(x: &mut u8) {
        fn h(n: u8) -> u8 decreases n when n == n as int { 3 }
        { *x = 7; }
    }
    pub fn st_closure_tail() -> u8 {
        fn mk() -> impl Fn() -> u8 {
            fn h() -> (r: u8) ensures r == 7 { 7 }
            || { h() }
        }
        mk()()
    }
    pub fn st_closure_stmt(x: &mut u8) {
        fn h() -> (r: u8) ensures r == 7 { 7 }
        || { 9u8 };
        *x = h();
    }
    pub fn run() -> u8 {
        let mut ok = true;
        for f in [
            st_proof_block as fn(&mut u8),
            st_let_ghost,
            st_proof_implies,
            st_assert_by,
            st_after_proof_fn,
            st_add_assign,
            st_no_unwind_block,
            st_opens_invariants_block,
            st_decreases_when_block,
            st_closure_stmt,
        ] {
            let mut a = 1u8;
            f(&mut a);
            ok = ok && a == 7;
        }
        let mut arr = [1u8; 1];
        st_paren_index(&mut arr);
        let mut l = 1u8;
        st_loop_invariant(&mut l);
        let mut iv = 1u8;
        st_if_verus_stmt(&mut iv, true);
        let mut r = 7u8;
        st_exec_no_unwind_return(&mut r);
        if ok
            && arr[0] == 7
            && l == 7
            && iv == 7
            && r == 7
            && st_exec_no_unwind_val() == 7
            && st_closure_tail() == 7
        {
            7
        } else {
            0
        }
    }
});

parity_case!(nested_fn_clauses_continuing_after_block_exprs, 7u8, {
    pub fn cl_match_eq() -> (r: u8) ensures r == 7 {
        fn h(b: bool) -> (r: u8) ensures match b { true => 7, false => 7 } == r { 7 }
        h(true)
    }
    pub fn cl_match_mul() -> (r: u8) ensures r == 7 {
        fn h(b: bool) -> (r: u8) ensures match b { true => 7int, false => 7int } * 1 == r { 7 }
        h(true)
    }
    pub fn cl_match_minus() -> (r: u8) ensures r == 7 {
        fn h(b: bool) -> (r: u8) ensures match b { true => 7int, false => 7int } - 0 == r, { 7 }
        let _z = { 1u8 };
        h(true)
    }
    pub fn cl_match_and() -> (r: u8) ensures r == 7 {
        fn h(b: bool) -> (r: u8) ensures match b { true => true, false => true } && r == 7 { 7 }
        h(true)
    }
    pub fn cl_if_index() -> (r: u8) ensures r == 7 {
        fn h(b: bool) -> (r: u8) ensures if b { r == 7 } else if !b { r == 7 } else { r == 7 } { 7 }
        h(true)
    }
    pub fn cl_comma_tail(x: &u8) -> (r: u8) ensures r == 7 {
        fn h() -> (r: u8) ensures r == 3, { 3 }
        *x + { 4 }
    }
    pub fn cl_match_sub_semi(b: bool, x: u8) -> (r: u8) ensures r == 7 {
        fn h(b: bool, x: u8) decreases match b { true => 1int, false => 2int } - x {};
        h(b, x);
        7
    }
    pub fn cl_block_and_star(x: &mut u8) {
        fn h(b: bool) -> (r: u8) ensures match b { true => true, false => true } && r == 7 { 7 }
        *x = { h(true) };
    }
    pub fn cl_struct_body() -> (r: u8) ensures r == 7 {
        fn h(b: bool, x: u8) -> (r: u8)
            requires x == 7
            ensures match b { true => true, false => true } && r == x
        { x }
        h(true, 7)
    }
    pub fn cl_eof_proof() {
        proof fn p1(b: bool, x: bool)
            ensures match b { true => true, false => true } && x
        {}
        proof fn p2(b: bool, n: int)
            ensures match b { true => 7, false => 7 } - n == n
        {}
    }
    pub fn cl_empty_and_braced_and_uninterp() -> (r: u8) ensures r == 7 {
        #[derive(PartialEq, Eq)]
        struct S {
            a: u8,
        }
        #[derive(PartialEq, Eq)]
        struct Empty {}
        enum E {
            A { a: u8 },
            B { b: u8 },
        }
        fn empty_req() -> u8 requires { 7 }
        fn empty_ens(x: u8) -> (r: u8) requires x == 1, ensures { 7 }
        fn braced_comma() -> (r: u8) ensures r > 1, { r == 7 }, { 7 }
        fn braced_op() -> (r: u8) ensures ({ let y = 7u8; y }) == r { 7 }
        fn braced_next(x: u8) -> (r: u8) requires { x == 7 }, ensures r == x { x }
        fn braced_second() -> (r: bool) ensures true, { true }, { return true; }
        fn struct_shorthand(s: S, a: u8) -> u8 ensures s == (S { a }) { return 1; }
        fn struct_empty(s: Empty) ensures s == (Empty {}) { return; }
        fn struct_lhs(s: S, a: u8) -> (r: u8) ensures (S { a }) == s { 7 }
        fn quant_or() -> (r: u8) ensures forall|n: int| { ||| n < 0 ||| n >= 0 }, { 7 }
        fn matches_or(e: E) -> (r: u8) requires (e matches E::A { a } | E::B { b }) { 7 }
        fn matches_unparen_struct(s: S, a: u8) -> u8 requires s matches S { a } { 7 }
        fn match_braced_scrut(v: u8) -> u8 ensures match { v } { _ => true } { 7 }
        fn closure_in_clause(s: u8) -> u8 ensures (|n: int| -> int { n })(s as int) == s as int { 7 }
        spec fn rec_helper(n: int) -> bool { true }
        spec fn rec_via(n: int) -> int recommends n > 0 via rec_helper { n }
        proof fn braced_mid(b: bool) requires b, { b }, b ensures b {}
        proof { braced_mid(true); }
        struct_empty(Empty {});
        if empty_req() == 7
            && empty_ens(1) == 7
            && braced_op() == 7
            && braced_next(7) == 7
            && braced_second()
            && struct_shorthand(S { a: 1 }, 1) == 1
            && struct_lhs(S { a: 1 }, 1) == 7
            && quant_or() == 7
            && matches_or(E::A { a: 1 }) == 7
            && matches_unparen_struct(S { a: 1 }, 9) == 7
            && match_braced_scrut(1) == 7
            && closure_in_clause(1) == 7
        {
            braced_comma()
        } else {
            0
        }
    }
    pub fn cl_closures_and_proof_names() -> (r: u8) ensures r == 7 {
        fn curried_closure() -> u8
            ensures (|| |n: int| n) == || |n: int| n
        { 7 }
        fn spaced_refs(x: &mut u8, p: &&&mut u8) -> u8
            ensures p == & & &mut *x
        { 7 }
        fn array_ret_closure() -> u8
            ensures (|n: int| -> [u8; 2] { [0, 0] }) == |n: int| -> [u8; 2] { [0, 0] }
        { 7 }
        fn slice_ret_closure() -> u8
            ensures (|n: int| -> &[u8] { &[] }) == |n: int| -> &[u8] { &[] }
        { 7 }
        fn clause_named_params(requires: u8, recommends: u8) -> u8
            ensures requires == 1, recommends == 1
        { 7 }
        mod m {
            #[allow(non_upper_case_globals)]
            pub const proof: u8 = 7;
        }
        enum ProofField {
            A { proof: bool },
        }
        fn path_proof() -> (r: u8) ensures r == m::proof { 7 }
        fn arrow_proof(e: ProofField) -> u8 ensures e->proof { 7 }
        #[allow(non_camel_case_types)]
        type proof = u8;
        fn closure_ret_proof() -> u8
            ensures (|v: u8| -> proof { v }) == |v: u8| -> proof { v }
        { 7 }
        proof fn proof_in_clause() ensures proof { true } { return; }
        let mut proof_guard = 1u8;
        {
            proof fn p() ensures proof { true } { return; }
            proof_guard = 7;
        }
        let mut rv = 1u8;
        let mut rv2 = 1u8;
        let r1 = &mut rv2;
        let r2 = &r1;
        let r3 = &r2;
        if curried_closure() == 7
            && spaced_refs(&mut rv, r3) == 7
            && array_ret_closure() == 7
            && slice_ret_closure() == 7
            && clause_named_params(1, 1) == 7
            && path_proof() == 7
            && arrow_proof(ProofField::A { proof: true }) == 7
            && closure_ret_proof() == 7
            && proof_guard == 7
        {
            7
        } else {
            0
        }
    }
    pub fn cl_spec_fn_calls_and_ranges() -> (r: u8) ensures r == 7 {
        #[allow(non_snake_case)]
        fn FnSpec(v: u8) -> u8 {
            v
        }
        enum FnEnum {
            FnSpec(u8),
            A { spec_fn: fn(u8) -> u8 },
        }
        struct SpecCaller(u8);
        impl SpecCaller {
            fn spec_fn(&self, v: u8) -> u8 {
                self.0 + v
            }
        }
        fn spec_fn_expr_calls(sc: SpecCaller, fe: FnEnum, p: &u8) -> u8
            ensures FnSpec(1) == FnSpec(1)
                && FnEnum::FnSpec(1) == FnEnum::FnSpec(1)
                && sc.spec_fn(1) == 1
                && p == &FnSpec(1)
                && fe->spec_fn(1) == 1
                && (|v: u8| FnSpec(v)) == |v: u8| FnSpec(v)
        { 7 }
        fn spec_fn_closure_param() -> u8
            ensures (|k: spec_fn(int) -> bool| k(0)) == |k:&spec_fn(int) -> bool| k(0)
                && (|k: proof_fn[Copy](tracked int) -> tracked bool| k(0))
                    == |k: proof_fn[Copy](tracked int) -> tracked bool| k(0)
                && (|n: int| -> tracked int { n }) == |n: int| -> tracked int { n }
        { 7 }
        fn spec_fn_closure_ret() -> u8
            ensures (|n: int| -> spec_fn(int) -> int { |m: int| m + n })
                == |n: int| -> spec_fn(int) -> int { |m: int| m + n }
        { 7 }
        fn hrtb_closure(g: fn(&u8) -> &u8) -> u8
            ensures g == for<'a> |v: &'a u8| v
        { 7 }
        fn range_mut_ref(r: core::ops::Range<&mut u8>, p: &mut u8, q: &mut u8) -> u8
            ensures r == p..&mut *q
        { 7 }
        fn range_dbl_ref_and_closure(
            r1: core::ops::Range<&&mut u8>,
            p1: &&mut u8,
            q: &mut u8,
            r2: core::ops::Range<fn(u8) -> u8>,
            p2: fn(u8) -> u8,
        ) -> u8
            ensures r1 == p1..&&mut *q, r2 == p2..|v: u8| v
        { 7 }
        let mut ra = 1u8;
        let mut rb = 2u8;
        let mut rc = 3u8;
        let mut rd = 4u8;
        let mut re = 5u8;
        let mut rf = 6u8;
        let mut rg = 7u8;
        let mut rh = 8u8;
        let mr1 = &mut re;
        let mr2 = &mut rf;
        let mr3 = &mut rg;
        fn id_u8(v: u8) -> u8 {
            v
        }
        if spec_fn_expr_calls(SpecCaller(0), FnEnum::FnSpec(1), &1u8) == 7
            && spec_fn_closure_param() == 7
            && spec_fn_closure_ret() == 7
            && hrtb_closure(|v| v) == 7
            && range_mut_ref(&mut ra..&mut rb, &mut rc, &mut rd) == 7
            && range_dbl_ref_and_closure(&mr1..&mr2, &mr3, &mut rh, id_u8..id_u8, id_u8) == 7
        {
            7
        } else {
            0
        }
    }
    pub fn cl_tracked_and_contracted_closures() -> (r: u8) ensures r == 7 {
        #[allow(non_upper_case_globals)]
        const tracked: Option<u8> = Some(1);
        #[derive(PartialEq, Eq)]
        enum Flag {
            A {},
            B {},
        }
        let mut flag = Flag::B {};
        let slot = &mut flag;
        fn h_comma()
            requires (proof_fn |v: u8| v) == proof_fn |v: u8| requires v > 0, { v },
            ensures true
        {}
        *slot = Flag::A {};
        let requires = 7u8;
        let when = 7u8;
        let opt = Some(7u8);
        fn h(opt: Option<u8>, when: u8, requires: u8) -> (r: u8)
            ensures (|_: u8| tracked is Some) == |_: u8| tracked is Some
                && (|&v: &u8| tracked is Some) == |&v: &u8| tracked is Some
                && (proof_fn |&a: &u8, tracked b: u8| a + b)
                    == proof_fn |&a: &u8, tracked b: u8| a + b
                && (|k @ (_, _): (u8, u8)| k.0) == |k @ (_, _): (u8, u8)| k.0
                && (|#[allow(unused)] v: u8| requires v > 0 { v })
                    == |#[allow(unused)] v: u8| requires v > 0 { v }
                && (|#[allow(unused)] k @ (_, _): (u8, u8)| k.0)
                    == |#[allow(unused)] k @ (_, _): (u8, u8)| k.0
                && (|forall: u8| forall) == |forall: u8| forall
                && (|forall| forall + 0u8) == |forall| forall + 0u8
                && (|exists: u8| exists) == |exists: u8| exists
                && (|v: u8| requires v > 0 { v }) == |v: u8| requires v > 0 { v }
                && (|v: u8| -> u8 opens_invariants none, { v })
                    == |v: u8| -> u8 opens_invariants none, { v }
                && (proof_fn |tracked (a, _b): (u8, u8), tracked &c: &u8| a + c)
                    == proof_fn |tracked (a, _b): (u8, u8), tracked &c: &u8| a + c
                && if let a @ Some(_) = opt { a is Some } else { true }
                && if let 1u8 | 2u8 | requires = requires { requires == requires } else { true }
                && (0u8..when) == 0u8..when
                && (0u8..choose|n: u8| n > 3) == 0u8..choose|n: u8| n > 3
                && (0u8..<u8 as Default>::default()) == 0u8..<u8 as Default>::default()
                && (0..|| -> u8 { 5 }) == 0..|| -> u8 { 5 }
                && r == 7
        { 7 }
        let mut proof_range_kept = 0u8;
        let slot2 = &mut proof_range_kept;
        fn h_proof_range(s: core::ops::Range<()>)
            ensures s == ()..proof {}
        { return; }
        *slot2 = 7;
        let mut flag_fn = Flag::B {};
        let slot_fn = &mut flag_fn;
        fn h_range_pat(v: u8, requires: bool) requires v matches 1.. || requires {}
        *slot_fn = Flag::A {};
        h_range_pat(2, true);
        let mut flag_proof = Flag::B {};
        let slot_proof = &mut flag_proof;
        proof fn p_range_pat(v: u8, requires: bool) requires v matches 1.. || requires {}
        *slot_proof = Flag::A {};
        h_proof_range(()..());
        h_comma();
        match (flag, flag_fn, flag_proof) {
            (Flag::A {}, Flag::A {}, Flag::A {}) if proof_range_kept == 7 => h(opt, when, requires),
            _ => 0,
        }
    }
    pub fn cl_return_and_const_clauses() -> (r: u8) ensures r == 7 {
        enum Flag {
            A {},
        }
        struct Pair {
            a: u8,
        }
        mod m_tracked {
            #[allow(non_camel_case_types)]
            pub struct tracked(pub u8);
        }
        #[allow(non_camel_case_types)]
        struct tracked {
            a: u8,
        }
        fn h_tracked_pat() -> (r: u8)
            ensures (|m_tracked::tracked(x): m_tracked::tracked| x)
                    == |m_tracked::tracked(x): m_tracked::tracked| x
                && (|&tracked { a }: &tracked| a) == |&tracked { a }: &tracked| a
                && (|k @ tracked { a }: tracked| a) == |k @ tracked { a }: tracked| a
                && r == 7
        { 7 }
        enum Arrow {
            V { x: u8 },
        }
        const exec fn h_const_exec() -> (r: u8) ensures r == 7 { 7 }
        const extern "C" fn h_const_ext() -> (r: u8) ensures r == 7 { 7 }
        #[allow(non_upper_case_globals)]
        const exec: u8 = 7;
        let mut ret_block_kept = 0u8;
        let x = &mut ret_block_kept;
        proof fn h_ret_struct()
            ensures (proof_fn || return Pair { a: 1 }) == proof_fn || return Pair { a: 1 }
        { return; }
        proof fn h_ret_arrow(e: Arrow)
            ensures (proof_fn || return e->x) == proof_fn || return e->x
                && (proof_fn || return->x) == proof_fn || return->x
        { return; }
        fn h_assign_and_while(i: u8) -> (r: u8)
            ensures (|mut y: u8| y += 1) == |mut y: u8| y += 1
                && (|mut y: u8| y -= 1) == |mut y: u8| y -= 1
                && (|mut y: u8| y <<= 1) == |mut y: u8| y <<= 1
                && (|| while i < 2 { break; }) == || while i < 2 { break; }
                && (|| while i < 2 invariant true { break; })
                    == || while i < 2 invariant true { break; }
                && (|| loop invariant true { break; }) == || loop invariant true { break; }
                && (|| for _k in 0..1 invariant true {}) == || for _k in 0..1 invariant true {}
                && (|| break <<= 1) == || break <<= 1
                && (|a: u8||b: u8| requires b > 0 { a + b })
                    == |a: u8||b: u8| requires b > 0 { a + b }
                && (|a: u8||b: Seq<u8>| b@) == |a: u8||b: Seq<u8>| b@
                && (proof_fn|||v: u8| v) == proof_fn|||v: u8| v
                && (proof_fn[Copy]|||v: u8| v) == proof_fn[Copy]|||v: u8| v
                && (proof_fn||||i) == proof_fn||||i
                && (move proof_fn |v: u8| v) == move proof_fn |v: u8| v
                && r == 7
        { 7 }
        *x = 7;
        fn h_ret_block(x: &mut u8)
            ensures (proof_fn || return { () }) == proof_fn || return { () }
        { *x = 1; }
        fn h_ret_empty_struct(x: &mut u8)
            ensures (proof_fn || return Flag::A {}) == proof_fn || return Flag::A {}
        { *x = 1; }
        let _ = (h_ret_block as fn(&mut u8), h_ret_empty_struct as fn(&mut u8));
        if *x == 7
            && h_const_exec() == 7
            && h_const_ext() == 7
            && exec == 7
            && h_tracked_pat() == 7
            && h_assign_and_while(0) == 7
        {
            7
        } else {
            0
        }
    }
    pub fn run() -> u8 {
        let mut a = 1u8;
        cl_block_and_star(&mut a);
        cl_eof_proof();
        if cl_match_eq() == 7
            && cl_match_mul() == 7
            && cl_match_minus() == 7
            && cl_match_and() == 7
            && cl_if_index() == 7
            && cl_comma_tail(&3u8) == 7
            && cl_match_sub_semi(true, 1) == 7
            && a == 7
            && cl_struct_body() == 7
            && cl_closures_and_proof_names() == 7
            && cl_spec_fn_calls_and_ranges() == 7
            && cl_tracked_and_contracted_closures() == 7
            && cl_return_and_const_clauses() == 7
        {
            cl_empty_and_braced_and_uninterp()
        } else {
            0
        }
    }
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

parity_case!(attr_before_matches_call, 7u8, {
    fn matches(x: u8) -> u8 { x }
    pub fn run() -> (r: u8) ensures r == 7 {
        #[allow(unused)]
        matches(7)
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

    const ZERO: u8 = 0;

    #[derive(Clone, Copy)]
    enum Color {
        Red,
        Blue,
    }

    #[derive(Clone, Copy)]
    pub enum Kind {
        Ghost(u8),
        Tracked(u8),
        Other,
    }
    use Kind::*;

    #[derive(Clone, Copy)]
    enum OptKind {
        Tracked(Option<u8>),
        Other,
    }

    #[derive(Clone, Copy)]
    enum PairKind {
        Ghost((u8, u8)),
        Other,
    }

    #[derive(Clone, Copy)]
    enum Paint {
        Ghost(Color),
        Other,
    }

    mod opt_cases {
        use super::OptKind::{self, *};
        ::verin::verus! {
            pub fn tracked_none(k: OptKind) -> u8 {
                if let Tracked(None) = k { 1 } else { 7 }
            }
        }
    }

    mod pair_cases {
        use super::{
            PairKind::{self, *},
            ZERO,
        };
        ::verin::verus! {
            pub fn ghost_tuple_const(k: PairKind) -> u8 {
                match k {
                    Ghost((ZERO, _)) => 1,
                    _ => 7,
                }
            }
        }
    }

    mod paint_cases {
        use super::{
            Color::*,
            Paint::{self, *},
        };
        ::verin::verus! {
            pub fn ghost_unit_variant(k: Paint) -> u8 {
                match k {
                    Ghost(Red) => 1,
                    _ => 7,
                }
            }
        }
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
        pub fn ghost_literal(k: Kind) -> u8 {
            match k {
                Ghost(0) => 1,
                Ghost(1 | 2) => 2,
                _ => 7,
            }
        }
        pub fn ghost_const(k: Kind) -> u8 {
            match k {
                Ghost(ZERO) => 1,
                _ => 7,
            }
        }
        pub fn ghost_wildcard(k: Kind) -> u8 {
            match k {
                Ghost(_) => 1,
                _ => 7,
            }
        }
        pub fn ghost_qualified_binding(k: Kind) -> u8 {
            match k {
                Kind::Ghost(x) => x,
                _ => 1,
            }
        }
        pub fn tracked_literal(k: Kind) -> u8 {
            if let Tracked(1) = k { 1 } else { 7 }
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
        assert_eq!(ghost_literal(Kind::Ghost(0)), 1);
        assert_eq!(ghost_literal(Kind::Ghost(2)), 2);
        assert_eq!(ghost_literal(Kind::Ghost(5)), 7);
        assert_eq!(ghost_const(Kind::Ghost(0)), 1);
        assert_eq!(ghost_const(Kind::Ghost(5)), 7);
        assert_eq!(ghost_wildcard(Kind::Ghost(5)), 1);
        assert_eq!(ghost_wildcard(Other), 7);
        assert_eq!(ghost_qualified_binding(Kind::Ghost(7)), 7);
        assert_eq!(ghost_qualified_binding(Other), 1);
        assert_eq!(tracked_literal(Kind::Tracked(1)), 1);
        assert_eq!(tracked_literal(Other), 7);
        assert_eq!(opt_cases::tracked_none(OptKind::Tracked(None)), 1);
        assert_eq!(opt_cases::tracked_none(OptKind::Tracked(Some(5))), 7);
        assert_eq!(opt_cases::tracked_none(OptKind::Other), 7);
        assert_eq!(pair_cases::ghost_tuple_const(PairKind::Ghost((0, 9))), 1);
        assert_eq!(pair_cases::ghost_tuple_const(PairKind::Ghost((5, 9))), 7);
        assert_eq!(pair_cases::ghost_tuple_const(PairKind::Other), 7);
        assert_eq!(paint_cases::ghost_unit_variant(Paint::Ghost(Color::Red)), 1);
        assert_eq!(paint_cases::ghost_unit_variant(Paint::Ghost(Color::Blue)), 7);
        assert_eq!(paint_cases::ghost_unit_variant(Paint::Other), 7);
        assert_eq!(other_names(7), 7);
    }
}

macro_rules! invoke_matches_or_pattern_macro_fragments {
    ($verus_mac:path) => {
        macro_rules! with_pats {
            ($p2:pat, $p7:pat, $e:expr, $body:block, $v:path) => {
                $verus_mac! {
                    const FLAG: bool = true;
                    pub enum Choice {
                        A,
                        B,
                    }
                    pub fn run() -> (r: u8) ensures r == 7 {
                        let mut out = 0u8;
                        let slot = &mut out;
                        fn h_exec(a: bool) requires a matches $p2 {}
                        fn h_ref(a: &bool) -> (out: u8) requires a matches &$p2 ensures out == 7 { 7 }
                        fn h_mut(a: &mut bool) -> (out: u8) requires a matches &mut $p2 ensures out == 7 { 7 }
                        fn h_bind(a: bool) -> (out: u8) requires a matches x @ $p2 ensures out == 7 { 7 }
                        proof fn h_proof(a: bool) requires a matches $p2 {}
                        proof fn h_proof_mut(a: &mut bool) requires a matches &mut $p2 {}
                        fn h_long(a: u8) requires a matches $p7 {}
                        proof fn h_ret_frag()
                            ensures (proof_fn || true) == proof_fn || return $e
                        {}
                        fn h_range_body(r: core::ops::RangeFrom<u8>) -> (out: u8)
                            requires r == 0..
                        $body
                        fn h_variant(e: Choice) -> (out: u8)
                            requires e is $v
                            ensures out == 7
                        { 7 }
                        let mut i = 0u8;
                        while i < 1
                            invariant true matches $p2, (&true) matches &$p2, Choice::A is $v
                        {
                            i += 1;
                        }
                        let c = |a: bool| -> (r: u8)
                            requires a matches $p2, (&a) matches &$p2, 1u8 matches $p7
                            ensures r == 7
                        { 7 };
                        let c_ret = |a: bool| -> (r: u8)
                            ensures (proof_fn || true) == proof_fn || return $e, r == 7
                        { 7 };
                        let c_body = |r: core::ops::RangeFrom<u8>| -> (out: u8)
                            requires r == 0..
                        $body;
                        let ghost _g = true matches $p2;
                        let ghost _g_ref = (&true) matches &$p2;
                        let mut flag_mut = true;
                        h_exec(true);
                        h_long(1u8);
                        if i == 1
                            && c_ret(true) == 7
                            && c_body(0..) == 7
                            && h_range_body(0..) == 7
                            && h_variant(Choice::A) == 7
                            && h_ref(&flag_mut) == 7
                            && h_mut(&mut flag_mut) == 7
                            && h_bind(flag_mut) == 7
                        {
                            *slot = c(true);
                        }
                        *slot
                    }
                }
            };
        }
        with_pats!(true | false, 1u8 | 2u8 | 3u8 | 4u8 | 5u8 | 6u8 | 7u8, !FLAG, { 7 }, A);
    };
}
parity_macro_case!(
    matches_or_pattern_macro_fragments,
    7u8,
    invoke_matches_or_pattern_macro_fragments
);

macro_rules! invoke_matches_path_constructor_macro_fragments {
    ($verus_mac:path) => {
        macro_rules! with_ctors {
            ($opt_v:path, $struct_v:path, $empty_v:path) => {
                $verus_mac! {
                    pub struct Rec {
                        pub a: u8,
                    }
                    pub struct EmptyRec {}
                    pub fn run() -> (r: u8) ensures r == 7 {
                        let mut out = 0u8;
                        let slot = &mut out;
                        let rec = Rec { a: 7 };
                        let empty = EmptyRec {};
                        // Silent-loss witness: `{ a }` must not become `h_proof`'s body.
                        proof fn h_proof(s: Rec)
                            requires s matches $struct_v { a }
                        { return; }
                        proof fn h_proof_rest(s: Rec)
                            requires s matches $struct_v { .. }
                        { return; }
                        fn h_exec_tup(o: Option<u8>) -> (r: u8)
                            requires o matches $opt_v(_)
                            ensures r == 7
                        { 7 }
                        fn h_exec_struct(s: Rec) -> (r: u8)
                            requires s matches $struct_v { a }
                            ensures r == 7
                        { 7 }
                        // Silent-hang witness: `{}` in `z matches $empty_v {}` must not become loop body.
                        let mut n = 0u8;
                        while n < 1
                            invariant empty matches $empty_v {}, Some(1u8) matches $opt_v(_)
                        {
                            n = 1;
                        }
                        let c = |o: Option<u8>| -> (r: u8)
                            requires o matches $opt_v(_)
                            ensures r == 7
                        { 7 };
                        let c_struct = |s: Rec| -> (r: u8)
                            requires s matches $struct_v { a }
                            ensures r == 7
                        { 7 };
                        let ghost _g1 = Some(1u8) matches $opt_v(_);
                        let ghost _g2 = rec matches $struct_v { a };
                        assert(true) by (nonlinear_arith)
                            requires Some(1u8) matches $opt_v(_)
                        {}
                        if n == 1
                            && c_struct(Rec { a: 7 }) == 7
                            && h_exec_tup(Some(1)) == 7
                            && h_exec_struct(rec) == 7
                        {
                            *slot = c(Some(1));
                        }
                        *slot
                    }
                }
            };
        }
        with_ctors!(Some, Rec, EmptyRec);
    };
}
parity_macro_case!(
    matches_path_constructor_macro_fragments,
    7u8,
    invoke_matches_path_constructor_macro_fragments
);

mod spec_fn_type_aliases_and_exec_types {
    #[allow(unused_imports)]
    use ::verin::__private::vstd::prelude::*;

    ::verin::verus! {
        pub type Pred = spec_fn(int) -> bool;
        pub type GenericPred<T> = spec_fn(T) -> bool;
        pub type NestedSpecFn = spec_fn(int) -> spec_fn(int) -> int;
        pub type GhostSpecFn = Ghost<spec_fn(int) -> int>;
        pub type OptionSpecFn = Option<spec_fn(int) -> bool>;
        pub type ZeroArgSpecFn = spec_fn() -> bool;
        pub type MultiArgSpecFn = spec_fn(a: int, b: bool,) -> int;
        pub type UnitSpecFn = spec_fn(int);
        pub type MapArgSpecFn = spec_fn(Map<int, bool>, Seq<int>) -> int;

        pub open spec fn holds(p: Pred, x: int) -> bool { p(x) }

        pub struct Wrapper<T>(pub Ghost<T>);
        impl Wrapper<spec_fn(int) -> int> {
            #[allow(clippy::unused_self)]
            pub fn tag(&self) -> u8 { 1 }
        }

        pub struct Holder {
            pub a: u8,
            pub g: Ghost<spec_fn(int) -> int>,
            pub p: Ghost<(spec_fn(int) -> int)>,
            pub w: Wrapper<spec_fn(int) -> int>,
        }

        pub enum Choice {
            WithSpecFn(Ghost<spec_fn(int) -> int>),
            Empty,
        }

        pub const NONE_GHOST: Option<Ghost<spec_fn(int) -> int>> = None;

        fn accept_param(x: u8, _g: Ghost<spec_fn(int) -> int>) -> u8 { x }

        fn make_ghost() -> Ghost<spec_fn(int) -> int> { Ghost(|x: int| x + 1) }

        fn make_named_ghost() -> (r: Ghost<spec_fn(int) -> int>)
            ensures (r@)(1) == 2,
        {
            Ghost(|x: int| x + 1)
        }

        pub fn run() -> (r: u8) ensures r == 7 {
            let g: Ghost<spec_fn(int) -> int> = make_ghost();
            let g2 = make_named_ghost();
            let _g3 = Ghost::<spec_fn(int)>(|_: int| ());
            let h = Holder {
                a: 4,
                g,
                p: Ghost(|x: int| x),
                w: Wrapper(Ghost(|x: int| x)),
            };
            let c = Choice::WithSpecFn(g2);
            let choice_v = match c {
                Choice::WithSpecFn(_) => 2u8,
                Choice::Empty => 0u8,
            };
            let none_ok = if NONE_GHOST.is_none() { 0u8 } else { 9u8 };
            proof {
                assert(holds(|x: int| x > 0, 1));
            }
            accept_param(h.a, g) + h.w.tag() + choice_v + none_ok
        }
    }

    #[test]
    fn lowers_spec_fn_types_in_aliases_and_exec_items() {
        assert_eq!(run(), 7u8);
    }
}

#[allow(clippy::type_complexity, clippy::unused_self, clippy::redundant_closure)]
mod spec_fn_positions_matrix {
    /// Emits all 13 primary exec type positions for a given type form in both
    /// `::verin::verus!` and native `::verin::__private::verus!`, and verifies
    /// runtime parity.
    macro_rules! primary_exec_positions {
        ($verus_mac:path, $tag:expr, [ $($ty:tt)+ ]) => {
            #[allow(unused_imports)]
            use ::verin::__private::vstd;
            #[allow(unused_imports)]
            use ::verin::__private::vstd::prelude::*;
            $verus_mac! {
                pub struct FieldS { pub x: $($ty)+ }
                pub struct TupleS(pub $($ty)+);
                pub enum TupleEnum { A($($ty)+), B }
                pub enum StructEnum { A { x: $($ty)+ }, B }
                fn take_param(_x: $($ty)+) -> u64 { 1 }
                fn id_ret(x: $($ty)+) -> $($ty)+ { x }
                fn local_let(y: $($ty)+) -> u64 { let _x: $($ty)+ = y; 1 }
                fn local_let_opt() -> u64 { let _x: Option<$($ty)+> = None; 1 }
                pub type Alias = $($ty)+;
                fn turbofish_none() -> u64 { let _x = None::<$($ty)+>; 1 }
                fn closure_param() -> u64 { let _c = |_x: $($ty)+| 1u64; 1 }
                pub struct Wrap<X>(pub Option<X>);
                pub struct GenericField { pub w: Wrap<$($ty)+> }
                impl Wrap<$($ty)+> {
                    pub fn g(&self) -> u64 { 1 }
                }
                pub fn run() -> u64 {
                    let w: Wrap<$($ty)+> = Wrap(None);
                    let gf = GenericField { w };
                    let a = local_let_opt();
                    let b = turbofish_none();
                    let c = closure_param();
                    let d = gf.w.g();
                    let _ = (a, b, c, d);
                    $tag
                }
            }
        };
    }

    macro_rules! primary_exec_matrix {
        ($( $name:ident => $tag:expr, [ $($ty:tt)+ ] );* $(;)?) => {
            $(
                mod $name {
                    pub mod verin_side {
                        primary_exec_positions!(::verin::verus, $tag, [ $($ty)+ ]);
                    }
                    #[allow(clippy::panic, clippy::unreachable)]
                    pub mod native_side {
                        primary_exec_positions!(::verin::__private::verus, $tag, [ $($ty)+ ]);
                    }
                }
            )*

            #[test]
            fn primary_exec_positions_match_native_verus() {
                $(
                    assert_eq!($name::verin_side::run(), $name::native_side::run());
                    assert_eq!($name::verin_side::run(), $tag);
                )*
            }
        };
    }

    macro_rules! primary_exec_verin_only_matrix {
        ($( $name:ident => $tag:expr, [ $($ty:tt)+ ] );* $(;)?) => {
            $(
                mod $name {
                    pub mod verin_side {
                        primary_exec_positions!(::verin::verus, $tag, [ $($ty)+ ]);
                    }
                }
            )*

            #[test]
            fn primary_exec_spec_fn_positions_compile_and_run() {
                $(
                    assert_eq!($name::verin_side::run(), $tag);
                )*
            }
        };
    }

    primary_exec_matrix!(
        prim_u8 => 1u64, [ u8 ];
        prim_tuple => 2u64, [ (u8, u16) ];
        prim_array => 3u64, [ [u8; 3] ];
        prim_str_ref => 4u64, [ &'static str ];
        prim_option => 5u64, [ Option<u8> ];
        prim_fn_ptr => 6u64, [ fn(u8) -> u8 ];
        prim_box_dyn_fn => 7u64, [ Box<dyn Fn(u8) -> u8> ];
        ghost_int => 8u64, [ Ghost<int> ];
        ghost_nat => 9u64, [ Ghost<nat> ];
        ghost_seq_u8 => 10u64, [ Ghost<Seq<u8>> ];
        ghost_set_int => 11u64, [ Ghost<Set<int>> ];
        ghost_map_int_nat => 12u64, [ Ghost<Map<int, nat>> ];
        ghost_tuple => 13u64, [ Ghost<(int, nat)> ];
        ghost_option => 14u64, [ Ghost<Option<int>> ];
        option_ghost => 15u64, [ Option<Ghost<int>> ];
        vec_ghost => 16u64, [ Vec<Ghost<nat>> ];
        tracked_u8 => 17u64, [ Tracked<u8> ];
        tracked_option => 18u64, [ Tracked<Option<u8>> ];
        ghost_array => 23u64, [ Ghost<[int; 2]> ];
        ghost_ref => 24u64, [ Ghost<&'static int> ];
        ghost_box => 25u64, [ Ghost<Box<int>> ];
        ghost_nested => 26u64, [ Ghost<Ghost<int>> ];
        ghost_view_assoc => 27u64, [ Ghost<<u8 as View>::V> ];
        ghost_seq_seq => 28u64, [ Ghost<Seq<Seq<int>>> ];
        ghost_vec_int => 29u64, [ Ghost<Vec<int>> ];
    );

    primary_exec_verin_only_matrix!(
        ghost_spec_fn_single => 19u64, [ Ghost<spec_fn(int) -> int> ];
        ghost_spec_fn_multi => 20u64, [ Ghost<spec_fn(int, nat) -> bool> ];
        ghost_spec_fn_zero => 21u64, [ Ghost<spec_fn() -> int> ];
        ghost_seq_spec_fn => 22u64, [ Ghost<Seq<spec_fn(int) -> int>> ];
    );

    /// Emits all 12 extended exec type positions (including outside-trait
    /// associated type impls, `where` bounds, `impl Fn` / `&dyn Fn` / `fn(...)`,
    /// generic defaults, generic enums, and `const` items) in both macros.
    macro_rules! extended_exec_positions {
        ($verus_mac:path, $tag:expr, [ $($ty:tt)+ ]) => {
            #[allow(unused_imports)]
            use ::verin::__private::vstd;
            #[allow(unused_imports)]
            use ::verin::__private::vstd::prelude::*;
            pub trait OutsideAssoc {
                type A;
            }
            pub struct AssocTarget;
            $verus_mac! {
                impl OutsideAssoc for AssocTarget {
                    type A = $($ty)+;
                }
                fn take_ref(_x: &$($ty)+) -> u64 { 1 }
                fn take_mutref(_x: &mut $($ty)+) -> u64 { 1 }
                fn take_tuple(_x: ($($ty)+, u8)) -> u64 { 1 }
                fn opt_ret() -> Option<$($ty)+> { None }
                fn where_bound<X>(_x: X) -> u64 where Option<$($ty)+>: Sized { 1 }
                fn impl_fn(_c: impl Fn($($ty)+) -> u64) -> u64 { 1 }
                fn dyn_fn(_c: &dyn Fn($($ty)+) -> u64) -> u64 { 1 }
                fn fnptr_arg(_c: fn($($ty)+) -> u64) -> u64 { 1 }
                pub struct GenericDefault<X = $($ty)+>(pub Option<X>);
                pub enum GenericEnum<X> { A(X), B }
                fn take_generic_enum(_e: GenericEnum<$($ty)+>) -> u64 { 1 }
                pub const CONST_OPT: Option<$($ty)+> = None;
                pub fn run() -> u64 {
                    let _ = opt_ret();
                    let _ = where_bound(0u8);
                    let _ = GenericDefault::<$($ty)+>(None);
                    let _ = take_generic_enum(GenericEnum::<$($ty)+>::B);
                    if CONST_OPT.is_none() { $tag } else { 0 }
                }
            }
        };
    }

    macro_rules! extended_exec_matrix {
        ($( $name:ident => $tag:expr, [ $($ty:tt)+ ] );* $(;)?) => {
            $(
                mod $name {
                    pub mod verin_side {
                        extended_exec_positions!(::verin::verus, $tag, [ $($ty)+ ]);
                    }
                    #[allow(clippy::panic, clippy::unreachable)]
                    pub mod native_side {
                        extended_exec_positions!(::verin::__private::verus, $tag, [ $($ty)+ ]);
                    }
                }
            )*

            #[test]
            fn extended_exec_positions_match_native_verus() {
                $(
                    assert_eq!($name::verin_side::run(), $name::native_side::run());
                    assert_eq!($name::verin_side::run(), $tag);
                )*
            }
        };
    }

    macro_rules! extended_exec_verin_only_matrix {
        ($( $name:ident => $tag:expr, [ $($ty:tt)+ ] );* $(;)?) => {
            $(
                mod $name {
                    pub mod verin_side {
                        extended_exec_positions!(::verin::verus, $tag, [ $($ty)+ ]);
                    }
                }
            )*

            #[test]
            fn extended_exec_spec_fn_positions_compile_and_run() {
                $(
                    assert_eq!($name::verin_side::run(), $tag);
                )*
            }
        };
    }

    extended_exec_matrix!(
        ext_ghost_int => 101u64, [ Ghost<int> ];
        ext_qual_vstd_ghost => 102u64, [ vstd::prelude::Ghost<int> ];
        ext_abs_vstd_ghost => 103u64, [ ::verin::__private::vstd::prelude::Ghost<nat> ];
        ext_ghost_qual_seq => 104u64, [ Ghost<vstd::seq::Seq<int>> ];
        ext_tracked_ghost => 105u64, [ Tracked<Ghost<int>> ];
        ext_ghost_seq_tuple => 109u64, [ Ghost<Seq<(int, nat)>> ];
        ext_ghost_int_space_right => 111u64, [ Ghost<int > ];
        ext_ghost_int_space_left => 112u64, [ Ghost< int> ];
    );

    extended_exec_verin_only_matrix!(
        ext_ghost_map_spec_fn => 106u64, [ Ghost<Map<int, spec_fn(int) -> int>> ];
        ext_ghost_spec_fn_seq => 107u64, [ Ghost<spec_fn(Seq<int>) -> Seq<int>> ];
        ext_ghost_option_spec_fn => 110u64, [ Ghost<Option<spec_fn(int) -> int>> ];
        ext_ghost_tuple_spec_fn => 113u64, [ Ghost<(spec_fn(int) -> int, int)> ];
        ext_ghost_array_spec_fn => 114u64, [ Ghost<[spec_fn(int) -> int; 2]> ];
    );

    /// Emits all 11 spec/proof type positions for a given spec type form in
    /// both `::verin::verus!` and native `::verin::__private::verus!`.
    macro_rules! spec_proof_positions {
        ($verus_mac:path, $tag:expr, [ $($ty:tt)+ ]) => {
            #[allow(unused_imports)]
            use ::verin::__private::vstd;
            #[allow(unused_imports)]
            use ::verin::__private::vstd::prelude::*;
            $verus_mac! {
                pub open spec fn s_param(_x: $($ty)+) -> bool { true }
                pub uninterp spec fn s_ret() -> $($ty)+;
                proof fn p_param(_x: $($ty)+) {}
                proof fn p_tracked(tracked x: $($ty)+) -> (tracked r: $($ty)+) { x }
                pub ghost struct GhostS { pub x: $($ty)+ }
                pub ghost enum GhostE { A($($ty)+), B }
                pub open spec fn s_let() -> bool { let _x: $($ty)+ = s_ret(); true }
                fn f_ghost_let() -> u64 { let ghost _x: $($ty)+ = s_ret(); 1 }
                fn f_assert_let() -> u64 { proof { let _x: $($ty)+ = s_ret(); } 1 }
                pub open spec fn s_closure() -> bool { let _c = |_x: $($ty)+| true; true }
                pub open spec fn s_gen_id<X>(_x: X) -> bool { true }
                pub open spec fn s_gen() -> bool { s_gen_id::<$($ty)+>(s_ret()) }
                pub fn run() -> u64 {
                    if f_ghost_let() == 1 && f_assert_let() == 1 { $tag } else { 0 }
                }
            }
        };
    }

    macro_rules! spec_proof_matrix {
        ($( $name:ident => $tag:expr, [ $($ty:tt)+ ] );* $(;)?) => {
            $(
                mod $name {
                    pub mod verin_side {
                        spec_proof_positions!(::verin::verus, $tag, [ $($ty)+ ]);
                    }
                    #[allow(clippy::panic, clippy::unreachable)]
                    pub mod native_side {
                        spec_proof_positions!(::verin::__private::verus, $tag, [ $($ty)+ ]);
                    }
                }
            )*

            #[test]
            fn spec_and_proof_positions_match_native_verus() {
                $(
                    assert_eq!($name::verin_side::run(), $name::native_side::run());
                    assert_eq!($name::verin_side::run(), $tag);
                )*
            }
        };
    }

    macro_rules! spec_proof_verin_only_matrix {
        ($( $name:ident => $tag:expr, [ $($ty:tt)+ ] );* $(;)?) => {
            $(
                mod $name {
                    pub mod verin_side {
                        spec_proof_positions!(::verin::verus, $tag, [ $($ty)+ ]);
                    }
                }
            )*

            #[test]
            fn spec_and_proof_spec_fn_positions_compile_and_run() {
                $(
                    assert_eq!($name::verin_side::run(), $tag);
                )*
            }
        };
    }

    spec_proof_matrix!(
        sp_int => 201u64, [ int ];
        sp_nat => 202u64, [ nat ];
        sp_seq_int => 203u64, [ Seq<int> ];
        sp_set_nat => 204u64, [ Set<nat> ];
        sp_map_int_int => 205u64, [ Map<int, int> ];
        sp_ghost_int => 212u64, [ Ghost<int> ];
        sp_array_int => 213u64, [ [int; 2] ];
        sp_u8 => 214u64, [ u8 ];
    );

    spec_proof_verin_only_matrix!(
        sp_spec_fn => 206u64, [ spec_fn(int) -> int ];
        sp_spec_fn_curried => 207u64, [ spec_fn(int) -> spec_fn(int) -> int ];
        sp_tuple_spec_fn => 208u64, [ (int, spec_fn(nat) -> bool) ];
        sp_seq_spec_fn => 209u64, [ Seq<spec_fn(int) -> int> ];
        sp_option_spec_fn => 210u64, [ Option<spec_fn(int) -> int> ];
    );
}

mod diagnostic_parity {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct DiagEntry {
        level: String,
        code: String,
        line_start: u64,
        col_start: u64,
        line_end: u64,
        col_end: u64,
        message: String,
    }

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    fn write_file(path: &Path, content: &str) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
        std::fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))
    }

    struct ProbeDiagnostics {
        verin: Vec<DiagEntry>,
        verin_plain: Vec<DiagEntry>,
        native: Vec<DiagEntry>,
    }

    fn collect_diagnostics(prefix: &str, body: &str) -> Result<ProbeDiagnostics, String> {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let unique = format!(
            "verin_diag_parity_{prefix}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        );
        let root = std::env::temp_dir().join(unique);
        let _guard = TempDirGuard(root.clone());

        let verin_pkg = format!("{prefix}_verin");
        let plain_pkg = format!("{prefix}_verin_plain");
        let native_pkg = format!("{prefix}_native");
        let verin_path = manifest_dir.to_string_lossy().replace('\\', "/");
        write_file(
            &root.join("Cargo.toml"),
            &format!(
                "[workspace]\nresolver = \"3\"\nmembers = [\"{verin_pkg}\", \"{plain_pkg}\", \"{native_pkg}\"]\n"
            ),
        )?;
        std::fs::copy(manifest_dir.join("Cargo.lock"), root.join("Cargo.lock"))
            .map_err(|e| format!("copy Cargo.lock: {e}"))?;

        for (pkg, dep_spec, preamble, macro_path) in [
            (
                verin_pkg.as_str(),
                format!("verin = {{ path = \"{verin_path}\", features = [\"verus\"] }}"),
                "#[allow(unused_imports)]\nuse ::verin::__private::vstd::prelude::*;\n",
                "::verin::verus!",
            ),
            (
                plain_pkg.as_str(),
                format!("verin = {{ path = \"{verin_path}\", default-features = false }}"),
                "#[allow(unused_imports)]\nuse ::core::primitive::u64 as _;\n",
                "::verin::verus!",
            ),
            (
                native_pkg.as_str(),
                format!("verin = {{ path = \"{verin_path}\", features = [\"verus\"] }}"),
                "#[allow(unused_imports)]\nuse ::verin::__private::vstd::prelude::*;\n",
                "::verin::__private::verus!",
            ),
        ] {
            write_file(
                &root.join(pkg).join("Cargo.toml"),
                &format!(
                    "[package]\nname = \"{pkg}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
                     [dependencies]\n{dep_spec}\n"
                ),
            )?;
            // Place the macro invocation on the exact same line in all crates
            // so every item and body span line/column compares 1-to-1.
            let src = format!(
                "//! Diagnostic parity probe crate.\n\
                 #![warn(missing_docs, dead_code, unused_variables, unused_mut, unused_parens, unreachable_code, unused_attributes, unused_doc_comments)]\n\
                 {preamble}{macro_path} {{\n{body}\n}}\n"
            );
            write_file(&root.join(pkg).join("src").join("lib.rs"), &src)?;
        }

        let target_dir = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| manifest_dir.join("target"), PathBuf::from)
            .join("verus-parity-diag");

        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(cargo)
            .args(["check", "--workspace", "--message-format=json", "--offline"])
            .arg("--manifest-path")
            .arg(root.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("CARGO_INCREMENTAL")
            .env_remove("LLVM_PROFILE_FILE")
            .env_remove("RUSTC_WRAPPER")
            .output()
            .map_err(|e| format!("spawn cargo check: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(format!("probe cargo check failed:\nstderr:\n{stderr}\nstdout:\n{stdout}"));
        }

        Ok(parse_probe_diagnostics(
            &String::from_utf8_lossy(&output.stdout),
            &verin_pkg,
            &plain_pkg,
            &native_pkg,
        ))
    }

    fn parse_probe_diagnostics(
        stdout: &str,
        verin_pkg: &str,
        plain_pkg: &str,
        native_pkg: &str,
    ) -> ProbeDiagnostics {
        let mut by_pkg: BTreeMap<String, Vec<DiagEntry>> = BTreeMap::new();
        for line in stdout.lines() {
            let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if val.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-message") {
                continue;
            }
            let Some(pkg) = val
                .pointer("/target/name")
                .and_then(serde_json::Value::as_str)
                .filter(|name| *name == verin_pkg || *name == plain_pkg || *name == native_pkg)
            else {
                continue;
            };
            let Some(msg) = val.get("message") else {
                continue;
            };
            let Some(code) = msg.pointer("/code/code").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let level =
                msg.get("level").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
            let message = msg
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let primary =
                msg.get("spans").and_then(serde_json::Value::as_array).and_then(|spans| {
                    spans
                        .iter()
                        .find(|s| {
                            s.get("is_primary").and_then(serde_json::Value::as_bool) == Some(true)
                        })
                        .or_else(|| spans.first())
                });
            let (line_start, col_start, line_end, col_end) = primary.map_or((0, 0, 0, 0), |s| {
                (
                    s.get("line_start").and_then(serde_json::Value::as_u64).unwrap_or(0),
                    s.get("column_start").and_then(serde_json::Value::as_u64).unwrap_or(0),
                    s.get("line_end").and_then(serde_json::Value::as_u64).unwrap_or(0),
                    s.get("column_end").and_then(serde_json::Value::as_u64).unwrap_or(0),
                )
            });
            by_pkg.entry(pkg.to_owned()).or_default().push(DiagEntry {
                level,
                code: code.to_owned(),
                line_start,
                col_start,
                line_end,
                col_end,
                message,
            });
        }

        let mut verin = by_pkg.remove(verin_pkg).unwrap_or_default();
        let mut verin_plain = by_pkg.remove(plain_pkg).unwrap_or_default();
        let mut native = by_pkg.remove(native_pkg).unwrap_or_default();
        verin.sort();
        verin_plain.sort();
        native.sort();
        ProbeDiagnostics { verin, verin_plain, native }
    }

    #[test]
    fn item_and_body_warnings_match_native_verus() -> Result<(), String> {
        let body = r"
fn dead_fn() -> u64 { 1 }
struct DeadStruct { a: u64 }
struct DeadTuple(u64);
struct DeadUnit;
enum DeadEnum { A, B }
const DEAD_CONST: u64 = 3;
type DeadAlias = u64;

#[expect(dead_code)]
fn expected_dead_fn() -> u64 { 1 }

/// Documented host with both an unexpected dead method and an expected dead method.
pub struct MethodHost;
impl MethodHost {
    fn dead_method(&self) -> u64 { 1 }

    #[expect(dead_code)]
    fn expected_dead_method(&self) -> u64 { 1 }
}

pub fn undoc_fn() -> u64 {
    let mut unused_var = (1u64);
    return 1;
    let _after = 2u64;
}
pub struct UndocStruct {
    pub a: u64,
}
pub struct UndocTuple(pub u64);
pub enum UndocEnum {
    Unit,
    Tuple(u64),
    Braced { x: u64 },
}
pub const UNDOC_CONST: u64 = 7;
pub type UndocAlias = u64;
";
        let ProbeDiagnostics { verin, verin_plain, native } =
            collect_diagnostics("item_body", body)?;
        assert_eq!(verin, native, "diagnostics diverged between verin::verus! and native verus!");
        assert_eq!(
            verin_plain, native,
            "diagnostics diverged between plain verin::verus! and native verus!"
        );

        // Guard against both sides silently dropping diagnostics.
        for expected_dead in [
            "function `dead_fn` is never used",
            "method `dead_method` is never used",
            "struct `DeadStruct` is never constructed",
            "struct `DeadTuple` is never constructed",
            "struct `DeadUnit` is never constructed",
            "enum `DeadEnum` is never used",
            "constant `DEAD_CONST` is never used",
            "type alias `DeadAlias` is never used",
        ] {
            assert!(
                verin.iter().any(|d| d.code == "dead_code" && d.message == expected_dead),
                "missing expected dead_code diagnostic `{expected_dead}` in {verin:#?}"
            );
        }
        assert!(
            !verin.iter().any(|d| d.code == "unfulfilled_lint_expectations"),
            "unexpected unfulfilled lint expectation in {verin:#?}"
        );

        // Verify missing_docs diagnostics exist and point at the items (line > 6),
        // never at the macro invocation line (line 5).
        let missing_docs: Vec<&DiagEntry> =
            verin.iter().filter(|d| d.code == "missing_docs").collect();
        assert!(
            missing_docs.len() >= 10,
            "expected missing_docs for all undocumented public items/fields/variants, got {missing_docs:#?}"
        );
        for d in &missing_docs {
            assert!(d.line_start > 6, "missing_docs pointed at macro call instead of item: {d:?}");
        }

        for expected_lint in ["unused_variables", "unused_mut", "unused_parens", "unreachable_code"]
        {
            assert!(
                verin.iter().any(|d| d.code == expected_lint),
                "missing expected body lint `{expected_lint}` in {verin:#?}"
            );
        }
        Ok(())
    }

    #[test]
    fn exec_body_attribute_lints_match_native_verus() -> Result<(), String> {
        let body = r#"
/// Cold on an expression.
pub fn cold_expr() -> u64 { let a: u64 = 15; #[cold] a }

/// Doc comment on a let binding.
pub fn doc_let() -> u64 { #[doc = "x"] let a: u64 = 9; a }

/// Conditional doc comment on a let binding.
pub fn cfg_doc_let() -> u64 { #[cfg_attr(all(), doc = "y")] let a: u64 = 9; a }

/// must_use on a match arm.
pub fn must_use_arm() -> u64 { match 1u64 { #[must_use] 0 => 0, _ => 11 } }

/// deprecated on a statement and inline on a match arm.
pub fn stmt_and_arm_attrs() -> u64 {
    let a: u64 = 1;
    #[deprecated] { let _ = a; }
    match a { #[inline] 0 => 0, _ => a }
}
"#;
        let ProbeDiagnostics { verin, verin_plain, native } =
            collect_diagnostics("exec_attr", body)?;
        assert_eq!(verin, native, "diagnostics diverged between verin::verus! and native verus!");
        assert_eq!(
            verin_plain, native,
            "diagnostics diverged between plain verin::verus! and native verus!"
        );
        for expected_lint in ["unused_doc_comments", "unused_attributes"] {
            assert!(
                verin.iter().any(|d| d.code == expected_lint),
                "missing expected body lint `{expected_lint}` in {verin:#?}"
            );
        }
        for expected_msg in [
            "the `cold` attribute cannot be used on expressions",
            "the `must_use` attribute cannot be used on match arms",
            "the `deprecated` attribute cannot be used on expressions",
            "the `inline` attribute cannot be used on match arms",
            "unused doc comment",
        ] {
            assert!(
                verin.iter().any(|d| d.message == expected_msg),
                "missing expected body-attribute diagnostic `{expected_msg}` in {verin:#?}"
            );
        }
        Ok(())
    }

    #[test]
    fn expect_dead_code_builds_clean_under_deny_warnings() -> Result<(), String> {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let unique = format!(
            "verin_expect_dead_code_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        );
        let root = std::env::temp_dir().join(unique);
        let _guard = TempDirGuard(root.clone());

        let verin_path = manifest_dir.to_string_lossy().replace('\\', "/");
        write_file(
            &root.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\nmembers = [\"verin_expect_verus\", \"verin_expect_plain\", \"native_expect_verus\"]\n",
        )?;
        std::fs::copy(manifest_dir.join("Cargo.lock"), root.join("Cargo.lock"))
            .map_err(|e| format!("copy Cargo.lock: {e}"))?;

        let body = r"
#[expect(dead_code)]
fn helper() -> u64 { 1 }

/// Documented host struct so only its unused method triggers `dead_code`.
pub struct Holder;
impl Holder {
    #[expect(dead_code)]
    fn method(&self) -> u64 { 1 }
}

#[expect(dead_code)]
struct UnusedStruct { a: u64 }

#[expect(dead_code)]
enum UnusedEnum { A }

#[expect(dead_code)]
const UNUSED_CONST: u64 = 1;
";

        for (pkg, dep_spec, preamble, macro_path) in [
            (
                "verin_expect_verus",
                format!("verin = {{ path = \"{verin_path}\", features = [\"verus\"] }}"),
                "#[allow(unused_imports)]\nuse ::verin::__private::vstd::prelude::*;\n",
                "::verin::verus!",
            ),
            (
                "verin_expect_plain",
                format!("verin = {{ path = \"{verin_path}\", default-features = false }}"),
                "",
                "::verin::verus!",
            ),
            (
                "native_expect_verus",
                format!("verin = {{ path = \"{verin_path}\", features = [\"verus\"] }}"),
                "#[allow(unused_imports)]\nuse ::verin::__private::vstd::prelude::*;\n",
                "::verin::__private::verus!",
            ),
        ] {
            write_file(
                &root.join(pkg).join("Cargo.toml"),
                &format!(
                    "[package]\nname = \"{pkg}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
                     [dependencies]\n{dep_spec}\n"
                ),
            )?;
            let src = format!(
                "//! Probe crate for `#[expect(dead_code)]` under `#![deny(warnings)]`.\n\
                 #![deny(warnings)]\n\
                 {preamble}{macro_path} {{\n{body}\n}}\n"
            );
            write_file(&root.join(pkg).join("src").join("lib.rs"), &src)?;
        }

        let target_dir = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| manifest_dir.join("target"), PathBuf::from)
            .join("verus-parity-diag");

        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(cargo)
            .args(["check", "--workspace", "--offline"])
            .arg("--manifest-path")
            .arg(root.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("CARGO_INCREMENTAL")
            .env_remove("LLVM_PROFILE_FILE")
            .env_remove("RUSTC_WRAPPER")
            .output()
            .map_err(|e| format!("spawn cargo check: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(format!(
                "expect(dead_code) probe failed under deny(warnings):\nstderr:\n{stderr}\nstdout:\n{stdout}"
            ));
        }
        Ok(())
    }
}

mod shadowed_scalar_distinct_vec {
    use core::cmp::Ordering;
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct BadOrd {
        a: core::primitive::u8,
        b: core::primitive::u8,
    }

    impl Ord for BadOrd {
        fn cmp(&self, other: &Self) -> Ordering {
            self.a.cmp(&other.a)
        }
    }

    impl PartialOrd for BadOrd {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    impl verin::Value for BadOrd {}

    #[allow(non_camel_case_types)]
    type u8 = BadOrd;

    #[verin::domain(distinct, no_serde, no_schemars, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ShadowedDistinct(Vec<u8>);

    #[verin::domain(len(1..=4), distinct, no_serde, no_schemars, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ShadowedLenDistinct(Vec<u8>);

    #[test]
    fn witnesses_ord_eq_disagreement_and_rejects_shadowed_primitive_guard() {
        let first = BadOrd { a: 1, b: 0 };
        let second = BadOrd { a: 1, b: 1 };
        assert_ne!(first, second);
        assert_eq!(first.cmp(&second), Ordering::Equal);

        // Plain `Distinct` checks duplicates via `BTreeSet` (`Ord`), so `try_new`
        // rejects two values that are unequal under `==`.
        assert_eq!(
            ShadowedDistinct::try_new(vec![first, second]),
            Err(ShadowedDistinctError::Duplicate { index: 1 })
        );
        assert_eq!(
            ShadowedLenDistinct::try_new(vec![first, second]),
            Err(ShadowedLenDistinctError::Duplicate { index: 1 })
        );

        // The sealed HRTB `VerusDistinctEq` bound emitted by `emit_vec_verus` on
        // `try_new` and `try_push` allows unrelated declarations while rejecting
        // calls on shadowed scalar aliases at compile time.
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let mut child = Command::new(rustc)
            .args(["--edition=2024", "--crate-type=lib", "--emit=metadata", "-o", "/dev/null", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn rustc");
        child
            .stdin
            .as_mut()
            .expect("piped stdin")
            .write_all(
                b"mod sealed { pub trait Sealed {} }\n\
                  pub trait VerusDistinctEq: sealed::Sealed {}\n\
                  impl sealed::Sealed for ::core::primitive::u8 {}\n\
                  impl VerusDistinctEq for ::core::primitive::u8 {}\n\
                  pub struct BadOrd;\n\
                  #[allow(non_camel_case_types)]\n\
                  type u8 = BadOrd;\n\
                  pub struct Set(Vec<u8>);\n\
                  impl Set {\n\
                      pub fn try_new(raw: Vec<u8>) -> Self\n\
                      where\n\
                          for<'a> u8: VerusDistinctEq,\n\
                      {\n\
                          Self(raw)\n\
                      }\n\
                  }\n\
                  pub fn call() -> Set { Set::try_new(vec![BadOrd]) }\n",
            )
            .expect("write probe");
        let output = child.wait_with_output().expect("wait rustc");
        assert!(!output.status.success(), "expected shadowed scalar try_new to fail compilation");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("E0277")
                && stderr.contains("BadOrd")
                && stderr.contains("VerusDistinctEq"),
            "expected VerusDistinctEq bound error against BadOrd, got:\n{stderr}"
        );
    }
}
