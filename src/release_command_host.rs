// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `release` command (FR-094).
//!
//! The command runs `quoin anomaly report --json` at the clean `HEAD`, drives
//! the `release-decision` workflow in process over that report, builds the
//! release commit with git plumbing so that no branch moves, signs the tag
//! through the code `approval-tag` uses, verifies it with `release-verify` and
//! pushes only the tag.

use std::{
    ffi::OsStr,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use engineering_assurance::approval_verify::RECORD_DIGEST_TRAILER;
use engineering_assurance::release::{MAX_SBOM_BYTES, RELEASE_MEANING, SbomArtifact, is_sbom_path};
use ix_trace_rs::implements;
use serde_json::{Value, json};
use thiserror::Error;

use crate::approval_tag_host::{ApprovalTagError, Git, SecondFailure, SecondSigner, SigningRun};
use crate::process_host::{self, ProcessLimits};
use crate::quoin_release::{MissingCommand, QuoinCommand};
use crate::release_decision_host::ReleaseId;
use crate::release_setup_host::{ALLOWED_SIGNERS_PATH, absolute_key_path, read_public_key};
use crate::signature_verify_host::AllowedSignersSource;
use crate::{release_decision_host, release_host, release_input_host};

const RESULT_PROTOCOL: &str = "engineering-assurance.release-result/v1";
const DECISION_REQUEST_PROTOCOL: &str = "engineering-assurance.release-decision-request/v1";
const VERIFY_REQUEST_PROTOCOL: &str = "engineering-assurance.release-verify-request/v1";
const MAX_TAG_BYTES: usize = 100;
/// The most bytes of the anomaly report kept, as the decision workflow's input limit.
const MAX_ANOMALY_REPORT_BYTES: usize = release_decision_host::MAX_PRESENTATION_BYTES;
const ANOMALY_REPORT_TIMEOUT: Duration = Duration::from_secs(300);

pub(crate) struct Options {
    pub(crate) tag: String,
    pub(crate) name: Option<String>,
    pub(crate) decision_owner: Option<String>,
    pub(crate) snapshot: Option<PathBuf>,
    pub(crate) sbom: Option<(PathBuf, String)>,
    pub(crate) evidence_status: Option<PathBuf>,
    pub(crate) soup_report: Option<PathBuf>,
    pub(crate) accept_anomalies: Vec<String>,
    pub(crate) quoin: String,
    pub(crate) push: bool,
    pub(crate) ix_flow: String,
    pub(crate) skill_root: Option<PathBuf>,
    pub(crate) second_signature_key: Option<PathBuf>,
}

#[derive(Debug, Error)]
pub(crate) enum ReleaseError {
    #[error("release must run inside a git repository")]
    NotARepository,
    #[error(
        "the tag name is not letters, digits, `.`, `_` and `-` starting with a letter or digit"
    )]
    TagInvalid,
    #[error("the repository is a shallow clone; fetch its full history first")]
    RepositoryShallow,
    #[error("the working tree has changes; commit or remove them first")]
    WorkingTreeDirty,
    #[error(
        "no release name: pass --name or set an origin remote whose URL ends in the repository name"
    )]
    NameUnknown,
    #[error("a supplied input cannot be read: {0}")]
    InputUnreadable(String),
    #[error(
        "the SBOM path {0:?} is invalid, conflicts with another release file or exists at the baseline"
    )]
    SbomPathInvalid(String),
    #[error("{0} is not a CycloneDX JSON document of version 1.3 to 1.7")]
    SbomInvalid(String),
    #[error("the anomaly report cannot be read: {0}")]
    AnomalyReportUnreadable(String),
    #[error(transparent)]
    QuoinCommandMissing(MissingCommand),
    #[error("the tag {0} already exists locally or on origin")]
    TagExists(String),
    #[error("origin cannot be read")]
    RemoteUnavailable,
    #[error("no decision owner: pass --decision-owner or set git user.email")]
    DecisionOwnerMissing,
    #[error("the signing key's public key cannot be read")]
    SigningKeyUnreadable,
    #[error(
        ".engineering-assurance/allowed_signers does not list the configured signing key for {0}"
    )]
    SignerNotListed(String),
    #[error("git could not build or read the release commit")]
    Git,
    #[error("{message}")]
    Decision { code: &'static str, message: String },
    #[error("release could not read or write a local file")]
    Io,
    #[error("the decision workflow returned no release outcome")]
    DecisionIncomplete,
    #[error("the tag message has no open Approved-Record-Digest line")]
    TagMessageInvalid,
    #[error("release second signature failed: {0}; no tag of this run was left")]
    SecondSignature(SecondFailure),
    #[error("release cannot write its temporary folder")]
    TemporaryFolder,
    #[error("--second-signature-key is not an absolute path")]
    SecondKeyNotAbsolute,
    #[error(transparent)]
    Tag(#[from] ApprovalTagError),
    #[error("release-verify did not report released: {0}")]
    NotVerified(String),
    #[error("git could not push the tag; it remains local and verified")]
    PushFailed,
    #[error("release result cannot be encoded")]
    Encoding,
}

impl ReleaseError {
    #[implements("FR-094-AC-6", "FR-094-AC-11", "FR-098-AC-8")]
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::NotARepository => "release_not_a_repository",
            Self::TagInvalid => "release_tag_invalid",
            Self::RepositoryShallow => "release_repository_shallow",
            Self::WorkingTreeDirty => "release_working_tree_dirty",
            Self::NameUnknown => "release_name_unknown",
            Self::InputUnreadable(_) | Self::AnomalyReportUnreadable(_) => {
                "release_input_unreadable"
            }
            Self::QuoinCommandMissing(_) => "release_quoin_command_missing",
            Self::SbomPathInvalid(_) => "release_sbom_path_invalid",
            Self::SbomInvalid(_) => "release_sbom_invalid",
            Self::TagExists(_) => "release_tag_exists",
            Self::RemoteUnavailable => "release_remote_unavailable",
            Self::DecisionOwnerMissing => "release_decision_owner_missing",
            Self::SigningKeyUnreadable => "release_signing_key_unreadable",
            Self::SignerNotListed(_) => "release_signer_not_listed",
            Self::Git => "release_git_failed",
            Self::Decision { code, .. } => code,
            Self::Io => "release_io_failed",
            Self::DecisionIncomplete => "release_decision_incomplete",
            Self::TagMessageInvalid => "release_tag_message_invalid",
            Self::SecondSignature(_) | Self::SecondKeyNotAbsolute => {
                "release_second_signature_failed"
            }
            Self::TemporaryFolder => "release_temporary_folder_unwritable",
            Self::Tag(error) => error.code(),
            Self::NotVerified(_) => "release_not_verified",
            Self::PushFailed => "release_push_failed",
            Self::Encoding => "release_result_encoding_failed",
        }
    }
}

