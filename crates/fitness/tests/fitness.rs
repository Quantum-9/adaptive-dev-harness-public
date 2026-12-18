use std::error::Error;
use std::fs;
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

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new() -> Outcome<Self> {
        let id = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fitness-fixture-{}-{id}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(dir.join("ws"))?;
        Ok(Self { dir })
    }

    fn name(&self) -> String {
        self.dir
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned())
    }

    fn root(&self) -> PathBuf {
        self.dir.join("ws")
    }

    fn write_beside(&self, relative: &str, contents: &str) -> Outcome {
        let path = self.dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, contents)?;
        Ok(())
    }

    fn write(&self, relative: &str, contents: &str) -> Outcome {
        self.write_beside(&format!("ws/{relative}"), contents)
    }

    fn remove(&self, relative: &str) -> Outcome {
        fs::remove_file(self.root().join(relative))?;
        Ok(())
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
        cargo(&self.root(), &["generate-lockfile", "--offline"])?;
        Ok(())
    }

    fn check(&self) -> Result<Vec<Violation>, FitnessError> {
        fitness::check(&self.root())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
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
