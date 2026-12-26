# Adaptive Dev Harness: design decisions

This is a technical digest, not a transcript, a live configuration, or a release certificate. Decision numbers preserve references used by the specifications. Milestones describe intended behavior. In this snapshot the Harness executable is still a stub; the Judge and its tests exist, with [open defects](judge-bootstrap.md#open-judge-bugs). A clean export does not transfer review approvals, branch protections, identities, CI runs, or operational history.

Start with the [glossary](../../GLOSSARY.md), [quality rules](../good-code.md), [Rust enforcement](../rust.md), [shell enforcement](../shell.md) and [isolation contract](../agent-isolation.md). [ADR-0001](../adr/0001-hand-built-judge.md) records the initial Judge decision. [ADR-0002](../adr/0002-second-supervised-judge-session.md) records the second session proposal. Status is preserved; a proposal is not approval.

## Product boundary

The Product is the software being delivered. A Rust Harness drives coding Engines from outside them, rather than depending on the prompt, filesystem or lifetime of any one Engine. A deterministic controller owns state, execution order, evidence, budget, termination and promotion. Models propose plans, designs and bounded judgments. They do not grade their own work. For a case the controller cannot classify, one logged triage step can select from retry, escalation, replanning or asking the owner. It cannot invent an action.

### Engines and routing

The adapter surface has seven operations: run, stream events, return result and usage, resume, stop, enumerate inventory and provision role-specific context. Native drivers provide depth; ACP provides breadth. A skills-only export is not a full Engine. A client that calls the Harness is not itself an Engine. Capability and authentication health are observed, not inferred from labels. The controller selects only from approved capabilities and data policies. It pauses when no permitted model fits; a model substitution is never implicit permission.

The eventual routing design starts with a plausible model and uses held-out performance to calibrate cost, limits and one attempt per rung. Failed work is discarded; only permitted lessons cross into a fresh attempt. Exploration of a cheaper rung is bounded (a 10% target), not a mandate to override a pinned deployment policy. Rate limits and context pressure trigger a handoff before capacity runs out. Routing and budgets are not M0 features.

### Roles and review

A role is a fresh instance with a manifest of readable inputs, writable outputs, tools, objective, required result and minimum capability. Product design combines architecture and specification ownership. For construction of the Harness, a coordinator owns the build spec. A Tester or implementer requests a change rather than rewriting that spec. Independent reviewers see the diff, spec and relevant evidence, not author reasoning. Only the evaluator holds held-out data. The controller owns the Vault outside the repository. Hidden checks and role-specific artifacts stay on their side of the boundary.

No global memory flows between calls. Controller facts come from observed events, diffs, test results and usage, projected into deterministic role-specific summaries. Label model-written lessons separately. Record component, role, attempt, time, status, observed failures and pointers to active decisions. A crash must still yield a controller-generated handoff. Temporary handoffs are consumed, not accumulated. A pause preserves branches and freezes the queue. The DAG and approved specification, rather than a model-generated summary, determine what runs next.

### Build and proof

Break the design into interface-testable components (default depth cap four). For nontrivial work, prove one thin path through the system before freezing interfaces or parallelizing. Repeat that step for new subsystems. A disputed interface goes through a spec-change request; escalate after three rounds. For hard-to-reverse choices, compare viable prototypes under announced criteria and preserve rejected options in an ADR.

Use separate working areas, build targets and ports for independent work. Assign files by component and schedule ready tasks from a DAG. Change cross-cutting interfaces by expansion and contraction. A parallelism-induced break halves concurrency; two clean tasks allow one more worker within budget. A task failure is not evidence that concurrency caused it. A merge queue reruns the complete suite and contracts.

A component needs applicable red-first, blind seam, consumer contract and mutation evidence, the quality gate, architecture checks, deletion rationale, independent review and working behavior from its entry point. The merge check is separate. A milestone also needs end-to-end acceptance derived from the original request, a real running demo, drift review and applicable Product metrics. Tests alone do not certify a live system. Use property tests, deterministic seeded simulations for concurrent state, differential checks for algorithms, metamorphic checks for model behavior and Miri for applicable unsafe code. Triaging a survivor requires a reason; do not replace this with a percentage.

## Bootstrap and milestones

Build the Judge under supervision, then the smallest walking skeleton. A previous known-good binary (stage0) may drive development only after verified promotion. Build-system success is not a working Product. Each milestone must demonstrate its own behavior.

| Stage | Required result |
| --- | --- |
| M0 | CLI, one fresh worker in an isolated worktree, headless adapters for Claude Code and Codex, controller-run tests and gate, SQLite records, process supervision, timeouts, structured logs and recovery. No auto-merge, routing budget or provisioning of machines or accounts. Each Engine has one exact pinned version. |
| M1 | Enforce role isolation for users, reverify M0, protect secrets and untrusted inputs, and exercise integrity checking and restore. |
| M2 | Inventory-aware routing, budgets, additional native adapters, the generic ACP adapter, Engines that the user adds, replay controls, management of version pins, and compatibility canaries. |
| M3 | Parallel task DAG, tracer-to-wide delivery, merge queue and performance regression checks. |
| M4 | First representative working Product and guarded Product optimization. |
| M5 | Harness improvement against benchmarks, anomaly controls, backlog and feature flags. |
| M6 | ACP clients that drive the Harness, broader clients, dashboard, service management and distribution. |
| M7 | Separately approved deployment, real monitoring and continuing Product evaluation. |

Begin with a stub Engine end-to-end acceptance check. Keep one slice per session, each in a reviewed, independently green PR. CLI and confined workspace come before worker integration. A stub can exercise the contract, but the live worker requires a supervised launch, durable run records, recovery and the same contract checks. The original plan names Claude Code first and Codex and OpenCode later. The [Engine decision of 2026-12-21](#engines-in-m0-and-m2-2026-12-21) supersedes that order. These are architectural choices, not operational permission or proof of a live adapter. The process supervisor alone may stop its own process tree. Enforce command, inactivity and wall-clock limits independently (design defaults 10, 10 and 60 minutes). Interrupt, allow a bounded grace period, then terminate only the owned tree. A timeout is a failed task, not success on retry.

Require locked builds, tests for forward database migrations, backups, resumable idempotent steps and recorded failure causes. Recheck jobs in a clean environment from a narrow allowlist with a per-worker build destination. The first real task on the Harness, successful independent checks and owner promotion precede stage0. A new binary must pass gates, a real task and staged rollout before it replaces a known-good version. Rollback must retain the last good state. The Harness may propose changes to its Judge, policy, metric, stage0, Vault or kill switch; it cannot alter these by itself.

### Governance and retention

A layered versioned policy (organization, project, user) defines budgets, model and data permissions, network limits, retention, dependency review, stop conditions and external-account boundaries. Keep storage behind an interface and record an actor per run. This is local-first architecture, not a claim that a team service exists. Use structured local diagnostics with no default external telemetry. Optional exported observability uses OpenTelemetry. Prompt and code capture is opt-in and redacted. Raw detail is controller-only, not agent-searchable, and expires after 14 days. Preserve minimal failure facts separately. Promote useful lessons to a test, rule or skill; expire unused lessons after 30 tasks.

Ordinary scoped work may proceed with notice. The first metric and top-level architecture have a 15-minute veto window. Spending, public deployment, deletion of data, credentials or external accounts, changes to an existing improvement metric, policy or protected area require explicit approval without a timeout. A veto pauses the affected subtree. A real contradiction, correctness blocker or consequential drift is not an ordinary scheduling choice.

### Learning without losing the objective

Loop A evaluates the Harness against a plain-Engine baseline, representative products and rotating held-out work. Run within budget, measure success beyond noise and compare cost, first-pass rate, rework, escapes, mutation triage, lead time and rollbacks. Loop A cannot change its own scoring. Test removals per model rather than deleting support needed by others. SkillOpt is an external optimizer for reviewed skill or prompt artifacts, not authority to edit Product code. Loop B tests the Product against its metric, per-change non-inferiority margins and a cumulative cap against a fixed baseline. Held-out data stays in the Vault.

Treat external sources as data, not authority. Use official publications first, corroborate curated research, and treat social posts only as leads. Vet licenses and pin sources. Scout proposals require validation, not automatic installation. The dependency update cooldown is seven days. Use deterministic architecture checks, an effort-versus-plan check and fresh intent review to detect drift. Compare real worker turns and product-versus-document work. Do not count a longer paper trail as progress toward a runnable milestone.

### Context and rationale

Keep one home per fact and link to it. Review freshness, duplication, size and pointer triggers. Keep durable design, glossary and ADRs separate from short-lived handoffs and private run evidence. Record an explicit reason for each change. Before removing a fence, find its rationale, map affected behavior and verify the protective test. An accepted decision is extended or superseded by pointer, not silently rewritten. Historical review references belong in the private archive, not in a clean distribution.

The design draws on the vertical-slice and domain-modeling practice of Matt Pocock, the pstack maintainability approach, John Ousterhout's deep modules, Michael Nygard's decision records, and Microsoft's SkillOpt research. This digest records design influences, not bundled third-party code or a project license.

## Judge reference decisions

These headings retain the original citation anchors. Dates identify the decisions, not an installation, deployment or new validation run.

### Round 54: judge-session pre-flight (2026-12-10, fresh-eyes grill before bootstrap step 1)

Q2: require a current PR, linear history, no force pushes or branch deletion, and independent CI on Linux, Windows and macOS, including administrators. Rebase merge preserves each reason and red-first commit. Early supervised bootstrap review is not code-owner enforcement. At step 7, separate author identity and required code-owner review are mandatory. Q3: build the gate and smoke proof first, then diff audit, red-first, mutation, dependency and OS-boundary fitness and command timeout checks. The original Engine guard proposal is superseded by round 60.

Use LF, pinned tools, three committed hooks and explicit staging. Pre-commit checks formatting and lints; commit-msg requires a nonempty `Why:`; pre-push runs `just check`. PR branches must be current at merge. Keep reviewer decisions separate from model assertions. No attribution trailers. Validate tool provenance at pin changes, following [the update procedure](../rust.md#updating-a-tool-pin).

### Round 55: drift check (2026-12-10, independently reviewed; owner's fixes)

Items 2–3: Engine-level command settings, hand-built controls and OS-enforced role separation have different jobs. Timeout settings remain, but prompts and hooks do not establish isolation. Use lint inheritance and an explicit, capped OS boundary. Keep deliberately failing proof categories independent so a formatting failure cannot conceal a test failure.

### Round 56: gate and repository policy

The tip after an independently green, reviewed merge is the known-good point; a red-first commit inside the range must still compile and lint. Check formatter, lints and tests separately. One reason per commit and one check per reported outcome make failures attributable. Preserve the shell and Rust enforcement pages for exact settings, setup proofs, environment and tool limitations.

### Round 57: owner decisions (2026-12-10, closing the first judge session)

Q3: [ADR-0001](../adr/0001-hand-built-judge.md) covers initial supervised Judge construction. Later Judge changes each need an applicable ADR and explicit owner approval. Keep accepted ADR text intact other than pointers to later decisions. Handoffs are temporary and replaced, not appended. Pin decisions belong with their reviewed changes.

### Round 58: environment checks and size accounting

Q1, Q2, Q21, Q23 and Q24: keep installation minimal. Verify setup tools by full path, pinned release and checksum. The M0 Rust preflight must reject unexpected environment, configuration and override sources, check tool identity rather than version strings alone, validate host and compiler relationships and investigate per-user nextest configuration. Since 2026-12-23 the environment part runs in `sh` instead of Rust, for the reason in [ADR-0032](../adr/0032-recurring-findings-become-checks.md#rule-2-is-not-written-in-rust). See [pending controls](judge-bootstrap.md#cases-reserved-for-m0). Q19 counts nonblank lines separately for the Judge, shell and tests; exclude generated lockfiles and documentation. Q20 applies ShellCheck and shfmt to production and test scripts. Keep test-only findings on the Tester side. CI checks workflow syntax separately.

### Round 59: supervision and test ownership

Q1 moves the full preflight to M0. Q2 requires an independent red-first Tester for logic and direct runtime proof for configuration, workflow and hook changes. Q3 permits batching only within approved scope. Q7, Q8 and Q18 require fresh independent testing and dual review before dogfooding. Cross-family separation is the baseline; exceptions must be separately authorized, bounded and recorded. No exception is bundled in this export. Neither party may inspect the other's work. Test code and logs stay hidden from the implementer. Q15 makes about 700 nonblank lines a review alarm, not a reason to cut checks or compress code. Q19 keeps proof ownership with Testers. Q22–23 protect quality rules and Judge files as well as implementation.

### Round 60: second Judge session plan decisions

D1–D4: every introduced audit finding needs its own reviewed `Audit: KIND PATH — REASON` line. For protected paths the reason identifies the relevant ADR, present in the baseline or change. The owner decides its substance. Undeclared findings and incomplete audits fail; the historical bootstrap allowance cannot be reused. The introducing commit identifies regressions via `Red: <binary-id> <test-name>` and records passing controls separately. Verify new tests at introduction and at the final revision. Shell evidence remains independently reviewed. Re-evaluate changed suppressions and enforce the [Git input contract](../../tests/shell/audit.spec.md#git-settings).

D5–D6: check both directions of resolved dependency edges, lint inheritance and the single fenced OS boundary. The source ceiling for `harness-os` is 500 nonblank lines, excluding tests. D7 was superseded by decision A: use isolated workspaces, not an in-Engine guard. D8 retains the [command limits](../../tests/shell/claude-guard.spec.md#project-settings). D9 requires three-platform audit, red-first and fitness. Mutation CI runs on Linux, with a mandatory review when Windows-only code appears. Check actual test failures and survivor triage, and preserve the [strict empty inventory exception](../../tests/shell/mutants.spec.md#outcomes).

Decision A: separate disposable sandboxes for Testers and implementers while building this project. A coordinator transfers only approved, role-specific material. A role brief, separate chat or clean worktree is not isolation. The Windows user procedure was withdrawn from this build; M1 product isolation remains separate. The [thirteen named defects](judge-bootstrap.md#open-judge-bugs) are outstanding work, not relaxed rules. Resolve every one before stage0.

## Engines in M0 and M2, 2026-12-21

The owner decided:

- M0 has two real adapters, Claude Code and Codex. This supersedes the round 40 plan that names Claude Code only, and every later note that defers the Claude adapter to M2 or M3.
- Automatic routing stays in M2. The user picks the Engine for each run.
- The generic ACP adapter moves from M6 to M2. OpenCode and Antigravity also come in M2. Engines that the user adds come in M2 too. This supersedes the M6 plan for that part. ACP clients that drive the Harness, such as T3 and Zed, stay in M6.
- A real agent runs only in a throwaway sandbox, and CI uses recorded or fake output and never a login.

The owner confirmed three of these points on 2026-12-24: who picks the Engine, when Engines of the user come, and where a real agent runs.

[ADR-0020](../adr/0020-engine-adapters.md) holds the interface and what M2 still has to decide about it.

## M0 checks and platforms (owner decisions, 2026-12-22)

Each decision names the fence: the reason behind the rule that it changes.

1. **macOS controller.** M0 runs on macOS again, with the six limits that ADR-0023 names. In particular, no real Engine runs through it on macOS until a later design, probably a virtual machine in M1. Fence: a builder's commit made macOS refuse to run until a controller existed. No owner decision excluded macOS. [ADR-0001](../adr/0001-hand-built-judge.md) wants process-tree control tested on all three systems.
2. **Controls that are new on one system only.** A control declaration is accepted on a runner where the test already existed, but only if at least one runner reports it as newly compiled. That runner checks the control in full. Fence: a control must not stand in for a regression. The rule judged each runner separately and never considered a commit that makes a test new on one system only. Condition: an independent red test reproduces the failure first. ADR-0024 has the rule.
3. **User namespaces on Ubuntu.** An AppArmor profile allows only the Harness to create them. The system-wide restriction stays on. CI installs the profile, setup does not, and the README describes one manual step for an administrator. Fence: Ubuntu blocks them because they are a common way to administrator rights through kernel faults. It takes effect only after an independent review confirms the cause ([ADR-0027](../adr/0027-user-namespaces-on-ubuntu.md)). **Superseded on 2026-12-23:** the distribution's `/usr/bin/bwrap` is the Linux sandbox, and the Harness gets no profile ([ADR-0031](../adr/0031-system-bubblewrap-is-the-linux-sandbox.md)). The system-wide restriction still stays on. Fence: the profile was to give the right to the Harness alone. A profile goes by path, and the tests run from changing paths in folders that the user can write, so it would have given the right to any program placed there.
4. **Weak tests come first.** Among the Judge changes, mutation testing is fixed first. On each system, that system's tests must catch every planted bug in the code it compiles. The owner rejected a rule that accepts a bug caught on one system only. Fence: D9 of [round 60](#round-60-second-judge-session-plan-decisions) chose Linux only, with a mandatory review as soon as such code appears.
5. **Kani and TLA+ are required in M0.** "Unavailable" is not an acceptable result. A tool that does not install or run is a fault to fix ([ADR-0026](../adr/0026-kani-and-tla-in-ci.md)).
6. **The Harness is the safety net.** Every check must hold alone on a single machine, on each supported system. CI only stands in until the Harness runs the checks itself ([ADR-0028](../adr/0028-the-harness-is-the-safety-net.md)). Fence: three-system CI came from [ADR-0001](../adr/0001-hand-built-judge.md), for this repository. Users of the Harness have no CI.
7. **Who writes proofs and models, and what keeps them honest.** A fresh Tester writes them in its own sandbox, from the model family that did not build that code. It gets only the spec and the owner's rules. For the M0 controller that is a Claude Tester, for the Judge a Sol Tester. The builder never writes them. The properties come word for word from the record. The author does not choose them. Every run shows that the important cases are reachable, that every action of the model fired, how many states were explored, and that each proof and model fails on a planted bug. Limits are stated and reviewed. Proofs call the real code, and each step of the model names the code that implements it. A Reviewer of the opposite family looks for proofs that check nothing.
8. **Order of the M0 pull requests.** The checks of this section come first, then the controller, the Judge fixes, the adapters and the macOS controller.
9. **Mutation testing on every system.** The strict rule of [ADR-0025](../adr/0025-mutation-testing-on-every-system.md) is approved with four changes. Files for one system hold no policy decision and have no size limit. Only the small operating-system calls move into them, never whole functions. On terminate and kill paths only a failed assertion counts as caught, not a timeout. Hand-made planted bugs cover what the tool does not change. Fence: Linux only came from D9 of round 60, see item 4.
10. **One outcome contract for all systems.** Parity comes from one shared contract and one shared test suite against the real adapter on every system, not from separate tests for each system. A contract case that a system does not run needs a written reason. The suite is protected, and a blind Tester writes it. ADR-0029 has the contract rules. Fence: [ADR-0001](../adr/0001-hand-built-judge.md) wants process-tree control tested on all three systems, and the systems control processes in different ways. Dropped: recorded traces as expected results, size limits for each system, and three separate observers. Deferred to M1, before any real Engine runs: a self-test at install and after system updates, hostile escape attempts such as processes started through Windows WMI or a service, a second observer that reads the process table, and version tracking of the contract. Deferred without a date: model-based adapter tests, and checking traces of the shared controller logic against the TLA+ model.
11. **The Linux Engine gets its own PID namespace.** The kernel then ends everything in it when its first process ends. Fence: ADR-0011 accepted that a process can leave the process group, because the test Engine is trusted not to. A real Engine is not. ADR-0030 replaces that part. It needs user namespaces, so item 3 comes first on Ubuntu, and the system-wide restriction stays on. A test that shows such a process surviving must fail before the fix. **Changed on 2026-12-23:** `bwrap` creates the namespace, for the Engine and both Judges, through one launcher ([ADR-0031](../adr/0031-system-bubblewrap-is-the-linux-sandbox.md)). Fence: item 3 came first because `unshare` needed the profile on Ubuntu. `bwrap` does not need it. The step for an administrator still comes first.
12. **WSL2 for Kani on Windows.** The Harness may require WSL2 on Windows, for Kani only. Kani proves shared logic that does not depend on the operating system, so a proof under WSL2 holds for Windows. The Windows test suite and mutation testing for Windows stay native. Fence: Kani has no Windows version, and item 6 forbids relying on CI for it ([ADR-0026](../adr/0026-kani-and-tla-in-ci.md)).
13. **GPT checks what Claude builds, then Gemini (2026-12-23).** GPT is the Tester, Reviewer and Evaluator. Gemini stands in when GPT is not available. Fence: the rule that another model family checks exists so that the checker does not share the blind spots of the builder. Gemini is neither Claude nor GPT, so that protection holds. The rest of the rule stays: blind Testers, read-only Reviewers, and a sandbox for each.
14. **Roles and limits until M3 (2026-12-23).** Each role is a fresh agent in its own sandbox ([agent isolation](../agent-isolation.md#construction-of-the-harness)).
    - **Families.** A fresh Claude designs and a fresh Claude implements. GPT or Gemini reviews the design before any test or code exists, writes the tests blind, and reviews and evaluates. The reviewing agent never wrote the tests, and preferably its family did not either. For code that GPT built, Claude tests and reviews, and GPT fixes. In mixed code the family that writes a change decides who checks it: when Claude changes code of Track A, GPT or Gemini writes new red tests for that change, and existing Claude tests count only as regression tests. A fresh Claude may look at Claude's code first. That result is labelled "unchecked" and is never evidence. So the dual review of [round 59](#round-59-supervision-and-test-ownership) does not count Claude's half on code that Claude built.
    - **Order of each slice.** Spec, design review, blind tests that are red on unchanged code for the intended reason, code, then gate, audit and mutation tests, then review and evaluation. The owner merges, and approves every Judge change and stage0. After two failed rounds a slice goes back to design.
    - **Limits.** One review covers at most 400 changed production lines and one purpose. At most three branches wait for checks, with at most 800 unchecked production lines together. Above either limit no new production code starts. New work never builds on unchecked code. Stacks that exist already are finished in order.
    - **When no checking family is available.** Claude may test, prove and review code that GPT built, draft specs up to M1 marked "draft, not reviewed", write briefs, split large diffs, and run checks again. Everything else waits: new production code by Claude, also with "tests later", frozen specs, details of M2 and M3, tests or proofs by Claude for code by Claude, and merges.
    - **Another family** needs the owner's explicit approval and a trial with known answers first.

    Fence: separate families exist so that a checker does not share the blind spots of the builder. One session had become Controller, Designer and Implementer at once, and unchecked work had grown past what a review can read.
15. **Claude only while GPT and Gemini are out (2026-12-23).** The owner's words: "go with claude only now". This changes item 14 for that time and postpones the check by another family. It never drops it.
    - **Roles.** Every role is Claude, and each is a separate fresh agent with only its own inputs: Designer, design reviewer, blind Tester, Implementer, Reviewer and Evaluator. No agent holds two of them for one slice. The session that starts them is only the Controller.
    - **Checks.** Every mechanical check still runs and must pass: gate, audit, red-first, strict mutation testing, planted faults, and Kani and TLA+ with their own checks against an empty pass.
    - **Label.** Work built this way carries "not cross-checked" in the `Why:` or `Audit:` line of its commit. A register lists each slice with its commits, its Tester and its Reviewer.
    - **Merge gate.** Nothing merges and stage0 does not start until GPT or Gemini has reviewed every slice with that label, in batches of at most 400 lines. A draft pull request for CI results is titled "[not cross-checked]".
    - **Limits.** A slice stays at 400 lines and one purpose. The limits on waiting branches and unchecked lines rest in this mode, because the queue of postponed reviews replaces them.

    Fence: item 14 has another family check, so that a checker does not share the blind spots of the builder. The merge gate keeps that protection. Only the time of the check moves.
16. **No waiting for another family (2026-12-23).** The owner's words: "wont it take too long if we keep waiting we are slower than doing it manually atp". This replaces the merge gate of item 15. The rest of item 15 stays, and it now holds until M3 or M4.
    - **Merge.** The owner merges a slice when every mechanical check passes on all three systems and a fresh Claude Reviewer approves it. It keeps the label "not cross-checked" and its row in the register.
    - **Later check.** When GPT or Gemini is back, it reviews the register in batches of at most 400 lines beside the running work. Its findings are fixed in new commits. Nothing stops for it.
    - **Stage0 and dogfooding** still wait for the check by another family.
    - **What blocks.** After one round of fixes only a blocker stops a slice: a false success or a check that passes without checking, a second dispatch, a wrong recorded cause, a process left running, private details, or a failing required check. Every other finding goes on the register.

    Fence: item 15 put the check by another family before the merge, so that shared blind spots stay out of the main branch. The owner accepts that such a fault can now reach it. Stage0, which judges later work, keeps that protection.
17. **Smaller answers (2026-12-24).**
    - **Order of the later check.** GPT reads the critical path first: the Engine adapters, the offline controller, the Linux sandbox, the real run. Then the rest of the register.
    - **Lint rules.** Rules 5, 7 and 11 of ADR-0032 stay in M0.
    - **Access rights of the fixture.** The controller checks them on every file and folder of the fixture, not only on the folders that ADR-0018 names. Fence: ADR-0014 asks for a protected fixture, and ADR-0018 names five folders because it describes how to make one. A loose file deeper down could be changed by another user before it is read.
18. **Before the first real run (2026-12-25).**
    - **Tests of hostile escapes come in M0, before the first real run.** Real runs in M0 are Linux only, so the Linux attempts are needed now, and those for Windows and macOS before a real Engine first runs there. The throwaway VM of that run is a second layer and stands in only for the install self-test, the second observer and the version tracking of ADR-0029, which stay in M1. Fence: a VM limits the damage of an escape but doesn\x27t show one.
    - **The network inside that VM may stay open until the Engine reaches only its provider.** The VM holds only the task and the login token, and the owner cancels the token right after the run. What only that later step closes is a known gap, never a pass.
    - **After that step the token stays outside the sandbox.** The Harness adds it to the requests to the provider, and the Engine never holds it. Fence: a token in the sandbox can leave it in a form that no search finds.
    - **The nested sandbox.** Inside a sandbox the owner of `bwrap` is hidden. It may be accepted only when the outer launcher, after its full check, has passed in the fingerprint of the same file, read-only. Fence: any wider rule trusts an unknown owner. Not built yet: it costs more than a small slice.
    - **Variables of `just`.** The preflight and both hooks refuse each name that starts with `JUST`. Fence: `JUST_NO_DEPS=true` let a hook pass without a check.
    - **The compiler enforces every lint that we deny,** with `-F` in place of `-D` in our own code, together with lint rule 1 of ADR-0032. Fence: with `-D`, an `allow` that a macro hides is not seen. The reader of the Judge stays, because the compiler sees nothing behind `cfg(not(clippy))`.
    - **M1, only recorded:** a list of allowed sites for each task, blocked by default, through the Harness and with a log. Dependencies are fetched before the run and are read-only for the Engine.

## Publication boundary

Release follows completion and testing, owner approval, project licensing, dependency and attribution review, a real independent maintenance identity, enforceable ownership and CI. Verify external contributions, documentation, disclosure and conduct processes, release signing, provenance, and secret-free fork handling before publication. The [development snapshot policy](../../README.md#review-and-release-boundary) distinguishes public source visibility from a tested release. This sanitized design record does not authorize a release.

## Round 61 — Mathematical verification (owner decisions, 2026-12-19)

- **Gate.** Start proofs and automated checks alongside the relevant controller code. Require both before offline M0 acceptance, not before earlier implementation or tests. Keep the existing Judge, acceptance, drift-review and runtime isolation gates. See rounds 33–36 (done and testing), round 40 (bootstrap steps 6–9), Rust G10, and round 60 (decision A, items 5–6).
- **M0 scope.** Prove two rules: (1) no task dispatch before durable authorization; (2) no second dispatch for the same attempt after a crash or restart. If the earlier outcome is unknown, pause and reconcile rather than retry. This makes round 40’s SQLite run record and round 43’s idempotent, resumable task steps precise. State the launcher assumptions; a proof about the controller alone does not establish what the launcher did.
- **Evidence.** Require an independently reviewed mathematical proof that states its assumptions and shows the rules hold initially and that each allowed transition, including recovery, preserves them. Require automated checks against the actual Rust implementation. Bounded model checking may support the proof but is not, on its own, a general proof. Verify Docker and OS isolation separately on the real runtime.
- **Later milestones.** Apply the same proof-and-test requirement to safety-critical rules added or changed in M1, M2 or M3. Do not require new proofs for unrelated components.

## Offline M0 deadline and recovery (owner decision, 2026-12-21)

[ADR 0017](../adr/0017-whole-run-deadline.md) extends Round 61 for the disposable offline fixture. First failure wins. Under the Supervisor state lock resolve due limits, then latch a nonzero Engine exit or Judge rejection before either store write. A delayed write cannot turn that cause into timeout. Require separate red-first regressions for both, controlled deadline and real contention checks, Supervisor properties, seeded replay and at least 100 real Controller kills with restarts per OS.

Two limits are accepted for offline M0 only.

- **Stalled disk** — A nonreturning OS disk write may delay CLI exit. Revisit in M1 with process isolation.
- **Windows descendants after a controller crash** — Windows kills the Job on last handle close, but restart cannot prove all descendants gone. Restart still refuses dispatch. Close this gap before any real agent on Windows.

Neither exception permits false success or a second dispatch. Keep all other evidence, severity and acceptance gates unchanged.

## Offline M0 candidate

The stub description above records the earlier snapshot. The public candidate
covers one offline slice with an inert Engine. [ADR 0018](../adr/0018-self-contained-acceptance.md)
supersedes pre-Nextest fixture preparation and handoff. Linux and Windows
require supervised dispatch evidence. macOS requires pinned refusal.
Publication confers no acceptance, merge approval or gate waiver.

### M0 adapter scope

On 2026-12-21 the owner superseded the earlier adapter deferral. Both real
Claude Code and Codex are required later in M0, outside this fixture slice.

### Round 40

Bootstrap steps 6–9 require a real CLI acceptance test with a stub Engine
first, then successive reviewed slices for the CLI, worktree, supervision,
gate, SQLite and Windows Job Objects. Require checks across Linux, Windows
and macOS, audit protected paths, skips and test counts, then run one real
task on the Harness itself before stage0. Owner promotion remains required.

Round 61 cites rounds 33–36 for done and testing, and Round 43 for
idempotent, resumable task steps.

### Round 62

[ADR 0003](../adr/0003-setup-auto-install-fence.md) requires setup to disable
implicit toolchain installation before any command runs.

### Round 63

[ADR 0004](../adr/0004-gate-fixture-startup.md) isolates the gate fixture
from inherited Git settings while retaining fixture-selected indexes.

### Round 64

[ADR 0005](../adr/0005-setup-fixture-git-isolation.md) covers setup fixture
isolation and opt-in startup verification.

### Round 65

[ADR 0006](../adr/0006-rust-test-scratch-ownership.md) requires exclusive
acquisition before Rust test fixtures may clean up scratch trees.
