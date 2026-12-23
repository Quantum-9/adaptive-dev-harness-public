# Agent isolation

This is a boundary specification, not a machine setup guide or a claim that a runner has been verified. The [build decision](grill/grill-notes.md#round-60-second-judge-session-plan-decisions) and [ADR-0002](adr/0002-second-supervised-judge-session.md#consequences) distinguish supervised construction from the M1 Product feature.

## Construction of the Harness

Give each Tester and implementer a fresh, physically separate, disposable workspace. The build plan uses Docker Sandboxes. A product name, separate session, role prompt, clean checkout, deny hook or filesystem path does not prove containment. The earlier Windows-user setup is retired for this purpose. Do not restore it from historical notes.

| Role | Inputs | Returns |
| --- | --- | --- |
| Controller | Everything that the roles return, and the results of the checks. | Approved inputs for each role and recorded results. No product code, spec or test of its own. |
| Designer | The request, the record of decisions and the present interfaces. No tests. | A spec with named interfaces, marked as a draft until its review. |
| Design reviewer | The draft spec and the record. No tests or code for it exist yet. | Findings on gaps, contradictions and ambiguity, before anyone builds on the spec. |
| Tester | Approved behavior and only the named interface material. No implementation or Git history. | Test changes, their lint result and a record of access for the coordinator. |
| Implementer | Approved behavior and the minimum reviewed production files after the independent red result. No test source, hidden data, test logs or Git history. | Production changes and behavior-level evidence. |
| Reviewer | Independently scoped diff, spec, relevant results and sanitized access or exchange records. No author reasoning, sealed material or peer verdict. | Findings and a decision for the owner. |

Every brief for a review follows one template: the spec, the diff, links to the record and the questions. It holds no reasoning of the author and no list of things not to report. A known limit may be named only with a link to the owner's decision on it. The answer is kept word for word. The [M0 decisions](grill/grill-notes.md#m0-checks-and-platforms-owner-decisions-2026-12-22), item 14, say which model family takes each role.

Only the Controller, the trusted coordinator, moves approved inputs and validates returned data against trusted copies. Keep the Vault, credentials and live checkout outside all role workspaces. Do not run Git with owner permissions in a role-writable directory. Inspect the resulting diff and access record, not a role's assertion of what happened. On a boundary violation, discard the affected evidence and start fresh.

The Tester owns test code, proofs and their diagnostics. The implementer receives only observed behavior, never a patch containing hidden tests. The independent red result must identify the intended failure on unchanged production before the fix. No role grants itself permission to change protection rules, lower coverage, approve a merge or publish. An owner-approved change to review staffing does not weaken any workspace boundary.

## Verification still required

Verify actual file views, process and network boundaries, absence of shared credentials and the identity of the selected runner before dispatch. Record what was observed and what could not be checked. An offline simulation cannot prove live model routing. A reviewer reading a sanitized packet cannot certify the machine on which it was produced.

## M1 scope

The planned Product role sandbox has separate OS-backed or container-backed enforcement, a controller-only Vault, controlled egress and runtime verification on supported platforms. Reverify M0 there. Project-specific [command timeout settings](../tests/shell/claude-guard.spec.md#project-settings) specify a foreground wait limit; they do not terminate a process or prove isolation.
