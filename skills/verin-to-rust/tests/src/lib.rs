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

    /// Normalized relative path without roots or `..` segments.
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
    #[verin::domain(len(1..=8), distinct_by(LineItem::sku, wire_key_preserving), no_proptest)]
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
    use core::cmp::Ordering;
    use core::fmt::{self, Display, Formatter};
    use core::num::NonZeroU16;
    use serde::de::{self, MapAccess, SeqAccess, Visitor};
    use serde::ser::{SerializeMap, SerializeStruct};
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

    // --- 2a. Normalized string + borrowed view + size-limited serde ---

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
                fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                    visit_utf8(self, v)
                }
            }
            deserializer.deserialize_str(CodeVisitor)
        }
    }

    /// Delegate valid UTF-8 byte slices to `visit_str` (matching formats like CSV headers).
    fn visit_utf8<'de, V: Visitor<'de>, E: de::Error>(visitor: V, v: &[u8]) -> Result<V::Value, E> {
        match core::str::from_utf8(v) {
            Ok(text) => visitor.visit_str(text),
            Err(_) => Err(E::invalid_value(de::Unexpected::Bytes(v), &visitor)),
        }
    }

    fn bounded_utf8_prefix_with_cap(bytes: &[u8], max_bytes: usize) -> Option<(&str, bool)> {
        if bytes.len() <= max_bytes {
            return core::str::from_utf8(bytes).ok().map(|text| (text, false));
        }
        let head = &bytes[..max_bytes.saturating_sub(3)];
        match core::str::from_utf8(head) {
            Ok(text) => Some((text, true)),
            Err(err) if err.error_len().is_none() => {
                core::str::from_utf8(&head[..err.valid_up_to()]).ok().map(|text| (text, true))
            }
            Err(_) => None,
        }
    }

    // --- 2b. State-space minimized binary enum for GitTreeId (0 invalid bit patterns!) ---

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum GitTreeId {
        Sha1([u8; 20]),
        Sha256([u8; 32]),
    }

    impl GitTreeId {
        #[inline]
        #[must_use]
        fn as_bytes(&self) -> &[u8] {
            match self {
                Self::Sha1(b) => b,
                Self::Sha256(b) => b,
            }
        }
    }

    impl Ord for GitTreeId {
        #[inline]
        fn cmp(&self, other: &Self) -> Ordering {
            // Lowercase hex encoding is strictly order-preserving on bytes, so
            // lexicographic octet-slice comparison matches 40- vs 64-char hex
            // `String` ordering identically (including shared prefixes).
            self.as_bytes().cmp(other.as_bytes())
        }
    }

    impl PartialOrd for GitTreeId {
        #[inline]
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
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
                    if v.len() > 64 + 64 {
                        return Err(E::custom("Git object ID exceeds 64-byte ingress cap"));
                    }
                    GitTreeId::try_new(v).map_err(E::custom)
                }
                fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                    visit_utf8(self, v)
                }
            }
            deserializer.deserialize_str(OidVisitor)
        }
    }

    // --- 2c. Normal relative path ---

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
        /// Validate a normalized relative path without roots or `..` segments.
        ///
        /// # Errors
        ///
        /// Returns [`SourcePathError`] on empty, absolute, `.`/`..`, or control bytes.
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

    impl Serialize for SourcePath {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(self.as_str())
        }
    }

    impl<'de> Deserialize<'de> for SourcePath {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct SourcePathVisitor;
            impl Visitor<'_> for SourcePathVisitor {
                type Value = SourcePath;
                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("a normal relative path string")
                }
                fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                    SourcePath::try_new(v.to_owned()).map_err(E::custom)
                }
                fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                    SourcePath::try_new(v).map_err(E::custom)
                }
                fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                    visit_utf8(self, v)
                }
            }
            deserializer.deserialize_str(SourcePathVisitor)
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
            const MAX_ERROR_CHARS: usize = 64;
            const CLOSED_SET_BYTES_CAP: usize = MAX_ERROR_CHARS * 4 + 7;

            fn format_unrecognized_wire(v: &str) -> String {
                let mut chars = v.chars();
                let prefix: String = chars.by_ref().take(MAX_ERROR_CHARS).collect();
                if chars.next().is_some() {
                    format!("unrecognized closed-set wire value {prefix:?}... (truncated)")
                } else {
                    format!("unrecognized closed-set wire value {prefix:?}")
                }
            }

            struct FareTierVisitor;

            impl Visitor<'_> for FareTierVisitor {
                type Value = FareTier;

                fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    f.write_str("a FareTier wire string (`economy`, `business`, or `first`)")
                }

                fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                    if v.len() > MAX_WIRE_BYTES {
                        return Err(E::custom(format_unrecognized_wire(v)));
                    }
                    match v {
                        "economy" => Ok(FareTier::Economy),
                        "business" => Ok(FareTier::Business),
                        "first" => Ok(FareTier::First),
                        other => Err(E::unknown_variant(other, &["economy", "business", "first"])),
                    }
                }

                fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                    if v.len() <= MAX_WIRE_BYTES {
                        return visit_utf8(self, v);
                    }
                    match bounded_utf8_prefix_with_cap(v, CLOSED_SET_BYTES_CAP) {
                        Some((text, _)) => Err(E::custom(format_unrecognized_wire(text))),
                        None => Err(E::invalid_value(de::Unexpected::Bytes(v), &self)),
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

    /// Rejects the item past the decode limit without decoding it.
    struct PastCap;

    impl<'de> de::DeserializeSeed<'de> for PastCap {
        type Value = core::convert::Infallible;

        fn deserialize<D: Deserializer<'de>>(self, _: D) -> Result<Self::Value, D::Error> {
            Err(de::Error::custom(OrderLinesError::Len { actual: OrderLines::MAX_ITEMS + 1 }))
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
                    if items.len() == OrderLines::MAX_ITEMS {
                        seq.next_element_seed(PastCap)?;
                    }
                    OrderLines::try_new(items).map_err(de::Error::custom)
                }
            }
            deserializer.deserialize_seq(LinesVisitor)
        }
    }

    // --- 5. Multi-field model with pre-construction check + strict map-only serde ---

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct EditSpan {
        start: usize,
        end: usize,
    }

    impl Serialize for EditSpan {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            if serializer.is_human_readable() {
                let mut state = serializer.serialize_map(Some(2))?;
                state.serialize_entry("start", &self.start)?;
                state.serialize_entry("end", &self.end)?;
                state.end()
            } else {
                let mut state = serializer.serialize_struct("EditSpan", 2)?;
                state.serialize_field("start", &self.start)?;
                state.serialize_field("end", &self.end)?;
                state.end()
            }
        }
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
                        let prefix = &v[..v.floor_char_boundary(MAX_KEY_BYTES.saturating_sub(3))];
                        let preview = format!("{prefix}...");
                        return Err(E::unknown_field(&preview, &["start", "end"]));
                    }
                    match v {
                        "start" => Ok(Field::Start),
                        "end" => Ok(Field::End),
                        other => Err(E::unknown_field(other, &["start", "end"])),
                    }
                }

                fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                    match v {
                        b"start" => Ok(Field::Start),
                        b"end" => Ok(Field::End),
                        _ => match bounded_utf8_prefix_with_cap(v, MAX_KEY_BYTES) {
                            Some((text, true)) => {
                                let preview = format!("{text}...");
                                Err(E::unknown_field(&preview, &["start", "end"]))
                            }
                            Some((text, false)) => Err(E::unknown_field(text, &["start", "end"])),
                            None => Err(E::invalid_value(de::Unexpected::Bytes(v), &self)),
                        },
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
                        return Err(de::Error::custom("too many values, expected 2"));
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

// Matching serialization errors or identical wrong encodings must not pass as
// parity; require successful JSON encoding and exact typed round-trip.
fn json_round_trip<T>(value: &T) -> String
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + core::fmt::Debug,
{
    let wire = serde_json::to_string(value).expect("write JSON for comparison");
    let decoded: T = serde_json::from_str(&wire).expect("read back serialized JSON");
    assert_eq!(&decoded, value);
    wire
}

// Verify borrowed string fixtures round-trip before domain normalization runs.
fn string_fixture(raw: &str) -> String {
    let wire = serde_json::to_string(raw).expect("write string fixture");
    assert_eq!(serde_json::from_str::<String>(&wire).unwrap(), raw);
    wire
}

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
            assert_eq!(json_round_trip(&vr), json_round_trip(&sr));
        }
        (
            Err(verin_ref::DiscountRateError::AboveMax { value: a }),
            Err(standalone::DiscountRateError::AboveMax { value: b }),
        ) => assert_eq!(a, b),
        (l, r) => panic!("DiscountRate mismatch on {raw}: verin={l:?}, standalone={r:?}"),
    }
    let json = json_round_trip(&raw);
    match (
        serde_json::from_str::<verin_ref::DiscountRate>(&json),
        serde_json::from_str::<standalone::DiscountRate>(&json),
    ) {
        (Ok(vr), Ok(sr)) => {
            assert_eq!(*vr.as_inner(), raw);
            assert_eq!(sr.get(), raw);
        }
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "DiscountRate serde error mismatch on {raw}: {ve} vs {se}"
        ),
        (l, r) => panic!("DiscountRate serde mismatch on {raw}: verin={l:?}, standalone={r:?}"),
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
            assert_eq!(json_round_trip(&vr), expected_json);
            assert_eq!(json_round_trip(&sr), expected_json);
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

    let json = json_round_trip(&raw);
    match (
        serde_json::from_str::<verin_ref::Port>(&json),
        serde_json::from_str::<standalone::Port>(&json),
    ) {
        (Ok(vr), Ok(sr)) => assert_eq!((*vr.as_inner(), sr.get()), (raw, raw)),
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "Port serde error mismatch on {raw}: {ve} vs {se}"
        ),
        (l, r) => panic!("Port serde mismatch on {raw}: verin={l:?}, standalone={r:?}"),
    }
    match (
        serde_json::from_str::<verin_ref::UserPort>(&json),
        serde_json::from_str::<standalone::UserPort>(&json),
    ) {
        (Ok(vr), Ok(sr)) => assert_eq!((*vr.as_inner(), sr.get()), (raw, raw)),
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "UserPort serde error mismatch on {raw}: {ve} vs {se}"
        ),
        (l, r) => panic!("UserPort serde mismatch on {raw}: verin={l:?}, standalone={r:?}"),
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
            let canonical = string_fixture(sr.as_str());
            assert_eq!(json_round_trip(&vr), canonical);
            assert_eq!(json_round_trip(&sr), canonical);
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

    // Wire JSON parity (including decode limits and structured error payloads):
    let json = string_fixture(raw);
    let vj = serde_json::from_str::<verin_ref::CarrierCode>(&json);
    let sj = serde_json::from_str::<standalone::CarrierCode>(&json);
    match (vj, sj) {
        (Ok(vr), Ok(sr)) => assert_eq!(vr.as_ref(), sr.as_str()),
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "CarrierCode serde error mismatch on {raw:?}: {ve} vs {se}"
        ),
        (v_res, s_res) => panic!("CarrierCode serde mismatch on {raw:?}: {v_res:?} vs {s_res:?}"),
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
            assert_eq!(json_round_trip(&vr), json_round_trip(&sr));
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

    let json = string_fixture(raw);
    let vj = serde_json::from_str::<verin_ref::GitTreeId>(&json);
    let sj = serde_json::from_str::<standalone::GitTreeId>(&json);
    match (vj, sj) {
        (Ok(vr), Ok(sr)) => assert_eq!(vr.as_ref(), sr.to_string()),
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "GitTreeId serde error mismatch on {raw:?}: {ve} vs {se}"
        ),
        (v_res, s_res) => panic!("GitTreeId serde mismatch on {raw:?}: {v_res:?} vs {s_res:?}"),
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
            assert_eq!(json_round_trip(&vr), json_round_trip(&sr));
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

    let json = string_fixture(raw);
    let vj = serde_json::from_str::<verin_ref::SourcePath>(&json);
    let sj = serde_json::from_str::<standalone::SourcePath>(&json);
    match (vj, sj) {
        (Ok(vr), Ok(sr)) => assert_eq!(vr.as_ref(), sr.as_str()),
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "SourcePath serde error mismatch on {raw:?}: {ve} vs {se}"
        ),
        (v_res, s_res) => panic!("SourcePath serde mismatch on {raw:?}: {v_res:?} vs {s_res:?}"),
    }
}

