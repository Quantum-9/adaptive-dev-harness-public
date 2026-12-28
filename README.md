# Adaptive Dev Harness

A Rust project for coordinating coding agents and independently checking their work. The current snapshot contains the Judge, its tests and the design for the controller. **The Harness executable is still a stub.** This is pre-M0 development source, not a working agent service or a production release.

Start with the [design decisions](docs/grill/grill-notes.md), [glossary](GLOSSARY.md) and [13 open Judge defects](docs/grill/judge-bootstrap.md#open-judge-bugs). The [Rust rules](docs/rust.md), [shell checks](docs/shell.md) and [role boundaries](docs/agent-isolation.md) describe how changes are to be evaluated. One rule stands above them: [the Harness is the safety net and CI is a temporary stand-in](docs/adr/0028-the-harness-is-the-safety-net.md), so every check must hold on a single machine.

## Agent handoff

Clear the documented Judge defects under supervision before stage0. Start with the first marked case, agree on the behavior and obtain independent red evidence before a fix. Follow the [review workflow](docs/grill/grill-notes.md#round-59-supervision-and-test-ownership). Each PR should state what changed, how to verify it, what remains blocked and the next bounded step. Keep private transcripts and sealed test material out of PRs.

For example, a public handoff for a documentation change could read:

- **Change:** Clarified the handoff so the next reviewer can tell which checks actually ran.
- **Evidence:** Link the public CI run for the current head. Until it finishes, mark it pending. A docs-only pass does not prove a Rust regression or mutation was exercised.
- **Drift:** Name the decision compared with the diff and record the independent review verdict, or say review is pending.
- **Next:** List unresolved blockers and one concrete next step. Leave out personal details, private links, raw logs and reviewer reasoning.

## Review and release boundary

Historical decisions explain the design. They do not transfer credentials, exceptions, approvals, merge authority or test evidence to a new repository. In particular, the zero-approval bootstrap arrangement recorded in [ADR-0001](docs/adr/0001-hand-built-judge.md) is not an authorization to skip independent review or owner approval. Do not share owner credentials with an agent. [ADR-0002](docs/adr/0002-second-supervised-judge-session.md) remains a proposal.

- The [ownership file](.github/CODEOWNERS) maps protected paths. It does not by itself enforce a review. A supervised owner-authored PR can have zero GitHub approval requirements while still requiring independent review and explicit owner approval for Judge changes. Separate agent authorship and required code-owner review belong to bootstrap step 7.
- The [workflow](.github/workflows/ci.yml) defines checks, not branch protection or evidence that a particular commit passed. Verify current protection and check results on the destination. Keep red-first evidence and audit declarations tied to the changes they actually cover.
- Publishing source for development is not promotion of stage0, acceptance of a milestone or authority to deploy, run providers or incur costs. The [release criteria](docs/grill/grill-notes.md#publication-boundary) remain separate.

## Source and fixtures

The nextest samples in [the event parser tests](crates/judge/tests/events.rs) are based on observed output. Their run identifiers, measured durations and thread metadata are synthetic. The expected statuses, assertion text, timeout boundary and test logic are unchanged. These examples are not evidence of a new run.

## License

No open-source license is granted for this development snapshot. Public visibility is not a license grant. The workspace setting `publish = false` controls publication to a crate registry, not repository visibility. The [dependency policy](deny.toml) does not license the project. Upstream materials retain their own terms and attribution.
