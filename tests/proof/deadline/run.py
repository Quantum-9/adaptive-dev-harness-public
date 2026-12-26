import argparse
import hashlib
import json
import os
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import time
import uuid
from pathlib import Path

WINDOWS = sys.platform == "win32"
SUFFIX = ".exe" if WINDOWS else ""
SOURCES = Path(__file__).resolve().parent
EXPIRY = ("blocked-git", "final-write")
CRASH = "engine-entry-crash"
RECOVERY = "recovery-bare-success"
FAILURES = {"engine-write": "EngineExit(7)", "judge-write": "JudgeRejected"}
INCONCLUSIVE = {
    "judge-abort": (0xC0000409 if WINDOWS else -signal.SIGABRT, b""),
    "judge-exit-101": (101, b""),
    "judge-exit-1": (1, b""),
    "judge-exit-1-text": (1, b"the check did not finish\n"),
}
UNREADABLE = {"rustfmt-unparsable": b"\nfn unparsable( {\n", "rustfmt-not-utf8": b"\n// \xff\n"}
HELD = (*INCONCLUSIVE, *UNREADABLE)
CRASH_SERIES = "crash-restart"
SELECTABLE = (*EXPIRY, "control", CRASH, RECOVERY, *FAILURES, *HELD, CRASH_SERIES)
STAGES = ("proposal-commit", "proposal-returned", "decided", "attested")
LOCK_EVENTS = ("proposal-busy", "proposal-acquired")
LATE_EVENTS = ("wall-expired", "write-delayed")
EVENTS = (*LOCK_EVENTS, *LATE_EVENTS, *FAILURES, *STAGES)
REQUIRED_KILLS = 100
SCOPE = (
    "ACCEPTED-LIMIT stalled-disk: ADR 0017 accepts a nonreturning OS disk write for offline M0",
    f"SCOPE {sys.platform} only: the other OS, controlled clock, proptest and simulation run separately",
)
PARTIAL_EXIT = 3
CRASH_SIGNAL = 86 if WINDOWS else signal.SIGKILL
CRASH_EXIT = 86 if WINDOWS else -signal.SIGKILL
ATTEMPT_COLUMNS = ("id", "task", "worktree", "engine", "state")
OBSERVATION_COLUMNS = ("id", "reason")
EPOCH_COLUMNS = ("slot", "epoch", "deadline_ns")
PROPOSAL_COLUMNS = ("id", "epoch", "commit_id", "revision", "result")
ATTESTATION_COLUMNS = ("id", "epoch", "commit_id", "confirmed_ns", "deadline_ns")
RECEIPT = re.compile(
    rb"base=([0-9a-f]{40}|[0-9a-f]{64})\ncandidate=([0-9a-f]{40}|[0-9a-f]{64})\n"
)
TOKEN = re.compile(r"[a-z0-9][a-z0-9-]{0,63}")
COMMIT_ID = re.compile(r"[0-9a-f]{32}")
EVENT_LINE = re.compile(
    rb"(0|[1-9][0-9]{0,19}) ([1-9][0-9]{0,19}) "
    rb"(Pending|JudgeRejected|Indeterminate|(?:EngineExit|Timely)\([0-9]+\)|Expired\([A-Za-z]+\))\n?"
)
WALL_EXPIRED = re.compile(r"Expired\([A-Za-z]*Wall[A-Za-z]*\)")
TIMELY = re.compile(r"Timely\(([0-9]+)\)")
FIXTURE_ROOT = re.compile(rb"deadline-[0-9a-f]{12}-[a-z0-9-]+")
DESCENDANT = b"--adh-proof-descendant"
TASK = "deadline check"
ATTEMPT = "offline-m0"
WITNESS = b"1\0deadline check\0"
JUDGE_LAUNCH = b"check\n"
SEED = b"#![forbid(unsafe_code)]\n"
GREEN = b"\nconst _ADH_WORKTREE_WITNESS: bool = true;\n"
UNFORMATTED = b"\nconst _ADH_WORKTREE_WITNESS:bool=true;\n"
REFUSAL = b"harness: execution unavailable\n"
POLICY = "command_ms=30000\ninactivity_ms=30000\nwall_ms=10000\ngrace_ms=500"
WALL = 10.0
WALL_NS = 10_000_000_000
FIRST_GIT_LIMIT = 0.5
FAILURE_RELEASE = 9.0
WRITE_DELAY_LIMIT = 1.0
GIT_RELEASE = 8.0
CONTROL_ROLLBACK = 8.25
EXPIRY_ROLLBACK = 10.25
EXIT_LIMIT = 18.0
QUIESCENCE_LIMIT = 15.0
SLACK = 0.25
clock = time.perf_counter


class Invalid(Exception):
    pass


class Failure(Exception):
    pass


