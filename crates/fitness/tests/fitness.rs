use std::cell::RefCell;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use fitness::{FitnessError, Violation};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const FORBID: &str = "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n";
const INHERIT: &str = "[lints]\nworkspace = true\n";
const CAP: &str = "cap harness-os 500\n";

static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);

type RemoveTree = fn(&Path) -> io::Result<()>;

#[derive(Clone, Copy)]
enum DirectoryCreation {
    Exclusive,
    WithParents,
}

impl DirectoryCreation {
    fn run(self, path: &Path) -> io::Result<()> {
        match self {
            Self::Exclusive => fs::create_dir(path),
            Self::WithParents => fs::create_dir_all(path),
        }
    }
}

struct Fixture<R: Fn(&Path) -> io::Result<()> = RemoveTree> {
    dir: PathBuf,
    remove_tree: Option<R>,
    setup_error: RefCell<Option<String>>,
}

#[derive(Debug)]
struct FixtureSetupError {
    setup: io::Error,
    cleanup: io::Error,
}

impl std::fmt::Display for FixtureSetupError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}; scratch root cleanup also failed: {}",
            self.setup, self.cleanup
        )
    }
}

impl std::error::Error for FixtureSetupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.setup)
    }
}

impl Fixture {
    fn new() -> Outcome<Self> {
        let id = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fitness-fixture-{}-{id}-{nanos}",
            std::process::id()
        ));
        Self::at_with(dir, DirectoryCreation::run, |path| fs::remove_dir_all(path))
    }

    fn name(&self) -> String {
        self.dir
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned())
    }

    fn root(&self) -> PathBuf {
        self.dir.join("ws")
    }

    fn setup<E: Into<Box<dyn Error>>>(&self, step: Result<(), E>) -> Outcome {
        step.map_err(Into::into)
            .inspect_err(|error| *self.setup_error.borrow_mut() = Some(error.to_string()))
    }

    fn write_beside(&self, relative: &str, contents: &str) -> Outcome {
        let path = self.dir.join(relative);
        let parent = path.parent().map_or(Ok(()), fs::create_dir_all);
        self.setup(parent.and_then(|()| fs::write(path, contents)))
    }

    fn write(&self, relative: &str, contents: &str) -> Outcome {
        self.write_beside(&format!("ws/{relative}"), contents)
    }

    fn remove(&self, relative: &str) -> Outcome {
        self.setup(fs::remove_file(self.root().join(relative)))
    }

    fn root_manifest(&self, members: &str, root_tables: &str) -> Outcome {
        self.write(
            "Cargo.toml",
            &format!("[workspace]\nmembers = {members}\nresolver = \"2\"\n\n{root_tables}"),
        )
    }

    fn member(&self, directory: &str, name: &str, tail: &str) -> Outcome {
        self.write(&format!("{directory}/Cargo.toml"), &package(name, tail))?;
        self.write(&format!("{directory}/src/lib.rs"), "")
    }

    fn config(&self, text: &str) -> Outcome {
        self.write(".config/fitness.txt", text)
    }

    fn lock(&self) -> Outcome {
        self.setup(cargo(&self.root(), &["generate-lockfile", "--offline"]).map(drop))
    }

    fn check(&self) -> Result<Vec<Violation>, FitnessError> {
        fitness::check(&self.root())
    }
}

impl<R: Fn(&Path) -> io::Result<()>> Fixture<R> {
    fn at_with(
        dir: PathBuf,
        create: impl Fn(DirectoryCreation, &Path) -> io::Result<()>,
        remove_tree: R,
    ) -> Outcome<Self> {
        create(DirectoryCreation::Exclusive, &dir)?;
        let mut fixture = Self {
            dir,
            remove_tree: Some(remove_tree),
            setup_error: RefCell::new(None),
        };
        if let Err(setup) = create(DirectoryCreation::WithParents, &fixture.dir.join("ws")) {
            let error = match fixture.cleanup() {
                Ok(()) => setup,
                Err(cleanup) => io::Error::new(setup.kind(), FixtureSetupError { setup, cleanup }),
            };
            return Err(error.into());
        }
        Ok(fixture)
    }

    fn cleanup(&mut self) -> io::Result<()> {
        self.remove_tree
            .take()
            .map_or(Ok(()), |remove_tree| remove_tree(&self.dir))
    }
}

impl<R: Fn(&Path) -> io::Result<()>> Drop for Fixture<R> {
    fn drop(&mut self) {
        let cleanup = self.cleanup();
        let setup = self
            .setup_error
            .take()
            .map_or_default(|error| format!("{error}; "));
        if std::thread::panicking() {
            if let Err(error) = cleanup {
                use std::io::Write as _;

                let path = self.dir.display();
                if let Err(report_error) = writeln!(
                    io::stderr().lock(),
                    "{setup}failed to remove scratch root {path}: {error}"
                ) {
                    drop(writeln!(
                        io::stdout().lock(),
                        "{setup}failed to remove scratch root {path}: {error}; stderr: {report_error}"
                    ));
                }
            }
        } else {
            assert!(
                cleanup.is_ok(),
                "{setup}failed to remove scratch root {}: {cleanup:?}",
                self.dir.display()
            );
        }
    }
}

