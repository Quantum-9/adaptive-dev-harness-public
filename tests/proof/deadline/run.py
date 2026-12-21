import argparse
import json
import os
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
CASES = (*EXPIRY, "control", CRASH)
CRASH_SIGNAL = 86 if WINDOWS else signal.SIGKILL
CRASH_EXIT = 86 if WINDOWS else -signal.SIGKILL
ATTEMPT_COLUMNS = ("id", "task", "worktree", "engine", "state")
OBSERVATION_COLUMNS = ("id", "reason")
TASK = "deadline check"
ATTEMPT = "offline-m0"
WITNESS = b"1\0deadline check\0"
SEED = b"#![forbid(unsafe_code)]\n"
GREEN = b"\nconst _ADH_WORKTREE_WITNESS: bool = true;\n"
REFUSAL = b"harness: execution unavailable\n"
POLICY = "command_ms=30000\ninactivity_ms=30000\nwall_ms=10000\ngrace_ms=500"
WALL = 10.0
FIRST_GIT_LIMIT = 0.5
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


class Session:
    def __init__(self, process, start):
        self.process = process
        self.start = start
        self.exited = None

    def poll(self):
        if self.exited is None and self.process.poll() is not None:
            self.exited = clock()
        return self.exited is not None


class Case:
    def __init__(self, name, inputs):
        self.name = name
        self.inputs = inputs
        self.root = inputs.scratch / f"deadline-{uuid.uuid4().hex[:12]}-{name}"
        self.positive = self.root / "positive"
        self.repo = self.positive / "repo"
        self.barrier = self.root / "barrier"
        self.evidence = self.root / "evidence"
        self.tools = self.root / "tools"
        self.store = self.positive / "attempts.sqlite3"
        self.engine = self.positive / "bin" / f"m0-fake-engine{SUFFIX}"
        self.forwarder = self.tools / f"git{SUFFIX}"
        self.harness = self.tools / f"harness{SUFFIX}"
        self.revision = None
        self.events = []
        self.checks = []

    def event(self, label, start, at):
        self.events.append({"event": label, "seconds": round(at - start, 6)})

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
        command = [
            str(self.inputs.pwsh), "-NoProfile", "-NonInteractive", "-File",
            str(SOURCES / "windows-fixture.ps1"), "-Action", action, "-Root", str(self.root),
        ]
        result = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True)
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
            "", "barrier", "tools", "target", "evidence", "positive", "positive/repo",
            "positive/repo/src", "positive/bin", "positive/home", "positive/home/hooks",
            "positive/tmp",
        ):
            (self.root / leaf).mkdir(mode=0o700)

    def seed(self):
        (self.positive / "home" / "m0-test.gitconfig").touch(exist_ok=False)
        self.seed_git("init", "--quiet", "--initial-branch=main", "--template=")
        manifest = b'[package]\nname = "deadline-seed"\nversion = "0.0.0"\nedition = "2024"\n'
        (self.repo / "Cargo.toml").write_bytes(manifest)
        (self.repo / "src" / "lib.rs").write_bytes(SEED)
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

    def binaries(self):
        base = {key: value for key, value in os.environ.items() if not key.upper().startswith("ADH_")}
        base.pop("CARGO_BUILD_TARGET", None)
        base.update(CARGO_NET_OFFLINE="true", RUSTC=str(self.inputs.rustc))
        target = self.root / "target"
        proof = dict(
            base,
            ADH_PROOF_REAL_GIT=str(self.inputs.git),
            ADH_PROOF_CASE=self.name,
            ADH_PROOF_POSITIVE=str(self.positive),
            ADH_PROOF_BARRIER=str(self.barrier),
        )
        for source, destination in (("engine", self.engine), ("forwarder", self.forwarder)):
            output = target / f"proof-{source}{SUFFIX}"
            self.build(
                f"build-{source}",
                [str(self.inputs.rustc), "--edition", "2024", str(SOURCES / f"{source}.rs"), "-o", str(output)],
                proof, target,
            )
            self.install(output, destination)
        pins = dict(
            base,
            ADH_BUILD_ENGINE_PIN=str(self.engine),
            ADH_M0_BUILD_GIT=str(self.forwarder),
            ADH_M0_BUILD_CANDIDATE_FILE="src/lib.rs",
            ADH_M0_BUILD_INNER_RUSTFMT=str(self.inputs.rustfmt),
            ADH_M0_BUILD_TEST_TIMEOUT_POLICY=POLICY,
        )
        if WINDOWS:
            pins["ADH_M0_BUILD_NATIVE_EPOCH"] = self.helper("epoch")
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
        if WINDOWS:
            self.helper("seal")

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

    def gone(self):
        return all(process_state(pid) != started for pid, started in self.processes)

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
            self.close()
            raise Invalid(f"expected {expected} live fixture processes")

    def signaled(self, handle):
        return self.kernel.WaitForSingleObject(handle, 0) == 0

    def any_signaled(self):
        return any(self.signaled(handle) for handle in self.handles)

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
        return attempts, observations, dump
    finally:
        connection.close()


