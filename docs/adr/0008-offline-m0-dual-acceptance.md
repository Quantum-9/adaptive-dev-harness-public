# 8. Require both M0 acceptance modes in the offline Judge

Date: 2026-12-20
Status: Owner-approved implementation scope; offline rehearsal only, not accepted.
Authority: [shell gate](../shell.md), [G10 and G15](../good-code.md), [Grill rounds 40 and 61](../grill/grill-notes.md), and [ADR-0007](0007-m0-pinned-engine-fixture.md). This ADR supplements the invariant sources for this one disposable run. It does not change their authority or create precedent.

## Decision

Keep pre-push and CI entry points, all existing gate functions and their order, and the literal unfiltered `cargo nextest run --locked --workspace` invocation. After lint and supply-chain checks, a private Just dependency prepares the acceptance fixtures and one real pinned native `harness` build; it invokes the original Nextest gate exactly once. No filter, alternative passing gate, ignored case or nested Nextest. All ordinary existing test identities still run once. The default Cargo-built harness has no pin.

The preparation starts in a clean, verified guest with a private, stable parent. It exclusively owns fresh positive, usage and refusal roots and separate empty pinned output. Clear inherited acceptance coordinates and pin inputs. Choose the fixed inert fixture only; use a verified, locked native build of the same checkout and explicit profile for the real pinned `harness` in the private target. Reject missing, nonregular, linked or out-of-root artifacts and stale witnesses. Native fixture preparation has no dependency on a PATH-selected fake, Python, a host credential, a real engine or a remote. Use the native executable path and minimum native environment, not a Unix spelling masquerading as Windows coverage.

Only the acceptance test may consume the generated fixture and build descriptor, bound to this run; it is not a production runtime selector. Its positive case invokes the verified pinned harness. Usage and refusal invoke the default Cargo-provided harness. Change only fixture/provenance plumbing in that test. Preserve the exact test identities, inert direct self-check, no-witness precondition, missing-task diagnostic, exact one-argument byte witness and successful-dispatch assertion, and all usage/refusal assertions. The production CLI receives neither build settings nor runtime overrides. No production source, dependency, existing spec, hook, Nextest config, CI configuration, live file or GitHub change is authorized.

Bad preparation or build, missing artifact, failing original gate, missing required terminal test result, and any empty or stale run fail closed. Require fresh terminal evidence for the pinned positive and ordinary unpinned refusal; a bare process success, synthesized evidence, or a successful recorder is not enough. Retain normal per-gate diagnostics and logs. Compare existing default test identities and run existing shell gate cases without editing their oracle.

## Red-first and verification

An independent test drives the real Just entry point in a private scratch repository with inert local tool recorders. An old build reaches and records the original Nextest command but has no pinned-build phase; that named missing phase is the intended red. No missing tool, fixture or startup error counts. On the repaired entry point check the ordered old commands plus exactly one pinned build and one unfiltered Nextest, with correct mode separation. Check missing fixture/artifact, failed build, missing completion, and original gate failure; each rejects. The same test must go green without oracle edits. Reserve the acceptance-test wiring for the Tester; the Judge implementer sees only this specification and permitted baseline production Judge files.

The recorder is orchestration evidence only. The genuine M0 dispatch remains red or unverified until the real flow reaches the pinned engine after durable authorization and supervision. No Unix-only rehearsal proves Windows Job Objects or all-platform CI. No changes to the RustSec policy, the three failed hook proof cases, Round 61, or the Round 40 deferral; no M0 promotion or M1.
