// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `release-decision` command (FR-048).
//!
//! The command gathers what a named person needs to decide one release, holds
//! the run at the `hitl` gate of the `release-decision` workflow, and records
//! the person's explicit `release` or `reject`. It reads the baseline commit from git
//! objects and the evidence status, SOUP report, anomaly report, risk management
//! files and snapshot from supplied files; it computes none of them and judges
//! no risk. It creates no commit and no tag,
//! signs nothing and pushes nothing: the `release` outcome is the Release
//! document, its path and the tag message for the person to commit and sign.

use std::{io::Read, path::Path};

use engineering_assurance::{
    approval_tag::is_meaning,
    approval_verify::{RECORD_DIGEST_TRAILER, RECORD_ID_TRAILER},
    onboarding::frontmatter_type,
    release::{SbomArtifact, is_repository_path},
    signature_verify::MEANING_TOKEN,
    workflow::{
        DecisionChoice, DecisionEvent, REQUEST_PROTOCOL as HOST_PROTOCOL, WorkflowBinding,
        WorkflowHostOutcome, WorkflowHostRequest, WorkflowHostResult, WorkflowOperation,
        WorkflowSnapshot,
    },
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::presentation_host::{self, Replaced};
use crate::release_host::{commit_of, path_exists_at};
use crate::workflow_host::{self, BoundRun, WorkflowHostError};

const REQUEST_PROTOCOL: &str = "engineering-assurance.release-decision-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.release-decision-result/v1";
const WORKFLOW: &str = "release-decision";
const WORKFLOW_VERSION: &str = "0.1.0";
/// The one bound on every supplied input file and on the printed presentation.
pub(crate) const INPUT_LIMIT_BYTES: u64 = 8 * 1024 * 1024;
const PRESENTATION_LIMIT: usize = 8 * 1024 * 1024;
/// The room an ix-flow answer needs beyond the presentation it carries.
const ANSWER_HEADROOM_BYTES: usize = 64 * 1024;
const _: () = assert!(
    PRESENTATION_LIMIT + ANSWER_HEADROOM_BYTES <= crate::workflow_host::MAX_HOST_OUTPUT_BYTES
);
const NOT_PROVIDED: &str = "not provided";
/// The frontmatter `type` of the overall residual-risk evaluation and of the
/// risk management review, as `spec-objects-safety` declares them.
const OVERALL_EVALUATION_TYPE: &str = "overall_residual_risk_evaluation";
const REVIEW_TYPE: &str = "risk_management_review";
/// The largest supplied file read.
const MAX_INPUT_BYTES: u64 = INPUT_LIMIT_BYTES;
/// The largest presentation as ix-flow prints it. ix-flow pretty-prints its
/// answers, and every answer carries the run's items (and the add-item event)
/// at some depth, while the host reads at most 16 MiB of an answer. A larger
/// item would leave a run no command can read again.
pub(crate) const MAX_PRESENTATION_BYTES: usize = PRESENTATION_LIMIT;
/// The closed Evidence Status vocabulary of `ix://agent-ix/quoin/FR-115`.
const EVIDENCE_STATUSES: [&str; 5] = [
    "bound",
    "stale",
    "suspect",
    "undischarged",
    "no run evidence",
];

#[derive(Debug, Error)]
pub(crate) enum ReleaseDecisionError {
    #[error("invalid release-decision request: {detail}")]
    Request { detail: String },
    #[error("{0}")]
    Workflow(#[from] WorkflowHostError),
    #[error("release input {file} is unreadable: {detail}")]
    InputUnreadable { file: String, detail: String },
    #[error("the baseline commit {commit:?} is not in the repository")]
    BaselineCommitUnknown { commit: String },
    #[error("git could not answer a read the release decision needs")]
    GitFailed,
    #[error("snapshot_path {path:?} is not a repository-relative path")]
    SnapshotPathInvalid { path: String },
    #[error("snapshot_path {path:?} exists at the baseline commit")]
    SnapshotPathPresentAtBaseline { path: String },
    #[error("accepted anomaly {id:?} is not in the supplied anomaly list")]
    AcceptedAnomalyUnknown { id: String },
    #[error("unresolved anomalies are not named as accepted: {ids:?}")]
    AnomalyNotAccepted { ids: Vec<String> },
    #[error("the release meaning is empty, too long, or not carried unchanged by a trailer")]
    MeaningInvalid,
    #[error("the run holds no release presentation; run `present` first")]
    PresentationMissing,
    #[error("record_path {path:?} exists at the baseline commit")]
    RecordPathPresentAtBaseline { path: String },

    #[error(
        "the presentation is {observed} bytes as ix-flow prints it; the limit is {MAX_PRESENTATION_BYTES}"
    )]
    PresentationTooLarge { observed: usize },
    #[error("the run already holds a different release decision: {detail}")]
    DecisionChanged { detail: &'static str },
    #[error(
        "the owner made the choice in this run on other content of: {}; give the same content, or \
         decide in a new run (another run_id; for `release` another tag or a new commit)",
        inputs.join(", ")
    )]
    InputsChanged { inputs: Vec<&'static str> },
    #[error(
        "the choice is not on the presentation shown last; run `present` again, read it and give \
         its presentation_sha256 with the choice"
    )]
    PresentationOutdated,
    #[error("the presentation cannot be written as canonical JSON")]
    PresentationDigest,
}

