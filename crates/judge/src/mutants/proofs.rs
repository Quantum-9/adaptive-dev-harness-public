#![cfg(kani)]

use super::expected_status;

#[kani::proof]
fn mutant_run_exit_status() {
    let timeouts = kani::any::<usize>();
    let misses = kani::any::<usize>();
    let required = match (timeouts == 0, misses == 0) {
        (true, true) => 0,
        (true, false) => 2,
        (false, true) => 3,
        (false, false) => 3,
    };
    assert!(
        expected_status(timeouts, misses) == required,
        "proof: timeouts require exit 3, misses alone require exit 2, and a run with neither requires exit 0"
    );
    kani::cover!(timeouts > 0 && misses > 0);
}
