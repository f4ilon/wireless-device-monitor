//! Low-battery alert hysteresis.
//!
//! An alert is armed while the device is healthy. Crossing the threshold while
//! armed notifies once and disarms the alert; charging or recovering to at
//! least `threshold + 5 %` arms it again.

/// Recovery margin above the threshold that re-arms the alert.
pub const HYSTERESIS_PERCENT: u8 = 5;

/// Effective threshold for a device given the global value.
#[must_use]
pub fn threshold_for(global: u8, device_override: Option<u8>) -> u8 {
    device_override.unwrap_or(global).clamp(1, 99)
}

/// Evaluates one reading.
///
/// Returns `(notify, armed_after)`. `charging` is `None` when unknown.
#[must_use]
pub fn evaluate(percent: u8, charging: Option<bool>, threshold: u8, armed: bool) -> (bool, bool) {
    let threshold = threshold.clamp(1, 99);
    let recovery = threshold.saturating_add(HYSTERESIS_PERCENT).min(100);
    if charging == Some(true) || percent >= recovery {
        return (false, true);
    }
    if armed && percent <= threshold {
        return (true, false);
    }
    (false, armed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_the_threshold_notifies_once() {
        assert_eq!(evaluate(20, Some(false), 20, true), (true, false));
        assert_eq!(evaluate(19, Some(false), 20, true), (true, false));
        assert_eq!(evaluate(10, Some(false), 20, true), (true, false));
    }

    #[test]
    fn stays_disarmed_until_hysteresis_is_cleared() {
        assert_eq!(evaluate(15, Some(false), 20, false), (false, false));
        assert_eq!(evaluate(24, Some(false), 20, false), (false, false));
        assert_eq!(evaluate(25, Some(false), 20, false), (false, true));
        assert_eq!(evaluate(80, Some(false), 20, false), (false, true));
    }

    #[test]
    fn charging_rearms_the_alert() {
        assert_eq!(evaluate(15, Some(true), 20, false), (false, true));
        assert_eq!(evaluate(5, Some(true), 20, true), (false, true));
    }

    #[test]
    fn unknown_charging_still_notifies() {
        assert_eq!(evaluate(18, None, 20, true), (true, false));
    }

    #[test]
    fn device_override_wins_and_is_clamped() {
        assert_eq!(threshold_for(20, Some(10)), 10);
        assert_eq!(threshold_for(20, None), 20);
        assert_eq!(threshold_for(20, Some(0)), 1);
        assert_eq!(threshold_for(20, Some(200)), 99);
    }

    #[test]
    fn upper_threshold_never_overflows() {
        assert_eq!(evaluate(99, Some(false), 99, true), (true, false));
        assert_eq!(evaluate(100, Some(false), 99, false), (false, true));
    }
}
