use crate::native_launch::{git as run_contained, system_root};
use std::fs::File;
use std::io;
use std::path::Path;
use std::process::Command;

pub(super) fn protect(folder: &Path, lifecycle: &crate::lifecycle::Lifecycle) -> io::Result<()> {
    let (_, user) = harness_os::security(&crate::native_boundary::directory(folder)?)?;
    let user = sid_text(&user);
    let grant = format!("{user}:(OI)(CI)F");
    let stage = lifecycle.stage(std::time::Duration::MAX)?;
    for change in [
        ["/inheritance:r", "/grant:r", &grant].as_slice(),
        &["/setowner", &user],
    ] {
        let mut command = Command::new(system_root()?.join("System32").join("icacls.exe"));
        command
            .current_dir(folder)
            .env("SystemRoot", system_root()?)
            .arg(folder)
            .args(change)
            .args(["/T", "/Q"]);
        run_contained(&command, &stage)?;
    }
    Ok(())
}

fn sid_text(sid: &[u8]) -> String {
    let authority = sid
        .iter()
        .take(8)
        .skip(2)
        .fold(0, |sum, byte| sum << 8 | u64::from(*byte));
    let mut text = format!("*S-1-{authority}");
    for part in sid.get(8..).unwrap_or_default().as_chunks().0 {
        text.push('-');
        text.push_str(&u32::from_le_bytes(*part).to_string());
    }
    text
}

pub(super) fn ensure_private(file: &File, inheritable: bool) -> io::Result<()> {
    let (descriptor, user) = harness_os::security(file)?;
    if only_owner(&descriptor, &user, inheritable) == Some(()) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "native fixture ACL refused",
        ))
    }
}

fn only_owner(data: &[u8], user: &[u8], inheritable: bool) -> Option<()> {
    const PROTECTED_DACL_SELF_RELATIVE: u16 = 0x9004;
    if data.first() != Some(&1)
        || word(data, 2)? & PROTECTED_DACL_SELF_RELATIVE != PROTECTED_DACL_SELF_RELATIVE
    {
        return None;
    }
    let owner = offset(data, 4)?;
    let dacl = offset(data, 16)?;
    let user_end = owner.checked_add(user.len())?;
    if user.is_empty() || data.get(owner..user_end)? != user {
        return None;
    }
    let acl = data.get(dacl..)?;
    if !matches!(acl.first(), Some(2 | 4)) || word(acl, 4)? != 1 {
        return None;
    }
    let acl = acl.get(..usize::from(word(acl, 2)?))?;
    let ace = acl.get(8..)?;
    let ace = ace.get(..usize::from(word(ace, 2)?))?;
    let flags = if inheritable { 3 } else { 0 };
    if ace.first() != Some(&0) || ace.get(1) != Some(&flags) || ace.get(8..)? != user {
        return None;
    }
    Some(())
}

fn word(data: &[u8], start: usize) -> Option<u16> {
    let bytes = data.get(start..start.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn offset(data: &[u8], start: usize) -> Option<usize> {
    let bytes = data.get(start..start.checked_add(4)?)?;
    let position = usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()?;
    (position >= 20 && position.is_multiple_of(4)).then_some(position)
}

#[cfg(test)]
#[path = "native_acl_tests.rs"]
pub(crate) mod tests;
