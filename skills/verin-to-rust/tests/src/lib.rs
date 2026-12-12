//! Differential equivalence oracle comparing `verin` reference types against
//! standalone idiomatic Rust types following `skills/verin-to-rust/SKILL.md`.
//!
//! Shared by both `tests/differential_proptest.rs` (targeted known-good,
//! known-bad, and random property tests) and `fuzz/` (coverage-guided
//! `libFuzzer` fuzzing over arbitrary byte streams).

#![forbid(unsafe_code)]

use arbitrary::{Arbitrary, Unstructured};

/// Reference implementations using `verin`.
pub mod verin_ref {
    /// Percentage discount in `0..=100`.
    #[verin::domain(..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct DiscountRate(u8);

    /// TCP port in `1..=65535`.
    #[verin::domain(1..=65535)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Port(u16);

    /// Unprivileged TCP port in `1024..=65535` widening into [`Port`].
    #[verin::domain(1024..=65535, widens_to(Port))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct UserPort(u16);

    /// Normalized 2..=3 char ASCII uppercase/digit carrier code with borrowed view.
    #[verin::domain(
        normalize(trim, ascii_uppercase),
        chars(2..=3),
        each_char(ascii_uppercase | ascii_digit),
        borrowed = CarrierCodeRef
    )]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct CarrierCode(String);

    /// Git SHA-1 (40) or SHA-256 (64) lowercase hex object ID.
    #[verin::domain(bytes(40 | 64), each_char(ascii_hexdigit_lower))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct GitTreeId(String);

    /// Traversal-free normal relative path.
    #[verin::domain(normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct SourcePath(String);

    /// Closed set of fare tiers.
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum FareTier {
        /// Economy cabin.
        #[verin(wire = "economy")]
        Economy,
        /// Business cabin.
        #[verin(wire = "business")]
        Business,
        /// First cabin.
        #[verin(wire = "first")]
        First,
    }

    /// Bounded line-item record.
    #[derive(Debug, Clone, PartialEq, Eq, verin::Value, serde::Serialize, serde::Deserialize)]
    pub struct LineItem {
        /// Item SKU identifier.
        pub sku: u16,
        /// Quantity.
        pub qty: u16,
    }

    impl LineItem {
        /// Distinct key accessor.
        #[must_use]
        pub const fn sku(&self) -> &u16 {
            &self.sku
        }
    }

    /// Bounded non-empty unique collection of 1..=8 line items.
    #[verin::domain(len(1..=8), distinct_by(LineItem::sku), no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct OrderLines(Vec<LineItem>);

    /// Half-open byte span with `start < end`.
    #[verin::model]
    #[verin::check(EmptyOrInverted, "start must be < end", exec = Self::is_nonempty)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct EditSpan {
        start: usize,
        end: usize,
    }

    impl EditSpan {
        #[allow(clippy::trivially_copy_pass_by_ref)]
        const fn is_nonempty(start: &usize, end: &usize) -> bool {
            *start < *end
        }
    }
}