fn os(text: &str) -> &OsStr {
    OsStr::new(text)
}

fn git_failed(_: ApprovalTagError) -> ReleaseError {
    ReleaseError::Git
}

#[implements(
    "FR-094-AC-1",
    "FR-094-AC-2",
    "FR-094-AC-3",
    "FR-094-AC-4",
    "FR-094-AC-5",
    "FR-094-AC-6",
    "FR-094-AC-7",
    "FR-094-AC-8",
    "FR-094-AC-9",
    "FR-098-AC-8"
)]
#[allow(
    clippy::too_many_lines,
    reason = "the release steps run in one fixed order"
)]
pub(crate) fn execute(options: &Options) -> Result<Vec<u8>, ReleaseError> {
    let here = std::env::current_dir().map_err(|_| ReleaseError::NotARepository)?;
    let git = Git { repository: &here };
    git.require_repository()
        .map_err(|_| ReleaseError::NotARepository)?;
    let top = PathBuf::from(
        git.capture(&[os("rev-parse"), os("--show-toplevel")], &[])
            .map_err(git_failed)?,
    );
    let git = Git { repository: &top };

    let tag = options.tag.as_str();
    let owner = preflight(options, &git, &top)?;
    let name = release_name(options, &git, &top)?;
    let second = second_signer(options, &top)?;

    let baseline_commit = git
        .capture(&[os("rev-parse"), os("--verify"), os("HEAD^{commit}")], &[])
        .map_err(git_failed)?;
    let record_path = format!("release/{tag}.md");
    let snapshot_path = format!("release/{tag}.snapshot.json");
    let sbom = capture_sbom(
        options,
        &top,
        &baseline_commit,
        &record_path,
        &snapshot_path,
    )?;

    let git_dir = PathBuf::from(
        git.capture(&[os("rev-parse"), os("--absolute-git-dir")], &[])
            .map_err(git_failed)?,
    );
    let state_dir = git_dir.join("engineering-assurance").join("release");
    fs::create_dir_all(&state_dir).map_err(|_| ReleaseError::Io)?;

    let snapshot_bytes = snapshot_bytes(options, &baseline_commit)?;
    let snapshot_file = state_dir.join(format!("snapshot-{tag}.json"));
    fs::write(&snapshot_file, &snapshot_bytes).map_err(|_| ReleaseError::Io)?;
    let anomalies_file = state_dir.join(format!("anomalies-{tag}.json"));
    fs::write(&anomalies_file, anomaly_report(options, &top)?).map_err(|_| ReleaseError::Io)?;

    let decision = decide(&Run {
        options,
        top: &top,
        state_dir: &state_dir,
        owner: &owner,
        name: &name,
        baseline_commit: &baseline_commit,
        record_path: &record_path,
        snapshot_path: &snapshot_path,
        snapshot_file: &snapshot_file,
        anomalies_file: &anomalies_file,
        sbom_artifact: sbom.as_ref().map(|sbom| &sbom.artifact),
    })?;

    let files = [
        (record_path.as_str(), decision.document.as_bytes()),
        (snapshot_path.as_str(), snapshot_bytes.as_slice()),
    ];
    let optional_sbom = sbom
        .as_ref()
        .map(|sbom| (sbom.artifact.artifact_ref(), sbom.bytes.as_slice()));
    let release_commit = build_release_commit(
        &git,
        &baseline_commit,
        tag,
        files.into_iter().chain(optional_sbom),
    )?;
    let blob = git
        .capture(
            &[
                os("rev-parse"),
                os("--verify"),
                os(&format!("{release_commit}:{record_path}")),
            ],
            &[],
        )
        .map_err(git_failed)?;
    let message = complete_digest(&decision.tag_message, &blob)?;

    let tag_object = git
        .write_tag(
            tag,
            &release_commit,
            &message,
            SigningRun::for_person(),
            second.as_ref(),
        )
        .map_err(second_failed)?;

    let status = match verify(&top, tag, &record_path) {
        Ok(verified) if verified.status == "released" => verified,
        Ok(verified) => {
            git.remove_written(tag, &tag_object);
            return Err(ReleaseError::NotVerified(verified.reasons));
        }
        Err(error) => {
            git.remove_written(tag, &tag_object);
            return Err(error);
        }
    };
    if options.push {
        push_tag(&git, tag)?;
    }

    let mut line = serde_json::to_vec(&json!({
        "protocol": RESULT_PROTOCOL,
        "tag": tag,
        "release_commit": release_commit,
        "baseline_commit": baseline_commit,
        "record_path": record_path,
        "snapshot_path": snapshot_path,
        "status": status.status,
        "pushed": options.push,
    }))
    .map_err(|_| ReleaseError::Encoding)?;
    line.push(b'\n');
    Ok(line)
}

