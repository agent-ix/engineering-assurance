// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX
//! Revision-bound fail-closed check selection (FR-110).

use std::collections::{BTreeMap, BTreeSet};

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

/// Immutable subject selected by the trusted collector for one attempt.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    /// Stable repository identity.
    pub repository: String,
    /// Pull request number.
    pub pull_request: u64,
    /// Protected base commit.
    pub base: String,
    /// Exact candidate head.
    pub head: String,
    /// Digest of the base policy.
    pub policy_digest: String,
    /// Unique evaluation attempt.
    pub attempt: String,
}

/// Trusted supervisor observation for an exact check output.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Observation {
    /// Protected check identifier.
    pub check_id: String,
    /// Exact subject evaluated.
    pub subject: Subject,
    /// Outcome from the approved adapter.
    pub outcome: Outcome,
    /// Issuer of the supervisor attestation.
    pub issuer: Option<String>,
    /// Digest of retained output bytes.
    pub output_digest: Option<String>,
    /// Tool digest bound by the supervisor.
    pub tool_digest: Option<String>,
    /// Full subject bound by the supervisor.
    pub attested_subject: Option<Subject>,
}

/// Closed outcome vocabulary.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Approved check completed successfully.
    Passed,
    /// Check completed with a failure.
    Failed,
    /// Check did not establish complete coverage.
    Unknown,
    /// Check could not be run or read.
    Unavailable,
}

/// Stable reason why the gate remains blocked.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Protected-base selection is incomplete.
    SelectionIncomplete,
    /// A required result is missing.
    EvidenceMissing,
    /// Duplicate results claim one check ID.
    DuplicateResult,
    /// Result does not match repository, PR, base, head, policy or attempt.
    SubjectMismatch,
    /// Result lacks an authorized trusted issuer.
    OriginUnverified,
    /// Attestation does not bind the exact subject and retained output/tool.
    OriginMismatch,
    /// Required check failed.
    CheckFailed,
    /// Required check did not establish complete coverage.
    CoverageUnknown,
    /// Required check could not be run or read.
    CheckUnavailable,
}

/// One unresolved condition in deterministic order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Blocker {
    /// Check identifier, or selection.
    pub check_id: String,
    /// Stable reason.
    pub reason: Reason,
}

/// Compact origin and digest reference retained for settled check evidence.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EvidenceReference {
    /// Protected check identifier.
    pub check_id: String,
    /// Authenticated publisher identity observed by the collector.
    pub issuer: String,
    /// Canonical digest of the exact GitHub check-run response.
    pub output_digest: String,
    /// Digest of the protected check identity and tool reference.
    pub tool_digest: String,
}

/// Fail-closed result for one exact revision pair and attempt.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ResultView {
    /// Evaluated subject.
    pub subject: Subject,
    /// Whether every selected check passed with trusted exact-subject evidence.
    pub passed: bool,
    /// Whether the protected selection was completely empty.
    pub empty_selection: bool,
    /// Selected check identifiers whose current exact-subject evidence passed.
    pub settled_checks: Vec<String>,
    /// Origin-bound references for checks that passed.
    pub evidence: Vec<EvidenceReference>,
    /// Unresolved conditions.
    pub blockers: Vec<Blocker>,
}