impl ReleaseDecisionError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Request { .. } => "release_decision_request_invalid",
            Self::Workflow(error) => error.code(),
            Self::InputUnreadable { .. } => "release_input_unreadable",
            Self::BaselineCommitUnknown { .. } => "baseline_commit_unknown",
            Self::GitFailed => "release_decision_git_failed",
            Self::SnapshotPathInvalid { .. } => "release_snapshot_path_invalid",
            Self::SnapshotPathPresentAtBaseline { .. } => "snapshot_path_present_at_baseline",
            Self::AcceptedAnomalyUnknown { .. } => "accepted_anomaly_unknown",
            Self::AnomalyNotAccepted { .. } => "anomaly_not_accepted",
            Self::MeaningInvalid => "release_meaning_invalid",
            Self::PresentationMissing => "release_presentation_missing",
            Self::RecordPathPresentAtBaseline { .. } => "record_path_present_at_baseline",

            Self::PresentationTooLarge { .. } => "release_presentation_too_large",
            Self::DecisionChanged { .. } | Self::InputsChanged { .. } => "release_decision_changed",
            Self::PresentationOutdated => "release_presentation_outdated",
            Self::PresentationDigest => "release_presentation_digest_failed",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Operation {
    /// Gather and retain the presentation and hold the run at the gate.
    Present,
    /// Return the gate state, or record the owner's explicit choice.
    Decide,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Release,
    Reject,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    operation: Operation,
    state_dir: String,
    skill_root: String,
    ix_flow_executable: String,
    run_id: String,
    decision_owner: String,
    repository: String,
    name: String,
    baseline_commit: String,
    snapshot_path: String,
    sbom_artifact: Option<SbomArtifact>,
    // `present` only.
    release_id: Option<String>,
    record_path: Option<String>,
    evidence_status: Option<String>,
    soup_report: Option<String>,
    anomalies: Option<String>,
    risk_summary: Option<String>,
    overall_evaluation: Option<String>,
    risk_review: Option<String>,
    snapshot_file: Option<String>,
    // `decide` only.
    choice: Option<Choice>,
    accepted_anomalies: Option<Vec<String>>,
    meaning: Option<String>,
    presentation_sha256: Option<String>,
}

/// Whose release id a run keeps when it is presented again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReleaseId {
    /// The request's: the caller chose it.
    OfTheRequest,
    /// The one the run holds, if any: the caller made it from the clock.
    OfTheRun,
}

/// What identifies one release run, so a reused run id with any other value is
/// refused by the workflow binding.
#[derive(Serialize)]
struct Boundary<'a> {
    name: &'a str,
    baseline_commit: &'a str,
    snapshot_path: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sbom_artifact: Option<&'a SbomArtifact>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Output {
    Presentation {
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
        release: Option<ReleaseOutput>,
    },
}

#[derive(Serialize)]
struct ReleaseOutput {
    /// The Release document, for the owner to commit at `record_path`.
    document: String,
    record_path: String,
    /// The tag message, whose digest line the owner completes with the
    /// `git-blob:` id of the record at the release commit.
    tag_message: String,
}

#[derive(Serialize)]
struct ResultLine {
    protocol: &'static str,
    #[serde(flatten)]
    output: Output,
}

