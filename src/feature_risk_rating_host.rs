// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Human-gated feature-risk ratings and their signed-commit acceptance check.

use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs,
    path::{Component, Path, PathBuf},
    time::Duration,
};

use engineering_assurance::{
    release::{frontmatter, may_open_frontmatter},
    signature_grade::SignatureGrade,
    structured_yaml::parse_unambiguous_yaml_json,
    workflow::{
        DecisionChoice, DecisionEvent, REQUEST_PROTOCOL as HOST_PROTOCOL, WorkflowBinding,
        WorkflowHostOutcome, WorkflowHostRequest, WorkflowOperation, WorkflowSnapshot,
    },
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{
    presentation_host::{self, Replaced},
    process_host::{self, CompletedProcess, ProcessError, ProcessLimits},
    signature_verify_host::{self, REMOVED_ENVIRONMENT},
    workflow_host::{self, BoundRun, WorkflowHostError},
};

const WORKFLOW_REQUEST_PROTOCOL: &str = "engineering-assurance.feature-risk-rating-request/v1";
const WORKFLOW_RESULT_PROTOCOL: &str = "engineering-assurance.feature-risk-rating-result/v1";
const ACCEPTANCE_REQUEST_PROTOCOL: &str = "engineering-assurance.rating-acceptance-request/v1";
const ACCEPTANCE_RESULT_PROTOCOL: &str = "engineering-assurance.rating-acceptance-result/v1";
const WORKFLOW: &str = "feature-risk-rating";
const WORKFLOW_VERSION: &str = "0.1.0";
const SIGNATURE_REQUEST_PROTOCOL: &str = "engineering-assurance.signature-verify-request/v1";
const SIGNATURE_RESULT_PROTOCOL: &str = "engineering-assurance.signature-verify-result/v1";
const ACCEPTANCE_MEANING: &str = "feature-risk-rating-accepted";
const RATING_FOLDER: &str = "spec/validation";
/// The relation `spec-artifacts-process` declares from an FR to its rating.
const RATING_RELATION: &str = "fr-has-risk-rating";
const MAX_DOCUMENT_BYTES: u64 = 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Error)]
pub(crate) enum FeatureRiskRatingError {
    #[error("invalid feature-risk-rating request: {detail}")]
    Request { detail: String },
    #[error("invalid rating-acceptance request: {detail}")]
    AcceptanceRequest { detail: String },
    #[error("rating-acceptance allowed-signers source is not usable")]
    AllowedSigners,
    #[error("rating-acceptance cannot write its temporary folder")]
    TemporaryFolder,
    #[error("feature-risk-rating workflow failed: {0}")]
    Workflow(#[from] WorkflowHostError),
    #[error("quire check could not run: {detail}")]
    Validation { detail: String },
    #[error("rating file is invalid: {detail}")]
    RatingFile { detail: String },
    #[error(
        "the decision owner accepted or rejected another draft in this run; these members differ: \
         {}; give the same draft, or decide in a new run (another run_id)",
        inputs.join(", ")
    )]
    DecisionChanged { inputs: Vec<&'static str> },
    #[error(
        "the choice is not on the proposal shown last; run `present` again, read it and give its \
         presentation_sha256 with the choice"
    )]
    PresentationOutdated,
    #[error("could not encode feature-risk-rating result")]
    Encoding,
}