/// Pushes the tag and nothing else.
fn push_tag(git: &Git<'_>, tag: &str) -> Result<(), ReleaseError> {
    let refspec = format!("refs/tags/{tag}:refs/tags/{tag}");
    let pushed = git
        .run(&[
            os("push"),
            os("--no-follow-tags"),
            os("origin"),
            os(&refspec),
        ])
        .map_err(git_failed)?;
    if pushed.status.success() {
        Ok(())
    } else {
        if pushed.status.code() == Some(1) {
            process_host::report_failure("git push", Ok(&pushed));
        }
        Err(ReleaseError::PushFailed)
    }
}

#[implements("FR-037-AC-27", "FR-098-AC-8")]
fn second_failed(error: ApprovalTagError) -> ReleaseError {
    match error {
        ApprovalTagError::SecondSignatureFailed(why) => ReleaseError::SecondSignature(why),
        ApprovalTagError::TemporaryFolder => ReleaseError::TemporaryFolder,
        other => ReleaseError::Tag(other),
    }
}

/// The companion of `--second-signature-key`, checked against the worktree's
/// allowed signers.
fn second_signer(options: &Options, top: &Path) -> Result<Option<SecondSigner>, ReleaseError> {
    let Some(key) = &options.second_signature_key else {
        return Ok(None);
    };
    if !key.is_absolute() {
        return Err(ReleaseError::SecondKeyNotAbsolute);
    }
    let source = AllowedSignersSource::File(top.join(ALLOWED_SIGNERS_PATH));
    SecondSigner::capture(top, key, &source)
        .map(Some)
        .map_err(second_failed)
}

