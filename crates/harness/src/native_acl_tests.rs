use super::{ensure_private, only_owner};
use crate::reservation::tests::{Fixture, owner_only};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const READ_CONTROL_AND_ATTRIBUTES: u32 = 0x0002_0080;
const OPEN_DIRECTORY: u32 = 0x0200_0000;
const EVERYONE: &str = "*S-1-1-0";
const ACCESS_DENIED_ACE: u8 = 1;
const FIRST_ACE: usize = 8;

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(READ_CONTROL_AND_ATTRIBUTES)
        .custom_flags(OPEN_DIRECTORY)
        .open(path)
}

fn private(path: &Path, inheritable: bool) -> io::Result<bool> {
    Ok(ensure_private(&open(path)?, inheritable).is_ok())
}

pub(crate) fn change_access(path: &Path, arguments: &[&str]) -> io::Result<()> {
    let output = Command::new("icacls.exe")
        .arg(path)
        .args(arguments)
        .output()?;
    if !output.status.success() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn descriptor(case: &str) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let fixture = Fixture::new(case)?;
    harness_os::security(&open(&fixture.engine)?)
}

fn position(descriptor: &[u8], field: usize) -> usize {
    let bytes = descriptor[field..field + 4].try_into().expect("offset");
    usize::try_from(u32::from_le_bytes(bytes)).expect("position")
}

fn owner(descriptor: &[u8]) -> usize {
    position(descriptor, 4)
}

fn dacl(descriptor: &[u8]) -> usize {
    position(descriptor, 16)
}

fn with(descriptor: &[u8], index: usize, change: impl FnOnce(u8) -> u8) -> Vec<u8> {
    let mut changed = descriptor.to_vec();
    changed[index] = change(changed[index]);
    changed
}

#[test]
fn a_place_is_private_when_its_owner_alone_may_open_it() -> TestResult {
    let fixture = Fixture::new("acl-owner")?;
    let engine = &fixture.engine;
    assert!(private(engine, false)?);

    change_access(engine, &["/grant", &format!("{EVERYONE}:R")])?;
    assert!(!private(engine, false)?, "rule: nobody else has access");
    change_access(engine, &["/remove", EVERYONE])?;
    assert!(private(engine, false)?);
    Ok(())
}

#[test]
fn a_place_that_can_inherit_access_is_refused() -> TestResult {
    let fixture = Fixture::new("acl-protected")?;
    let folder = fixture.base.join("folder");
    fs::create_dir(&folder)?;
    let file = folder.join("file");
    fs::write(&file, "")?;
    owner_only(&file, "F")?;
    owner_only(&folder, "F")?;
    assert!(private(&file, false)?);
    change_access(&file, &["/inheritance:e"])?;
    assert!(
        !private(&file, false)?,
        "rule: the ACL is protected from its parent"
    );
    Ok(())
}

#[test]
fn directories_pass_their_access_on_and_files_do_not() -> TestResult {
    let fixture = Fixture::new("acl-inherit")?;
    let folder = &fixture.root;
    assert!(private(folder, true)?);
    assert!(!private(folder, false)?);
    assert!(private(&fixture.engine, false)?);
    assert!(!private(&fixture.engine, true)?);
    for partial in ["F", "(OI)F", "(CI)F", "(OI)(CI)(NP)F"] {
        owner_only(folder, partial)?;
        assert!(
            !private(folder, true)?,
            "rule: {partial} is not the inheritable owner entry"
        );
    }
    Ok(())
}

#[test]
fn an_owner_or_entry_for_another_account_is_refused() -> TestResult {
    let (whole, user) = descriptor("acl-foreign")?;
    assert_eq!(only_owner(&whole, &user, false), Some(()));
    let last = user.len() - 1;
    let foreign_owner = with(&whole, owner(&whole) + last, |byte| !byte);
    assert_eq!(only_owner(&foreign_owner, &user, false), None);
    let entry = dacl(&whole) + FIRST_ACE;
    let foreign_entry = with(&whole, entry + 8 + last, |byte| !byte);
    assert_eq!(only_owner(&foreign_entry, &user, false), None);
    assert_eq!(only_owner(&whole, &[], false), None);
    Ok(())
}

#[test]
fn only_a_present_list_with_one_allow_entry_is_private() -> TestResult {
    let (whole, user) = descriptor("acl-entry")?;
    let list = dacl(&whole);
    let denied = with(&whole, list + FIRST_ACE, |_| ACCESS_DENIED_ACE);
    assert_eq!(only_owner(&denied, &user, false), None);
    for count in [0, 2] {
        let changed = with(&whole, list + 4, |_| count);
        assert_eq!(only_owner(&changed, &user, false), None, "{count} entries");
    }
    let mut unrestricted = whole;
    unrestricted[16..20].fill(0);
    assert_eq!(
        only_owner(&unrestricted, &user, false),
        None,
        "rule: a missing list gives everyone access"
    );
    Ok(())
}

#[test]
fn an_unknown_or_cut_descriptor_is_refused() -> TestResult {
    let (whole, user) = descriptor("acl-cut")?;
    for unknown in [0, dacl(&whole)] {
        let changed = with(&whole, unknown, |_| 9);
        assert_eq!(only_owner(&changed, &user, false), None);
    }
    for length in 0..whole.len() {
        assert_eq!(only_owner(&whole[..length], &user, false), None, "{length}");
    }
    Ok(())
}
