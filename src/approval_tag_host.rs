// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `approval-tag` command (FR-042).
//!
//! The request is checked, the record file is resolved, and `git tag -s` writes
//! the one tag through the caller's own git configuration. Programs are found in
//! the absolute entries of `PATH` alone. The git subcommands are `rev-parse`,
//! `check-ref-format`, `config --get`, `var`, `tag -s`, `cat-file tag` and
//! `update-ref -d` of the tag this run wrote: nothing is pushed and no
//! configuration is written. The tag is signed by the program the caller's
//! configuration names; a request that names a companion key also has
//! `ssh-keygen` make and check the second signature of FR-098.

use std::{
    ffi::{OsStr, OsString},
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use engineering_assurance::approval_tag::{
    SigningSetting, compose_message, is_meaning, is_record_digest, is_trailer_record_value,
    signing_deadline_seconds, signing_refusal, tag_is_signed,
};
use engineering_assurance::approval_verify::SigningGesture;
use engineering_assurance::second_signature::{
    SECOND_SIGNATURE_NAMESPACE, append_carrier, carrier_value, tag_payload,
};
use engineering_assurance::signature_verify::{is_plain_revision, split_tag_object};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::process_host::{self, CompletedProcess, ProcessError, ProcessLimits};
use crate::signature_verify_host::{
    AllowedSignersSnapshot, AllowedSignersSource, CaptureFailure, REMOVED_ENVIRONMENT,
    capture_allowed_signers, resolve_program, written_second_verifies,
};

const REQUEST_PROTOCOL: &str = "engineering-assurance.approval-tag-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.approval-tag-result/v1";
/// The only `record_type` a record may carry.
const RECORD_TYPE: &str = "change_assurance";
/// The only `schema_version` a record may carry.
const RECORD_SCHEMA_VERSION: u64 = 2;
/// Largest accepted record file in bytes.
const MAX_RECORD_BYTES: u64 = 8 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
/// Wall-clock limit of every git run that does not sign.
const PROCESS_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    protocol: String,
    pub(crate) repository: PathBuf,
    pub(crate) tag: String,
    #[serde(default = "head")]
    revision: String,
    record: PathBuf,
    pub(crate) record_id: String,
    pub(crate) record_digest: String,
    meaning: String,
    /// A `null` is refused like any other value that is not one of the three.
    #[serde(default, deserialize_with = "present")]
    gesture: Option<SigningGesture>,
    /// The companion key file of a second signature.
    #[serde(default, deserialize_with = "present")]
    second_signature_key: Option<PathBuf>,
    /// The signers the second signature is checked against.
    #[serde(default, deserialize_with = "present")]
    allowed_signers: Option<String>,
}

/// An optional member that, when written, holds a value: `null` is refused.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn head() -> String {
    "HEAD".to_owned()
}

#[derive(Serialize)]
struct ResultLine<'a> {
    protocol: &'static str,
    status: &'static str,
    tag: &'a str,
    tag_object: &'a str,
    target: &'a str,
    record_id: &'a str,
    record_digest: &'a str,
    meaning: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    gesture: Option<SigningGesture>,
}

/// How the git run that signs is hosted (FR-085).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SigningRun {
    /// Whether git takes the terminal and passes its standard error through.
    interactive: bool,
    /// The wall-clock limit passed to the process host.
    deadline: Duration,
}

impl SigningRun {
    /// The run of a person's touch or PIN: the terminal in the foreground when
    /// the process has one, and the longer deadline of a declared gesture.
    pub(crate) fn for_person() -> Self {
        Self {
            interactive: process_host::has_controlling_terminal(),
            deadline: Duration::from_secs(signing_deadline_seconds(Some(
                SigningGesture::DeviceTouch,
            ))),
        }
    }

    pub(crate) const fn for_gesture(gesture: Option<SigningGesture>) -> Self {
        Self {
            interactive: gesture.is_some(),
            deadline: Duration::from_secs(signing_deadline_seconds(gesture)),
        }
    }

    /// The limit of the companion's `ssh-keygen`: without the terminal nobody
    /// can answer it, so it has the limit of an unattended run.
    #[implements("FR-098-AC-13")]
    const fn companion_deadline(self) -> Duration {
        if self.interactive {
            self.deadline
        } else {
            Duration::from_secs(signing_deadline_seconds(None))
        }
    }
}

/// Why a second signature was not made or not accepted. No variant holds a key
/// path or child output.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub(crate) enum SecondFailure {
    #[error("the allowed signers could not be read")]
    SignersUnread,
    #[error("ssh-keygen did not sign with the companion key")]
    NotSigned,
    #[error(
        "ssh-keygen did not sign with the companion key, and this run cannot prompt: hold the key in ssh-agent, or run in a terminal (approval-tag also needs a `gesture`)"
    )]
    NotSignedWithoutPrompt,
    #[error("the second signature of the written tag did not verify, and the tag was removed")]
    NotVerified,
}