/// Standalone idiomatic zero-`verin` Rust implementations following
/// `skills/verin-to-rust/SKILL.md`.
pub mod standalone {
    use core::fmt::{self, Display, Formatter};
    use core::num::NonZeroU16;
    use serde::de::{self, MapAccess, SeqAccess, Visitor};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    // --- 1. Bounded integers + NonZeroU16 + widening ---

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(try_from = "u8", into = "u8")]
    #[repr(transparent)]
    pub struct DiscountRate(u8);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum DiscountRateError {
        AboveMax { value: u8 },
    }

    impl Display for DiscountRateError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::AboveMax { value } => write!(f, "discount rate {value} exceeds 100"),
            }
        }
    }

    impl core::error::Error for DiscountRateError {}

    impl DiscountRate {
        pub const MAX: u8 = 100;

        /// Validate `raw <= 100`.
        ///
        /// # Errors
        ///
        /// Returns [`DiscountRateError::AboveMax`] when `raw > 100`.
        #[inline]
        pub const fn try_new(raw: u8) -> Result<Self, DiscountRateError> {
            if raw > Self::MAX {
                Err(DiscountRateError::AboveMax { value: raw })
            } else {
                Ok(Self(raw))
            }
        }

        #[inline]
        #[must_use]
        pub const fn get(self) -> u8 {
            self.0
        }
    }

    impl TryFrom<u8> for DiscountRate {
        type Error = DiscountRateError;
        fn try_from(raw: u8) -> Result<Self, Self::Error> {
            Self::try_new(raw)
        }
    }

    impl From<DiscountRate> for u8 {
        fn from(value: DiscountRate) -> Self {
            value.get()
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(try_from = "u16", into = "u16")]
    #[repr(transparent)]
    pub struct Port(NonZeroU16);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum PortError {
        Zero,
    }

    impl Display for PortError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::Zero => f.write_str("port must be non-zero"),
            }
        }
    }

    impl core::error::Error for PortError {}

    impl Port {
        pub const MIN: NonZeroU16 = NonZeroU16::MIN;
        pub const MAX: NonZeroU16 = NonZeroU16::MAX;

        /// Validate `raw >= 1`.
        ///
        /// # Errors
        ///
        /// Returns [`PortError::Zero`] when `raw == 0`.
        #[inline]
        pub const fn try_new(raw: u16) -> Result<Self, PortError> {
            match NonZeroU16::new(raw) {
                Some(nz) => Ok(Self(nz)),
                None => Err(PortError::Zero),
            }
        }

        #[inline]
        #[must_use]
        pub const fn get(self) -> u16 {
            self.0.get()
        }
    }

    impl TryFrom<u16> for Port {
        type Error = PortError;
        fn try_from(raw: u16) -> Result<Self, Self::Error> {
            Self::try_new(raw)
        }
    }

    impl From<Port> for u16 {
        fn from(value: Port) -> Self {
            value.get()
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(try_from = "u16", into = "u16")]
    #[repr(transparent)]
    pub struct UserPort(NonZeroU16);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum UserPortError {
        BelowMin { value: u16 },
    }

    impl Display for UserPortError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::BelowMin { value } => write!(f, "user port {value} is below 1024"),
            }
        }
    }

    impl core::error::Error for UserPortError {}

    impl UserPort {
        pub const MIN: u16 = 1024;
        pub const MAX: u16 = u16::MAX;

        /// Validate `raw >= 1024`.
        ///
        /// # Errors
        ///
        /// Returns [`UserPortError::BelowMin`] when `raw < 1024`.
        #[inline]
        pub const fn try_new(raw: u16) -> Result<Self, UserPortError> {
            match NonZeroU16::new(raw) {
                Some(nz) if nz.get() >= Self::MIN => Ok(Self(nz)),
                _ => Err(UserPortError::BelowMin { value: raw }),
            }
        }

        #[inline]
        #[must_use]
        pub const fn get(self) -> u16 {
            self.0.get()
        }
    }

    impl TryFrom<u16> for UserPort {
        type Error = UserPortError;
        fn try_from(raw: u16) -> Result<Self, Self::Error> {
            Self::try_new(raw)
        }
    }

    impl From<UserPort> for u16 {
        fn from(value: UserPort) -> Self {
            value.get()
        }
    }

    impl From<UserPort> for Port {
        #[inline]
        fn from(port: UserPort) -> Self {
            const {
                assert!(UserPort::MIN >= Port::MIN.get() && UserPort::MAX == Port::MAX.get());
            }
            Self(port.0)
        }
    }

    // --- 2a. Normalized string + borrowed view + DoS-capped serde ---

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
    #[serde(transparent)]
    #[repr(transparent)]
    pub struct CarrierCode(String);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[repr(transparent)]
    pub struct CarrierCodeRef<'a>(&'a str);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum CarrierCodeError {
        CharLen { actual: usize },
        InvalidChar { byte_offset: usize, ch: char },
    }

    impl Display for CarrierCodeError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::CharLen { actual } => write!(f, "carrier code length {actual} not in 2..=3"),
                Self::InvalidChar { byte_offset, ch } => {
                    write!(f, "invalid character {ch:?} at byte offset {byte_offset}")
                }
            }
        }
    }

    impl core::error::Error for CarrierCodeError {}

    fn validate_carrier_code(s: &str) -> Result<(), CarrierCodeError> {
        let actual = s.chars().count();
        if !(2..=3).contains(&actual) {
            return Err(CarrierCodeError::CharLen { actual });
        }
        if let Some((byte_offset, ch)) =
            s.char_indices().find(|&(_, c)| !(c.is_ascii_uppercase() || c.is_ascii_digit()))
        {
            return Err(CarrierCodeError::InvalidChar { byte_offset, ch });
        }
        Ok(())
    }

    impl CarrierCode {
        const MAX_CHARS: usize = 3;
        const INGRESS_CAP_CHARS: usize = Self::MAX_CHARS + 64;

        /// Normalize (`trim` + ASCII uppercase) and validate.
        ///
        /// # Errors
        ///
        /// Returns [`CarrierCodeError`] on length or character violations.
        pub fn try_new(raw: &str) -> Result<Self, CarrierCodeError> {
            let canonical = raw.trim().to_ascii_uppercase();
            validate_carrier_code(&canonical)?;
            Ok(Self(canonical))
        }

        #[inline]
        #[must_use]
        pub fn as_str(&self) -> &str {
            &self.0
        }

        #[inline]
        #[must_use]
        pub fn as_domain_ref(&self) -> CarrierCodeRef<'_> {
            CarrierCodeRef(&self.0)
        }
    }

    impl<'a> CarrierCodeRef<'a> {
        /// Strict zero-allocation validation without normalization.
        ///
        /// # Errors
        ///
        /// Returns [`CarrierCodeError`] on length or character violations.
        pub fn try_new(raw: &'a str) -> Result<Self, CarrierCodeError> {
            validate_carrier_code(raw)?;
            Ok(Self(raw))
        }

        #[inline]
        #[must_use]
        pub const fn as_str(&self) -> &'a str {
            self.0
        }
    }

    impl<'de> Deserialize<'de> for CarrierCode {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct CodeVisitor;
            impl Visitor<'_> for CodeVisitor {
                type Value = CarrierCode;
                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("a bounded carrier code string")
                }
                fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                    if v.len() > CarrierCode::INGRESS_CAP_CHARS * 4
                        || v.chars().count() > CarrierCode::INGRESS_CAP_CHARS
                    {
                        return Err(E::custom("carrier code exceeds ingress cap"));
                    }
                    CarrierCode::try_new(v).map_err(E::custom)
                }
            }
            deserializer.deserialize_str(CodeVisitor)
        }
    }

    // --- 2b. State-space minimized binary enum for GitTreeId (0 invalid bit patterns!) ---

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum GitTreeId {
        Sha1([u8; 20]),
        Sha256([u8; 32]),
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum GitTreeIdError {
        ByteLen { actual: usize },
        InvalidChar { byte_offset: usize, ch: char },
    }

    impl Display for GitTreeIdError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::ByteLen { actual } => write!(f, "Git tree ID byte length {actual} != 40|64"),
                Self::InvalidChar { byte_offset, ch } => {
                    write!(f, "invalid hex character {ch:?} at byte offset {byte_offset}")
                }
            }
        }
    }

    impl core::error::Error for GitTreeIdError {}

    fn hex_nibble_lower(ch: char) -> Option<u8> {
        match u8::try_from(ch).ok()? {
            b'0'..=b'9' => Some(u8::try_from(ch).ok()? - b'0'),
            b'a'..=b'f' => Some(u8::try_from(ch).ok()? - b'a' + 10),
            _ => None,
        }
    }

    fn decode_hex_slice(raw: &str, out: &mut [u8]) -> Result<(), GitTreeIdError> {
        let mut iter = raw.char_indices();
        for slot in out.iter_mut() {
            let Some((hi_off, hi_ch)) = iter.next() else {
                return Err(GitTreeIdError::ByteLen { actual: raw.len() });
            };
            let Some(hi) = hex_nibble_lower(hi_ch) else {
                return Err(GitTreeIdError::InvalidChar { byte_offset: hi_off, ch: hi_ch });
            };
            let Some((lo_off, lo_ch)) = iter.next() else {
                return Err(GitTreeIdError::ByteLen { actual: raw.len() });
            };
            let Some(lo) = hex_nibble_lower(lo_ch) else {
                return Err(GitTreeIdError::InvalidChar { byte_offset: lo_off, ch: lo_ch });
            };
            *slot = (hi << 4) | lo;
        }
        Ok(())
    }

    impl GitTreeId {
        /// Parse a 40-byte SHA-1 or 64-byte SHA-256 lowercase hex digest into
        /// fixed-width bytes (zero invalid in-memory states).
        ///
        /// # Errors
        ///
        /// Returns [`GitTreeIdError`] on invalid length or non-lowercase-hex char.
        pub fn try_new(raw: &str) -> Result<Self, GitTreeIdError> {
            match raw.len() {
                40 => {
                    let mut bytes = [0u8; 20];
                    decode_hex_slice(raw, &mut bytes)?;
                    Ok(Self::Sha1(bytes))
                }
                64 => {
                    let mut bytes = [0u8; 32];
                    decode_hex_slice(raw, &mut bytes)?;
                    Ok(Self::Sha256(bytes))
                }
                actual => Err(GitTreeIdError::ByteLen { actual }),
            }
        }
    }

    impl Display for GitTreeId {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            let slice: &[u8] = match self {
                Self::Sha1(b) => b,
                Self::Sha256(b) => b,
            };
            for &byte in slice {
                write!(f, "{byte:02x}")?;
            }
            Ok(())
        }
    }

    impl Serialize for GitTreeId {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.collect_str(self)
        }
    }

    impl<'de> Deserialize<'de> for GitTreeId {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct OidVisitor;
            impl Visitor<'_> for OidVisitor {
                type Value = GitTreeId;
                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("a 40- or 64-byte lowercase hex Git object ID")
                }
                fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                    if v.len() > 64 {
                        return Err(E::custom("Git object ID exceeds 64-byte ingress cap"));
                    }
                    GitTreeId::try_new(v).map_err(E::custom)
                }
            }
            deserializer.deserialize_str(OidVisitor)
        }
    }

    // --- 2c. Normal relative path ---

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(try_from = "String", into = "String")]
    #[repr(transparent)]
    pub struct SourcePath(String);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum SourcePathError {
        Empty,
        ForbiddenByte { byte_offset: usize, byte: u8 },
        AbsoluteRoot,
        EmptySegment,
        CurrentSegment,
        ParentSegment,
    }

    impl Display for SourcePathError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::Empty => f.write_str("path must not be empty"),
                Self::ForbiddenByte { byte_offset, byte } => {
                    write!(f, "forbidden byte 0x{byte:02x} at offset {byte_offset}")
                }
                Self::AbsoluteRoot => f.write_str("path must be relative"),
                Self::EmptySegment => f.write_str("path contains an empty segment"),
                Self::CurrentSegment => f.write_str("path contains a `.` segment"),
                Self::ParentSegment => f.write_str("path contains a `..` segment"),
            }
        }
    }

    impl core::error::Error for SourcePathError {}

    impl SourcePath {
        /// Validate a traversal-free normalized relative path.
        ///
        /// # Errors
        ///
        /// Returns [`SourcePathError`] on empty, absolute, traversal, or control bytes.
        pub fn try_new(raw: String) -> Result<Self, SourcePathError> {
            let bytes = raw.as_bytes();
            if bytes.is_empty() {
                return Err(SourcePathError::Empty);
            }
            for (byte_offset, &byte) in bytes.iter().enumerate() {
                if byte == b'\\' || byte < 0x20 || byte == 0x7F {
                    return Err(SourcePathError::ForbiddenByte { byte_offset, byte });
                }
            }
            if bytes[0] == b'/'
                || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
            {
                return Err(SourcePathError::AbsoluteRoot);
            }
            for segment in raw.split('/') {
                match segment {
                    "" => return Err(SourcePathError::EmptySegment),
                    "." => return Err(SourcePathError::CurrentSegment),
                    ".." => return Err(SourcePathError::ParentSegment),
                    _ => {}
                }
            }
            Ok(Self(raw))
        }

        #[inline]
        #[must_use]
        pub fn as_str(&self) -> &str {
            &self.0
        }
    }

    impl TryFrom<String> for SourcePath {
        type Error = SourcePathError;
        fn try_from(raw: String) -> Result<Self, Self::Error> {
            Self::try_new(raw)
        }
    }

    impl From<SourcePath> for String {
        fn from(value: SourcePath) -> Self {
            value.0
        }
    }

    // --- 3. Closed set + named-field TotalMap replacement ---

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum FareTier {
        Economy,
        Business,
        First,
    }

    impl Serialize for FareTier {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let wire = match self {
                Self::Economy => "economy",
                Self::Business => "business",
                Self::First => "first",
            };
            serializer.serialize_str(wire)
        }
    }

    impl<'de> Deserialize<'de> for FareTier {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            const MAX_WIRE_BYTES: usize = "business".len();

            struct FareTierVisitor;

            impl Visitor<'_> for FareTierVisitor {
                type Value = FareTier;

                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("a FareTier wire string (`economy`, `business`, or `first`)")
                }

                fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                    if v.len() > MAX_WIRE_BYTES {
                        return Err(E::custom("fare tier wire value exceeds ingress cap"));
                    }
                    match v {
                        "economy" => Ok(FareTier::Economy),
                        "business" => Ok(FareTier::Business),
                        "first" => Ok(FareTier::First),
                        other => Err(E::unknown_variant(other, &["economy", "business", "first"])),
                    }
                }
            }

            deserializer.deserialize_str(FareTierVisitor)
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FareTable {
        pub economy: u32,
        pub business: u32,
        pub first: u32,
    }

    impl FareTable {
        #[inline]
        #[must_use]
        pub const fn get(&self, tier: FareTier) -> u32 {
            match tier {
                FareTier::Economy => self.economy,
                FareTier::Business => self.business,
                FareTier::First => self.first,
            }
        }
    }

    // --- 4. Structural non-empty unique bounded collection ---

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LineItem {
        pub sku: u16,
        pub qty: u16,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OrderLines {
        first: LineItem,
        rest: Vec<LineItem>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum OrderLinesError {
        Len { actual: usize },
        Duplicate { index: usize },
    }

    impl Display for OrderLinesError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::Len { actual } => write!(f, "order line count {actual} not in 1..=8"),
                Self::Duplicate { index } => write!(f, "duplicate SKU at index {index}"),
            }
        }
    }

    impl core::error::Error for OrderLinesError {}

    impl OrderLines {
        pub const MAX_ITEMS: usize = 8;

        /// Validate `1 <= raw.len() <= 8` and distinct `sku` values.
        ///
        /// # Errors
        ///
        /// Returns [`OrderLinesError`] on length or duplicate SKU violation.
        pub fn try_new(raw: Vec<LineItem>) -> Result<Self, OrderLinesError> {
            let actual = raw.len();
            if !(1..=Self::MAX_ITEMS).contains(&actual) {
                return Err(OrderLinesError::Len { actual });
            }
            for i in 1..actual {
                if raw[..i].iter().any(|prev| prev.sku == raw[i].sku) {
                    return Err(OrderLinesError::Duplicate { index: i });
                }
            }
            let mut iter = raw.into_iter();
            let first = iter.next().ok_or(OrderLinesError::Len { actual: 0 })?;
            Ok(Self { first, rest: iter.collect() })
        }

        #[inline]
        #[must_use]
        pub const fn first(&self) -> &LineItem {
            &self.first
        }

        #[inline]
        #[must_use]
        pub fn last(&self) -> &LineItem {
            self.rest.last().unwrap_or(&self.first)
        }

        #[inline]
        #[must_use]
        pub fn len(&self) -> usize {
            1 + self.rest.len()
        }

        /// Never empty by construction.
        #[inline]
        #[must_use]
        pub const fn is_empty(&self) -> bool {
            false
        }

        /// Iterate over every line item in declaration order.
        #[inline]
        pub fn iter(&self) -> impl Iterator<Item = &LineItem> {
            core::iter::once(&self.first).chain(self.rest.iter())
        }
    }

    impl Serialize for OrderLines {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeSeq;
            let mut seq = serializer.serialize_seq(Some(self.len()))?;
            seq.serialize_element(&self.first)?;
            for item in &self.rest {
                seq.serialize_element(item)?;
            }
            seq.end()
        }
    }

    impl<'de> Deserialize<'de> for OrderLines {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct LinesVisitor;
            impl<'de> Visitor<'de> for LinesVisitor {
                type Value = OrderLines;
                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("a sequence of 1..=8 line items with distinct SKUs")
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut items = Vec::with_capacity(
                        seq.size_hint().unwrap_or(0).min(OrderLines::MAX_ITEMS).min(64),
                    );
                    while items.len() < OrderLines::MAX_ITEMS {
                        match seq.next_element::<LineItem>()? {
                            Some(item) => items.push(item),
                            None => break,
                        }
                    }
                    if items.len() == OrderLines::MAX_ITEMS
                        && seq.next_element::<de::IgnoredAny>()?.is_some()
                    {
                        return Err(de::Error::custom("order lines exceed 8-item ingress cap"));
                    }
                    OrderLines::try_new(items).map_err(de::Error::custom)
                }
            }
            deserializer.deserialize_seq(LinesVisitor)
        }
    }

    // --- 5. Multi-field model with pre-construction check + strict map-only serde ---

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    pub struct EditSpan {
        start: usize,
        end: usize,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum EditSpanError {
        EmptyOrInverted,
    }

    impl Display for EditSpanError {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            match self {
                Self::EmptyOrInverted => f.write_str("start must be < end"),
            }
        }
    }

    impl core::error::Error for EditSpanError {}

    impl EditSpan {
        /// Validate `start < end` before constructing `Self`.
        ///
        /// # Errors
        ///
        /// Returns [`EditSpanError::EmptyOrInverted`] when `start >= end`.
        #[inline]
        pub const fn try_new(start: usize, end: usize) -> Result<Self, EditSpanError> {
            if start < end { Ok(Self { start, end }) } else { Err(EditSpanError::EmptyOrInverted) }
        }

        #[inline]
        #[must_use]
        pub const fn start(self) -> usize {
            self.start
        }

        #[inline]
        #[must_use]
        pub const fn end(self) -> usize {
            self.end
        }
    }

    impl<'de> Deserialize<'de> for EditSpan {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            const MAX_KEY_BYTES: usize = 64;

            enum Field {
                Start,
                End,
            }

            struct FieldVisitor;

            impl Visitor<'_> for FieldVisitor {
                type Value = Field;

                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("field name `start` or `end`")
                }

                fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                    if v.len() > MAX_KEY_BYTES {
                        return Err(E::custom("field name exceeds 64-byte ingress cap"));
                    }
                    match v {
                        "start" => Ok(Field::Start),
                        "end" => Ok(Field::End),
                        other => Err(E::unknown_field(other, &["start", "end"])),
                    }
                }
            }

            impl<'de> Deserialize<'de> for Field {
                fn deserialize<D2: Deserializer<'de>>(deserializer: D2) -> Result<Self, D2::Error> {
                    deserializer.deserialize_str(FieldVisitor)
                }
            }

            struct SpanVisitor {
                human_readable: bool,
            }

            impl<'de> Visitor<'de> for SpanVisitor {
                type Value = EditSpan;

                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("struct EditSpan")
                }

                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    if self.human_readable {
                        return Err(de::Error::invalid_type(de::Unexpected::Seq, &self));
                    }
                    let start: usize =
                        seq.next_element()?.ok_or_else(|| de::Error::invalid_length(0, &self))?;
                    let end: usize =
                        seq.next_element()?.ok_or_else(|| de::Error::invalid_length(1, &self))?;
                    if seq.next_element::<de::IgnoredAny>()?.is_some() {
                        return Err(de::Error::invalid_length(3, &self));
                    }
                    EditSpan::try_new(start, end).map_err(de::Error::custom)
                }

                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                    let mut start: Option<usize> = None;
                    let mut end: Option<usize> = None;
                    while let Some(key) = map.next_key::<Field>()? {
                        match key {
                            Field::Start => {
                                if start.is_some() {
                                    return Err(de::Error::duplicate_field("start"));
                                }
                                start = Some(map.next_value()?);
                            }
                            Field::End => {
                                if end.is_some() {
                                    return Err(de::Error::duplicate_field("end"));
                                }
                                end = Some(map.next_value()?);
                            }
                        }
                    }
                    let start = start.ok_or_else(|| de::Error::missing_field("start"))?;
                    let end = end.ok_or_else(|| de::Error::missing_field("end"))?;
                    EditSpan::try_new(start, end).map_err(de::Error::custom)
                }
            }

            let human_readable = deserializer.is_human_readable();
            deserializer.deserialize_struct(
                "EditSpan",
                &["start", "end"],
                SpanVisitor { human_readable },
            )
        }
    }
}