def file_hash(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def safe(value):
    if value is None or type(value) is int:
        return value
    if isinstance(value, str) and TOKEN.fullmatch(value):
        return value
    raw = value if isinstance(value, bytes) else str(value).encode("utf-8", "surrogatepass")
    return f"sha256:{hashlib.sha256(raw).hexdigest()}"


def fixture_action(inputs, action, root):
    return subprocess.run(
        [
            str(inputs.pwsh), "-NoProfile", "-NonInteractive", "-File",
            str(SOURCES / "windows-fixture.ps1"), "-Action", action, "-Root", str(root),
        ],
        stdin=subprocess.DEVNULL, capture_output=True, text=True,
    )


def parse_event(name, raw):
    if name == "proposal-returned":
        if raw not in (b"proposal-returned", b"proposal-returned\n"):
            raise Invalid("probe event proposal-returned is malformed")
        return None, None
    match = EVENT_LINE.fullmatch(raw)
    if match is None:
        raise Invalid(f"probe event {name} is malformed")
    if int(match[2]) != WALL_NS:
        raise Invalid(f"probe event {name} does not carry the sealed wall budget")
    return int(match[1]), match[3].decode()


class Session:
    def __init__(self, process, start):
        self.process = process
        self.start = start
        self.exited = None
        self.injected = False

    def poll(self):
        if self.exited is None and self.process.poll() is not None:
            self.exited = clock()
        return self.exited is not None


class Case:
    def __init__(self, name, inputs, stage):
        self.name = name
        self.stage = stage
        self.pause = stage or (name if name in FAILURES else None)
        self.flow = "control" if name == RECOVERY else "crash" if stage else name
        self.kind = "synthetic-recovery" if name == RECOVERY else stage or "ordinary"
        self.inputs = inputs
        self.root = inputs.scratch / f"deadline-{uuid.uuid4().hex[:12]}-{name}"
        self.positive = self.root / "positive"
        self.repo = self.positive / "repo"
        self.barrier = self.root / "barrier"
        self.probe = self.root / "probe"
        self.evidence = self.root / "evidence"
        self.tools = self.root / "tools"
        self.store = self.positive / "attempts.sqlite3"
        self.engine = self.positive / "bin" / f"m0-fake-engine{SUFFIX}"
        self.forwarder = self.tools / f"git{SUFFIX}"
        self.harness = self.tools / f"harness{SUFFIX}"
        self.judge = self.tools / f"rustfmt{SUFFIX}" if name in INCONCLUSIVE else None
        self.baseline = SEED + UNREADABLE.get(name, b"")
        self.revision = None
        self.events = []
        self.checks = []
        self.observed = []

    def event(self, label, start, at):
        self.events.append({"event": label, "seconds": round(at - start, 6)})

    def observe(self, label, **values):
        self.observed.append({"observed": label, **values})

    def observe_exit(self, label, session, killed):
        out, err = self.streams(label)
        ended = "driver-cleanup" if killed else "injected-crash" if session.injected else "cli"
        self.observe(
            f"{label} exit", code=session.process.returncode, ended_by=ended,
            stdout_bytes=len(out), stderr_bytes=len(err), stderr_is_refusal=err == REFUSAL,
        )

    def observe_store(self, label, state):
        attempts = state["attempts"]
        inexact = None
        if len(attempts) == 1:
            inexact = list(self.mismatched(attempts, attempts[0]["state"]))
        self.observe(
            f"{label} store",
            version=state["version"],
            attempts=[{"id": safe(row["id"]), "state": safe(row["state"])} for row in attempts],
            inexact_attempt_fields=inexact,
            observations=[[safe(value) for value in row] for row in state["observations"]],
            **{
                name: [{key: safe(value) for key, value in row.items()} for row in state[name]]
                for name in ("run_epoch", "proposals", "attestations")
            },
        )

    def probe_events(self):
        return {
            name: parse_event(name, (self.probe / name).read_bytes())
            for name in EVENTS if (self.probe / name).exists()
        }

    def failed(self):
        return list(dict.fromkeys(item["check"] for item in self.checks if not item["passed"]))

    def check(self, label, passed):
        self.checks.append({"check": label, "passed": bool(passed)})

    def require(self, label, passed):
        self.check(label, passed)
        if not passed:
            raise Failure(label)

    def mismatched(self, attempts, state):
        if len(attempts) != 1:
            return ATTEMPT_COLUMNS
        worktree = f"{self.positive / 'worktree'}@{self.revision}"
        accepted = {
            "id": (ATTEMPT,),
            "task": (TASK,),
            "worktree": (worktree, f"\\\\?\\{worktree}") if WINDOWS else (worktree,),
            "engine": (str(self.engine),),
            "state": (state,),
        }
        return tuple(name for name in ATTEMPT_COLUMNS if attempts[0][name] not in accepted[name])

    def verify_attempt(self, label, attempts, state):
        wrong = self.mismatched(attempts, state)
        self.check(f"{label}: exactly one attempt", len(attempts) == 1)
        for name in ATTEMPT_COLUMNS:
            self.check(f"{label}: attempt {name} exact", name not in wrong)
        return not wrong

    def runtime_env(self):
        home = self.positive / "home"
        temporary = self.positive / "tmp"
        env = {
            "HOME": str(home),
            "TMPDIR": str(temporary),
            "LC_ALL": "C",
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": str(home / "m0-test.gitconfig"),
        }
        if WINDOWS:
            system = Path(os.environ["SystemRoot"])
            env.update(
                SystemRoot=str(system),
                USERPROFILE=str(home),
                TEMP=str(temporary),
                TMP=str(temporary),
                PATH=os.pathsep.join((str(system / "System32"), str(system))),
            )
        else:
            env["PATH"] = "/usr/bin:/bin"
        return env

    def helper(self, action):
        result = fixture_action(self.inputs, action, self.root)
        if result.returncode != 0:
            if self.evidence.is_dir():
                (self.evidence / f"helper-{action}.log").write_text(result.stderr, encoding="utf-8")
            raise Invalid(f"windows fixture action {action} failed")
        return result.stdout.strip()

    def build(self, label, command, env, cwd):
        with open(self.evidence / f"{label}.log", "wb") as log:
            result = subprocess.run(
                command, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                stdout=log, stderr=subprocess.STDOUT,
            )
        if result.returncode != 0:
            raise Invalid(f"{label} failed")

    def git(self, *arguments, executable=None, directory=None):
        return subprocess.run(
            [str(executable or self.inputs.git), *arguments],
            cwd=directory or self.repo, env=self.runtime_env(),
            stdin=subprocess.DEVNULL, capture_output=True,
        )

    def seed_git(self, *arguments):
        result = self.git(*arguments)
        if result.returncode != 0:
            raise Invalid(f"seed git {arguments[0]} failed")
        return result.stdout.decode().strip()

    def directories(self):
        if WINDOWS:
            self.helper("prepare")
            return
        for leaf in (
            "", "barrier", "probe", "tools", "evidence", "positive", "positive/repo",
            "positive/repo/src", "positive/bin", "positive/home", "positive/home/hooks",
            "positive/tmp",
        ):
            (self.root / leaf).mkdir(mode=0o700)

    def seed(self):
        (self.positive / "home" / "m0-test.gitconfig").touch(exist_ok=False)
        self.seed_git("init", "--quiet", "--initial-branch=main", "--template=")
        manifest = b'[package]\nname = "deadline-seed"\nversion = "0.0.0"\nedition = "2024"\n'
        (self.repo / "Cargo.toml").write_bytes(manifest)
        (self.repo / "src" / "lib.rs").write_bytes(self.baseline)
        self.seed_git("add", "--", "Cargo.toml", "src/lib.rs")
        self.seed_git(
            "-c", "user.name=Deadline Fixture", "-c", "user.email=fixture@example.invalid",
            "commit", "--quiet", "--no-gpg-sign", "-m", "Offline deadline seed",
        )
        self.revision = self.seed_git("rev-parse", "--verify", "HEAD^{commit}")
        if self.seed_git("status", "--porcelain=v1", "--untracked-files=all"):
            raise Invalid("seed is not clean")

    def install(self, source, destination):
        shutil.copyfile(source, destination)
        if not WINDOWS:
            destination.chmod(0o700)

    def verify_pins(self, label, binary, pins):
        content = binary.read_bytes()
        if any(pin.encode() not in content for pin in pins):
            raise Invalid(f"{label} does not carry every pin of this case")
        own = {self.root.name.encode(), self.inputs.target.name.encode()}
        if set(FIXTURE_ROOT.findall(content)) - own:
            raise Invalid(f"{label} carries a pin of another case")

    def binaries(self):
        base = {key: value for key, value in os.environ.items() if not key.upper().startswith("ADH_")}
        base.pop("CARGO_BUILD_TARGET", None)
        base.update(
            CARGO_NET_OFFLINE="true", CARGO_PROFILE_DEV_DEBUG="0", RUSTC=str(self.inputs.rustc)
        )
        target = self.inputs.target
        proof = dict(
            base,
            ADH_PROOF_REAL_GIT=str(self.inputs.git),
            ADH_PROOF_CASE=self.flow,
            ADH_PROOF_POSITIVE=str(self.positive),
            ADH_PROOF_BARRIER=str(self.barrier),
        )
        programs = [("engine", self.engine), ("forwarder", self.forwarder)]
        if self.judge:
            programs.append(("judge", self.judge))
        for source, destination in programs:
            output = target / f"proof-{source}{SUFFIX}"
            self.build(
                f"build-{source}",
                [str(self.inputs.rustc), "--edition", "2024", str(SOURCES / f"{source}.rs"), "-o", str(output)],
                proof, target,
            )
            self.install(output, destination)
            self.verify_pins(source, destination, (str(self.barrier),))
        pins = dict(
            base,
            ADH_BUILD_ENGINE_PIN=str(self.engine),
            ADH_M0_BUILD_GIT=str(self.forwarder),
            ADH_M0_BUILD_CANDIDATE_FILE="src/lib.rs",
            ADH_M0_BUILD_INNER_RUSTFMT=str(self.judge or self.inputs.rustfmt),
            ADH_M0_BUILD_TEST_TIMEOUT_POLICY=POLICY,
            ADH_M0_BUILD_TEST_PROBE=str(self.probe),
        )
        unique = [str(self.engine), str(self.forwarder), str(self.probe)]
        if self.judge:
            unique.append(str(self.judge))
        if WINDOWS:
            pins["ADH_M0_BUILD_NATIVE_EPOCH"] = self.helper("epoch")
            unique.append(pins["ADH_M0_BUILD_NATIVE_EPOCH"])
        self.build(
            "build-harness",
            [
                str(self.inputs.cargo), "build", "--offline", "--locked", "--manifest-path",
                str(self.inputs.workspace / "Cargo.toml"), "-p", "harness", "--bin", "harness",
                "--target-dir", str(target / "harness"),
            ],
            pins, self.inputs.workspace,
        )
        self.install(target / "harness" / "debug" / f"harness{SUFFIX}", self.harness)
        self.verify_pins("harness", self.harness, unique)
        if WINDOWS:
            self.helper("seal")
        self.observe(
            "binary sha256", harness=file_hash(self.harness),
            engine=file_hash(self.engine), forwarder=file_hash(self.forwarder),
        )

    def self_checks(self):
        result = subprocess.run(
            [str(self.engine), "--m0-fixture-self-check"], cwd=self.repo, env=self.runtime_env(),
            stdin=subprocess.DEVNULL, capture_output=True,
        )
        if (result.returncode, result.stdout, result.stderr) != (0, b"m0-fake-engine:self-check:ok\n", b""):
            raise Invalid("engine self-check failed")
        if (self.positive / "task.witness").exists() or (self.positive / "engine.launches").exists():
            raise Invalid("engine self-check left a dispatch trace")
        for arguments in (("--version",), ("rev-parse", "HEAD"), ("rev-parse", "--verify", "refs/heads/absent")):
            real = self.git(*arguments)
            proxied = self.git(*arguments, executable=self.forwarder)
            if (real.returncode, real.stdout, real.stderr) != (
                proxied.returncode, proxied.stdout, proxied.stderr
            ):
                raise Invalid("forwarder does not preserve Git results")
        if any(self.barrier.iterdir()):
            raise Invalid("unarmed forwarder wrote a barrier")
        if any(self.probe.iterdir()):
            raise Invalid("probe directory is not fresh")
        if self.flow == "judge-write":
            formatted = subprocess.run(
                [str(self.inputs.rustfmt), "--edition", "2024"], cwd=self.tools,
                env=self.runtime_env(), input=SEED + UNFORMATTED, capture_output=True,
            )
            if (formatted.returncode, formatted.stdout) != (0, SEED + GREEN):
                raise Invalid("real Rustfmt does not reformat the rejected edit into the green edit")
        if self.name in UNREADABLE:
            candidate = self.evidence / "candidate.rs"
            candidate.write_bytes(self.baseline + GREEN)
            unread = subprocess.run(
                [str(self.inputs.rustfmt), "--check", "--edition", "2024", str(candidate)],
                cwd=self.tools, env=self.runtime_env(), stdin=subprocess.DEVNULL, capture_output=True,
            )
            if unread.returncode == 0 or unread.stdout or not unread.stderr:
                raise Invalid("real Rustfmt does not fail to read the candidate")
        if self.judge:
            ended = subprocess.run(
                [str(self.judge), "--check"], cwd=self.tools, env=self.runtime_env(),
                stdin=subprocess.DEVNULL, capture_output=True,
            )
            if (ended.returncode, ended.stdout, ended.stderr) != (*INCONCLUSIVE[self.name], b""):
                raise Invalid("Judge stand-in does not end as this case needs")
            launches = self.barrier / "judge.launches"
            if launches.read_bytes() != JUDGE_LAUNCH:
                raise Invalid("Judge stand-in does not record its launch")
            launches.unlink()

    def prepare(self):
        self.directories()
        self.seed()
        self.binaries()
        self.self_checks()

    def spawn(self, label):
        with open(self.evidence / f"{label}.stdout", "xb") as out, open(
            self.evidence / f"{label}.stderr", "xb"
        ) as err:
            start = clock()
            process = subprocess.Popen(
                [str(self.harness), "run", TASK], cwd=self.repo, env=self.runtime_env(),
                stdin=subprocess.DEVNULL, stdout=out, stderr=err,
            )
        return Session(process, start)

    def streams(self, label):
        return (
            (self.evidence / f"{label}.stdout").read_bytes(),
            (self.evidence / f"{label}.stderr").read_bytes(),
        )


def pause():
    time.sleep(0.001)


def until(session, limit, label, probe):
    while True:
        value = probe()
        now = clock()
        if now > limit:
            raise Invalid(f"missed synchronization: {label}")
        if value:
            return now
        if session.poll():
            raise Invalid(f"harness exited {session.process.returncode} before {label}")
        pause()


def sleep_until(session, at):
    while clock() < at:
        session.poll()
        pause()


def on_time(at, scheduled, label):
    if at > scheduled + SLACK:
        raise Invalid(f"missed synchronization: {label} ran late")


def wait_exit(session):
    limit = session.start + EXIT_LIMIT
    while not session.poll():
        if clock() > limit:
            raise Failure("harness did not exit by T + 18 s")
        pause()
    if session.exited > limit:
        raise Failure("harness did not exit by T + 18 s")


def process_state(pid):
    try:
        text = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return None
    fields = text[text.rindex(")") + 2:].split()
    return None if fields[0] in "ZX" else fields[19]


def linux_processes(match):
    found = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit() or int(entry.name) == os.getpid():
            continue
        links = []
        for name in ("exe", "cwd"):
            try:
                links.append(os.readlink(entry / name))
            except OSError:
                links.append("")
        started = process_state(entry.name)
        if started is not None and match(*links):
            found.append((int(entry.name), started))
    return found


class LinuxWatch:
    def __init__(self, executable, marker, expected):
        self.processes = linux_processes(lambda exe, _: exe == str(executable))
        if len(self.processes) != expected:
            raise Invalid(f"expected {expected} live fixture processes, found {len(self.processes)}")
        self.roles = [self.role(pid) for pid, _ in self.processes]

    def role(self, pid):
        try:
            arguments = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
        except OSError:
            return "unknown"
        return "descendant" if DESCENDANT in arguments else "helper"

    def live(self):
        return [
            {"role": role, "alive": process_state(pid) == started}
            for role, (pid, started) in zip(self.roles, self.processes)
        ]

    def gone(self):
        return not any(item["alive"] for item in self.live())

    def close(self):
        self.processes = []


class WindowsWatch:
    def __init__(self, executable, marker, expected):
        import ctypes

        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        self.kernel.OpenProcess.argtypes = (ctypes.c_uint32, ctypes.c_int, ctypes.c_uint32)
        self.kernel.OpenProcess.restype = ctypes.c_void_p
        self.kernel.WaitForSingleObject.argtypes = (ctypes.c_void_p, ctypes.c_uint32)
        self.kernel.WaitForSingleObject.restype = ctypes.c_uint32
        self.kernel.CloseHandle.argtypes = (ctypes.c_void_p,)
        self.handles = []
        pids = [int(line) for line in marker.read_text().split()]
        for pid in pids:
            handle = self.kernel.OpenProcess(0x00100000, 0, pid)
            if handle:
                self.handles.append(handle)
        if len(self.handles) != expected or self.any_signaled():
            found = sum(not self.signaled(handle) for handle in self.handles)
            self.close()
            raise Invalid(f"expected {expected} live fixture processes, found {found}")

    def signaled(self, handle):
        return self.kernel.WaitForSingleObject(handle, 0) == 0

    def any_signaled(self):
        return any(self.signaled(handle) for handle in self.handles)

    def live(self):
        return [
            {"role": role, "alive": not self.signaled(handle)}
            for role, handle in zip(("helper", "descendant"), self.handles)
        ]

    def gone(self):
        return all(self.signaled(handle) for handle in self.handles)

    def close(self):
        for handle in self.handles:
            self.kernel.CloseHandle(handle)
        self.handles = []


Watch = WindowsWatch if WINDOWS else LinuxWatch


def quiescent(case):
    if WINDOWS:
        return case.helper("processes") == "0"
    root = str(case.root)
    inside = lambda path: path == root or path.startswith(root + os.sep)
    return not linux_processes(lambda exe, cwd: inside(exe) or inside(cwd))


def connect(case, mode):
    connection = sqlite3.connect(
        f"{case.store.as_uri()}?mode={mode}", uri=True, timeout=1.0, isolation_level=None
    )
    connection.row_factory = sqlite3.Row
    return connection


def table(connection, name, columns):
    present = connection.execute(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?", (name,)
    ).fetchone()[0]
    if present != 1:
        raise Failure(f"{name} table is missing")
    cursor = connection.execute(f"SELECT * FROM {name}")
    if sorted(item[0] for item in cursor.description) != sorted(columns):
        raise Failure(f"{name} columns are not exact")
    return [dict(row) for row in cursor]


def rows(connection):
    attempts = table(connection, "attempts", ATTEMPT_COLUMNS)
    observations = table(connection, "attempt_observations", OBSERVATION_COLUMNS)
    return attempts, [(row["id"], row["reason"]) for row in observations]


def read_store(case):
    connection = connect(case, "ro")
    try:
        connection.execute("BEGIN")
        attempts, observations = rows(connection)
        excluded = 'INSERT INTO "attempt_observations"'
        dump = [line for line in connection.iterdump() if not line.startswith(excluded)]
        return {
            "attempts": attempts,
            "observations": observations,
            "store": dump,
            "version": connection.execute("PRAGMA user_version").fetchone()[0],
            "run_epoch": table(connection, "run_epoch", EPOCH_COLUMNS),
            "proposals": table(connection, "attempt_proposals", PROPOSAL_COLUMNS),
            "attestations": table(connection, "attempt_attestations", ATTESTATION_COLUMNS),
        }
    finally:
        connection.close()


def engine_entry(case, session):
    start = session.start
    marker = case.barrier / "engine.entered"
    at = until(session, start + WALL - SLACK, "Engine entry", marker.exists)
    case.event("engine-entered", start, at)
    case.require("entry: store exists", case.store.is_file())
    try:
        stored = read_store(case)
    except sqlite3.Error as error:
        raise Invalid(f"entry store read failed: {type(error).__name__}") from error
    exact = case.verify_attempt("entry", stored["attempts"], "claimed")
    case.require("entry: claim exact", exact)
    case.require("entry: claim unheld", stored["observations"] == [])
    case.require("entry: no proposal", stored["proposals"] == [])
    case.require("entry: no attestation", stored["attestations"] == [])
    case.require("entry: one engine launch", (case.positive / "engine.launches").read_bytes() == b"launch\n")
    case.require("entry: no task witness", not (case.positive / "task.witness").exists())
    candidate = case.positive / "worktree" / "src" / "lib.rs"
    case.require("entry: candidate unedited", candidate.read_bytes() == case.baseline)
    verified = clock()
    case.event("entry-claim-verified", start, verified)
    if verified >= start + WALL - SLACK:
        raise Invalid("missed synchronization: entry claim verified late")
    if session.poll():
        raise Invalid("harness exited while the Engine was held at entry")
    return marker


def crash(case, session, engine_gone):
    start = session.start
    if session.poll():
        raise Invalid("harness exited before the crash")
    os.kill(session.process.pid, CRASH_SIGNAL)
    session.injected = True
    while not session.poll():
        if clock() >= start + WALL:
            raise Invalid("missed synchronization: crash was not confirmed before T + 10 s")
        pause()
    case.event("controller-crashed", start, session.exited)
    if session.exited >= start + WALL or session.process.returncode != CRASH_EXIT:
        raise Invalid("harness did not end by the injected crash before T + 10 s")
    (case.barrier / "abort").touch(exist_ok=False)
    limit = clock() + QUIESCENCE_LIMIT
    while not (engine_gone() and quiescent(case)):
        if clock() > limit:
            raise Failure("owned processes outlived the crashed Controller")
        pause()
    case.event("crash-quiescent", start, clock())


def entry_crash(case, session, marker):
    watch = Watch(case.engine, marker, 1)
    try:
        crash(case, session, watch.gone)
    finally:
        watch.close()


def stage_crash(case, session):
    start = session.start
    at = until(session, start + WALL - SLACK, f"{case.stage} barrier", (case.probe / case.stage).exists)
    case.event(f"{case.stage}-paused", start, at)
    try:
        paused = read_store(case)
    except sqlite3.Error as error:
        raise Invalid(f"paused store read failed: {type(error).__name__}") from error
    case.verify_attempt("paused", paused["attempts"], final_state(case))
    case.check("paused: claim unheld", paused["observations"] == [])
    case.check("paused: proposal count", len(paused["proposals"]) == int(case.stage != "proposal-commit"))
    case.check("paused: attestation count", len(paused["attestations"]) == int(case.stage == "attested"))
    crash(case, session, lambda: True)
    case.check("crash preserved the paused store", read_store(case) == paused)


def blocked_git(case, session, first):
    start = session.start
    marker = case.barrier / "git.blocked"
    at = until(session, start + WALL - SLACK, "blocked Git entry", marker.exists)
    case.event("git-blocked", start, at)
    watch = Watch(case.forwarder, marker, 2)
    try:
        case.observe("blocked Git processes at barrier", processes=watch.live())
        try:
            wait_exit(session)
            case.event("harness-exit", start, session.exited)
        finally:
            processes = watch.live()
            case.observe(
                "blocked Git processes after exit wait",
                harness_exited=session.exited is not None, processes=processes,
            )
            case.check(
                "stalled helper and descendant terminated",
                not any(item["alive"] for item in processes),
            )
            case.check("Git was never released", not (case.barrier / "hold.expired").exists())
    finally:
        watch.close()


def await_while_locked(case, session, name, limit):
    marker = case.probe / name
    observed = False
    while not observed and clock() < limit:
        session.poll()
        observed = marker.exists()
        pause()
    if observed:
        case.event(f"{name}-observed", session.start, clock())
    case.check(f"{name} published while the writer lock was held", observed)


def delayed_failure(case, session, first):
    start = session.start
    due = start + FAILURE_RELEASE
    gate = "engine.release"
    if case.flow == "judge-write":
        gate = "status.release"
        paused = until(
            session, due - SLACK, "second replay status", (case.barrier / "status.paused").exists
        )
        case.event("status-paused", start, paused)
    sleep_until(session, due)
    if session.exited is not None:
        raise Invalid("harness exited before the delayed release")
    (case.barrier / gate).touch(exist_ok=False)
    released = clock()
    case.event(f"{gate} published", start, released)
    on_time(released, due, "delayed release")
    entered = until(session, start + WALL, f"{case.flow} barrier", (case.probe / case.flow).exists)
    case.event(f"{case.flow}-paused", start, entered)
    delayed = until(
        session, first + WALL + WRITE_DELAY_LIMIT, "write-delayed", (case.probe / "write-delayed").exists
    )
    case.event("write-delayed-observed", start, delayed)
    held = read_store(case)
    case.verify_attempt("write held", held["attempts"], "claimed")
    case.check("write held: no hold raced the failure", held["observations"] == [])
    (case.probe / f"release-{case.flow}").touch(exist_ok=False)
    case.event(f"{case.flow}-released", start, clock())
    wait_exit(session)
    case.event("harness-exit", start, session.exited)


def inconclusive_judge(case, session):
    start = session.start
    marker = case.barrier / "judge.launches"
    launched = until(session, start + WALL - SLACK, "Judge launch", marker.exists)
    case.event("judge-launched", start, launched)
    wait_exit(session)
    case.event("harness-exit", start, session.exited)
    if not marker.read_bytes().startswith(JUDGE_LAUNCH):
        raise Invalid("the first Judge launch was not a format check")


def unreadable_candidate(case, session):
    start = session.start
    paused = until(
        session, start + WALL - SLACK, "second replay status", (case.barrier / "status.paused").exists
    )
    case.event("status-paused", start, paused)
    (case.barrier / "status.release").touch(exist_ok=False)
    wait_exit(session)
    case.event("harness-exit", start, session.exited)


def held_write(case, session, first):
    start = session.start
    marker = case.barrier / "status.paused"
    at = until(session, start + GIT_RELEASE - SLACK, "second replay status", marker.exists)
    case.event("status-paused", start, at)
    watch = Watch(case.forwarder, marker, 1)
    writer = None
    try:
        try:
            writer = connect(case, "rw")
            writer.execute("BEGIN IMMEDIATE")
            attempts, observations = rows(writer)
        except sqlite3.Error as error:
            raise Invalid(f"writer barrier failed: {type(error).__name__}") from error
        locked = clock()
        case.event("writer-locked", start, locked)
        if locked >= start + GIT_RELEASE:
            raise Invalid("missed synchronization: writer locked after the Git release time")
        if case.mismatched(attempts, "claimed") or observations:
            raise Invalid("writer barrier did not find one exact claim without observations")
        sleep_until(session, start + GIT_RELEASE)
        if session.exited is not None:
            raise Invalid("harness exited before the Git release")
        (case.barrier / "status.release").touch(exist_ok=False)
        released = clock()
        case.event("git-released", start, released)
        on_time(released, start + GIT_RELEASE, "Git release")
        if case.flow == "control":
            scheduled = start + CONTROL_ROLLBACK
        else:
            scheduled = first + EXPIRY_ROLLBACK
        limit = min(scheduled, start + WALL)
        while not watch.gone():
            session.poll()
            if clock() >= limit:
                raise Invalid("missed synchronization: released Git did not exit in time")
            pause()
        confirmed = clock()
        if confirmed >= limit:
            raise Invalid("missed synchronization: Git exit confirmed late")
        case.event("git-exit-confirmed", start, confirmed)
        await_while_locked(case, session, "proposal-busy", limit)
        if case.flow == "final-write":
            await_while_locked(case, session, "wall-expired", scheduled)
        sleep_until(session, scheduled)
        case.check(
            "proposal not acquired before the writer rollback",
            not (case.probe / "proposal-acquired").exists(),
        )
        case.event("writer-rollback-started", start, clock())
        writer.execute("ROLLBACK")
        rolled = clock()
        case.event("writer-rolled-back", start, rolled)
        on_time(rolled, scheduled, "writer rollback")
    finally:
        watch.close()
        if writer is not None:
            writer.close()
    wait_exit(session)
    case.event("harness-exit", start, session.exited)


def optional(path):
    return path.read_bytes().hex() if path.is_file() else None


def snapshot(case):
    try:
        stored = read_store(case)
    except sqlite3.Error as error:
        raise Failure(f"attempt store is unreadable: {type(error).__name__}") from error
    worktree = case.positive / "worktree"
    head = None
    if worktree.is_dir():
        result = case.git("--no-optional-locks", "rev-parse", "HEAD", directory=worktree)
        head = result.stdout.decode().strip() if result.returncode == 0 else "unreadable"
    return {
        **stored,
        "witness": optional(case.positive / "task.witness"),
        "launches": optional(case.positive / "engine.launches"),
        "judge_launches": optional(case.barrier / "judge.launches"),
        "receipt": optional(case.positive / "tmp" / "judge-input.receipt"),
        "epoch": optional(case.positive / "native-epoch.slot"),
        "candidate": optional(worktree / "src" / "lib.rs"),
        "worktree_head": head,
        "events": {name: optional(case.probe / name) for name in EVENTS},
    }


def verify_proposal(case, state):
    match = RECEIPT.fullmatch(bytes.fromhex(state["receipt"] or ""))
    base, candidate = (value.decode() for value in match.groups()) if match else (None, None)
    case.check("receipt is exactly base and candidate", match is not None)
    case.check("receipt base is the seed revision", base == case.revision)
    epochs = state["run_epoch"]
    epoch = epochs[0] if len(epochs) == 1 else dict.fromkeys(EPOCH_COLUMNS)
    case.check("exactly one run epoch in slot 1", len(epochs) == 1 and epoch["slot"] == 1)
    case.check("run epoch identified", epoch["epoch"] not in (None, "", b""))
    case.check("run epoch deadline is an integer", type(epoch["deadline_ns"]) is int)
    proposals = state["proposals"]
    proposal = proposals[0] if len(proposals) == 1 else dict.fromkeys(PROPOSAL_COLUMNS)
    case.check("exactly one proposal", len(proposals) == 1)
    case.check("proposal attempt exact", proposal["id"] == ATTEMPT)
    case.check("proposal epoch exact", len(proposals) == 1 and proposal["epoch"] == epoch["epoch"])
    commit = proposal["commit_id"]
    case.check(
        "proposal commit is an opaque lowercase 32-hex identity",
        isinstance(commit, str) and COMMIT_ID.fullmatch(commit) is not None,
    )
    case.check(
        "proposal revision is the receipt candidate",
        candidate is not None and proposal["revision"] == candidate,
    )
    case.check("proposal result accepted", proposal["result"] == "accepted")
    return epoch, commit


def verify_attestation(case, state):
    epoch, commit = verify_proposal(case, state)
    attestations = state["attestations"]
    case.check("exactly one attestation", len(attestations) == 1)
    if len(attestations) != 1:
        return
    attestation = attestations[0]
    confirmed, deadline = attestation["confirmed_ns"], attestation["deadline_ns"]
    integers = type(confirmed) is int and type(deadline) is int
    case.check("attestation attempt exact", attestation["id"] == ATTEMPT)
    case.check("attestation epoch exact", attestation["epoch"] == epoch["epoch"])
    case.check(
        "attestation commit is the proposal commit",
        commit is not None and attestation["commit_id"] == commit,
    )
    case.check("attestation times are integers", integers)
    case.check("attestation deadline is the epoch deadline", deadline == epoch["deadline_ns"])
    case.check("attestation deadline is the sealed wall budget", deadline == WALL_NS)
    case.check("attestation reading is not negative", integers and confirmed >= 0)
    case.check("attestation reading is strictly before the deadline", integers and confirmed < deadline)


def final_state(case):
    if case.flow == "control" or case.stage == "attested":
        return "succeeded"
    return "failed" if case.flow in FAILURES else "claimed"


def verify_decision(case, state):
    if final_state(case) == "succeeded":
        verify_attestation(case, state)
        return
    case.check("no attestation", state["attestations"] == [])
    if case.stage in ("proposal-returned", "decided"):
        verify_proposal(case, state)
    elif case.flow != "final-write":
        case.check("no proposal", state["proposals"] == [])
    elif state["proposals"]:
        verify_proposal(case, state)


def event_contract(case):
    if case.flow == "control":
        required = (*LOCK_EVENTS, *STAGES)
    elif case.stage:
        required = STAGES[:STAGES.index(case.stage) + 1]
    elif case.flow == "final-write":
        required = ("proposal-busy", "wall-expired")
    elif case.flow in FAILURES:
        required = (case.flow, "write-delayed")
    else:
        required = ()
    forbidden = {"decided", "attested", *FAILURES}
    if case.flow != "final-write":
        forbidden.update(STAGES)
        if not case.stage:
            forbidden.update(LOCK_EVENTS)
    return required, sorted(forbidden.difference(required))


def decision_exact(case, name, decision):
    if name in ("decided", "attested"):
        timely = TIMELY.fullmatch(decision)
        return timely is not None and int(timely[1]) < WALL_NS
    if name == "wall-expired":
        return WALL_EXPIRED.fullmatch(decision) is not None
    return decision == FAILURES.get(case.flow, "Pending")


def verify_events(case, state):
    seen = case.probe_events()
    case.observe("probe events", **seen)
    required, forbidden = event_contract(case)
    for name in required:
        case.check(f"event {name} present", name in seen)
    for name in forbidden:
        case.check(f"event {name} absent", name not in seen)
    for name in required:
        if name not in seen or name == "proposal-returned":
            continue
        elapsed, decision = seen[name]
        case.check(f"event {name} decision exact", decision_exact(case, name, decision))
        if name not in ("decided", "attested"):
            case.check(f"event {name} on its side of D", (elapsed >= WALL_NS) == (name in LATE_EVENTS))
    elapsed = [seen[name][0] for name in required if name in seen and name != "proposal-returned"]
    case.check("events in order", elapsed == sorted(elapsed))
    if "decided" in seen and "proposal-commit" in seen:
        decision = seen["decided"][1]
        timely = TIMELY.fullmatch(decision)
        reading = int(timely[1]) if timely else None
        case.check(
            "timely reading follows the commit request",
            reading is not None and reading >= seen["proposal-commit"][0],
        )
        for attestation in state["attestations"]:
            case.check("attestation records the timely reading", attestation["confirmed_ns"] == reading)
        if "attested" in seen:
            case.check("attestation kept the decision", seen["attested"][1] == decision)
    if case.flow in FAILURES:
        case.observe(
            "red signature",
            missing_latch=seen[case.flow][1] != FAILURES[case.flow],
            wrong_timeout=(ATTEMPT, "wall-timeout") in state["observations"],
        )


def verify_first(case, session, state):
    out, err = case.streams("first")
    expiry = case.flow in EXPIRY
    delayed = expiry or case.flow in FAILURES
    refused = delayed or case.flow in HELD
    entry_crashed = case.flow == CRASH
    code = CRASH_EXIT if session.injected else 1 if refused else 0
    case.check("exit code", session.process.returncode == code)
    case.check("stdout empty", out == b"")
    case.check("stderr exact", err == (REFUSAL if refused else b""))
    if delayed:
        case.check("no refusal before T + 10 s", session.exited >= session.start + WALL)
    case.verify_attempt("first", state["attempts"], final_state(case))
    reason = "wall-timeout" if expiry else "judge-rejection" if case.flow == "judge-write" else None
    if case.flow in HELD:
        reason = "indeterminate"
    if case.flow in INCONCLUSIVE:
        case.check("one Judge launch", state["judge_launches"] == JUDGE_LAUNCH.hex())
    expected = [(ATTEMPT, reason)] if reason else []
    case.check("observations exact", state["observations"] == expected)
    verify_decision(case, state)
    verify_events(case, state)
    if entry_crashed:
        case.check("no task witness", state["witness"] is None)
    else:
        case.check("one exact task witness", state["witness"] == WITNESS.hex())
    case.check("one engine launch", state["launches"] == b"launch\n".hex())
    if not refused or state["worktree_head"] is not None:
        edit = b"" if entry_crashed or case.flow == "engine-write" else GREEN
        candidate = case.baseline + (UNFORMATTED if case.flow == "judge-write" else edit)
        case.check("worktree at seed revision", state["worktree_head"] == case.revision)
        case.check("candidate exact", state["candidate"] == candidate.hex())
    if WINDOWS:
        case.check("epoch spent", state["epoch"] == b"S".hex())


def restart(case, label, expected):
    session = case.spawn(label)
    try:
        wait_exit(session)
        case.event(f"{label}-exit", session.start, session.exited)
        case.require(f"{label} quiescent", quiescent(case))
    finally:
        case.observe_exit(label, session, stop(session))
    out, err = case.streams(label)
    case.check(f"{label} exit 1", session.process.returncode == 1)
    case.check(f"{label} stdout empty", out == b"")
    case.check(f"{label} stderr exact", err == REFUSAL)
    after = snapshot(case)
    case.observe_store(label, after)
    for name, value in expected.items():
        case.check(f"{label} {name} exact", after[name] == value)


def stop(session):
    if session.process.poll() is not None:
        return False
    session.process.kill()
    session.process.wait()
    return True


def remove_attestation(case):
    connection = connect(case, "rw")
    try:
        connection.execute("PRAGMA foreign_keys = ON")
        if connection.execute("PRAGMA foreign_keys").fetchone()[0] != 1:
            raise Invalid("synthetic import could not enforce foreign keys")
        connection.execute("BEGIN IMMEDIATE")
        removed = connection.execute(
            "DELETE FROM attempt_attestations WHERE id = ?", (ATTEMPT,)
        ).rowcount
        if removed != 1:
            raise Invalid("synthetic import did not remove exactly one attestation")
        connection.execute("COMMIT")
        if connection.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] != 0:
            raise Invalid("synthetic import could not be checkpointed")
    finally:
        connection.close()


