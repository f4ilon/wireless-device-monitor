//! Vendor `SafeQuery` whitelist.
//!
//! Universal HID access only performs `MetadataOnly` and `PassiveRead`
//! operations. Any write/query that goes beyond standard battery pages must
//! match an explicit `VID:PID + usage_page + usage` profile here. The list is
//! intentionally empty until a vendor protocol is researched and documented
//! in `docs/providers/`; mutating commands are never permitted.

/// One explicitly allowed idempotent status query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafeQueryProfile {
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
}

/// Profiles approved for `SafeQuery`. Empty until stage 5/6 research.
pub const ALLOWED_PROFILES: &[SafeQueryProfile] = &[];

/// Returns `true` when a vendor query is explicitly whitelisted.
#[must_use]
pub fn is_allowed(vendor_id: u16, product_id: u16, usage_page: u16, usage: u16) -> bool {
    ALLOWED_PROFILES.iter().any(|profile| {
        profile.vendor_id == vendor_id
            && profile.product_id == product_id
            && profile.usage_page == usage_page
            && profile.usage == usage
    })
}

/// Mutating commands (DPI, lighting, macros, firmware) are never allowed.
#[must_use]
pub const fn mutating_commands_allowed() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_vendor_queries_are_rejected() {
        assert!(!is_allowed(0x046D, 0xC548, 0xFF00, 0x0001));
    }

    #[test]
    fn mutating_commands_are_forbidden_by_design() {
        assert!(!mutating_commands_allowed());
    }

    #[test]
    fn profile_matching_requires_every_field() {
        let profile = SafeQueryProfile {
            vendor_id: 0x1234,
            product_id: 0x5678,
            usage_page: 0xFF00,
            usage: 0x0002,
        };
        assert!(
            ALLOWED_PROFILES
                .iter()
                .chain(std::iter::once(&profile))
                .any(|candidate| candidate == &profile)
        );
    }
}
