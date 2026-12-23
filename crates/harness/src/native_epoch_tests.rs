use super::NativeEpoch;
use crate::native_acl::tests::change_access;
use crate::reservation::tests::{Fixture, add_reparse_point, private_file};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn slot(fixture: &Fixture) -> PathBuf {
    fixture.root.join("native-epoch.slot")
}

fn provision(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    fs::write(path, "F")?;
    private_file(path)?;
    let (volume, id) = harness_os::inspect(&File::open(path)?, harness_os::PathKind::File)?;
    let mut pin = format!("{volume:016x}");
    for byte in id {
        write!(pin, "{byte:02x}")?;
    }
    Ok(pin)
}

fn spend(fixture: &Fixture, pin: &str) -> io::Result<bool> {
    NativeEpoch::open(&fixture.root, pin)?.spend()
}

#[test]
fn an_epoch_permits_one_attempt_for_ever() -> TestResult {
    let fixture = Fixture::new("epoch-once")?;
    let pin = provision(&slot(&fixture))?;
    assert!(spend(&fixture, &pin)?);
    for _ in 0..2 {
        assert_eq!(fs::read(slot(&fixture))?, b"S");
        assert!(
            !spend(&fixture, &pin)?,
            "rule: no process goes from a spent slot back to permission"
        );
    }
    Ok(())
}

#[test]
fn a_held_epoch_cannot_be_opened_again() -> TestResult {
    let fixture = Fixture::new("epoch-held")?;
    let pin = provision(&slot(&fixture))?;
    let held = NativeEpoch::open(&fixture.root, &pin)?;
    assert!(
        NativeEpoch::open(&fixture.root, &pin).is_err(),
        "rule: a conflicting process cannot spend a held slot"
    );
    drop(held);
    assert!(spend(&fixture, &pin)?);
    Ok(())
}

#[test]
fn a_slot_with_anything_but_one_known_byte_is_refused_unchanged() -> TestResult {
    let fixture = Fixture::new("epoch-malformed")?;
    let path = slot(&fixture);
    let pin = provision(&path)?;
    for content in ["", "f", "X", "FF", "FS", "SF", "F\n"] {
        fs::write(&path, content)?;
        assert!(
            spend(&fixture, &pin).is_err(),
            "rule: {content:?} is a malformed slot"
        );
        assert_eq!(fs::read_to_string(&path)?, content);
    }
    fs::write(&path, "F")?;
    assert!(spend(&fixture, &pin)?);
    Ok(())
}

#[test]
fn only_the_pinned_slot_is_opened() -> TestResult {
    let fixture = Fixture::new("epoch-pinned")?;
    let path = slot(&fixture);
    let pin = provision(&path)?;
    let original = fixture.root.join("original.slot");
    fs::rename(&path, &original)?;
    assert!(spend(&fixture, &pin).is_err());
    assert!(!path.exists(), "rule: a run never creates the slot");

    provision(&path)?;
    assert!(
        spend(&fixture, &pin).is_err(),
        "rule: a new slot is not the pinned epoch"
    );
    assert_eq!(fs::read(&path)?, b"F");
    fs::remove_file(&path)?;
    fs::rename(&original, &path)?;
    assert!(spend(&fixture, &pin)?);
    Ok(())
}

#[test]
fn a_slot_that_is_linked_or_open_to_others_is_refused() -> TestResult {
    let fixture = Fixture::new("epoch-private")?;
    let path = slot(&fixture);
    let pin = provision(&path)?;
    let second = fixture.base.join("second.slot");
    fs::hard_link(&path, &second)?;
    assert!(spend(&fixture, &pin).is_err());
    fs::remove_file(second)?;

    change_access(&path, &["/grant", "*S-1-1-0:R"])?;
    assert!(
        spend(&fixture, &pin).is_err(),
        "rule: the slot is private to its owner"
    );
    change_access(&path, &["/remove", "*S-1-1-0"])?;
    assert_eq!(fs::read(&path)?, b"F");
    assert!(NativeEpoch::open(&fixture.root, &pin).is_ok());
    add_reparse_point(&path)?;
    assert!(
        spend(&fixture, &pin).is_err(),
        "rule: the slot is no reparse point"
    );
    Ok(())
}
