//! `assert_float_suffix_carrier` must reject mismatched float carriers and
//! non-float carriers at compile time.

const _: () = verin::__private::assert_float_suffix_carrier::<f64, f32>();
const _: () = verin::__private::assert_float_suffix_carrier::<f32, f64>();
const _: () = verin::__private::assert_float_suffix_carrier::<u8, f32>();

fn main() {}