#[test]
fn fixture_does_not_adopt_an_existing_root() {
    use std::cell::Cell;
    use std::collections::BTreeSet;

    let root = PathBuf::from("modeled-fixture");
    let expected_entries = BTreeSet::from([root.clone(), root.join("original-data")]);
    let entries = RefCell::new(expected_entries.clone());
    let cleanup_requested = Cell::new(false);
    let observed = Fixture::at_with(
        root,
        |creation, path| {
            let mut entries = entries.borrow_mut();
            match creation {
                DirectoryCreation::Exclusive if entries.contains(path) => {
                    Err(io::ErrorKind::AlreadyExists.into())
                }
                DirectoryCreation::Exclusive | DirectoryCreation::WithParents => {
                    entries.insert(path.to_owned());
                    Ok(())
                }
            }
        },
        |_| {
            cleanup_requested.set(true);
            Ok(())
        },
    )
    .map(drop);
    let error_kind = observed.as_ref().err().and_then(|error| {
        std::iter::successors(Some(error.as_ref()), |&cause| cause.source())
            .find_map(|cause| cause.downcast_ref::<io::Error>().map(io::Error::kind))
    });

    assert_eq!(
        error_kind,
        Some(io::ErrorKind::AlreadyExists),
        "fitness fixture must reject a root it did not acquire: {observed:?}"
    );
    assert_eq!(entries.into_inner(), expected_entries);
    assert!(
        !cleanup_requested.get(),
        "unowned fitness fixture requested cleanup"
    );
}

