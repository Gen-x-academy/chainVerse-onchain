# career-engagement-scheduling

Stores only ids, hashes, counts and times. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Analytics (#1561) | `add_stats`, `stats` | none |
| Abuse protection (#1562) | `report_content`, `moderate`, `is_published` | `moderate` |
| Scheduling (#1563) | `book`, `confirm_booking` | none |
| Calendar (#1564) | `connect_calendar`, `import_busy` | none |

## Operations
New contract with its own storage: no migration. Rollback is to stop calling it.
Call `initialize`, then `set_operator` for interviewers and moderators.
Times are UTC seconds; clients handle time zones and add buffers to the window.
A new `import_busy` replaces earlier windows, including confirmed bookings, so connectors
must include them.
