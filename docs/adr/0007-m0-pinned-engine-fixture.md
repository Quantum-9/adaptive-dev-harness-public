# 7. Pin the fake Engine in the offline M0 acceptance build

Date: 2026-12-20 (Asia/Kolkata)
Status: Proposed, owner-approved binding for this disposable M0 work only

Round 40 requires an executable acceptance test for the real harness process with a fake Engine before CLI implementation. It does not specify how to select that executable. The owner approved an explicit absolute pin, not ambient PATH resolution during task startup.

The [offline test contract](../../tests/proof/m0-fake-engine.spec.md) provisions only the inert fixture path in the acceptance build. This is not a public runtime test switch, a substitute for production persistence, a grant of durable authorization, or permission to change the live checkout. Keep the actual dispatch path common to the test and eventual normal run. Round 61, the Round 40 adapter deferral, and all milestone gates are unchanged.