def engine_entry(case, session):
    start = session.start
    marker = case.barrier / "engine.entered"
    at = until(session, start + WALL - SLACK, "Engine entry", marker.exists)
    case.event("engine-entered", start, at)
    case.require("entry: store exists", case.store.is_file())
    try:
        attempts, observations, _ = read_store(case)
    except sqlite3.Error as error:
        raise Invalid(f"entry store read failed: {type(error).__name__}") from error
    exact = case.verify_attempt("entry", attempts, "claimed")
    case.require("entry: claim exact", exact)
    case.require("entry: claim unheld", observations == [])
    case.require("entry: one engine launch", (case.positive / "engine.launches").read_bytes() == b"launch\n")
    case.require("entry: no task witness", not (case.positive / "task.witness").exists())
    candidate = case.positive / "worktree" / "src" / "lib.rs"
    case.require("entry: candidate unedited", candidate.read_bytes() == SEED)
    verified = clock()
    case.event("entry-claim-verified", start, verified)
    if verified >= start + WALL - SLACK:
        raise Invalid("missed synchronization: entry claim verified late")
    if session.poll():
        raise Invalid("harness exited while the Engine was held at entry")
    return marker


def crash(case, session, marker):
    start = session.start
    watch = Watch(case.engine, marker, 1)
    try:
        if session.poll():
            raise Invalid("harness exited before the crash")
        os.kill(session.process.pid, CRASH_SIGNAL)
        while not session.poll():
            if clock() >= start + WALL:
                raise Invalid("missed synchronization: crash was not confirmed before T + 10 s")
            pause()
        case.event("controller-crashed", start, session.exited)
        if session.exited >= start + WALL or session.process.returncode != CRASH_EXIT:
            raise Invalid("harness did not end by the injected crash before T + 10 s")
        (case.barrier / "abort").touch(exist_ok=False)
        limit = clock() + QUIESCENCE_LIMIT
        while not (watch.gone() and quiescent(case)):
            if clock() > limit:
                raise Failure("owned processes outlived the crashed Controller")
            pause()
        case.event("crash-quiescent", start, clock())
    finally:
        watch.close()


def blocked_git(case, session, first):
    start = session.start
    marker = case.barrier / "git.blocked"
    at = until(session, start + WALL - SLACK, "blocked Git entry", marker.exists)
    case.event("git-blocked", start, at)
    watch = Watch(case.forwarder, marker, 2)
    try:
        wait_exit(session)
        case.event("harness-exit", start, session.exited)
        case.check("stalled helper and descendant terminated", watch.gone())
        case.check("Git was never released", not (case.barrier / "hold.expired").exists())
    finally:
        watch.close()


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
        if case.name == "control":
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
        sleep_until(session, scheduled)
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
        attempts, observations, dump = read_store(case)
    except sqlite3.Error as error:
        raise Failure(f"attempt store is unreadable: {type(error).__name__}") from error
    worktree = case.positive / "worktree"
    head = None
    if worktree.is_dir():
        result = case.git("--no-optional-locks", "rev-parse", "HEAD", directory=worktree)
        head = result.stdout.decode().strip() if result.returncode == 0 else "unreadable"
    return {
        "attempts": attempts,
        "observations": observations,
        "store": dump,
        "witness": optional(case.positive / "task.witness"),
        "launches": optional(case.positive / "engine.launches"),
        "receipt": optional(case.positive / "tmp" / "judge-input.receipt"),
        "epoch": optional(case.positive / "native-epoch.slot"),
        "candidate": optional(worktree / "src" / "lib.rs"),
        "worktree_head": head,
    }