/// Typed refusal that writes no tag.
#[derive(Debug, Error)]
pub(crate) enum ApprovalTagError {
    /// The request is not readable JSON.
    #[error("approval-tag request is not readable JSON")]
    Unreadable,
    /// The request is JSON that is not an exact approval-tag request.
    #[error("approval-tag request is not an exact approval-tag request")]
    Invalid,
    /// The record file does not resolve to the change-assurance record named.
    #[error(
        "approval-tag record is not a readable schema 2 change-assurance record file of at most 8 MiB with the requested record_id"
    )]
    RecordUnresolved,
    /// The repository directory is not a git repository.
    #[error("approval-tag repository is not a git repository")]
    RepositoryUnavailable,
    /// The tag name is not a valid bare tag name.
    #[error("approval-tag tag is not a valid bare tag name")]
    TagInvalid,
    /// A tag of that name exists.
    #[error("approval-tag tag already exists; it is never replaced")]
    TagExists,
    /// The revision to tag does not resolve to a commit.
    #[error("approval-tag revision does not resolve to a commit")]
    RevisionUnresolved,
    /// The git configuration cannot sign a verifiable tag.
    #[error(
        "approval-tag needs a git signing configuration: git config `{}` is missing or unsupported",
        .0.key()
    )]
    SigningUnconfigured(SigningSetting),
    /// `git tag -s` did not create a signed tag.
    #[error(
        "approval-tag: git tag -s did not create a signed tag (signing key, program or ref update failed, the signer denied, or it timed out; without a request `gesture` the signer must be non-interactive); no tag was left"
    )]
    CreateFailed,
    /// The second signature could not be made, or the written tag's did not
    /// verify. The message holds no key path and no child output.
    #[error("approval-tag second signature failed: {0}; no tag of this run was left")]
    SecondSignatureFailed(SecondFailure),
    /// The temporary folder cannot hold the private copy of the companion
    /// signer list.
    #[error("approval-tag cannot write its temporary folder")]
    TemporaryFolder,
    /// The message file could not be prepared locally.
    #[error("approval-tag could not prepare its message file")]
    LocalIo,
    /// Git could not be started, timed out or produced too much output.
    #[error("approval-tag could not run git from an absolute PATH entry")]
    GitUnavailable,
    /// Git answered a query with a status or output the command does not know.
    #[error("approval-tag could not read git's answer")]
    GitFailed,
    /// The result cannot be encoded.
    #[error("approval-tag result cannot be encoded")]
    ResultEncoding,
}

impl ApprovalTagError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "approval_tag_request_unreadable",
            Self::Invalid => "approval_tag_request_invalid",
            Self::RecordUnresolved => "approval_tag_record_unresolved",
            Self::RepositoryUnavailable => "approval_tag_repository_unavailable",
            Self::TagInvalid => "approval_tag_tag_invalid",
            Self::TagExists => "approval_tag_tag_exists",
            Self::RevisionUnresolved => "approval_tag_revision_unresolved",
            Self::SigningUnconfigured(_) => "approval_tag_signing_unconfigured",
            Self::CreateFailed => "approval_tag_create_failed",
            Self::SecondSignatureFailed(_) => "approval_tag_second_signature_failed",
            Self::TemporaryFolder => "approval_tag_temporary_folder_unwritable",
            Self::LocalIo => "approval_tag_local_io_failed",
            Self::GitUnavailable => "approval_tag_git_unavailable",
            Self::GitFailed => "approval_tag_git_failed",
            Self::ResultEncoding => "approval_tag_result_encoding_failed",
        }
    }
}

/// Runs one request document and returns the result line.
pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ApprovalTagError> {
    let request = Request::parse(bytes)?;
    let second = request.second()?;
    let git = Git {
        repository: &request.repository,
    };
    let target = request.prepare(&git)?;
    git.require_signing()?;
    let second = second
        .map(|(key, source)| SecondSigner::capture(git.repository, key, &source))
        .transpose()?;
    let tag_object = git.write_tag(
        &request.tag,
        &target,
        &request.message(),
        SigningRun::for_gesture(request.gesture),
        second.as_ref(),
    )?;
    request.created(&tag_object, &target)
}