/// Assert exact wire JSON and `TotalMap` lookup parity for `FareTier`.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations diverge on `raw` or fares.
pub fn assert_fare_tier_equiv(raw: &str, fares: (u32, u32, u32)) {
    let json = string_fixture(raw);
    let vj = serde_json::from_str::<verin_ref::FareTier>(&json);
    let sj = serde_json::from_str::<standalone::FareTier>(&json);

    let vmap = verin::TotalMap::from_fn(|t| match t {
        verin_ref::FareTier::Economy => fares.0,
        verin_ref::FareTier::Business => fares.1,
        verin_ref::FareTier::First => fares.2,
    });
    let smap = standalone::FareTable { economy: fares.0, business: fares.1, first: fares.2 };
    match (vj, sj) {
        (Ok(vt), Ok(st)) => {
            assert_eq!(vmap[vt], smap.get(st));
            let vw = serde_json::to_string(&vt).unwrap();
            let sw = serde_json::to_string(&st).unwrap();
            assert_eq!(vw, json);
            assert_eq!(sw, json);
        }
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "FareTier serde error mismatch on {raw:?}: {ve} vs {se}"
        ),
        (v_res, s_res) => panic!("FareTier serde mismatch on {raw:?}: {v_res:?} vs {s_res:?}"),
    }
}

