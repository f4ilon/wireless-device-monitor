use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime},
};

use thiserror::Error;

use super::device::ProviderId;

/// A reading newer than this is considered fresh when sources disagree.
pub const FRESH_TTL: Duration = Duration::from_secs(15 * 60);
/// A reading older than this is marked stale but is never discarded.
pub const STALE_TTL: Duration = Duration::from_secs(30 * 60);
/// A fresher, less trusted source must differ by more than this to win.
const SIGNIFICANT_DIFF_PERCENT: u8 = 5;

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

    /// Returns how long ago the reading was observed.
    #[must_use]
    pub fn age(&self, now: SystemTime) -> Duration {
        now.duration_since(self.observed_at).unwrap_or_default()
    }

    /// Returns `true` when the reading is recent enough to outrank a less
    /// trusted source.
    #[must_use]
    pub fn is_fresh(&self, now: SystemTime) -> bool {
        self.age(now) <= FRESH_TTL
    }

    /// Returns `true` when the reading is too old to be presented as current.
    #[must_use]
    pub fn is_expired(&self, now: SystemTime) -> bool {
        self.age(now) > STALE_TTL
    }

    /// Decides whether this reading should replace `existing` for one slot.
    ///
    /// Rules from the architecture document:
    /// 1. A fresh higher-confidence reading wins.
    /// 2. Equal confidence: the later observation wins.
    /// 3. A lower-confidence reading wins only when the trusted reading is
    ///    stale and the values differ significantly.
    #[must_use]
    pub fn supersedes(&self, existing: &Self, now: SystemTime) -> bool {
        match self.confidence.cmp(&existing.confidence) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => {
                self.is_fresh(now)
                    && !existing.is_fresh(now)
                    && self.percent.abs_diff(existing.percent) > SIGNIFICANT_DIFF_PERCENT
            }
            std::cmp::Ordering::Equal => self.observed_at >= existing.observed_at,
        }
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
    /// Builds a known state with a single main-slot reading.
    #[must_use]
    pub fn known(primary: BatteryReading) -> Self {
        let slots = BTreeMap::from([(BatterySlot::Main, primary.clone())]);
        Self::Known {
            primary,
            slots,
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

    /// Marks cached readings as stale after the device stops being reachable.
    ///
    /// Returns `true` when the state changed so the caller can repaint.
    pub fn mark_stale(&mut self) -> bool {
        match self {
            Self::Known { is_stale, .. } if !*is_stale => {
                *is_stale = true;
                true
            }
            Self::Known { .. } | Self::Unsupported | Self::Unknown => false,
        }
    }

    /// Marks the state stale when any cached slot has outlived [`STALE_TTL`].
    ///
    /// Returns `true` when the state changed.
    pub fn mark_expired(&mut self, now: SystemTime) -> bool {
        match self {
            Self::Known {
                primary,
                slots,
                is_stale,
            } if !*is_stale
                && (primary.is_expired(now)
                    || slots.values().any(|reading| reading.is_expired(now))) =>
            {
                *is_stale = true;
                true
            }
            Self::Known { .. } | Self::Unsupported | Self::Unknown => false,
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

    fn reading_at(percent: u8, confidence: Confidence, observed: u64) -> BatteryReading {
        BatteryReading::new(
            percent,
            None,
            UNIX_EPOCH + Duration::from_secs(observed),
            confidence,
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

    #[test]
    fn fresh_trusted_reading_beats_fresher_medium_reading() {
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_100);
        let trusted = reading_at(80, Confidence::High, 1_700_000_000);
        let medium = reading_at(60, Confidence::Medium, 1_700_000_100);

        assert!(!medium.supersedes(&trusted, now));
    }

    #[test]
    fn expired_trusted_reading_yields_to_significantly_different_medium() {
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + 20 * 60);
        let trusted = reading_at(80, Confidence::High, 1_700_000_000);
        let medium = reading_at(60, Confidence::Medium, 1_700_000_000 + 20 * 60);

        assert!(medium.supersedes(&trusted, now));
    }

    #[test]
    fn stale_lower_confidence_does_not_override_stale_trusted() {
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + 40 * 60);
        let trusted = reading_at(80, Confidence::High, 1_700_000_000);
        let stale_medium = reading_at(40, Confidence::Medium, 1_700_000_000 + 1);

        assert!(!stale_medium.supersedes(&trusted, now));
    }

    #[test]
    fn equal_confidence_prefers_the_later_observation() {
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_100);
        let older = reading_at(80, Confidence::Medium, 1_700_000_000);
        let newer = reading_at(79, Confidence::Medium, 1_700_000_100);

        assert!(newer.supersedes(&older, now));
        assert!(!older.supersedes(&newer, now));
    }

    #[test]
    fn stale_marking_keeps_cached_values() {
        let mut state = BatteryState::known(reading(42));
        assert!(state.mark_stale());
        assert!(!state.mark_stale());
        assert_eq!(state.primary().map(BatteryReading::percent), Some(42));
        assert!(matches!(state, BatteryState::Known { is_stale: true, .. }));
    }

    #[test]
    fn expired_slots_mark_the_state_stale() {
        let observed = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut state = BatteryState::known(reading_at(42, Confidence::High, 1_700_000_000));
        assert!(!state.mark_expired(observed + FRESH_TTL));
        assert!(state.mark_expired(observed + STALE_TTL + Duration::from_secs(1)));
    }
}
