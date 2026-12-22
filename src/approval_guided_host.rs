// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Foreground host for a Signet-registered Git approval.

mod publication;
#[cfg(test)]
#[path = "../tests/support/approval_guided_host.rs"]
mod tests;

use std::{
    fs::File,
    io::{IsTerminal, Read, stdin, stdout},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use engineering_assurance::{
    second_signature::{Carrier, SECOND_SIGNATURE_NAMESPACE, armor, read_carrier, tag_payload},
    signature_grade::ApprovalKind,
    signature_verify::{EvidencedGesture, SignatureFormat, split_tag_object},
};
use ix_signet::{
    enrollment::{PublicEnrollment, PublicKey},
    openssh::OpenSsh,
    settings::{self, Overrides},
    tui::{SignedGitApproval, sign_git_approval},
};
use ix_trace_rs::implements;
use thiserror::Error;

use crate::{
    APPROVAL_TAG_CAPABILITY, MAX_STDIN_BYTES,
    approval_tag_host::{ApprovalTagError, Git, Request},
    approval_verify_host::{self, GitsignEcho, ResultLine, TrustReading},
    emit_error,
    producer_identity::ProducerIdentity,
    signature_verify_host::{git_version, snapshot_receiver},
};

use self::publication::Publication;

pub(crate) fn arguments(command: Command) -> Command {
    command
        .mut_arg("request", |request| {
            request
                .help("Approval request JSON or - for stdin. Guided signing takes a request file path.")
                .required_unless_present_any(["schema", "check-device-touch"])
        })
        .arg(
            Arg::new("verifier-policy-dir")
                .long("verifier-policy-dir")
                .value_name("DIRECTORY")
                .value_parser(value_parser!(PathBuf))
                .help("Use Signet with this independent verifier-only enrollment directory")
                .conflicts_with("schema"),
        )
        .arg(
            Arg::new("check-device-touch")
                .long("check-device-touch")
                .action(ArgAction::SetTrue)
                .requires("verifier-policy-dir")
                .conflicts_with_all(["request", "schema"])
                .help("Verify a real registered hardware touch on a disposable approval"),
        )
        .arg(
            Arg::new("signet-home")
                .long("signet-home")
                .value_parser(value_parser!(PathBuf))
                .requires("verifier-policy-dir")
                .help("Override the state directory selected by Signet"),
        )
        .arg(
            Arg::new("signet-keygen")
                .long("signet-keygen")
                .value_parser(value_parser!(PathBuf))
                .requires("verifier-policy-dir")
                .help("Override the OpenSSH executable selected by Signet"),
        )
}

#[derive(Debug, Error)]
enum GuidedError {
    #[error(transparent)]
    Approval(#[from] ApprovalTagError),
    #[error(transparent)]
    Signet(#[from] ix_signet::Error),
    #[error(
        "Run the guided approval directly in a foreground terminal with stdin and stdout connected."
    )]
    Terminal,
    #[error(
        "Supply --request with a readable request file and gesture device_touch. The selected verifier directory supplies trust and Signet selects the keys."
    )]
    Request,
    #[error("Select an existing Signet home by absolute path with --signet-home.")]
    Home,
    #[error("Select an available OpenSSH executable by absolute path with --signet-keygen.")]
    Keygen,
    #[error(
        "Select an independently provisioned Signet verifier enrollment directory by absolute path with --verifier-policy-dir."
    )]
    Receiver,
    #[error("Signet cancelled the guided approval.")]
    Cancelled,
    #[error("The signed tag failed exact-payload, receiver-key or device-touch verification.")]
    Verification,
    #[error(
        "Git could not create and confirm the guided tag ref. Check the repository and whether another writer took the tag name."
    )]
    Publication,
    #[error("Could not prepare the guided approval or its result.")]
    LocalIo,
}

impl GuidedError {
    fn code(&self) -> &'static str {
        match self {
            Self::Approval(error) => error.code(),
            Self::Signet(_) => "approval_tag_signet_refused",
            Self::Terminal => "approval_tag_guided_terminal_required",
            Self::Request => "approval_tag_guided_request_invalid",
            Self::Home => "approval_tag_guided_home_required",
            Self::Keygen => "approval_tag_guided_keygen_required",
            Self::Receiver => "approval_tag_guided_receiver_required",
            Self::Cancelled => "approval_tag_guided_cancelled",
            Self::Verification => "approval_tag_guided_verification_failed",
            Self::Publication => "approval_tag_guided_publication_failed",
            Self::LocalIo => "approval_tag_guided_local_io_failed",
        }
    }
}

struct Completion {
    line: Vec<u8>,
    exit: ExitCode,
}

