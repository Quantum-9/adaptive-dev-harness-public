#![cfg(kani)]

use super::{Mode, acceptable};

#[kani::proof]
#[kani::unwind(8)]
fn marker_acceptance() {
    let [added, existing, witness] = kani::any::<[bool; 3]>();
    let [no_marker, red, control] = match (added, existing) {
        (false, false) => [true, true, false],
        (false, true) => [true, true, false],
        (true, false) => [false, true, true],
        (true, true) => [false, true, false],
    };
    for (selection, expected) in [
        (None, no_marker),
        (Some(Mode::Red), red),
        (Some(Mode::Control), control),
    ] {
        assert!(
            acceptable(selection, added, existing, witness) == expected,
            "proof: after classification a newly runnable test accepts a red marker or valid control and rejects a missing selection"
        );
    }
    kani::cover!(added && existing && !witness);
}

#[kani::proof]
fn availability_requires_witness() {
    let [added, existing, witness] = kani::any::<[bool; 3]>();
    let expected = match (added, existing, witness) {
        (false, false | true, false | true) => false,
        (true, false, false | true) => false,
        (true, true, false) => false,
        (true, true, true) => true,
    };
    assert!(
        acceptable(Some(Mode::Availability), added, existing, witness) == expected,
        "proof: a newly runnable test with an availability declaration still requires a red marker without a base witness"
    );
    kani::cover!(added && existing && !witness);
    kani::cover!(added && existing && witness);
}