pub(crate) fn execute(
    bytes: &[u8],
    release_id: ReleaseId,
) -> Result<Vec<u8>, ReleaseDecisionError> {
    let request: Request =
        serde_json::from_slice(bytes).map_err(|error| ReleaseDecisionError::Request {
            detail: error.to_string(),
        })?;
    validate(&request)?;
    let host_request = host_request(&request);
    // Only `present` makes a run; `decide` on a run that does not exist
    // refuses without making one.
    let run = workflow_host::bind_run(&host_request, request.operation == Operation::Present)?;
    let output = match request.operation {
        Operation::Present => present(&request, run, release_id)?,
        Operation::Decide => decide(&request, run)?,
    };
    let mut line = serde_json::to_vec(&ResultLine {
        protocol: RESULT_PROTOCOL,
        output,
    })
    .map_err(|error| ReleaseDecisionError::Request {
        detail: error.to_string(),
    })?;
    line.push(b'\n');
    Ok(line)
}

fn invalid(detail: impl Into<String>) -> ReleaseDecisionError {
    ReleaseDecisionError::Request {
        detail: detail.into(),
    }
}

#[implements("FR-048-AC-21")]
#[implements("FR-048-AC-22")]
#[allow(clippy::too_many_lines, reason = "one closed list of request rules")]
fn validate(request: &Request) -> Result<(), ReleaseDecisionError> {
    if request.protocol != REQUEST_PROTOCOL {
        return Err(invalid(format!(
            "unsupported protocol {:?}",
            request.protocol
        )));
    }
    if !Path::new(&request.repository).is_absolute() {
        return Err(invalid("repository must be an absolute directory"));
    }
    if request.name.trim().is_empty() {
        return Err(invalid("name is blank"));
    }
    if request.baseline_commit.trim().is_empty() {
        return Err(invalid("baseline_commit is blank"));
    }
    let present_only = [
        request.release_id.is_some(),
        request.record_path.is_some(),
        request.evidence_status.is_some(),
        request.soup_report.is_some(),
        request.anomalies.is_some(),
        request.risk_summary.is_some(),
        request.overall_evaluation.is_some(),
        request.risk_review.is_some(),
        request.snapshot_file.is_some(),
    ];
    let decide_only = [
        request.choice.is_some(),
        request.accepted_anomalies.is_some(),
        request.meaning.is_some(),
        request.presentation_sha256.is_some(),
    ];
    match request.operation {
        Operation::Present => {
            if decide_only.contains(&true) {
                return Err(invalid(
                    "present takes no choice, accepted_anomalies, meaning or presentation_sha256",
                ));
            }
            if request.anomalies.is_none() {
                return Err(invalid("present requires the anomaly report file"));
            }
            let release_id = request
                .release_id
                .as_deref()
                .ok_or_else(|| invalid("present requires release_id"))?;
            if !release_id.strip_prefix("REL-").is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            }) {
                return Err(invalid("release_id must match REL-<digits>"));
            }
            let record_path = request
                .record_path
                .as_deref()
                .ok_or_else(|| invalid("present requires record_path"))?;
            if !is_repository_path(record_path) || record_path == request.snapshot_path {
                return Err(invalid(
                    "record_path must be a repository-relative path different from snapshot_path",
                ));
            }
            if request
                .sbom_artifact
                .as_ref()
                .is_some_and(|artifact| !artifact.is_valid_for(record_path, &request.snapshot_path))
            {
                return Err(invalid(
                    "sbom_artifact must bind a distinct repository file",
                ));
            }
            for (name, file) in [
                ("evidence_status", &request.evidence_status),
                ("soup_report", &request.soup_report),
                ("anomalies", &request.anomalies),
                ("risk_summary", &request.risk_summary),
                ("overall_evaluation", &request.overall_evaluation),
                ("risk_review", &request.risk_review),
                ("snapshot_file", &request.snapshot_file),
            ] {
                if file.as_deref().is_some_and(|f| !Path::new(f).is_absolute()) {
                    return Err(invalid(format!("{name} must be an absolute file path")));
                }
            }
        }
        Operation::Decide => {
            if present_only.contains(&true) {
                return Err(invalid(
                    "decide takes the identity of the run and the choice only",
                ));
            }
            if request.choice != Some(Choice::Release)
                && (request.accepted_anomalies.is_some() || request.meaning.is_some())
            {
                return Err(invalid(
                    "accepted_anomalies and meaning are valid only with the release choice",
                ));
            }
            if request.choice.is_none() && request.presentation_sha256.is_some() {
                return Err(invalid("presentation_sha256 is valid only with a choice"));
            }
            if request.choice == Some(Choice::Release) && request.meaning.is_none() {
                return Err(invalid("the release choice requires the owner's meaning"));
            }
        }
    }
    Ok(())
}

