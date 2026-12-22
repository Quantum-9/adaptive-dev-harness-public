# 7. Pin the fake Engine in the offline M0 acceptance build

Date: 2026-12-20 (Asia/Kolkata)
Status: Proposed. The owner approved the binding for the offline M0 fixture only.

[Round 40](../grill/grill-notes.md#round-40) requires an executable acceptance test for the real harness process with a fake Engine before CLI implementation. It does not specify how to select that executable. The owner approved an explicit absolute pin, not ambient PATH resolution during task startup.

The [offline test contract](../../tests/proof/m0-fake-engine.spec.md) provisions only the inert fixture path in the acceptance build. This is not a public runtime test switch, a substitute for production persistence, a grant of durable authorization, or permission to change the live checkout. Keep the actual dispatch path common to the test and eventual normal run. Round 61 and all milestone gates remain in force. See the updated [M0 adapter scope](../grill/grill-notes.md#m0-adapter-scope).
