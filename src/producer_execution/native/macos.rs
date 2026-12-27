// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Darwin producer confinement. A fixed kernel profile denies child creation.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
    os::{fd::AsFd, unix::process::ExitStatusExt},
    path::{Component, Path, PathBuf},
    process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use ix_trace_rs::implements;
use rustix::{
    fs::{self, AtFlags, Mode, OFlags},
    io::Errno,
};

use super::PrelaunchFailure;

use crate::producer_execution::{
    __private::{MACOS_EXPORT_CHILD_ARG, MACOS_EXPORT_CHILD_ENV},
    ArgumentBinding, CapturedProcessOutcome, CapturedStream, ExecutionBudget, ExecutionFailure,
    ExecutionRefusal, ProcessConclusion, ProcessEvidence, ProducerExecutionRequest, TerminalStatus,
};

const SANDBOX: &str = "/usr/bin/sandbox-exec";
const NO_CHILDREN: &str = "(version 1) (allow default) (deny process-fork)";
const CLEANUP_LIMIT: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(1);

pub(super) struct Paths {
    root: File,
    outputs: Vec<Output>,
    launcher: PathBuf,
    _launcher: File,
    _executable: File,
}

struct Output {
    parent: File,
    name: OsString,
}

pub(super) fn prepare(
    request: &ProducerExecutionRequest,
    launcher: Option<&Path>,
) -> Result<Paths, PrelaunchFailure> {
    let containment = PrelaunchFailure::containment;
    let launcher = launcher.ok_or_else(|| {
        containment("macOS requires the Engineering Assurance native CLI directory bootstrap")
    })?;
    let launcher_file = open_absolute(launcher, false).map_err(|_| {
        containment(
            "macOS could not open the native CLI directory bootstrap without following links",
        )
    })?;
    if !launcher_file
        .metadata()
        .is_ok_and(|metadata| metadata.is_file())
    {
        return Err(containment(
            "macOS native CLI directory bootstrap is not a regular file",
        ));
    }
    if !open_absolute(Path::new(SANDBOX), false)
        .and_then(|file| file.metadata())
        .is_ok_and(|metadata| metadata.is_file())
    {
        return Err(containment("macOS kernel no-child launcher is unavailable"));
    }
    let root = open_absolute(Path::new(&request.capability_root), true).map_err(|_| {
        PrelaunchFailure::refused(
            ExecutionRefusal::CapabilityRoot,
            "macOS producer capability root could not be opened without following links",
        )
    })?;
    let unavailable = || {
        PrelaunchFailure::unavailable(
            "macOS producer executable could not be opened without following links",
        )
    };
    let executable =
        open_absolute(Path::new(&request.producer.executable), false).map_err(|_| unavailable())?;
    if !executable.metadata().map_err(|_| unavailable())?.is_file() {
        return Err(PrelaunchFailure::refused(
            ExecutionRefusal::Executable,
            "macOS producer executable is not a regular file",
        ));
    }
    let outputs = request
        .outputs
        .iter()
        .map(|output| {
            let (parent, name) = split_at_parent(&root, Path::new(&output.path)).map_err(|_| {
                PrelaunchFailure::refused(
                    ExecutionRefusal::Output,
                    "macOS producer output parent could not be opened without following links",
                )
            })?;
            if !matches!(
                fs::statat(&parent, &name, AtFlags::SYMLINK_NOFOLLOW),
                Err(Errno::NOENT)
            ) {
                return Err(PrelaunchFailure::refused(
                    ExecutionRefusal::Output,
                    "macOS producer requires an absent fixed output at launch",
                ));
            }
            Ok(Output { parent, name })
        })
        .collect::<Result<_, _>>()?;
    Ok(Paths {
        root,
        outputs,
        launcher: launcher.to_path_buf(),
        _launcher: launcher_file,
        _executable: executable,
    })
}

pub(super) fn open_output(paths: &Paths, index: usize) -> io::Result<File> {
    let output = paths
        .outputs
        .get(index)
        .ok_or(io::ErrorKind::InvalidInput)?;
    open_file(&output.parent, &output.name, false)
}

fn open_absolute(path: &Path, directory: bool) -> io::Result<File> {
    let root = File::open("/")?;
    if directory && path == Path::new("/") {
        return Ok(root);
    }
    let relative = path
        .strip_prefix("/")
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    let (parent, name) = split_at_parent(&root, relative)?;
    open_file(&parent, &name, directory)
}

