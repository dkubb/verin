//! Compile-fail UI tests verifying interior-mutability rejection, phase
//! separation (`Normalize` vs `Predicate`), and custom diagnostics.

#[test]
fn compile_fail_guards() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
    t.pass("tests/ui/pass/*.rs");
}