#[test]
fn fixture_refuses_a_real_folder_that_already_exists() -> Outcome {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let root = std::env::temp_dir().join(format!(
        "adh-fitness-existing-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    let original = root.join("original-data");
    fs::create_dir(&root)?;
    fs::write(&original, b"original")?;
    let cleanup_requested = std::cell::Cell::new(false);
    let observed = Fixture::at_with(root.clone(), DirectoryCreation::run, |_| {
        cleanup_requested.set(true);
        Ok(())
    })
    .map(drop);
    let error_kind = observed
        .as_ref()
        .err()
        .and_then(|error| error.downcast_ref::<io::Error>())
        .map(io::Error::kind);
    let entries = fs::read_dir(&root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    let contents = fs::read(&original)?;
    let removal = fs::remove_file(&original).and_then(|()| fs::remove_dir(&root));

    assert_eq!(
        error_kind,
        Some(io::ErrorKind::AlreadyExists),
        "fitness fixture must refuse a real folder that already exists: {observed:?}"
    );
    assert!(
        !cleanup_requested.get(),
        "unowned fitness fixture requested cleanup"
    );
    assert_eq!(entries, [original]);
    assert_eq!(contents, b"original");
    removal?;
    Ok(())
}

#[test]
fn fixture_removes_its_owned_root_after_use() -> Outcome {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let parent = std::env::temp_dir().join(format!(
        "adh-fitness-contract-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    DirectoryCreation::Exclusive.run(&parent)?;
    let root = parent.join("scratch");
    let fixture = Fixture::at_with(root.clone(), DirectoryCreation::run, |path| {
        fs::remove_dir_all(path)
    })?;
    let payload_dir = fixture.dir.join("ws").join("nested").join("child");
    let payload = payload_dir.join("payload");
    let contents = DirectoryCreation::WithParents
        .run(&payload_dir)
        .and_then(|()| fs::write(&payload, b"owned"))
        .and_then(|()| fs::read(&payload));
    drop(fixture);
    let residual = fs::symlink_metadata(root)
        .map(|_| ())
        .map_err(|error| error.kind());
    let parent_cleanup = fs::remove_dir(&parent);
    assert_eq!(contents?.as_slice(), b"owned");
    assert_eq!(
        residual,
        Err(io::ErrorKind::NotFound),
        "owned fitness fixture was not removed"
    );
    parent_cleanup?;
    Ok(())
}

const SETUP_FAILURE: &str = "synthetic workspace setup failure";
const CLEANUP_FAILURE: &str = "synthetic scratch cleanup failure";

struct SetupFailure {
    diagnostics: Vec<String>,
    cleanup_requests: Vec<PathBuf>,
    entries: std::collections::BTreeSet<PathBuf>,
}

fn failed_workspace_setup(root: &Path, sibling: &Path, cleanup_fails: bool) -> SetupFailure {
    use std::collections::BTreeSet;

    let entries = RefCell::new(BTreeSet::from([sibling.to_owned()]));
    let cleanup_requests = RefCell::new(Vec::new());
    let result = Fixture::at_with(
        root.to_owned(),
        |creation, path| {
            let mut entries = entries.borrow_mut();
            if path == root {
                if matches!(creation, DirectoryCreation::Exclusive) && entries.contains(path) {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                entries.insert(path.to_owned());
                return Ok(());
            }
            if matches!(creation, DirectoryCreation::WithParents) {
                entries.insert(root.to_owned());
            }
            entries.insert(path.to_owned());
            Err(io::Error::other(SETUP_FAILURE))
        },
        |path| {
            cleanup_requests.borrow_mut().push(path.to_owned());
            if cleanup_fails {
                return Err(io::Error::other(CLEANUP_FAILURE));
            }
            entries
                .borrow_mut()
                .retain(|entry| !entry.starts_with(path));
            Ok(())
        },
    )
    .map(drop);
    let diagnostics = result.err().map_or_else(Vec::new, |error| {
        std::iter::successors(Some(error.as_ref()), |&cause| cause.source())
            .map(ToString::to_string)
            .collect()
    });
    SetupFailure {
        diagnostics,
        cleanup_requests: cleanup_requests.into_inner(),
        entries: entries.into_inner(),
    }
}

#[test]
fn fixture_cleans_up_only_its_owned_root_when_workspace_setup_fails() {
    let root = PathBuf::from("modeled-owned-fixture");
    let sibling = PathBuf::from("modeled-other-owner");
    let observed = failed_workspace_setup(&root, &sibling, false);
    assert!(
        observed
            .diagnostics
            .iter()
            .any(|text| text.contains(SETUP_FAILURE)),
        "fitness fixture lost the workspace setup error: {:?}",
        observed.diagnostics
    );
    assert_eq!(
        observed.cleanup_requests,
        [root],
        "partial workspace setup must request cleanup of only the acquired fitness root"
    );
    assert_eq!(
        observed.entries,
        std::collections::BTreeSet::from([sibling])
    );
}

#[test]
fn fixture_reports_both_workspace_setup_and_cleanup_failures() {
    let root = PathBuf::from("modeled-owned-fixture");
    let sibling = PathBuf::from("modeled-other-owner");
    let observed = failed_workspace_setup(&root, &sibling, true);
    for failure in [SETUP_FAILURE, CLEANUP_FAILURE] {
        assert!(
            observed
                .diagnostics
                .iter()
                .any(|text| text.contains(failure)),
            "fitness fixture must retain both diagnostics; missing {failure}: {:?}",
            observed.diagnostics
        );
    }
    assert_eq!(observed.cleanup_requests, [root]);
    assert!(observed.entries.contains(&sibling));
}

fn removal_report(use_fixture: impl FnOnce(&Fixture) -> Outcome) -> String {
    let remove_tree: RemoveTree = |_| Err(io::Error::other(CLEANUP_FAILURE));
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Fixture::at_with(
            PathBuf::from("modeled\0fixture"),
            |_, _| Ok(()),
            remove_tree,
        )
        .and_then(|fixture| use_fixture(&fixture))
    }))
    .err()
    .and_then(|payload| payload.downcast::<String>().ok())
    .map_or_default(|text| *text)
}

#[test]
fn fixture_reports_both_later_setup_and_removal_failures() {
    type Step = fn(&Fixture) -> Outcome;
    let steps: [(&str, Step); 3] = [
        ("write", |fixture| fixture.write("file", "")),
        ("remove", |fixture| fixture.remove("file")),
        ("lock", Fixture::lock),
    ];
    for (step, run) in steps {
        let mut setup = None;
        let report = removal_report(|fixture| {
            run(fixture).inspect_err(|error| setup = Some(error.to_string()))
        });
        let setup = setup.unwrap();
        for failure in [setup.as_str(), CLEANUP_FAILURE] {
            assert!(
                report.contains(failure),
                "fitness fixture must report both failures of {step}; missing {failure}: {report}"
            );
        }
    }
}

#[test]
fn fixture_reports_a_removal_failure_alone() {
    let report = removal_report(|_| Ok(()));
    for text in ["failed to remove scratch root", CLEANUP_FAILURE] {
        assert!(report.contains(text), "missing {text}: {report}");
    }
}

fn cargo(directory: &Path, args: &[&str]) -> Outcome<Vec<u8>> {
    let output = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(directory)
        .output()?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned().into())
    }
}

fn package(name: &str, tail: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{tail}")
}

fn workspace(members: &[(&str, &str)], root_tables: &str, config: &str) -> Outcome<Fixture> {
    let fixture = Fixture::new()?;
    let list: Vec<String> = members
        .iter()
        .map(|(name, _)| format!("\"crates/{name}\""))
        .collect();
    fixture.root_manifest(&format!("[{}]", list.join(", ")), root_tables)?;
    for (name, tail) in members {
        fixture.member(&format!("crates/{name}"), name, tail)?;
    }
    fixture.config(config)?;
    fixture.lock()?;
    Ok(fixture)
}

fn edge_workspace(harness_os_tail: &str) -> Outcome<Fixture> {
    let fixture = workspace(
        &[("harness", INHERIT), ("harness-os", harness_os_tail)],
        FORBID,
        CAP,
    )?;
    fixture.write("crates/harness-os/build.rs", "fn main() {}\n")?;
    Ok(fixture)
}

fn rust_source(non_blank: usize, prefix: &str) -> String {
    let mut lines = vec![String::from("\n")];
    for index in 0..non_blank {
        if index % 4 == 0 {
            lines.push(String::from("\n"));
        }
        if index % 7 == 0 {
            lines.push(String::from("  \t \n"));
        }
        if index % 11 == 0 {
            lines.push(String::from("   \r\n"));
        }
        lines.push(format!("pub const {prefix}_{index}: usize = {index};\n"));
    }
    lines.push(String::from("\n\t\n"));
    lines.concat()
}

fn inheritance(name: &str) -> Violation {
    Violation::Inheritance(name.to_owned())
}

fn unlisted(from: &str, to: &str) -> Violation {
    Violation::Unlisted(from.to_owned(), to.to_owned())
}

fn stale(from: &str, to: &str) -> Violation {
    Violation::Stale(from.to_owned(), to.to_owned())
}

fn size(actual: usize, cap: usize) -> Violation {
    Violation::Size { actual, cap }
}

fn real_root() -> Outcome<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or("the fitness crate is not two folders below the workspace root")?
        .to_path_buf())
}

