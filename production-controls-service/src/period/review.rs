// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Corroboration from exact retained output of the FR-106 verifier.

use std::collections::BTreeSet;

use engineering_assurance::release_history::{is_commit_hash, is_tag_name};
use engineering_assurance_production_controls::controls::{
    AccessDecision, AccessReview, Governance,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use super::{
    Artifact, EventBinding, PeriodError, Retained, canonical_digest, instant, is_digest,
    population::{AccessAction, AccessArea, EventKey, Facts, Population},
    text,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReviewAcquisition {
    binding: EventBinding,
    acquisition: Artifact,
    identity: InvocationIdentity,
    result: Retained,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct InvocationIdentity {
    repository: String,
    tag: String,
    tag_object_id: Option<String>,
    review_id: String,
    review_digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetainedReview {
    protocol: String,
    status: Status,
    review: AccessReview,
    review_digest: String,
    governance: Governance,
    #[serde(rename = "previous")]
    _previous: Option<AccessReview>,
    approval: ApprovalProjection,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Verified,
    Unverified,
}

// FR-106 owns checking the complete FR-041 response. Only the fields needed
// to join the retained observation to its invocation and review are read here.
#[derive(Deserialize)]
struct ApprovalProjection {
    protocol: String,
    status: String,
    tag: String,
    tag_object_id: Option<String>,
    record_id: String,
    record_digest: String,
    binding: Option<RecordBinding>,
}

#[derive(Deserialize)]
struct RecordBinding {
    record_id: String,
    record_digest: String,
}

#[derive(Serialize)]
pub(super) struct Corroboration<'a> {
    event: &'a EventKey,
    acquisition: &'a Artifact,
    result: &'a Artifact,
    identity: &'a InvocationIdentity,
    status: Status,
    corroborated: bool,
}

fn tag_name(tag: &str) -> &str {
    tag.strip_prefix("refs/tags/").unwrap_or(tag)
}

fn exact_review(
    got: &RetainedReview,
    acquisition: &ReviewAcquisition,
    population: &Population<'_>,
) -> Result<(), PeriodError> {
    let expected = &acquisition.identity;
    let review = &got.review;
    let approval = &got.approval;
    let definition = population.definition;
    if got.protocol != "engineering-assurance.access-review-verification/v1"
        || approval.protocol != "engineering-assurance.approval-verify-result/v1"
        || !acquisition.acquisition.valid()
        || !text(&expected.repository)
        || !is_tag_name(tag_name(&expected.tag))
        || !text(&expected.review_id)
        || !is_digest(&expected.review_digest)
        || expected
            .tag_object_id
            .as_deref()
            .is_some_and(|id| !is_commit_hash(id))
        || review.protocol != "engineering-assurance.access-review/v1"
        || review.system != definition.system
        || got.governance.system != definition.system
        || instant(&review.period_start) != instant(&definition.window.start)
        || instant(&review.period_end) != instant(&definition.window.end)
        || review.id != expected.review_id
        || canonical_digest(review)? != got.review_digest
        || got.review_digest != expected.review_digest
        || tag_name(&expected.tag) != approval.tag
        || approval.tag_object_id != expected.tag_object_id
        || approval.record_id != review.id
        || approval.record_digest != got.review_digest
    {
        return Err(PeriodError::Association);
    }
    if got.status == Status::Verified
        && (approval.status != "approved"
            || approval.tag_object_id.is_none()
            || !approval.binding.as_ref().is_some_and(|binding| {
                binding.record_id == "match" && binding.record_digest == "match"
            }))
    {
        return Err(PeriodError::Association);
    }
    Ok(())
}

#[implements("FR-110-AC-5")]
pub(super) fn corroborate<'a>(
    acquisitions: &'a [ReviewAcquisition],
    population: &Population<'a>,
) -> Result<Vec<Corroboration<'a>>, PeriodError> {
    let mut seen = BTreeSet::new();
    let mut results = Vec::new();
    for acquisition in acquisitions {
        let event = acquisition.binding.resolve(population)?;
        let Facts::Access(facts) = &event.facts else {
            return Err(PeriodError::Association);
        };
        let identity = &acquisition.identity;
        if !seen.insert((&event.key, &identity.repository, tag_name(&identity.tag))) {
            return Err(PeriodError::Association);
        }
        let got: RetainedReview = acquisition.result.decode(PeriodError::Association)?;
        exact_review(&got, acquisition, population)?;
        let entries = match facts.area {
            AccessArea::Code => &got.review.access.code,
            AccessArea::Production => &got.review.access.production,
            AccessArea::Data => &got.review.access.data,
        };
        let corroborated = got.status == Status::Verified
            && entries.iter().any(|entry| {
                entry.principal == facts.principal
                    && entry.permission == facts.permission
                    && match (&facts.action, &entry.decision) {
                        (AccessAction::Grant, AccessDecision::Retain) => true,
                        (
                            AccessAction::Removal,
                            AccessDecision::RemoveCompleted {
                                removed_at,
                                evidence,
                            },
                        ) => {
                            evidence == &event.evidence.reference
                                && instant(removed_at) == instant(&event.occurred_at)
                        }
                        _ => false,
                    }
            });
        results.push(Corroboration {
            event: &event.key,
            acquisition: &acquisition.acquisition,
            result: &acquisition.result.artifact,
            identity,
            status: got.status,
            corroborated,
        });
    }
    results.sort_unstable_by(|left, right| {
        (left.event, &left.identity.repository, &left.identity.tag).cmp(&(
            right.event,
            &right.identity.repository,
            &right.identity.tag,
        ))
    });
    Ok(results)
}