// =============================================================================
// Shared Differential Equivalence Oracles (used by both proptest AND cargo-fuzz)
// =============================================================================

/// Assert exact admission, value, error-variant, and JSON parity for `DiscountRate`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `raw`.
pub fn assert_discount_equiv(raw: u8) {
    let v = verin_ref::DiscountRate::try_new(raw);
    let s = standalone::DiscountRate::try_new(raw);
    match (v, s) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(*vr.as_inner(), sr.get());
            assert_eq!(serde_json::to_string(&vr).ok(), serde_json::to_string(&sr).ok());
        }
        (
            Err(verin_ref::DiscountRateError::AboveMax { value: a }),
            Err(standalone::DiscountRateError::AboveMax { value: b }),
        ) => assert_eq!(a, b),
        (l, r) => panic!("DiscountRate mismatch on {raw}: verin={l:?}, standalone={r:?}"),
    }
    let json = serde_json::to_string(&raw).unwrap_or_default();
    let vj = serde_json::from_str::<verin_ref::DiscountRate>(&json);
    let sj = serde_json::from_str::<standalone::DiscountRate>(&json);
    assert_eq!(vj.is_ok(), sj.is_ok(), "DiscountRate serde mismatch on {raw}");
    if let (Ok(vr), Ok(sr)) = (vj, sj) {
        assert_eq!(*vr.as_inner(), raw);
        assert_eq!(sr.get(), raw);
    }
}