/// Structured, payload-preserving serde error classification used by the
/// differential oracle to verify exact cause parity (field names, indices,
/// lengths, numeric bounds, byte offsets, invalid characters, and decode limits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SerdeErrorCause {
    Io,
    Syntax,
    Eof,
    InvalidType(String),
    InvalidValue(String),
    InvalidLength(usize),
    TooManyValues,
    UnknownField(String),
    DuplicateField(String),
    MissingField(String),
    UnknownVariant(String),
    StringByteCap,
    StringCharCap,
    SeqIngressCap,
    AboveMax(u128),
    BelowMin(u128),
    CharLen(usize),
    ByteLen(usize),
    InvalidChar { byte_offset: usize, ch: String },
    PathEmpty,
    PathForbiddenByte { byte_offset: usize, byte: u8 },
    PathAbsoluteRoot,
    PathEmptySegment,
    PathCurrentSegment,
    PathParentSegment,
    CollectionLen(usize),
    CollectionDuplicate(usize),
    EditSpanInvariant,
    OtherData(String),
}

fn strip_serde_json_location(msg: &str) -> &str {
    let Some((prefix, loc)) = msg.rsplit_once(" at line ") else {
        return msg;
    };
    let Some((line_part, col_part)) = loc.split_once(" column ") else {
        return msg;
    };
    if !line_part.is_empty()
        && line_part.bytes().all(|b| b.is_ascii_digit())
        && !col_part.is_empty()
        && col_part.bytes().all(|b| b.is_ascii_digit())
    {
        prefix
    } else {
        msg
    }
}