#[implements("FR-048-AC-22")]
fn host_request(request: &Request) -> WorkflowHostRequest {
    let boundary = serde_json::to_string(&Boundary {
        name: &request.name,
        baseline_commit: &request.baseline_commit,
        snapshot_path: &request.snapshot_path,
        sbom_artifact: request.sbom_artifact.as_ref(),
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

#[implements("FR-048-AC-23", "FR-048-AC-26", "FR-048-AC-27")]
fn present(
    request: &Request,
    mut run: BoundRun,
    release_id: ReleaseId,
) -> Result<Output, ReleaseDecisionError> {
    let held = run.items("release_request")?.first().cloned();
    let mut identity = json!({
        "release_id": request.release_id,
        "name": request.name,
        "baseline_commit": request.baseline_commit,
        "snapshot_path": request.snapshot_path,
        "record_path": request.record_path,
        "owner": request.decision_owner,
    });
    if let (ReleaseId::OfTheRun, Some(held)) = (release_id, &held) {
        identity["release_id"] = held["release_id"].clone();
    }
    let mut shown = gather(request)?;
    shown["release_id"] = identity["release_id"].clone();
    shown["record_path"] = identity["record_path"].clone();

    let retained = run.items("release_presentation")?.first().cloned();
    let inputs = retained.as_ref().map_or_else(Vec::new, |retained| {
        changed_inputs(retained, held.as_ref(), &shown)
    });
    if !inputs.is_empty() && choice_made(&run)? {
        return Err(ReleaseDecisionError::InputsChanged { inputs });
    }
    // A presentation of an earlier version is replaced also with equal content.
    let earlier = match &retained {
        Some(retained) => of_an_earlier_version(retained) && !choice_made(&run)?,
        None => false,
    };
    if retained.is_none() || !inputs.is_empty() || earlier {
        // The outcome goes first and the presentation last: a run that stops in
        // between shows its old presentation, and the next `present` replaces it.
        withdraw_outcome(&mut run)?;
        if held.is_none_or(|held| {
            ["release_id", "record_path"]
                .iter()
                .any(|member| held[member] != identity[member])
        }) {
            run.record_answers("release", &identity)?;
        }
    }
    let replaced = match retained {
        None => {
            if run.phase()? == "capture" {
                run.advance("evidence_ready")?;
            }
            run.add_item("release_presentation", &shown)?;
            None
        }
        Some(_) if inputs.is_empty() && !earlier => None,
        Some(retained) => {
            let digest = presentation_digest(&retained)?;
            run.update_item(
                "release_presentation",
                "presentation",
                &presentation_host::replacement(&retained, &shown, &digest),
            )?;
            Some(Replaced {
                inputs,
                presentation_sha256: digest,
            })
        }
    };
    if run.phase()? == "evidence_ready" {
        run.advance("decision_ready")?;
    }
    let presentation = run
        .items("release_presentation")?
        .first()
        .cloned()
        .ok_or(ReleaseDecisionError::PresentationMissing)?;
    Ok(Output::Presentation {
        presentation_sha256: presentation_digest(&presentation)?,
        presentation,
        replaced,
        snapshot: run.snapshot()?,
    })
}

/// Whether an earlier version made the presentation. It held no `release_id`,
/// and that version did not read the files again on a second `present`.
#[implements("FR-048-AC-27")]
fn of_an_earlier_version(presentation: &Value) -> bool {
    presentation["release_id"].is_null()
}

fn presentation_digest(presentation: &Value) -> Result<String, ReleaseDecisionError> {
    presentation_host::digest(presentation).ok_or(ReleaseDecisionError::PresentationDigest)
}

/// The request members whose content in `shown` differs from what the run
/// retains. A run made before the presentation held `release_id` and
/// `record_path` has them in its `held` request.
#[implements("FR-048-AC-23")]
fn changed_inputs(retained: &Value, held: Option<&Value>, shown: &Value) -> Vec<&'static str> {
    [
        ("baseline_commit", "/baseline_commit"),
        ("release_id", "/release_id"),
        ("record_path", "/record_path"),
        ("evidence_status", "/evidence_status"),
        ("soup_report", "/soup/report"),
        ("anomalies", "/anomalies"),
        ("risk_summary", "/risk/summary"),
        ("overall_evaluation", "/risk/overall_evaluation"),
        ("risk_review", "/risk/review"),
        ("snapshot_file", "/snapshot/file"),
    ]
    .into_iter()
    .filter(|(name, path)| {
        let before = retained
            .pointer(path)
            .or_else(|| held.and_then(|held| held.get(*name)))
            .unwrap_or(&Value::Null);
        let now = shown.pointer(path).unwrap_or(&Value::Null);
        !presentation_host::same_input(before, now)
    })
    .map(|(name, _)| name)
    .collect()
}

/// Whether the owner's choice is acknowledged, or the run has left the gate.
#[implements("FR-048-AC-26")]
fn choice_made(run: &BoundRun) -> Result<bool, ReleaseDecisionError> {
    Ok(!matches!(
        run.phase()?,
        "capture" | "evidence_ready" | "decision_ready"
    ) || run.terminal_acknowledged("released")?
        || run.terminal_acknowledged("rejected")?)
}

/// Empties an outcome that was stored and not acknowledged. The gate into
/// `released` needs its members to be filled, so it stays closed until a new
/// choice.
#[implements("FR-048-AC-26")]
fn withdraw_outcome(run: &mut BoundRun) -> Result<(), ReleaseDecisionError> {
    if run
        .items("release_outcome")?
        .first()
        .is_some_and(|outcome| !is_withdrawn(outcome))
    {
        run.update_item(
            "release_outcome",
            "outcome",
            &json!({
                "meaning": "",
                "accepted_anomalies": [],
                "document": "",
                "record_path": "",
                "tag_message": "",
            }),
        )?;
    }
    Ok(())
}

fn is_withdrawn(outcome: &Value) -> bool {
    text_at(outcome, &["document"]).is_empty()
}

#[implements("FR-048-AC-21")]
#[implements("FR-048-AC-22")]
fn gather(request: &Request) -> Result<Value, ReleaseDecisionError> {
    let repository = Path::new(&request.repository);
    let baseline_commit = commit_of(repository, &request.baseline_commit)
        .map_err(|_| ReleaseDecisionError::GitFailed)?
        .ok_or_else(|| ReleaseDecisionError::BaselineCommitUnknown {
            commit: request.baseline_commit.clone(),
        })?;
    let evidence = supplied(request.evidence_status.as_deref(), |source, document| {
        let criteria = evidence_criteria(source, &document)?;
        Ok(json!({"criteria": criteria, "document": document}))
    })?;
    let soup_report = supplied(request.soup_report.as_deref(), |source, document| {
        for row in array_member(source, &document, "rows")? {
            string_member(source, row, "purl")?;
        }
        Ok(json!({"document": document}))
    })?;
    let anomalies = supplied(request.anomalies.as_deref(), |source, document| {
        let items = array_member(source, &document, "anomalies")?
            .iter()
            .map(|anomaly| {
                let id = string_member(source, anomaly, "id")?;
                let status = anomaly
                    .get("status")
                    .filter(|s| s.is_string() || s.is_null());
                let Some(status) = status else {
                    return Err(unreadable(source, "an anomaly lacks its status member"));
                };
                Ok(json!({"id": id, "status": status}))
            })
            .collect::<Result<Vec<_>, ReleaseDecisionError>>()?;
        let unreadable_entries = match document.get("unreadable") {
            None => Vec::new(),
            Some(entries) => entries
                .as_array()
                .ok_or_else(|| unreadable(source, "the unreadable member is not a list"))?
                .iter()
                .map(|entry| {
                    let path = string_member(source, entry, "path")?;
                    Ok(json!({"path": path, "code": entry.get("code")}))
                })
                .collect::<Result<Vec<_>, ReleaseDecisionError>>()?,
        };
        Ok(json!({"items": items, "unreadable": unreadable_entries, "document": document}))
    })?;
    let risk_summary = supplied(request.risk_summary.as_deref(), |source, document| {
        array_member(source, &document, "rows")?;
        Ok(json!({"document": document}))
    })?;
    let overall_evaluation = supplied_document(
        request.overall_evaluation.as_deref(),
        OVERALL_EVALUATION_TYPE,
    )?;
    let risk_review = supplied_document(request.risk_review.as_deref(), REVIEW_TYPE)?;
    let snapshot_file = supplied_text(request.snapshot_file.as_deref(), |text| {
        Ok(json!({"text": text}))
    })?;

    let mut presentation = json!({
        "id": "presentation",
        "owner": request.decision_owner,
        "repository": request.repository,
        "name": request.name,
        "baseline_commit": baseline_commit,
        "evidence_status": evidence,
        "soup": {"report": soup_report},
        "anomalies": anomalies,
        "risk": {
            "summary": risk_summary,
            "overall_evaluation": overall_evaluation,
            "review": risk_review,
        },
        "snapshot": {"snapshot_path": request.snapshot_path, "file": snapshot_file},
    });
    if let Some(artifact) = &request.sbom_artifact {
        presentation["sbom_artifact"] = json!(artifact);
    }
    let observed = printed_size(&presentation);
    if observed > MAX_PRESENTATION_BYTES {
        return Err(ReleaseDecisionError::PresentationTooLarge { observed });
    }
    Ok(presentation)
}

/// The size of `presentation` as ix-flow prints it: two-space indented, at the
/// depth it has inside an answer (`data.items.<kind>[]`).
fn printed_size(presentation: &Value) -> usize {
    serde_json::to_vec_pretty(&json!({
        "data": {"items": {"release_presentation": [presentation]}}
    }))
    .map_or(usize::MAX, |bytes| bytes.len())
}

fn unreadable(file: &str, detail: &str) -> ReleaseDecisionError {
    ReleaseDecisionError::InputUnreadable {
        file: file.to_owned(),
        detail: detail.to_owned(),
    }
}

/// The text of a supplied regular file within the input limit.
fn read_text(path: &str) -> Result<String, ReleaseDecisionError> {
    let regular = std::fs::metadata(path)
        .map_err(|error| unreadable(path, &error.to_string()))?
        .is_file();
    if !regular {
        return Err(unreadable(path, "the path is not a regular file"));
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_INPUT_BYTES + 1).read_to_string(&mut text))
        .map_err(|error| unreadable(path, &error.to_string()))?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_INPUT_BYTES {
        return Err(unreadable(path, "the file exceeds the input limit"));
    }
    Ok(text)
}

/// A supplied text file, with its source, or `not provided`.
fn supplied_text(
    path: Option<&str>,
    read: impl FnOnce(String) -> Result<Value, ReleaseDecisionError>,
) -> Result<Value, ReleaseDecisionError> {
    let Some(path) = path else {
        return Ok(json!({"state": NOT_PROVIDED}));
    };
    Ok(supplied_value(path, read(read_text(path)?)?))
}

/// A supplied Markdown document of the given frontmatter `type`, shown
/// verbatim with its source, or `not provided`. Only the type is read, so a
/// document of another type is not presented as this one.
fn supplied_document(
    path: Option<&str>,
    expected_type: &str,
) -> Result<Value, ReleaseDecisionError> {
    let Some(path) = path else {
        return Ok(json!({"state": NOT_PROVIDED}));
    };
    let text = read_text(path)?;
    // The frontmatter reader takes `\n` line ends; a checkout with CRLF is the same document.
    let normalized = text.replace("\r\n", "\n");
    if frontmatter_type(&normalized).ok().flatten().as_deref() != Some(expected_type) {
        return Err(unreadable(
            path,
            &format!("the file is not a document of type {expected_type}"),
        ));
    }
    Ok(supplied_value(path, json!({"text": text})))
}

/// A supplied JSON object, with its source, or `not provided`. The document is
/// handed to `read` unchanged, and `read` returns what is kept of it.
fn supplied(
    path: Option<&str>,
    read: impl FnOnce(&str, Value) -> Result<Value, ReleaseDecisionError>,
) -> Result<Value, ReleaseDecisionError> {
    let Some(path) = path else {
        return Ok(json!({"state": NOT_PROVIDED}));
    };
    let document = parse_object(path, &read_text(path)?)?;
    Ok(supplied_value(path, read(path, document)?))
}

fn supplied_value(path: &str, mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.insert("state".to_owned(), json!("supplied"));
        object.insert("source".to_owned(), json!(path));
    }
    value
}

