#![allow(dead_code)]

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventSequenceState {
    pub last_sequence: u64,
    pub last_hash: [u8; 32],
}

pub fn next_sequence(state: Option<EventSequenceState>, event_hash: [u8; 32]) -> (u64, EventSequenceState) {
    let last = match state {
        Some(s) => s.last_sequence,
        None => 0,
    };
    let sequence = last.saturating_add(1);
    let next = EventSequenceState {
        last_sequence: sequence,
        last_hash: event_hash,
    };
    (sequence, next)
}

pub fn is_expected_next(state: &EventSequenceState, candidate: u64) -> bool {
    candidate == state.last_sequence.saturating_add(1)
}
