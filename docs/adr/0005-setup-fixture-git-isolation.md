# 5. Isolate the setup test fixture's Git environment

Date: 2026-12-20 (Asia/Kolkata)
Status: Proposed, throwaway Round 64 clone only

## Context

The setup test spec requires fixture-local state. In the sealed presence-only recording, inherited Git directory and index markers reached the early fixture recorder; the index marker also survived to common initialization. No real Git ran in that observation, and it does not establish a repository effect or a production setup defect.

## Decision

Apply the requirements in [Setup test conventions](../../tests/shell/setup.spec.md#test-conventions) to the setup test fixture only. Clean its inherited Git environment before the first fixture-owned Git call, isolate the fixture defaults, and keep intentional test inputs confined to the process under test. Do not change production setup, the gate or suite runner, or Round 63's distinct gate fixture decision.

A separate Tester will demonstrate the intended red with an inert recorder before any implementation is made. Reuse that regression for green. The owner authorized the original ADR and fixture spec in one disposable offline commit and then one spec-only amendment for opt-in verification. Regression implementation, affected checks, and any live change are outside those authorizations.

## Opt-in verification

The existing setup suite dispatches every case when run normally, so invoking it cannot serve as isolated startup evidence. Specify the opt-in selection in [setup test conventions](../../tests/shell/setup.spec.md#test-conventions). It must reuse the real fixture startup, avoid real Git and production setup, and preserve the default dispatch path. This is a requirement for the subsequent Tester phase, not a new implementation or evidence result. G10 and G15 remain unchanged.