fn parse_object(file: &str, text: &str) -> Result<Value, ReleaseDecisionError> {
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| unreadable(file, "the file is not a JSON object"))
}

fn array_member<'a>(
    file: &str,
    document: &'a Value,
    member: &str,
) -> Result<&'a Vec<Value>, ReleaseDecisionError> {
    document
        .get(member)
        .and_then(Value::as_array)
        .ok_or_else(|| unreadable(file, &format!("the file lacks the {member} list")))
}

fn string_member<'a>(
    file: &str,
    object: &'a Value,
    member: &str,
) -> Result<&'a str, ReleaseDecisionError> {
    object
        .get(member)
        .and_then(Value::as_str)
        .ok_or_else(|| unreadable(file, &format!("an entry lacks its {member} member")))
}

fn evidence_criteria(file: &str, document: &Value) -> Result<Vec<Value>, ReleaseDecisionError> {
    let mut criteria = Vec::new();
    for requirement in array_member(file, document, "requirements")? {
        for criterion in array_member(file, requirement, "criteria")? {
            let id = string_member(file, criterion, "id")?;
            let status = string_member(file, criterion, "evidence_status")?;
            if !EVIDENCE_STATUSES.contains(&status) {
                return Err(unreadable(
                    file,
                    &format!("criterion {id} has an evidence status outside the closed set"),
                ));
            }
            criteria.push(json!({"id": id, "evidence_status": status}));
        }
    }
    Ok(criteria)
}