/// Every refusal that precedes any work: the tag name, a clean tree, an unused
/// tag, a git that can sign and a signer listed for the decision owner. Returns
/// the decision owner.
fn preflight(options: &Options, git: &Git<'_>, top: &Path) -> Result<String, ReleaseError> {
    let tag = options.tag.as_str();
    check_tag_name(git, tag)?;
    if release_host::is_shallow(top).map_err(|_| ReleaseError::Git)? {
        return Err(ReleaseError::RepositoryShallow);
    }
    if !git
        .capture(
            &[os("status"), os("--porcelain"), os("--untracked-files=all")],
            &[],
        )
        .map_err(git_failed)?
        .is_empty()
    {
        return Err(ReleaseError::WorkingTreeDirty);
    }
    check_tag_absent(git, tag, options.push)?;
    git.require_signing()?;
    let owner = match &options.decision_owner {
        Some(owner) => owner.clone(),
        None => git
            .config("user.email")
            .map_err(git_failed)?
            .filter(|email| !email.is_empty())
            .ok_or(ReleaseError::DecisionOwnerMissing)?,
    };
    require_listed_signer(git, top, &owner)?;
    Ok(owner)
}

/// The release name: `--name`, else the last segment of the origin URL, else,
/// where that segment is only `origin`, the folder name of the working tree.
#[implements("FR-094-AC-7")]
fn release_name(options: &Options, git: &Git<'_>, top: &Path) -> Result<String, ReleaseError> {
    if let Some(name) = &options.name {
        return if name.trim().is_empty() {
            Err(ReleaseError::NameUnknown)
        } else {
            Ok(name.clone())
        };
    }
    git.capture(&[os("remote"), os("get-url"), os("origin")], &[])
        .ok()
        .as_deref()
        .and_then(name_of_url)
        .and_then(|segment| {
            if segment == "origin" {
                Some(top.file_name()?.to_str()?.to_owned())
            } else {
                Some(segment)
            }
        })
        .ok_or(ReleaseError::NameUnknown)
}

/// The last segment of a remote URL after a trailing `/` and a trailing `.git`
/// are removed, split at the last `/` or `:`.
#[implements("FR-094-AC-7")]
fn name_of_url(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let url = url.trim_end_matches('/');
    let segment = url.rsplit(['/', ':']).next()?;
    (!segment.is_empty()).then(|| segment.to_owned())
}