fn parse_invalid_char_payload(rest: &str) -> Option<(usize, String)> {
    let (ch, offset_str) = rest.rsplit_once(" at byte offset ")?;
    let byte_offset = offset_str.parse::<usize>().ok()?;
    Some((byte_offset, ch.to_owned()))
}

fn parse_forbidden_byte_payload(rest: &str) -> Option<(usize, u8)> {
    let (hex, offset_str) = rest.split_once(" at offset ")?;
    let byte = u8::from_str_radix(hex, 16).ok()?;
    let byte_offset = offset_str.parse::<usize>().ok()?;
    Some((byte_offset, byte))
}

fn split_serde_unexpected(rest: &str) -> &str {
    // `serde::de::Unexpected::Str(s)` renders via `Debug` (`string "<escaped>"`).
    // Scan past escaped characters to the closing quote so `, expected ` inside
    // a quoted payload never truncates the unexpected value.
    if let Some(after_prefix) = rest.strip_prefix("string \"") {
        let mut escaped = false;
        for (idx, ch) in after_prefix.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                let end = "string \"".len() + idx + 1;
                return &rest[..end];
            }
        }
    }
    rest.split_once(", expected ").map_or(rest, |(u, _)| u)
}

fn classify_standard_serde_data(core: &str) -> Option<SerdeErrorCause> {
    if let Some(rest) = core.strip_prefix("invalid type: ") {
        return Some(SerdeErrorCause::InvalidType(split_serde_unexpected(rest).to_owned()));
    }
    if let Some(rest) = core.strip_prefix("invalid value: ") {
        return Some(SerdeErrorCause::InvalidValue(split_serde_unexpected(rest).to_owned()));
    }
    if let Some(rest) = core.strip_prefix("invalid length ")
        && let Some((len_str, _)) = rest.split_once(',')
        && let Ok(len) = len_str.parse::<usize>()
    {
        return Some(SerdeErrorCause::InvalidLength(len));
    }
    if core.starts_with("too many values, expected ") {
        return Some(SerdeErrorCause::TooManyValues);
    }
    if let Some(rest) = core.strip_prefix("unknown field `")
        && let Some((field_part, _)) = rest.rsplit_once(", expected ")
        && let Some(field) = field_part.strip_suffix('`')
    {
        return Some(SerdeErrorCause::UnknownField(field.to_owned()));
    }
    if let Some(rest) = core.strip_prefix("duplicate field `")
        && let Some(field) = rest.strip_suffix('`')
    {
        return Some(SerdeErrorCause::DuplicateField(field.to_owned()));
    }
    if let Some(rest) = core.strip_prefix("missing field `")
        && let Some(field) = rest.strip_suffix('`')
    {
        return Some(SerdeErrorCause::MissingField(field.to_owned()));
    }
    if let Some(rest) = core.strip_prefix("unknown variant `")
        && let Some((variant_part, _)) = rest.rsplit_once(", expected ")
        && let Some(variant) = variant_part.strip_suffix('`')
    {
        return Some(SerdeErrorCause::UnknownVariant(format!("{variant:?}")));
    }
    if let Some(variant) = core.strip_prefix("unrecognized closed-set wire value ") {
        return Some(SerdeErrorCause::UnknownVariant(variant.to_owned()));
    }
    if matches!(
        core,
        "string byte length exceeds ingress cap" | "Git object ID exceeds 64-byte ingress cap"
    ) {
        return Some(SerdeErrorCause::StringByteCap);
    }
    if matches!(
        core,
        "string character count exceeds ingress cap" | "carrier code exceeds ingress cap"
    ) {
        return Some(SerdeErrorCause::StringCharCap);
    }
    if core == "sequence item count exceeds ingress cap" {
        return Some(SerdeErrorCause::SeqIngressCap);
    }
    None
}

