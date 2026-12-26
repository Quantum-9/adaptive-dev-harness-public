use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) struct Worktree {
    lifecycle: crate::lifecycle::Lifecycle,
    pub(crate) path: PathBuf,
    pub(crate) revision: String,
    pub(crate) base_revision: String,
    capture: Option<Capture>,
    pub(crate) witness: Option<(PathBuf, Vec<u8>)>,
}

struct Git<'a> {
    lifecycle: &'a crate::lifecycle::Lifecycle,
    executable: &'a Path,
    home: &'a Path,
    temp: &'a Path,
    hooks: PathBuf,
}

#[derive(Clone, Copy)]
struct Place<'a> {
    tree: &'a Path,
    folder: Option<&'a Path>,
}

impl<'a, P: AsRef<Path> + ?Sized> From<&'a P> for Place<'a> {
    fn from(tree: &'a P) -> Self {
        Self {
            tree: tree.as_ref(),
            folder: None,
        }
    }
}

impl Git<'_> {
    fn run<'a>(&self, place: impl Into<Place<'a>>, arguments: &[&OsStr]) -> io::Result<Vec<u8>> {
        let place = place.into();
        let mut command = Command::new(self.executable);
        let mut hooks = OsString::from("core.hooksPath=");
        hooks.push(&self.hooks);
        command
            .current_dir(place.tree)
            .env_clear()
            .env("HOME", self.home)
            .env("USERPROFILE", self.home)
            .env("TMPDIR", self.temp)
            .env("TMP", self.temp)
            .env("TEMP", self.temp)
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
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
                "-c",
                "core.attributesFile=",
            ]);
        if let Some(folder) = place.folder {
            command.arg("--git-dir").arg(folder);
            command.arg("--work-tree").arg(place.tree);
        }
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let stage = self.lifecycle.stage(std::time::Duration::MAX)?;
        #[cfg(windows)]
        let output = crate::native_launch::git(&command, &stage)?;
        #[cfg(target_os = "linux")]
        let output = linux_git(command, &stage)?;
        stage.check()?;
        Ok(output)
    }

    fn text<'a>(&self, place: impl Into<Place<'a>>, arguments: &[&str]) -> io::Result<String> {
        let arguments = arguments.iter().map(OsStr::new).collect::<Vec<_>>();
        let bytes = self.run(place, &arguments)?;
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

    fn revision<'a>(&self, place: impl Into<Place<'a>>) -> io::Result<String> {
        let revision = self.text(place, &["rev-parse", "--verify", "HEAD^{commit}"])?;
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

    fn clean<'a>(&self, place: impl Into<Place<'a>>) -> io::Result<()> {
        let place = place.into();
        let attributes = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/attributes",
        ];
        absent(Path::new(&self.text(place, &attributes)?))?;
        let output = self.run(
            place,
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

pub(super) fn drain(reader: impl io::Read) -> io::Result<Vec<u8>> {
    use io::Read;
    let mut bytes = Vec::new();
    if reader.take(MAX_FIXTURE_BYTES + 1).read_to_end(&mut bytes)?
        > usize::try_from(MAX_FIXTURE_BYTES).map_err(io::Error::other)?
    {
        return Err(invalid("Git output exceeded its bound"));
    }
    Ok(bytes)
}

#[cfg(target_os = "linux")]
fn linux_git(mut command: Command, stage: &crate::lifecycle::Stage<'_>) -> io::Result<Vec<u8>> {
    use crate::containment::Ending;
    use crate::supervisor::Contained as _;
    let (reader, writer) = io::pipe()?;
    command.stdout(writer);
    let child = stage.run.launch(None, |deadline| {
        harness_os::LinuxProcess::spawn(&mut command, deadline)
    })?;
    drop(command);
    let bytes = drain(reader)?;
    while !child.quiet()? {
        stage.check()?;
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    if Ending::of(stage.run.quiet(child)?.reap()?)? != Ending::Exited(0) {
        return Err(invalid("private Git command refused"));
    }
    Ok(bytes)
}

pub(crate) fn prepare(
    root: &Path,
    seed: &Path,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<Worktree> {
    let root = ordinary_directory(root)?;
    let seed = expected_directory(seed, &root, "repo")?;
    let home = expected_directory(home, &root, "home")?;
    let temp = expected_directory(temp, &root, "tmp")?;
    let common = ordinary_directory(&seed.join(".git"))?;
    let hooks = ordinary_directory(&home.join("hooks"))?;
    verify_private_git_home(&home, &hooks)?;
    let git_metadata = fs::symlink_metadata(git)?;
    if !git.is_absolute() || !git_metadata.is_file() || linked(&git_metadata) {
        return Err(invalid("expected the pinned absolute Git executable"));
    }
    let executable = tool_path(git)?;
    let client = Git {
        lifecycle,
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

    let mut args = ["worktree", "add", "--detach", "--"]
        .map(OsStr::new)
        .to_vec();
    args.extend([destination.as_os_str(), OsStr::new(&revision)]);
    client.run(&seed, &args)?;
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
    let capture = match option_env!("ADH_M0_BUILD_CANDIDATE_FILE") {
        Some(witness) => Capture::seal(&client, &path, &seed, &home, witness),
        None => Capture::read(&client, &path),
    }?;
    Ok(Worktree {
        lifecycle: lifecycle.clone(),
        path,
        base_revision: revision.clone(),
        revision,
        capture: Some(capture),
        witness: None,
    })
}

fn verify_private_git_home(home: &Path, hooks: &Path) -> io::Result<()> {
    let global = home.join("m0-test.gitconfig");
    let global_metadata = fs::symlink_metadata(&global)?;
    if !global_metadata.is_file() || linked(&global_metadata) || global_metadata.len() != 0 {
        return Err(invalid("expected the empty private Git config"));
    }
    if hooks.read_dir()?.next().is_some() {
        return Err(invalid("expected an empty private Git hooks directory"));
    }
    Ok(())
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
        lifecycle: &target.lifecycle,
        executable: git,
        home,
        temp,
        hooks: home.join("hooks"),
    };
    let sealed = target.sealed(&client)?;
    for (path, expected) in &sealed.heads {
        if !same_file(path, expected)? {
            return Err(invalid("HEAD of the graded folder changed"));
        }
    }
    for (path, entry) in &sealed.graded {
        if let Entry::File(_, expected) = entry
            && !same_file(&target.path.join(path), expected)?
        {
            return Err(invalid("a graded file changed"));
        }
    }
    let own = new_private_directory(&home.join("sealed"))?;
    let verdict = sealed.compare(&client, target, &own);
    drop(fs::remove_dir_all(&own));
    verdict
}

fn same_file(path: &Path, expected: &[u8]) -> io::Result<bool> {
    let length = u64::try_from(expected.len()).map_err(io::Error::other)?;
    Ok(fs::symlink_metadata(path)?.len() == length && ordinary_bytes(path)? == expected)
}

const GREEN_WITNESS: &[u8] = b"\nconst _ADH_WORKTREE_WITNESS: bool = true;\n";
const RED_WITNESS: &[u8] = b"\nconst _ADH_WORKTREE_WITNESS:bool=true;\n";
const MAX_FIXTURE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FIXTURE_ENTRIES: usize = 16_384;

#[derive(Clone, PartialEq, Eq)]
enum Entry {
    Directory(u32),
    File(u32, Vec<u8>),
}

type Inventory = BTreeMap<PathBuf, Entry>;

#[derive(Clone, Default)]
struct Capture {
    folder: PathBuf,
    files: Inventory,
    heads: Vec<(PathBuf, Vec<u8>)>,
    graded: Inventory,
    seed: PathBuf,
    witness: &'static str,
    seed_files: Inventory,
    home_files: Inventory,
    worktree_files: Inventory,
}

impl Worktree {
    fn sealed(&self, git: &Git<'_>) -> io::Result<Cow<'_, Capture>> {
        match &self.capture {
            Some(capture) => Ok(Cow::Borrowed(capture)),
            None => Capture::read(git, &self.path).map(Cow::Owned),
        }
    }
}

impl Capture {
    fn read(git: &Git<'_>, path: &Path) -> io::Result<Self> {
        let named = |argument| {
            let folder = git.text(path, &["rev-parse", "--path-format=absolute", argument])?;
            ordinary_directory(Path::new(&folder))
        };
        let folder = named("--absolute-git-dir")?;
        let common = named("--git-common-dir")?;
        let mut heads = vec![folder.join("HEAD")];
        let link = path.join(".git");
        if fs::symlink_metadata(&link)?.is_file() {
            heads.push(link);
        }
        Ok(Self {
            files: inventory(&common)?,
            heads: heads
                .into_iter()
                .map(|head| ordinary_bytes(&head).map(|bytes| (head, bytes)))
                .collect::<io::Result<_>>()?,
            folder: folder
                .strip_prefix(&common)
                .map_err(io::Error::other)?
                .to_path_buf(),
            ..Self::default()
        })
    }

    fn compare(&self, git: &Git<'_>, target: &Worktree, own: &Path) -> io::Result<()> {
        let folder = self.write(&own.join("git"))?;
        let new_home = new_private_directory(&own.join("home"))?;
        let client = Git {
            home: &new_home,
            hooks: new_home.join("hooks"),
            ..*git
        };
        let place = Place {
            tree: &target.path,
            folder: Some(&folder),
        };
        if client.revision(place)? != target.revision {
            return Err(invalid("offline Judge reference revision changed"));
        }
        client.clean(place)?;
        if let Some((path, expected)) = &target.witness
            && !same_file(&target.path.join(path), expected)?
        {
            return Err(invalid("replayed witness bytes changed"));
        }
        Ok(())
    }

    fn write(&self, destination: &Path) -> io::Result<PathBuf> {
        for (name, entry) in &self.files {
            write_entry(&destination.join(name), entry)?;
        }
        let folder = destination.join(&self.folder);
        fs::File::options()
            .write(true)
            .open(folder.join("index"))?
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))?;
        Ok(folder)
    }

    fn seal(
        git: &Git<'_>,
        path: &Path,
        seed: &Path,
        home: &Path,
        witness: &'static str,
    ) -> io::Result<Self> {
        if !matches!(witness, "src/lib.rs" | "crates/harness/src/main.rs") {
            return Err(invalid("unsupported build-sealed witness path"));
        }
        let entry = git.run(
            path,
            &[
                OsStr::new("ls-files"),
                OsStr::new("--error-unmatch"),
                OsStr::new("--stage"),
                OsStr::new("-z"),
                OsStr::new("--"),
                OsStr::new(witness),
            ],
        )?;
        let ending = format!(" 0\t{witness}\0");
        if !entry.starts_with(b"100644 ")
            || !entry.ends_with(ending.as_bytes())
            || entry
                .strip_suffix(b"\0")
                .is_none_or(|item| item.contains(&0))
        {
            return Err(invalid("witness path is not a regular tracked file"));
        }
        let status = git.run(
            path,
            &[
                OsStr::new("status"),
                OsStr::new("--porcelain=v1"),
                OsStr::new("-z"),
                OsStr::new("--untracked-files=all"),
                OsStr::new("--ignored"),
            ],
        )?;
        if !status.is_empty() {
            return Err(invalid("fresh candidate workspace has unexpected files"));
        }
        Ok(Self {
            seed: seed.to_path_buf(),
            witness,
            seed_files: inventory(seed)?,
            home_files: inventory(home)?,
            worktree_files: inventory(path)?,
            ..Self::read(git, path)?
        })
    }

    fn take_witness(&self, source: &Path, home: &Path) -> io::Result<Vec<u8>> {
        let witness = Path::new(self.witness);
        if inventory(&self.seed)? != self.seed_files || inventory(home)? != self.home_files {
            return Err(invalid(
                "candidate changed the sealed seed or Git configuration",
            ));
        }
        let mut observed = inventory(source)?;
        let Some(Entry::File(base_mode, base)) = self.worktree_files.get(witness) else {
            return Err(invalid("sealed witness file is unavailable"));
        };
        let Some(Entry::File(mode, bytes)) = observed.remove(witness) else {
            return Err(invalid(
                "candidate witness is missing or not a regular file",
            ));
        };
        let suffix = bytes.strip_prefix(base.as_slice());
        if mode != *base_mode || (suffix != Some(GREEN_WITNESS) && suffix != Some(RED_WITNESS)) {
            return Err(invalid("candidate witness is not an exact allowed append"));
        }
        observed.insert(witness.to_path_buf(), Entry::File(*base_mode, base.clone()));
        if observed != self.worktree_files {
            return Err(invalid("candidate made an additional workspace change"));
        }
        Ok(bytes)
    }
}

fn inventory(root: &Path) -> io::Result<Inventory> {
    if ordinary_directory(root)? != root {
        return Err(invalid("inventory root is not a stable ordinary directory"));
    }
    let mut map = BTreeMap::new();
    let mut remaining = MAX_FIXTURE_BYTES;
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let path = root.join(&relative);
        let metadata = fs::symlink_metadata(&path)?;
        if map.len() + pending.len() >= MAX_FIXTURE_ENTRIES || linked(&metadata) {
            return Err(invalid(
                "fixture contains a link or exceeds its inventory limit",
            ));
        }
        let mode = entry_mode(&metadata);
        let entry = if metadata.is_dir() {
            for entry in fs::read_dir(path)? {
                pending.push(relative.join(entry?.file_name()));
                if map.len() + pending.len() >= MAX_FIXTURE_ENTRIES {
                    return Err(invalid("fixture exceeds its inventory limit"));
                }
            }
            Entry::Directory(mode)
        } else if metadata.is_file() {
            remaining = remaining
                .checked_sub(metadata.len())
                .ok_or_else(|| invalid("fixture exceeds its byte limit"))?;
            Entry::File(mode, fs::read(path)?)
        } else {
            return Err(invalid("fixture contains a nonregular entry"));
        };
        map.insert(relative, entry);
    }
    Ok(map)
}

#[cfg(unix)]
fn entry_mode(metadata: &fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    metadata.mode()
}

#[cfg(windows)]
fn entry_mode(metadata: &fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;

    metadata.file_attributes() & 1
}

#[cfg(not(any(unix, windows)))]
fn entry_mode(metadata: &fs::Metadata) -> u32 {
    u32::from(metadata.permissions().readonly())
}

pub(crate) fn replay_candidate(
    source: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
) -> io::Result<Worktree> {
    let capture = source
        .capture
        .as_ref()
        .ok_or_else(|| invalid("candidate capture was not sealed"))?;
    let bytes = capture.take_witness(&source.path, home)?;
    let base_revision = &source.base_revision;
    let client = Git {
        lifecycle: &source.lifecycle,
        executable: git,
        home,
        temp,
        hooks: home.join("hooks"),
    };
    let root = source
        .path
        .parent()
        .ok_or_else(|| invalid("missing private fixture root"))?;
    let destination = root.join("judge-replay");
    let path = independent_checkout(&client, capture, &destination, base_revision)?;
    client.clean(&path)?;
    if client.revision(&path)? != *base_revision {
        return Err(invalid("candidate replay did not start at its sealed base"));
    }
    let file = path.join(capture.witness);
    let Some(Entry::File(_, base)) = capture.worktree_files.get(Path::new(capture.witness)) else {
        return Err(invalid("missing sealed replay file"));
    };
    if ordinary_bytes(&file)? != *base {
        return Err(invalid(
            "replay checkout does not match sealed witness base",
        ));
    }
    fs::write(&file, &bytes)?;
    let revision = commit_witness(&client, &path, capture.witness, base_revision, &bytes)?;
    let sealed = Capture {
        graded: checkout_files(&path)?,
        ..Capture::read(&client, &path)?
    };
    Ok(Worktree {
        lifecycle: source.lifecycle.clone(),
        path,
        revision,
        base_revision: base_revision.clone(),
        capture: Some(sealed),
        witness: Some((PathBuf::from(capture.witness), bytes)),
    })
}

pub(crate) struct JudgeFolder {
    pub(crate) copy: Worktree,
    pub(crate) home: PathBuf,
    pub(crate) temp: PathBuf,
}

pub(crate) fn judge_folder(source: &Worktree, git: &Path) -> io::Result<JudgeFolder> {
    let root = source
        .path
        .parent()
        .ok_or_else(|| invalid("missing private fixture root"))?;
    let mut folder = root.as_os_str().to_owned();
    folder.push("-judge");
    let folder = new_private_directory(Path::new(&folder))?;
    let home = new_private_directory(&folder.join("home"))?;
    let temp = new_private_directory(&folder.join("tmp"))?;
    #[cfg(windows)]
    {
        crate::native_acl::protect(&folder, &source.lifecycle)?;
        for path in [&folder, &home, &temp] {
            let handle = crate::native_boundary::directory(path)?;
            crate::native_acl::ensure_private(&handle, true)?;
        }
    }
    let client = Git {
        lifecycle: &source.lifecycle,
        executable: git,
        home: &home,
        temp: &temp,
        hooks: home.join("hooks"),
    };
    let sealed = source.sealed(&client)?;
    let path = new_repository(&client, &source.revision, &folder.join("work"))?;
    copy_sealed_objects(&sealed.files, &path.join(".git").join("objects"))?;
    let checkout = ["checkout", "--detach", &source.revision];
    client.run(&path, &checkout.map(OsStr::new))?;
    let graded = checkout_files(&path)?;
    if checkout_files(&source.path)? != graded {
        return Err(invalid("graded folder differs from its commit"));
    }
    let capture = Capture {
        graded,
        ..Capture::read(&client, &path)?
    };
    let copy = Worktree {
        lifecycle: source.lifecycle.clone(),
        path,
        revision: source.revision.clone(),
        base_revision: source.base_revision.clone(),
        capture: Some(capture),
        witness: source.witness.clone(),
    };
    verify_frozen(&copy, git, &home, &temp)?;
    Ok(JudgeFolder { copy, home, temp })
}

fn checkout_files(root: &Path) -> io::Result<Inventory> {
    let mut files = inventory(root)?;
    files.retain(|path, _| !path.starts_with(".git"));
    Ok(files)
}

fn new_private_directory(path: &Path) -> io::Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir(path)?;
    ordinary_directory(path)
}

