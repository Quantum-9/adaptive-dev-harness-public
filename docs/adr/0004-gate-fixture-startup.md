# 4. Isolate the gate test fixture from the caller’s Git settings

Date: 2026-12-20
Status: Proposed
Extends: ADR-0002 The second supervised Judge session

## Context

The [gate test runner](../../tests/shell/gate.spec.md#test-conventions) creates a temporary project for each case. Changing directories alone does not isolate it: a recorder standing in for Git saw the caller’s directory and index variables at initialization. This observation concerns inherited settings, not an observed write to another repository.

## Decision

The owner approved this boundary in [Round 63](../grill/grill-notes.md#round-63), item 1 (fixture repository and index): the fixture starts without inherited Git settings, including an index chosen by the caller. A case may then select its own fixture index to test the real hook contract. Keep the [suite’s environment pass-through](../../tests/shell/shell-tests.spec.md#run) and [the gate’s hook-index exception](../../tests/shell/audit.spec.md#git-settings) intact.

## Considered options

- Clearing the caller’s environment in the suite would change every runner and leave direct invocation uncovered.
- Removing the index exception from the real gate would check the wrong files when a hook selects an alternate index.

## Consequences

The regression must distinguish an inherited setting at fixture creation from an index chosen afterwards. Use only an inert recorder for marked caller settings. Keep the real, fixture-owned index check. This decision changes neither the production gate nor any other suite or milestone.
