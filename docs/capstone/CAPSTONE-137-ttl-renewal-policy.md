# CAPSTONE-137: Uniform Capstone TTL Renewal Policy

## Summary

Publishes one bounded TTL renewal policy for capstone contracts so persistent state is renewed consistently.

## Module

- `contracts/common/ttl_policy.rs`

## Policy

- Minimum threshold: 518,400 ledgers
- Bump amount: 2,592,000 ledgers
- Maximum threshold: 6,220,800 ledgers

## Behavior

- `uniform()` returns the shared policy values.
- `should_renew(current, threshold)` reports when an entry reaches its renewal point.
- `renewed(threshold)` returns a bounded new threshold and the standard bump amount.

## Notes

- The helpers use saturating arithmetic and clamp to the published maximum.
- Contracts can call these helpers from instance or persistent TTL update paths without duplicating constants.