fn independent_checkout(
    git: &Git<'_>,
    capture: &Capture,
    destination: &Path,
    base_revision: &str,
) -> io::Result<PathBuf> {
    let path = new_repository(git, base_revision, destination)?;
    let common = ordinary_directory(&path.join(".git"))?;
    copy_sealed_objects(&capture.files, &common.join("objects"))?;
    let args = ["checkout", "--detach", base_revision];
    git.run(&path, &args.map(OsStr::new))?;
    verify_seed(git, &path, &common)?;
    Ok(path)
}

fn new_repository(git: &Git<'_>, revision: &str, destination: &Path) -> io::Result<PathBuf> {
    let format = match revision.len() {
        40 => "--object-format=sha1",
        64 => "--object-format=sha256",
        _ => return Err(invalid("unknown private Git object format")),
    };
    fs::create_dir(destination)?;
    let path = ordinary_directory(destination)?;
    let args = ["init", "--quiet", "--template=", format];
    git.run(&path, &args.map(OsStr::new))?;
    Ok(path)
}

fn copy_sealed_objects(sealed: &Inventory, objects: &Path) -> io::Result<()> {
    for (name, entry) in sealed {
        let Ok(relative) = name.strip_prefix("objects") else {
            continue;
        };
        let Some(component) = relative.iter().next().and_then(OsStr::to_str) else {
            continue;
        };
        if component != "pack"
            && !(component.len() == 2 && component.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            continue;
        }
        write_entry(&objects.join(relative), entry)?;
    }
    Ok(())
}

