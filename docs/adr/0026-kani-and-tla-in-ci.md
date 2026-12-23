# 26. Prove small decisions with Kani and the dispatch design with TLA+

Date: 2026-12-22
Status: Proposed. The owner required both tools in M0 on 2026-12-22. The details need the owner's approval
Extends: ADR-0002 The second supervised Judge session

## Context

The owner's main concern is faulty and weak tests. Example tests show that some inputs work. They cannot show that no input breaks a rule, or that no order of crash, restart and deadline breaks a dispatch rule: no dispatch before durable authorization, no second dispatch, and no false success. Earlier plans allowed these tools to be reported as unavailable. That is no longer an acceptable result: a tool that does not install or run is a fault to fix.

## Decision

1. **Kani proves small pure decisions** in the shipped code, for every input within the sizes each proof states. **TLC checks one TLA+ model** of authorize, claim, launch, crash, restart, deadline and success. The [proof tools spec](../../tests/shell/proof-tools.spec.md) has the contract.
2. **Every proof must catch a planted bug on every run.** A proof that cannot fail is worth nothing, and it can stop being able to fail later. So each proof has a committed planted bug, and the job fails when the proof still passes with it. Each proof must also show that the case it describes can happen, and TLC must report every action of the model as happened, with the number of states it explored.
3. **Pin every download by sha256.** Kani's release archive holds CBMC, so one hash covers both. TLC and a Temurin Java runtime have their own pins. rustup installs the compiler that Kani was built with, and its version must match the archive.
4. **Two required jobs, `kani` and `tla`,** until the Harness runs them itself ([ADR-0028](0028-the-harness-is-the-safety-net.md)). `just tla` runs on all three systems, `just kani` on Linux and macOS. Kani has no Windows version, so there it fails today. `kani` starts with the Judge's rules. `tla` starts with the M0 controller, whose design the model describes.
5. **On Windows, Kani runs in WSL2 (owner decision, 2026-12-22).** The Harness may require WSL2 on Windows, for Kani only, and the check fails when it is missing. Kani proves shared logic that does not depend on the operating system, so a proof under WSL2 holds for Windows. Code for Windows alone gets no Kani proof. The Windows test suite and mutation testing for Windows stay native. The proof tools spec and the scripts do not have this yet.
6. **Developers don't need these tools.** `scripts/setup.sh` does not install them (over 2 GB). `just kani` and `just tla` install them under `target/` on first use.
7. **Authorship (owner decision, 2026-12-22).** Only a fresh Tester writes the proofs, the model and the planted bugs, in its own sandbox, from the model family that did not build that code. Its only inputs are the spec and the owner's rules. The builder never writes them. A planted bug has to change the code, so the Tester reads the code for the patch, never for the rule.
8. **The rules come word for word from the record.** The Tester does not choose them. Each proof and property quotes its rule and names the document, and the job fails when the quote is not there. For dispatch these are the two rules of round 61, and the ban on false success in the owner decision on the offline deadline and recovery (2026-12-21).
9. **Proofs run the shipped code.** Planted bugs change only that code, stubs are refused, and the code may not mention Kani except to declare its proofs. The only change to the copy is the one version line below.
10. **Limits are stated and reviewed.** Each proof and model says which sizes it covers. The job prints them. A model names the function behind each of its steps. A step that no function of ours does, such as a power cut, is listed as outside the code with its reason, and the job prints that list.
11. **A Reviewer looks specifically for proofs that check nothing.** It is a fresh agent that did not write them, preferably from a family that did not write them either, and never from the family that built the code. When Claude wrote the proofs or the model, as for the M0 controller that GPT built, that is Gemini if available, otherwise GPT. The model of the M3 scheduler and merge queue is reviewed before its code starts.

## Considered options

- **Lower `rust-version` in the repository.** Kani 0.68.0 uses rustc 1.100.0-nightly, and Cargo refuses it for a workspace that requires 1.100.1. Rejected: the rule that `rust-version` equals the toolchain pin stays. The job proves a fresh copy of HEAD in which only that line loses its patch number. The code is the same.
- **TLC 1.8.0.** Published on 2026-12-16, so it is inside the seven-day wait, and its files have been replaced under the same version before. 1.7.4 has kept the same file since August 2024, and it fixes a fault that could hide a violated property.
- **The `kani-verifier` crate.** Rejected: it only downloads the archive without a hash check of ours and starts it. A link in the unpacked archive does the same.
- **The Java that GitHub's runners ship.** Rejected: it changes without a commit.
- **Run the planted bugs once, by hand.** Rejected: nobody would notice a proof that later stops checking anything.

## Consequences

- Kani treats concurrent code as sequential. The order of threads and processes stays with the TLA+ model, the simulation and the crash tests.
- A model describes the design, not the code. The map only shows that each named function exists. A reviewer checks that both say the same.
- The job cannot tell whether an assertion says the same as the quoted rule. That is the first question of the proof review.
- A new Rust pin that Kani's compiler does not support fails `kani` until Kani is updated too.
- `/tests/kani/`, `/tests/tla/` and every `proofs.rs` are protected paths, because removing a proof with its planted bug, or weakening one, would otherwise go unseen. The check itself cannot see that: it takes its list from the commit that it checks.
- `/target/` is a protected path too. The tools are installed there, and a tool that is already there is not hashed again. `kani` also refuses a commit that has a file there.
- Branch protection must require `kani` and `tla`. Only the owner can add them.