/// The output of `quoin anomaly report --json` at the clean `HEAD`. Quoin exits
/// 1 when the report lists an unreadable document and still writes the JSON, so
/// the output is kept whatever the exit status; it must be one JSON object.
#[implements("FR-094-AC-6", "FR-094-AC-11", "FR-094-AC-16")]
fn anomaly_report(options: &Options, top: &Path) -> Result<Vec<u8>, ReleaseError> {
    let unreadable = |detail: String| ReleaseError::AnomalyReportUnreadable(detail);
    let completed = process_host::run_configured(
        os(&options.quoin),
        &[os("anomaly"), os("report"), os("--json")],
        Some(top),
        &[],
        &[],
        ProcessLimits {
            timeout: ANOMALY_REPORT_TIMEOUT,
            max_output_bytes: MAX_ANOMALY_REPORT_BYTES,
        },
    )
    .map_err(|error| {
        unreadable(format!(
            "{} {}",
            options.quoin,
            process_host::failure_reason(Err(&error))
        ))
    })?;
    let report: Value = serde_json::from_slice(&completed.stdout)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| {
            MissingCommand::from_output(&options.quoin, QuoinCommand::AnomalyReport, &completed)
                .map_or_else(
                    || {
                        unreadable(format!(
                            "{} anomaly report --json did not write one JSON object; it {}",
                            options.quoin,
                            process_host::failure_reason(Ok(&completed))
                        ))
                    },
                    ReleaseError::QuoinCommandMissing,
                )
        })?;
    serde_json::to_vec(&report).map_err(|_| ReleaseError::Encoding)
}

/// How a run that gave no usable result ended and what it said: its standard
/// error, else its standard output.
fn check_tag_name(git: &Git<'_>, tag: &str) -> Result<(), ReleaseError> {
    let plain = tag.len() <= MAX_TAG_BYTES
        && tag
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    let full = format!("refs/tags/{tag}");
    if plain
        && git
            .succeeds(&["check-ref-format", &full])
            .map_err(git_failed)?
    {
        Ok(())
    } else {
        Err(ReleaseError::TagInvalid)
    }
}

/// The tag exists neither here nor, when it will be pushed, on `origin`.
fn check_tag_absent(git: &Git<'_>, tag: &str, push: bool) -> Result<(), ReleaseError> {
    let full = format!("refs/tags/{tag}");
    if git.resolve(&full).map_err(git_failed)?.is_some() {
        return Err(ReleaseError::TagExists(tag.to_owned()));
    }
    if push {
        let listed = git
            .run(&[os("ls-remote"), os("--tags"), os("origin"), os(&full)])
            .map_err(|_| ReleaseError::RemoteUnavailable)?;
        if !listed.status.success() {
            return Err(ReleaseError::RemoteUnavailable);
        }
        if !listed.stdout.is_empty() {
            return Err(ReleaseError::TagExists(tag.to_owned()));
        }
    }
    Ok(())
}

/// The configured signing key's public key is listed for `owner`.
fn require_listed_signer(git: &Git<'_>, top: &Path, owner: &str) -> Result<(), ReleaseError> {
    let configured = git
        .config("user.signingkey")
        .map_err(git_failed)?
        .ok_or(ReleaseError::SigningKeyUnreadable)?;
    let public_key = if let Some(literal) = configured.strip_prefix("key::") {
        let mut fields = literal.split_whitespace();
        fields
            .next()
            .zip(fields.next())
            .map(|(kind, body)| (kind.to_owned(), body.to_owned()))
    } else {
        let key = absolute_key_path(Path::new(&configured));
        if key.extension().is_some_and(|extension| extension == "pub") {
            read_public_key(&key)
        } else {
            read_public_key(&PathBuf::from(format!("{}.pub", key.display())))
        }
    }
    .ok_or(ReleaseError::SigningKeyUnreadable)?;
    let signers = fs::read_to_string(top.join(ALLOWED_SIGNERS_PATH)).unwrap_or_default();
    if signers.lines().any(|line| lists(line, owner, &public_key)) {
        Ok(())
    } else {
        Err(ReleaseError::SignerNotListed(owner.to_owned()))
    }
}

/// Whether one allowed-signers line names `owner` as a principal and holds the
/// key (its type token followed by its body token).
fn lists(line: &str, owner: &str, (key_type, body): &(String, String)) -> bool {
    let fields: Vec<&str> = line.split_whitespace().collect();
    fields.first().is_some_and(|first| {
        !first.starts_with('#') && first.split(',').any(|principal| principal == owner)
    }) && fields
        .windows(2)
        .any(|pair| pair[0] == key_type && pair[1] == body)
}

