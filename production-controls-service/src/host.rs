// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! CLI adapter for private production control evidence.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use engineering_assurance::producer_execution::{
    ArgumentBinding, CancellationBinding, CancellationToken, ContainmentBinding, ContractBinding,
    ExecutionBudget, ExecutionProcedure, ExitCodeBinding, InputBinding, MalformedResponse,
    OutputArtifact, PRODUCER_EXECUTION_REQUEST_PROTOCOL, ProcessEvidence, ProducerDescriptor,
    ProducerExecutionRequest, ProducerExecutionState, ProducerExecutor, ProducerResponseAdapter,
    ResponseBinding, StdinBinding,
};
use engineering_assurance_production_controls::approval_result::{
    ApprovalExpectation, ValidatedApproval, validate_approval_result,
};
use engineering_assurance_production_controls::controls::{
    ControlError, DeploymentRequest, ReviewInput, assess_deployment, prepare_review,
    review_signature_matches,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

const MAX_VERIFIER_BYTES: usize = 8 * 1024 * 1024;
const MAX_VERIFIER_TIMEOUT_MILLIS: u64 = 120_000;

#[derive(Debug, Error)]
pub(crate) enum ControlsError {
    #[error("invalid controls request")]
    Request,
    #[error(transparent)]
    Control(#[from] ControlError),
    #[error("access review approval verifier unavailable or result invalid")]
    Approval,
    #[error("control evidence encoding failed")]
    Encoding,
    #[error(transparent)]
    Period(#[from] crate::period::PeriodError),
}

impl ControlsError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "controls_request_invalid",
            Self::Control(error) => match error {
                ControlError::Governance => "controls_governance_invalid",
                ControlError::Event => "controls_event_invalid",
                ControlError::Release => "controls_release_invalid",
                ControlError::Review => "controls_review_invalid",
                ControlError::Owner => "controls_owner_unauthorized",
                ControlError::Encoding => "controls_encoding_failed",
            },
            Self::Approval => "controls_approval_unavailable",
            Self::Encoding => "controls_encoding_failed",
            Self::Period(error) => error.code(),
        }
    }
}

fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, ControlsError> {
    serde_json::from_slice(bytes).map_err(|_| ControlsError::Request)
}

