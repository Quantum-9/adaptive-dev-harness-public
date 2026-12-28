# Rust test scratch ownership

Scope: every test of this project. The first two fixtures are the scratch helpers in crates/judge/tests/mutants.rs and crates/fitness/tests/fitness.rs. Production code and the Judge implementation are outside this change. The on-disk docs remain the authoritative specification.

## Required behavior

- Acquire the scratch root exclusively before writing beneath it or installing any recursive cleanup. An existing root is rejected without changing it or attempting cleanup. A PID, counter or timestamp is not proof of ownership.
- Establish cleanup responsibility immediately after acquisition and before any fallible child setup. On success or setup failure, clean up only the root owned by that invocation. If ownership is uncertain, do not delete it; report the failure.
- Report cleanup failures without discarding them or masking the original setup error. If setup and cleanup both fail, retain both diagnostics.

## Red-first verification

A separate Tester writes an isolated regression of the real constructor paths. Verify that an existing synthetic directory is rejected and left intact, that ordinary owned cleanup works, and that partial setup still cleans up only its owned root. Any unexpected successful return for the existing-directory case must be prevented from performing recursive cleanup. Use only disposable scratch data and narrowly selected cases; do not run an unsafe deletion scenario or substitute a copied constructor. Any test-only seam must preserve the default suite behavior and must not implement the fix. The initial test commit must fail for the intended reason, and the same test oracles and command must pass after the separate repair.