fn classify_path_serde_data(core: &str) -> Option<SerdeErrorCause> {
    if core == "path must not be empty" {
        return Some(SerdeErrorCause::PathEmpty);
    }
    if let Some((byte_offset, byte)) = core
        .strip_prefix("forbidden path byte 0x")
        .or_else(|| core.strip_prefix("forbidden byte 0x"))
        .and_then(parse_forbidden_byte_payload)
    {
        return Some(SerdeErrorCause::PathForbiddenByte { byte_offset, byte });
    }
    if matches!(
        core,
        "path must not start with `/` or a Windows drive prefix" | "path must be relative"
    ) {
        return Some(SerdeErrorCause::PathAbsoluteRoot);
    }
    if matches!(core, "path must not contain empty segments" | "path contains an empty segment") {
        return Some(SerdeErrorCause::PathEmptySegment);
    }
    if matches!(
        core,
        "normalized path must not contain `.` segments" | "path contains a `.` segment"
    ) {
        return Some(SerdeErrorCause::PathCurrentSegment);
    }
    if matches!(core, "path must not contain `..` parent segments" | "path contains a `..` segment")
    {
        return Some(SerdeErrorCause::PathParentSegment);
    }
    None
}

fn classify_domain_serde_data(core: &str) -> Option<SerdeErrorCause> {
    if let Some(v) = core
        .strip_prefix("value ")
        .and_then(|s| s.strip_suffix(" exceeds the allowed maximum"))
        .or_else(|| core.strip_prefix("AboveMax { value: ").and_then(|s| s.strip_suffix(" }")))
        .or_else(|| {
            core.strip_prefix("discount rate ").and_then(|s| s.strip_suffix(" exceeds 100"))
        })
        .and_then(|s| s.parse::<u128>().ok())
    {
        return Some(SerdeErrorCause::AboveMax(v));
    }
    if core == "port must be non-zero" {
        return Some(SerdeErrorCause::BelowMin(0));
    }
    if let Some(v) = core
        .strip_prefix("value ")
        .and_then(|s| s.strip_suffix(" is below the allowed minimum"))
        .or_else(|| core.strip_prefix("BelowMin { value: ").and_then(|s| s.strip_suffix(" }")))
        .or_else(|| core.strip_prefix("user port ").and_then(|s| s.strip_suffix(" is below 1024")))
        .and_then(|s| s.parse::<u128>().ok())
    {
        return Some(SerdeErrorCause::BelowMin(v));
    }
    if let Some(n) = core
        .strip_prefix("character count ")
        .and_then(|s| s.strip_suffix(" is out of allowed range"))
        .or_else(|| {
            core.strip_prefix("carrier code length ").and_then(|s| s.strip_suffix(" not in 2..=3"))
        })
        .and_then(|s| s.parse::<usize>().ok())
    {
        return Some(SerdeErrorCause::CharLen(n));
    }
    if let Some(n) = core
        .strip_prefix("byte length ")
        .and_then(|s| s.strip_suffix(" is out of allowed range"))
        .or_else(|| {
            core.strip_prefix("Git tree ID byte length ").and_then(|s| s.strip_suffix(" != 40|64"))
        })
        .and_then(|s| s.parse::<usize>().ok())
    {
        return Some(SerdeErrorCause::ByteLen(n));
    }
    if let Some((byte_offset, ch)) = core
        .strip_prefix("invalid character ")
        .or_else(|| core.strip_prefix("invalid hex character "))
        .and_then(parse_invalid_char_payload)
    {
        return Some(SerdeErrorCause::InvalidChar { byte_offset, ch });
    }
    if let Some(cause) = classify_path_serde_data(core) {
        return Some(cause);
    }
    if let Some(n) = core
        .strip_prefix("collection length ")
        .and_then(|s| s.strip_suffix(" is out of allowed range"))
        .or_else(|| {
            core.strip_prefix("Left(LenError { actual: ").and_then(|s| s.strip_suffix(" })"))
        })
        .or_else(|| core.strip_prefix("LenError { actual: ").and_then(|s| s.strip_suffix(" }")))
        .or_else(|| {
            core.strip_prefix("order line count ").and_then(|s| s.strip_suffix(" not in 1..=8"))
        })
        .and_then(|s| s.parse::<usize>().ok())
    {
        return Some(SerdeErrorCause::CollectionLen(n));
    }
    if let Some(idx) = core
        .strip_prefix("duplicate entry at index ")
        .or_else(|| {
            core.strip_prefix("Right(DuplicateError { index: ").and_then(|s| s.strip_suffix(" })"))
        })
        .or_else(|| {
            core.strip_prefix("DuplicateError { index: ").and_then(|s| s.strip_suffix(" }"))
        })
        .or_else(|| core.strip_prefix("duplicate SKU at index "))
        .and_then(|s| s.parse::<usize>().ok())
    {
        return Some(SerdeErrorCause::CollectionDuplicate(idx));
    }
    if core == "start must be < end" {
        return Some(SerdeErrorCause::EditSpanInvariant);
    }
    None
}

