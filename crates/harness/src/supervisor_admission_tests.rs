use super::writer::{TestResult, hour_long_run};
use crate::lifecycle::reason;
use crate::reservation::Reservation;
use crate::reservation::tests::{Fixture, within};
use crate::supervisor::Clock;
use crate::timeout_policy::Deadline;
use std::io;
use std::time::Duration;

fn acquire_after(fixture: &Fixture, elapsed: Duration) -> io::Result<bool> {
    let run = hour_long_run(Duration::ZERO)?;
    run.state().clock = Clock::Controlled(run.started + elapsed);
    within(&fixture.root.join("repo"), || {
        Reservation::acquire(&fixture.engine, &fixture.engine, &run)
    })
    .map(|(_, fresh)| fresh)
}

#[test]
fn a_run_that_expired_before_the_reservation_never_spends_it() -> TestResult {
    const WALL: Duration = Duration::from_secs(3600);
    let fixture = Fixture::new("expired-spend")?;
    let marker = fixture.root.join("attempt.reserved");
    for late in [WALL, WALL + Duration::from_nanos(1)] {
        let refused = acquire_after(&fixture, late).map_err(|error| reason(&error));
        assert!(
            !marker.exists(),
            "rule: an expired run never spends the reservation, at {late:?}"
        );
        assert_eq!(refused, Err(Some(Deadline::Wall)));
    }
    assert!(
        acquire_after(&fixture, Duration::ZERO)?,
        "rule: the reservation is still fresh for a run with time left"
    );
    assert!(marker.exists());
    Ok(())
}
