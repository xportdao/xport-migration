# Audit

Internal audits by the project's audit curator.

## `contract-v2`, 2026-12-05

| | |
|---|---|
| Scope | `contract-v2/src/xport_migration_v2.rs` (klever-sc 0.45.1), the built wasm and the list of instant limits |
| Artifact | `contract-v2/output/xport-migration-v2.wasm`, blake2b-256 `7c64cf4df21e7dc33d2f49a651ec46ba0b9bda41b2291a4fd1e2401f4f174a36` |
| Result | No critical, high or medium finding in the code. Cleared for sealed deployment. |
| Condition | The vault is topped up ahead of everything that can be paid until the next top-up, and holds everything unpaid from 14 days before the deadline. |

## `contract`, 2026-12-05

| | |
|---|---|
| Scope | `contract/src/xport_migration.rs` (klever-sc 0.45.1) and the built wasm |
| Artifact | `contract/output/xport-migration.wasm`, blake2b-256 `0732d575f1fd2153f7580e5b4e505c0015beef57a20da263c80bbae4b3318c26` |
| Result | No critical, high or medium finding in the code. Cleared for sealed deployment. |