pub(crate) fn run(arguments: &ArgMatches, verifier_dir: &Path) -> ExitCode {
    let check_touch = arguments.get_flag("check-device-touch");
    match run_guided(arguments, verifier_dir, check_touch) {
        Ok(completed) => match ix_cli_kit::streams::write_primary_stdout(&completed.line) {
            Ok(()) => completed.exit,
            Err(error) => emit_error(
                APPROVAL_TAG_CAPABILITY,
                "approval_tag_guided_output_failed",
                &error.to_string(),
            ),
        },
        Err(error) => {
            let message = if check_touch {
                format!("FR-086-AC-7 not executed to completion. {error}")
            } else {
                error.to_string()
            };
            emit_error(APPROVAL_TAG_CAPABILITY, error.code(), &message)
        }
    }
}

#[implements("FR-042-AC-16")]
fn run_guided(
    arguments: &ArgMatches,
    verifier_dir: &Path,
    check_touch: bool,
) -> Result<Completion, GuidedError> {
    require_foreground()?;
    let path_override = |id| arguments.get_one::<PathBuf>(id).map(PathBuf::as_path);
    let paths = settings::resolve(Overrides {
        home: path_override("signet-home"),
        keygen: path_override("signet-keygen"),
        ..Overrides::default()
    })?;
    // A relative selection could resolve inside the target repository.
    if !paths.home.is_absolute() || !paths.home.is_dir() {
        return Err(GuidedError::Home);
    }
    if !paths.keygen.is_absolute() {
        return Err(GuidedError::Keygen);
    }
    if !verifier_dir.is_absolute() {
        return Err(GuidedError::Receiver);
    }
    let verifier_dir = verifier_dir
        .canonicalize()
        .map_err(|_| GuidedError::Receiver)?;
    if !verifier_dir.is_dir() {
        return Err(GuidedError::Receiver);
    }
    let tool = OpenSsh::new(&paths.keygen).map_err(|_| GuidedError::Keygen)?;
    let request;
    let fixture;
    if check_touch {
        fixture = Fixture::new()?;
        request = fixture.request("Reviewed the disposable device-touch check")?;
        eprintln!(
            "FR-086-AC-7 uses a disposable record and tag. Signet will show the registered identity and ask for a real device touch."
        );
    } else {
        let name = arguments
            .get_one::<String>("request")
            .ok_or(GuidedError::Request)?;
        request = read_request(name)?;
    }
    let created = guide(&request, &tool, |payload| {
        sign_git_approval(&paths.home, &verifier_dir, tool.path(), payload)
    })?;
    if check_touch {
        let completed = live_verdict(&request, &created, &tool)?;
        if completed.exit == ExitCode::SUCCESS {
            eprintln!("FR-086-AC-7 passed.");
        } else {
            eprintln!(
                "FR-086-AC-7 failed (approval_tag_guided_live_verdict_failed). The ordinary approval verifier did not confirm the created object, enrolled approver and both device-touch fields."
            );
        }
        eprintln!(
            "Selected ssh-keygen: {}. OpenSSH: {}.",
            tool.path().display(),
            tool.version()
                .unwrap_or_else(|_| "version unavailable".into())
        );
        Ok(completed)
    } else {
        Ok(Completion {
            line: request.created(&created.object, &created.target)?,
            exit: ExitCode::SUCCESS,
        })
    }
}

fn require_foreground() -> Result<(), GuidedError> {
    if !(stdin().is_terminal() && stdout().is_terminal()) {
        return Err(GuidedError::Terminal);
    }
    let tty = File::open("/dev/tty").map_err(|_| GuidedError::Terminal)?;
    if rustix::termios::tcgetpgrp(&tty).ok() != Some(rustix::process::getpgrp()) {
        return Err(GuidedError::Terminal);
    }
    Ok(())
}

fn read_request(name: &str) -> Result<Request, GuidedError> {
    use rustix::fs::{Mode, OFlags, open};
    if name == "-" {
        return Err(GuidedError::Request);
    }
    let file = File::from(
        open(
            name,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| GuidedError::Request)?,
    );
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err(GuidedError::Request);
    }
    let mut bytes = Vec::new();
    file.take(MAX_STDIN_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| GuidedError::Request)?;
    if bytes.len() > MAX_STDIN_BYTES {
        return Err(GuidedError::Request);
    }
    Ok(Request::parse(&bytes)?)
}

struct Created {
    object: String,
    target: String,
    receiver: PublicEnrollment,
}