fn split_at_parent(root: &File, path: &Path) -> io::Result<(File, OsString)> {
    let mut components = path.components();
    let Some(Component::Normal(name)) = components.next_back() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let mut parent = root.try_clone()?;
    for component in components {
        let Component::Normal(name) = component else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        parent = open_file(&parent, name, true)?;
    }
    Ok((parent, name.to_owned()))
}

fn open_file(parent: &File, name: &std::ffi::OsStr, directory: bool) -> io::Result<File> {
    let mut flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    if directory {
        flags |= OFlags::DIRECTORY;
    }
    Ok(File::from(fs::openat(parent, name, flags, Mode::empty())?))
}

#[implements("FR-019-AC-17")]
pub(super) fn capture(
    request: &ProducerExecutionRequest,
    paths: &Paths,
    diagnostic: &mut Option<&'static str>,
) -> Result<CapturedProcessOutcome, PrelaunchFailure> {
    let containment = PrelaunchFailure::containment;
    let working_directory = paths
        .root
        .try_clone()
        .map_err(|_| containment("macOS cannot retain the producer working directory"))?;
    let mut command = Command::new(SANDBOX);
    command
        .args(["-p", NO_CHILDREN])
        .arg(&paths.launcher)
        .arg(MACOS_EXPORT_CHILD_ARG)
        .arg(&request.producer.executable);
    for argument in &request.arguments {
        let ArgumentBinding::Literal { value } = argument else {
            return Err(containment(
                "macOS producer execution requires literal arguments",
            ));
        };
        command.arg(value);
    }
    let environment = serde_json::to_string(&request.environment)
        .map_err(|_| containment("macOS could not encode the exact producer environment"))?;
    command
        .env_clear()
        .env(MACOS_EXPORT_CHILD_ENV, environment)
        .stdin(Stdio::from(working_directory))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let started = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|_| containment("macOS could not launch the kernel no-child profile"))?;
    let pipes = Pipes::take(&mut child, request.budget);
    let mut captured = capture_spawned(
        &mut child,
        pipes,
        started,
        request.budget.timeout_millis,
        diagnostic,
    );
    if captured.evidence.as_ref().is_some_and(|evidence| {
        matches!(captured.conclusion, ProcessConclusion::Terminal(TerminalStatus::ExitCode(code)) if code != 0)
            && (evidence.stderr.bytes.starts_with(b"sandbox-exec:")
                || evidence.stderr.bytes.starts_with(b"engineering-assurance native producer bootstrap:"))
    }) {
        *diagnostic = Some("macOS kernel launcher could not apply the no-child profile or execute the producer");
        captured.conclusion = ProcessConclusion::ContainmentFailure;
    }
    Ok(captured)
}

#[implements("FR-019-AC-17")]
fn capture_spawned(
    child: &mut Child,
    pipes: io::Result<Pipes>,
    started: Instant,
    timeout_millis: u64,
    diagnostic: &mut Option<&'static str>,
) -> CapturedProcessOutcome {
    let pipes = match pipes {
        Ok(pipes) => pipes,
        Err(_) => {
            let _ = child.kill();
            let terminal_status = reap_child(child, Instant::now()).map(terminal);
            *diagnostic = Some(if terminal_status.is_some() {
                "macOS could not establish bounded nonblocking producer capture"
            } else {
                "macOS could not confirm producer cleanup after capture setup failed"
            });
            let empty = CapturedStream {
                bytes: Vec::new(),
                truncated: false,
            };
            return CapturedProcessOutcome {
                conclusion: ProcessConclusion::ContainmentFailure,
                evidence: Some(ProcessEvidence {
                    terminal_status,
                    stdout: empty.clone(),
                    stderr: empty,
                }),
            };
        }
    };
    observe(child, pipes, started, timeout_millis)
}

struct Pipe<R> {
    reader: R,
    limit: usize,
    bytes: Vec<u8>,
    closed: bool,
    truncated: bool,
}

impl<R: AsFd + Read> Pipe<R> {
    fn new(reader: R, limit: usize) -> io::Result<Self> {
        let flags = fs::fcntl_getfl(&reader)?;
        fs::fcntl_setfl(&reader, flags | OFlags::NONBLOCK)?;
        Ok(Self {
            reader,
            limit,
            bytes: Vec::new(),
            closed: false,
            truncated: false,
        })
    }

