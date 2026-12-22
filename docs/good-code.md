# Good code

These rules apply to humans and agents in every language. The [Rust](rust.md) and [shell](shell.md) enforcement pages distinguish live checks, reviewer checks and planned work.

Every rule is either **checked** (the language page names the check) or **prose**, with the reason it can't be a check. Prose rules are removal-tested per model and judged through the reviewer rubric at the end.

## Rules

### G1 Subtract before you add
The best change deletes code; the next best adds the least. Before adding, try a deletion, a narrower type or an existing function.
Example: a bug caused by two flags that can disagree is fixed by deleting one flag, not by adding code that keeps them in sync.
Prose: "least" has no metric. Dead code itself is checked.

### G2 Make illegal states unrepresentable
Encode invariants in types, so a wrong value can't be built. Parse outside input once, at the boundary, into a validated type; inside, never re-check it.
Example: not `status: text` + `finished_at: optional time`, where "done, with no time" is possible, but one sum type `Running | Done { finished_at }`.
Checked: the type system + exhaustive matching.

### G3 Handle every case and report errors
- Name every member of a closed set. Reject unknown inputs explicitly when the language cannot enforce exhaustiveness.
- Handle or propagate every failure. Check fallible operations such as collection access and arithmetic when an invalid input, missing value or overflow can occur.
- Report recoverable errors without crashing. Report a broken invariant and choose a safe fallback or stop the affected operation.

Lints and tests check specific failure modes. Reviewers check the remaining error paths and whether recovery is safe.

### G4 Fix root causes
A fix changes the cause, not the symptom. A retry, sleep, broadened catch, skipped test or loosened assertion that hides a failure is not a fix.
Example: two tests flake because they share a port; give each its own port, don't add a retry.
Prose: telling cause from symptom needs judgement. The diff audit backs it up by flagging new skips, ignores and lint allowances.

### G5 Deep modules
A module's interface is much simpler than what it hides (Ousterhout): few entry points, each doing a lot.
Shallow smells: a wrapper whose functions map one-to-one onto another module's; a "manager" that only forwards calls.
Partly checked: function-length and complexity thresholds, and a fitness function on dependency direction. Depth itself is prose: no metric captures it.

### G6 No speculative abstraction
Build for the need in front of you.
- No interface with one implementation, unless it is a test seam or an LLD boundary.
- No option nobody sets; no parameter that is always the same value.
- No helper used once.

Prose: "needed later" is a forecast, not a fact a tool can check.

### G7 Minimise reader load
Names say what a thing is in domain terms ([GLOSSARY.md](../GLOSSARY.md)); one concept has one name. Short functions, early returns, no trick that needs explaining.
Partly checked: function-length and complexity thresholds. Naming is prose: a tool can't judge meaning.

### G8 No comments
Code says what. The why lives in the commit's `Why:` line, the LLD or an ADR. Exactly two comment forms are allowed, in code and in config files:
- a safety note on each block that bypasses the language's guarantees (Rust: `// SAFETY:`);
- `EXTERNAL: <link>` for a constraint we don't control, such as a vendor bug or an OS quirk.

Generated `Cargo.lock` comments, the hooks' initial `#!/bin/sh` line and owner-approved ShellCheck directives are exempt. Stop and ask before adding a directive. Markdown documents are outside this rule.

The diff audit reports every other comment. Reviewers check the declared ones. The language lint checks safety notes.

### G9 Fences defend themselves
A deliberate guard or workaround whose reason isn't obvious from the code (a Fence) has a test named after its reason, plus an ADR or a commit `Why:`. Before deleting or reversing anything, look up why it exists (ADRs including superseded ones, git log and blame) and record what you found in the commit.
Example: a test named `formatting_uses_lf_because_windows_ci_rejects_crlf`.
Partly checked: the diff audit flags deleted tests. The why-lookup is prose: a tool can't tell whether it was done well.

### G10 Tests prove behaviour
- Red-first: the test commit comes before the code and fails against a stub.
- Test through the public interface; compare whole values, not single fields.
- No tautological test: one that can't fail, or that restates the implementation.
- Contract tests at every interface; property tests for parsers and state machines. A component's kind tag adds more techniques (see the language page).
- Every surviving mutant is killed by a meaningful test or triaged with a reason. Never write a test only to kill a mutant; a survivor can be a real bug the test would then lock in.

