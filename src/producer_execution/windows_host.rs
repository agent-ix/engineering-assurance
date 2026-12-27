// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Windows process containment and bounded stream capture for the binary host.

use std::{
    fs::OpenOptions,
    io,
    os::windows::process::CommandExt,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use child_tree_windows::{AdoptError, Job, SPAWN_FLAGS};
use ix_trace_rs::implements;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

use super::{
    __private::{CompletedProcess, ProcessError, ProcessLimits},
    CapturedProcessOutcome, CapturedStream, ExecutionBudget, ExecutionFailure, ProcessConclusion,
    ProcessEvidence, TerminalStatus,
    native::PrelaunchFailure,
};

const CLEANUP_LIMIT: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(2);
const READ_CHUNK: usize = 16 * 1024;

trait JobControl {
    fn adopt_child(&self, child: &Child) -> Result<(), AdoptError>;
    fn terminate_all(&self) -> io::Result<()>;
    fn is_empty(&self) -> io::Result<bool>;
    fn total_processes(&self) -> io::Result<u32>;
}

impl JobControl for Job {
    fn adopt_child(&self, child: &Child) -> Result<(), AdoptError> {
        self.adopt(child)
    }

    fn terminate_all(&self) -> io::Result<()> {
        self.terminate(1)
    }

    fn is_empty(&self) -> io::Result<bool> {
        self.counts().map(|counts| counts.active == 0)
    }

    fn total_processes(&self) -> io::Result<u32> {
        self.counts().map(|counts| counts.total)
    }
}

pub(super) fn run(
    command: Command,
    limits: ProcessLimits,
) -> Result<CompletedProcess, ProcessError> {
    legacy_result(
        run_with_capture(command, CaptureLimits::legacy(limits))
            .map_err(|failure| failure.error)?,
    )
}

#[derive(Clone, Copy)]
struct CaptureLimits {
    timeout: Duration,
    stdout: usize,
    stderr: usize,
    total_processes: Option<u32>,
}

impl CaptureLimits {
    fn legacy(limits: ProcessLimits) -> Self {
        Self {
            timeout: limits.timeout,
            stdout: limits.max_output_bytes,
            stderr: limits.max_output_bytes,
            total_processes: None,
        }
    }
}

enum End {
    Exited(ExitStatus),
    Failed(ProcessError),
    Containment(&'static str),
}

struct CaptureResult {
    end: End,
    stdout: CapturedStream,
    stderr: CapturedStream,
}

struct CaptureFailure {
    error: ProcessError,
    diagnostic: &'static str,
    spawn_failed: bool,
}

impl CaptureFailure {
    fn new(error: ProcessError, diagnostic: &'static str) -> Self {
        Self {
            error,
            diagnostic,
            spawn_failed: false,
        }
    }
}

fn legacy_result(capture: CaptureResult) -> Result<CompletedProcess, ProcessError> {
    match capture.end {
        End::Exited(status) => Ok(CompletedProcess {
            status,
            stdout: capture.stdout.bytes,
            stderr: capture.stderr.bytes,
        }),
        End::Failed(error) => Err(error),
        End::Containment(detail) => Err(ProcessError::Observation {
            detail: detail.into(),
        }),
    }
}

#[implements("FR-019-AC-17")]
pub(super) fn run_producer(
    command: Command,
    budget: ExecutionBudget,
    diagnostic: &mut Option<&'static str>,
) -> Result<CapturedProcessOutcome, PrelaunchFailure> {
    // The job counts its leader as well as its descendants. Count terminated
    // members too, so a short-lived child cannot disappear from the budget.
    let total_processes = u32::try_from(budget.max_descendants)
        .ok()
        .and_then(|bound| bound.checked_add(1))
        .ok_or_else(|| {
            PrelaunchFailure::containment(
                "Windows Job Object cannot represent the descendant budget",
            )
        })?;
    let limits = CaptureLimits {
        timeout: Duration::from_millis(budget.timeout_millis),
        stdout: budget.max_stdout_bytes,
        stderr: budget.max_stderr_bytes,
        total_processes: Some(total_processes),
    };
    let captured = match run_with_capture(command, limits) {
        Ok(captured) => captured,
        Err(CaptureFailure {
            error: ProcessError::TimedOut { .. },
            diagnostic,
            ..
        }) => {
            return Err(PrelaunchFailure::timed_out(diagnostic));
        }
        Err(failure) if failure.spawn_failed => {
            return Err(PrelaunchFailure::unavailable(failure.diagnostic));
        }
        Err(failure) => return Err(PrelaunchFailure::containment(failure.diagnostic)),
    };
    let (conclusion, terminal_status) = match captured.end {
        End::Exited(status) => {
            if let Some(code) = status.code() {
                let terminal = TerminalStatus::ExitCode(code);
                (ProcessConclusion::Terminal(terminal), Some(terminal))
            } else {
                *diagnostic = Some("Windows Job Object did not report a native process exit code");
                (ProcessConclusion::ContainmentFailure, None)
            }
        }
        End::Containment(reason) => {
            *diagnostic = Some(reason);
            (ProcessConclusion::ContainmentFailure, None)
        }
        End::Failed(error) => (producer_failure(error), None),
    };
    Ok(CapturedProcessOutcome {
        conclusion,
        evidence: Some(ProcessEvidence {
            terminal_status,
            stdout: captured.stdout,
            stderr: captured.stderr,
        }),
    })
}

fn producer_failure(error: ProcessError) -> ProcessConclusion {
    match error {
        ProcessError::TimedOut { .. } => ProcessConclusion::TimedOut,
        ProcessError::OutputTooLarge {
            stream: "stdout", ..
        } => ProcessConclusion::Failed(ExecutionFailure::StdoutTooLarge),
        ProcessError::OutputTooLarge {
            stream: "stderr", ..
        } => ProcessConclusion::Failed(ExecutionFailure::StderrTooLarge),
        _ => ProcessConclusion::Failed(ExecutionFailure::Observation),
    }
}

fn run_with_capture(
    command: Command,
    limits: CaptureLimits,
) -> Result<CaptureResult, CaptureFailure> {
    const REACTOR_UNAVAILABLE: &str = "Windows bounded capture reactor could not be established";
    // The binary may call the synchronous process host from a Tokio task.
    // A separate reactor thread lets synchronous callers drive Windows I/O.
    thread::scope(|scope| {
        thread::Builder::new()
            .spawn_scoped(scope, move || {
                let reactor = tokio::runtime::Builder::new_current_thread()
                    .enable_io()
                    .enable_time()
                    .build()
                    .map_err(|error| {
                        CaptureFailure::new(unavailable(error), REACTOR_UNAVAILABLE)
                    })?;
                reactor.block_on(run_captured(
                    command,
                    limits,
                    Job::new_kill_on_close,
                    Command::spawn,
                ))
            })
            .map_err(|error| CaptureFailure::new(unavailable(error), REACTOR_UNAVAILABLE))?
            .join()
            .map_err(|_| {
                CaptureFailure::new(
                    ProcessError::Observation {
                        detail: "Windows capture reactor panicked".to_owned(),
                    },
                    "Windows bounded capture reactor stopped before completion",
                )
            })?
    })
}

#[cfg(test)]
async fn run_owned<J: JobControl>(
    command: Command,
    limits: ProcessLimits,
    create_job: impl FnOnce() -> io::Result<J>,
    spawn: impl FnOnce(&mut Command) -> io::Result<Child>,
) -> Result<CompletedProcess, ProcessError> {
    legacy_result(
        run_captured(command, CaptureLimits::legacy(limits), create_job, spawn)
            .await
            .map_err(|failure| failure.error)?,
    )
}

#[implements("FR-019-AC-14", "FR-019-AC-15")]
async fn run_captured<J: JobControl>(
    mut command: Command,
    limits: CaptureLimits,
    create_job: impl FnOnce() -> io::Result<J>,
    spawn: impl FnOnce(&mut Command) -> io::Result<Child>,
) -> Result<CaptureResult, CaptureFailure> {
    const DEADLINE: &str = "Windows producer deadline expired before launch";
    const CLEANUP: &str =
        "Windows could not confirm child exit and an empty job in the cleanup bound";
    let started = Instant::now();
    let job = create_job().map_err(|error| {
        CaptureFailure::new(
            unavailable(error),
            "Windows could not establish a private kill-on-close Job Object",
        )
    })?;
    let (mut stdout, stdout_writer) = capture_pipe("stdout", started, limits.timeout)
        .await
        .map_err(|error| {
            CaptureFailure::new(error, "Windows could not establish bounded stdout capture")
        })?;
    let (mut stderr, stderr_writer) = capture_pipe("stderr", started, limits.timeout)
        .await
        .map_err(|error| {
            CaptureFailure::new(error, "Windows could not establish bounded stderr capture")
        })?;
    if started.elapsed() >= limits.timeout {
        return Err(CaptureFailure::new(
            ProcessError::TimedOut {
                timeout: limits.timeout,
            },
            DEADLINE,
        ));
    }
    command
        .creation_flags(SPAWN_FLAGS)
        .stdout(stdout_writer)
        .stderr(stderr_writer);
    let mut child = spawn(&mut command).map_err(|error| CaptureFailure {
        error: unavailable(error),
        diagnostic: "Windows could not create the pinned producer suspended",
        spawn_failed: true,
    })?;
    drop(command);
    let suspended_failure = if started.elapsed() >= limits.timeout {
        Some((
            ProcessError::TimedOut {
                timeout: limits.timeout,
            },
            DEADLINE,
        ))
    } else {
        job.adopt_child(&child).err().map(|error| (unavailable(error),
            "Windows could not adopt the suspended producer into its Job Object before execution"))
    };
    if let Some((failure, diagnostic)) = suspended_failure {
        let cleaned = cleanup(&job, &mut child, Instant::now()).await;
        if limits.total_processes.is_none() {
            cleaned.map_err(|error| CaptureFailure::new(error, CLEANUP))?;
            return Err(CaptureFailure::new(failure, diagnostic));
        }
        let end = if cleaned.is_err() {
            End::Containment(CLEANUP)
        } else if matches!(failure, ProcessError::TimedOut { .. }) {
            End::Failed(failure)
        } else {
            End::Containment(diagnostic)
        };
        return Ok(capture_result(end, stdout, stderr));
    }

    let mut end = supervise(&job, &mut child, &mut stdout, &mut stderr, started, limits).await;
    let cleaning = Instant::now();
    if let Err(error) = cleanup(&job, &mut child, cleaning).await {
        if limits.total_processes.is_none() {
            return Err(CaptureFailure::new(error, CLEANUP));
        }
        end = End::Containment(CLEANUP);
        return Ok(capture_result(end, stdout, stderr));
    }
    // Once the job is empty, its total is final. Count again to include any
    // descendants created between the last poll and termination.
    if let Err(detail) = check_population(&job, limits.total_processes) {
        end = End::Containment(detail);
    }
    while matches!(end, End::Exited(_)) && !(stdout.finished && stderr.finished) {
        if cleaning.elapsed() >= CLEANUP_LIMIT {
            end = End::Containment("Windows job exited before capture streams closed");
            break;
        }
        if let Err(error) = stdout
            .read(limits.stdout)
            .and_then(|()| stderr.read(limits.stderr))
        {
            end = End::Failed(error);
            break;
        }
        if !(stdout.finished && stderr.finished) {
            pause(cleaning, CLEANUP_LIMIT).await;
        }
    }
    Ok(capture_result(end, stdout, stderr))
}

fn capture_result(end: End, stdout: Capture, stderr: Capture) -> CaptureResult {
    CaptureResult {
        end,
        stdout: stdout.into_stream(),
        stderr: stderr.into_stream(),
    }
}

async fn supervise(
    job: &impl JobControl,
    child: &mut Child,
    stdout: &mut Capture,
    stderr: &mut Capture,
    started: Instant,
    limits: CaptureLimits,
) -> End {
    loop {
        if started.elapsed() >= limits.timeout {
            return End::Failed(ProcessError::TimedOut {
                timeout: limits.timeout,
            });
        }
        if let Err(detail) = check_population(job, limits.total_processes) {
            return End::Containment(detail);
        }
        if let Err(error) = stdout
            .read(limits.stdout)
            .and_then(|()| stderr.read(limits.stderr))
        {
            return End::Failed(error);
        }
        match child.try_wait() {
            Ok(Some(status)) => return End::Exited(status),
            Ok(None) => (),
            Err(error) => return End::Failed(observation(error)),
        }
        pause(started, limits.timeout).await;
    }
}

fn check_population(job: &impl JobControl, limit: Option<u32>) -> Result<(), &'static str> {
    let Some(limit) = limit else { return Ok(()) };
    let count = job
        .total_processes()
        .map_err(|_| "Windows Job Object descendant count could not be observed")?;
    if count > limit {
        return Err("Windows Job Object exceeded the request's descendant budget");
    }
    Ok(())
}

#[implements("FR-019-AC-14", "FR-019-AC-15")]
async fn cleanup(
    job: &impl JobControl,
    child: &mut Child,
    started: Instant,
) -> Result<(), ProcessError> {
    // A failed assignment can leave the child outside the job. A late exit
    // can race either kill call, so confirm exit and job state independently.
    let _ = job.terminate_all();
    let _ = child.kill();
    loop {
        if child.try_wait().map_err(observation)?.is_some()
            && job.is_empty().map_err(observation)?
        {
            return Ok(());
        }
        if started.elapsed() >= CLEANUP_LIMIT {
            return Err(ProcessError::Observation {
                detail: "Windows child exit or job emptiness could not be confirmed within cleanup limit"
                    .to_owned(),
            });
        }
        pause(started, CLEANUP_LIMIT).await;
    }
}

async fn pause(started: Instant, budget: Duration) {
    tokio::time::sleep(POLL_INTERVAL.min(budget.saturating_sub(started.elapsed()))).await;
}

struct Capture {
    stream: &'static str,
    reader: NamedPipeServer,
    bytes: Vec<u8>,
    finished: bool,
    truncated: bool,
}

impl Capture {
    fn read(&mut self, limit: usize) -> Result<(), ProcessError> {
        if self.finished {
            return Ok(());
        }
        let mut buffer = [0; READ_CHUNK];
        let lent = buffer
            .len()
            .min(limit.saturating_sub(self.bytes.len()).saturating_add(1));
        match self.reader.try_read(&mut buffer[..lent]) {
            Ok(count) if count > limit.saturating_sub(self.bytes.len()) => {
                self.bytes
                    .extend_from_slice(&buffer[..limit.saturating_sub(self.bytes.len())]);
                self.truncated = true;
                Err(ProcessError::OutputTooLarge {
                    stream: self.stream,
                    limit,
                })
            }
            Ok(0) => {
                self.finished = true;
                Ok(())
            }
            Ok(count) => {
                self.bytes.extend_from_slice(&buffer[..count]);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                self.finished = true;
                Ok(())
            }
            Err(error) => Err(ProcessError::OutputUnreadable {
                stream: self.stream,
                detail: error.to_string(),
            }),
        }
    }

    fn into_stream(self) -> CapturedStream {
        CapturedStream {
            bytes: self.bytes,
            truncated: self.truncated,
        }
    }
}

async fn capture_pipe(
    stream: &'static str,
    started: Instant,
    timeout: Duration,
) -> Result<(Capture, Stdio), ProcessError> {
    // An invocation-unique, local, single-instance pipe gives the reactor a
    // cancellable reader and the child an ordinary writable stdio handle.
    let name = format!(r"\\.\pipe\engineering-assurance-{}", uuid::Uuid::new_v4());
    let reader = ServerOptions::new()
        .access_outbound(false)
        .first_pipe_instance(true)
        .max_instances(1)
        .reject_remote_clients(true)
        .create(&name)
        .map_err(unavailable)?;
    let writer = OpenOptions::new()
        .write(true)
        .open(name)
        .map_err(unavailable)?;
    tokio::time::timeout(timeout.saturating_sub(started.elapsed()), reader.connect())
        .await
        .map_err(|_| ProcessError::TimedOut { timeout })?
        .map_err(unavailable)?;
    Ok((
        Capture {
            stream,
            reader,
            bytes: Vec::new(),
            finished: false,
            truncated: false,
        },
        writer.into(),
    ))
}

fn unavailable(error: impl std::fmt::Display) -> ProcessError {
    ProcessError::Unavailable {
        detail: error.to_string(),
    }
}

fn observation(error: io::Error) -> ProcessError {
    ProcessError::Observation {
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, env, fs, io::Write, os::windows::io::AsHandle, path::Path, process};

    use child_tree_windows::wait_exit;
    use ix_trace_rs::trace;

    const MODE: &str = "EA_WINDOWS_HOST_FIXTURE_MODE";
    const DIR: &str = "EA_WINDOWS_HOST_FIXTURE_DIR";
    const PIPES: &str = "EA_WINDOWS_HOST_FIXTURE_INHERIT_PIPES";
    const LIFETIME: Duration = Duration::from_secs(3);

    fn fixture(mode: &str, directory: &Path, inherit: bool) -> Command {
        let (_, module) = module_path!().split_once("::").expect("fixture module");
        let test = format!("{module}::fixture_process");
        let mut command = Command::new(env::current_exe().expect("test executable"));
        command
            .args(["--exact", &test, "--ignored", "--nocapture"])
            .env(MODE, mode)
            .env(DIR, directory)
            .env(PIPES, if inherit { "yes" } else { "no" });
        command
    }

    fn fixtures_ready(directory: &Path) {
        let started = Instant::now();
        while !directory.join("started").is_file() {
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "descendant did not start"
            );
            thread::sleep(POLL_INTERVAL);
        }
    }

    #[test]
    #[ignore = "executed as a child by the containment tests"]
    #[allow(
        clippy::zombie_processes,
        reason = "the fixture leaves its descendant to the process host"
    )]
    fn fixture_process() {
        let Ok(mode) = env::var(MODE) else { return };
        let directory = env::var_os(DIR).expect("fixture directory");
        let directory = Path::new(&directory);
        match mode.as_str() {
            "descendant" => {
                fs::write(directory.join("started"), "ready").expect("descendant marker");
                thread::sleep(LIFETIME);
                fs::write(directory.join("survived"), "survived").expect("survival marker");
            }
            "owner" => {
                let _ = run(
                    fixture("wait", directory, true),
                    ProcessLimits {
                        timeout: Duration::from_secs(10),
                        max_output_bytes: 1024,
                    },
                );
            }
            "adoption" => {
                fs::write(directory.join("leader-ran"), "started").expect("leader marker");
                thread::sleep(LIFETIME);
            }
            "streams" => {
                io::stderr()
                    .write_all(b"tight limit")
                    .expect("fixture stderr");
                process::exit(0);
            }
            "short-children" => {
                for _ in 0..2 {
                    assert!(
                        fixture("streams", directory, false)
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status()
                            .expect("short child ends")
                            .success()
                    );
                }
                process::exit(0);
            }
            "exit" | "wait" | "overflow" => {
                let mut descendant = fixture("descendant", directory, true);
                if env::var(PIPES).as_deref() == Ok("no") {
                    descendant.stdout(Stdio::null()).stderr(Stdio::null());
                }
                descendant.spawn().expect("descendant starts");
                fixtures_ready(directory);
                if mode == "wait" {
                    thread::sleep(LIFETIME);
                } else if mode == "overflow" {
                    io::stdout()
                        .write_all(&[b'x'; 4096])
                        .expect("overflow stimulus");
                }
                io::stdout().write_all(b"fixture stdout").expect("stdout");
                io::stderr().write_all(b"fixture stderr").expect("stderr");
                process::exit(7);
            }
            _ => panic!("invalid fixture mode"),
        }
    }

    #[test]
    #[trace("FR-019-AC-14")]
    fn pipes_and_cleanup_stay_bounded_for_all_leader_outcomes() {
        let mut directories = Vec::new();
        for (mode, timeout) in [
            ("exit", Duration::from_secs(2)),
            ("wait", Duration::from_millis(1500)),
            ("overflow", Duration::from_secs(2)),
        ] {
            for inherit in [true, false] {
                let directory = tempfile::tempdir().expect("fixture directory");
                let started = Instant::now();
                let outcome = run(
                    fixture(mode, directory.path(), inherit),
                    ProcessLimits {
                        timeout,
                        max_output_bytes: 1024,
                    },
                );
                assert!(
                    started.elapsed() < timeout + CLEANUP_LIMIT,
                    "{mode} {inherit}"
                );
                assert!(directory.path().join("started").is_file());
                match mode {
                    "exit" => {
                        let captured = outcome.expect("completed fixture");
                        assert_eq!(captured.status.code(), Some(7));
                        assert!(captured.stdout.ends_with(b"fixture stdout"));
                        assert_eq!(captured.stderr, b"fixture stderr");
                    }
                    "wait" => assert!(matches!(outcome, Err(ProcessError::TimedOut { .. }))),
                    "overflow" => assert!(matches!(
                        outcome,
                        Err(ProcessError::OutputTooLarge {
                            stream: "stdout",
                            limit: 1024
                        })
                    )),
                    _ => unreachable!("fixed fixture mode"),
                }
                directories.push(directory);
            }
        }
        thread::sleep(LIFETIME);
        for directory in directories {
            assert!(!directory.path().join("survived").exists());
        }
    }

    fn producer_budget() -> ExecutionBudget {
        ExecutionBudget {
            timeout_millis: 4000,
            max_stdout_bytes: 1024,
            max_stderr_bytes: b"tight limit".len(),
            max_input_bytes: 1,
            max_output_artifacts: 1,
            max_output_bytes: 1,
            max_descendants: 1,
            max_concurrency: 1,
        }
    }

    #[test]
    #[trace("FR-019-AC-17")]
    fn producer_uses_each_stream_limit_and_retains_the_bounded_prefix() {
        let directory = tempfile::tempdir().expect("fixture directory");
        let mut budget = producer_budget();
        let completed = run_producer(
            fixture("streams", directory.path(), false),
            budget,
            &mut None,
        )
        .expect("capture at exact stderr limit");
        assert!(matches!(
            completed.conclusion,
            ProcessConclusion::Terminal(TerminalStatus::ExitCode(0))
        ));
        assert_eq!(
            completed.evidence.expect("process evidence").stderr.bytes,
            b"tight limit"
        );

        budget.max_stderr_bytes -= 1;
        let bounded = run_producer(
            fixture("streams", directory.path(), false),
            budget,
            &mut None,
        )
        .expect("bounded oversized capture");
        assert!(matches!(
            bounded.conclusion,
            ProcessConclusion::Failed(ExecutionFailure::StderrTooLarge)
        ));
        let evidence = bounded.evidence.expect("bounded process evidence");
        assert_eq!(evidence.stderr.bytes, b"tight limi");
        assert!(evidence.stderr.truncated);
    }

    #[test]
    #[trace("FR-019-AC-17")]
    fn short_lived_job_members_count_toward_the_producer_limit() {
        let directory = tempfile::tempdir().expect("fixture directory");
        let mut budget = producer_budget();
        let mut diagnostic = None;
        let refused = run_producer(
            fixture("short-children", directory.path(), false),
            budget,
            &mut diagnostic,
        )
        .expect("bounded refusal");
        assert!(matches!(
            refused.conclusion,
            ProcessConclusion::ContainmentFailure
        ));
        assert!(refused.evidence.is_some());
        assert_eq!(
            diagnostic,
            Some("Windows Job Object exceeded the request's descendant budget")
        );

        budget.max_descendants = 2;
        let completed = run_producer(
            fixture("short-children", directory.path(), false),
            budget,
            &mut None,
        )
        .expect("two short children are in budget");
        assert!(matches!(
            completed.conclusion,
            ProcessConclusion::Terminal(TerminalStatus::ExitCode(0))
        ));
    }

    struct RejectedJob<'a> {
        assigned: &'a Cell<bool>,
        termination_requested: &'a Cell<bool>,
        refuse_resume: bool,
        confirm_empty: bool,
    }

    impl JobControl for RejectedJob<'_> {
        fn adopt_child(&self, _: &Child) -> Result<(), AdoptError> {
            if self.refuse_resume {
                // Model assignment followed by a refusal before resume. The
                // dependency's real adopt method performs both operations.
                self.assigned.set(true);
                Err(AdoptError::Resume(io::Error::other(
                    "fixture resume failure",
                )))
            } else {
                Err(AdoptError::Assign(io::Error::other(
                    "fixture assignment failure",
                )))
            }
        }

        fn terminate_all(&self) -> io::Result<()> {
            self.termination_requested.set(true);
            Ok(())
        }

        fn is_empty(&self) -> io::Result<bool> {
            Ok(!self.assigned.get() || (self.termination_requested.get() && self.confirm_empty))
        }

        fn total_processes(&self) -> io::Result<u32> {
            Ok(u32::from(self.assigned.get()))
        }
    }

    fn fixture_reactor() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("fixture reactor")
    }

    #[test]
    #[trace("FR-019-AC-15")]
    fn setup_failure_checks_the_suspended_child_and_reports_unconfirmed_cleanup() {
        let reactor = fixture_reactor();
        for (refuse_resume, confirm_empty) in [(false, true), (true, true), (true, false)] {
            let directory = tempfile::tempdir().expect("fixture directory");
            let assigned = Cell::new(false);
            let termination_requested = Cell::new(false);
            let mut held = None;
            let timeout = Duration::from_secs(2);
            let started = Instant::now();
            let result = reactor.block_on(run_owned(
                fixture("adoption", directory.path(), false),
                ProcessLimits {
                    timeout,
                    max_output_bytes: 1024,
                },
                || {
                    Ok(RejectedJob {
                        assigned: &assigned,
                        termination_requested: &termination_requested,
                        refuse_resume,
                        confirm_empty,
                    })
                },
                |command| {
                    let child = command.spawn()?;
                    held = Some(
                        child
                            .as_handle()
                            .try_clone_to_owned()
                            .expect("hold process"),
                    );
                    Ok(child)
                },
            ));
            if confirm_empty {
                let error = if refuse_resume {
                    "fixture resume failure"
                } else {
                    "fixture assignment failure"
                };
                assert!(
                    matches!(result, Err(ProcessError::Unavailable { detail }) if detail.contains(error))
                );
            } else {
                assert!(matches!(
                    result,
                    Err(ProcessError::Observation { detail }) if detail.contains("could not be confirmed")
                ));
            }
            assert_eq!(assigned.get(), refuse_resume);
            assert!(termination_requested.get());
            assert!(started.elapsed() < timeout + CLEANUP_LIMIT);
            assert!(
                wait_exit(&held.expect("fixture handle"), Duration::ZERO).expect("child state")
            );
            assert!(!directory.path().join("leader-ran").exists());
        }
    }

    #[test]
    #[trace("FR-019-AC-14")]
    fn a_spawn_that_finishes_after_the_deadline_never_adopts_or_executes() {
        let directory = tempfile::tempdir().expect("fixture directory");
        let assigned = Cell::new(false);
        let termination_requested = Cell::new(false);
        let mut held = None;
        let timeout = Duration::from_secs(2);
        let result = fixture_reactor().block_on(run_owned(
            fixture("adoption", directory.path(), false),
            ProcessLimits {
                timeout,
                max_output_bytes: 1024,
            },
            || {
                Ok(RejectedJob {
                    assigned: &assigned,
                    termination_requested: &termination_requested,
                    refuse_resume: true,
                    confirm_empty: true,
                })
            },
            |command| {
                let child = command.spawn()?;
                held = Some(
                    child
                        .as_handle()
                        .try_clone_to_owned()
                        .expect("hold process"),
                );
                thread::sleep(timeout);
                Ok(child)
            },
        ));
        assert!(
            matches!(result, Err(ProcessError::TimedOut { timeout: observed }) if observed == timeout)
        );
        assert!(!assigned.get());
        assert!(termination_requested.get());
        assert!(wait_exit(&held.expect("fixture handle"), Duration::ZERO).expect("child state"));
        assert!(!directory.path().join("leader-ran").exists());
    }

    #[test]
    #[trace("FR-019-AC-15")]
    fn killing_the_owner_after_adoption_kills_the_descendant() {
        let directory = tempfile::tempdir().expect("fixture directory");
        let mut owner = fixture("owner", directory.path(), false)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("owner process");
        fixtures_ready(directory.path());
        owner.kill().expect("terminate owner");
        assert!(!owner.wait().expect("reap owner").success());
        thread::sleep(LIFETIME);
        assert!(!directory.path().join("survived").exists());
    }
}
