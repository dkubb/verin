#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    verin_to_rust_tests::fuzz_step(data);
});