def recover_bare_success(case, control):
    if case.failed():
        raise Failure("synthetic recovery not attempted: its control was not valid")
    remove_attestation(case)
    bare = snapshot(case)
    excluded = 'INSERT INTO "attempt_attestations"'
    expected = dict(
        control, attestations=[],
        store=sorted(line for line in control["store"] if not line.startswith(excluded)),
    )
    if dict(bare, store=sorted(bare["store"])) != expected:
        raise Invalid("synthetic import changed more than the attestation")
    case.observe_store("synthetic import", bare)
    digest = file_hash(case.store)
    for label in ("synthetic-restart", "synthetic-restart-repeat"):
        restart(case, label, bare)
        case.check(f"{label} database file unchanged", file_hash(case.store) == digest)


def execute(case):
    case.prepare()
    (case.barrier / "armed").touch(exist_ok=False)
    if case.pause:
        (case.probe / f"pause-{case.pause}").touch(exist_ok=False)
    session = case.spawn("first")
    start = session.start
    try:
        case.event("spawn", start, start)
        entered = case.barrier / "first.entered"
        first = until(session, start + FIRST_GIT_LIMIT, "first Git entry", entered.exists)
        case.event("first-git", start, first)
        marker = engine_entry(case, session)
        if case.name == CRASH:
            entry_crash(case, session, marker)
        elif case.name == "engine-write":
            delayed_failure(case, session, first)
        else:
            (case.barrier / "engine.release").touch(exist_ok=False)
            case.event("engine-released", start, clock())
            if case.name == "blocked-git":
                blocked_git(case, session, first)
            elif case.name == "judge-write":
                delayed_failure(case, session, first)
            elif case.stage:
                stage_crash(case, session)
            elif case.name in INCONCLUSIVE:
                inconclusive_judge(case, session)
            elif case.name in UNREADABLE:
                unreadable_candidate(case, session)
            else:
                held_write(case, session, first)
        case.check("run quiescent", quiescent(case))
    finally:
        (case.barrier / "abort").touch()
        case.observe_exit("first", session, stop(session))
    state = snapshot(case)
    case.observe_store("first", state)
    verify_first(case, session, state)
    (case.barrier / "armed").unlink()
    if case.pause:
        (case.probe / f"pause-{case.pause}").unlink()
    if session.injected:
        held = [] if case.stage == "attested" else [(ATTEMPT, "indeterminate")]
        expected = dict(state, observations=held)
        restart(case, "restart", expected)
        restart(case, "restart-repeat", expected)
    elif case.name == RECOVERY:
        recover_bare_success(case, state)
    else:
        restart(case, "restart", state)


