//! Kani harnesses for the actual strict Biba guard. No runtime is modeled.

#[path = "../../../rust/crates/swarm-engine/src/biba.rs"]
mod biba;

use biba::{BibaAccess, Integrity, check_biba};

const LEVELS: [Integrity; 4] = [Integrity::I0, Integrity::I1, Integrity::I2, Integrity::I3];
const OPERATIONS: [BibaAccess; 3] = [BibaAccess::Read, BibaAccess::Write, BibaAccess::Invoke];

/// Select any representable integrity level without extending the type.
fn level() -> usize {
    let value = kani::any::<usize>();
    kani::assume(value < LEVELS.len());
    value
}

/// Select any operation represented by the actual guard.
fn operation() -> usize {
    let value = kani::any::<usize>();
    kani::assume(value < OPERATIONS.len());
    value
}

#[kani::proof]
fn strict_decision_matches_reference_matrix() {
    // Tables enumerate the public contract without calling the guard's rank
    // helper or copying its inequality. Rows are subjects, columns objects.
    let reads = [
        [true, true, true, true],
        [false, true, true, true],
        [false, false, true, true],
        [false, false, false, true],
    ];
    let writes = [
        [true, false, false, false],
        [true, true, false, false],
        [true, true, true, false],
        [true, true, true, true],
    ];
    let subject = level();
    let object = level();
    let access = operation();
    let expected = [reads, writes, writes][access][subject][object];
    assert_eq!(
        check_biba(LEVELS[subject], LEVELS[object], OPERATIONS[access]).is_ok(),
        expected
    );
}

#[kani::proof]
fn denial_retains_the_exact_operands_and_access() {
    let subject = LEVELS[level()];
    let object = LEVELS[level()];
    let access = OPERATIONS[operation()];
    if let Err(denial) = check_biba(subject, object, access) {
        assert_eq!(denial.subject, subject);
        assert_eq!(denial.object, object);
        assert_eq!(denial.access, access);
    }
}

#[kani::proof]
fn approved_read_and_write_do_not_raise_integrity_between_objects() {
    let subject = LEVELS[level()];
    let source_index = level();
    let destination_index = level();
    let allowed_read = check_biba(subject, LEVELS[source_index], BibaAccess::Read).is_ok();
    let allowed_write = check_biba(subject, LEVELS[destination_index], BibaAccess::Write).is_ok();
    assert!(!(allowed_read && allowed_write) || destination_index <= source_index);
}
