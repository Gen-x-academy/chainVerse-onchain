# CAPSTONE-146: Monotonic Project Event Sequences

## Summary

Provide a shared sequence helper for assigning monotonic, gap-free event numbers to project-scoped capstone mutations.

## Module

- `contracts/common/event_sequence.rs`

## Behavior

- `next_sequence` accepts the current optional state and a bounded event hash.
- The first event receives sequence `1`; subsequent events increment by one using saturating arithmetic.
- The returned state stores the last sequence and last event hash.
- `is_expected_next` lets indexers reject gaps, duplicates, and reordering.

## Notes

- Tenant and project scoping remains in the calling contract's storage key.
- The helper stores no private payload, only the event commitment and sequence.
