// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Corroboration from exact retained output of the FR-106 verifier.

use std::collections::{BTreeMap, BTreeSet};

use engineering_assurance::release_history::{is_commit_hash, is_tag_name};
use engineering_assurance_production_controls::controls::{
    AccessDecision, AccessInventories, AccessReview, Governance,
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
    binding: Option<EventBinding>,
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
    #[serde(default)]
    approver: Option<String>,
}

#[derive(Deserialize)]
struct RecordBinding {
    record_id: String,
    record_digest: String,
}

#[derive(Serialize)]
pub(super) struct Corroboration<'a> {
    event: Option<&'a EventKey>,
    acquisition: &'a Artifact,
    result: &'a Artifact,
    identity: &'a InvocationIdentity,
    status: Status,
    corroborated: bool,
    signer: Option<String>,
    reviewed_at: String,
    access: AccessInventories,
}

#[derive(Serialize)]
struct Holder<'a> {
    area: &'a AccessArea,
    principal: &'a str,
    permission: &'a str,
    events: Vec<&'a EventKey>,
}

/// Whether the verified reviews cover the period and everyone with access in it.
#[derive(Serialize)]
pub(super) struct Coverage<'a> {
    period_reviewed: bool,
    unreviewed_holders: Vec<Holder<'a>>,
}

impl Coverage<'_> {
    pub(super) fn complete(&self) -> bool {
        self.period_reviewed && self.unreviewed_holders.is_empty()
    }
}

fn entries<'a>(
    access: &'a AccessInventories,
    area: &AccessArea,
) -> &'a [engineering_assurance_production_controls::controls::AccessEntry] {
    match area {
        AccessArea::Code => &access.code,
        AccessArea::Production => &access.production,
        AccessArea::Data => &access.data,
    }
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
        || instant(&review.reviewed_at).is_none()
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
            || approval.approver.as_deref() != Some(review.owner.as_str())
            || approval.tag_object_id.is_none()
            || !approval.binding.as_ref().is_some_and(|binding| {
                binding.record_id == "match" && binding.record_digest == "match"
            }))
    {
        return Err(PeriodError::Association);
    }
    Ok(())
}

#[implements("FR-110-AC-5", "FR-110-AC-7")]
pub(super) fn corroborate<'a>(
    acquisitions: &'a [ReviewAcquisition],
    population: &Population<'a>,
) -> Result<Vec<Corroboration<'a>>, PeriodError> {
    let mut results = BTreeMap::new();
    for acquisition in acquisitions {
        let event = match &acquisition.binding {
            Some(binding) => {
                let event = binding.resolve(population)?;
                let Facts::Access(facts) = &event.facts else {
                    return Err(PeriodError::Association);
                };
                Some((event, facts))
            }
            None => None,
        };
        let identity = &acquisition.identity;
        let got: RetainedReview = acquisition.result.decode(PeriodError::Association)?;
        exact_review(&got, acquisition, population)?;
        let corroborated = got.status == Status::Verified
            && event.is_some_and(|(event, facts)| {
                entries(&got.review.access, &facts.area)
                    .iter()
                    .any(|entry| {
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
                    })
            });
        let key = event.map(|(event, _)| &event.key);
        let corroboration = Corroboration {
            event: key,
            acquisition: &acquisition.acquisition,
            result: &acquisition.result.artifact,
            identity,
            status: got.status,
            corroborated,
            signer: got
                .approval
                .approver
                .filter(|name| got.status == Status::Verified && text(name)),
            reviewed_at: got.review.reviewed_at,
            access: got.review.access,
        };
        let key = (key, acquisition.acquisition.digest.as_str());
        if results.insert(key, corroboration).is_some() {
            return Err(PeriodError::Association);
        }
    }
    Ok(results.into_values().collect())
}

/// A holder is one area, principal and permission of any access event.
#[implements("FR-110-AC-12")]
pub(super) fn coverage<'a>(
    population: &Population<'a>,
    reviews: &[Corroboration<'_>],
) -> Coverage<'a> {
    let verified: Vec<_> = reviews
        .iter()
        .filter(|review| review.status == Status::Verified)
        .collect();
    let listed: BTreeSet<(&AccessArea, &str, &str)> = verified
        .iter()
        .flat_map(|review| {
            [
                (&AccessArea::Code, &review.access.code),
                (&AccessArea::Production, &review.access.production),
                (&AccessArea::Data, &review.access.data),
            ]
            .into_iter()
            .flat_map(|(area, entries)| {
                entries
                    .iter()
                    .map(move |entry| (area, entry.principal.as_str(), entry.permission.as_str()))
            })
        })
        .collect();
    let mut unreviewed: BTreeMap<(&AccessArea, &str, &str), Vec<&EventKey>> = BTreeMap::new();
    for &event in population.events.values() {
        let Facts::Access(facts) = &event.facts else {
            continue;
        };
        let holder = (
            &facts.area,
            facts.principal.as_str(),
            facts.permission.as_str(),
        );
        if !listed.contains(&holder) {
            unreviewed.entry(holder).or_default().push(&event.key);
        }
    }
    Coverage {
        period_reviewed: !verified.is_empty(),
        unreviewed_holders: unreviewed
            .into_iter()
            .map(|((area, principal, permission), events)| Holder {
                area,
                principal,
                permission,
                events,
            })
            .collect(),
    }
}
