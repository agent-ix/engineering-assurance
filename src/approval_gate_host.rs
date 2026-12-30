// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Request adapter for the opt-in `review-gate` command (FR-059, FR-065).

use std::{collections::BTreeMap, path::Path};

use engineering_assurance::approval_gate::{
    AccountRef, AccountType, ApprovalSource, GateErrorCode, GateResult, GateStatus,
    GitHubReviewAdapter, MissingRole, POLICY_PROTOCOL, ReviewSnapshot, RolePolicy,
    evaluate_authored, is_misspelled, parse_policy, undecidable_accounts,
};
use engineering_assurance::change_gate::{Blocker, Reason};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    change_gate_host::Subject,
    signer_policy_host::{ManagedPolicy, ManagedSource, PolicyError},
};

const REQUEST_PROTOCOL: &str = "engineering-assurance.review-gate-request/v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    current_head: String,
    policy: Value,
    reviews: Vec<ReviewSnapshot>,
    account_types: Vec<AccountClassification>,
    #[serde(default)]
    source_unavailable: bool,
    /// The accounts that wrote the change, when the source states them.
    #[serde(default)]
    authors: Option<Vec<AccountRef>>,
    /// When the reviews were read, when the source states it.
    #[serde(default)]
    evaluated_at: Option<String>,
}

/// How far the clock of a review can be ahead of the one that read it.
const CLOCK_DIFFERENCE: time::Duration = time::Duration::minutes(5);

impl Request {
    /// The accounts that decided after the reviews were read, which no clock
    /// can show.
    #[implements("FR-059-AC-13")]
    fn decided_later(&self) -> Result<Vec<AccountRef>, RequestError> {
        let parse = |at: &str| OffsetDateTime::parse(at, &Rfc3339).ok();
        let Some(read) = &self.evaluated_at else {
            return Ok(Vec::new());
        };
        let end = (parse(read).and_then(|at| at.checked_add(CLOCK_DIFFERENCE)))
            .ok_or(RequestError::Invalid)?;
        Ok((self.reviews.iter())
            .filter(|review| parse(&review.submitted_at).is_some_and(|at| at > end))
            .map(|review| review.account.clone())
            .collect())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountClassification {
    account: AccountRef,
    account_type: AccountType,
}

/// A malformed or unreadable gate request.
#[derive(Debug, Error)]
pub(crate) enum RequestError {
    /// The request is not readable JSON.
    #[error("review-gate request is not readable JSON")]
    Unreadable,
    /// The request is not an exact request for this protocol.
    #[error("review-gate request is not an exact request")]
    Invalid,
    /// The request is JSON with a member that the protocol does not have, lacks or
    /// states in another form.
    #[error("review-gate request is not an exact request: {0}")]
    NotExact(serde_json::Error),
    /// An account of the policy, a review or an author is written so that no
    /// other can equal it.
    #[error("review-gate request or its policy names an account that nothing can match: {0}")]
    Account(String),
    /// The result could not be encoded.
    #[error("review-gate result cannot be encoded")]
    Encoding,
    /// The managed signer policy gate refused the merge preview.
    #[error(transparent)]
    Managed(#[from] PolicyError),
}

impl RequestError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "review_gate_request_unreadable",
            Self::Invalid | Self::NotExact(_) | Self::Account(_) => "review_gate_request_invalid",
            Self::Encoding => "review_gate_result_encoding_failed",
            Self::Managed(error) => error.code(),
        }
    }
}

