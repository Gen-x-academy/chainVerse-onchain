#![allow(dead_code)]

pub const CAPSTONE_TTL_MIN: u32 = 518_400;
pub const CAPSTONE_TTL_BUMP: u32 = 2_592_000;
pub const CAPSTONE_TTL_MAX: u32 = 6_220_800;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TtlPolicy {
    pub min: u32,
    pub bump: u32,
    pub max: u32,
}

pub const fn uniform() -> TtlPolicy {
    TtlPolicy {
        min: CAPSTONE_TTL_MIN,
        bump: CAPSTONE_TTL_BUMP,
        max: CAPSTONE_TTL_MAX,
    }
}

pub fn should_renew(current: u32, threshold: u32) -> bool {
    current <= threshold
}

pub fn renewed(threshold: u32) -> (u32, u32) {
    let p = uniform();
    if threshold < p.min {
        (p.min, p.bump)
    } else {
        (threshold.saturating_add(p.bump).min(p.max), p.bump)
    }
}
