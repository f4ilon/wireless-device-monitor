/// Aggregated connection state of a device.
///
/// Ordering is significant: `Connected > Sleeping > Paired > Disconnected >
/// Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ConnectionState {
    Connected,
    Sleeping,
    Paired,
    Disconnected,
    #[default]
    Unknown,
}

impl ConnectionState {
    /// Returns the stronger of two states observed by different providers.
    #[must_use]
    pub const fn merge(self, other: Self) -> Self {
        if self.rank() >= other.rank() {
            self
        } else {
            other
        }
    }

    /// Returns `true` for states in which the device is currently reachable.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Connected | Self::Sleeping)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Sleeping => "sleeping",
            Self::Paired => "paired",
            Self::Disconnected => "disconnected",
            Self::Unknown => "unknown",
        }
    }

    /// Parses a value stored in SQLite.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "connected" => Some(Self::Connected),
            "sleeping" => Some(Self::Sleeping),
            "paired" => Some(Self::Paired),
            "disconnected" => Some(Self::Disconnected),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }

    const fn rank(self) -> u8 {
        match self {
            Self::Connected => 4,
            Self::Sleeping => 3,
            Self::Paired => 2,
            Self::Disconnected => 1,
            Self::Unknown => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_prefers_active_states() {
        assert_eq!(
            ConnectionState::Disconnected.merge(ConnectionState::Connected),
            ConnectionState::Connected
        );
        assert_eq!(
            ConnectionState::Sleeping.merge(ConnectionState::Paired),
            ConnectionState::Sleeping
        );
    }

    #[test]
    fn merge_is_commutative() {
        let states = [
            ConnectionState::Connected,
            ConnectionState::Sleeping,
            ConnectionState::Paired,
            ConnectionState::Disconnected,
            ConnectionState::Unknown,
        ];

        for left in states {
            for right in states {
                assert_eq!(left.merge(right), right.merge(left));
            }
        }
    }

    #[test]
    fn sleeping_counts_as_active() {
        assert!(ConnectionState::Sleeping.is_active());
        assert!(!ConnectionState::Paired.is_active());
    }
}
