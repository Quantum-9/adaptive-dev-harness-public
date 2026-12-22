# 5. Isolate the setup test fixture's Git environment

Date: 2026-12-20 (Asia/Kolkata)
Status: Proposed. [Round 64](../grill/grill-notes.md#round-64) authorization was limited to a disposable offline clone.

## Context

The setup test spec requires fixture-local state. In the sealed presence-only recording, inherited Git directory and index markers reached the early fixture recorder; the index marker also survived to common initialization. No real Git ran in that observation, and it does not establish a repository effect or a production setup defect.

## Decision

Apply the requirements in [Setup test conventions](../../tests/shell/setup.spec.md#test-conventions) to the setup test fixture only. Clean its inherited Git environment before the first fixture-owned Git call, isolate the fixture defaults, and keep intentional test inputs confined to the process under test. Do not change production setup, the gate or suite runner, or the separate [gate fixture decision](0004-gate-fixture-startup.md).

Require a separate Tester to demonstrate red with an inert recorder before implementation and reuse that regression for green. The owner authorized one commit for the ADR and fixture spec, then one spec-only amendment for opt-in verification. Those approvals excluded regression implementation, affected checks and live changes.

## Opt-in verification

The existing setup suite dispatches every case when run normally, so invoking it cannot serve as isolated startup evidence. Specify the opt-in selection in [setup test conventions](../../tests/shell/setup.spec.md#test-conventions). It must reuse the real fixture startup, avoid real Git and production setup, and preserve the default dispatch path. This is a requirement for the subsequent Tester phase, not a new implementation or evidence result. G10 and G15 remain unchanged.