fn read_toml(path: &Path) -> Outcome<toml::Table> {
    Ok(toml::from_str(&fs::read_to_string(path)?)?)
}

fn is_free_form_table(path: &str) -> bool {
    path == "/workspace_metadata"
        || path
            .strip_prefix("/packages/")
            .and_then(|rest| rest.strip_suffix("/metadata"))
            .is_some_and(|index| {
                !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit())
            })
}

fn lint_keys(value: &serde_json::Value, path: &str, found: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                let child_path = format!("{path}/{key}");
                if is_free_form_table(&child_path) {
                    continue;
                }
                if key.contains("lint") {
                    found.push(child_path.clone());
                }
                lint_keys(child, &child_path, found);
            }
        }
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                lint_keys(item, &format!("{path}/{index}"), found);
            }
        }
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_) => {}
    }
}

fn found_lint_keys(metadata: &serde_json::Value) -> Vec<String> {
    let mut found = Vec::new();
    lint_keys(metadata, "", &mut found);
    found
}

#[test]
fn lint_key_scan_skips_only_the_free_form_tables() {
    let skipped = serde_json::json!({
        "workspace_metadata": { "lints": 1 },
        "packages": [
            { "name": "a" },
            { "metadata": { "cargo-semver-checks": { "lints": { "x": 1 } } } }
        ]
    });
    assert_eq!(found_lint_keys(&skipped), Vec::<String>::new());

    let on_package = serde_json::json!({ "packages": [{ "lints": {} }] });
    assert_eq!(found_lint_keys(&on_package), ["/packages/0/lints"]);

    let in_node = serde_json::json!({ "resolve": { "nodes": [{ "lints": 1 }] } });
    assert_eq!(found_lint_keys(&in_node), ["/resolve/nodes/0/lints"]);

    let elsewhere = serde_json::json!({
        "metadata": { "lints": 1 },
        "resolve": { "nodes": [{ "metadata": { "lints": 1 } }] },
        "packages": [{ "targets": [{ "metadata": { "lints": 1 } }] }]
    });
    assert_eq!(
        found_lint_keys(&elsewhere),
        [
            "/metadata/lints",
            "/packages/0/targets/0/metadata/lints",
            "/resolve/nodes/0/metadata/lints"
        ]
    );
}

fn member_manifests(metadata: &serde_json::Value) -> Vec<PathBuf> {
    let members: Vec<&serde_json::Value> = metadata["workspace_members"]
        .as_array()
        .map_or_default(|ids| ids.iter().collect());
    metadata["packages"].as_array().map_or_default(|packages| {
        packages
            .iter()
            .filter(|package| members.contains(&&package["id"]))
            .filter_map(|package| package["manifest_path"].as_str())
            .map(PathBuf::from)
            .collect()
    })
}

#[test]
fn pinned_cargo_metadata_omits_lint_tables() -> Outcome {
    let root = real_root()?;
    let toolchain = read_toml(&root.join("rust-toolchain.toml"))?;
    let channel = toolchain["toolchain"]["channel"].as_str().unwrap();
    let version = String::from_utf8(cargo(&root, &["--version"])?)?;
    assert!(
        version.starts_with(&format!("cargo {channel} ")),
        "{version}"
    );

    let metadata: serde_json::Value = serde_json::from_slice(&cargo(
        &root,
        &[
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--all-features",
        ],
    )?)?;
    assert_eq!(found_lint_keys(&metadata), Vec::<String>::new());

    let root_manifest = read_toml(&root.join("Cargo.toml"))?;
    assert!(root_manifest["workspace"]["lints"].is_table());
    assert_eq!(
        root_manifest["workspace"]["lints"]["rust"]["unsafe_code"].as_str(),
        Some("forbid")
    );

    let manifests = member_manifests(&metadata);
    assert_eq!(
        manifests.len(),
        metadata["workspace_members"].as_array().unwrap().len()
    );
    assert_ne!(manifests.len(), 0);
    for manifest in manifests {
        assert!(
            read_toml(&manifest)?["lints"].is_table(),
            "{}",
            manifest.display()
        );
    }
    Ok(())
}

#[test]
fn real_workspace_has_no_violations() -> Outcome {
    assert_eq!(fitness::check(&real_root()?), Ok(vec![]));
    Ok(())
}

#[test]
fn member_without_workspace_lints_is_reported() -> Outcome {
    let fixture = workspace(
        &[
            ("harness", ""),
            ("dotted", ""),
            ("inline", ""),
            ("cli", "[dependencies]\n"),
            ("plain", INHERIT),
        ],
        FORBID,
        CAP,
    )?;
    fixture.write(
        "crates/dotted/Cargo.toml",
        &format!("lints.workspace = true\n\n{}", package("dotted", "")),
    )?;
    fixture.write(
        "crates/inline/Cargo.toml",
        &format!(
            "lints = {{ workspace = true }}\n\n{}",
            package("inline", "")
        ),
    )?;
    assert_eq!(
        fixture.check(),
        Ok(vec![inheritance("cli"), inheritance("harness")])
    );
    Ok(())
}

