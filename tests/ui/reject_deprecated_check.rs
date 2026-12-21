#![deny(deprecated)]

#[verin::model]
#[verin::check(Order, "must rise", exec = Self::rises)]
#[derive(Debug, Clone, Copy)]
pub struct Plain {
    low: u8,
    high: u8,
}

impl Plain {
    #[deprecated(note = "plain")]
    const fn rises(low: &u8, high: &u8) -> bool {
        *low < *high
    }
}

#[verin::model]
#[verin::check(Order, "must rise", exec = Self::rises)]
#[derive(Debug, Clone, Copy)]
pub struct Direct {
    #[deprecated]
    low: u8,
    high: u8,
}

impl Direct {
    #[deprecated(note = "beside a deprecated field")]
    const fn rises(low: &u8, high: &u8) -> bool {
        *low < *high
    }
}

#[verin::model]
#[verin::check(Order, "must rise", exec = Self::rises)]
#[derive(Debug, Clone, Copy)]
pub struct Inactive {
    #[cfg_attr(any(), deprecated)]
    low: u8,
    high: u8,
}

impl Inactive {
    #[deprecated(note = "beside an inactive deprecation")]
    const fn rises(low: &u8, high: &u8) -> bool {
        *low < *high
    }
}

#[verin::model]
#[verin::check(Order, "must rise", exec = Self::rises)]
#[derive(Debug, Clone, Copy)]
pub struct Allowed {
    #[allow(deprecated)]
    low: u8,
    high: u8,
}

impl Allowed {
    #[deprecated(note = "beside an allowance")]
    const fn rises(low: &u8, high: &u8) -> bool {
        *low < *high
    }
}

fn main() {}