/// Evaluate one normalized GitHub review request.
#[implements(
    "FR-059-AC-11",
    "FR-059-AC-12",
    "FR-061-AC-14",
    "FR-109-AC-3",
    "FR-113-AC-1"
)]
pub(crate) fn execute(
    bytes: &[u8],
    managed_source: Option<ManagedSource<'_>>,
    change_gate_policy: Option<&Path>,
) -> Result<Vec<u8>, RequestError> {
    let mut request: Request = serde_json::from_slice(bytes).map_err(|error| {
        if error.is_data() {
            RequestError::NotExact(error)
        } else {
            RequestError::Unreadable
        }
    })?;
    if request.protocol != REQUEST_PROTOCOL
        || request.current_head.is_empty()
        || request.authors.as_ref().is_some_and(Vec::is_empty)
    {
        return Err(RequestError::Invalid);
    }
    say_unchecked(&request);
    let technical_blockers = change_gate_policy.map(|policy| {
        Subject::from_environment(&request.current_head).map_or_else(
            |reason| vec![Blocker::source(reason)],
            |subject| {
                let expected = subject.review_subject();
                if request
                    .reviews
                    .iter()
                    .any(|review| !review.pull_request.eq_ignore_ascii_case(&expected))
                {
                    request.source_unavailable = true;
                    vec![Blocker::source(Reason::SubjectMismatch)]
                } else {
                    subject.collect(policy)
                }
            },
        )
    });
    let managed = managed_source
        .map(|source| ManagedPolicy::capture(source, &request.current_head))
        .transpose()?;
    let policy_bytes = match &managed {
        Some(policy) => policy.review_policy()?.into_bytes(),
        None => serde_json::to_vec(&request.policy).map_err(|_| RequestError::Invalid)?,
    };
    let Ok(policy) = parse_policy(&policy_bytes) else {
        let result = GateResult {
            protocol: engineering_assurance::approval_gate::RESULT_PROTOCOL,
            status: GateStatus::Unsatisfied,
            required_roles: Vec::new(),
            assignments: Vec::new(),
            missing: Vec::new(),
            error: Some(GateErrorCode::ApprovalPolicyInvalid),
            unavailable_accounts: Vec::new(),
        };
        return encode(result, technical_blockers);
    };
    if policy.protocol != POLICY_PROTOCOL {
        return Err(RequestError::Invalid);
    }
    require_known_spelling(&policy, &request)?;
    // An account whose latest decision cannot be told leaves the answer open: a
    // later request for changes could stand behind it. One that the policy does
    // not name decides nothing.
    let mut undecidable = undecidable_accounts(&request.reviews);
    undecidable.extend(request.decided_later()?);
    undecidable.retain(|account| (policy.individuals.values()).any(|own| own.contains(account)));
    if request.source_unavailable || !undecidable.is_empty() {
        let result = GateResult {
            protocol: engineering_assurance::approval_gate::RESULT_PROTOCOL,
            status: GateStatus::Unavailable,
            required_roles: sorted_roles(&policy),
            assignments: Vec::new(),
            missing: Vec::new(),
            error: Some(GateErrorCode::ApprovalSourceUnavailable),
            unavailable_accounts: undecidable.into_iter().collect(),
        };
        return encode(result, technical_blockers);
    }
    let mut account_types = BTreeMap::new();
    for classification in request.account_types {
        if account_types
            .insert(classification.account, classification.account_type)
            .is_some()
        {
            return Err(RequestError::Invalid);
        }
    }
    let adapter = GitHubReviewAdapter;
    let approvals = adapter.approvals(&policy, &request.reviews, &request.current_head);
    let result = evaluate_authored(
        &policy,
        &approvals,
        &account_types,
        request.authors.as_deref().unwrap_or_default(),
    );
    if result.status == GateStatus::Satisfied
        && let Some(managed) = managed
    {
        managed.verify()?;
    }
    encode(result, technical_blockers)
}

/// Says what the request left out, so that nobody reads the answer as checked for it.
fn say_unchecked(request: &Request) {
    if request.authors.is_none() {
        eprintln!(
            "review-gate: the request names no author, so an author who approves the change is not noticed"
        );
    }
    if request.evaluated_at.is_none() && !request.reviews.is_empty() {
        eprintln!(
            "review-gate: the request does not say in evaluated_at when the reviews were read, so a review with a time in the future is not noticed"
        );
    }
}

/// Refuses an account of the policy, a reviewer or an author that is written as no
/// account can be, and an author of a source that the policy does not name: the gate would find nothing
/// about them and say nothing.
#[implements("FR-061-AC-15", "FR-061-AC-16")]
fn require_known_spelling(policy: &RolePolicy, request: &Request) -> Result<(), RequestError> {
    let authors = || request.authors.iter().flatten();
    let is_known = |author: &&AccountRef| {
        let mut accounts = policy.individuals.values().flatten();
        policy.individuals.is_empty() || accounts.any(|own| own.source == author.source)
    };
    let misspelled = (policy.individuals.values().flatten())
        .chain(&policy.agents)
        .chain(request.reviews.iter().map(|review| &review.account))
        .chain(authors())
        .find(|account| is_misspelled(account))
        .or_else(|| authors().find(|author| !is_known(author)));
    misspelled.map_or(Ok(()), |account| {
        let AccountRef { source, id } = account;
        Err(RequestError::Account(format!("{id:?} of {source:?}")))
    })
}

fn sorted_roles(policy: &RolePolicy) -> Vec<String> {
    let mut roles = policy.required_roles.clone();
    roles.sort();
    roles
}

#[derive(Serialize)]
struct CombinedResult<'a> {
    #[serde(flatten)]
    approval: &'a GateResult,
    review_summary: ReviewSummary<'a>,
}

#[derive(Serialize)]
struct ReviewSummary<'a> {
    technical_blockers: Vec<Blocker>,
    human_signoffs: Vec<HumanSignoff<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum HumanSignoff<'a> {
    Missing(&'a MissingRole),
    Error { reason: GateErrorCode },
}

#[implements("FR-113-AC-3")]
fn encode(
    mut result: GateResult,
    technical_blockers: Option<Vec<Blocker>>,
) -> Result<Vec<u8>, RequestError> {
    let mut bytes = if let Some(technical_blockers) = technical_blockers {
        if result.status != GateStatus::Satisfied || !technical_blockers.is_empty() {
            result.status = GateStatus::Unsatisfied;
        }
        let human_signoffs = result
            .missing
            .iter()
            .map(HumanSignoff::Missing)
            .chain(result.error.map(|reason| HumanSignoff::Error { reason }))
            .collect();
        serde_json::to_vec(&CombinedResult {
            approval: &result,
            review_summary: ReviewSummary {
                technical_blockers,
                human_signoffs,
            },
        })
    } else {
        serde_json::to_vec(&result)
    }
    .map_err(|_| RequestError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}
