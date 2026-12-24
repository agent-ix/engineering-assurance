// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `release-setup` command (FR-093).
//!
//! It makes (or reuses) the maintainer's release signing key, lists the key
//! for the maintainer in the repository's allowed-signers file and sets the
//! repository-local git configuration for SSH tag signing. It commits nothing.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use ix_trace_rs::implements;
use serde_json::json;
use thiserror::Error;

use crate::approval_tag_host::Git;
use crate::process_host::{self, ProcessLimits};
use crate::signature_verify_host::{REMOVED_ENVIRONMENT, resolve_program};

const RESULT_PROTOCOL: &str = "engineering-assurance.release-setup-result/v1";
/// The allowed-signers file of a repository, relative to its root.
pub(crate) const ALLOWED_SIGNERS_PATH: &str = ".engineering-assurance/allowed_signers";
/// A person answers a PIN or touch prompt within this time.
const KEYGEN_DEADLINE: Duration = Duration::from_secs(300);
const MAX_OUTPUT_BYTES: usize = 64 * 1024;

pub(crate) struct Options {
    pub(crate) key_type: String,
    pub(crate) key: PathBuf,
    pub(crate) principal: Option<String>,
    pub(crate) reuse: bool,
}

#[derive(Debug, Error)]
pub(crate) enum ReleaseSetupError {
    #[error("release-setup must run inside a git repository")]
    NotARepository,
    #[error("release-setup could not run git")]
    Git,
    #[error("the key file {0} exists; pass --reuse to use it")]
    KeyExists(PathBuf),
    #[error("the public key file {0} does not exist or is not a public key")]
    KeyMissing(PathBuf),
    #[error("ssh-keygen did not make the key")]
    KeygenFailed,
    #[error("no principal: pass --principal or set git user.email")]
    PrincipalMissing,
    #[error("the principal is empty or holds whitespace, a comma or a control character")]
    PrincipalInvalid,
    #[error("the git signing configuration still cannot sign a verifiable tag")]
    SigningUnconfigured,
    #[error("release-setup could not read or write {0}")]
    Io(PathBuf),
    #[error("release-setup result cannot be encoded")]
    Encoding,
}

impl ReleaseSetupError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::NotARepository => "release_setup_not_a_repository",
            Self::Git => "release_setup_git_failed",
            Self::KeyExists(_) => "release_setup_key_exists",
            Self::KeyMissing(_) => "release_setup_key_missing",
            Self::KeygenFailed => "release_setup_keygen_failed",
            Self::PrincipalMissing => "release_setup_principal_missing",
            Self::PrincipalInvalid => "release_setup_principal_invalid",
            Self::SigningUnconfigured => "release_setup_signing_unconfigured",
            Self::Io(_) => "release_setup_io_failed",
            Self::Encoding => "release_setup_result_encoding_failed",
        }
    }
}

/// Expand a leading `~/` and make the path absolute.
pub(crate) fn absolute_key_path(path: &Path) -> PathBuf {
    let expanded = path
        .strip_prefix("~")
        .ok()
        .and_then(|rest| std::env::var_os("HOME").map(|home| Path::new(&home).join(rest)))
        .unwrap_or_else(|| path.to_path_buf());
    std::path::absolute(&expanded).unwrap_or(expanded)
}

/// The public key of `<key>.pub` as its type and base64 body.
pub(crate) fn read_public_key(path: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string(path).ok()?;
    let mut fields = text.lines().next()?.split_whitespace();
    Some((fields.next()?.to_owned(), fields.next()?.to_owned()))
}

