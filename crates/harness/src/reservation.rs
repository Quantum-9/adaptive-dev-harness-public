use crate::lifecycle::Lifecycle;
use crate::storage::{HoldReason, Store};
#[cfg(target_os = "linux")]
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::{ffi::OsStr, fs};

pub(super) struct Reservation {
    pub(super) epoch: String,
    pub(super) db: PathBuf,
    #[cfg(windows)]
    pub(super) slot: crate::native_epoch::NativeEpoch,
    #[cfg(windows)]
    pub(super) boundary: crate::native_boundary::NativeBoundary,
    #[cfg(target_os = "linux")]
    _locks: [File; 2],
}

impl Reservation {
    #[cfg(windows)]
    pub(super) fn acquire(engine: &Path, git: &Path, run: &Lifecycle) -> io::Result<(Self, bool)> {
        let boundary = crate::native_boundary::NativeBoundary::verify(engine, git)?;
        let id = option_env!("ADH_M0_BUILD_NATIVE_EPOCH").ok_or(io::ErrorKind::InvalidInput)?;
        let mut pinned = crate::native_epoch::NativeEpoch::open(&boundary.root, id)?;
        if pinned.fresh()? {
            run.remaining()?;
        }
        drop(pinned);
        let (mut reservation, fresh) = Self::open(&boundary.root)?;
        if reservation.epoch != id {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        reservation.boundary = boundary;
        Ok((reservation, fresh))
    }

    #[cfg(windows)]
    pub(crate) fn open(folder: &Path) -> io::Result<(Self, bool)> {
        let (mut slot, epoch) = crate::native_epoch::NativeEpoch::place(folder)?;
        let fresh = slot.spend_if(|| Ok(()))?;
        let reservation = Self {
            epoch,
            db: folder.join("attempts.sqlite3"),
            slot,
            boundary: crate::native_boundary::NativeBoundary::unpinned(folder),
        };
        Ok((reservation, fresh))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn acquire(engine: &Path, _git: &Path, run: &Lifecycle) -> io::Result<(Self, bool)> {
        let root = validate_boundary(engine)?;
        if !root.join("attempt.reserved").try_exists()? {
            run.remaining()?;
        }
        let reservation = Self::open(root)?;
        if validate_boundary(engine)? != root {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(reservation)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn open(root: &Path) -> io::Result<(Self, bool)> {
        use std::io::{Read, Write};
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let directory = File::open(root)?;
        directory.try_lock().map_err(io::Error::other)?;
        let info = directory.metadata()?;
        let path = root.join("attempt.reserved");
        let fresh = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut marker) => {
                marker.write_all(b"offline-m0\n")?;
                marker.sync_all()?;
                directory.sync_all()?;
                true
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e),
        };
        let mut marker = verified_file(&path)?;
        marker.try_lock().map_err(io::Error::other)?;
        let metadata = marker.metadata()?;
        let mut bytes = [0; 11];
        marker.read_exact(&mut bytes)?;
        let now = fs::symlink_metadata(root)?;
        if metadata.len() != 11
            || &bytes != b"offline-m0\n"
            || now.dev() != info.dev()
            || now.ino() != info.ino()
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if fresh {
            harness_os::LinuxProcess::prepare_supervision(&marker)?;
        }
        let epoch = format!("{:x}:{:x}:{:x}", info.dev(), info.ino(), metadata.ino());
        Ok((
            Self {
                epoch,
                db: root.join("attempts.sqlite3"),
                _locks: [directory, marker],
            },
            fresh,
        ))
    }

    fn database_files(&self) -> impl Iterator<Item = PathBuf> {
        ["", "-wal", "-shm", "-journal"].into_iter().map(|suffix| {
            let mut file = self.db.as_os_str().to_owned();
            file.push(suffix);
            PathBuf::from(file)
        })
    }

    pub(super) fn open_fresh_store(&self) -> io::Result<Store> {
        for file in self.database_files() {
            match file.symlink_metadata() {
                Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Store::open(&self.db).map_err(io::Error::other)
    }

    pub(super) fn recover(&self, reason: HoldReason) -> io::Result<()> {
        for file in self.database_files() {
            match verify_database_file(&file) {
                Ok(()) => (),
                Err(e) if file != self.db && e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        let mut store = Store::open_existing(&self.db, &self.epoch).map_err(io::Error::other)?;
        store
            .record_hold(crate::controller::ATTEMPT, reason)
            .map(drop)
            .map_err(io::Error::other)
    }
}

#[cfg(windows)]
fn verify_database_file(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(7)
        .custom_flags(0x0020_0000)
        .open(path)?;
    harness_os::inspect(&file, harness_os::PathKind::SingleLinkFile)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn verify_database_file(path: &Path) -> io::Result<()> {
    verified_metadata(path).map(drop)
}

#[cfg(target_os = "linux")]
fn verified_metadata(path: &Path) -> io::Result<fs::Metadata> {
    use std::os::unix::fs::MetadataExt;
    let before = fs::symlink_metadata(path)?;
    let parent = fs::symlink_metadata(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    if !before.is_file()
        || before.nlink() != 1
        || before.uid() != parent.uid()
        || before.dev() != parent.dev()
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(before)
}

#[cfg(target_os = "linux")]
fn verified_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::MetadataExt;
    let before = verified_metadata(path)?;
    let file = File::open(path)?;
    let after = file.metadata()?;
    if before.ino() != after.ino() || before.dev() != after.dev() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

#[cfg(unix)]
fn validate_boundary(engine: &Path) -> io::Result<&Path> {
    use std::os::unix::fs::MetadataExt;
    let bin = engine
        .parent()
        .ok_or_else(|| io::Error::other("missing Engine directory"))?;
    let root = bin
        .parent()
        .ok_or_else(|| io::Error::other("missing fixture root"))?;
    if !engine.is_absolute()
        || engine.canonicalize()? != engine
        || engine.file_name() != Some(OsStr::new("m0-fake-engine"))
        || bin.file_name() != Some(OsStr::new("bin"))
        || root.file_name() != Some(OsStr::new("positive"))
        || std::env::current_dir()?.canonicalize()? != root.join("repo")
    {
        return Err(io::Error::other("not the pinned private fixture"));
    }
    let owner = fs::symlink_metadata(root)?.uid();
    if owner != fs::metadata("/proc/self")?.uid() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    for dir in [
        root,
        bin,
        &root.join("home"),
        &root.join("tmp"),
        &root.join("repo"),
    ] {
        let metadata = fs::symlink_metadata(dir)?;
        if !metadata.is_dir()
            || metadata.mode() & 0o777 != 0o700
            || metadata.uid() != owner
            || dir.canonicalize()? != dir
        {
            return Err(io::Error::other(
                "fixture directories must be private, owned and stable",
            ));
        }
    }
    let executable = fs::symlink_metadata(engine)?;
    if !executable.is_file()
        || executable.uid() != owner
        || executable.nlink() != 1
        || executable.mode() & 0o777 != 0o700
    {
        return Err(io::Error::other(
            "fixture executable is not private and regular",
        ));
    }
    Ok(root)
}

#[cfg(test)]
#[path = "reservation_tests.rs"]
pub(crate) mod tests;
