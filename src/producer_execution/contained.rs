// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Runs one tool to its end, or to its time limit, and ends all it started.
//!
//! Killing the tool's process group is not enough here: the tool may start
//! children in groups or sessions of their own. This process therefore becomes
//! the reaper of its descendants. When a tool is killed, the kernel gives its
//! children to this process, which kills and reaps them in turn until it has no
//! child left. A child cannot leave that tree by changing its group or session.
//!
//! What remains: a process that another service starts on the tool's request is
//! no descendant and is not ended. A descendant that the kernel cannot end
//! within the cleanup limit of one second (blocked in a device, for example) is
//! reported as an error, and it stays a child of this process. Reading the
//! output stops at the same limit. Bytes from a pipe that such a process still
//! holds are then not returned.

use std::{ffi::OsStr, io, path::Path, process::ExitStatus};

use super::__private::{ProcessError, ProcessLimits};

/// How a tool ended and what it wrote until then.
pub struct EndedProcess {
    /// Exit status, or `None` when the time limit ended the tool.
    pub status: Option<ExitStatus>,
    /// Standard output, up to the byte limit.
    pub stdout: Vec<u8>,
    /// Standard error, up to the byte limit.
    pub stderr: Vec<u8>,
    /// Name of a stream that passed the byte limit.
    pub truncated: Option<&'static str>,
}

/// Makes this process the reaper of its descendants for the rest of its life.
///
/// Call this only in a command that owns every child it has and runs one tool
/// at a time: from now on a run ends all other children of the process too.
///
/// # Errors
///
/// Fails when the host cannot list the children of this process.
pub fn adopt_descendants() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        super::inherited_group::adopt()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Runs a tool in `directory` with exactly `environment`, after
/// [`adopt_descendants`].
///
/// A time limit or too much output is a result here, with the bytes captured
/// until then, and not an error as in the calls beside it.
///
/// # Errors
///
/// Returns a process-mechanics failure when the tool cannot be started or
/// observed, or when a descendant could not be ended.
pub fn run_to_end(
    executable: &OsStr,
    arguments: &[&OsStr],
    directory: &Path,
    environment: &[(&OsStr, &OsStr)],
    limits: ProcessLimits,
) -> Result<EndedProcess, ProcessError> {
    #[cfg(target_os = "linux")]
    {
        run_on_linux(executable, arguments, directory, environment, limits)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (executable, arguments, directory, environment, limits);
        Err(ProcessError::Unavailable {
            detail: "descendant cleanup is unavailable on this host".to_owned(),
        })
    }
}

#[cfg(target_os = "linux")]
fn run_on_linux(
    executable: &OsStr,
    arguments: &[&OsStr],
    directory: &Path,
    environment: &[(&OsStr, &OsStr)],
    limits: ProcessLimits,
) -> Result<EndedProcess, ProcessError> {
    use std::process::{Command, Stdio};

    use super::{
        DescendantPolicy, KernelBudget, KernelCapture, KernelConclusion, Terminal, capture_command,
        inherited_group,
    };

    if !inherited_group::enabled() {
        return Err(ProcessError::Unavailable {
            detail: "descendant cleanup was not enabled".to_owned(),
        });
    }
    let mut command = Command::new(executable);
    command
        .args(arguments)
        .current_dir(directory)
        .env_clear()
        .envs(environment.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let KernelCapture {
        conclusion,
        stdout,
        stderr,
        ..
    } = capture_command(
        command,
        KernelBudget {
            timeout: limits.timeout,
            max_stdout_bytes: limits.max_output_bytes,
            max_stderr_bytes: limits.max_output_bytes,
        },
        DescendantPolicy::InheritedGroup,
        None,
        Terminal::Detached,
        None,
    );
    let status = match conclusion {
        KernelConclusion::Terminal(status) => Some(status),
        KernelConclusion::TimedOut => None,
        KernelConclusion::Unavailable(detail) => {
            return Err(ProcessError::Unavailable { detail });
        }
        KernelConclusion::PipeUnavailable(stream) => {
            return Err(ProcessError::PipeUnavailable { stream });
        }
        KernelConclusion::Observation(detail) => {
            return Err(ProcessError::Observation { detail });
        }
        KernelConclusion::OutputUnreadable { stream, detail } => {
            return Err(ProcessError::OutputUnreadable { stream, detail });
        }
        KernelConclusion::ContainmentFailure | KernelConclusion::Cancelled => {
            return Err(ProcessError::Observation {
                detail: "shared execution kernel lost process containment".to_owned(),
            });
        }
    };
    let (Some(stdout), Some(stderr)) = (stdout, stderr) else {
        return Err(ProcessError::Observation {
            detail: "bounded capture was unavailable".to_owned(),
        });
    };
    let truncated = if stdout.truncated {
        Some("standard output")
    } else {
        stderr.truncated.then_some("standard error")
    };
    Ok(EndedProcess {
        status,
        stdout: stdout.bytes,
        stderr: stderr.bytes,
        truncated,
    })
}