impl Request {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, ApprovalTagError> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| ApprovalTagError::Unreadable)?;
        let request: Self = serde_json::from_value(value).map_err(|_| ApprovalTagError::Invalid)?;
        if request.protocol != REQUEST_PROTOCOL
            || !request.repository.is_absolute()
            || !request.record.is_absolute()
            || !is_plain_revision(&request.tag)
            || !is_plain_revision(&request.revision)
            || !is_trailer_record_value(&request.record_id)
            || !is_record_digest(&request.record_digest)
            || !is_meaning(&request.meaning)
        {
            return Err(ApprovalTagError::Invalid);
        }
        Ok(request)
    }

    fn second(&self) -> Result<Option<(&Path, AllowedSignersSource)>, ApprovalTagError> {
        match (&self.second_signature_key, &self.allowed_signers) {
            (None, None) => Ok(None),
            (Some(key), Some(source)) if key.is_absolute() => Ok(Some((
                key,
                AllowedSignersSource::parse(source).ok_or(ApprovalTagError::Invalid)?,
            ))),
            _ => Err(ApprovalTagError::Invalid),
        }
    }

    #[cfg(feature = "guided-approval")]
    pub(crate) fn is_guided_touch(&self) -> bool {
        self.gesture == Some(SigningGesture::DeviceTouch)
            && self.second_signature_key.is_none()
            && self.allowed_signers.is_none()
    }

    pub(crate) fn prepare(&self, git: &Git<'_>) -> Result<String, ApprovalTagError> {
        // A name `refs/...` would create `refs/tags/refs/...`, not the tag named.
        if self.tag.starts_with("refs/") {
            return Err(ApprovalTagError::TagInvalid);
        }
        resolve_record(&self.record, &self.record_id)?;
        git.require_repository()?;
        let full_name = format!("refs/tags/{}", self.tag);
        if !git.succeeds(&["check-ref-format", &full_name])? {
            return Err(ApprovalTagError::TagInvalid);
        }
        if git.resolve(&full_name)?.is_some() {
            return Err(ApprovalTagError::TagExists);
        }
        // A resolved bare name would be ambiguous when verifying the new tag.
        if git.resolve(&self.tag)?.is_some() {
            return Err(ApprovalTagError::TagInvalid);
        }
        git.resolve(&format!("{}^{{commit}}", self.revision))?
            .ok_or(ApprovalTagError::RevisionUnresolved)
    }

    pub(crate) fn message(&self) -> String {
        compose_message(
            &self.record_id,
            &self.record_digest,
            &self.meaning,
            self.gesture,
        )
    }

    pub(crate) fn created(
        &self,
        tag_object: &str,
        target: &str,
    ) -> Result<Vec<u8>, ApprovalTagError> {
        let mut line = serde_json::to_vec(&ResultLine {
            protocol: RESULT_PROTOCOL,
            status: "created",
            tag: &self.tag,
            tag_object,
            target,
            record_id: &self.record_id,
            record_digest: &self.record_digest,
            meaning: &self.meaning,
            gesture: self.gesture,
        })
        .map_err(|_| ApprovalTagError::ResultEncoding)?;
        line.push(b'\n');
        Ok(line)
    }
}

/// Checks that `path` is the change-assurance record `record_id`: a regular
/// UTF-8 JSON file of at most [`MAX_RECORD_BYTES`] holding an object with
/// `schema_version` 2, `record_type` `change_assurance`, `record_id` equal to
/// `record_id`, and a `review_workflow` object with a `signed_approval` object.
/// The record's digest is never computed: the caller supplies it and Quoin's
/// verification compares it with the stored bytes.
#[implements("FR-042-AC-7")]
fn resolve_record(path: &Path, record_id: &str) -> Result<(), ApprovalTagError> {
    fn unresolved<E>(_: E) -> ApprovalTagError {
        ApprovalTagError::RecordUnresolved
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A FIFO swapped in before the open must not block it.
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed());
    }
    #[cfg(windows)]
    if !std::fs::metadata(path).map_err(unresolved)?.is_file() {
        return Err(ApprovalTagError::RecordUnresolved);
    }
    let file = options.open(path).map_err(unresolved)?;
    let metadata = file.metadata().map_err(unresolved)?;
    if !metadata.is_file() || metadata.len() > MAX_RECORD_BYTES {
        return Err(ApprovalTagError::RecordUnresolved);
    }
    let mut bytes = Vec::new();
    file.take(MAX_RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unresolved)?;
    if u64::try_from(bytes.len()).map_or(true, |len| len > MAX_RECORD_BYTES) {
        return Err(ApprovalTagError::RecordUnresolved);
    }
    let record: serde_json::Value = serde_json::from_slice(&bytes).map_err(unresolved)?;
    let text = |name: &str| record.get(name).and_then(serde_json::Value::as_str);
    let has_policy = record
        .get("review_workflow")
        .and_then(|workflow| workflow.get("signed_approval"))
        .is_some_and(serde_json::Value::is_object);
    if record
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        == Some(RECORD_SCHEMA_VERSION)
        && text("record_type") == Some(RECORD_TYPE)
        && text("record_id") == Some(record_id)
        && has_policy
    {
        Ok(())
    } else {
        Err(ApprovalTagError::RecordUnresolved)
    }
}

/// The companion key of a second signature and the signers the signature must
/// verify against. The key file is never opened here; `ssh-keygen` reads it.
pub(crate) struct SecondSigner {
    key: PathBuf,
    signers: AllowedSignersSnapshot,
}

impl SecondSigner {
    /// Captures `source` before anything is signed.
    #[implements("FR-037-AC-27")]
    pub(crate) fn capture(
        repository: &Path,
        key: &Path,
        source: &AllowedSignersSource,
    ) -> Result<Self, ApprovalTagError> {
        let signers =
            capture_allowed_signers(repository, source).map_err(|failure| match failure {
                CaptureFailure::TemporaryFolder => ApprovalTagError::TemporaryFolder,
                CaptureFailure::Invalid | CaptureFailure::Git(_) => {
                    ApprovalTagError::SecondSignatureFailed(SecondFailure::SignersUnread)
                }
            })?;
        Ok(Self {
            key: key.to_path_buf(),
            signers,
        })
    }