/// Assert exact admission, value, error-variant, widening, and JSON parity for `Port`/`UserPort`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `raw`.
pub fn assert_ports_equiv(raw: u16) {
    let expected_json = raw.to_string();
    let vp = verin_ref::Port::try_new(raw);
    let sp = standalone::Port::try_new(raw);
    match (vp, sp) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(*vr.as_inner(), raw);
            assert_eq!(sr.get(), raw);
            let vw = serde_json::to_string(&vr).unwrap();
            let sw = serde_json::to_string(&sr).unwrap();
            assert_eq!(vw, expected_json);
            assert_eq!(sw, expected_json);
            assert_eq!(*serde_json::from_str::<verin_ref::Port>(&vw).unwrap().as_inner(), raw);
            assert_eq!(serde_json::from_str::<standalone::Port>(&sw).unwrap().get(), raw);
        }
        (Err(verin_ref::PortError::BelowMin { value: 0 }), Err(standalone::PortError::Zero)) => {}
        (l, r) => panic!("Port mismatch on {raw}: verin={l:?}, standalone={r:?}"),
    }

    let vu = verin_ref::UserPort::try_new(raw);
    let su = standalone::UserPort::try_new(raw);
    match (vu, su) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(*vr.as_inner(), raw);
            assert_eq!(sr.get(), raw);
            let vw_u = serde_json::to_string(&vr).unwrap();
            let sw_u = serde_json::to_string(&sr).unwrap();
            assert_eq!(vw_u, expected_json);
            assert_eq!(sw_u, expected_json);
            let vw: verin_ref::Port = vr.widen();
            let sw: standalone::Port = sr.into();
            assert_eq!(*vw.as_inner(), raw);
            assert_eq!(sw.get(), raw);
            assert_eq!(serde_json::to_string(&vw).unwrap(), expected_json);
            assert_eq!(serde_json::to_string(&sw).unwrap(), expected_json);
        }
        (
            Err(verin_ref::UserPortError::BelowMin { value: a }),
            Err(standalone::UserPortError::BelowMin { value: b }),
        ) => assert_eq!(a, b),
        (l, r) => panic!("UserPort mismatch on {raw}: verin={l:?}, standalone={r:?}"),
    }

    let json = serde_json::to_string(&raw).unwrap_or_default();
    let vpj = serde_json::from_str::<verin_ref::Port>(&json);
    let spj = serde_json::from_str::<standalone::Port>(&json);
    assert_eq!(vpj.is_ok(), spj.is_ok(), "Port serde mismatch on {raw}");
    if let (Ok(vr), Ok(sr)) = (vpj, spj) {
        assert_eq!(*vr.as_inner(), sr.get());
    }
    let vuj = serde_json::from_str::<verin_ref::UserPort>(&json);
    let suj = serde_json::from_str::<standalone::UserPort>(&json);
    assert_eq!(vuj.is_ok(), suj.is_ok(), "UserPort serde mismatch on {raw}");
    if let (Ok(vr), Ok(sr)) = (vuj, suj) {
        assert_eq!(*vr.as_inner(), sr.get());
    }
}

