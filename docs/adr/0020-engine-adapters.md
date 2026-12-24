# 20. One adapter interface, with Claude Code and Codex behind it

Date: 2026-12-22
Status: Proposed

## Context

The owner decided on 2026-12-21 that M0 has two real adapters, Claude Code and Codex. Codex comes forward from M2, and Claude Code is no longer deferred. The generic ACP adapter moves from M6 to M2, next to OpenCode and Antigravity. ACP clients that drive the Harness stay in M6, and routing stays in M2. The owner confirmed three more points on 2026-12-24: the user picks the Engine for each run, Engines that the user adds come in M2, and a real agent runs only in a throwaway sandbox. They stand in the [owner decision](../grill/grill-notes.md#engines-in-m0-and-m2-2026-12-21), and this ADR settles none of them.

The offline M0 work, ADR-0003 to ADR-0018, stands on another branch. Its statements that the Claude adapter is deferred (ADRs 0009, 0010, 0011, 0014, 0015 and 0016) are superseded by this decision.

## Decision

One crate, `adapter`, will hold one trait and the drivers of the fake Engine, Claude Code and Codex. Its behaviour stands in the [spec](../../tests/adapter/adapter.spec.md), and what the two programs really print in [their recorded output](../adapters/engine-output.md). These choices need a reason here:

- **An adapter starts no process.** It says what to start, reads what the process prints and says how to ask it to stop. The controller owns every process, limit and record, so the guarantees of a run exist once and hold for each Engine.
- **The controller stops the whole process tree.** An interrupted Codex left a `git fetch` running after it had ended.
- **"Finished" says only that the Engine ended its turn cleanly.** Whether the work is right is the Judge's result. The first cause of the end stays, whatever comes later. No single signal is enough: an interrupted Claude Code run exits with 0, and a refused request ends with `"subtype":"success"`. The [report rules](../../tests/adapter/adapter.spec.md#report) say what counts.
- **The task goes to the Engine on standard input.** A task that starts with a dash or holds a quote can then never become an option, and it does not show in the process list.
- **The options of an Engine are not isolation.** They are there to switch off tools, settings and approval prompts, and [the trials](../adapters/engine-output.md#what-the-options-switched-off) show how far that went for the pinned versions. So the controller gives each Engine a clean environment and folders of its own, and the isolation around it limits files, processes and the network.
- **Pin one exact version of each Engine.** The output formats are not stable interfaces. The tests replay the output that those versions printed.
- **Record without a model.** The recordings come from the real programs in a throwaway sandbox, talking to a local stand-in for the provider's API with an invented key. They need no login and cost nothing.

## Considered options

- **Let each adapter run its own process.** Rejected: three copies of the limits and the kill path.
- **Use ACP or the providers' SDKs.** Not in M0: the two programs print what the Harness needs without another program or runtime between them. M2 looks at ACP again.

## Consequences

- A new version of an Engine needs a new pin, new recordings and a passing contract test.
- The controller must connect the adapters to its own process supervision. Several commands can be open at once, because an Engine may run tools in parallel, so its command limit has to follow each command by its ID.
- No real agent has run through an adapter yet. The plan is a trial in a sandbox after the offline M0 work is accepted.
- The interface fits Engines that read one prompt and print JSON lines. Another kind may need a bridge or a change of the interface, which M2 decides when it has a real case.
