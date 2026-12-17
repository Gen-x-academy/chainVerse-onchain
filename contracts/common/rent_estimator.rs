#![allow(dead_code)]

pub const STORAGE_ENTRY_BASE: u64 = 100;
pub const STORAGE_BYTE_UNIT: u64 = 8;
pub const TTL_LEDGER_UNIT: u64 = 4;
pub const MAX_ESTIMATED_ENTRIES: u32 = 256;
pub const MAX_ESTIMATED_BYTES: u32 = 65_536;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RentEstimate {
    pub entries: u64,
    pub bytes: u64,
    pub ttl_horizon: u32,
    pub operation_units: u64,
    pub total_units: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationPath {
    Read,
    Write,
    Extend,
    Remove,
}

pub fn estimate(entries: u32, bytes: u32, ttl_horizon: u32, path: OperationPath) -> RentEstimate {
    let entries = entries.min(MAX_ESTIMATED_ENTRIES) as u64;
    let bytes = bytes.min(MAX_ESTIMATED_BYTES) as u64;
    let operation_units = match path {
        OperationPath::Read => 1,
        OperationPath::Write => 2,
        OperationPath::Extend => 1,
        OperationPath::Remove => 1,
    };
    let ttl_units = (ttl_horizon as u64) / TTL_LEDGER_UNIT;
    let total_units = entries
        .saturating_mul(STORAGE_ENTRY_BASE)
        .saturating_add(bytes.saturating_mul(STORAGE_BYTE_UNIT))
        .saturating_add(ttl_units)
        .saturating_add(operation_units);
    RentEstimate {
        entries,
        bytes,
        ttl_horizon,
        operation_units,
        total_units,
    }
}