fn snapshot_bytes(options: &Options, baseline_commit: &str) -> Result<Vec<u8>, ReleaseError> {
    if let Some(path) = &options.snapshot {
        let unreadable =
            |detail: &str| ReleaseError::InputUnreadable(format!("{}: {detail}", path.display()));
        let metadata = fs::metadata(path).map_err(|error| unreadable(&error.to_string()))?;
        if !metadata.is_file() {
            return Err(unreadable("the path is not a regular file"));
        }
        if metadata.len() > release_decision_host::INPUT_LIMIT_BYTES {
            return Err(unreadable("the file exceeds the input limit"));
        }
        return fs::read(path).map_err(|_| ReleaseError::Io);
    }
    let mut bytes = serde_json::to_vec(&json!({
        "tag": options.tag,
        "baseline_commit": baseline_commit,
    }))
    .map_err(|_| ReleaseError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}

struct CapturedSbom {
    artifact: SbomArtifact,
    bytes: Vec<u8>,
}

#[implements("FR-094-AC-9", "FR-094-AC-10", "FR-094-AC-15")]
fn capture_sbom(
    options: &Options,
    repository: &Path,
    baseline_commit: &str,
    record_path: &str,
    snapshot_path: &str,
) -> Result<Option<CapturedSbom>, ReleaseError> {
    let Some((source, target)) = &options.sbom else {
        return Ok(None);
    };
    let invalid_path = || ReleaseError::SbomPathInvalid(target.clone());
    if !is_sbom_path(target, record_path, snapshot_path)
        || !release_host::can_add_file_at(repository, baseline_commit, target)
            .map_err(|_| ReleaseError::Git)?
    {
        return Err(invalid_path());
    }
    let unreadable =
        |detail: &str| ReleaseError::InputUnreadable(format!("{}: {detail}", source.display()));
    let mut open = fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        open.custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed());
    }
    #[cfg(windows)]
    if !fs::metadata(source)
        .map_err(|error| unreadable(&error.to_string()))?
        .is_file()
    {
        return Err(unreadable("the path is not a regular file"));
    }
    let file = open
        .open(source)
        .map_err(|error| unreadable(&error.to_string()))?;
    let metadata = file
        .metadata()
        .map_err(|error| unreadable(&error.to_string()))?;
    if !metadata.is_file() {
        return Err(unreadable("the path is not a regular file"));
    }
    if metadata.len() > MAX_SBOM_BYTES {
        return Err(unreadable("the file exceeds the input limit"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_SBOM_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(&error.to_string()))?;
    if !release_input_host::is_cyclonedx_document(&bytes) {
        return Err(ReleaseError::SbomInvalid(source.display().to_string()));
    }
    let artifact = SbomArtifact::capture(target.clone(), &bytes)
        .ok_or_else(|| unreadable("the file exceeds the input limit"))?;
    Ok(Some(CapturedSbom { artifact, bytes }))
}

struct Decision {
    document: String,
    tag_message: String,
}

/// What one `release` run knows before it asks the decision workflow.
struct Run<'a> {
    options: &'a Options,
    top: &'a Path,
    state_dir: &'a Path,
    owner: &'a str,
    name: &'a str,
    baseline_commit: &'a str,
    record_path: &'a str,
    snapshot_path: &'a str,
    snapshot_file: &'a Path,
    anomalies_file: &'a Path,
    sbom_artifact: Option<&'a SbomArtifact>,
}

