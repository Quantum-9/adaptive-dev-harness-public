use crate::native_acl::ensure_private;
use harness_os::PathKind::{Directory, SingleLinkFile};
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf, Prefix};

const READ_CONTROL_AND_ATTRIBUTES: u32 = 0x0002_0080;
const OPEN_DIRECTORY: u32 = 0x0200_0000;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const DRIVE_FIXED: u32 = 3;
const SHARE_READ: u32 = 1;
const SHARE_READ_WRITE: u32 = 3;

pub(super) struct NativeBoundary {
    pub(super) root: PathBuf,
    _handles: Vec<File>,
    engine_id: (u64, [u8; 16]),
    git_id: (u64, [u8; 16]),
}

impl NativeBoundary {
    pub(super) fn unpinned(folder: &Path) -> Self {
        Self {
            root: folder.to_path_buf(),
            _handles: Vec::new(),
            engine_id: Default::default(),
            git_id: Default::default(),
        }
    }

    pub(super) fn verify(engine: &Path, git: &Path) -> io::Result<Self> {
        let bin = engine.parent().ok_or_else(rejected)?;
        let root = bin.parent().ok_or_else(rejected)?;
        let base = root.parent().ok_or_else(rejected)?;
        if engine.file_name() != Some(OsStr::new("m0-fake-engine.exe"))
            || bin.file_name() != Some(OsStr::new("bin"))
            || root.file_name() != Some(OsStr::new("positive"))
        {
            return Err(rejected());
        }

        let mut handles = hold_chain(base)?;
        let base_handle = handles.last().ok_or_else(rejected)?;
        ensure_private(base_handle, true)?;
        let base_volume = harness_os::inspect(base_handle, Directory)?.0;
        for dir in [
            root,
            bin,
            &root.join("repo"),
            &root.join("home"),
            &root.join("tmp"),
        ] {
            let handle = directory(dir)?;
            ensure_private(&handle, true)?;
            if harness_os::inspect(&handle, Directory)?.0 != base_volume {
                return Err(rejected());
            }
            handles.push(handle);
        }
        if plain_path(&std::env::current_dir()?.canonicalize()?)? != root.join("repo") {
            return Err(rejected());
        }
        let (pinned_engine, engine_id) = executable(engine, true)?;
        if engine_id.0 != base_volume {
            return Err(rejected());
        }
        handles.push(pinned_engine);
        handles.extend(hold_chain(git.parent().ok_or_else(rejected)?)?);
        let (pinned_git, git_id) = executable(git, false)?;
        handles.push(pinned_git);
        Ok(Self {
            root: root.to_path_buf(),
            _handles: handles,
            engine_id,
            git_id,
        })
    }

    pub(super) fn confirm_engine(&self, engine: &Path) -> io::Result<File> {
        let (file, current) = executable(engine, true)?;
        if current != self.engine_id {
            return Err(rejected());
        }
        Ok(file)
    }

    pub(super) fn confirm_git(&self, git: &Path) -> io::Result<File> {
        let (file, current) = executable(git, false)?;
        if current != self.git_id {
            return Err(rejected());
        }
        Ok(file)
    }

    pub(super) fn confirm_worktree(&self, path: &Path) -> io::Result<File> {
        let plain = plain_path(path)?;
        if plain != self.root.join("worktree") {
            return Err(rejected());
        }
        let handle = directory(&plain)?;
        if harness_os::inspect(&handle, Directory)?.0 != self.engine_id.0 {
            return Err(rejected());
        }
        Ok(handle)
    }
}

fn hold_chain(path: &Path) -> io::Result<Vec<File>> {
    if plain_path(path)? != path {
        return Err(rejected());
    }
    let mut ancestors: Vec<_> = path.ancestors().filter(|item| item.is_absolute()).collect();
    ancestors.reverse();
    let mut handles = Vec::new();
    let root = ancestors.first().ok_or_else(rejected)?;
    let drive: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
    if harness_os::drive_type(&drive)? != DRIVE_FIXED {
        return Err(rejected());
    }
    let mut volume = None;
    for ancestor in ancestors {
        let handle = directory(ancestor)?;
        let ntfs = (*b"NTFS").map(u16::from);
        let filesystem = harness_os::filesystem_name(&handle)?;
        if !filesystem.starts_with(&ntfs) || filesystem.get(ntfs.len()) != Some(&0) {
            return Err(rejected());
        }
        let (serial, _) = harness_os::inspect(&handle, Directory)?;
        if volume.replace(serial).is_some_and(|prior| prior != serial) {
            return Err(rejected());
        }
        handles.push(handle);
    }
    Ok(handles)
}

pub(super) fn directory(path: &Path) -> io::Result<File> {
    let handle = OpenOptions::new()
        .access_mode(READ_CONTROL_AND_ATTRIBUTES)
        .share_mode(SHARE_READ_WRITE)
        .custom_flags(OPEN_DIRECTORY | OPEN_REPARSE_POINT)
        .open(path)?;
    if plain_path(&path.canonicalize()?)? != path {
        return Err(rejected());
    }
    Ok(handle)
}

fn executable(path: &Path, private: bool) -> io::Result<(File, (u64, [u8; 16]))> {
    if plain_path(path)? != path {
        return Err(rejected());
    }
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)?;
    if private {
        ensure_private(&handle, false)?;
    }
    let kind = if private {
        SingleLinkFile
    } else {
        harness_os::PathKind::File
    };
    let identity = harness_os::inspect(&handle, kind)?;
    if plain_path(&path.canonicalize()?)? != path {
        return Err(rejected());
    }
    Ok((handle, identity))
}

pub(super) fn plain_path(path: &Path) -> io::Result<PathBuf> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Err(rejected());
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return Err(rejected());
    };
    if components.next() != Some(Component::RootDir) {
        return Err(rejected());
    }
    let mut result = PathBuf::from(format!("{}:\\", char::from(drive)));
    for component in components {
        let Component::Normal(name) = component else {
            return Err(rejected());
        };
        let text = name.to_str().ok_or_else(rejected)?;
        if text.contains(':') || text.ends_with(['.', ' ']) {
            return Err(rejected());
        }
        result.push(name);
    }
    Ok(result)
}

fn rejected() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "native fixture boundary refused",
    )
}

#[cfg(test)]
#[path = "native_boundary_tests.rs"]
pub(crate) mod tests;
