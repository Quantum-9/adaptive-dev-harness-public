# 31. System bubblewrap is the Linux sandbox

Date: 2026-12-23
Status: Accepted (owner decision, 2026-12-23). Not built yet. Two [open points](#open-points-for-the-owner) are not decided
Supersedes: [ADR-0027](0027-user-namespaces-on-ubuntu.md) Let only the Harness create user namespaces on Ubuntu
Replaces: decision 4 of ADR-0030, a PID namespace for the Linux Engine

## Context

The Harness needs its own namespaces on Linux to find and end every process of a run. Ubuntu restricts them, and [ADR-0027](0027-user-namespaces-on-ubuntu.md) answered that with an AppArmor profile for the Harness. A review on 2026-12-23 found three holes in that answer:

1. **The profile can't cover the tests.** A profile names a program by its path. The acceptance test builds the Harness under a random scratch path, and the contract suite runs from a test binary. Covering both needs a wildcard over folders that the user can write. [Chromium warns](https://chromium.googlesource.com/chromium/src/+/main/docs/security/apparmor-userns-restrictions.md) that anyone who can create a matching file then gets around the restriction.
2. **The nested sandbox does not speak for the profile.** Ubuntu's own [profile for `bwrap`](https://gitlab.com/apparmor/apparmor/-/raw/master/profiles/apparmor/profiles/extras/bwrap-userns-restrict) takes every capability from what `bwrap` starts. The reference Judge already runs in `bwrap`, so a sandbox inside it fails with either answer.
3. **A profile that passes its rights to children defeats the restriction.** An AppArmor developer says that an allowed program [must not start children that have capabilities](https://discourse.ubuntu.com/t/92848). The Harness starts programs that it does not trust.

On the hosted Ubuntu 26.04 runner the failing acceptance test passed once with `bwrap` in place of `unshare`. That run did not cover stop, timeouts, a crash or the network.

## Decision

1. **`/usr/bin/bwrap` from the distribution is the Linux sandbox** for the Engine, the inner Judge and the reference Judge, through one shared launcher. `unshare` goes. The Harness never searches `PATH` for `bwrap` and never ships a copy.
2. **No AppArmor profile for the Harness.** The sysctl `kernel.apparmor_restrict_unprivileged_userns` is never turned off, `bwrap` is never setuid, and no profile passes rights to children.
3. **The launcher always passes** `--unshare-user --unshare-pid --as-pid-1 --die-with-parent --proc /proc`. Both Judges also get `--unshare-net`. The Engine keeps its network until M1 controls it.
4. **Process 1 is our own init,** a part of the Harness program and not a shell. It waits for every descendant. No path of a shell is fixed in the code.
5. **Stop is proven by the kernel.** The launcher gets the number of process 1 from `--info-fd` and holds a pidfd on it. Stop kills process 1. Success, of a stop and of a run, requires that the pidfd reports that exit. An entry in `/proc` that can't be read is an error, never "gone".
6. **Ready, go and stop travel over inherited file descriptors** that the judged program does not receive. They carry what the Harness and the init say to each other. The polite stop to the Engine is a request to the program, not a control, and stays a file, as on every system.
7. **No mount point lies beneath a folder that the Engine can write.** `/run/user` and the D-Bus sockets are hidden.
8. **A preflight runs before any reservation.** `/usr/bin/bwrap` must be a regular file that belongs to root, is not setuid and can't be written by others. Then a real trial launch must succeed. Otherwise the Harness refuses, and names the cause and the fix. There is no fallback at run time.
9. **A nested sandbox on restricted Ubuntu fails loudly** with "nested sandbox not available". It is never skipped and never passed. To judge this project itself, the nested run of the reference Judge goes into a disposable VM on the same machine. [ADR-0028](0028-the-harness-is-the-safety-net.md) accepts WSL2 for Kani on the same basis. Without the VM that check fails visibly.
10. **Setup checks and prints.** `scripts/setup.sh` never needs administrator rights. It prints the steps of the table below. CI runs the same steps as the README. The change that brings the launcher also changes the README, `scripts/setup.sh` with its spec, and the workflow.
11. **This delivers the PID namespace of ADR-0030** for the Engine.
12. **Order.** The tests come first and are red, on hosted Ubuntu 26.04 with the restriction confirmed.
13. **Roles.** GPT writes the launcher. A blind Claude Tester writes T1 to T9 from the spec, without seeing the launcher.

The spec is `tests/contract/linux-sandbox.spec.md`. It comes with the controller, as do ADR-0016 and ADR-0030. Its cases T1 to T9 come from the review. T1 to T4 decide the mechanism on hosted Ubuntu 26.04 with the restriction on. If they fail because of `bwrap`, the next trial is upstream's [`unshare-userns-restrict`](https://gitlab.com/apparmor/apparmor/-/raw/master/profiles/apparmor/profiles/extras/unshare-userns-restrict) profile. Ubuntu 24.04 and 26.04 ship it in `apparmor-profiles`, not active. T5 to T9 block the merge but do not bring the Harness profile back.

## Setup by an administrator

| System | Step |
|---|---|
| Ubuntu 25.04 and later | `sudo apt install bubblewrap` |
| Ubuntu 24.04 | `sudo apt install bubblewrap apparmor-profiles`, then the commands below |
| Ubuntu 22.04, Debian, WSL2 | `sudo apt install bubblewrap`. WSL1 is refused |
| Fedora, RHEL | `sudo dnf install bubblewrap` |
| Arch | `sudo pacman -S bubblewrap`. The kernel `linux-hardened` [blocks it by default](https://wiki.archlinux.org/title/Bubblewrap): use another kernel or a VM |
| Containers | If the Harness refuses there, use the host or a VM |

On Ubuntu 24.04 first look whether something is there already:

```bash
grep -rn 'bin/bwrap' /etc/apparmor.d
cmp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/bwrap-userns-restrict
```

- The first command may name another file in which a profile starts for `/usr/bin/bwrap`, also in a form such as `/{,usr/}bin/bwrap` or `@{bin}/bwrap`. Then stop and ask whoever installed it. A rule inside a profile for another program does no harm.
- The second command may say that the files differ. Then stop too, because somebody changed that profile. "No such file" is expected the first time.

Never overwrite either. Otherwise:

```bash
sudo install -m 0644 /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
```

Only hosted Ubuntu 26.04 and 22.04 get tested now. Every other system is "expected", not "supported", until T1 to T5 pass there.

## Considered options

- **A profile for the path of the Harness** (ADR-0027). Rejected: holes 1 and 3.
- **Turn the restriction off with the sysctl.** Rejected: it removes a protection from the whole machine, and CI would prove something that a user's machine does not allow.
- **A setuid `bwrap` or helper.** Rejected: a fault in it gives administrator rights.
- **A profile that lets `bwrap` pass its rights on.** Rejected: hole 3.
- **`unshare` with upstream's profile.** Not chosen now. It is the next trial if `bwrap` fails T1 to T4.
- **Ship our own `bwrap`, or find one on `PATH`.** Rejected: the profile of the distribution covers only `/usr/bin/bwrap`, and a user's folder on `PATH` could replace it.
- **Run without a sandbox when none is available.** Rejected: the Harness could no longer prove that every process has ended.

## What follows from the decision

These points came up while the spec was written and reviewed. All are read from source, not observed on a machine.

1. **`--die-with-parent` alone does not end process 1 after a crash on restricted Ubuntu.** With `--as-pid-1`, `bwrap` sets the parent-death signal and then starts our init. Ubuntu's profile changes the AppArmor label at that start, and the kernel [clears the signal](https://github.com/torvalds/linux/blob/v7.0/security/apparmor/lsm.c#L954-L970) when the label changes. So the init sets the signal again itself, after its start. It also ends when the Harness's end of the channel closes.
2. **Nothing searches the host's `/proc` for a proof.** An ordinary user can't read the namespace links of root's processes, so with decision 5 every search would end in an error. The pidfd is the only proof.
3. **The init proves its own state before the program starts.** A `bwrap` that leaves something out, such as an old one or a wrapper, could otherwise pass the trial without a sandbox. The spec lists what the init checks, and where the word of `bwrap` is enough and why.

## Open points for the owner

**1. D-Bus.** Programs on a Linux desktop can ask each other to do things through a message service called D-Bus, and while the Engine may use the network we can block only the usual ways to it (`/run/user` and `/run/dbus`), not every way: is it enough to close the rest in M1, before a real Engine runs?

Recommended: yes. Both Judges have no network, so for them only a bus with a socket file outside these two folders stays reachable, and only for the inner Judge.

**2. A nested run.** When the Harness runs inside another sandbox, the system hides who owns a file, so the Harness can't check there that the sandbox program `bwrap` belongs to the administrator, as decision 8 demands. May it accept the program there when the file's permissions let nobody but that hidden owner change it and a real trial works, or must it always refuse, so that testing this project itself needs a virtual machine on every Linux and not only on restricted Ubuntu?

Recommended: accept it there. Whoever built the outer sandbox already chose every file in it, `bwrap` and the Harness included. On the host nothing changes.

- **Until the owner agrees, decision 8 holds as written:** every nested run is refused with "nested sandbox not available", unless the outer sandbox puts a file there that shows as root's. Then the trial decides, and a refusal names its own cause.
- **What accepting gives up:** inside a sandbox the Harness can't tell root from another unknown user of the host.
- **What is so either way:** where the outer sandbox gives the user the number 0, the user's own files already show as root's.
- The spec holds the exception as one part that can be taken out.

## Open risks

- **An open flaw in Ubuntu's `bwrap`.** With [CVE-2026-87766](https://ubuntu.com/security/CVE-2026-87766), setup can follow a symbolic link and create files on the host. Upstream fixed it in 0.12.0. Ubuntu shipped a fix and [took it back](https://ubuntu.com/security/notices/USN-8779-2) because it broke other programs. The rule about mount points and T7 reduce the exposure. Recheck when Ubuntu ships a fix.
- **An Engine with a sandbox of its own** will probably fail inside ours on restricted Ubuntu. Before M1, choose for each Engine: our sandbox as the only boundary, or a VM. Never switch the sandbox of an Engine off silently.
- **`bwrap` is not a complete policy.** System call filters, network control and requests to services outside the sandbox stay M1 work.
- **Limits of the launcher itself** stand in the spec, under "Known limits".
- **Ubuntu can change its profile.** The trial launch notices a block, not a subtle change. Run T1 to T4 again after system updates.

## Consequences

- A Linux system without a working `bwrap` cannot run an Engine or a Judge.
- Every Linux user needs one step by an administrator, once.
- A test that starts a sandbox can't run inside the reference Judge on restricted Ubuntu.

## Sources

- bubblewrap: [manual](https://github.com/containers/bubblewrap/blob/main/bwrap.xml) and [source](https://github.com/containers/bubblewrap/blob/v0.11.1/bubblewrap.c). Without `--as-pid-1` it returns when the first program ends, even if another one is still alive. It reports death by signal `n` as exit code `128+n`.
- Linux 7.0: [`exit_notify`](https://github.com/torvalds/linux/blob/v7.0/kernel/exit.c#L736) ends the whole PID namespace before it reports the exit of process 1. [pidfd_open(2)](https://man7.org/linux/man-pages/man2/pidfd_open.2.html) describes the report.
- Others who use the distribution's `bwrap`: [Codex](https://developers.openai.com/codex/concepts/sandboxing.md) and [Claude Code](https://code.claude.com/docs/en/sandbox-troubleshooting.md). The latter suggests a broader profile, which hole 3 rules out here.
- [Bazel](https://github.com/bazelbuild/bazel/issues/24081) users write profiles for paths in their home folder. That is hole 1.
