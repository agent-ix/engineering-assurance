//! Port of `tests/test_migration_contract.py`: the reviewed campaign migration
//! contract defined by FR-013.
use ix_trace_rs::trace;
use std::sync::LazyLock;

use super::common::{read, root};

static CONTRACT: LazyLock<String> =
    LazyLock::new(|| read(&root().join("docs").join("migration-contract.md")));

#[test]
#[trace("TC-089", "FR-013-AC-3")]
fn both_prohibitions_are_stated_by_name() {
    assert!(CONTRACT.contains("No repository-local generic evidence schema"));
    assert!(CONTRACT.contains("No universal stdout corroboration"));
    assert!(CONTRACT.contains("verdict recovered from console text"));

    // And the permitted case is stated, so the rule is a boundary rather than
    // a ban on every schema a repository owns.
    assert!(CONTRACT.contains("describes *its own domain output*"));
    assert!(CONTRACT.contains("differential summary"));
    assert!(CONTRACT.contains("conformance manifest"));
}

#[test]
#[trace("TC-090", "FR-013-AC-4")]
fn domain_validation_and_evidence_intake_have_distinct_owners() {
    assert!(CONTRACT.contains("Domain output validation is not evidence intake"));
    for owner in [
        "the domain repository, in its own tests",
        "Quoin intake",
        "a human, through ix-flow",
    ] {
        assert!(CONTRACT.contains(owner), "no row names {owner}");
    }
}

#[test]
#[trace("TC-091", "FR-013-AC-5")]
fn rollback_is_per_failure_mode_and_never_rewrites_history() {
    assert!(CONTRACT.contains("## Rollback"));
    assert!(CONTRACT.contains("Legacy history is never rewritten in any of these paths."));
    assert!(CONTRACT.contains("do not edit the legacy record to make it read"));
    assert!(CONTRACT.contains("do not scrape stdout as a stopgap"));
    // Deletion is the last step.
    assert!(CONTRACT.contains("Delete last"));
}

#[test]
#[trace("TC-092", "FR-013-AC-6")]
fn the_review_checklist_covers_every_required_question() {
    let checklist: Vec<&str> = CONTRACT
        .lines()
        .filter(|line| line.trim().starts_with("- [ ]"))
        .collect();
    let joined = checklist.join(" ");
    for topic in [
        "script inventory",
        "generic evidence schema",
        "stdout",
        "byte-identical",
        "not-computed",
        "manual dispatch",
    ] {
        assert!(
            joined.contains(topic),
            "the checklist does not ask about {topic}"
        );
    }
}

#[test]
#[trace("TC-094", "FR-013-AC-8", "FR-013-CON-2", "FR-013-CON-3")]
fn migration_claims_no_qualification() {
    assert!(
        CONTRACT.contains("makes no certification, accreditation, authorization, identity, or")
    );
    assert!(CONTRACT.contains("does not qualify any repository for"));

    // CON-2: the contract changes no trigger, and says so.
    assert!(CONTRACT.contains("stays manual-dispatch only"));
    assert!(CONTRACT.contains("dispatches nothing and changes no trigger"));
}