#[test]
fn member_with_extra_lints_key_is_rejected() -> Outcome {
    let own_table = workspace(
        &[
            ("harness", INHERIT),
            ("cli", "[lints.clippy]\nunwrap_used = \"allow\"\n"),
        ],
        FORBID,
        CAP,
    )?;
    assert_eq!(own_table.check(), Ok(vec![inheritance("cli")]));

    let fixture = workspace(&[("harness", INHERIT), ("cli", INHERIT)], FORBID, CAP)?;
    fixture.write(
        "crates/cli/Cargo.toml",
        &package(
            "cli",
            "[lints]\nworkspace = true\n\n[lints.clippy]\nunwrap_used = \"allow\"\n",
        ),
    )?;
    let result = fixture.check();
    assert!(
        result == Ok(vec![inheritance("cli")]) || matches!(result, Err(FitnessError::Input(_))),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn workspace_forbid_removed_is_reported() -> Outcome {
    let members: &[(&str, &str)] = &[("harness", INHERIT), ("cli", INHERIT)];
    let cases = [
        ("unsafe_code = \"deny\"", vec![Violation::Forbid]),
        ("missing_docs = \"allow\"", vec![Violation::Forbid]),
        (
            "unsafe_code = { level = \"deny\", priority = 0 }",
            vec![Violation::Forbid],
        ),
        ("unsafe_code = { level = \"forbid\", priority = 0 }", vec![]),
    ];
    for (entry, expected) in cases {
        let fixture = workspace(members, &format!("[workspace.lints.rust]\n{entry}\n"), CAP)?;
        assert_eq!(fixture.check(), Ok(expected), "{entry}");
    }

    let dotted = Fixture::new()?;
    dotted.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/harness\"]\nresolver = \"2\"\nlints.rust.unsafe_code = \"forbid\"\n",
    )?;
    dotted.member("crates/harness", "harness", INHERIT)?;
    dotted.config(CAP)?;
    dotted.lock()?;
    assert_eq!(dotted.check(), Ok(vec![]));
    Ok(())
}

#[test]
fn harness_os_with_its_own_lint_table_passes() -> Outcome {
    let own = workspace(
        &[
            ("harness", INHERIT),
            ("harness-os", "[lints.rust]\nunsafe_code = \"allow\"\n"),
        ],
        FORBID,
        CAP,
    )?;
    own.write("crates/harness-os/src/lib.rs", &rust_source(20, "OWN"))?;
    assert_eq!(own.check(), Ok(vec![]));

    let empty = workspace(
        &[("harness", INHERIT), ("harness-os", "[lints]\n")],
        FORBID,
        CAP,
    )?;
    assert_eq!(empty.check(), Ok(vec![]));
    Ok(())
}

#[test]
fn harness_os_over_cap_is_reported() -> Outcome {
    let fixture = workspace(
        &[("harness", INHERIT), ("harness-os", INHERIT)],
        FORBID,
        CAP,
    )?;
    fixture.write("crates/harness-os/src/lib.rs", &rust_source(501, "OVER"))?;
    assert_eq!(fixture.check(), Ok(vec![size(501, 500)]));

    fixture.config("cap harness-os 120\n")?;
    fixture.write("crates/harness-os/src/lib.rs", &rust_source(121, "SMALL"))?;
    assert_eq!(fixture.check(), Ok(vec![size(121, 120)]));
    Ok(())
}

#[test]
fn harness_os_at_cap_passes() -> Outcome {
    let fixture = workspace(
        &[("harness", INHERIT), ("harness-os", INHERIT)],
        FORBID,
        CAP,
    )?;
    fixture.write("crates/harness-os/src/lib.rs", &rust_source(200, "DIRECT"))?;
    fixture.write(
        "crates/harness-os/src/os/windows.rs",
        &rust_source(250, "WINDOWS"),
    )?;
    fixture.write(
        "crates/harness-os/src/os/unix/process.rs",
        &rust_source(50, "PROCESS"),
    )?;
    fixture.write("crates/harness-os/src/notes.txt", &rust_source(40, "NOTE"))?;
    assert_eq!(fixture.check(), Ok(vec![]));

    fixture.write(
        "crates/harness-os/src/os/unix/process.rs",
        &rust_source(51, "PROCESS"),
    )?;
    assert_eq!(fixture.check(), Ok(vec![size(501, 500)]));
    Ok(())
}

#[test]
fn harness_os_tests_do_not_consume_the_cap() -> Outcome {
    let fixture = workspace(
        &[("harness", INHERIT), ("harness-os", INHERIT)],
        FORBID,
        CAP,
    )?;
    fixture.write("crates/harness-os/src/lib.rs", &rust_source(500, "SOURCE"))?;
    fixture.write("crates/harness-os/tests/big.rs", &rust_source(501, "TEST"))?;
    assert_eq!(fixture.check(), Ok(vec![]));
    Ok(())
}

#[test]
fn unlisted_internal_edge_is_reported() -> Outcome {
    let path = "harness = { path = \"../harness\" }\n";
    let cases = [
        format!("{INHERIT}\n[dependencies]\n{path}"),
        format!("{INHERIT}\n[dev-dependencies]\n{path}"),
        format!("{INHERIT}\n[build-dependencies]\n{path}"),
        format!(
            "{INHERIT}\n[dependencies]\nharness = {{ path = \"../harness\", optional = true }}\n"
        ),
        format!("{INHERIT}\n[target.'cfg(windows)'.dependencies]\n{path}"),
        format!("{INHERIT}\n[target.'cfg(unix)'.dependencies]\n{path}"),
        format!(
            "{INHERIT}\n[dependencies]\ncore = {{ path = \"../harness\", package = \"harness\" }}\n"
        ),
    ];
    for tail in cases {
        let fixture = edge_workspace(&tail)?;
        assert_eq!(
            fixture.check(),
            Ok(vec![unlisted("harness-os", "harness")]),
            "{tail}"
        );
    }
    Ok(())
}

#[test]
fn workspace_inherited_renamed_edge_uses_package_ids() -> Outcome {
    let fixture = Fixture::new()?;
    fixture.root_manifest(
        "[\"crates/harness\", \"crates/cli\", \"crates/tool\"]",
        &format!(
            "[workspace.dependencies]\nfront = {{ path = \"crates/cli\", package = \"cli\" }}\n\n{FORBID}"
        ),
    )?;
    fixture.member(
        "crates/harness",
        "harness",
        &format!(
            "{INHERIT}\n[dependencies]\noutside = {{ version = \"0.2\", package = \"cli\" }}\n"
        ),
    )?;
    fixture.member("crates/cli", "cli", INHERIT)?;
    fixture.member(
        "crates/tool",
        "tool",
        &format!("{INHERIT}\n[dependencies]\nfront = {{ workspace = true }}\n"),
    )?;
    fixture.write(
        ".cargo/config.toml",
        "[source.crates-io]\nreplace-with = \"vendored\"\n\n[source.vendored]\ndirectory = \"../vendor\"\n",
    )?;
    fixture.write_beside(
        "vendor/cli/Cargo.toml",
        "[package]\nname = \"cli\"\nversion = \"0.2.0\"\nedition = \"2021\"\n",
    )?;
    fixture.write_beside("vendor/cli/src/lib.rs", "")?;
    fixture.write_beside("vendor/cli/.cargo-checksum.json", "{\"files\":{}}")?;
    fixture.config(CAP)?;
    fixture.lock()?;
    assert_eq!(fixture.check(), Ok(vec![unlisted("tool", "cli")]));

    fixture.config(&format!("{CAP}edge tool cli\n"))?;
    assert_eq!(fixture.check(), Ok(vec![]));

    fixture.config(&format!("{CAP}edge tool cli\nedge harness cli\n"))?;
    assert_eq!(fixture.check(), Ok(vec![stale("harness", "cli")]));
    Ok(())
}

#[test]
fn aliases_and_dependency_kinds_do_not_duplicate_edges() -> Outcome {
    for (alias, rename) in [("harness", ""), ("core", ", package = \"harness\"")] {
        let path = format!("{alias} = {{ path = \"../harness\"{rename} }}\n");
        let tail = format!(
            "{INHERIT}\n[dependencies]\n{alias} = {{ path = \"../harness\", optional = true{rename} }}\n\n[dev-dependencies]\n{path}\n[build-dependencies]\n{path}\n[target.'cfg(windows)'.dependencies]\n{path}\n[target.'cfg(unix)'.dev-dependencies]\n{path}"
        );
        let fixture = edge_workspace(&tail)?;
        assert_eq!(
            fixture.check(),
            Ok(vec![unlisted("harness-os", "harness")]),
            "{tail}"
        );

        fixture.config(&format!("{CAP}edge harness-os harness\n"))?;
        assert_eq!(fixture.check(), Ok(vec![]), "{tail}");
    }
    Ok(())
}

#[test]
fn listed_edge_passes() -> Outcome {
    let fixture = workspace(
        &[
            (
                "harness",
                &format!(
                    "{INHERIT}\n[dependencies]\nharness-os = {{ path = \"../harness-os\" }}\n"
                ),
            ),
            ("harness-os", INHERIT),
        ],
        FORBID,
        &format!("{CAP}edge harness harness-os\n"),
    )?;
    assert_eq!(fixture.check(), Ok(vec![]));
    Ok(())
}

#[test]
fn stale_edge_is_reported() -> Outcome {
    let fixture = workspace(
        &[("harness", INHERIT), ("harness-os", INHERIT)],
        FORBID,
        &format!("{CAP}edge harness harness-os\nedge harness ghost\n"),
    )?;
    assert_eq!(
        fixture.check(),
        Ok(vec![
            stale("harness", "ghost"),
            stale("harness", "harness-os")
        ])
    );

    fixture.config(&format!("edge harness-os harness\n{CAP}"))?;
    assert_eq!(fixture.check(), Ok(vec![stale("harness-os", "harness")]));
    Ok(())
}

#[test]
fn cargo_expands_glob_members() -> Outcome {
    let fixture = Fixture::new()?;
    fixture.root_manifest("[\"crates/*\"]", FORBID)?;
    fixture.member("crates/harness", "harness", INHERIT)?;
    fixture.member("crates/first", "cli", "")?;
    fixture.member(
        "crates/second",
        "harness-os",
        &format!("{INHERIT}\n[dependencies]\nharness = {{ path = \"../harness\" }}\n"),
    )?;
    fixture.config(CAP)?;
    fixture.lock()?;
    assert_eq!(
        fixture.check(),
        Ok(vec![inheritance("cli"), unlisted("harness-os", "harness")])
    );
    Ok(())
}

#[test]
fn root_package_is_unsupported() -> Outcome {
    let fixture = Fixture::new()?;
    fixture.write(
        "Cargo.toml",
        &format!(
            "[workspace]\nmembers = [\"crates/cli\"]\nresolver = \"2\"\n\n{FORBID}\n{}",
            package("rooted", INHERIT)
        ),
    )?;
    fixture.write("src/lib.rs", "")?;
    fixture.member("crates/cli", "cli", INHERIT)?;
    fixture.config(CAP)?;
    fixture.lock()?;
    let result = fixture.check();
    let name = fixture.name();
    assert!(
        matches!(&result, Err(FitnessError::Unsupported(message)) if message.contains(&name)),
        "{result:?}"
    );

    let outside = Fixture::new()?;
    outside.root_manifest("[\"crates/cli\", \"../outside\"]", FORBID)?;
    outside.member("crates/cli", "cli", INHERIT)?;
    outside.write_beside(
        "outside/Cargo.toml",
        &format!(
            "[package]\nname = \"outside\"\nversion = \"0.1.0\"\nedition = \"2021\"\nworkspace = \"../ws\"\n\n{INHERIT}"
        ),
    )?;
    outside.write_beside("outside/src/lib.rs", "")?;
    outside.config(CAP)?;
    outside.lock()?;
    let result = outside.check();
    let name = outside.name();
    assert!(
        matches!(&result, Err(FitnessError::Unsupported(message)) if message.contains(&name) && message.contains("outside")),
        "{result:?}"
    );
    Ok(())
}

fn slashed(text: &str) -> String {
    let mut normalized = text.replace('\\', "/");
    while normalized.contains("//") {
        normalized = normalized.replace("//", "/");
    }
    normalized
}

fn assert_excluded_with_null_source(fixture: &Fixture, name: &str) -> Outcome {
    let metadata: serde_json::Value = serde_json::from_slice(&cargo(
        &fixture.root(),
        &[
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--all-features",
        ],
    )?)?;
    let packages = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or("metadata has no packages")?;
    let package = packages
        .iter()
        .find(|package| package["name"] == name)
        .ok_or("the excluded package is missing from the metadata")?;
    assert_eq!(
        package.get("source"),
        Some(&serde_json::Value::Null),
        "{name}"
    );
    let members = metadata
        .get("workspace_members")
        .and_then(serde_json::Value::as_array)
        .ok_or("metadata has no workspace_members")?;
    let id = package.get("id").ok_or("the package has no id")?;
    assert!(!members.contains(id), "{name} is a workspace member");
    Ok(())
}

fn assert_rejects_path_package(fixture: &Fixture, candidates: &[(&str, &str)]) {
    let result = fixture.check();
    let folder = fixture.name();
    let names_one_of_them = |message: &str| {
        let normalized = slashed(message);
        candidates.iter().any(|(name, directory)| {
            message.contains(name)
                && normalized.contains(&format!("{folder}/ws/{directory}/Cargo.toml"))
        })
    };
    assert!(
        matches!(&result, Err(FitnessError::Unsupported(message)) if names_one_of_them(message)),
        "{result:?}"
    );
}

fn excluded_workspace(excluded: &[&str]) -> Outcome<Fixture> {
    let fixture = Fixture::new()?;
    let listed: Vec<String> = excluded
        .iter()
        .map(|directory| format!("\"{directory}\""))
        .collect();
    fixture.root_manifest(
        "[\"crates/app\"]",
        &format!("exclude = [{}]\n\n{FORBID}", listed.join(", ")),
    )?;
    fixture.member("crates/app", "app", INHERIT)?;
    fixture.config(CAP)?;
    Ok(fixture)
}

#[test]
fn excluded_path_dependency_is_unsupported() -> Outcome {
    let direct = excluded_workspace(&["crates/far-direct"])?;
    direct.member("crates/far-direct", "shadow-direct", "")?;
    direct.lock()?;
    assert_eq!(direct.check(), Ok(vec![]));
    direct.member(
        "crates/app",
        "app",
        &format!("{INHERIT}\n[dependencies]\nshadow-direct = {{ path = \"../far-direct\" }}\n"),
    )?;
    direct.lock()?;
    assert_excluded_with_null_source(&direct, "shadow-direct")?;
    assert_rejects_path_package(&direct, &[("shadow-direct", "crates/far-direct")]);

    let chained = excluded_workspace(&["crates/far-first", "crates/far-second"])?;
    chained.member(
        "crates/far-first",
        "shadow-first",
        "[dependencies]\nshadow-second = { path = \"../far-second\" }\n",
    )?;
    chained.member("crates/far-second", "shadow-second", "")?;
    chained.lock()?;
    assert_eq!(chained.check(), Ok(vec![]));
    chained.member(
        "crates/app",
        "app",
        &format!("{INHERIT}\n[dependencies]\nshadow-first = {{ path = \"../far-first\" }}\n"),
    )?;
    chained.lock()?;
    assert_excluded_with_null_source(&chained, "shadow-first")?;
    assert_excluded_with_null_source(&chained, "shadow-second")?;
    assert_rejects_path_package(
        &chained,
        &[
            ("shadow-first", "crates/far-first"),
            ("shadow-second", "crates/far-second"),
        ],
    );
    Ok(())
}

#[test]
fn cargo_failure_or_missing_graph_is_an_error() -> Outcome {
    let fixture = workspace(&[("harness", INHERIT), ("cli", INHERIT)], FORBID, CAP)?;
    assert_eq!(fixture.check(), Ok(vec![]));

    let missing = fitness::check(&fixture.dir.join("missing"));
    assert!(
        matches!(missing, Err(FitnessError::Input(_))),
        "{missing:?}"
    );

    let empty = Fixture::new()?;
    empty.config(CAP)?;
    let result = empty.check();
    assert!(matches!(result, Err(FitnessError::Input(_))), "{result:?}");

    let member_dir = fitness::check(&fixture.root().join("crates/cli"));
    assert!(member_dir.is_err(), "{member_dir:?}");

    fixture.write(
        "crates/cli/Cargo.toml",
        &package(
            "cli",
            &format!("{INHERIT}\n[dependencies]\nharness = {{ path = \"../harness\" }}\n"),
        ),
    )?;
    let result = fixture.check();
    assert!(matches!(result, Err(FitnessError::Input(_))), "{result:?}");

    fixture.write("crates/cli/Cargo.toml", &package("cli", INHERIT))?;
    fixture.remove("Cargo.lock")?;
    let result = fixture.check();
    assert!(matches!(result, Err(FitnessError::Input(_))), "{result:?}");

    fixture.lock()?;
    assert_eq!(fixture.check(), Ok(vec![]));
    fixture.write("crates/cli/Cargo.toml", "[package\nname = \"cli\"\n")?;
    let result = fixture.check();
    assert!(matches!(result, Err(FitnessError::Input(_))), "{result:?}");
    Ok(())
}

#[test]
fn malformed_fitness_config_is_an_error() -> Outcome {
    let fixture = workspace(
        &[("harness", INHERIT), ("harness-os", INHERIT)],
        FORBID,
        CAP,
    )?;
    assert_eq!(fixture.check(), Ok(vec![]));

    let cases = [
        ("cap harness-os 500\nedge harness\n", 2),
        ("cap harness-os 500\nedge harness harness-os extra\n", 2),
        ("cap harness-os\n", 1),
        ("cap harness-os 500\nallow harness harness-os\n", 2),
        ("edge a b\ncap harness-os 500\nedge a b\n", 3),
        ("cap harness-os 500\ncap harness-os 500\n", 2),
        ("cap harness-os 500\ncap harness-os 400\n", 2),
        ("cap harness-os 0\n", 1),
        ("cap harness-os five\n", 1),
        ("cap harness-os -1\n", 1),
        ("cap harness 500\n", 1),
        ("cap harness-os 500\n\nedge a b\n", 2),
        ("cap  harness-os 500\n", 1),
        ("cap harness-os 500\nedge  harness-os\n", 2),
        ("cap harness-os 500\nedge harness-os \n", 2),
        ("cap harness-os 500\nedge a b\t\n", 2),
        ("cap harness-os 500\nedge a\tx b\n", 2),
        ("cap harness-os 500\nedge a  b\n", 2),
        ("cap harness-os 500\nedge  a b\n", 2),
        ("cap harness-os \n", 1),
        ("cap harness-os\t500\n", 1),
        ("", 0),
        ("edge harness harness-os\n", 0),
    ];
    for (text, line) in cases {
        fixture.config(text)?;
        assert_eq!(fixture.check(), Err(FitnessError::Config(line)), "{text:?}");
    }

    fixture.remove(".config/fitness.txt")?;
    let result = fixture.check();
    assert!(
        matches!(
            result,
            Err(FitnessError::Input(_) | FitnessError::Config(0))
        ),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn all_violations_are_reported_together() -> Outcome {
    let fixture = workspace(
        &[
            ("tool", ""),
            (
                "harness-os",
                &format!("{INHERIT}\n[dependencies]\nharness = {{ path = \"../harness\" }}\n"),
            ),
            ("harness", INHERIT),
            ("cli", "[lints.rust]\nunsafe_code = \"allow\"\n"),
        ],
        "[workspace.lints.rust]\nunsafe_code = \"deny\"\n",
        &format!("edge cli harness\n{CAP}"),
    )?;
    fixture.write("crates/harness-os/src/lib.rs", &rust_source(501, "ALL"))?;
    assert_eq!(
        fixture.check(),
        Ok(vec![
            inheritance("cli"),
            inheritance("tool"),
            Violation::Forbid,
            size(501, 500),
            unlisted("harness-os", "harness"),
            stale("cli", "harness"),
        ])
    );
    Ok(())
}