/// Assert exact admission, canonicalization, borrowed-view, error-variant, and serde parity
/// for `CarrierCode`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `raw`.
pub fn assert_carrier_equiv(raw: &str) {
    let v = verin_ref::CarrierCode::try_new(raw.to_owned());
    let s = standalone::CarrierCode::try_new(raw);
    match (v, s) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(vr.as_ref(), sr.as_str());
            assert_eq!(vr.as_domain_ref().as_str(), sr.as_domain_ref().as_str());
            assert_eq!(serde_json::to_string(&vr).ok(), serde_json::to_string(&sr).ok());
        }
        (
            Err(verin_ref::CarrierCodeError::CharLen { actual: a }),
            Err(standalone::CarrierCodeError::CharLen { actual: b }),
        ) => assert_eq!(a, b),
        (
            Err(verin_ref::CarrierCodeError::InvalidChar { byte_offset: ao, ch: ac }),
            Err(standalone::CarrierCodeError::InvalidChar { byte_offset: bo, ch: bc }),
        ) => assert_eq!((ao, ac), (bo, bc)),
        (l, r) => panic!("CarrierCode mismatch on {raw:?}: verin={l:?}, standalone={r:?}"),
    }

    // Borrowed zero-alloc view (no normalization): exact value and exact error/priority parity.
    let vref = verin_ref::CarrierCodeRef::try_new(raw);
    let sref = standalone::CarrierCodeRef::try_new(raw);
    match (vref, sref) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(vr.as_str(), raw);
            assert_eq!(sr.as_str(), raw);
        }
        (
            Err(verin_ref::CarrierCodeRefError::Domain(verin_ref::CarrierCodeError::CharLen {
                actual: a,
            })),
            Err(standalone::CarrierCodeError::CharLen { actual: b }),
        ) => assert_eq!(a, b),
        (
            Err(verin_ref::CarrierCodeRefError::Domain(verin_ref::CarrierCodeError::InvalidChar {
                byte_offset: ao,
                ch: ac,
            })),
            Err(standalone::CarrierCodeError::InvalidChar { byte_offset: bo, ch: bc }),
        ) => assert_eq!((ao, ac), (bo, bc)),
        (l, r) => panic!("CarrierCodeRef mismatch on {raw:?}: verin={l:?}, standalone={r:?}"),
    }

    // Wire JSON parity (including ingress cap!):
    let json = serde_json::to_string(raw).unwrap_or_default();
    let vj = serde_json::from_str::<verin_ref::CarrierCode>(&json);
    let sj = serde_json::from_str::<standalone::CarrierCode>(&json);
    assert_eq!(vj.is_ok(), sj.is_ok(), "CarrierCode serde mismatch on {raw:?}");
    if let (Ok(vr), Ok(sr)) = (vj, sj) {
        assert_eq!(vr.as_ref(), sr.as_str());
    }
}