    /// The carrier value of a signature of `payload` by the companion key,
    /// made by `ssh-keygen` in a private directory with a null standard input
    /// and only the variables a key or an agent needs. A run with the terminal
    /// may also prompt through the caller's askpass program. A run without it
    /// is given an askpass that cannot start: `ssh-keygen` then fails at once
    /// instead of opening a terminal and being stopped there.
    #[implements("FR-098-AC-8", "FR-098-AC-13")]
    fn sign(&self, payload: &str, signing: SigningRun) -> Option<String> {
        let directory = tempfile::tempdir().ok()?;
        let payload_path = directory.path().join("payload");
        std::fs::write(&payload_path, payload).ok()?;
        let (executable, path) = resolve_program("ssh-keygen").ok()?;
        let inherited: &[&str] = if signing.interactive {
            &[
                "HOME",
                "SSH_AUTH_SOCK",
                "SSH_ASKPASS",
                "SSH_ASKPASS_REQUIRE",
                "DISPLAY",
            ]
        } else {
            &["HOME", "SSH_AUTH_SOCK"]
        };
        let mut set: Vec<(OsString, OsString)> = vec![("PATH".into(), path)];
        set.extend(
            inherited
                .iter()
                .filter_map(|name| Some(((*name).into(), std::env::var_os(name)?))),
        );
        if !signing.interactive {
            set.push(("SSH_ASKPASS".into(), "/dev/null".into()));
            set.push(("SSH_ASKPASS_REQUIRE".into(), "force".into()));
        }
        let removed: Vec<OsString> = std::env::vars_os()
            .map(|(name, _)| name)
            .filter(|name| set.iter().all(|(set_name, _)| set_name != name))
            .collect();
        let set: Vec<(&OsStr, &OsStr)> = set
            .iter()
            .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
            .collect();
        let removed: Vec<&OsStr> = removed.iter().map(OsString::as_os_str).collect();
        let arguments = [
            OsStr::new("-Y"),
            OsStr::new("sign"),
            OsStr::new("-n"),
            OsStr::new(SECOND_SIGNATURE_NAMESPACE),
            OsStr::new("-f"),
            self.key.as_os_str(),
            payload_path.as_os_str(),
        ];
        let limits = ProcessLimits {
            timeout: signing.companion_deadline(),
            max_output_bytes: MAX_OUTPUT_BYTES,
        };
        let run = if signing.interactive {
            process_host::run_configured_foreground
        } else {
            process_host::run_configured
        };
        let output = process_host::watched(
            "ssh-keygen -Y sign",
            &[0],
            run(
                executable.as_os_str(),
                &arguments,
                Some(directory.path()),
                &set,
                &removed,
                limits,
            ),
        )
        .ok()?;
        if !output.status.success() {
            return None;
        }
        let armored = std::fs::read_to_string(directory.path().join("payload.sig")).ok()?;
        carrier_value(&armored)
    }
}