/// Evaluate trusted-base check selection against supervisor-verified evidence.
#[implements("FR-110-AC-1", "FR-110-AC-2", "FR-110-AC-3")]
pub fn evaluate(
    subject: &Subject,
    required: &[String],
    selection_complete: bool,
    observations: &[Observation],
    authorized_issuers: &BTreeSet<String>,
) -> ResultView {
    let selected: BTreeSet<_> = required.iter().cloned().collect();
    let mut found: BTreeMap<&str, &Observation> = BTreeMap::new();
    let mut blockers = Vec::new();
    let mut settled_checks = Vec::new();
    let mut evidence = Vec::new();
    if !selection_complete {
        blockers.push(Blocker {
            check_id: "selection".into(),
            reason: Reason::SelectionIncomplete,
        });
    }
    for observation in observations
        .iter()
        .filter(|item| selected.contains(&item.check_id))
    {
        if found.insert(&observation.check_id, observation).is_some() {
            blockers.push(Blocker {
                check_id: observation.check_id.clone(),
                reason: Reason::DuplicateResult,
            });
        }
    }
    for check_id in selected {
        let Some(observation) = found.get(check_id.as_str()) else {
            blockers.push(Blocker {
                check_id,
                reason: Reason::EvidenceMissing,
            });
            continue;
        };
        if observation.subject != *subject {
            blockers.push(Blocker {
                check_id,
                reason: Reason::SubjectMismatch,
            });
            continue;
        }
        let Some(issuer) = &observation.issuer else {
            blockers.push(Blocker {
                check_id,
                reason: Reason::OriginUnverified,
            });
            continue;
        };
        if !authorized_issuers.contains(issuer) {
            blockers.push(Blocker {
                check_id,
                reason: Reason::OriginUnverified,
            });
            continue;
        }
        if observation.attested_subject.as_ref() != Some(subject)
            || observation
                .output_digest
                .as_deref()
                .is_none_or(str::is_empty)
            || observation.tool_digest.as_deref().is_none_or(str::is_empty)
        {
            blockers.push(Blocker {
                check_id,
                reason: Reason::OriginMismatch,
            });
            continue;
        }
        let reason = match observation.outcome {
            Outcome::Passed => {
                settled_checks.push(check_id);
                evidence.push(EvidenceReference {
                    check_id: observation.check_id.clone(),
                    issuer: observation.issuer.clone().unwrap_or_default(),
                    output_digest: observation.output_digest.clone().unwrap_or_default(),
                    tool_digest: observation.tool_digest.clone().unwrap_or_default(),
                });
                continue;
            }
            Outcome::Failed => Reason::CheckFailed,
            Outcome::Unknown => Reason::CoverageUnknown,
            Outcome::Unavailable => Reason::CheckUnavailable,
        };
        blockers.push(Blocker { check_id, reason });
    }
    blockers.sort_by(|a, b| (&a.check_id, a.reason).cmp(&(&b.check_id, b.reason)));
    settled_checks.sort();
    evidence.sort_by(|left, right| left.check_id.cmp(&right.check_id));
    ResultView {
        subject: subject.clone(),
        passed: blockers.is_empty(),
        empty_selection: selection_complete && required.is_empty(),
        settled_checks,
        evidence,
        blockers,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ix_trace_rs::trace;

    use super::{Blocker, Observation, Outcome, Reason, Subject, evaluate};

    fn subject() -> Subject {
        Subject {
            repository: "fictional/project".into(),
            pull_request: 7,
            base: "base-a".into(),
            head: "head-a".into(),
            policy_digest: "sha256:policy-a".into(),
            attempt: "run-1/attempt-1".into(),
        }
    }

    fn observation(subject: &Subject, outcome: Outcome) -> Observation {
        Observation {
            check_id: "FR-110-AC-1".into(),
            subject: subject.clone(),
            outcome,
            issuer: Some("https://runner.example.invalid/workflow".into()),
            output_digest: Some("sha256:output-a".into()),
            tool_digest: Some("sha256:tool-a".into()),
            attested_subject: Some(subject.clone()),
        }
    }

    #[test]
    #[trace("FR-110-AC-2")]
    fn complete_empty_selection_passes_but_incomplete_selection_blocks() {
        let selected = evaluate(&subject(), &[], true, &[], &BTreeSet::new());
        assert!(selected.passed);
        assert!(selected.empty_selection);

        let incomplete = evaluate(&subject(), &[], false, &[], &BTreeSet::new());
        assert!(!incomplete.passed);
        assert_eq!(incomplete.blockers[0].reason, Reason::SelectionIncomplete);
    }

    #[test]
    #[trace("FR-110-AC-1", "FR-110-AC-2", "FR-110-AC-3")]
    fn exact_verified_pass_is_required_for_selected_check() {
        let subject = subject();
        let required = vec!["FR-110-AC-1".into()];
        let issuers = BTreeSet::from(["https://runner.example.invalid/workflow".into()]);
        let passed = evaluate(
            &subject,
            &required,
            true,
            &[observation(&subject, Outcome::Passed)],
            &issuers,
        );
        assert!(passed.passed);
        assert_eq!(passed.evidence.len(), 1);
        assert_eq!(passed.evidence[0].output_digest.as_str(), "sha256:output-a");
        assert_eq!(passed.evidence[0].tool_digest.as_str(), "sha256:tool-a");

        let failed = evaluate(
            &subject,
            &required,
            true,
            &[observation(&subject, Outcome::Failed)],
            &issuers,
        );
        assert_eq!(
            failed.blockers,
            vec![Blocker {
                check_id: "FR-110-AC-1".into(),
                reason: Reason::CheckFailed
            }]
        );

        let mut wrong_subject = observation(&subject, Outcome::Passed);
        wrong_subject.subject.head = "head-b".into();
        let wrong = evaluate(&subject, &required, true, &[wrong_subject], &issuers);
        assert_eq!(wrong.blockers[0].reason, Reason::SubjectMismatch);

        let mut untrusted = observation(&subject, Outcome::Passed);
        untrusted.issuer = Some("https://untrusted.example.invalid".into());
        let refused = evaluate(&subject, &required, true, &[untrusted], &issuers);
        assert_eq!(refused.blockers[0].reason, Reason::OriginUnverified);
    }
}