/// Assert exact admission, hex formatting, error-variant, and serde parity for `GitTreeId`
/// (`verin` `String` vs standalone binary `Sha1([u8; 20]) | Sha256([u8; 32])`).
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `raw`.
pub fn assert_git_oid_equiv(raw: &str) {
    let v = verin_ref::GitTreeId::try_new(raw.to_owned());
    let s = standalone::GitTreeId::try_new(raw);
    match (v, s) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(vr.as_ref(), sr.to_string());
            assert_eq!(serde_json::to_string(&vr).ok(), serde_json::to_string(&sr).ok());
        }
        (
            Err(verin_ref::GitTreeIdError::ByteLen { actual: a }),
            Err(standalone::GitTreeIdError::ByteLen { actual: b }),
        ) => assert_eq!(a, b),
        (
            Err(verin_ref::GitTreeIdError::InvalidChar { byte_offset: ao, ch: ac }),
            Err(standalone::GitTreeIdError::InvalidChar { byte_offset: bo, ch: bc }),
        ) => assert_eq!((ao, ac), (bo, bc)),
        (l, r) => panic!("GitTreeId mismatch on {raw:?}: verin={l:?}, standalone={r:?}"),
    }

    let json = serde_json::to_string(raw).unwrap_or_default();
    let vj = serde_json::from_str::<verin_ref::GitTreeId>(&json);
    let sj = serde_json::from_str::<standalone::GitTreeId>(&json);
    assert_eq!(vj.is_ok(), sj.is_ok(), "GitTreeId serde mismatch on {raw:?}");
    if let (Ok(vr), Ok(sr)) = (vj, sj) {
        assert_eq!(vr.as_ref(), sr.to_string());
    }
}

/// Assert exact admission, path value, error-variant, and serde parity for `SourcePath`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `raw`.
pub fn assert_source_path_equiv(raw: &str) {
    let v = verin_ref::SourcePath::try_new(raw.to_owned());
    let s = standalone::SourcePath::try_new(raw.to_owned());
    match (v, s) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(vr.as_ref(), sr.as_str());
            assert_eq!(serde_json::to_string(&vr).ok(), serde_json::to_string(&sr).ok());
        }
        (Err(verin_ref::SourcePathError::Empty), Err(standalone::SourcePathError::Empty))
        | (
            Err(verin_ref::SourcePathError::AbsoluteRoot),
            Err(standalone::SourcePathError::AbsoluteRoot),
        )
        | (
            Err(verin_ref::SourcePathError::EmptySegment),
            Err(standalone::SourcePathError::EmptySegment),
        )
        | (
            Err(verin_ref::SourcePathError::CurrentSegment),
            Err(standalone::SourcePathError::CurrentSegment),
        )
        | (
            Err(verin_ref::SourcePathError::ParentSegment),
            Err(standalone::SourcePathError::ParentSegment),
        ) => {}
        (
            Err(verin_ref::SourcePathError::ForbiddenByte { byte_offset: ao, byte: ab }),
            Err(standalone::SourcePathError::ForbiddenByte { byte_offset: bo, byte: bb }),
        ) => assert_eq!((ao, ab), (bo, bb)),
        (l, r) => panic!("SourcePath mismatch on {raw:?}: verin={l:?}, standalone={r:?}"),
    }

    let json = serde_json::to_string(raw).unwrap_or_default();
    let vj = serde_json::from_str::<verin_ref::SourcePath>(&json);
    let sj = serde_json::from_str::<standalone::SourcePath>(&json);
    assert_eq!(vj.is_ok(), sj.is_ok(), "SourcePath serde mismatch on {raw:?}");
    if let (Ok(vr), Ok(sr)) = (vj, sj) {
        assert_eq!(vr.as_ref(), sr.as_str());
    }
}

