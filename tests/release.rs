// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Contract tests for the pure release decision (FR-047, FR-051).

use engineering_assurance::approval_verify::ApprovalStatus;
use engineering_assurance::release::{
    Changes, Check, Facts, Reason, frontmatter, is_change_report_valid, is_repository_path, reasons,
};
use engineering_assurance::signature_grade::SignatureGrade;
use engineering_assurance::signature_verify::SignerAuthority;
use ix_trace_rs::trace;

const STATUSES: [ApprovalStatus; 7] = [
    ApprovalStatus::Approved,
    ApprovalStatus::WrongRecord,
    ApprovalStatus::UntrustedSigner,
    ApprovalStatus::MeaningMissing,
    ApprovalStatus::SignedBad,
    ApprovalStatus::Unsigned,
    ApprovalStatus::Unverifiable,
];

const TRI: [Option<bool>; 3] = [None, Some(false), Some(true)];
const BOOL: [bool; 2] = [false, true];
/// The facts of a release.
const PASSING: Facts = Facts {
    approval: ApprovalStatus::Approved,
    approver_is_decision_owner: true,
    child_of_baseline: Some(true),
    changes: Changes {
        only_record_and_snapshot: true,
        record_added: true,
        snapshot_added: true,
    },
    snapshot_present_at_baseline: Some(false),
    tag_object_matches: true,
    sbom_valid: None,
    change_report: None,
    signer_authority: None,
    meaning_approves: None,
};

const AUTHORITIES: [Option<SignerAuthority>; 6] = [
    None,
    Some(SignerAuthority::Current),
    Some(SignerAuthority::NotCurrent),
    Some(SignerAuthority::ExpiresSoon),
    Some(SignerAuthority::WithoutEntry),
    Some(SignerAuthority::Unchecked),
];

