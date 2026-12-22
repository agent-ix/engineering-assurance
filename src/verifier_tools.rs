// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Native trust source paths and isolated verifier tool lookup.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use engineering_assurance::{
    producer_execution::__private::{
        CompletedProcess, ProcessError, ProcessLimits, run_configured,
    },
    signature_verify::TrustSourceAddress,
};
use ix_trace_rs::implements;

#[cfg(windows)]
pub(crate) const NULL_DEVICE: &str = "NUL";
#[cfg(not(windows))]
pub(crate) const NULL_DEVICE: &str = "/dev/null";

/// Where the allowed-signers bytes of a request come from (FR-037).
pub(crate) enum AllowedSignersSource {
    /// An absolute file path, read once.
    File(PathBuf),
    /// A `<rev>:<path>` trust source, read from a committed revision.
    Committed(TrustSourceAddress),
}

impl AllowedSignersSource {
    /// An absolute local path or a well-formed committed trust address.
    #[implements("FR-037-AC-26")]
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let path = Path::new(value);
        #[cfg(windows)]
        if let Some(std::path::Component::Prefix(prefix)) = path.components().next()
            && !matches!(
                prefix.kind(),
                std::path::Prefix::Disk(_)
                    | std::path::Prefix::VerbatimDisk(_)
                    | std::path::Prefix::UNC(_, _)
                    | std::path::Prefix::VerbatimUNC(_, _)
            )
        {
            return None;
        }
        if path.is_absolute() {
            return Some(Self::File(path.to_path_buf()));
        }
        #[cfg(windows)]
        if path.has_root()
            || matches!(
                path.components().next(),
                Some(std::path::Component::Prefix(_))
            )
        {
            return None;
        }
        TrustSourceAddress::parse(value).map(Self::Committed)
    }
}

/// Environment variables `gitsign` and the configuration check keep from the
/// parent; `GIT_CONFIG_NOSYSTEM` and `GIT_CONFIG_GLOBAL` are set, not kept.
#[cfg(windows)]
const KEPT_ENVIRONMENT: [&str; 3] = ["PATH", "HOME", "SystemRoot"];
#[cfg(not(windows))]
const KEPT_ENVIRONMENT: [&str; 2] = ["PATH", "HOME"];

fn same_environment_key(left: &OsStr, right: &OsStr) -> bool {
    #[cfg(windows)]
    {
        left.eq_ignore_ascii_case(right)
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// The absolute entries of `path`, which are the only directories a verifier
/// program is looked up in: a relative entry would resolve inside the
/// repository under verification, the working directory of the run.
pub(crate) fn absolute_search_path(path: &OsStr) -> OsString {
    let kept: Vec<PathBuf> = std::env::split_paths(path)
        .filter(|entry| entry.is_absolute())
        .collect();
    std::env::join_paths(kept).unwrap_or_default()
}

/// The executable `name` in the first directory of `search` that holds one.
#[implements("FR-040-AC-32")]
pub(crate) fn find_executable(name: &str, search: &OsStr) -> Option<PathBuf> {
    let filename = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(search)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&filename))
        .find(|candidate| {
            std::fs::metadata(candidate).is_ok_and(|metadata| executable_file(&metadata))
        })
}

fn executable_file(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

/// Finds `program` for a run: its absolute path and the `PATH` to pass on. Both
/// come from the absolute entries of the inherited `PATH` alone, so a program
/// in the verified repository (the working directory) is never found, whether
/// we start it or a program we start does.
pub(crate) fn resolve_program(program: &str) -> Result<(PathBuf, OsString), ProcessError> {
    let unavailable = || ProcessError::Unavailable {
        detail: format!("{program} is not in an absolute PATH entry"),
    };
    let search = std::env::var_os("PATH")
        .map(|path| absolute_search_path(&path))
        .ok_or_else(unavailable)?;
    let executable = find_executable(program, &search).ok_or_else(unavailable)?;
    Ok((executable, search))
}

/// Runs `program` as `gitsign` and the configuration check need it run: found
/// by absolute path in the absolute entries of the inherited `PATH`, in the
/// repository, with the allowlisted host environment and the native null
/// device as `GIT_CONFIG_GLOBAL`.
#[implements("FR-040-AC-32")]
pub(crate) fn run_tool(
    program: &str,
    arguments: &[&OsStr],
    repository: &Path,
    limits: ProcessLimits,
) -> Result<CompletedProcess, ProcessError> {
    let (executable, search) = resolve_program(program)?;
    let set: Vec<(OsString, OsString)> = vec![
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), NULL_DEVICE.into()),
        ("PATH".into(), search),
    ];
    let removed: Vec<OsString> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| {
            !KEPT_ENVIRONMENT
                .iter()
                .any(|kept| same_environment_key(OsStr::new(kept), name))
        })
        .filter(|name| {
            !set.iter()
                .any(|(set_name, _)| same_environment_key(set_name, name))
        })
        .collect();
    let set: Vec<(&OsStr, &OsStr)> = set
        .iter()
        .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
        .collect();
    let removed: Vec<&OsStr> = removed.iter().map(OsString::as_os_str).collect();
    run_configured(
        executable.as_os_str(),
        arguments,
        Some(repository),
        &set,
        &removed,
        limits,
    )
}