fn strip_escaped_backtick_prefix<'a>(core: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = core.strip_prefix(prefix)?;
    let mut escaped = false;
    for (idx, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '`' {
            return rest[idx + 1..].strip_prefix(": ");
        }
    }
    None
}

fn strip_error_path_prefix(mut core: &str) -> &str {
    loop {
        if let Some(rest) = core.strip_prefix("field `")
            && let Some((name, tail)) = rest.split_once("`: ")
            && !name.is_empty()
        {
            core = tail;
            continue;
        }
        if let Some(rest) = core.strip_prefix("index ")
            && let Some((digits, tail)) = rest.split_once(": ")
            && !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
        {
            core = tail;
            continue;
        }
        if let Some(tail) = strip_escaped_backtick_prefix(core, "key `") {
            core = tail;
            continue;
        }
        return core;
    }
}

/// Classify a `serde_json::Error` using anchored prefixes and structured payloads
/// so arbitrary string payloads cannot be misclassified as another error category.
#[must_use]
pub fn classify_serde_error(err: &serde_json::Error) -> SerdeErrorCause {
    match err.classify() {
        serde_json::error::Category::Io => return SerdeErrorCause::Io,
        serde_json::error::Category::Syntax => return SerdeErrorCause::Syntax,
        serde_json::error::Category::Eof => return SerdeErrorCause::Eof,
        serde_json::error::Category::Data => {}
    }
    let msg = err.to_string();
    let core = strip_error_path_prefix(strip_serde_json_location(&msg));
    classify_standard_serde_data(core)
        .or_else(|| classify_domain_serde_data(core))
        .unwrap_or_else(|| SerdeErrorCause::OtherData(core.to_owned()))
}