/// `present`, then `decide` with the choice `release`.
#[implements("FR-094-AC-9", "FR-094-AC-13")]
fn decide(run: &Run<'_>) -> Result<Decision, ReleaseError> {
    let Run {
        options,
        top,
        state_dir,
        owner,
        name,
        baseline_commit,
        record_path,
        snapshot_path,
        snapshot_file,
        anomalies_file,
        sbom_artifact,
    } = *run;
    let skill_root = options
        .skill_root
        .clone()
        .unwrap_or_else(default_skill_root);
    let run_id = format!(
        "release-{}-{}",
        options.tag,
        &baseline_commit[..baseline_commit.len().min(12)]
    );
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let mut identity = json!({
        "protocol": DECISION_REQUEST_PROTOCOL,
        "state_dir": state_dir,
        "skill_root": skill_root,
        "ix_flow_executable": options.ix_flow,
        "run_id": run_id,
        "decision_owner": owner,
        "repository": top,
        "name": name,
        "baseline_commit": baseline_commit,
        "snapshot_path": snapshot_path,
    });
    if let Some(artifact) = sbom_artifact {
        identity["sbom_artifact"] = json!(artifact);
    }
    let with = |extra: Value| {
        let mut request = identity.clone();
        if let (Some(request), Some(extra)) = (request.as_object_mut(), extra.as_object()) {
            request.extend(extra.clone());
        }
        request
    };
    let present = with(json!({
        "operation": "present",
        "release_id": format!("REL-{seconds}"),
        "record_path": record_path,
        "snapshot_file": snapshot_file,
        "anomalies": anomalies_file,
        "evidence_status": options.evidence_status.as_deref().map(absolute),
        "soup_report": options.soup_report.as_deref().map(absolute),
    }));
    let presentation = run_decision(&present)?;
    if let Some(inputs) = presentation["replaced"]["inputs"].as_array() {
        let names: Vec<&str> = inputs.iter().filter_map(Value::as_str).collect();
        writeln!(
            std::io::stderr().lock(),
            "This run replaces what an earlier try for this tag and commit showed: {}",
            names.join(", ")
        )
        .map_err(|_| ReleaseError::Io)?;
    }
    if let Some(artifact) = sbom_artifact {
        if presentation["presentation"].get("sbom_artifact") != Some(&json!(artifact)) {
            return Err(ReleaseError::DecisionIncomplete);
        }
        writeln!(
            std::io::stderr().lock(),
            "Release SBOM\n  Artifact: {:?}\n  Media type: {}\n  Digest: {}",
            artifact.artifact_ref(),
            artifact.media_type(),
            artifact.digest()
        )
        .map_err(|_| ReleaseError::Io)?;
    }
    let decide = with(json!({
        "operation": "decide",
        "choice": "release",
        "meaning": RELEASE_MEANING,
        "accepted_anomalies": options.accept_anomalies,
        "presentation_sha256": presentation["presentation_sha256"],
    }));
    let output = run_decision(&decide)?;
    let release = &output["release"];
    let text = |name: &str| release[name].as_str().map(str::to_owned);
    match (text("document"), text("tag_message"), text("record_path")) {
        (Some(document), Some(tag_message), Some(path)) if path == record_path => Ok(Decision {
            document,
            tag_message,
        }),
        _ => Err(ReleaseError::DecisionIncomplete),
    }
}

/// `path` as an absolute path, which the decision workflow requires.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn run_decision(request: &Value) -> Result<Value, ReleaseError> {
    // The id of this command comes from the clock, so a run keeps its first.
    let bytes = release_decision_host::execute(request.to_string().as_bytes(), ReleaseId::OfTheRun)
        .map_err(|error| ReleaseError::Decision {
            code: error.code(),
            message: error.to_string(),
        })?;
    serde_json::from_slice(&bytes).map_err(|_| ReleaseError::DecisionIncomplete)
}

fn default_skill_root() -> PathBuf {
    let home = std::env::var_os("IX_HOME").map_or_else(
        || Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".ix"),
        PathBuf::from,
    );
    home.join("filament/modules/engineering-assurance/skills/assurance-onboarding")
}