#[implements("FR-093-AC-1", "FR-093-AC-2", "FR-093-AC-3", "FR-093-AC-5")]
pub(crate) fn execute(options: &Options) -> Result<Vec<u8>, ReleaseSetupError> {
    let here = std::env::current_dir().map_err(|_| ReleaseSetupError::NotARepository)?;
    let git = Git { repository: &here };
    git.require_repository()
        .map_err(|_| ReleaseSetupError::NotARepository)?;
    let top = PathBuf::from(
        git.capture(&["rev-parse", "--show-toplevel"].map(OsStr::new), &[])
            .map_err(|_| ReleaseSetupError::Git)?,
    );
    let git = Git { repository: &top };

    let principal = match &options.principal {
        Some(principal) => principal.clone(),
        None => git
            .config("user.email")
            .map_err(|_| ReleaseSetupError::Git)?
            .filter(|email| !email.is_empty())
            .ok_or(ReleaseSetupError::PrincipalMissing)?,
    };
    if principal.is_empty()
        || principal
            .chars()
            .any(|c| c.is_whitespace() || c == ',' || c.is_control())
    {
        return Err(ReleaseSetupError::PrincipalInvalid);
    }

    let key = absolute_key_path(&options.key);
    let public_key = PathBuf::from(format!("{}.pub", key.display()));
    if options.reuse {
        if read_public_key(&public_key).is_none() {
            return Err(ReleaseSetupError::KeyMissing(public_key));
        }
    } else {
        if key.exists() {
            return Err(ReleaseSetupError::KeyExists(key));
        }
        generate_key(&top, &options.key_type, &key)?;
    }
    let (key_type, body) =
        read_public_key(&public_key).ok_or(ReleaseSetupError::KeyMissing(public_key.clone()))?;

    let allowed_signers = top.join(ALLOWED_SIGNERS_PATH);
    let change = add_allowed_signer(&allowed_signers, &format!("{principal} {key_type} {body}"))?;

    for (name, value) in [
        ("gpg.format", OsStr::new("ssh")),
        ("user.signingkey", key.as_os_str()),
    ] {
        let arguments = [
            OsStr::new("config"),
            OsStr::new("--local"),
            OsStr::new(name),
            value,
        ];
        let output = git.run(&arguments).map_err(|_| ReleaseSetupError::Git)?;
        if !output.status.success() {
            return Err(ReleaseSetupError::Git);
        }
    }
    git.require_signing()
        .map_err(|_| ReleaseSetupError::SigningUnconfigured)?;

    let mut line = serde_json::to_vec(&json!({
        "protocol": RESULT_PROTOCOL,
        "key": key,
        "public_key": public_key,
        "key_generated": !options.reuse,
        "principal": principal,
        "allowed_signers": allowed_signers,
        "allowed_signers_change": change,
        "git_config": {"gpg.format": "ssh", "user.signingkey": key},
    }))
    .map_err(|_| ReleaseSetupError::Encoding)?;
    line.push(b'\n');
    Ok(line)
}

/// Run `ssh-keygen` with the key type exactly as given, with the terminal in
/// the foreground so that a touch or PIN prompt reaches the person.
fn generate_key(repository: &Path, key_type: &str, key: &Path) -> Result<(), ReleaseSetupError> {
    if let Some(directory) = key.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(directory)
            .map_err(|_| ReleaseSetupError::Io(directory.to_path_buf()))?;
    }
    let (program, search) =
        resolve_program("ssh-keygen").map_err(|_| ReleaseSetupError::KeygenFailed)?;
    let arguments = [
        OsStr::new("-t"),
        OsStr::new(key_type),
        OsStr::new("-O"),
        OsStr::new("resident"),
        OsStr::new("-O"),
        OsStr::new("verify-required"),
        OsStr::new("-f"),
        key.as_os_str(),
    ];
    let removed: Vec<&OsStr> = REMOVED_ENVIRONMENT.iter().map(OsStr::new).collect();
    let environment = [(OsStr::new("PATH"), search.as_os_str())];
    let limits = ProcessLimits {
        timeout: KEYGEN_DEADLINE,
        max_output_bytes: MAX_OUTPUT_BYTES,
    };
    let run = if process_host::has_controlling_terminal() {
        process_host::run_configured_foreground
    } else {
        process_host::run_configured
    };
    let output = process_host::watched(
        "ssh-keygen",
        &[0],
        run(
            program.as_os_str(),
            &arguments,
            Some(repository),
            &environment,
            &removed,
            limits,
        ),
    )
    .map_err(|_| ReleaseSetupError::KeygenFailed)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(ReleaseSetupError::KeygenFailed)
    }
}

/// Append `line` to the allowed-signers file unless it is already there.
fn add_allowed_signer(path: &Path, line: &str) -> Result<&'static str, ReleaseSetupError> {
    let io = || ReleaseSetupError::Io(path.to_path_buf());
    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err(io()),
    };
    if existing.lines().any(|candidate| candidate.trim() == line) {
        return Ok("present");
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(line);
    updated.push('\n');
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|_| io())?;
    }
    fs::write(path, updated).map_err(|_| io())?;
    Ok("added")
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::take_reports;

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_key_generation_shows_that_ssh_keygen_ended() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        let key = directory.path().join("key");
        assert!(generate_key(directory.path(), "no-such-key-type", &key).is_err());
        let reports = take_reports();
        assert!(reports.contains("ssh-keygen ended with"), "{reports}");
    }
}
