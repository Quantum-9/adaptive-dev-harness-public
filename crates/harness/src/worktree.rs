use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) struct Worktree {
    pub(crate) path: PathBuf,
    pub(crate) revision: String,
}

struct Git<'a> {
    executable: &'a Path,
    home: &'a Path,
    temp: &'a Path,
    hooks: PathBuf,
}

impl Git<'_> {
    fn run(&self, directory: &Path, arguments: &[&OsStr]) -> io::Result<Vec<u8>> {
        let mut command = Command::new(self.executable);
        let mut hooks = OsString::from("core.hooksPath=");
        hooks.push(&self.hooks);
        command
            .current_dir(directory)
            .env_clear()
            .env("HOME", self.home)
            .env("USERPROFILE", self.home)
            .env("TMPDIR", self.temp)
            .env("TMP", self.temp)
            .env("TEMP", self.temp)
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.home.join("m0-test.gitconfig"))
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "")
            .arg("--no-replace-objects")
            .arg("-c")
            .arg(hooks)
            .args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.untrackedCache=false",
            ])
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let output = command.output()?;
        if !output.status.success() {
            return Err(invalid("private Git command refused"));
        }
        Ok(output.stdout)
    }

    fn text(&self, directory: &Path, arguments: &[&str]) -> io::Result<String> {
        let arguments = arguments.iter().map(OsStr::new).collect::<Vec<_>>();
        let bytes = self.run(directory, &arguments)?;
        let mut text = String::from_utf8(bytes).map_err(io::Error::other)?;
        if !text.ends_with('\n') {
            return Err(invalid("Git returned no complete line"));
        }
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
        if text.is_empty() || text.contains(['\r', '\n', '\0']) {
            return Err(invalid("Git returned an invalid line"));
        }
        Ok(text)
    }

    fn revision(&self, directory: &Path) -> io::Result<String> {
        let revision = self.text(directory, &["rev-parse", "--verify", "HEAD^{commit}"])?;
        if !matches!(revision.len(), 40 | 64) || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid("Git returned an invalid commit identity"));
        }
        Ok(revision)
    }

    fn verify_metadata(&self, directory: &Path, common: &Path) -> io::Result<()> {
        for (argument, expected) in [("--show-toplevel", directory), ("--git-common-dir", common)] {
            let observed = self.text(
                directory,
                &["rev-parse", "--path-format=absolute", argument],
            )?;
            let path = Path::new(&observed);
            if !path.is_absolute() || path.canonicalize()? != expected.canonicalize()? {
                return Err(invalid("Git path differs from the private fixture"));
            }
        }
        Ok(())
    }

    fn clean(&self, directory: &Path) -> io::Result<()> {
        let output = self.run(
            directory,
            &[
                OsStr::new("status"),
                OsStr::new("--porcelain=v1"),
                OsStr::new("-z"),
                OsStr::new("--untracked-files=all"),
            ],
        )?;
        if !output.is_empty() {
            return Err(invalid("Git fixture is not clean"));
        }
        Ok(())
    }
}

pub(crate) fn prepare(
    root: &Path,
    seed: &Path,
    git: &Path,
    home: &Path,
    temp: &Path,
) -> io::Result<Worktree> {
    let root = ordinary_directory(root)?;
    let seed = expected_directory(seed, &root, "repo")?;
    let home = expected_directory(home, &root, "home")?;
    let temp = expected_directory(temp, &root, "tmp")?;
    let common = ordinary_directory(&seed.join(".git"))?;
    let hooks = ordinary_directory(&home.join("hooks"))?;
    let global = home.join("m0-test.gitconfig");
    let global_metadata = fs::symlink_metadata(&global)?;
    if !global_metadata.is_file() || linked(&global_metadata) || global_metadata.len() != 0 {
        return Err(invalid("expected the empty private Git config"));
    }
    if hooks.read_dir()?.next().is_some() {
        return Err(invalid("expected an empty private Git hooks directory"));
    }
    let git_metadata = fs::symlink_metadata(git)?;
    if !git.is_absolute() || !git_metadata.is_file() || linked(&git_metadata) {
        return Err(invalid("expected the pinned absolute Git executable"));
    }
    let executable = tool_path(git)?;
    let client = Git {
        executable: &executable,
        home: &home,
        temp: &temp,
        hooks,
    };
    let destination = root.join("worktree");
    absent(&destination)?;
    verify_seed(&client, &seed, &common)?;
    let revision = client.revision(&seed)?;
    let head_before = ordinary_bytes(&common.join("HEAD"))?;
    let index_path = common.join("index");
    let index_before = optional_bytes(&index_path)?;
    client.clean(&seed)?;

    client.run(
        &seed,
        &[
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("--detach"),
            OsStr::new("--"),
            destination.as_os_str(),
            OsStr::new(&revision),
        ],
    )?;
    let path = ordinary_directory(&destination)?;
    client.verify_metadata(&path, &common)?;
    client.clean(&path)?;
    client.clean(&seed)?;
    if client.revision(&path)? != revision
        || client.revision(&seed)? != revision
        || ordinary_bytes(&common.join("HEAD"))? != head_before
        || optional_bytes(&index_path)? != index_before
    {
        return Err(invalid(
            "worktree preparation changed the seed or returned the wrong revision",
        ));
    }
    Ok(Worktree { path, revision })
}

