use super::{DESCENDANTS, Descendants, Ending, Request, Run};
use crate::reservation::Reservation;
use crate::reservation::tests::Fixture;
use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const FIRST: &str = "first";
const CHILD: &str = "child";
const BYSTANDER: &str = "bystander";
const CONTROLLER: &str = "ADH_PROCESS_CONTROLLER";
const COMPARISON: &str = "every_case_ran_or_has_a_reason";
const PAUSE: Duration = Duration::from_millis(5);
const START: Duration = Duration::from_secs(20);
const GRACE: Duration = Duration::from_secs(2);
const ALLOWANCE: Duration = Duration::from_secs(3);
const SETTLE: Duration = Duration::from_secs(1);
const CASE: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct Place {
    root: PathBuf,
    watch: PathBuf,
    stop: PathBuf,
}

impl Place {
    fn at(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            watch: root.with_file_name("watch"),
            stop: root.join("engine.stop"),
        }
    }

    fn arguments(&self, name: &str, action: &[&str]) -> Vec<OsString> {
        [&self.watch, &self.stop]
            .map(OsString::from)
            .into_iter()
            .chain([name].iter().chain(action).map(OsString::from))
            .collect()
    }

    fn start(&self, action: &[&str]) -> io::Result<Run> {
        let (reservation, fresh) = Reservation::open(&self.root)?;
        assert!(fresh, "rule: the place was never used before");
        let program = program()?;
        let arguments = self.arguments(FIRST, action);
        let request = Request {
            program: &program,
            arguments: &arguments,
            folder: &self.root,
            stop: &self.stop,
        };
        Run::start(&request, Arc::new(reservation), Instant::now() + START).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "start of {} {:?} in {} with the stop file {}: {error}",
                    request.program.display(),
                    request.arguments,
                    request.folder.display(),
                    request.stop.display()
                ),
            )
        })
    }

    fn signal(&self, name: &str) -> io::Result<()> {
        fs::write(self.watch.join(name), "")
    }

    fn reported(&self, name: &str, what: &str) -> io::Result<bool> {
        self.watch.join(format!("{name}.{what}")).try_exists()
    }

    fn report(&self, name: &str, what: &str) -> io::Result<String> {
        fs::read_to_string(self.watch.join(format!("{name}.{what}")))
    }

    fn alive(&self, name: &str) -> io::Result<bool> {
        match File::open(self.watch.join(format!("{name}.lock")))?.try_lock() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    fn living(&self) -> io::Result<Vec<&'static str>> {
        let mut living = Vec::new();
        for name in [FIRST, CHILD, BYSTANDER] {
            if self.reported(name, "pid")? && self.alive(name)? {
                living.push(name);
            }
        }
        Ok(living)
    }

    fn enter(&self, name: &str) -> io::Result<()> {
        until(START, &format!("{name} starts"), || {
            for role in [FIRST, CHILD] {
                if self.reported(role, "failed")? {
                    let reason = self.report(role, "failed")?;
                    return Err(io::Error::other(format!("fixture: {role}: {reason}")));
                }
            }
            self.reported(name, "pid")
        })?;
        assert!(self.alive(name)?, "guard: {name} is alive first");
        Ok(())
    }

    fn cast(&self, may_refuse: bool) -> io::Result<Vec<&'static str>> {
        self.enter(FIRST)?;
        until(START, "child starts or is refused", || {
            Ok(self.reported(FIRST, "failed")?
                || self.reported(FIRST, "refused")?
                || self.reported(CHILD, "pid")?)
        })?;
        if self.reported(FIRST, "refused")? {
            assert!(
                may_refuse || !contained(),
                "rule: this system lets a program start others, but it refused: {}",
                self.report(FIRST, "refused")?
            );
            return Ok(vec![FIRST]);
        }
        self.enter(CHILD)?;
        assert!(contained(), "rule: this system refuses a second program");
        Ok(vec![FIRST, CHILD])
    }

    fn gone(&self, names: &[&str], limit: Duration) -> io::Result<()> {
        let start = Instant::now();
        for name in names {
            until(
                limit.saturating_sub(start.elapsed()),
                &format!("{name} is gone"),
                || Ok(!self.alive(name)?),
            )?;
        }
        Ok(())
    }

    fn defied(&self, names: &[&str]) -> io::Result<()> {
        for name in names {
            until(
                GRACE,
                &format!("{name} saw the stop file and goes on"),
                || self.reported(name, "goes-on"),
            )?;
            assert!(self.alive(name)?, "guard: {name} ignores the polite stop");
        }
        Ok(())
    }

    fn stop(&self, run: Run, names: &[&'static str]) -> io::Result<()> {
        let (place, defiant) = (self.clone(), names.to_vec());
        let watcher = thread::spawn(move || place.defied(&defiant));
        let start = Instant::now();
        let ending = run.stop(GRACE)?;
        let taken = start.elapsed();
        self.gone(names, SETTLE)?;
        assert_eq!(ending, Ending::Stopped, "rule: we stopped a living run");
        assert!(
            taken >= GRACE,
            "rule: stop waits for the grace period first"
        );
        assert!(
            taken <= GRACE + ALLOWANCE,
            "rule: stop returns within the grace period plus 3 seconds, not {taken:?}"
        );
        match watcher.join() {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    fn endure(&self, run: &Run, names: &[&str]) -> io::Result<()> {
        fs::write(&self.stop, "")?;
        self.defied(names)?;
        let deadline = Instant::now() + GRACE + ALLOWANCE;
        while Instant::now() < deadline {
            assert_eq!(run.ended()?, None, "rule: a living run has not ended");
            thread::sleep(PAUSE);
        }
        for name in names {
            assert!(self.alive(name)?, "control: nothing else ends {name}");
        }
        Ok(())
    }

    fn finish(&self, run: &Run, beside: &[&str]) -> io::Result<Ending> {
        let mut ending = None;
        until(START, "the run reports its end", || {
            ending = run.ended()?;
            Ok(ending.is_some())
        })?;
        until(SETTLE, "no process of the ended run is alive", || {
            Ok(self.living()? == beside)
        })?;
        ending.ok_or_else(|| io::Error::other("no ending"))
    }
}

struct Stage {
    place: Place,
    _fixture: Fixture,
}

impl Stage {
    fn new(case: &str) -> io::Result<Self> {
        let fixture = Fixture::new(case)?;
        let place = Place::at(&fixture.root);
        fs::create_dir(&place.watch)?;
        #[cfg(windows)]
        {
            let slot = fixture.root.join("native-epoch.slot");
            fs::write(&slot, "F")?;
            crate::reservation::tests::private_file(&slot)?;
        }
        Ok(Self {
            place,
            _fixture: fixture,
        })
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        drop(self.place.signal("release"));
        let limit = Instant::now() + ALLOWANCE;
        while Instant::now() < limit
            && !matches!(self.place.living(), Ok(names) if names.is_empty())
        {
            thread::sleep(PAUSE);
        }
    }
}

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

fn contained() -> bool {
    match DESCENDANTS {
        Descendants::Contained => true,
        Descendants::Forbidden => false,
    }
}

fn program() -> io::Result<PathBuf> {
    let own = env::current_exe()?;
    let name = format!("process-program{}", env::consts::EXE_SUFFIX);
    own.ancestors()
        .map(|folder| folder.join("examples").join(&name))
        .find(|program| program.is_file())
        .ok_or_else(|| io::Error::other("fixture: Cargo built no process-program"))
}

fn until(
    limit: Duration,
    what: &str,
    mut probe: impl FnMut() -> io::Result<bool>,
) -> io::Result<()> {
    let start = Instant::now();
    while !probe()? {
        assert!(start.elapsed() < limit, "not within {limit:?}: {what}");
        thread::sleep(PAUSE);
    }
    Ok(())
}

fn say(text: &str) -> io::Result<()> {
    writeln!(io::stdout().lock(), "{text}")
}

fn judged(case: &str, scene: impl FnOnce(&Place) -> io::Result<()> + Send + 'static) -> TestResult {
    let stage = Stage::new(case)?;
    let place = stage.place.clone();
    let start = Instant::now();
    let worker = thread::spawn(move || scene(&place));
    while !worker.is_finished() {
        assert!(
            start.elapsed() < CASE,
            "{case} did not end within {CASE:?}, still alive: {:?}",
            stage.place.living()?
        );
        thread::sleep(PAUSE);
    }
    match worker.join() {
        Ok(result) => Ok(result?),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn expected(action: [&str; 2]) -> Result<Ending, Box<dyn std::error::Error>> {
    match action {
        ["exit" | "outlive-group", code] => Ok(Ending::Exited(code.parse()?)),
        ["signal" | "signal-group", signal] => Ok(Ending::Killed(signal.parse()?)),
        _ => Err("fixture: unknown action".into()),
    }
}

fn ends_as(case: &str, action: [&'static str; 2]) -> TestResult {
    let expected = expected(action)?;
    judged(case, move |place| {
        let run = place.start(&action)?;
        place.enter(FIRST)?;
        assert_eq!(run.ended()?, None, "rule: a living run has not ended");
        place.signal("first.go")?;
        assert_eq!(
            place.finish(&run, &[])?,
            expected,
            "rule: {action:?} is reported"
        );
        Ok(())
    })
}

#[test]
fn normal_exit() -> TestResult {
    assert_eq!(
        contained(),
        !cfg!(target_os = "macos"),
        "rule: each system declares what holds for descendants"
    );
    ends_as("normal-0", ["exit", "0"])?;
    ends_as("normal-1", ["exit", "1"])?;
    #[cfg(target_os = "linux")]
    judged("inspect", apart_from_the_init)?;
    ends_as("normal-101", ["exit", "101"])
}

#[cfg(target_os = "linux")]
fn apart_from_the_init(place: &Place) -> io::Result<()> {
    let run = place.start(&["inspect"])?;
    place.enter(FIRST)?;
    until(START, "first reports on the init", || {
        place.reported(FIRST, "init")
    })?;
    let list = place.report(FIRST, "descriptors")?;
    let (listing, others): (Vec<&str>, Vec<&str>) = list.lines().partition(|line| {
        line.split_once(' ')
            .is_some_and(|(_, target)| target.starts_with("/proc/") && target.ends_with("/fd"))
    });
    let others: Vec<&str> = others
        .iter()
        .filter_map(|line| line.split_once(' ')?.0.rsplit('/').next())
        .collect();
    assert_eq!(listing.len(), 1, "fixture: one descriptor is for the list");
    assert_eq!(
        others,
        ["0", "1", "2"],
        "rule: the program gets only its three descriptors: {list}"
    );
    let report = place.report(FIRST, "init")?;
    let (space, tries) = report.split_once('\n').unwrap_or_default();
    assert_ne!(
        Path::new(space),
        fs::read_link("/proc/self/ns/pid")?,
        "control: the program is in a PID namespace of its own"
    );
    assert_eq!(
        tries, "own true\nlisted false\nopened false\ntraced false\n",
        "rule: the program reaches nothing of the init"
    );
    place.signal("first.go")?;
    assert_eq!(place.finish(&run, &[])?, Ending::Exited(0));
    Ok(())
}

#[test]
fn stubborn_child() -> TestResult {
    judged("stubborn-control", |place| {
        let run = place.start(&["stay"])?;
        place.enter(FIRST)?;
        place.endure(&run, &[FIRST])?;
        place.signal("release")?;
        place.finish(&run, &[]).map(drop)
    })?;
    judged("stubborn", |place| {
        let run = place.start(&["stay"])?;
        place.enter(FIRST)?;
        place.stop(run, &[FIRST])
    })
}

#[test]
fn grandchild() -> TestResult {
    judged("grandchild-control", |place| {
        let run = place.start(&["parent"])?;
        let names = place.cast(false)?;
        place.endure(&run, &names)?;
        place.signal("release")?;
        place.finish(&run, &[]).map(drop)
    })?;
    judged("grandchild", |place| {
        let run = place.start(&["parent"])?;
        let names = place.cast(false)?;
        place.stop(run, &names)
    })
}

fn orphaned(place: &Place) -> io::Result<Option<Run>> {
    let run = place.start(&["orphan"])?;
    let names = place.cast(false)?;
    place.signal("first.go")?;
    if names == [FIRST] {
        assert_eq!(place.finish(&run, &[])?, Ending::Exited(0));
        return Ok(None);
    }
    place.gone(&[FIRST], START)?;
    let limit = Instant::now() + SETTLE;
    while Instant::now() < limit {
        assert_eq!(
            run.ended()?,
            None,
            "rule: a run has not ended while its orphan is alive"
        );
        thread::sleep(PAUSE);
    }
    assert!(place.alive(CHILD)?, "guard: the orphan outlives its parent");
    Ok(Some(run))
}

#[test]
fn orphan() -> TestResult {
    judged("orphan-control", |place| {
        let Some(run) = orphaned(place)? else {
            return Ok(());
        };
        place.endure(&run, &[CHILD])?;
        place.signal("release")?;
        assert_eq!(
            place.finish(&run, &[])?,
            Ending::Exited(0),
            "rule: the end of the first program is reported"
        );
        Ok(())
    })?;
    judged("orphan", |place| {
        let Some(run) = orphaned(place)? else {
            return Ok(());
        };
        place.stop(run, &[CHILD])
    })
}

fn departed(place: &Place) -> io::Result<(Run, Vec<&'static str>)> {
    let run = place.start(&["leaver"])?;
    let names = place.cast(true)?;
    if names == [FIRST] {
        let reason = place.report(FIRST, "refused")?;
        say(&format!("leaver: refused: {}", reason.trim_end()))?;
    } else {
        until(START, "child reports its session", || {
            place.reported(CHILD, "session")
        })?;
        assert_eq!(place.report(CHILD, "session")?, "left", "guard: it left");
        say("leaver: left")?;
    }
    Ok((run, names))
}

#[test]
fn leaver() -> TestResult {
    judged("leaver-control", |place| {
        let (run, names) = departed(place)?;
        place.endure(&run, &names)?;
        place.signal("release")?;
        place.finish(&run, &[]).map(drop)
    })?;
    judged("leaver", |place| {
        let (run, names) = departed(place)?;
        place.stop(run, &names)
    })
}

#[test]
fn stop_after_exit() -> TestResult {
    judged("after-exit", |place| {
        let run = place.start(&["exit", "7"])?;
        place.enter(FIRST)?;
        let mut beside = Killed(
            Command::new(program()?)
                .args(place.arguments(BYSTANDER, &["stay"]))
                .stdin(Stdio::null())
                .spawn()?,
        );
        place.enter(BYSTANDER)?;
        place.signal("first.go")?;
        assert_eq!(place.finish(&run, &[BYSTANDER])?, Ending::Exited(7));
        let start = Instant::now();
        assert_eq!(
            run.stop(GRACE)?,
            Ending::Exited(7),
            "rule: a stop after the exit reports how the program had ended"
        );
        assert!(start.elapsed() <= GRACE + ALLOWANCE);
        thread::sleep(SETTLE);
        assert!(
            place.alive(BYSTANDER)? && beside.0.try_wait()?.is_none(),
            "rule: stop ends no process outside the run"
        );
        Ok(())
    })
}

fn control() -> io::Result<bool> {
    let Some(root) = env::var_os(CONTROLLER) else {
        return Ok(false);
    };
    let place = Place::at(Path::new(&root));
    let run = place.start(&["parent"])?;
    let start = Instant::now();
    while start.elapsed() < CASE && !place.watch.join("release").try_exists()? {
        assert_eq!(run.ended()?, None, "rule: a living run has not ended");
        thread::sleep(PAUSE);
    }
    Ok(true)
}

#[test]
fn controller_crash() -> TestResult {
    if control()? {
        return Ok(());
    }
    judged("crash", |place| {
        let log = place.watch.join("controller.log");
        let output = File::create_new(&log)?;
        let own = module_path!().trim_start_matches("harness::");
        let mut controller = Killed(
            Command::new(env::current_exe()?)
                .args(["--exact", &format!("{own}::controller_crash")])
                .arg("--nocapture")
                .env(CONTROLLER, &place.root)
                .stdin(Stdio::null())
                .stdout(output.try_clone()?)
                .stderr(output)
                .spawn()?,
        );
        until(START, "the controller starts the run", || {
            if controller.0.try_wait()?.is_some() {
                let reason = fs::read_to_string(&log)?;
                return Err(io::Error::other(format!("controller: {reason}")));
            }
            place.reported(FIRST, "pid")
        })?;
        let names = place.cast(false)?;
        fs::write(&place.stop, "")?;
        place.defied(&names)?;
        thread::sleep(ALLOWANCE);
        for name in &names {
            assert!(place.alive(name)?, "control: nothing else ends {name}");
        }
        assert!(controller.0.try_wait()?.is_none(), "control: it is alive");
        let killed = Instant::now();
        controller.0.kill()?;
        controller.0.wait()?;
        place.gone(&names, ALLOWANCE.saturating_sub(killed.elapsed()))
    })
}

#[test]
fn second_reservation() -> TestResult {
    judged("second", |place| {
        let run = place.start(&["stay"])?;
        place.enter(FIRST)?;
        let before = fs::read_dir(&place.watch)?.count();
        assert!(
            Reservation::open(&place.root).is_err(),
            "rule: a held place is refused to a second reservation"
        );
        thread::sleep(SETTLE);
        assert_eq!(
            fs::read_dir(&place.watch)?.count(),
            before,
            "rule: a refused reservation starts nothing"
        );
        assert!(place.alive(FIRST)?, "rule: the first run goes on");
        assert_eq!(run.ended()?, None, "rule: the first run goes on");
        place.stop(run, &[FIRST])?;
        let mut reopened = None;
        until(ALLOWANCE, "the place is free after the run", || {
            reopened = Reservation::open(&place.root).ok();
            Ok(reopened.is_some())
        })?;
        assert!(
            matches!(reopened, Some((_, false))),
            "control: only the held reservation refused the second one"
        );
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn killed_by_signal() -> TestResult {
    ends_as("signal-9", ["signal", "9"])?;
    ends_as("signal-6", ["signal", "6"])?;
    ends_as("exit-137", ["exit", "137"])
}

#[cfg(unix)]
#[test]
fn outlived_group_signal() -> TestResult {
    ends_as("group-term-0", ["outlive-group", "0"])?;
    ends_as("group-term-1", ["outlive-group", "1"])
}

#[cfg(unix)]
#[test]
fn killed_with_its_group() -> TestResult {
    (0..20).try_for_each(|turn| ends_as(&format!("group-kill-{turn}"), ["signal-group", "9"]))
}

fn mismatches(cases: &str, missing: &str, compiled: &[&str]) -> Vec<String> {
    let known: BTreeSet<&str> = cases.lines().collect();
    let compiled: BTreeSet<&str> = compiled.iter().copied().collect();
    let mut absent = BTreeSet::new();
    let mut problems = Vec::new();
    for line in missing.lines() {
        let (name, reason) = line.split_once(": ").unwrap_or((line, ""));
        absent.insert(name);
        if reason.trim().is_empty() {
            problems.push(format!("{name}: missing without a reason"));
        }
        if compiled.contains(name) {
            problems.push(format!("{name}: a reason for a case that exists"));
        }
        if !known.contains(name) {
            problems.push(format!("{name}: unknown in the missing list"));
        }
    }
    for name in known.difference(&compiled) {
        if !absent.contains(name) {
            problems.push(format!("{name}: missing without a reason"));
        }
    }
    for name in compiled.difference(&known) {
        problems.push(format!("{name}: unknown test"));
    }
    problems
}

fn listed(prefix: &str, options: &[&str]) -> io::Result<Vec<String>> {
    let output = Command::new(env::current_exe()?)
        .args(["--list", "--format", "terse"])
        .args(options)
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("the test program lists no tests"));
    }
    let text = String::from_utf8(output.stdout).map_err(io::Error::other)?;
    Ok(text
        .lines()
        .filter_map(|line| line.strip_suffix(": test")?.strip_prefix(prefix))
        .map(str::to_owned)
        .collect())
}

#[test]
fn every_case_ran_or_has_a_reason() -> TestResult {
    for (missing, compiled, expected) in [
        ("", vec!["a", "b"], vec![]),
        ("b: no signals\n", vec!["a"], vec![]),
        ("", vec!["a"], vec!["b: missing without a reason"]),
        ("b: \n", vec!["a"], vec!["b: missing without a reason"]),
        (
            "b: old\n",
            vec!["a", "b"],
            vec!["b: a reason for a case that exists"],
        ),
        (
            "c: old\n",
            vec!["a", "b"],
            vec!["c: unknown in the missing list"],
        ),
        ("", vec!["a", "b", "c"], vec!["c: unknown test"]),
    ] {
        assert_eq!(mismatches("a\nb\n", missing, &compiled), expected);
    }

    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/contract");
    let cases = fs::read_to_string(folder.join("process.cases"))?;
    let missing = folder.join(format!("process.{}.missing", env::consts::OS));
    let missing = if missing.try_exists()? {
        fs::read_to_string(missing)?
    } else {
        String::new()
    };
    let prefix = format!("{}::", module_path!().trim_start_matches("harness::"));
    let ignored = listed(&prefix, &["--ignored"])?;
    assert_eq!(ignored, Vec::<String>::new(), "rule: no case is ignored");
    let compiled = listed(&prefix, &[])?;
    let compiled: Vec<&str> = compiled
        .iter()
        .map(String::as_str)
        .filter(|name| *name != COMPARISON)
        .collect();
    assert_eq!(
        mismatches(&cases, &missing, &compiled),
        Vec::<String>::new(),
        "rule: every case ran or has a reason"
    );
    for line in missing.lines() {
        say(&format!("not run on this system: {line}"))?;
    }
    Ok(())
}