#[implements("FR-042-AC-14", "FR-042-AC-15", "FR-042-AC-16")]
fn guide(
    request: &Request,
    tool: &OpenSsh,
    sign: impl FnOnce(&str) -> ix_signet::Result<Option<SignedGitApproval>>,
) -> Result<Created, GuidedError> {
    if !request.is_guided_touch() {
        return Err(GuidedError::Request);
    }
    let git = Git {
        repository: &request.repository,
    };
    let target = request.prepare(&git)?;
    let reference = format!("refs/tags/{}", request.tag);
    let publication = Publication::new(&request.repository)?;
    if publication.is_symbolic(&reference)? {
        return Err(ApprovalTagError::TagExists.into());
    }
    let (_, tagger) = git.fixed_tagger(true)?;
    let original = tag_payload(&target, "commit", &request.tag, &tagger, &request.message())
        .ok_or(GuidedError::Request)?;
    let signed = sign(&original)?.ok_or(GuidedError::Cancelled)?;
    verify_signed(tool, original.as_bytes(), &signed)?;
    let object = publication.write(&reference, &signed.tag)?;
    Ok(Created {
        object,
        target,
        receiver: signed.receiver,
    })
}

#[implements("FR-042-AC-14")]
fn verify_signed(
    tool: &OpenSsh,
    original: &[u8],
    signed: &SignedGitApproval,
) -> Result<(), GuidedError> {
    let split = split_tag_object(&signed.tag)
        .filter(|split| split.format == SignatureFormat::Ssh)
        .ok_or(GuidedError::Verification)?;
    let receiver = &signed.receiver;
    let keys = receiver.keys();
    let companion = match (keys.companion(), read_carrier(split.payload)) {
        (None, Carrier::Absent) if split.payload == original => None,
        (
            Some(key),
            Carrier::WellFormed {
                signed_payload,
                value,
            },
        ) if signed_payload == original => Some((key, armor(value))),
        _ => return Err(GuidedError::Verification),
    };
    let signers = receiver.allowed_signers();
    let verify = |key: &PublicKey, payload: &[u8], signature: &[u8], namespace| {
        let recognized = tool.recognize(key.key_type)?;
        let observed = tool.verify_raw(
            payload,
            signature,
            namespace,
            receiver.principal(),
            &key.fingerprint,
            &recognized,
            &signers,
        )?;
        if observed.signature_valid && observed.principal_trusted {
            Ok(observed.trust_flags.evidenced_gesture())
        } else {
            Err(GuidedError::Verification)
        }
    };
    if verify(keys.primary(), split.payload, split.signature, "git")?
        != EvidencedGesture::DeviceTouch
    {
        return Err(GuidedError::Verification);
    }
    if let Some((key, signature)) = companion {
        verify(
            key,
            original,
            signature.as_bytes(),
            SECOND_SIGNATURE_NAMESPACE,
        )?;
    }
    Ok(())
}

#[implements("FR-086-AC-7", "FR-042-AC-16")]
fn live_verdict(
    request: &Request,
    created: &Created,
    tool: &OpenSsh,
) -> Result<Completion, GuidedError> {
    let snapshot =
        snapshot_receiver(&created.receiver, tool.path()).map_err(|_| GuidedError::LocalIo)?;
    let reference = format!("refs/tags/{}", request.tag);
    let version = git_version(&request.repository);
    let reading = TrustReading {
        requested: "Signet pinned verifier enrollment",
        snapshot: &snapshot,
        git_version: version.as_deref(),
    };
    let result = ResultLine::verify(
        &request.repository,
        &reference,
        (&request.record_id, &request.record_digest),
        reading,
        GitsignEcho::new(None, None),
        None,
        ProducerIdentity::sample().ok_or(GuidedError::LocalIo)?,
        ApprovalKind::ChangeApproval,
        None,
    );
    let exit = if result.confirms_device_touch(&created.object, created.receiver.principal()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    };
    Ok(Completion {
        line: approval_verify_host::encode(&result).map_err(|_| GuidedError::LocalIo)?,
        exit,
    })
}

struct Fixture {
    directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Result<Self, GuidedError> {
        let directory = tempfile::tempdir().map_err(|_| GuidedError::LocalIo)?;
        Publication::new(directory.path())?.initialize_fixture()?;
        Ok(Self { directory })
    }

    fn request(&self, meaning: &str) -> Result<Request, GuidedError> {
        const RECORD: &str = r#"{"schema_version":2,"record_type":"change_assurance","record_id":"guided-device-touch","review_workflow":{"signed_approval":{"required":false}}}"#;
        let path = self.directory.path().join("record.json");
        std::fs::write(&path, RECORD).map_err(|_| GuidedError::LocalIo)?;
        let bytes = serde_json::to_vec(&serde_json::json!({
            "protocol": "engineering-assurance.approval-tag-request/v1",
            "repository": self.directory.path(),
            "tag": "guided-device-touch",
            "record": path,
            "record_id": "guided-device-touch",
            "record_digest": "sha256:96d0f2411afe750e231ea4c9aa1e8a276950858827c28263649fdc4a329e8e80",
            "meaning": meaning,
            "gesture": "device_touch",
        }))
        .map_err(|_| GuidedError::LocalIo)?;
        Ok(Request::parse(&bytes)?)
    }
}
