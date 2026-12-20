use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    Unauthorized = 3,
    ContractPaused = 4,
    SignalNotFound = 5,
    SignalAlreadyExists = 6,
    AppealAlreadyFiled = 7,
    AppealNotFound = 8,
    SignalNotFlagged = 9,
    AppIdTooLong = 10,
    DescriptionTooLong = 11,
    EvidenceRefTooLong = 12,
    NotesTooLong = 13,
    InvalidScore = 14,
}