The test runner, the red-first check for Rust and mutation testing are live. Reviewers check shell red-first evidence, declared controls, tautological tests and the reasons in the triage file. The [Rust G10 checks](rust.md#rules-beyond-lints) say where each one runs.

### G11 Dependencies are design changes
A new dependency, public item or re-export changes the architecture. It needs a `Why:` in its commit, passes the supply-chain check (licence, advisories, source) and is reviewed as a design change.
Checked: the supply-chain tool. The check that a new dependency's commit has a `Why:` is not scheduled (see the language page).

### G12 One way to run things
Run builds, checks and tests through `just`. The gate owns the tool commands. Keep output short and put details in logs.

Before `just` is installed, CI prepares the tool directories and calls `sh scripts/setup.sh`. Pre-commit and pre-push call `just`. The commit-msg hook checks Git's message file directly. Reviewers check these entry points against [shell enforcement](shell.md#running-the-judge).

### G13 One home per fact
Each fact lives in exactly one place; everything else points to it.
Example: timeouts live in the policy file. A doc says "see the policy file", never "the timeout is 10 minutes", because a copied number goes stale the day the policy changes.
Not yet checked: the duplicate-fact fitness function is not scheduled. Until then the reviewer flags a repeated fact (rubric signal).

### G14 Prove it works
Done means evidence from the real running program, not only green tests. A change to a command is shown by running that command; a change to a service, by calling it.
Example: tests pass for a new `run` subcommand, but running it shows it exits before the engine starts. It isn't done.
Prose: whether evidence proves the claim needs judgement. The reviewer checks that the evidence exists and matches the change.

### G15 Zero tolerance
Zero lint errors and zero type errors. Every suppression (a lint allowance, an ignored test, a skipped check) is a reviewed exception with a `Why:`. Changing the lint configuration needs an ADR.
Checked: the gate, and the diff audit for new suppressions.

A bug in a check is a defect, never a rule. An agent that finds one pauses the affected work and gives the owner the input and the wrong result. The Judge changes only in an owner-supervised session, by spec, red test and fix. When unsure whether something is a bug, treat it as one. Without the owner's recorded decision, calling a bug a limit, narrowing a spec to fit it or leaving it to reviewers is hiding it. A false alarm may be declared so that work continues, but it is still reported to the owner. Only the owner can let a bug wait, by name and with a closing point. It then stands in [Open Judge bugs](grill/judge-bootstrap.md#open-judge-bugs). Nobody may use a hole in a check to get a change through, whether it is listed or not.
Example: the audit spec once said "no finding of that kind", so an `allow` list could grow unseen. The spec line was wrong and was fixed. The gap was not renamed a limit.
Prose: telling a bug from a limit needs judgement.

### G16 Every check holds on one machine
A check must catch what it is meant to catch on a single machine, on each supported operating system. It may not rely on CI or on another system. The Harness is the safety net, and CI only stands in for it ([ADR-0028](adr/0028-the-harness-is-the-safety-net.md)).
Example: a planted bug that Linux catches and Windows misses still fails on Windows, because a Windows user has no Linux run.
Prose: whether a check is complete on one machine needs judgement. The ADR lists the checks that do not comply yet.

## Reviewer rubric

The reviewer sees the diff and the spec, never the author's reasoning. Checks already cover formatting, lints and tests, so the review covers only what they can't.

Gate items (each can block a merge):
1. **Naming** (G7): does every new name say what it is in domain terms, with one name per concept?
2. **Module depth** (G5): is each new interface much smaller than what it hides?
3. **Simplicity** (G1, G4): is there a shorter change, or does this one treat a symptom?
4. **No speculative abstraction** (G6): does anything exist for a need that isn't in the spec?

Signals (raise them; they don't block on their own):
- duplication, or complexity near a threshold;
- a test that can't fail (G10);
- a change without a findable why (G8, G9);
- a fact repeated instead of pointed to (G13);
- a "done" claim without evidence from the running program (G14);
- a new suppression whose `Why:` doesn't justify it (G15);
- a check that is complete only with CI or another system (G16).

Each finding gives the rule id, the location, the concrete problem and the smallest fix. No praise, no restating what a check already enforces. Loosening a check is never a fix; it may only be proposed to the owner.

Verdict: approve, or request changes.

## Sources
pstack (poteto): subtract before you add, no comments, fix root causes, minimise reader load, prove it works. John Ousterhout, *A Philosophy of Software Design*: deep modules. Matt Pocock's skills: red-first vertical slices (tdd), one home per fact (perfect-docs). Microsoft Pragmatic Rust Guidelines: M-TAUTOLOGICAL-TESTS. Trail of Bits (2026): skeptical mutant triage.
