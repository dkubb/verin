//! `assert_int_suffix_carrier` must reject mismatched integer, `NonZero*`,
//! and non-integer carriers at compile time.

use core::num::NonZeroU16;

const _: () = verin::__private::assert_int_suffix_carrier::<u16, u8>();
const _: () = verin::__private::assert_int_suffix_carrier::<NonZeroU16, u8>();
const _: () = verin::__private::assert_int_suffix_carrier::<i32, i64>();
const _: () = verin::__private::assert_int_suffix_carrier::<f64, u8>();

fn main() {}
