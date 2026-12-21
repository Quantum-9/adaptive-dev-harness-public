use super::{check, size_u32};
use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::mem::size_of_val;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{NonNull, null_mut};
use std::slice;
use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetLengthSid, GetSecurityDescriptorControl,
    GetSecurityDescriptorLength, GetTokenInformation, OWNER_SECURITY_INFORMATION, SE_SELF_RELATIVE,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_ID_INFO,
    FILE_STANDARD_INFO, FILE_TYPE_DISK, FileAttributeTagInfo, FileIdInfo, FileStandardInfo,
    GetDriveTypeW, GetFileInformationByHandleEx, GetFileType, GetVolumeInformationByHandleW,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum PathKind {
    Directory,
    File,
    SingleLinkFile,
}

pub fn inspect(file: &File, kind: PathKind) -> io::Result<(u64, [u8; 16])> {
    let handle = file.as_raw_handle();
    // SAFETY: the borrowed file handle is live.
    let file_type = unsafe { GetFileType(handle) };
    let tag: FILE_ATTRIBUTE_TAG_INFO = query(handle, FileAttributeTagInfo)?;
    let state: FILE_STANDARD_INFO = query(handle, FileStandardInfo)?;
    let directory = tag.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    if file_type != FILE_TYPE_DISK
        || tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || directory != (kind == PathKind::Directory)
        || state.Directory != directory
        || state.DeletePending
        || state.NumberOfLinks == 0
        || (kind == PathKind::SingleLinkFile && state.NumberOfLinks != 1)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "not an ordinary node",
        ));
    }
    let id: FILE_ID_INFO = query(handle, FileIdInfo)?;
    Ok((id.VolumeSerialNumber, id.FileId.Identifier))
}

pub fn drive_type(root: &[u16]) -> io::Result<u32> {
    if !matches!(root, [65..=90 | 97..=122, 58, 92, 0]) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // SAFETY: the four-unit drive-root buffer ends in one NUL.
    Ok(unsafe { GetDriveTypeW(root.as_ptr()) })
}

pub fn filesystem_name(file: &File) -> io::Result<[u16; 16]> {
    let mut filesystem = [0_u16; 16];
    // SAFETY: the file handle and the write buffer for sixteen UTF-16 units are live.
    check(unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            filesystem.as_mut_ptr(),
            16,
        )
    })?;
    Ok(filesystem)
}

fn query<T: Default>(handle: HANDLE, class: i32) -> io::Result<T> {
    let mut value = T::default();
    // SAFETY: each private call pairs the field class with its matching writable structure.
    check(unsafe {
        GetFileInformationByHandleEx(handle, class, (&raw mut value).cast(), size_u32::<T>()?)
    })?;
    Ok(value)
}

struct Descriptor(NonNull<c_void>);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: GetSecurityInfo allocated this descriptor with LocalAlloc.
        let _freed = unsafe { LocalFree(self.0.as_ptr()) };
    }
}

pub fn security(file: &File) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let mut raw = null_mut();
    // SAFETY: the handle and descriptor output are live; unused optional outputs are null.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut raw,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(
            i32::try_from(status).map_err(io::Error::other)?,
        ));
    }
    let descriptor = Descriptor(NonNull::new(raw).ok_or(io::ErrorKind::InvalidData)?);
    let (mut control, mut revision) = (0, 0);
    // SAFETY: this allocated descriptor and both writable outputs are live.
    check(unsafe {
        GetSecurityDescriptorControl(descriptor.0.as_ptr(), &raw mut control, &raw mut revision)
    })?;
    if control & SE_SELF_RELATIVE == 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // SAFETY: this valid OS descriptor remains owned and live.
    let size = usize::try_from(unsafe { GetSecurityDescriptorLength(descriptor.0.as_ptr()) })
        .map_err(io::Error::other)?;
    if !(20..=65_800).contains(&size) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // SAFETY: a self-relative descriptor occupies a single allocation of the reported size.
    let bytes = unsafe { slice::from_raw_parts(descriptor.0.as_ptr().cast::<u8>(), size) };
    Ok((bytes.to_vec(), current_user_sid()?))
}

fn current_user_sid() -> io::Result<Vec<u8>> {
    // SAFETY: GetCurrentProcess returns the current process pseudo-handle without ownership.
    let process = unsafe { GetCurrentProcess() };
    let mut raw = null_mut();
    // SAFETY: the process pseudo-handle is valid and raw is a writable handle output.
    check(unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw) })?;
    // SAFETY: successful OpenProcessToken transfers a valid token handle.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut words = [0_usize; 32];
    let capacity = u32::try_from(size_of_val(&words)).map_err(io::Error::other)?;
    let mut actual = 0;
    // SAFETY: the live token and aligned writable token buffer have the documented extent.
    check(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            words.as_mut_ptr().cast(),
            capacity,
            &raw mut actual,
        )
    })?;
    if actual < size_u32::<TOKEN_USER>()? || actual > capacity {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // SAFETY: the successful call initialized the TOKEN_USER prefix in suitably aligned storage.
    let user = unsafe { &*words.as_ptr().cast::<TOKEN_USER>() };
    let sid = NonNull::new(user.User.Sid).ok_or(io::ErrorKind::InvalidData)?;
    // SAFETY: the OS-issued SID is live within the initialized token-user storage.
    let size = usize::try_from(unsafe { GetLengthSid(sid.as_ptr()) }).map_err(io::Error::other)?;
    // SAFETY: GetLengthSid reports the initialized extent of the live OS-issued SID.
    Ok(unsafe { slice::from_raw_parts(sid.as_ptr().cast::<u8>(), size) }.to_vec())
}
