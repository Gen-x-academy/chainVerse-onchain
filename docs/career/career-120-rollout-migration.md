# CAREER-120: Career Rollout and Migration Plan

## Goal
Publish the rollout and migration plan for the Career Launchpad and Talent Marketplace on-chain primitives.

## Scope
This item is documentation-first. No new contract state is required for the rollout plan itself. Existing Career primitives provide the on-chain state; rollout controls live in off-chain configuration and tenant administration.

## Flags
- `career_rollout_enabled`: global kill switch for Career flows.
- `career_pilot_tenants`: allowlist of tenant IDs permitted in pilot.
- `career_feature_<name>`: per-capability flags for offers, placements, escrow, stipends, disputes, safety, and privacy flows.

## Pilot tenants
- Select a small set of tenants with signed pilot agreements.
- Require tenant admin accounts and scoped role grants before enablement.
- Keep pilot tenants isolated; cross-tenant reads must fail.

## Compatibility
- Contract ABIs are additive: new optional fields and new error codes only.
- Existing records remain readable after upgrades.
- Off-chain indexers must tolerate new event variants.

## Migrations
- Deploy new contract versions alongside old versions.
- Initialize admin and grant roles for new contracts.
- Backfill only commitments, IDs, hashes, and public proofs; never migrate private payloads.
- Run migration in batches with idempotent request IDs.

## Monitoring
- Track transaction success/failure rates, event counts, storage growth, and TTL expirations.
- Alert on authorization failures, tenant boundary violations, and replay conflicts.
- Monitor off-chain indexer lag and event schema mismatches.

## Support readiness
- Document runbooks for pause, role revocation, and rollback.
- Provide support contacts and escalation paths.
- Keep audit logs for all admin and tenant actions.

## Rollback triggers
- Repeated authorization failures or tenant boundary breaches.
- Data integrity errors or migration conflicts.
- Off-chain dependency outages that break critical flows.
- Security incidents or suspected fraud spikes.

## Rollback procedure
- Disable feature flags and pilot tenant access.
- Revoke scoped roles or pause affected contracts.
- Keep on-chain records intact for audit.
- Restore previous off-chain configuration and indexers.

## Phased general availability
1. Internal dogfood with a single tenant.
2. Limited pilot with selected tenants.
3. Regional general availability.
4. Global general availability with all flags enabled.

## Privacy boundaries
- No resumes, application answers, identity evidence, accommodations, interview notes, or private financial documents enter on-chain state or logs.
- Events contain IDs, addresses, status codes, versions, and hashes only.

## Dependencies
- Off-chain tenant administration, identity, document storage, and indexing.
- Existing Career and shared protocol primitives.

## Corresponding work
- Other ChainVerse repositories implement off-chain rollout orchestration, monitoring, and support tooling for CAREER-120.