    fn read_once(&mut self) -> io::Result<bool> {
        if self.closed {
            return Ok(false);
        }
        let mut buffer = [0; 16 * 1024];
        match self.reader.read(&mut buffer) {
            Ok(0) => self.closed = true,
            Ok(count) => {
                let retained = count.min(self.limit.saturating_sub(self.bytes.len()));
                self.bytes.extend_from_slice(&buffer[..retained]);
                self.truncated = retained < count;
                self.closed = self.truncated;
                return Ok(true);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => {
                self.closed = true;
                return Err(error);
            }
        }
        Ok(false)
    }

    fn into_evidence(self) -> CapturedStream {
        CapturedStream {
            bytes: self.bytes,
            truncated: self.truncated,
        }
    }
}

struct Pipes {
    stdout: Pipe<ChildStdout>,
    stderr: Pipe<ChildStderr>,
}

impl Pipes {
    fn take(child: &mut Child, budget: ExecutionBudget) -> io::Result<Self> {
        let stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let stderr = child.stderr.take().ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Self {
            stdout: Pipe::new(stdout, budget.max_stdout_bytes)?,
            stderr: Pipe::new(stderr, budget.max_stderr_bytes)?,
        })
    }

    fn read_once(&mut self) -> Result<bool, ExecutionFailure> {
        let stdout = self.stdout.read_once();
        let stderr = self.stderr.read_once();
        if self.stdout.truncated {
            return Err(ExecutionFailure::StdoutTooLarge);
        }
        if self.stderr.truncated {
            return Err(ExecutionFailure::StderrTooLarge);
        }
        Ok(stdout.map_err(|_| ExecutionFailure::Observation)?
            | stderr.map_err(|_| ExecutionFailure::Observation)?)
    }

    fn closed(&self) -> bool {
        self.stdout.closed && self.stderr.closed
    }
}

fn observe(
    child: &mut Child,
    mut pipes: Pipes,
    started: Instant,
    millis: u64,
) -> CapturedProcessOutcome {
    let deadline = Duration::from_millis(millis);
    let mut status = None;
    let mut failure = None;
    let mut cleanup_started = None;
    let mut containment_failed = false;
    loop {
        let progress = match pipes.read_once() {
            Ok(progress) => progress,
            Err(reason) => {
                failure.get_or_insert(ProcessConclusion::Failed(reason));
                false
            }
        };
        if status.is_none() {
            match child.try_wait() {
                Ok(observed) => status = observed,
                Err(_) => {
                    failure.get_or_insert(ProcessConclusion::Failed(ExecutionFailure::Observation));
                }
            }
        }
        if status.is_some() && pipes.closed() {
            break;
        }
        if status.is_none() && started.elapsed() >= deadline {
            failure.get_or_insert(ProcessConclusion::TimedOut);
        }
        if (status.is_some() || failure.is_some()) && cleanup_started.is_none() {
            cleanup_started = Some(Instant::now());
            if status.is_none() {
                let _ = child.kill();
            }
        }
        if cleanup_started.is_some_and(|start| start.elapsed() >= CLEANUP_LIMIT) {
            containment_failed = true;
            break;
        }
        if !progress {
            thread::sleep(POLL_INTERVAL);
        }
    }
    let terminal_status = status.map(terminal);
    let conclusion = if containment_failed {
        ProcessConclusion::ContainmentFailure
    } else {
        failure
            .or_else(|| terminal_status.map(ProcessConclusion::Terminal))
            .unwrap_or(ProcessConclusion::ContainmentFailure)
    };
    CapturedProcessOutcome {
        conclusion,
        evidence: Some(ProcessEvidence {
            terminal_status,
            stdout: pipes.stdout.into_evidence(),
            stderr: pipes.stderr.into_evidence(),
        }),
    }
}

fn terminal(status: ExitStatus) -> TerminalStatus {
    status.code().map_or_else(
        || TerminalStatus::Signal(status.signal().unwrap_or(0)),
        TerminalStatus::ExitCode,
    )
}

fn reap_child(child: &mut Child, started: Instant) -> Option<ExitStatus> {
    while started.elapsed() < CLEANUP_LIMIT {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        thread::sleep(POLL_INTERVAL);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-019-AC-17")]
    #[test]
    fn native_export_reaps_and_retains_status_when_capture_setup_fails() {
        let start = Instant::now();
        let mut child = Command::new(SANDBOX)
            .args(["-p", NO_CHILDREN, "/bin/sleep", "10"])
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start a bounded native fixture");
        let mut diagnostic = None;
        let outcome = capture_spawned(
            &mut child,
            Err(io::ErrorKind::BrokenPipe.into()),
            start,
            5_000,
            &mut diagnostic,
        );
        assert!(matches!(
            outcome.conclusion,
            ProcessConclusion::ContainmentFailure
        ));
        assert!(
            outcome
                .evidence
                .is_some_and(|evidence| evidence.terminal_status.is_some())
        );
        assert!(diagnostic.is_some_and(|detail| detail.contains("bounded nonblocking")));
    }
}
