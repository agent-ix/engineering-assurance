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

use super::__private::{CompletedProcess, ProcessError, ProcessLimits};

const CLEANUP_LIMIT: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(2);
const READ_CHUNK: usize = 16 * 1024;

pub(super) fn run(
    command: Command,
    limits: ProcessLimits,
) -> Result<CompletedProcess, ProcessError> {
    // The binary may call the synchronous process host from a Tokio task.
    // A separate reactor thread lets synchronous callers drive Windows I/O.
    thread::scope(|scope| {
        thread::Builder::new()
            .spawn_scoped(scope, move || {
                let reactor = tokio::runtime::Builder::new_current_thread()
                    .enable_io()
                    .enable_time()
                    .build()
                    .map_err(unavailable)?;
                reactor.block_on(run_owned(command, limits, |job, child| job.adopt(child)))
            })
            .map_err(unavailable)?
            .join()
            .map_err(|_| ProcessError::Observation {
                detail: "Windows capture reactor panicked".to_owned(),
            })?
    })
}

#[implements("FR-019-AC-14", "FR-019-AC-15")]
async fn run_owned(
    mut command: Command,
    limits: ProcessLimits,
    adopt: impl FnOnce(&Job, &Child) -> Result<(), AdoptError>,
) -> Result<CompletedProcess, ProcessError> {
    let started = Instant::now();
    let job = Job::new_kill_on_close().map_err(unavailable)?;
    let (mut stdout, stdout_writer) = capture_pipe("stdout", started, limits.timeout).await?;
    let (mut stderr, stderr_writer) = capture_pipe("stderr", started, limits.timeout).await?;
    if started.elapsed() >= limits.timeout {
        return Err(ProcessError::TimedOut {
            timeout: limits.timeout,
        });
    }
    let mut child = command
        .creation_flags(SPAWN_FLAGS)
        .stdout(stdout_writer)
        .stderr(stderr_writer)
        .spawn()
        .map_err(unavailable)?;
    drop(command);
    if let Err(error) = adopt(&job, &child) {
        cleanup(&job, &mut child, Instant::now()).await?;
        return Err(unavailable(error));
    }

    let terminal = supervise(&mut child, &mut stdout, &mut stderr, started, limits).await;
    let cleaning = Instant::now();
    cleanup(&job, &mut child, cleaning).await?;
    let status = terminal?;
    while !(stdout.finished && stderr.finished) {
        if cleaning.elapsed() >= CLEANUP_LIMIT {
            return Err(ProcessError::Observation {
                detail: "Windows job exited before capture streams closed".to_owned(),
            });
        }
        stdout.read(limits.max_output_bytes)?;
        stderr.read(limits.max_output_bytes)?;
        if !(stdout.finished && stderr.finished) {
            pause(cleaning, CLEANUP_LIMIT).await;
        }
    }
    Ok(CompletedProcess {
        status,
        stdout: stdout.bytes,
        stderr: stderr.bytes,
    })
}

async fn supervise(
    child: &mut Child,
    stdout: &mut Capture,
    stderr: &mut Capture,
    started: Instant,
    limits: ProcessLimits,
) -> Result<ExitStatus, ProcessError> {
    loop {
        if started.elapsed() >= limits.timeout {
            return Err(ProcessError::TimedOut {
                timeout: limits.timeout,
            });
        }
        stdout.read(limits.max_output_bytes)?;
        stderr.read(limits.max_output_bytes)?;
        if let Some(status) = child.try_wait().map_err(observation)? {
            return Ok(status);
        }
        pause(started, limits.timeout).await;
    }
}

#[implements("FR-019-AC-14", "FR-019-AC-15")]
async fn cleanup(job: &Job, child: &mut Child, started: Instant) -> Result<(), ProcessError> {
    // A failed assignment can leave the child outside the job. A late exit
    // can race either kill call, so confirm exit and job state independently.
    let _ = job.terminate(1);
    let _ = child.kill();
    loop {
        if child.try_wait().map_err(observation)?.is_some()
            && job.counts().map_err(observation)?.active == 0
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
    use std::{env, fs, io::Write, path::Path, process};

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

    #[test]
    #[trace("FR-019-AC-15")]
    fn the_suspended_child_is_reaped_on_assignment_and_resume_errors() {
        use std::os::windows::io::AsHandle;

        let reactor = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("fixture reactor");
        for adopted in [false, true] {
            let directory = tempfile::tempdir().expect("fixture directory");
            let mut held = None;
            let started = Instant::now();
            let result = reactor.block_on(run_owned(
                fixture("adoption", directory.path(), false),
                ProcessLimits {
                    timeout: Duration::from_secs(2),
                    max_output_bytes: 1024,
                },
                |job, child| {
                    held = Some(
                        child
                            .as_handle()
                            .try_clone_to_owned()
                            .expect("hold process"),
                    );
                    if adopted {
                        job.adopt(child)?;
                        Err(AdoptError::Resume(io::Error::other(
                            "simulated resume failure",
                        )))
                    } else {
                        Err(AdoptError::Assign(io::Error::other(
                            "simulated assignment failure",
                        )))
                    }
                },
            ));
            assert!(matches!(result, Err(ProcessError::Unavailable { .. })));
            assert!(started.elapsed() < CLEANUP_LIMIT);
            assert!(
                wait_exit(&held.expect("fixture handle"), Duration::ZERO).expect("child state")
            );
            if !adopted {
                assert!(!directory.path().join("leader-ran").exists());
            }
        }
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