fn line(output: &impl Serialize) -> Result<Vec<u8>, ControlsError> {
    let mut bytes =
        serde_json_canonicalizer::to_vec(output).map_err(|_| ControlsError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[implements("FR-106-AC-1", "FR-106-AC-7")]
pub(crate) fn deploy(bytes: &[u8]) -> Result<Vec<u8>, ControlsError> {
    let request: DeploymentRequest = decode(bytes)?;
    line(&assess_deployment(&request)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewRequest {
    protocol: String,
    input: ReviewInput,
}

#[implements("FR-106-AC-4", "FR-106-AC-7")]
pub(crate) fn review(bytes: &[u8]) -> Result<Vec<u8>, ControlsError> {
    let request: ReviewRequest = decode(bytes)?;
    if request.protocol != "engineering-assurance.controls-access-review-request/v1" {
        return Err(ControlsError::Request);
    }
    line(&prepare_review(&request.input)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyRequest {
    protocol: String,
    input: ReviewInput,
    repository: PathBuf,
    tag: String,
    allowed_signers: String,
    gitsign: Option<Value>,
    identity_registry: Option<String>,
}

fn contract(kind: &str) -> ContractBinding {
    ContractBinding {
        kind: kind.to_owned(),
        version: "1".to_owned(),
    }
}

struct ApprovalAdapter<'a> {
    binding: ResponseBinding,
    expected: ApprovalExpectation<'a>,
}

impl ProducerResponseAdapter for ApprovalAdapter<'_> {
    type Observation = ValidatedApproval;

    fn binding(&self) -> &ResponseBinding {
        &self.binding
    }

    fn decode(
        &self,
        process: &ProcessEvidence,
        _: &[OutputArtifact],
    ) -> Result<ValidatedApproval, MalformedResponse> {
        if process.stdout.truncated || process.stderr.truncated {
            return Err(MalformedResponse);
        }
        validate_approval_result(&process.stdout.bytes, &self.expected).ok_or(MalformedResponse)
    }
}

fn verifier_environment(root: &str) -> BTreeMap<String, String> {
    // Only the operator's tool discovery, trust/cache and network configuration
    // enters the verifier. FR-019 otherwise clears the inherited environment.
    let mut environment: BTreeMap<_, _> = [
        "PATH",
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "https_proxy",
        "http_proxy",
        "no_proxy",
    ]
    .into_iter()
    .filter_map(|name| {
        std::env::var(name)
            .ok()
            .map(|value| (name.to_owned(), value))
    })
    .collect();
    environment.insert("TMPDIR".to_owned(), root.to_owned());
    environment
}

/// FR-019 owns the invocation group, private input snapshot, wall-clock
/// deadline, bounded captures and cleanup. FR-041's inherited-group mode keeps
/// its Git and signature subprocesses inside that same invocation group.
#[implements("FR-106-AC-8")]
fn run_verifier(
    executable: &Path,
    bytes: &[u8],
    expected: ApprovalExpectation<'_>,
    timeout_millis: u64,
) -> Result<ValidatedApproval, ControlsError> {
    if !executable.is_absolute()
        || !executable.is_file()
        || bytes.len() > MAX_VERIFIER_BYTES
        || !(1..=MAX_VERIFIER_TIMEOUT_MILLIS).contains(&timeout_millis)
    {
        return Err(ControlsError::Approval);
    }
    let private = tempfile::tempdir().map_err(|_| ControlsError::Approval)?;
    let root = fs::canonicalize(private.path()).map_err(|_| ControlsError::Approval)?;
    let root_text = root.to_str().ok_or(ControlsError::Approval)?;
    let program = fs::canonicalize(executable).map_err(|_| ControlsError::Approval)?;
    let executable = program.to_str().ok_or(ControlsError::Approval)?;
    let mut input = tempfile::NamedTempFile::new_in(&root).map_err(|_| ControlsError::Approval)?;
    input
        .write_all(bytes)
        .map_err(|_| ControlsError::Approval)?;
    let input_name = input
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(ControlsError::Approval)?;
    let binding = ResponseBinding {
        protocol: contract("engineering-assurance.approval-verify-result/v1"),
        adapter: contract("engineering-assurance.production-controls.approval-adapter/v1"),
        exit_codes: ExitCodeBinding::Exact([0].into()),
    };
    let request = ProducerExecutionRequest {
        protocol: PRODUCER_EXECUTION_REQUEST_PROTOCOL.to_owned(),
        producer: ProducerDescriptor {
            name: "engineering-assurance".to_owned(),
            version: engineering_assurance::PACKAGE_VERSION.to_owned(),
            executable: executable.to_owned(),
        },
        caller: contract("engineering-assurance.approval-verify-request/v1"),
        procedure: ExecutionProcedure::Direct,
        capability_root: root_text.to_owned(),
        arguments: [
            "approval-verify",
            "--inherit-process-group",
            "--request",
            "-",
        ]
        .map(|argument| ArgumentBinding::Literal {
            value: argument.to_owned(),
        })
        .to_vec(),
        environment: verifier_environment(root_text),
        inputs: vec![InputBinding {
            role: "approval-request".to_owned(),
            path: input_name.to_owned(),
            executable: false,
        }],
        stdin: StdinBinding::InputArtifact {
            role: "approval-request".to_owned(),
        },
        outputs: vec![],
        output_trees: vec![],
        containment: ContainmentBinding::ProcessGroupV1 {
            contract: contract("engineering-assurance.approval-verify.inherited-process-group/v1"),
        },
        cancellation: CancellationBinding::Disabled,
        budget: ExecutionBudget {
            timeout_millis,
            max_stdout_bytes: MAX_VERIFIER_BYTES,
            max_stderr_bytes: MAX_VERIFIER_BYTES,
            max_input_bytes: 8 * 1024 * 1024,
            max_output_artifacts: 0,
            max_output_bytes: 0,
            max_descendants: 64,
            max_concurrency: 1,
        },
        response: binding.clone(),
    };
    let result = ProducerExecutor::new(1)
        .map_err(|_| ControlsError::Approval)?
        .execute(
            &request,
            &CancellationToken::new(CancellationBinding::Disabled),
            &ApprovalAdapter { binding, expected },
        )
        .map_err(|_| ControlsError::Approval)?;
    match result.state {
        ProducerExecutionState::Completed { observation } => Ok(observation),
        _ => Err(ControlsError::Approval),
    }
}

#[implements("FR-106-AC-6", "FR-106-AC-7", "FR-106-AC-8")]
pub(crate) fn verify_review(bytes: &[u8], executable: &Path) -> Result<Vec<u8>, ControlsError> {
    let request: VerifyRequest = decode(bytes)?;
    if request.protocol != "engineering-assurance.controls-access-review-verify-request/v1" {
        return Err(ControlsError::Request);
    }
    let prepared = prepare_review(&request.input)?;
    let approval = run_verifier(
        executable,
        &serde_json::to_vec(&json!({
            "protocol": "engineering-assurance.approval-verify-request/v1",
            "repository": request.repository,
            "tag": request.tag,
            "record_id": prepared.review.id,
            "record_digest": prepared.digest,
            "allowed_signers": request.allowed_signers,
            "gitsign": request.gitsign,
            "identity_registry": request.identity_registry,
        }))
        .map_err(|_| ControlsError::Encoding)?,
        ApprovalExpectation {
            tag: &request.tag,
            record_id: &prepared.review.id,
            record_digest: &prepared.digest,
            allowed_signers: &request.allowed_signers,
            gitsign: request.gitsign.as_ref(),
            identity_registry: request.identity_registry.as_deref(),
        },
        MAX_VERIFIER_TIMEOUT_MILLIS,
    )?;
    let status = if review_signature_matches(&request.input, &prepared, &approval) {
        "verified"
    } else {
        "unverified"
    };
    line(&json!({
        "protocol": "engineering-assurance.access-review-verification/v1",
        "status": status,
        "review": prepared.review,
        "review_digest": prepared.digest,
        "governance": prepared.governance,
        "previous": prepared.previous,
        "approval": approval.as_value(),
    }))
}

#[cfg(all(test, feature = "verifier-fixtures", target_os = "linux"))]
mod tests {
    use std::time::{Duration, Instant};

    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-106-AC-8")]
    fn nonterminating_verifier_is_bounded_and_reports_unavailable() {
        let fixture = PathBuf::from(
            std::env::var_os("EA_CONTROL_TIMEOUT_FIXTURE")
                .expect("EA_CONTROL_TIMEOUT_FIXTURE must name the built Rust fixture"),
        );
        let repository = tempfile::tempdir().expect("fixture repository");
        let digest = format!("sha256:{}", "a".repeat(64));
        let signers = repository.path().join("fictional-signers");
        let bytes = serde_json::to_vec(&json!({
            "protocol": "engineering-assurance.approval-verify-request/v1",
            "repository": repository.path(), "tag": "fictional-tag", "record_id": "fictional-review",
            "record_digest": digest, "allowed_signers": signers,
        })).unwrap();
        let expected = ApprovalExpectation {
            tag: "fictional-tag",
            record_id: "fictional-review",
            record_digest: &digest,
            allowed_signers: signers.to_str().unwrap(),
            gitsign: None,
            identity_registry: None,
        };
        let start = Instant::now();
        let result = run_verifier(&fixture, &bytes, expected, 1_000);
        assert_eq!(
            result
                .err()
                .expect("nonterminating verifier must fail")
                .code(),
            "controls_approval_unavailable"
        );
        let marker = fs::read_to_string(repository.path().join("fixture-started")).unwrap();
        let (pid, message) = marker.split_once(':').unwrap();
        let pid: u32 = pid.parse().unwrap();
        assert_eq!(message, "private request received");
        assert!(
            !Path::new("/proc").join(pid.to_string()).exists(),
            "timed-out child must be reaped"
        );
        let elapsed = start.elapsed();
        assert!(
            (Duration::from_secs(1)..Duration::from_secs(15)).contains(&elapsed),
            "executor must reach the deadline and bound the nonterminating verifier: {elapsed:?}"
        );
    }
}