#[implements("FR-048-AC-25", "FR-048-AC-27")]
fn decide(request: &Request, mut run: BoundRun) -> Result<Output, ReleaseDecisionError> {
    let Some(choice) = request.choice else {
        return Ok(Output::Waiting {
            snapshot: run.snapshot()?,
        });
    };
    let presentation = run
        .items("release_presentation")?
        .first()
        .cloned()
        .ok_or(ReleaseDecisionError::PresentationMissing)?;
    if (of_an_earlier_version(&presentation) && !choice_made(&run)?)
        || !presentation_host::is_choice_on(&presentation, request.presentation_sha256.as_deref())
    {
        return Err(ReleaseDecisionError::PresentationOutdated);
    }
    match choice {
        Choice::Reject => Ok(Output::Decision {
            decision: decision_event(run.decide(DecisionChoice::Reject)?)?,
            release: None,
        }),
        Choice::Release => {
            let release = release_outcome(request, &mut run, &presentation)?;
            Ok(Output::Decision {
                decision: decision_event(run.decide(DecisionChoice::Release)?)?,
                release: Some(release),
            })
        }
    }
}

/// The meaning and accepted anomaly ids of a release choice, kept in the run
/// before the gate is acknowledged so that nothing the owner signs can change
/// afterwards.
fn release_outcome(
    request: &Request,
    run: &mut BoundRun,
    presentation: &Value,
) -> Result<ReleaseOutput, ReleaseDecisionError> {
    let meaning = request.meaning.as_deref().unwrap_or_default();
    let mut wanted: Vec<&str> = Vec::new();
    for id in request.accepted_anomalies.iter().flatten() {
        if !wanted.contains(&id.as_str()) {
            wanted.push(id);
        }
    }
    let held = run.items("release_outcome")?.first().cloned();
    let has_item = held.is_some();
    let stored = held.filter(|outcome| !is_withdrawn(outcome));
    // Once the owner's gate is acknowledged, or the run has left the gate, the
    // outcome is fixed: a repeat can read it and nothing can write it.
    let fixed = run.phase()? != "decision_ready" || run.terminal_acknowledged("released")?;
    if let Some(stored) = &stored {
        let same = text_at(stored, &["meaning"]) == meaning
            && stored["accepted_anomalies"].as_array().is_some_and(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .eq(wanted.iter().copied())
            });
        if same {
            return Ok(ReleaseOutput {
                document: text_at(stored, &["document"]).to_owned(),
                record_path: text_at(stored, &["record_path"]).to_owned(),
                tag_message: text_at(stored, &["tag_message"]).to_owned(),
            });
        }
        if fixed {
            return Err(ReleaseDecisionError::DecisionChanged {
                detail: "the meaning or the accepted anomaly ids differ from the acknowledged choice",
            });
        }
    }
    if fixed {
        // A run past its gate, or with the gate acknowledged, that holds no
        // outcome to repeat takes no release choice, and nothing is written.
        return Err(ReleaseDecisionError::Workflow(
            WorkflowHostError::DecisionConflict {
                detail: "the run has no release outcome to repeat and its gate is closed"
                    .to_owned(),
            },
        ));
    }
    let release = prepare_release(request, run, presentation, &wanted)?;
    let item = json!({
        "id": "outcome",
        "meaning": meaning,
        "accepted_anomalies": wanted,
        "document": release.document,
        "record_path": release.record_path,
        "tag_message": release.tag_message,
    });
    if has_item {
        run.update_item("release_outcome", "outcome", &item)?;
    } else {
        run.add_item("release_outcome", &item)?;
    }
    Ok(release)
}