/// Assert exact wire JSON and `TotalMap` lookup parity for `FareTier`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `raw` or fares.
pub fn assert_fare_tier_equiv(raw: &str, fares: (u32, u32, u32)) {
    let json = serde_json::to_string(raw).unwrap_or_default();
    let vj = serde_json::from_str::<verin_ref::FareTier>(&json);
    let sj = serde_json::from_str::<standalone::FareTier>(&json);
    assert_eq!(vj.is_ok(), sj.is_ok(), "FareTier serde mismatch on {raw:?}");

    let vmap = verin::TotalMap::from_fn(|t| match t {
        verin_ref::FareTier::Economy => fares.0,
        verin_ref::FareTier::Business => fares.1,
        verin_ref::FareTier::First => fares.2,
    });
    let smap = standalone::FareTable { economy: fares.0, business: fares.1, first: fares.2 };
    if let (Ok(vt), Ok(st)) = (vj, sj) {
        assert_eq!(vmap[vt], smap.get(st));
        let vw = serde_json::to_string(&vt).unwrap();
        let sw = serde_json::to_string(&st).unwrap();
        assert_eq!(vw, json);
        assert_eq!(sw, json);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditSpanSerdeErrorKind {
    Io,
    Syntax,
    Eof,
    UnknownField,
    DuplicateField,
    MissingField,
    InvalidType,
    KeyCap,
    DomainInvariant,
    OtherData,
}

fn classify_edit_span_serde_error(err: &serde_json::Error) -> EditSpanSerdeErrorKind {
    match err.classify() {
        serde_json::error::Category::Io => EditSpanSerdeErrorKind::Io,
        serde_json::error::Category::Syntax => EditSpanSerdeErrorKind::Syntax,
        serde_json::error::Category::Eof => EditSpanSerdeErrorKind::Eof,
        serde_json::error::Category::Data => {
            let msg = err.to_string();
            if msg.contains("unknown field") {
                EditSpanSerdeErrorKind::UnknownField
            } else if msg.contains("duplicate field") {
                EditSpanSerdeErrorKind::DuplicateField
            } else if msg.contains("missing field") {
                EditSpanSerdeErrorKind::MissingField
            } else if msg.contains("invalid type") {
                EditSpanSerdeErrorKind::InvalidType
            } else if msg.contains("64-byte")
                || msg.contains("ingress cap")
                || msg.contains("maximum")
            {
                EditSpanSerdeErrorKind::KeyCap
            } else if msg.contains("start must be < end") {
                EditSpanSerdeErrorKind::DomainInvariant
            } else {
                EditSpanSerdeErrorKind::OtherData
            }
        }
    }
}

fn assert_order_lines_items_eq(vr: &verin_ref::OrderLines, sr: &standalone::OrderLines) {
    assert_eq!(vr.as_inner().len(), sr.len());
    assert_eq!((vr.first().sku, vr.first().qty), (sr.first().sku, sr.first().qty));
    assert_eq!((vr.last().sku, vr.last().qty), (sr.last().sku, sr.last().qty));
    let v_pairs: Vec<(u16, u16)> = vr.as_inner().iter().map(|item| (item.sku, item.qty)).collect();
    let s_pairs: Vec<(u16, u16)> = sr.iter().map(|item| (item.sku, item.qty)).collect();
    assert_eq!(v_pairs, s_pairs);
}

/// Assert exact admission, `first`/`last`/`len`, all-element, error-variant, and streaming serde parity
/// for `OrderLines`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `items`.
pub fn assert_order_lines_equiv(items: &[(u16, u16)]) {
    let v_raw: Vec<_> = items.iter().map(|&(sku, qty)| verin_ref::LineItem { sku, qty }).collect();
    let s_raw: Vec<_> = items.iter().map(|&(sku, qty)| standalone::LineItem { sku, qty }).collect();

    let v = verin_ref::OrderLines::try_new(v_raw.clone());
    let s = standalone::OrderLines::try_new(s_raw);
    match (v, s) {
        (Ok(vr), Ok(sr)) => {
            assert_order_lines_items_eq(&vr, &sr);
            assert_eq!(serde_json::to_string(&vr).ok(), serde_json::to_string(&sr).ok());
        }
        (
            Err(verin_ref::OrderLinesError::Len { actual: a }),
            Err(standalone::OrderLinesError::Len { actual: b }),
        )
        | (
            Err(verin_ref::OrderLinesError::Duplicate { index: a }),
            Err(standalone::OrderLinesError::Duplicate { index: b }),
        ) => assert_eq!(a, b),
        (l, r) => panic!("OrderLines mismatch on {items:?}: verin={l:?}, standalone={r:?}"),
    }

    let json = serde_json::to_string(&v_raw).unwrap_or_default();
    let vj = serde_json::from_str::<verin_ref::OrderLines>(&json);
    let sj = serde_json::from_str::<standalone::OrderLines>(&json);
    match (vj, sj) {
        (Ok(vr), Ok(sr)) => assert_order_lines_items_eq(&vr, &sr),
        (Err(ve), Err(se)) => {
            assert_eq!(
                ve.classify(),
                se.classify(),
                "OrderLines serde error category mismatch on {items:?}: {ve} vs {se}"
            );
        }
        (v_res, s_res) => {
            panic!("OrderLines serde mismatch on {items:?}: {v_res:?} vs {s_res:?}")
        }
    }
}

/// Assert exact admission, getter, error-variant, and raw JSON parity for `EditSpan`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `(start, end)` or `raw_json`.
pub fn assert_edit_span_equiv(start: usize, end: usize, raw_json: &str) {
    let v = verin_ref::EditSpan::try_new(start, end);
    let s = standalone::EditSpan::try_new(start, end);
    match (v, s) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!((*vr.start(), *vr.end()), (sr.start(), sr.end()));
            let vw = serde_json::to_string(&vr).unwrap();
            let sw = serde_json::to_string(&sr).unwrap();
            assert_eq!(vw, sw);
        }
        (
            Err(verin_ref::EditSpanError::EmptyOrInverted),
            Err(standalone::EditSpanError::EmptyOrInverted),
        ) => {}
        (l, r) => panic!("EditSpan mismatch on ({start}, {end}): verin={l:?}, standalone={r:?}"),
    }

    // Always test the canonical wire document for `(start, end)` in addition to arbitrary `raw_json`.
    let canonical = format!(r#"{{"start":{start},"end":{end}}}"#);
    for doc in [canonical.as_str(), raw_json] {
        let vj = serde_json::from_str::<verin_ref::EditSpan>(doc);
        let sj = serde_json::from_str::<standalone::EditSpan>(doc);
        match (vj, sj) {
            (Ok(vr), Ok(sr)) => {
                assert_eq!((*vr.start(), *vr.end()), (sr.start(), sr.end()));
            }
            (Err(ve), Err(se)) => {
                assert_eq!(
                    classify_edit_span_serde_error(&ve),
                    classify_edit_span_serde_error(&se),
                    "EditSpan serde error cause mismatch on {doc:?}: {ve} vs {se}"
                );
            }
            (v_res, s_res) => {
                panic!("EditSpan serde mismatch on {doc:?}: {v_res:?} vs {s_res:?}")
            }
        }
    }
}

/// Structured fuzz input driving all 5 construct families simultaneously.
#[derive(Debug, Arbitrary)]
pub struct FuzzCase {
    pub discount: u8,
    pub port: u16,
    pub text: String,
    pub fares: (u32, u32, u32),
    pub items: Vec<(u16, u16)>,
    pub span: (usize, usize),
    pub raw_json: String,
}

/// Assert raw unquoted JSON wire-deserialization parity (admission, decoded values, and error category) across all 9 construct types.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations disagree on admitting, decoding, or classifying errors for `raw_json`.
pub fn assert_raw_json_equiv(raw_json: &str) {
    match (
        serde_json::from_str::<verin_ref::DiscountRate>(raw_json),
        serde_json::from_str::<standalone::DiscountRate>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_eq!(*v.as_inner(), s.get()),
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("DiscountRate raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::Port>(raw_json),
        serde_json::from_str::<standalone::Port>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_eq!(*v.as_inner(), s.get()),
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("Port raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::UserPort>(raw_json),
        serde_json::from_str::<standalone::UserPort>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_eq!(*v.as_inner(), s.get()),
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("UserPort raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::CarrierCode>(raw_json),
        serde_json::from_str::<standalone::CarrierCode>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_eq!(v.as_ref(), s.as_str()),
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("CarrierCode raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::GitTreeId>(raw_json),
        serde_json::from_str::<standalone::GitTreeId>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_eq!(v.as_ref(), s.to_string()),
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("GitTreeId raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::SourcePath>(raw_json),
        serde_json::from_str::<standalone::SourcePath>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_eq!(v.as_ref(), s.as_str()),
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("SourcePath raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::FareTier>(raw_json),
        serde_json::from_str::<standalone::FareTier>(raw_json),
    ) {
        (Ok(v), Ok(s)) => {
            assert_eq!(serde_json::to_string(&v).ok(), serde_json::to_string(&s).ok());
        }
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("FareTier raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::OrderLines>(raw_json),
        serde_json::from_str::<standalone::OrderLines>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_order_lines_items_eq(&v, &s),
        (Err(ve), Err(se)) => assert_eq!(ve.classify(), se.classify()),
        (v, s) => panic!("OrderLines raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::EditSpan>(raw_json),
        serde_json::from_str::<standalone::EditSpan>(raw_json),
    ) {
        (Ok(v), Ok(s)) => assert_eq!((*v.start(), *v.end()), (s.start(), s.end())),
        (Err(ve), Err(se)) => {
            assert_eq!(
                classify_edit_span_serde_error(&ve),
                classify_edit_span_serde_error(&se),
                "EditSpan raw JSON error cause mismatch on {raw_json:?}: {ve} vs {se}"
            );
        }
        (v, s) => panic!("EditSpan raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
}

/// Single coverage-guided fuzz step exercising every construct family on arbitrary bytes.
///
/// # Panics
///
/// Panics if any `verin` vs. standalone implementation diverges.
pub fn fuzz_step(data: &[u8]) {
    if let Ok(s) = core::str::from_utf8(data) {
        assert_carrier_equiv(s);
        assert_git_oid_equiv(s);
        assert_source_path_equiv(s);
        assert_fare_tier_equiv(s, (100, 300, 900));
        assert_edit_span_equiv(0, 1, s);
        assert_raw_json_equiv(s);
    }
    let mut u = Unstructured::new(data);
    if let Ok(case) = FuzzCase::arbitrary(&mut u) {
        assert_discount_equiv(case.discount);
        assert_ports_equiv(case.port);
        assert_carrier_equiv(&case.text);
        assert_git_oid_equiv(&case.text);
        assert_source_path_equiv(&case.text);
        assert_fare_tier_equiv(&case.text, case.fares);
        assert_order_lines_equiv(&case.items);
        assert_edit_span_equiv(case.span.0, case.span.1, &case.raw_json);
        assert_raw_json_equiv(&case.raw_json);
    }
}