fn assert_order_lines_items_eq(vr: &verin_ref::OrderLines, sr: &standalone::OrderLines) {
    assert_eq!(vr.as_inner().len(), sr.len());
    assert_eq!((vr.first().sku, vr.first().qty), (sr.first().sku, sr.first().qty));
    assert_eq!((vr.last().sku, vr.last().qty), (sr.last().sku, sr.last().qty));
    let v_pairs: Vec<(u16, u16)> = vr.as_inner().iter().map(|item| (item.sku, item.qty)).collect();
    let s_pairs: Vec<(u16, u16)> = sr.iter().map(|item| (item.sku, item.qty)).collect();
    assert_eq!(sr.is_empty(), s_pairs.is_empty());
    assert_eq!(v_pairs, s_pairs);
}

/// Assert admission, query, all-element, error-variant, and streaming serde parity for
/// `OrderLines`, including `first`, `last`, `len`, and `is_empty`.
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
            assert_eq!(json_round_trip(&vr), json_round_trip(&sr));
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

    let json = json_round_trip(&v_raw);
    let vj = serde_json::from_str::<verin_ref::OrderLines>(&json);
    let sj = serde_json::from_str::<standalone::OrderLines>(&json);
    match (vj, sj) {
        (Ok(vr), Ok(sr)) => assert_order_lines_items_eq(&vr, &sr),
        (Err(ve), Err(se)) => {
            assert_eq!(
                classify_serde_error(&ve),
                classify_serde_error(&se),
                "OrderLines serde error cause mismatch on {items:?}: {ve} vs {se}"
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
            assert_eq!(json_round_trip(&vr), json_round_trip(&sr));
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
                    classify_serde_error(&ve),
                    classify_serde_error(&se),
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

fn assert_raw_json_pair<V, S>(label: &str, raw_json: &str, eq: impl FnOnce(&V, &S))
where
    V: serde::de::DeserializeOwned + core::fmt::Debug,
    S: serde::de::DeserializeOwned + core::fmt::Debug,
{
    match (serde_json::from_str::<V>(raw_json), serde_json::from_str::<S>(raw_json)) {
        (Ok(v), Ok(s)) => eq(&v, &s),
        (Err(ve), Err(se)) => assert_eq!(
            classify_serde_error(&ve),
            classify_serde_error(&se),
            "{label} raw JSON error mismatch on {raw_json:?}: {ve} vs {se}"
        ),
        (v, s) => panic!("{label} raw JSON mismatch on {raw_json:?}: {v:?} vs {s:?}"),
    }
}

/// Assert raw unquoted JSON wire-deserialization parity (admission, decoded values, and structured error cause/payload) across all 9 construct types.
///
/// # Panics
///
/// Panics if `verin` and standalone implementations disagree on admitting, decoding, or classifying errors for `raw_json`.
pub fn assert_raw_json_equiv(raw_json: &str) {
    assert_raw_json_pair::<verin_ref::DiscountRate, standalone::DiscountRate>(
        "DiscountRate",
        raw_json,
        |v, s| assert_eq!(*v.as_inner(), s.get()),
    );
    assert_raw_json_pair::<verin_ref::Port, standalone::Port>("Port", raw_json, |v, s| {
        assert_eq!(*v.as_inner(), s.get());
    });
    assert_raw_json_pair::<verin_ref::UserPort, standalone::UserPort>(
        "UserPort",
        raw_json,
        |v, s| assert_eq!(*v.as_inner(), s.get()),
    );
    assert_raw_json_pair::<verin_ref::CarrierCode, standalone::CarrierCode>(
        "CarrierCode",
        raw_json,
        |v, s| assert_eq!(v.as_ref(), s.as_str()),
    );
    assert_raw_json_pair::<verin_ref::GitTreeId, standalone::GitTreeId>(
        "GitTreeId",
        raw_json,
        |v, s| assert_eq!(v.as_ref(), s.to_string()),
    );
    assert_raw_json_pair::<verin_ref::SourcePath, standalone::SourcePath>(
        "SourcePath",
        raw_json,
        |v, s| assert_eq!(v.as_ref(), s.as_str()),
    );
    assert_raw_json_pair::<verin_ref::FareTier, standalone::FareTier>(
        "FareTier",
        raw_json,
        |v, s| assert_eq!(json_round_trip(v), json_round_trip(s)),
    );
    assert_raw_json_pair::<verin_ref::OrderLines, standalone::OrderLines>(
        "OrderLines",
        raw_json,
        assert_order_lines_items_eq,
    );
    assert_raw_json_pair::<verin_ref::EditSpan, standalone::EditSpan>(
        "EditSpan",
        raw_json,
        |v, s| assert_eq!((*v.start(), *v.end()), (s.start(), s.end())),
    );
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

#[cfg(test)]
mod tests {
    use super::json_round_trip;
    use std::collections::BTreeMap;

    #[test]
    #[should_panic(expected = "write JSON for comparison")]
    fn failed_writes_cannot_compare_equal() {
        // JSON object keys must be strings, so tuple keys always fail to serialize.
        let left = BTreeMap::from([((1, 2), 3)]);
        let right = BTreeMap::from([((4, 5), 6)]);
        assert_eq!(json_round_trip(&left), json_round_trip(&right));
    }
}
