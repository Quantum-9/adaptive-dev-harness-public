use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;

pub(super) struct NativeEpoch {
    pub(super) file: File,
}

impl NativeEpoch {
    pub(super) fn open(root: &Path, expected_id: &str) -> io::Result<Self> {
        let file = slot(false).open(root.join("native-epoch.slot"))?;
        crate::native_acl::ensure_private(&file, false)?;
        if identity(&file)? != expected_id {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.try_lock().map_err(io::Error::other)?;
        Ok(Self { file })
    }

    pub(super) fn place(folder: &Path) -> io::Result<(Self, String)> {
        let mut file = slot(true).open(folder.join("native-epoch.slot"))?;
        let id = identity(&file)?;
        file.try_lock().map_err(io::Error::other)?;
        if file.metadata()?.len() == 0 {
            file.write_all(b"F")?;
            file.seek(SeekFrom::Start(0))?;
        }
        Ok((Self { file }, id))
    }

    #[cfg(test)]
    pub(super) fn spend(&mut self) -> io::Result<bool> {
        self.spend_if(|| Ok(()))
    }

    pub(super) fn fresh(&mut self) -> io::Result<bool> {
        if self.file.metadata()?.len() != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut slot = [0];
        self.file.read_exact(&mut slot)?;
        self.file.seek(SeekFrom::Start(0))?;
        match slot {
            [b'F'] => Ok(true),
            [b'S'] => Ok(false),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    pub(super) fn spend_if(&mut self, live: impl FnOnce() -> io::Result<()>) -> io::Result<bool> {
        let fresh = self.fresh()?;
        if fresh {
            live()?;
            self.file.write_all(b"S")?;
            self.file.sync_all()?;
        }
        Ok(fresh)
    }
}

fn slot(create: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(create)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH);
    options
}

fn identity(file: &File) -> io::Result<String> {
    let (volume, id) = harness_os::inspect(file, harness_os::PathKind::SingleLinkFile)?;
    Ok(format!("{volume:016x}{:032x}", u128::from_be_bytes(id)))
}

#[cfg(test)]
#[path = "native_epoch_tests.rs"]
mod tests;