/// Every refusal of the `release` choice, before the gate is acknowledged, and
/// the Release document it yields.
fn prepare_release(
    request: &Request,
    run: &BoundRun,
    presentation: &Value,
    wanted: &[&str],
) -> Result<ReleaseOutput, ReleaseDecisionError> {
    let meaning = request.meaning.as_deref().unwrap_or_default();
    if !is_meaning(meaning) {
        return Err(ReleaseDecisionError::MeaningInvalid);
    }
    if !is_repository_path(&request.snapshot_path) {
        return Err(ReleaseDecisionError::SnapshotPathInvalid {
            path: request.snapshot_path.clone(),
        });
    }
    let commit = text_at(presentation, &["baseline_commit"]);
    let name = text_at(presentation, &["name"]);
    let stored = run
        .items("release_request")?
        .first()
        .ok_or(ReleaseDecisionError::PresentationMissing)?;
    // A run made before the presentation held these two has them in its request.
    let member = |name: &str| match text_at(presentation, &[name]) {
        "" => text_at(stored, &[name]),
        shown => shown,
    };
    let release_id = member("release_id");
    let record_path = member("record_path");
    let repository = Path::new(&request.repository);
    let git_failed = |_| ReleaseDecisionError::GitFailed;
    if path_exists_at(repository, commit, &request.snapshot_path).map_err(git_failed)? {
        return Err(ReleaseDecisionError::SnapshotPathPresentAtBaseline {
            path: request.snapshot_path.clone(),
        });
    }
    if path_exists_at(repository, commit, record_path).map_err(git_failed)? {
        return Err(ReleaseDecisionError::RecordPathPresentAtBaseline {
            path: record_path.to_owned(),
        });
    }

    // Every anomaly the report lists, and every document it could not read,
    // is named by the owner or the release is refused.
    let mut listed: Vec<&str> = presentation["anomalies"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|anomaly| anomaly["id"].as_str())
        .collect();
    listed.extend(
        presentation["anomalies"]["unreadable"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["path"].as_str()),
    );
    if let Some(id) = wanted.iter().find(|id| !listed.contains(id)) {
        return Err(ReleaseDecisionError::AcceptedAnomalyUnknown {
            id: (*id).to_owned(),
        });
    }
    let unaccepted: Vec<String> = listed
        .iter()
        .filter(|id| !wanted.contains(id))
        .map(|id| (*id).to_owned())
        .collect();
    if !unaccepted.is_empty() {
        return Err(ReleaseDecisionError::AnomalyNotAccepted { ids: unaccepted });
    }

    Ok(ReleaseOutput {
        document: release_document(
            release_id,
            name,
            commit,
            &request.snapshot_path,
            &request.decision_owner,
            wanted,
            request.sbom_artifact.as_ref(),
        ),
        record_path: record_path.to_owned(),
        tag_message: tag_message(release_id, name, meaning),
    })
}