fn write_entry(destination: &Path, entry: &Entry) -> io::Result<()> {
    use std::io::Write as _;
    match entry {
        Entry::Directory(_) => fs::create_dir_all(destination),
        Entry::File(_, bytes) => fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?
            .write_all(bytes),
    }
}

fn commit_witness(
    git: &Git<'_>,
    path: &Path,
    witness: &str,
    base: &str,
    bytes: &[u8],
) -> io::Result<String> {
    git.run(
        path,
        &[OsStr::new("add"), OsStr::new("--"), OsStr::new(witness)],
    )?;
    let args = [
        "-c",
        "user.name=Sealed M0 Fixture",
        "-c",
        "user.email=sealed-m0@invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--quiet",
        "-m",
        "Replay sealed inert witness",
    ];
    git.run(path, &args.map(OsStr::new))?;
    let revision = git.revision(path)?;
    let parent = git.text(path, &["rev-list", "--parents", "-n", "1", &revision])?;
    let blob = format!("{revision}:{witness}");
    let blob = git.run(
        path,
        &[
            OsStr::new("cat-file"),
            OsStr::new("blob"),
            OsStr::new(&blob),
        ],
    )?;
    let changed = git.run(
        path,
        &[
            OsStr::new("diff-tree"),
            OsStr::new("--no-commit-id"),
            OsStr::new("--name-only"),
            OsStr::new("-r"),
            OsStr::new("-z"),
            OsStr::new(&revision),
        ],
    )?;
    if parent != format!("{revision} {base}")
        || changed != format!("{witness}\0").as_bytes()
        || blob != bytes
    {
        return Err(invalid(
            "candidate replay commit differs from the captured bytes",
        ));
    }
    git.clean(path)?;
    Ok(revision)
}

#[cfg(test)]
#[path = "worktree_tests.rs"]
pub(crate) mod tests;
