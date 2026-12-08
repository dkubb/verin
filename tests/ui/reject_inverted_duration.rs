use core::time::Duration;

#[verin::domain(30s..=250ms)]
#[derive(Debug, Clone, Copy)]
pub struct InvertedBackoff(Duration);

fn main() {}
