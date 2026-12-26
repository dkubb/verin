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
                        if i == 1 && c_ret(true) == 7 && c_body(0..) == 7 {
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
                        if n == 1 && c_struct(Rec { a: 7 }) == 7 {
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
