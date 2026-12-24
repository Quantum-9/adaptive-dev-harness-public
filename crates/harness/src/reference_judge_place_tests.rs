use crate::reference_judge::{Pins, judge};
use crate::reservation::Reservation;
use crate::reservation::tests::{git, within};
use crate::worktree::Worktree;
use crate::worktree::tests::Seed;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

#[path = "outer_judge_tests.rs"]
mod outer;

const PROGRAM: &str = "just";
const TOOLS: &str = "/usr/bin";

fn reserve(seed: Seed) -> io::Result<(Seed, Arc<Reservation>)> {
    let engine = &seed.fixture.engine;
    let (reservation, _) = within(&seed.repo, || {
        Reservation::acquire(engine, engine, &seed.run)
    })?;
    Ok((seed, Arc::new(reservation)))
}

fn judged(seed: &Seed, target: &Worktree, trusted: &Path, program: &Path) -> io::Result<bool> {
    let snapshot = seed.fixture.base.join("snapshot.tar");
    let rustup = seed.fixture.base.join("rustup");
    fs::write(&snapshot, "")?;
    fs::create_dir_all(&rustup)?;
    let pins = Pins {
        just: program.to_str().ok_or(io::ErrorKind::InvalidData)?,
        snapshot: snapshot.to_str().ok_or(io::ErrorKind::InvalidData)?,
        revision: &target.base_revision,
        tools: TOOLS,
        cargo_home: trusted.to_str().ok_or(io::ErrorKind::InvalidData)?,
        rustup_home: rustup.to_str().ok_or(io::ErrorKind::InvalidData)?,
    };
    judge(&pins, target, &git()?, &seed.home, &seed.temp, &seed.run)
}
