# 3. Disable implicit toolchain installation before setup starts any command

Date: 2026-12-19
Status: Proposed
Extends: ADR-0001 The hand-built judge

## Context

[The setup contract](../../tests/shell/setup.spec.md) requires every command to see `RUSTUP_AUTO_INSTALL=0`. An inherited `1` currently reaches a command run while setup sources a helper. The observed failure is the inherited value, not an observed toolchain installation. The owner approved supervising this narrow correction in [Round 62](../grill/grill-notes.md#round-62).

## Decision

Establish the no-auto-install environment in setup before any command can inherit the caller's value, including commands run while loading helpers and on early failure paths. Preserve setup's platform selection, Git environment handling, pin checking, explicit installation steps, diagnostics and exit codes. Leave callers' environments, tool versions, and the other Judge checks unchanged.

A blind shell regression must exercise setup's public entry point, require the expected early rejection for a synthetic unsupported platform, and check the environment seen by the child commands with auto-install already disabled and with the caller enabling it. The same observations and verdict criteria apply before and after the change. Keep the existing later-stage checks as well.

## Considered options

- Checking only rustup and its proxies leaves commands run earlier outside the existing contract.
- Requiring callers to clear the setting moves responsibility away from setup and does not cover every entry point.
- Changing the contract to match the current command order would weaken the check.

## Consequences

The targeted regression needs no network, installed toolchain, or real configuration change. It verifies an early-failure path, not the entire installer or every supported platform. The usual lint, setup-suite, protected-path, and independent review requirements still apply. The separate M0 environment preflight and tool identity checks remain planned under [Round 59 Q1](../grill/grill-notes.md). No other Judge issue, bootstrap milestone, or release gate is decided here.
