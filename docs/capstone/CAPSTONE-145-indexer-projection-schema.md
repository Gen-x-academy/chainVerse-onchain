# CAPSTONE-145: Versioned Indexer Projections

## Summary

Publish a versioned, machine-readable schema for capstone indexer projections.

## Files

- `docs/capstone/capstone-indexer-projection.schema.json`
- `docs/capstone/CAPSTONE-145-indexer-projection-schema.md`

## Version 1 mappings

| Event version | Projection | Primary key | Fields |
| --- | --- | --- | --- |
| 1 | project | `tenant_id`, `project_id` | `title_hash`, `status`, `created_at` |
| 1 | membership | `tenant_id`, `project_id`, `actor` | `role`, `active` |
| 1 | review | `tenant_id`, `project_id`, `review_id` | `reviewer`, `decision_hash`, `submitted_at` |
| 1 | funding | `tenant_id`, `project_id`, `intent_id` | `asset`, `amount`, `state` |
| 1 | provenance | `tenant_id`, `project_id`, `source_id` | `commitment`, `attester`, `recorded_at` |
| 1 | credential | `tenant_id`, `project_id`, `credential_id` | `holder`, `issuer`, `revoked` |

## Compatibility rules

- Schema version and event version are required and must be positive integers.
- Unknown event versions are rejected by indexers.
- Deprecated versions must declare `deprecated` and `deprecated_after_event_version`.
- Projection field types are limited to bounded primitives declared in the JSON schema.

## Validation

Indexers validate each projection against the JSON schema before applying it. Missing required fields, unknown types, or semantic collisions reject the batch.
