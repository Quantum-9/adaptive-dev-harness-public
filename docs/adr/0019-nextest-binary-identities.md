# 19. Nextest binary identities

Status: Proposed

Extends: [ADR-0002](0002-second-supervised-judge-session.md) (red-first)

## Context

Nextest lists binary targets as `harness::bin/harness`. The Judge rejects
the slash, so a marker cannot name the exact test that Nextest ran.

## Decision

Keep every existing slash-free binary ID. Add one whole-field alternative
for Track A, with a literal, case-sensitive `::bin/` separator.

```text
binary-target = component "::bin/" component
component     = [A-Za-z0-9_][A-Za-z0-9_-]*
```

Package and target are independent ASCII components. The separator supplies
the only permitted slash in an identity. Never interpret the ID as a path.
Keep exactly one ASCII space between ID and test name. Test names and
legacy IDs remain nonempty sequences of Rust alphanumeric characters or
`_-.:#`.

Use the same rule for `Red:`, `Why: control`, `Why: availability` and both
ends of a `test-removed` rename. Keep marker syntax, required explanations,
duplicate and conflict checks, availability witnesses and rename checks.

## Acceptance cases

- Accept `Red: harness::bin/harness cli::starts` and
  `Why: control harness-core::bin/tool_2 cli::starts — passing baseline`.
  Keep `Red: harness cli::starts` valid.
- Reject `::bin/tool`, `pkg::bin/`, `pkg/tool`, `pkg::test/tool`,
  `pkg::bin/../tool`, `pkg::bin/..`, `pkg::bin/a/b`, `pkg::bin/a\b` and
  `pkg::bin/a::bin/b`. Reject `Red: pkg::bin/tool cli/starts`.
- Match the full pair byte for byte against the listing. For the first Red
  example, neither `harness cli::starts` nor `harness::bin/other cli::starts`
  can supply evidence. Only a validated one-to-one rename can change the
  pair followed to head. Keep the original pair and introducing commit as
  the report key.

Require recorded Nextest results for that test on applicable runners.
A Red must fail at introduction and pass at head. A control must pass at
both. Preserve compilation consistency, cross-runner report checks and
all other gates. A valid marker alone proves no result.
