use std::{collections::BTreeMap, time::SystemTime};

use thiserror::Error;

use super::device::ProviderId;

/// One independently reported battery inside a composite device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum BatterySlot {
    #[default]
    Main,
    Left,
    Right,
    Case,
}

impl BatterySlot {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Left => "left",
            Self::Right => "right",
            Self::Case => "case",
        }
    }

    /// Parses a value stored in SQLite.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "main" => Some(Self::Main),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "case" => Some(Self::Case),
            _ => None,
        }
    }
}

/// How trustworthy a battery reading is.
///
/// Ordering is significant: `High > Medium > Low`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    /// Numeric rank stored in SQLite: `Low = 1`, `Medium = 2`, `High = 3`.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }

    /// Parses the stored numeric rank.
    #[must_use]
    pub const fn from_rank(rank: u8) -> Option<Self> {
        match rank {
            1 => Some(Self::Low),
            2 => Some(Self::Medium),
            3 => Some(Self::High),
            _ => None,
        }
    }
}

/// A validated battery reading from one provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatteryReading {
    percent: u8,
    charging: Option<bool>,
    observed_at: SystemTime,
    confidence: Confidence,
    source: ProviderId,
}

impl BatteryReading {
    /// Creates a reading, rejecting percentages outside `0..=100`.
    ///
    /// # Errors
    ///
    /// Returns [`BatteryError::OutOfRange`] when `percent` exceeds 100.
    pub fn new(
        percent: u8,
        charging: Option<bool>,
        observed_at: SystemTime,
        confidence: Confidence,
        source: ProviderId,
    ) -> Result<Self, BatteryError> {
        if percent > 100 {
            return Err(BatteryError::OutOfRange(percent));
        }

        Ok(Self {
            percent,
            charging,
            observed_at,
            confidence,
            source,
        })
    }

    #[must_use]
    pub const fn percent(&self) -> u8 {
        self.percent
    }

    #[must_use]
    pub const fn charging(&self) -> Option<bool> {
        self.charging
    }

    #[must_use]
    pub const fn observed_at(&self) -> SystemTime {
        self.observed_at
    }

    #[must_use]
    pub const fn confidence(&self) -> Confidence {
        self.confidence
    }

    #[must_use]
    pub const fn source(&self) -> &ProviderId {
        &self.source
    }
}

/// Battery information for a device, including composite slots.
#[derive(Debug, Clone)]
pub enum BatteryState {
    Known {
        primary: BatteryReading,
        slots: BTreeMap<BatterySlot, BatteryReading>,
        is_stale: bool,
    },
    /// The device is known, but its protocol does not expose a battery level.
    Unsupported,
    /// The battery has not been read yet, or the last read failed transiently.
    Unknown,
}

impl BatteryState {
    /// Builds a known state with a single primary reading.
    #[must_use]
    pub fn known(primary: BatteryReading) -> Self {
        Self::Known {
            primary,
            slots: BTreeMap::new(),
            is_stale: false,
        }
    }

    /// Returns the primary reading when the level is known.
    #[must_use]
    pub const fn primary(&self) -> Option<&BatteryReading> {
        match self {
            Self::Known { primary, .. } => Some(primary),
            Self::Unsupported | Self::Unknown => None,
        }
    }
}

/// Errors produced while constructing a battery reading.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BatteryError {
    #[error("battery percentage {0} is outside 0..=100")]
    OutOfRange(u8),
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn reading(percent: u8) -> BatteryReading {
        BatteryReading::new(
            percent,
            Some(false),
            UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            Confidence::High,
            ProviderId::from("test"),
        )
        .expect("test percentage must be valid")
    }

    #[test]
    fn rejects_out_of_range_percentage() {
        let result = BatteryReading::new(
            101,
            None,
            UNIX_EPOCH,
            Confidence::Low,
            ProviderId::from("test"),
        );

        assert_eq!(result, Err(BatteryError::OutOfRange(101)));
    }

    #[test]
    fn accepts_boundary_percentages() {
        assert_eq!(reading(0).percent(), 0);
        assert_eq!(reading(100).percent(), 100);
    }

    #[test]
    fn confidence_is_ordered() {
        assert!(Confidence::High > Confidence::Medium);
        assert!(Confidence::Medium > Confidence::Low);
    }

    #[test]
    fn known_state_exposes_primary_reading() {
        let state = BatteryState::known(reading(42));
        assert_eq!(state.primary().map(BatteryReading::percent), Some(42));
    }
}
