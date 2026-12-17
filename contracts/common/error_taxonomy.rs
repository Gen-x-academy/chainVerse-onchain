#![allow(dead_code)]

/// Capstone shared error-code ranges (CAPSTONE-123).
/// Contracts keep local enum values for ABI stability; new capstone contracts
/// should map domain errors into these ranges and avoid collisions.
pub const COMMON_LIFECYCLE_MIN: u32 = 1;
pub const COMMON_LIFECYCLE_MAX: u32 = 19;
pub const AUTHORIZATION_MIN: u32 = 20;
pub const AUTHORIZATION_MAX: u32 = 39;
pub const STATE_VERSION_MIN: u32 = 40;
pub const STATE_VERSION_MAX: u32 = 59;
pub const VALIDATION_BOUNDS_MIN: u32 = 60;
pub const VALIDATION_BOUNDS_MAX: u32 = 79;
pub const TIME_EXPIRY_MIN: u32 = 80;
pub const TIME_EXPIRY_MAX: u32 = 99;
pub const FUNDS_SETTLEMENT_MIN: u32 = 100;
pub const FUNDS_SETTLEMENT_MAX: u32 = 119;
pub const DEPENDENCY_INTEGRATION_MIN: u32 = 120;
pub const DEPENDENCY_INTEGRATION_MAX: u32 = 139;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorDomain {
    CommonLifecycle,
    Authorization,
    StateVersion,
    ValidationBounds,
    TimeExpiry,
    FundsSettlement,
    DependencyIntegration,
    Unknown,
}

pub fn domain_for_code(code: u32) -> ErrorDomain {
    match code {
        COMMON_LIFECYCLE_MIN..=COMMON_LIFECYCLE_MAX => ErrorDomain::CommonLifecycle,
        AUTHORIZATION_MIN..=AUTHORIZATION_MAX => ErrorDomain::Authorization,
        STATE_VERSION_MIN..=STATE_VERSION_MAX => ErrorDomain::StateVersion,
        VALIDATION_BOUNDS_MIN..=VALIDATION_BOUNDS_MAX => ErrorDomain::ValidationBounds,
        TIME_EXPIRY_MIN..=TIME_EXPIRY_MAX => ErrorDomain::TimeExpiry,
        FUNDS_SETTLEMENT_MIN..=FUNDS_SETTLEMENT_MAX => ErrorDomain::FundsSettlement,
        DEPENDENCY_INTEGRATION_MIN..=DEPENDENCY_INTEGRATION_MAX => ErrorDomain::DependencyIntegration,
        _ => ErrorDomain::Unknown,
    }
}

pub fn is_domain(code: u32, domain: ErrorDomain) -> bool {
    domain_for_code(code) == domain
}
