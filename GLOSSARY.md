# Adaptive Dev Harness

A system that turns a prompt into a working, maintained Product by driving AI coding Engines, then keeps improving both the Product and itself.

## Layers

**Engine**:
Layer 0. An agent tool that executes work on a Model's behalf, such as Claude Code, Codex, OpenCode, Pi or Antigravity.
_Avoid_: host, harness (for these tools), runtime

**Model**:
The LLM running inside an **Engine**. One **Engine** may offer several.
_Avoid_: agent, engine

**Harness**:
Layer 1. This project: it gives **Models** context, skills and workflows, and routes work across **Engines**.
_Avoid_: framework, wrapper

**Controller**:
The deterministic code core of the **Harness**. It owns control flow, state, gates, budgets and termination; **Models** only make bounded calls inside it.
_Avoid_: orchestrator agent, manager model

**Adapter**:
The thin per-**Engine** driver implementing the 7 operations: run, stream, result + usage, resume, stop, inventory, provision. It is either native, or generic over ACP (Agent Client Protocol).

**Supervisor**:
The **Controller** part that starts every agent process tree in an OS container (Job Object / process group / container) and is the only thing allowed to kill it.

**Policy file**:
The single governance file the **Controller** enforces (stop-and-ask list, budgets, engines, secrets, retention, egress…). Changing it is stop-and-ask.

**Stop-and-ask**:
A decision that pauses the affected work until the owner explicitly approves it. Silence grants no permission.

**Immutable core**:
The parts the **Harness** may never change itself. These are the **Judge**, policy, scoring metric, **Stage0**, **Vault** and kill switch.

**Product**:
Layer 2. The software the **Harness** builds and maintains.
_Avoid_: target, project, app

## Work

**Agent**:
One fresh **Engine** process running one **Role** on one task. It has no memory between tasks.

**Role**:
A boundary of what an agent may see, which tools it may use, and what it is judged on, written as a manifest. Five are fixed (designer, implementer, tester, reviewer, evaluator); others are flexible and created per task. It is not a persona.
_Avoid_: persona, agent type

**Spec**:
The contract for a component (its LLD and interfaces). It is read-only to every **Role** except the designer.

**Spec-change request**:
A request from an implementer or tester to change the **Spec**, with behaviour-level evidence. The designer rules on it.

**Tracer bullet**:
A thin end-to-end slice through every component of a **Product**, built before going wide, to prove the interfaces connect.
_Avoid_: spike, MVP

**Slice**:
A unit of work with a specific behaviour and a way to verify it. A **Tracer bullet** is the first slice through all components.

**Handoff**:
A record of where a task stands, written so any **Model** on any **Engine** can resume it. It holds pointers, not copies.
_Avoid_: summary, checkpoint

**Rung**:
One step on the cascade from the cheapest suitable **Model** to the strongest.

**Inventory**:
The **Engines**, **Models** and rate limits available to the user, detected by probing and learned from use.
_Avoid_: plan, subscription list

**Lesson**:
The only model-written field in a run record: what to do differently next time. It is promoted into a lint/test/skill or expires.

**Run record**:
What the **Controller** observed during a run (events, test runs, diffs, usage). It lives in the controller DB, never in the repo.

**Failure summary**:
A retained account of what failed and the evidence for it. It remains available after the raw run data expires.

**Triage call**:
A bounded **Model** call the **Controller** makes on an unrecognised situation; the model picks from a fixed menu (retry, escalate, re-plan, ask the human).

**Kind tag**:
A designer-assigned label on a component (parser, concurrent, algorithmic, ML/LLM, unsafe) that adds a matching test technique to its definition of done.

**Seam test**:
A hidden test written by the tester at an interface agreed in the LLD and run from the **Vault**.

**Separation ladder**:
The fallback order for keeping implementer and tester independent: cross-family → cross-tier → fresh context. It is for users of the **Harness**. Building the **Harness** itself allows no fallback: another model family always checks.

**Stage0**:
The last-known-good **Harness** binary used to build the next version of the **Harness** itself.

**Milestone**:
A runnable demo (M0–M7), never a document.

**Known-good point**:
The tip of `main` after a PR merges. Individual commits within a PR can include a deliberately failing test.

## Quality

**Judge**:
The checks that decide whether a change is acceptable (lints, formatting, tests, supply-chain checks, the gate command, hooks, CI, branch protection). Agents never write or loosen it; it is built in owner-supervised sessions and is part of the immutable core.
_Avoid_: grader, CI (CI is only one part of it)

**Gate**:
A set of checks with one pass or fail result. The **Judge** runs the full local gate through `just check`.

**Protected path**:
A file or directory covered by ownership rules. The **Judge** paths are listed in [CODEOWNERS](.github/CODEOWNERS).

**Diff audit**:
A check of what changed between revisions. It flags changes such as removed tests, new suppressions and edits to **Protected paths** for review.

**Vault**:
The place where hidden tests and held-out data live. Only the **Harness**'s controller can read it, never an agent.

**Fitness function**:
An automated check of an architecture-level quality, such as dependency rules, guardrails or context size.

**Guardrail**:
A metric (of a **Product** in **Loop B**, or of the **Harness** in **Loop A**, e.g. cost or time) that may get worse only within its non-inferiority margin per change, and within a total cap against the **Anchor**.

**Anchor**:
The fixed baseline against which cumulative **Guardrail** drift is measured.

**Fence**:
A deliberate guard, workaround or unusual rule whose reason isn't obvious from the code. It needs a test named after its reason and an ADR or a commit `Why:` explaining that reason.

**Drift**:
The gap between where the **Product** (or the **Harness**'s own development) is heading and what the original prompt and approved architecture asked for.

## Loops

**Loop A**:
The **Harness** improving itself: its workflow, context, routing, and how it adapts to **Models**.

**Scout**:
The part of **Loop A** that looks for possible improvements in owner-curated sources grouped by trust level.

**Cooldown**:
The waiting period between a release and its eligibility for adoption. See the [tool update procedure](docs/rust.md#updating-a-tool-pin).

**Loop B**:
The **Product** improving against its success metric within its **Guardrails**.