/// The release commit of FR-047: one parent, the baseline commit, and the
/// declared files. It is built on a private index, so no branch, index or working
/// file changes.
#[implements("FR-094-AC-1", "FR-094-AC-9")]
fn build_release_commit<'a>(
    git: &Git<'_>,
    baseline_commit: &str,
    tag: &str,
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<String, ReleaseError> {
    let scratch = tempfile::tempdir().map_err(|_| ReleaseError::Io)?;
    let index = scratch.path().join("index");
    let environment = [(os("GIT_INDEX_FILE"), index.as_os_str())];
    git.capture(&[os("read-tree"), os(baseline_commit)], &environment)
        .map_err(git_failed)?;
    for (position, (path, bytes)) in files.into_iter().enumerate() {
        let source = scratch.path().join(format!("file-{position}"));
        fs::write(&source, bytes).map_err(|_| ReleaseError::Io)?;
        let blob = git
            .capture(
                &[
                    os("hash-object"),
                    os("-w"),
                    os("--no-filters"),
                    os("--"),
                    source.as_os_str(),
                ],
                &[],
            )
            .map_err(git_failed)?;
        let entry = format!("100644,{blob},{path}");
        git.capture(
            &[
                os("update-index"),
                os("--add"),
                os("--cacheinfo"),
                os(&entry),
            ],
            &environment,
        )
        .map_err(git_failed)?;
    }
    let tree = git
        .capture(&[os("write-tree")], &environment)
        .map_err(git_failed)?;
    git.capture(
        &[
            os("-c"),
            os("commit.gpgsign=false"),
            os("commit-tree"),
            os(&tree),
            os("-p"),
            os(baseline_commit),
            os("-m"),
            os(&format!("Release {tag}")),
        ],
        &[],
    )
    .map_err(git_failed)
}

/// The tag message with the open digest line completed with the blob id git
/// reported.
fn complete_digest(message: &str, blob: &str) -> Result<String, ReleaseError> {
    let open = format!("{RECORD_DIGEST_TRAILER}: git-blob:");
    let mut found = false;
    let completed: Vec<String> = message
        .split_inclusive('\n')
        .map(|line| {
            if line.trim_end_matches('\n') == open {
                found = true;
                format!("{open}{blob}\n")
            } else {
                line.to_owned()
            }
        })
        .collect();
    if found {
        Ok(completed.concat())
    } else {
        Err(ReleaseError::TagMessageInvalid)
    }
}

struct Verified {
    status: String,
    reasons: String,
}

/// `release-verify` in process against the allowed-signers file of the
/// repository.
fn verify(top: &Path, tag: &str, record_path: &str) -> Result<Verified, ReleaseError> {
    let request = json!({
        "protocol": VERIFY_REQUEST_PROTOCOL,
        "repository": top,
        "tag": tag,
        "record_path": record_path,
        "allowed_signers": top.join(ALLOWED_SIGNERS_PATH),
    });
    let bytes = release_host::execute(request.to_string().as_bytes())
        .map_err(|error| ReleaseError::NotVerified(format!("{} ({})", error.code(), error)))?;
    let result: Value = serde_json::from_slice(&bytes).map_err(|_| ReleaseError::Git)?;
    Ok(Verified {
        status: result["status"].as_str().unwrap_or("unknown").to_owned(),
        reasons: result["reasons"].to_string(),
    })
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{failing_program, take_reports};

    fn git_in(repository: &Path, arguments: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(repository)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
            ])
            .args(arguments)
            .status()
            .expect("git runs");
        assert!(status.success(), "{arguments:?}");
    }

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_push_and_an_unreadable_origin_show_gits_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        let origin = directory.path().join("origin.git");
        let work = directory.path().join("work");
        fs::create_dir_all(&origin).expect("origin");
        fs::create_dir_all(&work).expect("work");
        git_in(&work, &["init", "--quiet"]);
        git_in(
            &work,
            &[
                "commit",
                "--quiet",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                "base",
            ],
        );
        git_in(&work, &["-c", "tag.gpgSign=false", "tag", "v1"]);
        let git = Git { repository: &work };

        assert!(check_tag_absent(&git, "v2", true).is_err());
        let reports = take_reports();
        assert!(reports.contains("origin"), "{reports}");
        assert!(push_tag(&git, "v1").is_err());
        let reports = take_reports();
        assert!(reports.contains("origin"), "{reports}");
        git_in(&origin, &["init", "--quiet", "--bare"]);
        let hook = origin.join("hooks/pre-receive");
        fs::copy(failing_program(directory.path()), &hook).expect("rejecting hook");
        git_in(
            &work,
            &[
                "remote",
                "add",
                "origin",
                origin.to_str().expect("UTF-8 path"),
            ],
        );
        assert!(matches!(
            push_tag(&git, "v1"),
            Err(ReleaseError::PushFailed)
        ));
        let reports = take_reports();
        assert!(reports.contains("stand-in-program-reason"), "{reports}");
    }
}
