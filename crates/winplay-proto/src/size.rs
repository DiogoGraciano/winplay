//! Tamanhos em bytes, escritos como no `winplay.yaml` (`120G`, `300M`).
//!
//! As unidades são binárias (K = 1024), como no `sgdisk`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

pub const KIB: u64 = 1024;
pub const MIB: u64 = 1024 * KIB;
pub const GIB: u64 = 1024 * MIB;
pub const TIB: u64 = 1024 * GIB;

const UNITS: [(u64, &str); 4] = [(TIB, "T"), (GIB, "G"), (MIB, "M"), (KIB, "K")];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ByteSize(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SizeParseError {
    #[error("tamanho vazio")]
    Empty,
    #[error("tamanho inválido `{0}`: use um número seguido de K, M, G ou T (ex.: 120G)")]
    Invalid(String),
    #[error("tamanho grande demais: `{0}`")]
    Overflow(String),
}

impl ByteSize {
    pub const fn bytes(self) -> u64 {
        self.0
    }

    pub const fn mib(n: u64) -> Self {
        Self(n * MIB)
    }

    pub const fn gib(n: u64) -> Self {
        Self(n * GIB)
    }

    /// Valor legível para relatórios, com uma casa decimal (`931,5 GiB`).
    pub fn human(self) -> String {
        const NAMES: [(u64, &str); 4] = [(TIB, "TiB"), (GIB, "GiB"), (MIB, "MiB"), (KIB, "KiB")];
        for (unit, name) in NAMES {
            if self.0 >= unit {
                let tenths = (self.0 as u128 * 10 + unit as u128 / 2) / unit as u128;
                let (int, frac) = (tenths / 10, tenths % 10);
                return if frac == 0 {
                    format!("{int} {name}")
                } else {
                    format!("{int},{frac} {name}")
                };
            }
        }
        format!("{} B", self.0)
    }
}

impl fmt::Display for ByteSize {
    /// Forma compacta e exata, que pode ser lida de volta (`120G`, `1536M`, `4097B`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 > 0 {
            for (unit, suffix) in UNITS {
                if self.0.is_multiple_of(unit) {
                    return write!(f, "{}{suffix}", self.0 / unit);
                }
            }
        }
        write!(f, "{}B", self.0)
    }
}

impl FromStr for ByteSize {
    type Err = SizeParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let s = input.trim();
        if s.is_empty() {
            return Err(SizeParseError::Empty);
        }
        let split = s
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .unwrap_or(s.len());
        let (number, suffix) = s.split_at(split);
        let invalid = || SizeParseError::Invalid(input.to_string());
        if number.is_empty() {
            return Err(invalid());
        }
        let unit = match suffix.trim().to_ascii_uppercase().as_str() {
            "" | "B" => 1,
            "K" | "KB" | "KIB" => KIB,
            "M" | "MB" | "MIB" => MIB,
            "G" | "GB" | "GIB" => GIB,
            "T" | "TB" | "TIB" => TIB,
            _ => return Err(invalid()),
        };
        if number.contains(['.', ',']) {
            if unit == 1 {
                return Err(invalid());
            }
            let value: f64 = number.replace(',', ".").parse().map_err(|_| invalid())?;
            let bytes = (value * unit as f64).round();
            if !bytes.is_finite() || bytes < 0.0 || bytes > u64::MAX as f64 {
                return Err(SizeParseError::Overflow(input.to_string()));
            }
            Ok(Self(bytes as u64))
        } else {
            let value: u64 = number.parse().map_err(|_| invalid())?;
            value
                .checked_mul(unit)
                .map(Self)
                .ok_or_else(|| SizeParseError::Overflow(input.to_string()))
        }
    }
}

impl Serialize for ByteSize {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ByteSize {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = ByteSize;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("um tamanho como 120G")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<ByteSize, E> {
                v.parse().map_err(E::custom)
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<ByteSize, E> {
                Ok(ByteSize(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<ByteSize, E> {
                u64::try_from(v).map(ByteSize).map_err(E::custom)
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_units() {
        assert_eq!("120G".parse(), Ok(ByteSize(120 * GIB)));
        assert_eq!("120g".parse(), Ok(ByteSize(120 * GIB)));
        assert_eq!("300 MiB".parse(), Ok(ByteSize(300 * MIB)));
        assert_eq!("1.5T".parse(), Ok(ByteSize(1536 * GIB)));
        assert_eq!("1,5T".parse(), Ok(ByteSize(1536 * GIB)));
        assert_eq!("4096".parse(), Ok(ByteSize(4096)));
    }

    #[test]
    fn rejects_garbage() {
        assert!("".parse::<ByteSize>().is_err());
        assert!("G".parse::<ByteSize>().is_err());
        assert!("12X".parse::<ByteSize>().is_err());
        assert!("1.5".parse::<ByteSize>().is_err());
        assert!("99999999999T".parse::<ByteSize>().is_err());
    }

    #[test]
    fn display_round_trips() {
        for s in ["120G", "1536G", "300M", "4097B", "0B", "2T"] {
            let size: ByteSize = s.parse().unwrap();
            assert_eq!(size.to_string(), s);
        }
    }

    #[test]
    fn human() {
        assert_eq!(ByteSize(1_000_204_886_016).human(), "931,5 GiB");
        assert_eq!(ByteSize::gib(64).human(), "64 GiB");
        assert_eq!(ByteSize(512).human(), "512 B");
    }
}