/// Environment variables of a git run, held as owned values.
type Variables = Vec<(&'static str, String)>;

/// The committer variables that make git write exactly the tagger line `ident`
/// (`Name <email> seconds zone`, as `git var` prints it).
fn committer_variables(ident: &str) -> Option<[(&'static str, String); 3]> {
    let (name, rest) = ident.split_once(" <")?;
    let (email, date) = rest.rsplit_once("> ")?;
    Some([
        ("GIT_COMMITTER_NAME", name.to_owned()),
        ("GIT_COMMITTER_EMAIL", email.to_owned()),
        ("GIT_COMMITTER_DATE", format!("@{date}")),
    ])
}

/// Borrowed form of an environment held as owned values.
fn borrowed<'a>(environment: &'a [(&'static str, String)]) -> Vec<(&'a OsStr, &'a OsStr)> {
    environment
        .iter()
        .map(|(name, value)| (OsStr::new(*name), OsStr::new(value)))
        .collect()
}

pub(crate) struct Git<'a> {
    pub(crate) repository: &'a Path,
}

impl Git<'_> {
    /// Runs git in the repository with the caller's own configuration: the
    /// system, global and repository files are read as `git tag -s` run by hand
    /// reads them. Only the repository-selecting variables are removed, and
    /// `PATH` is cut to its absolute entries so that neither git nor the signing
    /// program it starts is found inside the repository.
    pub(crate) fn run(&self, arguments: &[&OsStr]) -> Result<CompletedProcess, ApprovalTagError> {
        self.run_with_environment(arguments, &[])
    }

    /// As [`Self::run`], with extra environment variables for the one run.
    pub(crate) fn run_with_environment(
        &self,
        arguments: &[&OsStr],
        environment: &[(&OsStr, &OsStr)],
    ) -> Result<CompletedProcess, ApprovalTagError> {
        process_host::watched(
            "git",
            &[0, 1],
            self.run_hosted(arguments, None, environment),
        )
        .map_err(|error| match error {
            ProcessError::Unavailable { .. }
            | ProcessError::TimedOut { .. }
            | ProcessError::OutputTooLarge { .. } => ApprovalTagError::GitUnavailable,
            ProcessError::PipeUnavailable { .. }
            | ProcessError::Observation { .. }
            | ProcessError::OutputUnreadable { .. } => ApprovalTagError::GitFailed,
        })
    }

    /// The standard output of a git run that must exit 0, without its final
    /// newline.
    pub(crate) fn capture(
        &self,
        arguments: &[&OsStr],
        environment: &[(&OsStr, &OsStr)],
    ) -> Result<String, ApprovalTagError> {
        let output = self.run_with_environment(arguments, environment)?;
        if !output.status.success() {
            if output.status.code() == Some(1) {
                process_host::report_failure("git", Ok(&output));
            }
            return Err(ApprovalTagError::GitFailed);
        }
        String::from_utf8(output.stdout)
            .map(|text| text.trim_end_matches('\n').to_owned())
            .map_err(|_| ApprovalTagError::GitFailed)
    }

    fn run_raw(&self, arguments: &[&OsStr]) -> Result<CompletedProcess, ProcessError> {
        self.run_hosted(arguments, None, &[])
    }

    /// Runs git as `run_raw` does, or, for the `tag -s` run of a request that
    /// declares a gesture, with the terminal and the longer deadline of FR-085.
    /// `SSH_AUTH_SOCK`, `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE` and `DISPLAY` are
    /// inherited, as for every run.
    fn run_hosted(
        &self,
        arguments: &[&OsStr],
        signing: Option<SigningRun>,
        extra_environment: &[(&OsStr, &OsStr)],
    ) -> Result<CompletedProcess, ProcessError> {
        let (git, path) = resolve_program("git")?;
        // A variable the caller sets for this one run is not also removed.
        let removed: Vec<&OsStr> = REMOVED_ENVIRONMENT
            .iter()
            .map(OsStr::new)
            .filter(|name| extra_environment.iter().all(|(set, _)| set != name))
            .collect();
        let mut environment = vec![
            (OsStr::new("PATH"), path.as_os_str()),
            (OsStr::new("GIT_OPTIONAL_LOCKS"), OsStr::new("0")),
        ];
        environment.extend_from_slice(extra_environment);
        let limits = |timeout| ProcessLimits {
            timeout,
            max_output_bytes: MAX_OUTPUT_BYTES,
        };
        match signing {
            Some(SigningRun {
                interactive: true,
                deadline,
            }) => process_host::run_configured_foreground(
                git.as_os_str(),
                arguments,
                Some(self.repository),
                &environment,
                &removed,
                limits(deadline),
            ),
            Some(SigningRun {
                interactive: false,
                deadline,
            }) => process_host::run_configured(
                git.as_os_str(),
                arguments,
                Some(self.repository),
                &environment,
                &removed,
                limits(deadline),
            ),
            None => process_host::run_configured(
                git.as_os_str(),
                arguments,
                Some(self.repository),
                &environment,
                &removed,
                limits(PROCESS_TIMEOUT),
            ),
        }
    }

    /// Whether `git <arguments>` exits 0; exit 1 is "no", anything else is
    /// unreadable.
    pub(crate) fn succeeds(&self, arguments: &[&str]) -> Result<bool, ApprovalTagError> {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        match self.run(&arguments)?.status.code() {
            Some(0) => Ok(true),
            Some(1 | 128) => Ok(false),
            _ => Err(ApprovalTagError::GitFailed),
        }
    }

    pub(crate) fn require_repository(&self) -> Result<(), ApprovalTagError> {
        if !self.repository.is_dir() {
            return Err(ApprovalTagError::RepositoryUnavailable);
        }
        if self.succeeds(&["rev-parse", "--git-dir"])? {
            Ok(())
        } else {
            Err(ApprovalTagError::RepositoryUnavailable)
        }
    }

    /// The full object id `expression` names, or `None` when it names nothing.
    pub(crate) fn resolve(&self, expression: &str) -> Result<Option<String>, ApprovalTagError> {
        let arguments = [
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            expression,
        ]
        .map(OsStr::new);
        let output = self.run(&arguments)?;
        match output.status.code() {
            Some(0) => String::from_utf8(output.stdout)
                .ok()
                .map(|text| text.trim_end_matches('\n').to_owned())
                .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(Some)
                .ok_or(ApprovalTagError::GitFailed),
            Some(1) => Ok(None),
            _ => Err(ApprovalTagError::GitFailed),
        }
    }

    /// The value of `key` in the configuration git itself would read, or `None`
    /// when it is unset.
    pub(crate) fn config(&self, key: &str) -> Result<Option<String>, ApprovalTagError> {
        let arguments = ["config", "--get", key].map(OsStr::new);
        let output = self.run(&arguments)?;
        match output.status.code() {
            Some(0) => String::from_utf8(output.stdout)
                .map(|text| Some(text.trim_end_matches('\n').to_owned()))
                .map_err(|_| ApprovalTagError::GitFailed),
            Some(1) => Ok(None),
            _ => Err(ApprovalTagError::GitFailed),
        }
    }

    /// Refuses before any tag is written when git's configuration cannot sign a
    /// tag that `approval-verify` can verify.
    pub(crate) fn require_signing(&self) -> Result<(), ApprovalTagError> {
        let format = self.config("gpg.format")?;
        let (key, command) = if format.as_deref() == Some("ssh") {
            (
                self.config("user.signingkey")?,
                self.config("gpg.ssh.defaultKeyCommand")?,
            )
        } else {
            (None, None)
        };
        let program = if format.as_deref() == Some("x509") {
            self.config("gpg.x509.program")?
        } else {
            None
        };
        signing_refusal(
            format.as_deref(),
            key.as_deref(),
            command.as_deref(),
            program.as_deref(),
        )
        .map_or(Ok(()), |setting| {
            Err(ApprovalTagError::SigningUnconfigured(setting))
        })
    }

    /// Writes the signed tag `name` of the commit `target` with `message` and
    /// returns the id of the tag object. The tagger line is fixed first, so the
    /// payload of the tag is known before it is written. With `second`, the
    /// companion signs that payload, the message gains the carrier, git signs
    /// last and the written tag's second signature is verified. A failure
    /// leaves no tag of this run.
    #[implements("FR-098-AC-8", "FR-098-AC-11", "FR-098-AC-12", "FR-042-AC-3")]
    pub(crate) fn write_tag(
        &self,
        name: &str,
        target: &str,
        message: &str,
        signing: SigningRun,
        second: Option<&SecondSigner>,
    ) -> Result<String, ApprovalTagError> {
        let failed = || {
            if second.is_some() {
                ApprovalTagError::SecondSignatureFailed(SecondFailure::NotSigned)
            } else {
                ApprovalTagError::CreateFailed
            }
        };
        let (environment, tagger) = self.fixed_tagger(second.is_some())?;
        let payload_of = |message: &str| tag_payload(target, "commit", name, &tagger, message);
        let carried;
        let message = match second {
            Some(second) => {
                let signed = payload_of(message).ok_or_else(failed)?;
                let value = second.sign(&signed, signing).ok_or({
                    ApprovalTagError::SecondSignatureFailed(if signing.interactive {
                        SecondFailure::NotSigned
                    } else {
                        SecondFailure::NotSignedWithoutPrompt
                    })
                })?;
                carried = append_carrier(message, &value).ok_or_else(failed)?;
                carried.as_str()
            }
            None => message,
        };
        let expected = payload_of(message).ok_or_else(failed)?;
        let environment = borrowed(&environment);
        self.create(name, target, message, signing, &environment, &expected)?;
        let id = self.created_signed(name, &expected)?;
        if let Some(second) = second {
            let verified = self.tag_object(&id).is_some_and(|object| {
                written_second_verifies(self.repository, &second.signers, &object)
            });
            if !verified {
                self.remove_written(name, &id);
                return Err(ApprovalTagError::SecondSignatureFailed(
                    SecondFailure::NotVerified,
                ));
            }
        }
        Ok(id)
    }

    /// The tagger line git will write, as git itself resolves the committer
    /// identity, and the environment that keeps it so. With `sampled`, the date
    /// is the one time sampled here, in UTC.
    pub(crate) fn fixed_tagger(
        &self,
        sampled: bool,
    ) -> Result<(Variables, String), ApprovalTagError> {
        let arguments = ["var", "GIT_COMMITTER_IDENT"].map(OsStr::new);
        let mut environment = Vec::new();
        if sampled {
            let seconds = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| ApprovalTagError::LocalIo)?
                .as_secs();
            environment.push(("GIT_COMMITTER_DATE", format!("@{seconds} +0000")));
        }
        let ident = self
            .capture(&arguments, &borrowed(&environment))
            .map_err(|_| ApprovalTagError::CreateFailed)?;
        let environment = committer_variables(&ident)
            .ok_or(ApprovalTagError::CreateFailed)?
            .to_vec();
        let tagger = self
            .capture(&arguments, &borrowed(&environment))
            .map_err(|_| ApprovalTagError::CreateFailed)?;
        Ok((environment, tagger))
    }

    /// `git tag -s` of `target` as `name` with `message`. Signing goes through
    /// the caller's configuration alone: no key, program or format is passed,
    /// and `-f` is never passed, so an existing tag is never replaced.
    fn create(
        &self,
        name: &str,
        target: &str,
        message: &str,
        signing: SigningRun,
        environment: &[(&OsStr, &OsStr)],
        expected: &str,
    ) -> Result<(), ApprovalTagError> {
        let directory = tempfile::tempdir().map_err(|_| ApprovalTagError::LocalIo)?;
        let path = directory.path().join("message");
        std::fs::write(&path, message).map_err(|_| ApprovalTagError::LocalIo)?;
        let arguments: [&OsStr; 8] = [
            OsStr::new("tag"),
            OsStr::new("-s"),
            OsStr::new("--cleanup=verbatim"),
            OsStr::new("-F"),
            path.as_os_str(),
            OsStr::new("--"),
            OsStr::new(name),
            OsStr::new(target),
        ];
        // A timeout or kill can come after the ref update, so a failed run may
        // have written the tag.
        let created = process_host::watched(
            "git tag -s",
            &[0],
            self.run_hosted(&arguments, Some(signing), environment),
        )
        .is_ok_and(|output| output.status.success());
        if created {
            Ok(())
        } else {
            if let Some((id, _)) = self.own_tag(name, expected) {
                self.remove_written(name, &id);
            }
            Err(ApprovalTagError::CreateFailed)
        }
    }

    /// The bytes of the tag object `id`.
    fn tag_object(&self, id: &str) -> Option<Vec<u8>> {
        self.run(&["cat-file", "tag", id].map(OsStr::new))
            .ok()
            .filter(|output| output.status.success())
            .map(|output| output.stdout)
    }

    /// The id and bytes of the object `refs/tags/<name>` names, when it is the
    /// tag this run composed: its payload equals `expected`. A tag another
    /// writer made is not this run's, whatever its name.
    #[implements("FR-098-AC-12", "FR-042-CON-1")]
    fn own_tag(&self, name: &str, expected: &str) -> Option<(String, Vec<u8>)> {
        let id = self.resolve(&format!("refs/tags/{name}")).ok()??;
        let object = self.tag_object(&id)?;
        let payload = split_tag_object(&object).map_or(object.as_slice(), |split| split.payload);
        (payload == expected.as_bytes()).then_some((id, object))
    }

    /// The id of the tag object this run wrote, once it is read to carry a
    /// signature. Git 2.34 exits 0 from `git tag -s` after a failed SSH
    /// signature and leaves an unsigned tag, so the object is read back; an
    /// unsigned one is removed and refused.
    fn created_signed(&self, name: &str, expected: &str) -> Result<String, ApprovalTagError> {
        let (id, object) = self
            .own_tag(name, expected)
            .ok_or(ApprovalTagError::CreateFailed)?;
        if tag_is_signed(&object) {
            Ok(id)
        } else {
            self.remove_written(name, &id);
            Err(ApprovalTagError::CreateFailed)
        }
    }

    /// Deletes the ref `refs/tags/<name>` only if it names the object `id` this
    /// run wrote (compare-and-delete). Nothing else is deleted.
    pub(crate) fn remove_written(&self, name: &str, id: &str) {
        let full = format!("refs/tags/{name}");
        let arguments = ["update-ref", "-d", &full, id].map(OsStr::new);
        let _ = self.run_raw(&arguments);
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, fs, os::unix::fs::PermissionsExt, time::Duration};

    use engineering_assurance::approval_verify::SigningGesture;
    use ix_trace_rs::trace;
    use serde_json::json;

    use super::{SigningRun, execute};
    use crate::process_host::{self, ProcessLimits};

    const RESTORE_FIXTURE: &str = "EA113_RESTORE_FIXTURE";
    const RESTORE_SIGNER_RAN: &str = "EA113_RESTORE_SIGNER_RAN";

    fn git(repository: &std::path::Path, arguments: &[&str]) {
        let arguments = arguments.iter().map(OsStr::new).collect::<Vec<_>>();
        let output = process_host::run_configured(
            OsStr::new("git"),
            &arguments,
            Some(repository),
            &[],
            &[],
            ProcessLimits {
                timeout: Duration::from_secs(10),
                max_output_bytes: 1024 * 1024,
            },
        )
        .expect("git must start");
        assert!(
            output.status.success(),
            "git failed: status={:?}, stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn restore_fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("fixture directory");
        let repository = root.path().join("repository");
        fs::create_dir(&repository).expect("repository directory");
        git(&repository, &["init", "-q"]);
        git(
            &repository,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--allow-empty",
                "-q",
                "-m",
                "base",
            ],
        );

        let signer = root.path().join("signer");
        fs::write(
            &signer,
            format!(
                "#!/bin/sh\ntouch \"${RESTORE_SIGNER_RAN}\"\nwhile read -r line || [ -n \"$line\" ]; do :; done\necho \"[GNUPG:] KEY_CONSIDERED AAAA 0\" >&2\necho \"[GNUPG:] SIG_CREATED D 1 8 00 1700000000 00 AAAA\" >&2\nprintf -- '-----BEGIN SIGNED MESSAGE-----\\nAAAA\\n-----END SIGNED MESSAGE-----\\n'\n"
            ),
        )
        .expect("signer script");
        fs::set_permissions(&signer, fs::Permissions::from_mode(0o755)).expect("signer mode");
        let global = root.path().join("gitconfig");
        fs::write(
            &global,
            format!(
                "[user]\n\tname = Fixture\n\temail = fixture@example.invalid\n[gpg]\n\tformat = x509\n[gpg \"x509\"]\n\tprogram = {}\n",
                signer.display()
            ),
        )
        .expect("git configuration");
        let record = root.path().join("record.json");
        fs::write(
            &record,
            serde_json::to_vec(&json!({
                "schema_version": 2,
                "record_type": "change_assurance",
                "record_id": "restore-failure",
                "review_workflow": {"signed_approval": {}},
            }))
            .expect("record json"),
        )
        .expect("record file");
        let request = json!({
            "protocol": "engineering-assurance.approval-tag-request/v1",
            "repository": repository,
            "tag": "restore-failure",
            "record": record,
            "record_id": "restore-failure",
            "record_digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "meaning": "approved",
            "gesture": "oidc_interactive",
        });
        fs::write(
            root.path().join("request.json"),
            serde_json::to_vec(&request).expect("request json"),
        )
        .expect("request file");
        root
    }

    fn restore_failure_scenario(root: &std::path::Path) {
        crate::process_host::fail_next_foreground_restore();
        let error = execute(&fs::read(root.join("request.json")).expect("request"))
            .expect_err("the injected restore failure must fail tag creation");
        assert_eq!(error.code(), "approval_tag_create_failed");
        assert!(
            std::env::var_os(RESTORE_SIGNER_RAN)
                .is_some_and(|marker| std::path::Path::new(&marker).exists()),
            "the successful signing command must reach its signer"
        );
        let arguments = [
            "show-ref",
            "--verify",
            "--quiet",
            "refs/tags/restore-failure",
        ]
        .map(OsStr::new);
        let reference = process_host::run_configured(
            OsStr::new("git"),
            &arguments,
            Some(&root.join("repository")),
            &[],
            &[],
            ProcessLimits {
                timeout: Duration::from_secs(10),
                max_output_bytes: 1024,
            },
        )
        .expect("git must inspect the ref");
        assert_eq!(reference.status.code(), Some(1), "the ref must be removed");
        fs::write(root.join("scenario-done"), "ok").expect("completion marker");
    }

    #[test]
    #[trace("FR-085-AC-7")]
    fn the_host_is_given_300_seconds_with_a_gesture_and_60_without() {
        for gesture in [
            SigningGesture::DeviceTouch,
            SigningGesture::AgentConfirm,
            SigningGesture::OidcInteractive,
        ] {
            assert_eq!(
                SigningRun::for_gesture(Some(gesture)),
                SigningRun {
                    interactive: true,
                    deadline: Duration::from_secs(300),
                }
            );
        }
        assert_eq!(
            SigningRun::for_gesture(None),
            SigningRun {
                interactive: false,
                deadline: Duration::from_secs(60),
            }
        );
    }

    #[test]
    #[trace("FR-098-AC-13")]
    fn a_companion_run_without_the_terminal_is_given_60_seconds() {
        for deadline in [60, 300] {
            let unattended = SigningRun {
                interactive: false,
                deadline: Duration::from_secs(deadline),
            };
            assert_eq!(unattended.companion_deadline(), Duration::from_secs(60));
        }
        assert_eq!(
            SigningRun::for_gesture(Some(SigningGesture::AgentConfirm)).companion_deadline(),
            Duration::from_secs(300)
        );
    }

    #[test]
    #[trace("FR-085-AC-13")]
    fn restore_failure_propagates_through_approval_tag_and_removes_the_ref() {
        if let Some(root) = std::env::var_os(RESTORE_FIXTURE) {
            restore_failure_scenario(std::path::Path::new(&root));
            return;
        }

        let fixture = restore_fixture();
        let test = format!(
            "'{}' --exact approval_tag_host::tests::restore_failure_propagates_through_approval_tag_and_removes_the_ref --nocapture",
            std::env::current_exe().expect("test binary").display()
        );
        #[cfg(target_os = "macos")]
        let args = ["-q", "/dev/null", "/bin/sh", "-c", test.as_str()].map(OsStr::new);
        #[cfg(not(target_os = "macos"))]
        let args = ["-q", "-e", "-c", test.as_str(), "/dev/null"].map(OsStr::new);
        let restore_fixture = fixture.path().as_os_str();
        let signer_ran = fixture.path().join("signer-ran");
        let git_config = fixture.path().join("gitconfig");
        let environment = [
            (OsStr::new(RESTORE_FIXTURE), restore_fixture),
            (OsStr::new(RESTORE_SIGNER_RAN), signer_ran.as_os_str()),
            (OsStr::new("GIT_CONFIG_NOSYSTEM"), OsStr::new("1")),
            (OsStr::new("GIT_CONFIG_GLOBAL"), git_config.as_os_str()),
            (OsStr::new("HOME"), restore_fixture),
            (OsStr::new("SHELL"), OsStr::new("/bin/sh")),
        ];
        let output = process_host::run_configured(
            OsStr::new("/usr/bin/script"),
            &args,
            Some(&fixture.path().join("repository")),
            &environment,
            &[],
            ProcessLimits {
                timeout: Duration::from_secs(30),
                max_output_bytes: 1024 * 1024,
            },
        )
        .expect("script must start");
        let report = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{report}");
        assert!(fixture.path().join("scenario-done").exists(), "{report}");
    }
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, take_reports};

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_git_run_of_the_tag_commands_shows_gits_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        broken_repository(directory.path());
        let git = Git {
            repository: directory.path(),
        };
        assert!(git.require_repository().is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
        let plain = tempfile::tempdir().expect("directory");
        let git = Git {
            repository: plain.path(),
        };
        assert!(git.capture(&[OsStr::new("no-such-command")], &[]).is_err());
        let reports = take_reports();
        assert!(reports.contains("no-such-command"), "{reports}");
    }
}