def observe_failure(case):
    try:
        case.observe("after failure probe events", **case.probe_events())
    except (Invalid, OSError) as error:
        case.observe("after failure probe events", unreadable=type(error).__name__)
    try:
        if case.store.is_file():
            case.observe_store("after failure", read_store(case))
        else:
            case.observe("after failure store", present=False)
    except (Failure, sqlite3.Error, OSError) as error:
        case.observe("after failure store", unreadable=type(error).__name__)


def run_case(name, inputs, stage=None):
    case = Case(name, inputs, stage)
    try:
        execute(case)
        failed = case.failed()
        result, reason = "FAIL" if failed else "PASS", "; ".join(failed)
    except Failure as error:
        result, reason = "FAIL", "; ".join(dict.fromkeys([str(error), *case.failed()]))
    except Invalid as error:
        result, reason = "INVALID", str(error)
    except sqlite3.Error as error:
        result, reason = "INVALID", f"driver store error: {type(error).__name__}"
    except OSError as error:
        result, reason = "INVALID", f"driver I/O error: {type(error).__name__} {error.errno}"
    if result != "PASS":
        observe_failure(case)
    if case.evidence.is_dir():
        report = {
            "case": name, "kind": case.kind, "platform": sys.platform, "result": result,
            "reason": reason, "events": case.events, "observed": case.observed,
            "checks": case.checks,
        }
        (case.evidence / "result.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"{result} {name} [{case.kind}]" + (f": {reason}" if reason else ""), flush=True)
    if stage and result == "PASS":
        print(f"  evidence: {case.root.name}/evidence", flush=True)
        return result
    for item in case.events:
        print(f"  {item['seconds']:>10.6f} {item['event']}", flush=True)
    for item in case.observed:
        values = {key: value for key, value in item.items() if key != "observed"}
        print(f"  observed {item['observed']}: {json.dumps(values)}", flush=True)
    print(f"  evidence: {case.root.name}/evidence", flush=True)
    return result


def run_crashes(inputs):
    results = []
    kills = dict.fromkeys(STAGES, 0)
    for index in range(inputs.crash_count):
        if index >= len(STAGES) and set(results) != {"PASS"}:
            print(f"STOPPED {CRASH_SERIES}: {len(results)} of {inputs.crash_count} attempted", flush=True)
            break
        stage = STAGES[index % len(STAGES)]
        result = run_case(f"crash-{index + 1:03}", inputs, stage)
        results.append(result)
        kills[stage] += result == "PASS"
    print(f"KILLS {json.dumps(kills)}", flush=True)
    return results


def private_target(inputs):
    target = inputs.scratch / f"deadline-{uuid.uuid4().hex[:12]}-cargo"
    if not WINDOWS:
        target.mkdir(mode=0o700)
    elif fixture_action(inputs, "target", target).returncode != 0:
        raise Invalid("private cargo target could not be created")
    return target


def crash_count(value):
    count = int(value)
    if count < len(STAGES):
        raise argparse.ArgumentTypeError("expected at least one crash per barrier")
    return count


def absolute(value):
    path = Path(value)
    if not path.is_absolute() or ".." in path.parts or not path.exists():
        raise argparse.ArgumentTypeError("expected an existing absolute path without traversal")
    return path


def parse():
    parser = argparse.ArgumentParser()
    for name in ("workspace", "scratch", "rustc", "rustfmt", "cargo", "git"):
        parser.add_argument(f"--{name}", type=absolute, required=True)
    parser.add_argument("--pwsh", type=absolute, required=WINDOWS)
    parser.add_argument("--case", choices=SELECTABLE, action="append")
    parser.add_argument("--crash-count", type=crash_count, default=REQUIRED_KILLS)
    inputs = parser.parse_args()
    if sys.platform not in ("win32", "linux"):
        parser.error("only native Windows and Linux are supported")
    scratch = inputs.scratch.resolve(strict=True)
    if os.path.normcase(scratch) != os.path.normcase(inputs.scratch):
        parser.error("scratch must be a canonical path without links")
    if scratch.is_relative_to(inputs.workspace.resolve(strict=True)):
        parser.error("scratch must be outside the workspace")
    if not WINDOWS:
        status = scratch.stat()
        if status.st_uid != os.getuid() or status.st_mode & 0o077:
            parser.error("scratch must be private to the current user")
    inputs.scratch = scratch
    return inputs


def main():
    inputs = parse()
    if not WINDOWS:
        os.umask(0o077)
    selected = inputs.case or SELECTABLE
    try:
        inputs.target = private_target(inputs)
    except (Invalid, OSError) as error:
        print(f"GATE INVALID: {type(error).__name__} creating the private cargo target", flush=True)
        return 2
    results = []
    gaps = [f"NOT-RUN {name}: not selected" for name in SELECTABLE if name not in selected]
    for name in selected:
        if name != CRASH_SERIES:
            results.append(run_case(name, inputs))
            continue
        crashes = run_crashes(inputs)
        results.extend(crashes)
        confirmed = crashes.count("PASS")
        if confirmed < REQUIRED_KILLS:
            gaps.append(f"PARTIAL {CRASH_SERIES}: {confirmed} of {REQUIRED_KILLS} required kills passed")
    for line in (*SCOPE, *gaps):
        print(line, flush=True)
    print(f"COVERED {results.count('PASS')}/{len(results)} selected fixtures passed", flush=True)
    if "FAIL" in results:
        print("GATE FAILED", flush=True)
        return 1
    if "INVALID" in results:
        print("GATE INVALID", flush=True)
        return 2
    if gaps:
        print(f"GATE INCOMPLETE: partial proof, {len(gaps)} gaps remain", flush=True)
        return PARTIAL_EXIT
    print("GATE COMPLETE", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
