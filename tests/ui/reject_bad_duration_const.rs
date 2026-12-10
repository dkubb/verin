#[verin::domain(250ms..=30s)]
#[derive(Debug, Clone, Copy)]
pub struct RetryBackoff(::core::time::Duration);

fn main() {
    let _ = RetryBackoff::const_from_secs::<31>();
}