impl FeatureRiskRatingError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Request { .. } => "feature_risk_rating_request_invalid",
            Self::AcceptanceRequest { .. } => "rating_acceptance_request_invalid",
            Self::AllowedSigners => "rating_acceptance_allowed_signers_invalid",
            Self::TemporaryFolder => "rating_acceptance_temporary_folder_unwritable",
            Self::Workflow(error) => error.code(),
            Self::Validation { .. } => "feature_risk_rating_validation_failed",
            Self::RatingFile { .. } => "rating_acceptance_file_invalid",
            Self::DecisionChanged { .. } => "feature_risk_rating_decision_changed",
            Self::PresentationOutdated => "feature_risk_rating_presentation_outdated",
            Self::Encoding => "feature_risk_rating_result_encoding_failed",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Present,
    Decide,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Accept,
    Reject,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Rating {
    HighProcessRisk,
    NotHighProcessRisk,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowRequest {
    protocol: String,
    operation: Operation,
    state_dir: String,
    skill_root: String,
    ix_flow_executable: String,
    run_id: String,
    decision_owner: String,
    repository: String,
    repository_id: String,
    quire_executable: String,
    allowed_signers: Option<String>,
    rating_id: Option<String>,
    rating_path: Option<String>,
    rating: Option<Rating>,
    rated_by: Option<String>,
    intended_use: Option<String>,
    fr_ids: Option<Vec<String>>,
    rationale: Option<String>,
    assurance_activities: Option<String>,
    choice: Option<Choice>,
    presentation_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptanceRequest {
    protocol: String,
    repository: PathBuf,
    allowed_signers: PathBuf,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum WorkflowOutput {
    Proposal {
        presentation: Value,
        presentation_sha256: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        replaced: Option<Replaced>,
        snapshot: WorkflowSnapshot,
    },
    Waiting {
        snapshot: WorkflowSnapshot,
    },
    Decision {
        decision: DecisionEvent,
        #[serde(skip_serializing_if = "Option::is_none")]
        document: Option<RatingDocument>,
    },
}

#[derive(Serialize)]
struct WorkflowResultLine {
    protocol: &'static str,
    #[serde(flatten)]
    output: WorkflowOutput,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
struct RatingDocument {
    path: String,
    document: String,
    commit_command: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct RatingDraft {
    rating_id: String,
    rating_path: String,
    rating: Rating,
    rated_by: String,
    intended_use: String,
    fr_ids: Vec<String>,
    rationale: String,
    assurance_activities: String,
}

#[derive(Serialize)]
struct AcceptanceResultLine {
    protocol: &'static str,
    results: Vec<RatingResult>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
struct RatingResult {
    id: String,
    path: String,
    commit: Option<String>,
    status: &'static str,
    reason: Option<&'static str>,
    #[serde(flatten)]
    signing_time: Option<ClaimedTime>,
}

/// The date at which the signer of an accepted rating was judged. It is the
/// committer date, the signer's own claim: an SSH signature has no trusted time.
#[derive(Clone, Debug, Serialize, PartialEq)]
struct ClaimedTime {
    signed_at: String,
    signed_at_source: &'static str,
    trusted_at_missing: &'static str,
}

impl ClaimedTime {
    /// `seconds` is the committer date as git prints it for `%ct`.
    #[implements("FR-090-AC-8")]
    fn of_commit(seconds: &str) -> Option<Self> {
        let instant = time::OffsetDateTime::from_unix_timestamp(seconds.parse().ok()?).ok()?;
        Some(Self {
            signed_at: instant
                .format(&time::format_description::well_known::Rfc3339)
                .ok()?,
            signed_at_source: "committer_date",
            trusted_at_missing: "ssh_signature",
        })
    }
}

#[derive(Serialize)]
struct Boundary<'a> {
    repository_id: &'a str,
}

pub(crate) fn execute_workflow(bytes: &[u8]) -> Result<Vec<u8>, FeatureRiskRatingError> {
    let request: WorkflowRequest =
        serde_json::from_slice(bytes).map_err(|error| FeatureRiskRatingError::Request {
            detail: error.to_string(),
        })?;
    validate_workflow_request(&request)?;
    let mut run = workflow_host::bind_run(
        &host_request(&request),
        request.operation == Operation::Present,
    )?;
    let output = match request.operation {
        Operation::Present => present(&request, &mut run)?,
        Operation::Decide => decide(&request, run)?,
    };
    encode_workflow(output)
}

fn invalid_request(detail: impl Into<String>) -> FeatureRiskRatingError {
    FeatureRiskRatingError::Request {
        detail: detail.into(),
    }
}

fn validate_workflow_request(request: &WorkflowRequest) -> Result<(), FeatureRiskRatingError> {
    if request.protocol != WORKFLOW_REQUEST_PROTOCOL {
        return Err(invalid_request("unsupported protocol"));
    }
    if !Path::new(&request.repository).is_absolute()
        || !Path::new(&request.quire_executable).is_absolute()
    {
        return Err(invalid_request(
            "repository and quire_executable must be absolute paths",
        ));
    }
    if !valid_repository_id(&request.repository_id) {
        return Err(invalid_request("repository_id must be an org/repo name"));
    }
    match request.operation {
        Operation::Present => {
            if request.choice.is_some() || request.presentation_sha256.is_some() {
                return Err(invalid_request(
                    "present does not take a choice or presentation_sha256",
                ));
            }
            validate_draft_fields(request)?;
            validate_decision_owner(
                &request.decision_owner,
                request.rated_by.as_deref().unwrap_or_default(),
            )?;
        }
        Operation::Decide => {
            if request.choice.is_none() {
                return Err(invalid_request("decide requires choice"));
            }
            if request.rating_id.is_some()
                || request.rating_path.is_some()
                || request.rating.is_some()
                || request.rated_by.is_some()
                || request.intended_use.is_some()
                || request.fr_ids.is_some()
                || request.rationale.is_some()
                || request.assurance_activities.is_some()
                || request.allowed_signers.is_some()
            {
                return Err(invalid_request("decide takes no rating data"));
            }
        }
    }
    Ok(())
}

#[implements("FR-014-AC-3")]
fn validate_draft_fields(request: &WorkflowRequest) -> Result<(), FeatureRiskRatingError> {
    let required = [
        ("rating_id", request.rating_id.as_deref()),
        ("rating_path", request.rating_path.as_deref()),
        ("rated_by", request.rated_by.as_deref()),
        ("intended_use", request.intended_use.as_deref()),
        ("rationale", request.rationale.as_deref()),
        (
            "assurance_activities",
            request.assurance_activities.as_deref(),
        ),
        ("allowed_signers", request.allowed_signers.as_deref()),
    ];
    if let Some((field, _)) = required
        .into_iter()
        .find(|(_, value)| value.is_none_or(|value| value.trim().is_empty()))
    {
        return Err(invalid_request(format!(
            "present requires non-empty {field}"
        )));
    }
    if request.rating.is_none() || request.fr_ids.as_ref().is_none_or(Vec::is_empty) {
        return Err(invalid_request(
            "present requires rating and at least one fr_id",
        ));
    }
    if request
        .allowed_signers
        .as_deref()
        .is_some_and(|path| !Path::new(path).is_absolute())
    {
        return Err(invalid_request("allowed_signers must be an absolute path"));
    }
    if request
        .rating_id
        .as_deref()
        .is_some_and(|id| !valid_numbered_id(id, "FRR-"))
    {
        return Err(invalid_request("rating_id must match FRR-NNN"));
    }
    if request
        .rating_path
        .as_deref()
        .is_some_and(|path| !valid_rating_path(path))
    {
        return Err(invalid_request("rating_path must be under spec/validation"));
    }
    if request.fr_ids.as_ref().is_some_and(|ids| {
        ids.iter().any(|id| !valid_numbered_id(id, "FR-"))
            || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
    }) {
        return Err(invalid_request("fr_ids must be unique FR-NNN identifiers"));
    }
    if request
        .intended_use
        .as_deref()
        .is_some_and(|id| !valid_numbered_id(id, "IU-"))
    {
        return Err(invalid_request(
            "intended_use must be an IntendedUse identifier IU-NNN",
        ));
    }
    Ok(())
}

fn validate_decision_owner(
    decision_owner: &str,
    rated_by: &str,
) -> Result<(), FeatureRiskRatingError> {
    if decision_owner != rated_by {
        return Err(invalid_request(
            "decision_owner must equal the rating's rated_by principal",
        ));
    }
    Ok(())
}

fn valid_repository_id(value: &str) -> bool {
    let mut parts = value.split('/');
    matches!((parts.next(), parts.next(), parts.next()), (Some(org), Some(repo), None)
        if !org.is_empty() && !repo.is_empty()
            && org.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && repo.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
}

fn valid_numbered_id(value: &str, prefix: &str) -> bool {
    value
        .strip_prefix(prefix)
        .is_some_and(|digits| digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

fn valid_rating_path(value: &str) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        && path.starts_with("spec/validation")
        && path.extension().is_some_and(|extension| extension == "md")
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn host_request(request: &WorkflowRequest) -> WorkflowHostRequest {
    let boundary = serde_json::to_string(&Boundary {
        repository_id: &request.repository_id,
    })
    .unwrap_or_default();
    WorkflowHostRequest {
        protocol: HOST_PROTOCOL.to_owned(),
        operation: WorkflowOperation::StartOrResume,
        state_dir: request.state_dir.clone(),
        skill_root: request.skill_root.clone(),
        ix_flow_executable: request.ix_flow_executable.clone(),
        binding: WorkflowBinding {
            run_id: request.run_id.clone(),
            repository_id: request.repository.clone(),
            workflow: WORKFLOW.to_owned(),
            workflow_version: WORKFLOW_VERSION.to_owned(),
            decision_boundary: boundary,
            decision_owner: request.decision_owner.clone(),
        },
        choice: None,
    }
}

#[implements("FR-090-AC-4")]
fn present(
    request: &WorkflowRequest,
    run: &mut BoundRun,
) -> Result<WorkflowOutput, FeatureRiskRatingError> {
    let draft = requested_draft(request);
    let retained = run.items("rating_proposal")?.first().cloned();
    let replaced = match retained {
        Some(retained) if choice_made(run)? => {
            let inputs = changed_draft_members(&retained["draft"], &json!(draft));
            if !inputs.is_empty() {
                return Err(FeatureRiskRatingError::DecisionChanged { inputs });
            }
            None
        }
        retained => propose(request, run, &draft, retained)?,
    };
    if run.phase()? == "proposal_ready" {
        run.advance("decision_ready")?;
    }
    let presentation = run
        .items("rating_proposal")?
        .first()
        .cloned()
        .ok_or_else(|| invalid_request("rating proposal is missing after present"))?;
    Ok(WorkflowOutput::Proposal {
        presentation_sha256: proposal_digest(&presentation)?,
        presentation,
        replaced,
        snapshot: run.snapshot()?,
    })
}

fn requested_draft(request: &WorkflowRequest) -> RatingDraft {
    RatingDraft {
        rating_id: request.rating_id.clone().unwrap_or_default(),
        rating_path: request.rating_path.clone().unwrap_or_default(),
        rating: request.rating.unwrap_or(Rating::NotHighProcessRisk),
        rated_by: request.rated_by.clone().unwrap_or_default(),
        intended_use: request.intended_use.clone().unwrap_or_default(),
        fr_ids: request.fr_ids.clone().unwrap_or_default(),
        rationale: request.rationale.clone().unwrap_or_default(),
        assurance_activities: request.assurance_activities.clone().unwrap_or_default(),
    }
}

fn proposal_digest(proposal: &Value) -> Result<String, FeatureRiskRatingError> {
    presentation_host::digest(proposal).ok_or(FeatureRiskRatingError::Encoding)
}

/// Whether the person's choice is acknowledged, or the run has left the gate.
#[implements("FR-090-AC-4")]
fn choice_made(run: &BoundRun) -> Result<bool, FeatureRiskRatingError> {
    Ok(!matches!(
        run.phase()?,
        "capture" | "proposal_ready" | "decision_ready"
    ) || run.terminal_acknowledged("recorded")?
        || run.terminal_acknowledged("abandoned")?)
}

/// The draft members whose value differs, by their name in the request.
#[implements("FR-090-AC-4")]
fn changed_draft_members(retained: &Value, draft: &Value) -> Vec<&'static str> {
    [
        "rating_id",
        "rating_path",
        "rating",
        "rated_by",
        "intended_use",
        "fr_ids",
        "rationale",
        "assurance_activities",
    ]
    .into_iter()
    .filter(|name| retained[*name] != draft[*name])
    .collect()
}

/// Checks the draft and retains it with the unrated features, in place of an
/// earlier proposal that says something else.
#[implements("FR-090-AC-4")]
fn propose(
    request: &WorkflowRequest,
    run: &mut BoundRun,
    draft: &RatingDraft,
    retained: Option<Value>,
) -> Result<Option<Replaced>, FeatureRiskRatingError> {
    let repository = Path::new(&request.repository);
    let unrated = validation_unrated_features(repository, Path::new(&request.quire_executable))?;
    let allowed_signers = request.allowed_signers.as_deref().unwrap_or_default();
    validate_rated_by(&draft.rated_by, allowed_signers)?;
    if draft
        .fr_ids
        .iter()
        .any(|id| !unrated.iter().any(|feature| feature["id"] == *id))
    {
        return Err(invalid_request(
            "fr_ids must be selected from the validator's unrated features",
        ));
    }
    validate_rendered_rating(
        repository,
        Path::new(&request.quire_executable),
        &render_rating_document(&request.repository_id, draft),
    )?;
    let proposal = json!({
        "id": "proposal",
        "repository": request.repository,
        "unrated_features": unrated,
        "draft": draft,
        "draft_status": "draft, not accepted",
    });
    let inputs = retained.as_ref().map_or_else(Vec::new, |retained| {
        let mut inputs = changed_draft_members(&retained["draft"], &proposal["draft"]);
        if retained["unrated_features"] != proposal["unrated_features"] {
            inputs.push("unrated_features");
        }
        inputs
    });
    if retained.is_some() && inputs.is_empty() {
        return Ok(None);
    }
    let answers = json!({
        "repository": request.repository,
        "decision_owner": request.decision_owner,
        "fr_ids": draft.fr_ids.join(", "),
    });
    if run
        .items("rating_request")?
        .first()
        .is_none_or(|held| held["fr_ids"] != answers["fr_ids"])
    {
        run.record_answers("rating", &answers)?;
    }
    let Some(retained) = retained else {
        if run.phase()? == "capture" {
            run.advance("proposal_ready")?;
        }
        run.add_item("rating_proposal", &proposal)?;
        return Ok(None);
    };
    let presentation_sha256 = proposal_digest(&retained)?;
    run.update_item(
        "rating_proposal",
        "proposal",
        &presentation_host::replacement(&retained, &proposal, &presentation_sha256),
    )?;
    Ok(Some(Replaced {
        inputs,
        presentation_sha256,
    }))
}

#[implements("FR-090-AC-5")]
fn decide(
    request: &WorkflowRequest,
    mut run: BoundRun,
) -> Result<WorkflowOutput, FeatureRiskRatingError> {
    let proposal = run
        .items("rating_proposal")?
        .first()
        .cloned()
        .ok_or_else(|| invalid_request("rating proposal is missing; present first"))?;
    if !presentation_host::is_choice_on(&proposal, request.presentation_sha256.as_deref()) {
        return Err(FeatureRiskRatingError::PresentationOutdated);
    }
    let draft: RatingDraft = serde_json::from_value(proposal["draft"].clone())
        .map_err(|_| invalid_request("stored rating draft is malformed"))?;
    validate_decision_owner(&request.decision_owner, &draft.rated_by)?;

    let choice = match request.choice {
        Some(Choice::Accept) => DecisionChoice::Accept,
        Some(Choice::Reject) => DecisionChoice::Reject,
        None => return Err(invalid_request("decide requires choice")),
    };
    let positive_phase = if choice == DecisionChoice::Accept {
        "recorded"
    } else {
        "abandoned"
    };
    if !run.terminal_acknowledged(positive_phase)? {
        return Ok(WorkflowOutput::Waiting {
            snapshot: run.snapshot()?,
        });
    }
    let document = if choice == DecisionChoice::Accept {
        let accepted_ids = draft.fr_ids.as_slice();
        let proposed_ids: BTreeSet<&str> = proposal["unrated_features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|feature| feature["id"].as_str())
            .collect();
        if accepted_ids
            .iter()
            .any(|id| !proposed_ids.contains(id.as_str()))
        {
            return Err(invalid_request(
                "fr_ids must be selected from the presented unrated features",
            ));
        }
        let document = render_rating_document(&request.repository_id, &draft);
        let record = RatingDocument {
            path: draft.rating_path.clone(),
            commit_command: commit_command(&draft.rating_path),
            document,
        };
        let item = json!({
            "id": "outcome",
            "status": "draft, not accepted until signed commit verification",
            "document": record.document,
            "record_path": record.path,
            "commit_command": record.commit_command,
        });
        if run.items("rating_outcome")?.is_empty() {
            run.add_item("rating_outcome", &item)?;
        } else {
            let stored = &run.items("rating_outcome")?[0];
            if stored["document"] != record.document || stored["record_path"] != record.path {
                return Err(invalid_request(
                    "the acknowledged rating outcome cannot be changed",
                ));
            }
        }
        Some(record)
    } else {
        None
    };
    let result = run.decide(choice)?;
    let decision = match result.outcome {
        WorkflowHostOutcome::Decision { decision } => decision,
        WorkflowHostOutcome::Snapshot { .. } => {
            return Err(invalid_request(
                "the human gate returned no terminal decision",
            ));
        }
    };
    Ok(WorkflowOutput::Decision { decision, document })
}

/// The principals field of one allowed-signers line, delimited as OpenSSH
/// delimits it: the field ends at the first blank, unless a double quote comes
/// first, in which case the quote is dropped and the field runs to the matching
/// quote. `None` for a comment line or an unmatched quote.
fn principals_field(line: &str) -> Option<String> {
    const BLANK: [char; 3] = [' ', '\t', '\r'];
    let line = line.trim_start_matches(BLANK);
    if line.starts_with('#') {
        return None;
    }
    let Some(end) = line.find([' ', '\t', '\r', '"']) else {
        return Some(line.to_owned());
    };
    let (head, rest) = line.split_at(end);
    match rest.strip_prefix('"') {
        Some(quoted) => quoted
            .split_once('"')
            .map(|(inner, _)| format!("{head}{inner}")),
        None => Some(head.to_owned()),
    }
}

/// The principals an allowed-signers file names. Each field holds
/// comma-separated patterns; a negated pattern (`!`) names no one.
#[implements("FR-090-AC-3")]
fn allowed_signer_names(path: &str) -> Result<BTreeSet<String>, FeatureRiskRatingError> {
    let metadata = fs::metadata(path)
        .map_err(|error| invalid_request(format!("allowed_signers is unreadable: {error}")))?;
    if !metadata.is_file() || metadata.len() > MAX_DOCUMENT_BYTES {
        return Err(invalid_request(
            "allowed_signers must be a regular file within the size limit",
        ));
    }
    let bytes = fs::read(path)
        .map_err(|error| invalid_request(format!("allowed_signers is unreadable: {error}")))?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| invalid_request("allowed_signers is not UTF-8"))?;
    let mut names = BTreeSet::new();
    for principals in text.lines().filter_map(principals_field) {
        names.extend(
            principals
                .split(',')
                .filter(|principal| !principal.is_empty() && !principal.starts_with('!'))
                .map(str::to_owned),
        );
    }
    Ok(names)
}

fn validate_rated_by(rated_by: &str, allowed_signers: &str) -> Result<(), FeatureRiskRatingError> {
    if rated_by.trim().is_empty() || !allowed_signer_names(allowed_signers)?.contains(rated_by) {
        return Err(invalid_request(
            "rated_by is empty or is not a principal in allowed_signers",
        ));
    }
    Ok(())
}

#[implements("FR-090-AC-2")]
fn render_rating_document(repository_id: &str, draft: &RatingDraft) -> String {
    let relationship =
        |id: &str, kind: &str| format!("  - target: ix://{repository_id}/{id}\n    type: {kind}\n");
    let mut relationships = relationship(&draft.intended_use, "uses_intended_use");
    for fr_id in &draft.fr_ids {
        relationships.push_str(&relationship(fr_id, "rates_feature"));
    }
    let quoted = |value: &str| serde_json::to_string(value).unwrap_or_default();
    let id = &draft.rating_id;
    let title = format!("Feature risk rating {id} for {}", draft.intended_use);
    // `accepted` is what the signed commit of this document accepts; the
    // document is emitted only after the owner accepts at the human gate.
    format!(
        "---\nid: {id}\ntitle: {}\ntype: FeatureRiskRating\nscope: supplier\nrating: {}\nstatus: accepted\nrated_by: {}\nrelationships:\n{relationships}---\n\n# Feature risk rating {id}\n\n## Rationale\n\n{}\n\n## Assurance activities\n\n{}\n",
        quoted(&title),
        match draft.rating {
            Rating::HighProcessRisk => "high_process_risk",
            Rating::NotHighProcessRisk => "not_high_process_risk",
        },
        quoted(&draft.rated_by),
        draft.rationale,
        draft.assurance_activities,
    )
}

/// Runs the configured `quire validate` on the rendered rating, so a document
/// the `FeatureRiskRating` archetype refuses is never presented for acceptance.
#[implements("FR-090-AC-2")]
fn validate_rendered_rating(
    repository: &Path,
    quire_executable: &Path,
    document: &str,
) -> Result<(), FeatureRiskRatingError> {
    let unwritable = |error: std::io::Error| FeatureRiskRatingError::Validation {
        detail: format!("cannot write the draft for validation: {error}"),
    };
    let directory = tempfile::tempdir().map_err(unwritable)?;
    let path = directory.path().join("rating.md");
    fs::write(&path, document).map_err(unwritable)?;
    let result = run_quire(
        repository,
        quire_executable,
        &[
            OsStr::new("validate"),
            path.as_os_str(),
            OsStr::new("--scope"),
            repository.as_os_str(),
        ],
    )?;
    match result.status.code() {
        Some(0) => Ok(()),
        // quire's exit status for a document that fails validation.
        Some(3) => Err(invalid_request(format!(
            "the rating draft fails quire validate: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ))),
        _ => Err(FeatureRiskRatingError::Validation {
            detail: format!("quire validate exited {}", result.status),
        }),
    }
}

fn commit_command(path: &str) -> String {
    format!(
        "git add -- {} && git commit -S -m {} -m {}",
        shell_quote(path),
        shell_quote("Accept feature risk rating"),
        shell_quote("Signed-off-meaning: feature-risk-rating-accepted"),
    )
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn encode_workflow(output: WorkflowOutput) -> Result<Vec<u8>, FeatureRiskRatingError> {
    let mut bytes = serde_json::to_vec(&WorkflowResultLine {
        protocol: WORKFLOW_RESULT_PROTOCOL,
        output,
    })
    .map_err(|_| FeatureRiskRatingError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// What the ratings of a repository say together.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AcceptanceVerdict {
    AllAccepted,
    NotAccepted,
    /// Nothing below this folder is a rating.
    NoRating(PathBuf),
}

#[implements("FR-090-AC-7")]
pub(crate) fn execute_acceptance(
    bytes: &[u8],
) -> Result<(Vec<u8>, AcceptanceVerdict), FeatureRiskRatingError> {
    let request: AcceptanceRequest = serde_json::from_slice(bytes).map_err(|error| {
        FeatureRiskRatingError::AcceptanceRequest {
            detail: error.to_string(),
        }
    })?;
    if request.protocol != ACCEPTANCE_REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !request.allowed_signers.is_absolute()
    {
        return Err(FeatureRiskRatingError::AcceptanceRequest {
            detail: "protocol, repository or allowed_signers is invalid".to_owned(),
        });
    }
    let results = acceptance_results(&request.repository, &request.allowed_signers)?;
    let verdict = if results.is_empty() {
        AcceptanceVerdict::NoRating(request.repository.join(RATING_FOLDER))
    } else if results.iter().all(|result| result.status == "accepted") {
        AcceptanceVerdict::AllAccepted
    } else {
        AcceptanceVerdict::NotAccepted
    };
    let mut line = serde_json::to_vec(&AcceptanceResultLine {
        protocol: ACCEPTANCE_RESULT_PROTOCOL,
        results,
    })
    .map_err(|_| FeatureRiskRatingError::Encoding)?;
    line.push(b'\n');
    Ok((line, verdict))
}

#[implements("FR-097-AC-2", "FR-037-AC-27")]
fn acceptance_results(
    repository: &Path,
    allowed_signers: &Path,
) -> Result<Vec<RatingResult>, FeatureRiskRatingError> {
    let root =
        repository
            .canonicalize()
            .map_err(|error| FeatureRiskRatingError::AcceptanceRequest {
                detail: format!("repository is unavailable: {error}"),
            })?;
    if !root.is_dir() {
        return Err(FeatureRiskRatingError::AcceptanceRequest {
            detail: "repository is not a directory".to_owned(),
        });
    }
    // One snapshot of the trust source for the whole run: every rating is
    // verified against the private copy of what was captured here.
    let snapshot = signature_verify_host::capture_allowed_signers(
        &root,
        &signature_verify_host::AllowedSignersSource::File(allowed_signers.to_path_buf()),
    )
    .map_err(|failure| match failure {
        signature_verify_host::CaptureFailure::TemporaryFolder => {
            FeatureRiskRatingError::TemporaryFolder
        }
        signature_verify_host::CaptureFailure::Invalid
        | signature_verify_host::CaptureFailure::Git(_) => FeatureRiskRatingError::AllowedSigners,
    })?;
    let directory = root.join(RATING_FOLDER);
    let mut files = Vec::new();
    collect_rating_files(&directory, &root, &mut files, 0)?;
    files.sort();
    files
        .into_iter()
        .map(|file| match file {
            RatingFile::Rating(path) => evaluate_rating_file(&root, &path, &snapshot.path),
            RatingFile::Unreadable(path) => Ok(RatingResult {
                id: "unknown".to_owned(),
                path: path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned(),
                commit: None,
                status: "not_accepted",
                reason: Some("unreadable"),
                signing_time: None,
            }),
        })
        .collect()
}

/// A file below `spec/validation` that the acceptance has to answer for.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum RatingFile {
    /// A readable `FeatureRiskRating`.
    Rating(PathBuf),
    /// A file or link that can hold a rating and cannot be read.
    Unreadable(PathBuf),
}

/// Whether the document `bytes` is a rating; `None` when that cannot be read.
fn is_rating(bytes: &[u8]) -> Option<bool> {
    let text = std::str::from_utf8(bytes).ok()?;
    let Some(frontmatter) = frontmatter(text) else {
        return (!may_open_frontmatter(text)).then_some(false);
    };
    let data = parse_unambiguous_yaml_json(frontmatter.as_bytes())?;
    Some(data.get("type").and_then(Value::as_str) == Some("FeatureRiskRating"))
}

#[implements("FR-090-AC-6")]
fn collect_rating_files(
    directory: &Path,
    root: &Path,
    files: &mut Vec<RatingFile>,
    depth: usize,
) -> Result<(), FeatureRiskRatingError> {
    if depth > 12 {
        return Err(FeatureRiskRatingError::RatingFile {
            detail: "spec/validation nesting exceeds the limit".to_owned(),
        });
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(FeatureRiskRatingError::RatingFile {
                detail: error.to_string(),
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|error| FeatureRiskRatingError::RatingFile {
            detail: error.to_string(),
        })?;
        let path = entry.path();
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| FeatureRiskRatingError::RatingFile {
                detail: error.to_string(),
            })?;
        let named_as_document = path.extension().is_some_and(|extension| extension == "md");
        if metadata.file_type().is_symlink() {
            if named_as_document || !fs::metadata(&path).is_ok_and(|target| target.is_file()) {
                files.push(RatingFile::Unreadable(path));
            }
            continue;
        }
        if metadata.is_dir() {
            collect_rating_files(&path, root, files, depth + 1)?;
        } else if metadata.is_file() && named_as_document {
            if !path.starts_with(root) {
                return Err(FeatureRiskRatingError::RatingFile {
                    detail: "rating file escaped the repository".to_owned(),
                });
            }
            let metadata =
                fs::metadata(&path).map_err(|error| FeatureRiskRatingError::RatingFile {
                    detail: error.to_string(),
                })?;
            if metadata.len() > MAX_DOCUMENT_BYTES {
                files.push(RatingFile::Unreadable(path));
                continue;
            }
            let bytes = fs::read(&path).map_err(|error| FeatureRiskRatingError::RatingFile {
                detail: error.to_string(),
            })?;
            match is_rating(&bytes) {
                Some(true) => files.push(RatingFile::Rating(path)),
                Some(false) => {}
                None => files.push(RatingFile::Unreadable(path)),
            }
        }
    }
    Ok(())
}

#[implements("FR-090-AC-1")]
fn evaluate_rating_file(
    repository: &Path,
    path: &Path,
    allowed_signers: &Path,
) -> Result<RatingResult, FeatureRiskRatingError> {
    let relative =
        path.strip_prefix(repository)
            .map_err(|_| FeatureRiskRatingError::RatingFile {
                detail: "rating path is outside the repository".to_owned(),
            })?;
    let relative_text = relative.to_string_lossy().into_owned();
    let bytes = fs::read(path).map_err(|error| FeatureRiskRatingError::RatingFile {
        detail: error.to_string(),
    })?;
    let frontmatter = std::str::from_utf8(&bytes)
        .ok()
        .and_then(frontmatter)
        .and_then(|text| parse_unambiguous_yaml_json(text.as_bytes()));
    let id = frontmatter
        .as_ref()
        .and_then(|data| data.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let rated_by = frontmatter
        .as_ref()
        .and_then(|data| data.get("rated_by"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let rating_status = frontmatter
        .as_ref()
        .and_then(|data| data.get("status"))
        .and_then(Value::as_str);
    let mut claimed = None;
    let (commit, reason) = match latest_commit(repository, relative) {
        Ok(Some((commit, seconds))) => match path_is_dirty(repository, relative) {
            Err(_) => (Some(commit), Some("unverifiable")),
            Ok(true) => (Some(commit), Some("not_committed")),
            Ok(false) if rating_status != Some("accepted") => (
                Some(commit),
                Some(if rating_status == Some("proposed") {
                    "status_proposed"
                } else {
                    "status_not_accepted"
                }),
            ),
            Ok(false) if rated_by.as_deref().is_none_or(str::is_empty) => {
                (Some(commit), Some("unverifiable"))
            }
            Ok(false) => {
                claimed = ClaimedTime::of_commit(&seconds);
                let refused = verify_rating_commit(
                    repository,
                    &commit,
                    allowed_signers,
                    rated_by.as_deref().unwrap_or_default(),
                );
                let undated = claimed.is_none().then_some("unverifiable");
                (Some(commit), refused.or(undated))
            }
        },
        Ok(None) => (None, Some("not_committed")),
        Err(_) => (None, Some("unverifiable")),
    };
    let status = if reason.is_none() {
        "accepted"
    } else {
        "not_accepted"
    };
    Ok(RatingResult {
        id,
        path: relative_text,
        commit,
        status,
        reason,
        signing_time: claimed.filter(|_| reason.is_none()),
    })
}

/// The last commit that changed `path`: its id and its committer date in Unix
/// seconds.
fn latest_commit(repository: &Path, path: &Path) -> Result<Option<(String, String)>, ProcessError> {
    let (git, path_env) = signature_verify_host::resolve_program("git")?;
    let path_arg = path.as_os_str();
    let args = [
        OsStr::new("log"),
        OsStr::new("-1"),
        OsStr::new("--no-show-signature"),
        OsStr::new("--format=%H %ct"),
        OsStr::new("HEAD"),
        OsStr::new("--"),
        path_arg,
    ];
    let environment = [(OsStr::new("PATH"), path_env.as_os_str())];
    let removed: Vec<&OsStr> = REMOVED_ENVIRONMENT.iter().map(OsStr::new).collect();
    let result = process_host::watched(
        "git log",
        &[0],
        process_host::run_configured(
            git.as_os_str(),
            &args,
            Some(repository),
            &environment,
            &removed,
            ProcessLimits {
                timeout: PROCESS_TIMEOUT,
                max_output_bytes: MAX_OUTPUT_BYTES,
            },
        ),
    )?;
    if !result.status.success() {
        return Err(ProcessError::Observation {
            detail: format!("git log exited {}", result.status),
        });
    }
    let commit = std::str::from_utf8(&result.stdout)
        .ok()
        .map_or_default(str::trim);
    Ok(commit
        .split_once(' ')
        .map(|(id, seconds)| (id.to_owned(), seconds.to_owned())))
}

fn path_is_dirty(repository: &Path, path: &Path) -> Result<bool, ProcessError> {
    let (git, path_env) = signature_verify_host::resolve_program("git")?;
    let args = [
        OsStr::new("status"),
        OsStr::new("--porcelain"),
        OsStr::new("--"),
        path.as_os_str(),
    ];
    let environment = [(OsStr::new("PATH"), path_env.as_os_str())];
    let removed: Vec<&OsStr> = REMOVED_ENVIRONMENT.iter().map(OsStr::new).collect();
    let result = process_host::watched(
        "git status",
        &[0],
        process_host::run_configured(
            git.as_os_str(),
            &args,
            Some(repository),
            &environment,
            &removed,
            ProcessLimits {
                timeout: PROCESS_TIMEOUT,
                max_output_bytes: MAX_OUTPUT_BYTES,
            },
        ),
    )?;
    if !result.status.success() {
        return Err(ProcessError::Observation {
            detail: format!("git status exited {}", result.status),
        });
    }
    Ok(!result.stdout.is_empty())
}

fn verify_rating_commit(
    repository: &Path,
    revision: &str,
    allowed_signers: &Path,
    rated_by: &str,
) -> Option<&'static str> {
    let Ok(executable) = std::env::current_exe() else {
        return Some("unverifiable");
    };
    verify_rating_commit_with_executable(
        repository,
        revision,
        allowed_signers,
        rated_by,
        &executable,
    )
}

fn verify_rating_commit_with_executable(
    repository: &Path,
    revision: &str,
    allowed_signers: &Path,
    rated_by: &str,
    executable: &Path,
) -> Option<&'static str> {
    verify_rating_commit_with_executable_and_timeout(
        repository,
        revision,
        allowed_signers,
        rated_by,
        executable,
        PROCESS_TIMEOUT,
    )
}

#[implements("FR-097-AC-17")]
fn verify_rating_commit_with_executable_and_timeout(
    repository: &Path,
    revision: &str,
    allowed_signers: &Path,
    rated_by: &str,
    executable: &Path,
    timeout: Duration,
) -> Option<&'static str> {
    let request = json!({
        "protocol": SIGNATURE_REQUEST_PROTOCOL,
        "repository": repository,
        "revision": revision,
        "kind": "commit",
        "allowed_signers": allowed_signers,
        "approval_kind": "risk_rating",
    });
    let Ok(bytes) = serde_json::to_vec(&request) else {
        return Some("unverifiable");
    };
    let Ok(directory) = tempfile::tempdir() else {
        return Some("unverifiable");
    };
    let request_path = directory.path().join("signature-request.json");
    if fs::write(&request_path, bytes).is_err() {
        return Some("unverifiable");
    }
    let args = [
        OsString::from("signature-verify"),
        OsString::from("--request"),
        OsString::from("-"),
    ];
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let Ok(request_file) = fs::File::open(&request_path) else {
        return Some("unverifiable");
    };
    let path_env = std::env::var_os("PATH").unwrap_or_default();
    let environment = [(OsStr::new("PATH"), path_env.as_os_str())];
    let removed: Vec<&OsStr> = REMOVED_ENVIRONMENT.iter().map(OsStr::new).collect();
    let Ok(result) = process_host::watched(
        "engineering-assurance signature verification",
        &[0],
        process_host::run_configured_stdin(
            executable.as_os_str(),
            &args,
            Some(repository),
            &environment,
            &removed,
            request_file,
            ProcessLimits {
                timeout,
                max_output_bytes: MAX_OUTPUT_BYTES,
            },
        ),
    ) else {
        return Some("unverifiable");
    };
    if !result.status.success() {
        return Some("unverifiable");
    }
    let value: Value = match serde_json::from_slice(&result.stdout) {
        Ok(value) => value,
        Err(_) => return Some("unverifiable"),
    };
    classify_signature_response(&value, rated_by)
}

#[implements("FR-097-AC-16")]
fn classify_signature_response(value: &Value, rated_by: &str) -> Option<&'static str> {
    if value.get("protocol").and_then(Value::as_str) != Some(SIGNATURE_RESULT_PROTOCOL)
        || value.get("kind").and_then(Value::as_str) != Some("commit")
    {
        return Some("unverifiable");
    }
    match value.get("status").and_then(Value::as_str) {
        Some("unsigned") => return Some("unsigned"),
        Some("signed_bad") => return Some("signature_bad"),
        Some("signed_untrusted") => return Some("signer_unmapped"),
        Some("signed_valid") => {}
        // A status FR-097 adds is its own reason; any other is refused as
        // unverifiable.
        status => {
            return Some(
                SignatureGrade::ALL
                    .into_iter()
                    .map(SignatureGrade::as_str)
                    .find(|name| Some(*name) == status)
                    .unwrap_or("unverifiable"),
            );
        }
    }
    let Some(signer) = value.get("signer") else {
        return Some("unverifiable");
    };
    match signer.get("mapping").and_then(Value::as_str) {
        Some("mapped") => {}
        Some("unmapped") => return Some("signer_unmapped"),
        _ => return Some("unverifiable"),
    }
    let Some(principal) = signer.get("principal").and_then(Value::as_str) else {
        return Some("unverifiable");
    };
    if principal != rated_by {
        return Some("principal_mismatch");
    }
    let Some(meaning) = value.get("signed_off_meaning") else {
        return Some("unverifiable");
    };
    if meaning.get("presence").and_then(Value::as_str) != Some("present") {
        return Some("meaning_missing");
    }
    let Some(values) = meaning.get("values").and_then(Value::as_array) else {
        return Some("unverifiable");
    };
    if !values
        .iter()
        .any(|value| value.as_str() == Some(ACCEPTANCE_MEANING))
    {
        return Some("meaning_missing");
    }
    None
}

/// The members of the `quire relations --json` report this command reads.
/// Quire owns the format, so members it reports beyond these are ignored.
#[derive(Deserialize)]
struct RelationReport {
    relations: Vec<RelationSection>,
}

#[derive(Deserialize)]
struct RelationSection {
    name: String,
    rows: Vec<RelationRow>,
}

#[derive(Deserialize)]
struct RelationRow {
    document: RelationDocument,
    state: RelationState,
}

#[derive(Deserialize)]
struct RelationDocument {
    id: String,
    path: String,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum RelationState {
    Covered,
    Uncovered,
}

fn run_quire(
    repository: &Path,
    quire_executable: &Path,
    arguments: &[&OsStr],
) -> Result<CompletedProcess, FeatureRiskRatingError> {
    let metadata =
        fs::metadata(quire_executable).map_err(|error| FeatureRiskRatingError::Validation {
            detail: format!("quire executable is unavailable: {error}"),
        })?;
    if !metadata.is_file() {
        return Err(FeatureRiskRatingError::Validation {
            detail: "quire_executable is not a regular file".to_owned(),
        });
    }
    let path_env = std::env::var_os("PATH").unwrap_or_default();
    let environment = [(OsStr::new("PATH"), path_env.as_os_str())];
    let removed: Vec<&OsStr> = REMOVED_ENVIRONMENT.iter().map(OsStr::new).collect();
    process_host::watched(
        "quire",
        &[0],
        process_host::run_configured(
            quire_executable.as_os_str(),
            arguments,
            Some(repository),
            &environment,
            &removed,
            ProcessLimits {
                timeout: PROCESS_TIMEOUT,
                max_output_bytes: MAX_OUTPUT_BYTES,
            },
        ),
    )
    .map_err(|error| FeatureRiskRatingError::Validation {
        detail: error.to_string(),
    })
}

/// The FRs that no `FeatureRiskRating` rates. This is a corpus-level relation, so
/// it is read from `quire relations`; per-document validation never reports it.
#[implements("FR-014-AC-3")]
fn validation_unrated_features(
    repository: &Path,
    quire_executable: &Path,
) -> Result<Vec<Value>, FeatureRiskRatingError> {
    let result = run_quire(
        repository,
        quire_executable,
        &[
            OsStr::new("relations"),
            OsStr::new("--scope"),
            repository.as_os_str(),
            OsStr::new("--relation"),
            OsStr::new(RATING_RELATION),
            OsStr::new("--json"),
        ],
    )?;
    if !result.status.success() {
        return Err(FeatureRiskRatingError::Validation {
            detail: format!("quire relations exited {}", result.status),
        });
    }
    let report: RelationReport = serde_json::from_slice(&result.stdout).map_err(|error| {
        FeatureRiskRatingError::Validation {
            detail: format!("quire relations output is malformed: {error}"),
        }
    })?;
    let relation = report
        .relations
        .into_iter()
        .find(|relation| relation.name == RATING_RELATION)
        .ok_or_else(|| FeatureRiskRatingError::Validation {
            detail: format!("quire relations did not report {RATING_RELATION}"),
        })?;
    Ok(relation
        .rows
        .into_iter()
        .filter(|row| row.state == RelationState::Uncovered)
        .map(|row| json!({"id": row.document.id, "path": row.document.path}))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ix_trace_rs::trace;
    use serde_json::json;

    use super::{
        ACCEPTANCE_MEANING, Rating, RatingDraft, SIGNATURE_RESULT_PROTOCOL,
        WORKFLOW_REQUEST_PROTOCOL, WorkflowRequest, classify_signature_response, frontmatter,
        host_request, parse_unambiguous_yaml_json, render_rating_document, valid_rating_path,
        validate_decision_owner, validate_rated_by, validate_rendered_rating,
        validate_workflow_request, validation_unrated_features,
        verify_rating_commit_with_executable, verify_rating_commit_with_executable_and_timeout,
    };

    const ACTIVITIES: &str =
        "| Activity | Acceptance criterion |\n|---|---|\n| Review | FR-001-AC-1 |";

    #[test]
    /// `decide` cannot retarget a presented rating: the repository id is part of
    /// the run binding, which ix-flow resume compares in full.
    #[trace("FR-014-AC-3")]
    fn a_different_repository_id_is_a_different_run_binding() {
        let binding = |repository_id: &str| {
            let mut request = present_request("alice@example.test", "IU-001", ACTIVITIES);
            request["repository_id"] = json!(repository_id);
            let request: WorkflowRequest =
                serde_json::from_value(request).expect("workflow request");
            host_request(&request).binding
        };

        assert_eq!(binding("agent-ix/example"), binding("agent-ix/example"));
        assert_ne!(binding("agent-ix/example"), binding("agent-ix/other"));
    }

    fn present_request(owner: &str, intended_use: &str, activities: &str) -> serde_json::Value {
        json!({
            "protocol": WORKFLOW_REQUEST_PROTOCOL,
            "operation": "present",
            "state_dir": "/tmp/flow-state",
            "skill_root": "/tmp/skill",
            "ix_flow_executable": "ix-flow",
            "run_id": "rating-1",
            "decision_owner": owner,
            "repository": "/tmp/repository",
            "repository_id": "agent-ix/engineering-assurance",
            "quire_executable": "/usr/bin/quire",
            "allowed_signers": "/tmp/allowed_signers",
            "rating_id": "FRR-001",
            "rating_path": "spec/validation/FRR-001.md",
            "rating": "high_process_risk",
            "rated_by": "alice@example.test",
            "intended_use": intended_use,
            "fr_ids": ["FR-001"],
            "rationale": "test rationale",
            "assurance_activities": activities
        })
    }

    fn valid_response() -> serde_json::Value {
        json!({
            "protocol": SIGNATURE_RESULT_PROTOCOL,
            "kind": "commit",
            "status": "signed_valid",
            "signer": {"mapping": "mapped", "principal": "alice@example.test"},
            "signed_off_meaning": {
                "presence": "present",
                "values": [ACCEPTANCE_MEANING]
            }
        })
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 AC-1: the mapped signed commit is accepted.
    #[trace("FR-036-AC-1", "FR-037-AC-1", "FR-037-AC-5")]
    fn mapped_signed_commit_with_acceptance_meaning_is_accepted() {
        assert_eq!(
            classify_signature_response(&valid_response(), "alice@example.test"),
            None
        );
    }

    #[test]
    #[trace("FR-097-AC-16")]
    fn every_grade_is_its_own_not_accepted_reason() {
        for grade in engineering_assurance::signature_grade::SignatureGrade::ALL {
            let mut response = valid_response();
            response["status"] = json!(grade.as_str());
            assert_eq!(
                classify_signature_response(&response, "alice@example.test"),
                Some(grade.as_str())
            );
        }
        let mut response = valid_response();
        response["status"] = json!("a_status_no_release_writes");
        assert_eq!(
            classify_signature_response(&response, "alice@example.test"),
            Some("unverifiable")
        );
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 AC-2: unsigned signatures are refused.
    #[trace("FR-036-AC-2", "FR-037-AC-7")]
    fn unsigned_commit_has_the_unsigned_reason() {
        let mut response = valid_response();
        response["status"] = json!("unsigned");
        assert_eq!(
            classify_signature_response(&response, "alice@example.test"),
            Some("unsigned")
        );
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027: bad signatures are refused.
    #[trace("FR-036-AC-3", "FR-037-AC-7")]
    fn invalid_signature_has_the_signature_bad_reason() {
        let mut response = valid_response();
        response["status"] = json!("signed_bad");
        assert_eq!(
            classify_signature_response(&response, "alice@example.test"),
            Some("signature_bad")
        );
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 AC-3: unmapped signatures are refused.
    #[trace("FR-036-AC-3", "FR-037-AC-2")]
    fn unmapped_signer_has_the_signer_unmapped_reason() {
        let mut response = valid_response();
        response["signer"]["mapping"] = json!("unmapped");
        assert_eq!(
            classify_signature_response(&response, "alice@example.test"),
            Some("signer_unmapped")
        );
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 AC-4: a different mapped principal is refused.
    #[trace("FR-037-AC-4")]
    fn different_mapped_principal_has_the_principal_mismatch_reason() {
        let mut response = valid_response();
        response["signer"]["principal"] = json!("bob@example.test");
        assert_eq!(
            classify_signature_response(&response, "alice@example.test"),
            Some("principal_mismatch")
        );
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 AC-5: absent meaning is refused.
    #[trace("FR-037-AC-6")]
    fn missing_acceptance_meaning_has_the_meaning_missing_reason() {
        let mut response = valid_response();
        response["signed_off_meaning"]["presence"] = json!("missing");
        assert_eq!(
            classify_signature_response(&response, "alice@example.test"),
            Some("meaning_missing")
        );
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027: malformed verifier output fails closed.
    #[trace("FR-014-AC-3", "FR-019-AC-3")]
    fn malformed_verifier_response_is_unverifiable() {
        let mut wrong_protocol = valid_response();
        wrong_protocol["protocol"] = json!("engineering-assurance.signature-verify-result/v2");
        let mut missing_status = valid_response();
        missing_status
            .as_object_mut()
            .expect("object")
            .remove("status");
        let mut malformed_signer = valid_response();
        malformed_signer["signer"]["principal"] = json!(null);

        for response in [json!({}), wrong_protocol, missing_status, malformed_signer] {
            assert_eq!(
                classify_signature_response(&response, "alice@example.test"),
                Some("unverifiable"),
                "response must fail closed: {response}"
            );
        }
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027: rating paths are constrained to validation records.
    #[trace("FR-014-AC-3")]
    fn rating_paths_are_confined_to_validation_markdown() {
        assert!(valid_rating_path("spec/validation/FRR-001.md"));
        assert!(!valid_rating_path("spec/functional/FRR-001.md"));
        assert!(!valid_rating_path("spec/validation/../FRR-001.md"));
        assert!(!valid_rating_path("/spec/validation/FRR-001.md"));
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027: workflow requires a mapped human principal.
    #[trace("FR-014-AC-3")]
    fn workflow_rejects_empty_and_unmapped_rated_by_values() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("allowed_signers");
        std::fs::write(&path, "alice@example.test ssh-ed25519 AAAA\n").expect("allowed signers");
        let allowed_signers = path.to_string_lossy();
        assert!(validate_rated_by("", &allowed_signers).is_err());
        assert!(validate_rated_by("bob@example.test", &allowed_signers).is_err());
        assert!(validate_rated_by("alice@example.test", &allowed_signers).is_ok());
    }

    #[test]
    /// The principals field is read as OpenSSH reads it: it may be quoted to
    /// hold a name with spaces, and it holds comma-separated patterns.
    #[trace("FR-090-AC-3")]
    fn rated_by_matches_the_principals_openssh_reads_from_a_line() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("allowed_signers");
        std::fs::write(
            &path,
            concat!(
                "# \"Comment Person\" ssh-ed25519 AAAA\n",
                "\"Jane Doe\" namespaces=\"git\" ssh-ed25519 AAAA\n",
                "  \"John Roe,jroe@example.test\"\tssh-ed25519 AAAA\n",
                "alice@example.test namespaces=\"git\" ssh-ed25519 AAAA\n",
                "Ann\" Example\" ssh-ed25519 AAAA\n",
                "team@example.test,!former@example.test ssh-ed25519 AAAA\n",
                "\"Unclosed Name ssh-ed25519 AAAA\n",
            ),
        )
        .expect("allowed signers");
        let allowed_signers = path.to_string_lossy();

        for named in [
            "Jane Doe",
            "John Roe",
            "jroe@example.test",
            "alice@example.test",
            "Ann Example",
            "team@example.test",
        ] {
            assert!(
                validate_rated_by(named, &allowed_signers).is_ok(),
                "{named} is a principal"
            );
        }
        for not_named in [
            "Jane",
            "\"Jane",
            "\"Jane Doe\"",
            "Doe\"",
            "Comment Person",
            "!former@example.test",
            "former@example.test",
            "Unclosed",
            "Unclosed Name",
        ] {
            assert!(
                validate_rated_by(not_named, &allowed_signers).is_err(),
                "{not_named} is not a principal"
            );
        }
    }

    #[test]
    /// PLAT-1448 FR‑021 / FR‑027: the human gate owner must be the rated signer.
    #[trace("FR-014-AC-3")]
    fn workflow_rejects_decision_owner_different_from_rated_by() {
        let request: WorkflowRequest =
            serde_json::from_value(present_request("bob@example.test", "IU-001", ACTIVITIES))
                .expect("workflow request");

        let error = validate_workflow_request(&request).expect_err("owner mismatch refused");
        assert!(error.to_string().contains("decision_owner must equal"));
        assert!(validate_decision_owner("bob@example.test", "alice@example.test").is_err());
        assert!(validate_decision_owner("alice@example.test", "alice@example.test").is_ok());
    }

    /// A stand-in `quire` that answers only `quire relations`, as quire 0.53.5
    /// does: the report on stdout, and nothing for any other subcommand.
    #[cfg(unix)]
    fn quire_reporting(directory: &std::path::Path, report: &serde_json::Value) -> PathBuf {
        make_verifier(
            directory,
            "quire",
            &format!("#!/bin/sh\n[ \"$1\" = relations ] || exit 0\nprintf '%s\\n' '{report}'\n"),
        )
    }

    #[cfg(unix)]
    #[test]
    /// PLAT-1448 FR‑021 / FR‑027: report only the validator's unrated features.
    #[trace("FR-014-AC-3")]
    fn workflow_uses_exactly_the_validator_unrated_feature_list() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let row = |id: &str, state: &str| {
            json!({
                "document": {"id": id, "path": format!("spec/functional/{id}.md")},
                "state": state,
            })
        };
        let quire = quire_reporting(
            directory.path(),
            &json!({"relations": [{
                "name": "fr-has-risk-rating",
                "rows": [
                    row("FR-001", "uncovered"),
                    row("FR-002", "covered"),
                    row("FR-003", "uncovered"),
                ],
            }]}),
        );

        let features =
            validation_unrated_features(directory.path(), &quire).expect("report parses");
        assert_eq!(
            features,
            vec![
                json!({"id": "FR-001", "path": "spec/functional/FR-001.md"}),
                json!({"id": "FR-003", "path": "spec/functional/FR-003.md"}),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    /// A report without the rating relation is refused, never read as "all rated".
    #[trace("FR-014-AC-3")]
    fn quire_report_without_the_rating_relation_is_refused() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let quire = quire_reporting(directory.path(), &json!({"relations": []}));

        let error = validation_unrated_features(directory.path(), &quire)
            .expect_err("missing relation refused");
        assert_eq!(error.code(), "feature_risk_rating_validation_failed");
    }

    #[test]
    /// The emitted document is a complete supplier rating with status accepted.
    #[trace("FR-090-AC-2")]
    fn emitted_rating_document_is_an_accepted_supplier_rating() {
        let document = render_rating_document(
            "agent-ix/example",
            &RatingDraft {
                rating_id: "FRR-007".to_owned(),
                rating_path: "spec/validation/FRR-007.md".to_owned(),
                rating: Rating::HighProcessRisk,
                rated_by: "alice@example.test".to_owned(),
                intended_use: "IU-001".to_owned(),
                fr_ids: vec!["FR-001".to_owned()],
                rationale: "Keep the literal {id} text.".to_owned(),
                assurance_activities: ACTIVITIES.to_owned(),
            },
        );

        let data = frontmatter(&document)
            .and_then(|text| parse_unambiguous_yaml_json(text.as_bytes()))
            .expect("document frontmatter");
        assert_eq!(
            data,
            json!({
                "id": "FRR-007",
                "title": "Feature risk rating FRR-007 for IU-001",
                "type": "FeatureRiskRating",
                "scope": "supplier",
                "rating": "high_process_risk",
                "status": "accepted",
                "rated_by": "alice@example.test",
                "relationships": [
                    {"target": "ix://agent-ix/example/IU-001", "type": "uses_intended_use"},
                    {"target": "ix://agent-ix/example/FR-001", "type": "rates_feature"},
                ],
            })
        );
        assert!(document.contains("Keep the literal {id} text."));
        assert!(document.ends_with(&format!("## Assurance activities\n\n{ACTIVITIES}\n")));
    }

    #[test]
    /// A name with spaces, or with YAML syntax in it, is emitted as one string.
    #[trace("FR-090-AC-3")]
    fn emitted_rated_by_with_spaces_reads_back_unchanged() {
        for rated_by in ["Jane Doe", "Jane \"JD\" Doe: reviewer #1"] {
            let document = render_rating_document(
                "agent-ix/example",
                &RatingDraft {
                    rating_id: "FRR-007".to_owned(),
                    rating_path: "spec/validation/FRR-007.md".to_owned(),
                    rating: Rating::HighProcessRisk,
                    rated_by: rated_by.to_owned(),
                    intended_use: "IU-001".to_owned(),
                    fr_ids: vec!["FR-001".to_owned()],
                    rationale: "test rationale".to_owned(),
                    assurance_activities: ACTIVITIES.to_owned(),
                },
            );

            let data = frontmatter(&document)
                .and_then(|text| parse_unambiguous_yaml_json(text.as_bytes()))
                .expect("document frontmatter");
            assert_eq!(data["rated_by"], json!(rated_by));
        }
    }

    #[test]
    /// An intended use that is not an `IntendedUse` id is refused at `present`.
    #[trace("FR-014-AC-3")]
    fn present_refuses_an_intended_use_that_is_not_an_identifier() {
        let request = |intended_use: &str| -> WorkflowRequest {
            serde_json::from_value(present_request(
                "alice@example.test",
                intended_use,
                ACTIVITIES,
            ))
            .expect("workflow request")
        };

        validate_workflow_request(&request("IU-001")).expect("complete request");
        let error = validate_workflow_request(&request("release review"))
            .expect_err("free-text intended use refused");
        assert!(error.to_string().contains("intended_use"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    /// The draft is what `quire validate` sees, and its refusal refuses the draft.
    #[trace("FR-090-AC-2")]
    fn draft_that_quire_validate_refuses_is_not_presented() {
        let directory = tempfile::tempdir().expect("temporary directory");
        // Passes only a file holding the given document; exit 3 is quire's
        // "document failed validation".
        let quire = make_verifier(
            directory.path(),
            "quire",
            "#!/bin/sh\n[ \"$1\" = validate ] || exit 64\ngrep -q '^good$' \"$2\" && exit 0\necho 'required table is missing' >&2\nexit 3\n",
        );

        validate_rendered_rating(directory.path(), &quire, "good\n").expect("valid draft");
        let error = validate_rendered_rating(directory.path(), &quire, "bad\n")
            .expect_err("invalid draft refused");
        assert_eq!(error.code(), "feature_risk_rating_request_invalid");
        assert!(
            error.to_string().contains("required table is missing"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    /// A failing or silent quire is an error, never "all rated" or "valid".
    #[trace("FR-014-AC-3")]
    fn quire_that_fails_or_prints_nothing_is_refused() {
        for script in ["#!/bin/sh\nexit 2\n", "#!/bin/sh\nexit 0\n"] {
            let directory = tempfile::tempdir().expect("temporary directory");
            let quire = make_verifier(directory.path(), "quire", script);

            let error = validation_unrated_features(directory.path(), &quire)
                .expect_err("unusable report refused");
            assert_eq!(error.code(), "feature_risk_rating_validation_failed");
        }
        let directory = tempfile::tempdir().expect("temporary directory");
        let quire = make_verifier(directory.path(), "quire", "#!/bin/sh\nexit 2\n");
        let error = validate_rendered_rating(directory.path(), &quire, "draft")
            .expect_err("validator failure refused");
        assert_eq!(error.code(), "feature_risk_rating_validation_failed");
    }

    #[cfg(unix)]
    fn make_verifier(directory: &std::path::Path, name: &str, script: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let executable = directory.join(name);
        std::fs::write(&executable, script).expect("verifier fixture");
        let mut permissions = std::fs::metadata(&executable)
            .expect("verifier metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&executable, permissions).expect("verifier executable");
        executable
    }

    #[cfg(unix)]
    fn process_fixture() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let repository = directory.path().join("repository");
        let allowed_signers = directory.path().join("allowed_signers");
        std::fs::create_dir(&repository).expect("repository directory");
        std::fs::write(&allowed_signers, "alice@example.test ssh-ed25519 AAAA\n")
            .expect("allowed-signers fixture");
        (directory, repository, allowed_signers)
    }

    #[cfg(unix)]
    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 process-start obligation: an unavailable verifier fails closed.
    #[trace("FR-019-AC-3", "FR-036-AC-5")]
    fn unavailable_verifier_process_is_unverifiable() {
        let (directory, repository, allowed_signers) = process_fixture();
        let executable = directory.path().join("missing-verifier");
        assert_eq!(
            verify_rating_commit_with_executable(
                &repository,
                "deadbeef",
                &allowed_signers,
                "alice@example.test",
                &executable,
            ),
            Some("unverifiable")
        );
    }

    #[cfg(unix)]
    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 timeout obligation: a timed-out verifier fails closed.
    #[trace("FR-019-AC-3")]
    fn verifier_timeout_is_unverifiable() {
        use std::time::Duration;

        let (directory, repository, allowed_signers) = process_fixture();
        let executable =
            make_verifier(directory.path(), "timeout-verifier", "#!/bin/sh\nsleep 1\n");
        assert_eq!(
            verify_rating_commit_with_executable_and_timeout(
                &repository,
                "deadbeef",
                &allowed_signers,
                "alice@example.test",
                &executable,
                Duration::from_millis(250),
            ),
            Some("unverifiable")
        );
    }

    #[cfg(unix)]
    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 failed-process obligation: a non-zero verifier exit fails closed.
    #[trace("FR-019-AC-3")]
    fn verifier_nonzero_exit_is_unverifiable() {
        let (directory, repository, allowed_signers) = process_fixture();
        let executable =
            make_verifier(directory.path(), "failing-verifier", "#!/bin/sh\nexit 17\n");
        assert_eq!(
            verify_rating_commit_with_executable(
                &repository,
                "deadbeef",
                &allowed_signers,
                "alice@example.test",
                &executable,
            ),
            Some("unverifiable")
        );
    }

    #[cfg(unix)]
    #[test]
    /// PLAT-1448 FR‑021 / FR‑027 malformed-output obligation: invalid stdout fails closed.
    #[trace("FR-014-AC-3", "FR-019-AC-3")]
    fn malformed_verifier_stdout_is_unverifiable() {
        let (directory, repository, allowed_signers) = process_fixture();
        let executable = make_verifier(
            directory.path(),
            "malformed-verifier",
            "#!/bin/sh\nprintf '%s\\n' not-json\n",
        );
        assert_eq!(
            verify_rating_commit_with_executable(
                &repository,
                "deadbeef",
                &allowed_signers,
                "alice@example.test",
                &executable,
            ),
            Some("unverifiable")
        );
    }
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, failing_program, take_reports};

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_git_run_of_the_rating_check_shows_gits_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        broken_repository(directory.path());
        assert!(latest_commit(directory.path(), Path::new("rating.md")).is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
        assert!(path_is_dirty(directory.path(), Path::new("rating.md")).is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
    }
    #[trace("FR-120-AC-4")]
    #[test]
    fn a_failed_quire_run_of_the_rating_check_shows_quires_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        let quire = failing_program(directory.path());
        assert!(validation_unrated_features(directory.path(), &quire).is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-program-reason"), "{reports}");
    }
}
