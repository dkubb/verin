//! Hand-written `impl verin::Value` is rejected by `ValueSeal` so
//! interior-mutable carriers cannot enter validated domains.

use core::cell::RefCell;

struct InteriorMut(pub RefCell<u8>);

impl verin::Value for InteriorMut {}

fn main() {}