def verify_first(case, session, state):
    out, err = case.streams("first")
    expiry = case.name in EXPIRY
    crashed = case.name == CRASH
    code = CRASH_EXIT if crashed else 1 if expiry else 0
    case.check("exit code", session.process.returncode == code)
    case.check("stdout empty", out == b"")
    case.check("stderr exact", err == (REFUSAL if expiry else b""))
    if expiry:
        case.check("no refusal before T + 10 s", session.exited >= session.start + WALL)
    case.verify_attempt("first", state["attempts"], "succeeded" if case.name == "control" else "claimed")
    expected = [(ATTEMPT, "wall-timeout")] if expiry else []
    case.check("observations exact", state["observations"] == expected)
    if crashed:
        case.check("no task witness", state["witness"] is None)
    else:
        case.check("one exact task witness", state["witness"] == WITNESS.hex())
    case.check("one engine launch", state["launches"] == b"launch\n".hex())
    if not expiry or state["worktree_head"] is not None:
        candidate = SEED if crashed else SEED + GREEN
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
        stop(session)
    out, err = case.streams(label)
    case.check(f"{label} exit 1", session.process.returncode == 1)
    case.check(f"{label} stdout empty", out == b"")
    case.check(f"{label} stderr exact", err == REFUSAL)
    after = snapshot(case)
    for name, value in expected.items():
        case.check(f"{label} {name} exact", after[name] == value)


def stop(session):
    if session.process.poll() is None:
        session.process.kill()
        session.process.wait()


def execute(case):
    case.prepare()
    (case.barrier / "armed").touch(exist_ok=False)
    session = case.spawn("first")
    start = session.start
    try:
        case.event("spawn", start, start)
        entered = case.barrier / "first.entered"
        first = until(session, start + FIRST_GIT_LIMIT, "first Git entry", entered.exists)
        case.event("first-git", start, first)
        marker = engine_entry(case, session)
        if case.name == CRASH:
            crash(case, session, marker)
        else:
            (case.barrier / "engine.release").touch(exist_ok=False)
            case.event("engine-released", start, clock())
            if case.name == "blocked-git":
                blocked_git(case, session, first)
            else:
                held_write(case, session, first)
        case.check("run quiescent", quiescent(case))
    finally:
        (case.barrier / "abort").touch()
        stop(session)
    state = snapshot(case)
    verify_first(case, session, state)
    (case.barrier / "armed").unlink()
    if case.name == CRASH:
        expected = dict(state, observations=[(ATTEMPT, "indeterminate")])
        restart(case, "restart", expected)
        restart(case, "restart-repeat", expected)
    else:
        restart(case, "restart", state)
    failed = [item["check"] for item in case.checks if not item["passed"]]
    if failed:
        raise Failure("; ".join(failed))


def run_case(name, inputs):
    case = Case(name, inputs)
    try:
        execute(case)
        result, reason = "PASS", ""
    except Failure as error:
        failed = [item["check"] for item in case.checks if not item["passed"]]
        result, reason = "FAIL", "; ".join(dict.fromkeys([str(error), *failed]))
    except Invalid as error:
        result, reason = "INVALID", str(error)
    except sqlite3.Error as error:
        result, reason = "INVALID", f"driver store error: {type(error).__name__}"
    except OSError as error:
        result, reason = "INVALID", f"driver I/O error: {type(error).__name__} {error.errno}"
    if case.evidence.is_dir():
        report = {
            "case": name, "platform": sys.platform, "result": result, "reason": reason,
            "events": case.events, "checks": case.checks,
        }
        (case.evidence / "result.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"{result} {name}" + (f": {reason}" if reason else ""), flush=True)
    for item in case.events:
        print(f"  {item['seconds']:>10.6f} {item['event']}", flush=True)
    print(f"  evidence: {case.root.name}/evidence", flush=True)
    return result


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
    parser.add_argument("--case", choices=CASES, action="append")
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
    results = [run_case(name, inputs) for name in inputs.case or CASES]
    print("NOT-RUN commit-confirmation-interrupt: no public trigger is specified", flush=True)
    print("NOT-RUN stalled-sync: no external storage stall is implemented", flush=True)
    print("NOT-PROVED attestation: no schema is supplied", flush=True)
    print("NOT-PROVED proposal-writer-contention: no writer trace is implemented", flush=True)
    if "FAIL" in results:
        return 1
    return 2 if "INVALID" in results else 0


if __name__ == "__main__":
    sys.exit(main())