fn text_at<'a>(value: &'a Value, path: &[&str]) -> &'a str {
    path.iter()
        .try_fold(value, |value, key| value.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// A JSON string is a YAML double-quoted scalar, so any value is carried
/// unchanged whatever characters it holds.
fn quoted(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

#[implements("FR-048-AC-22")]
fn release_document(
    id: &str,
    name: &str,
    baseline_commit: &str,
    snapshot_path: &str,
    owner: &str,
    accepted: &[&str],
    sbom_artifact: Option<&SbomArtifact>,
) -> String {
    let accepted_section = if accepted.is_empty() {
        String::new()
    } else {
        let entries: Vec<String> = accepted
            .iter()
            .map(|anomaly| format!("  - {}\n", quoted(anomaly)))
            .collect();
        format!("accepted_anomalies:\n{}", entries.concat())
    };
    let sbom_section = sbom_artifact.map_or_else(String::new, |artifact| {
        format!("sbom_artifact: {}\n", json!(artifact))
    });
    format!(
        "---\nid: {id}\ntitle: {}\ntype: Release\nname: {}\nbaseline_commit: {}\n\
         snapshot_path: {}\ndecision_owner: {}\n{sbom_section}{accepted_section}---\n\n# Release of {}\n\n\
         ## Release Summary\n\nThis record names the baseline commit and the decision owner of the \
         release. The release decision is the decision owner's signed release tag; this record \
         is not an approval.\n",
        quoted(&format!("Release of {name}")),
        quoted(name),
        quoted(baseline_commit),
        quoted(snapshot_path),
        quoted(owner),
        name.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

/// The tag message with its digest line left open: the owner appends the
/// `git-blob:` id that git reports for the record at the release commit.
fn tag_message(id: &str, name: &str, meaning: &str) -> String {
    let subject = name.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "Release {subject}\n\n{RECORD_ID_TRAILER}: {id}\n{RECORD_DIGEST_TRAILER}: git-blob:\n\
         {MEANING_TOKEN}: {meaning}\n"
    )
}

fn decision_event(result: WorkflowHostResult) -> Result<DecisionEvent, ReleaseDecisionError> {
    match result.outcome {
        WorkflowHostOutcome::Decision { decision } => Ok(decision),
        WorkflowHostOutcome::Snapshot { .. } => Err(invalid("the gate returned no decision")),
    }
}
