// Even in the owner's module, a caller cannot opt into widening.
include!("reject_undeclared_widen.rs");

impl __verin_widen_seal_amount::Sealed for Other {}
impl __VerinWidenTargetForAmount for Other {}