fn verify_seed(client: &Git<'_>, seed: &Path, common: &Path) -> io::Result<()> {
    client.verify_metadata(seed, common)?;
    let keys = client.run(
        seed,
        &[
            OsStr::new("config"),
            OsStr::new("--local"),
            OsStr::new("--no-includes"),
            OsStr::new("--name-only"),
            OsStr::new("--null"),
            OsStr::new("--list"),
        ],
    )?;
    for key in keys.split(|byte| *byte == 0).filter(|key| !key.is_empty()) {
        if !matches!(
            key,
            b"core.repositoryformatversion"
                | b"core.filemode"
                | b"core.bare"
                | b"core.logallrefupdates"
                | b"core.symlinks"
                | b"core.ignorecase"
                | b"core.precomposeunicode"
                | b"extensions.objectformat"
        ) {
            return Err(invalid("unexpected local Git fixture configuration"));
        }
    }
    let entries = client.run(
        seed,
        &[
            OsStr::new("ls-files"),
            OsStr::new("--stage"),
            OsStr::new("-z"),
        ],
    )?;
    if entries.split(|byte| *byte == 0).any(|entry| {
        entry.starts_with(b"160000 ")
            || entry.starts_with(b"120000 ")
            || entry.ends_with(b"\t.gitmodules")
    }) {
        return Err(invalid("unexpected linked content in the private seed"));
    }
    for path in [
        common.join("objects/info/alternates"),
        common.join("objects/info/http-alternates"),
        common.join("commondir"),
    ] {
        absent(&path)?;
    }
    Ok(())
}

fn expected_directory(path: &Path, parent: &Path, name: &str) -> io::Result<PathBuf> {
    let expected = parent.join(name);
    let resolved = ordinary_directory(path)?;
    if resolved != ordinary_directory(&expected)? {
        return Err(invalid("unexpected private directory"));
    }
    Ok(resolved)
}

fn ordinary_directory(path: &Path) -> io::Result<PathBuf> {
    let metadata = fs::symlink_metadata(path)?;
    if !path.is_absolute() || !metadata.is_dir() || linked(&metadata) {
        return Err(invalid("expected an absolute ordinary directory"));
    }
    tool_path(path)
}

#[cfg(windows)]
fn tool_path(path: &Path) -> io::Result<PathBuf> {
    crate::native_boundary::plain_path(&path.canonicalize()?)
}

#[cfg(not(windows))]
fn tool_path(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

fn ordinary_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || linked(&metadata) {
        return Err(invalid("expected an ordinary Git metadata file"));
    }
    fs::read(path)
}

fn optional_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match ordinary_bytes(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn absent(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(invalid("unexpected existing Git path")),
    }
}

#[cfg(windows)]
fn linked(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn linked(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

pub(crate) fn verify_frozen(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
) -> io::Result<()> {
    let client = Git {
        executable: git,
        home,
        temp,
        hooks: home.join("hooks"),
    };
    if client.revision(&target.path)? != target.revision {
        return Err(invalid("offline Judge reference revision changed"));
    }
    client.clean(&target.path)
}