fn all_facts() -> Vec<Facts> {
    let mut all = Vec::new();
    for approval in STATUSES {
        for approver_is_decision_owner in BOOL {
            for child_of_baseline in TRI {
                for changes_only_record_and_snapshot in BOOL {
                    for record_added in BOOL {
                        for snapshot_added in BOOL {
                            for snapshot_present_at_baseline in TRI {
                                // Both baseline-dependent facts are unknown
                                // exactly when the baseline commit is.
                                if child_of_baseline.is_none()
                                    != snapshot_present_at_baseline.is_none()
                                {
                                    continue;
                                }
                                for tag_object_matches in BOOL {
                                    for sbom_valid in TRI {
                                        for meaning_approves in TRI {
                                            all.extend(AUTHORITIES.map(|signer_authority| Facts {
                                                approval,
                                                approver_is_decision_owner,
                                                child_of_baseline,
                                                changes: Changes {
                                                    only_record_and_snapshot:
                                                        changes_only_record_and_snapshot,
                                                    record_added,
                                                    snapshot_added,
                                                },
                                                snapshot_present_at_baseline,
                                                tag_object_matches,
                                                sbom_valid,
                                                change_report: None,
                                                signer_authority,
                                                meaning_approves,
                                            }));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    all
}

#[test]
#[trace(
    "FR-047-AC-12",
    "FR-047-AC-27",
    "FR-047-AC-28",
    "FR-047-CON-1",
    "NFR-007-M-1",
    "NFR-007-AC-1"
)]
fn tc_415_release_requires_every_check_with_or_without_a_valid_sbom() {
    let released: Vec<Facts> = all_facts()
        .into_iter()
        .filter(|facts| reasons(facts).is_empty())
        .collect();
    assert_eq!(
        released
            .iter()
            .filter(|facts| facts.meaning_approves.is_none())
            .map(|facts| (facts.sbom_valid, facts.signer_authority))
            .collect::<Vec<_>>(),
        [
            (None, None),
            (None, Some(SignerAuthority::Current)),
            (Some(true), None),
            (Some(true), Some(SignerAuthority::Current)),
        ],
        "{released:?}"
    );
    // A question not asked and one answered with yes release the same.
    let (unasked, asked): (Vec<Facts>, Vec<Facts>) = released
        .iter()
        .copied()
        .partition(|facts| facts.meaning_approves.is_none());
    assert_eq!(unasked.len(), asked.len());
    for facts in released {
        assert_ne!(facts.meaning_approves, Some(false));
        assert_eq!(facts.approval, ApprovalStatus::Approved);
        assert!(facts.approver_is_decision_owner);
        assert_eq!(facts.child_of_baseline, Some(true));
        assert_eq!(facts.snapshot_present_at_baseline, Some(false));
        assert!(facts.tag_object_matches);
        assert!(
            facts.changes.only_record_and_snapshot
                && facts.changes.record_added
                && facts.changes.snapshot_added
        );
    }
}

#[test]
#[trace("FR-047-AC-12", "FR-047-CON-1")]
fn tc_419_a_status_other_than_approved_is_always_listed_and_never_released() {
    for facts in all_facts() {
        let found = reasons(&facts);
        if facts.approval == ApprovalStatus::Approved {
            assert!(!found.contains(&Reason::Approval(ApprovalStatus::Approved)));
        } else {
            assert_eq!(found.first(), Some(&Reason::Approval(facts.approval)));
        }
    }
}

#[test]
#[trace("FR-047-AC-10")]
fn tc_416_path_rules_refuse_every_unsafe_spelling() {
    for good in [
        "a",
        "spec/a.md",
        ".hidden/a",
        "a b/c d",
        "a..b",
        "release/REL-1.md",
    ] {
        assert!(is_repository_path(good), "{good:?}");
    }
    for bad in [
        "", "/a", "a/", "a//b", ".", "a/.", "a/./b", "..", "../a", "a/..", "a/*", "a?", "a[b]",
        "{a}", "a\\b", "a\u{7}", "a\nb", " a", "a/ b",
    ] {
        assert!(!is_repository_path(bad), "{bad:?}");
    }
}

#[test]
#[trace("FR-047-AC-7")]
fn tc_417_frontmatter_is_the_block_between_the_first_two_fences() {
    assert_eq!(frontmatter("---\na: 1\n---\nbody\n"), Some("a: 1\n"));
    assert_eq!(frontmatter("---\r\na: 1\r\n---\r\n"), Some("a: 1\r\n"));
    assert_eq!(frontmatter("---\n---\n"), Some(""));
    assert_eq!(frontmatter("a: 1\n---\n"), None);
    assert_eq!(frontmatter("\n---\na: 1\n---\n"), None);
    assert_eq!(frontmatter("---\na: 1\n"), None);
}

#[test]
#[trace("FR-047-AC-5", "FR-047-AC-6", "FR-047-AC-12", "FR-047-AC-28")]
fn tc_418_each_failed_fact_gives_its_own_reason_and_no_other() {
    let passing = PASSING;
    assert_eq!(
        reasons(&passing),
        [] as [engineering_assurance::release::Reason; 0]
    );
    let with_changes = |changes: Changes| Facts { changes, ..passing };

    let cases = [
        (
            Facts {
                child_of_baseline: None,
                snapshot_present_at_baseline: None,
                ..passing
            },
            Check::BaselineCommitUnknown,
        ),
        (
            Facts {
                child_of_baseline: Some(false),
                ..passing
            },
            Check::ReleaseCommitNotChildOfBaseline,
        ),
        (
            with_changes(Changes {
                only_record_and_snapshot: false,
                ..passing.changes
            }),
            Check::ReleaseCommitChangesOtherPaths,
        ),
        (
            with_changes(Changes {
                record_added: false,
                ..passing.changes
            }),
            Check::ReleaseCommitRecordNotAdded,
        ),
        (
            with_changes(Changes {
                snapshot_added: false,
                ..passing.changes
            }),
            Check::ReleaseCommitSnapshotNotAdded,
        ),
        (
            Facts {
                snapshot_present_at_baseline: Some(true),
                ..passing
            },
            Check::SnapshotPathPresentAtBaseline,
        ),
        (
            Facts {
                approver_is_decision_owner: false,
                ..passing
            },
            Check::DecisionOwnerMismatch,
        ),
        (
            Facts {
                tag_object_matches: false,
                ..passing
            },
            Check::ReleaseTagObjectChanged,
        ),
        (
            Facts {
                sbom_valid: Some(false),
                ..passing
            },
            Check::SbomArtifactInvalid,
        ),
        (
            Facts {
                meaning_approves: Some(false),
                ..passing
            },
            Check::MeaningNotApproving,
        ),
    ];
    for (facts, check) in cases {
        assert_eq!(reasons(&facts), vec![Reason::Check(check)], "{check:?}");
    }
}

#[test]
#[trace("FR-047-AC-27", "FR-047-AC-31", "FR-047-AC-33")]
fn each_answer_about_the_signer_gives_its_own_reason() {
    for (authority, check) in [
        (SignerAuthority::NotCurrent, Check::SignerNotCurrent),
        (SignerAuthority::ExpiresSoon, Check::SignerExpiresSoon),
        (SignerAuthority::Unchecked, Check::SignerCheckIncomplete),
        (
            SignerAuthority::WithoutEntry,
            Check::GitsignSignerNotAccepted,
        ),
    ] {
        let facts = Facts {
            signer_authority: Some(authority),
            ..PASSING
        };
        assert_eq!(reasons(&facts), vec![Reason::Check(check)], "{check:?}");
    }
}

#[test]
#[trace("FR-097-AC-16")]
fn every_grade_keeps_an_otherwise_releasable_tag_unreleased() {
    for grade in SignatureGrade::ALL {
        let facts = Facts {
            approval: ApprovalStatus::Graded(grade),
            approver_is_decision_owner: true,
            child_of_baseline: Some(true),
            changes: Changes {
                only_record_and_snapshot: true,
                record_added: true,
                snapshot_added: true,
            },
            snapshot_present_at_baseline: Some(false),
            tag_object_matches: false,
            sbom_valid: None,
            change_report: None,
            signer_authority: Some(SignerAuthority::NotCurrent),
            meaning_approves: Some(false),
        };
        let found = reasons(&facts);
        assert_eq!(
            found,
            [Reason::Approval(ApprovalStatus::Graded(grade))],
            "{grade:?}"
        );
        assert_eq!(
            serde_json::to_value(&found).expect("reasons"),
            serde_json::json!([grade.as_str()])
        );
    }
}

#[trace("FR-103-AC-5")]
#[test]
fn a_change_report_needs_a_previous_tag_and_a_path_of_its_own() {
    const PATHS: (&str, &str, Option<&str>) = (
        "release/v2.md",
        "release/v2.snapshot.json",
        Some("release/sbom/v2.json"),
    );
    let report = Some("release/v2.changes.md");
    assert!(is_change_report_valid(None, None, PATHS));
    assert!(is_change_report_valid(Some("v1"), None, PATHS));
    assert!(is_change_report_valid(Some("v1"), report, PATHS));
    assert!(!is_change_report_valid(None, report, PATHS));
    for tag in ["", "-v1", "v1..v2", "v1^{commit}", "v 1"] {
        assert!(!is_change_report_valid(Some(tag), report, PATHS), "{tag}");
        assert!(!is_change_report_valid(Some(tag), None, PATHS), "{tag}");
    }
    for path in [
        "",
        "/release/report.md",
        "release/../report.md",
        "release/*.md",
        "release/v2.md",
        "release/v2.snapshot.json",
        "release/sbom/v2.json",
        "release/sbom",
        "release/sbom/v2.json/report.md",
    ] {
        assert!(
            !is_change_report_valid(Some("v1"), Some(path), PATHS),
            "{path}"
        );
    }
    let (record, snapshot, _) = PATHS;
    assert!(is_change_report_valid(
        Some("v1"),
        Some("release/sbom"),
        (record, snapshot, None)
    ));
}
