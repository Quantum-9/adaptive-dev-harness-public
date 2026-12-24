# 21. Close the open Judge bugs before stage0

Date: 2026-12-22
Status: Proposed
Extends: ADR-0002 The second supervised Judge session
Amended by: ADR-0033 Count marks without reading what is around them, which replaces the two choices marked below

## Context

[Round 60](../grill/grill-notes.md#round-60-second-judge-session-plan-decisions) deferred thirteen named Judge defects and requires all of them to close before stage0. The owner added a fourteenth on 2026-12-22: a `Red:` line rejects the binary ID of a unit test in a program, such as `harness::bin/harness`, although nextest prints that ID.

## Decision

Fix each defect on its own, with a test that is red for the intended reason in the commit before the fix. An entry leaves the [open bug list](../grill/judge-bootstrap.md#open-judge-bugs) in the commit that fixes it. The behaviour stands in the specs of the [audit](../../tests/shell/audit.spec.md) and [red-first](../../tests/shell/red-first.spec.md). Only these choices need a reason here:

- **Read Rust the way rustc's lexer does.** Whitespace is `Pattern_White_Space`. A lifetime, a raw identifier and a literal's suffix are each part of one token. Outside literals and comments, rustc accepts no other character beyond ASCII than those of a name or that whitespace, so every such character counts as part of a name. This needs no Unicode table and no dependency.
- **A `#!` first line in a Rust file is a comment.** rustc ignores it, so it can hold any text. It is reported like the `#!` line of a script.
- **Replaced by ADR-0033. Compare the head of the item under an unchanged attribute, not its body.** Comparing bodies would report every edit below a reviewed suppression.
- **Read nextest's JUnit report for the exit code of a red test.** Neither its status lines nor its JSON events tell a failed test (101) from a test program that could not start (70) or that ended itself with another code. The report's path comes from a tool configuration, which the repository's own nextest configuration can override. The check then finds no report and fails.
- **Report each availability declaration per runner.** A test may exist on one platform only, so one runner cannot reject a declaration for a test that it does not compile. The combined check can.
- **Replaced by ADR-0033. Lex shell files completely.** Quoted text over several lines cannot be told from code without following command substitution, here-documents and `case` patterns. A file that ends inside a quote or a group, or holds a form that shells read differently, is also scanned line by line. A YAML line that may or may not continue a quote is read both ways. A doubtful file can only add findings that way.

## Considered options

- **ShellCheck or a YAML parser as a library.** Rejected: a new dependency of the Judge for a few files that change rarely.
- **Reject every non-ASCII character outside literals.** Rejected: it blocks valid names, and an invisible mark in a comment is harmless to the compiler.
- **Run the test program directly to see its exit code.** Rejected: it would no longer be the run that nextest judged.

## Consequences

- Every edit of a Rust file that holds a suppression is reported again (ADR-0033). The declaration asks the reviewer whether the reason still holds.
- A test program with its own harness that fails with an exit code other than 101 is not red evidence.
- Changes to these rules need the owner's approval, as for every Judge change.
