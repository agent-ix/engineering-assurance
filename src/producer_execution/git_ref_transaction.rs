// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process mechanics for the guided approval ref transaction.

use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::__private::CompletedProcess;

/// An interactive Git ref update with bounded response reads and cleanup.
pub struct GitRefTransaction {
    child: Child,
    /// Standard error, kept in a file so that git never blocks on it.
    errors: File,
    deadline: Instant,
}

impl GitRefTransaction {
    /// Starts Git's update-ref transaction with the caller's repository and environment.
    ///
    /// # Errors
    ///
    /// Returns the OS error if Git cannot be launched with pipes.
    pub fn start(
        executable: &Path,
        global_arguments: &[&OsStr],
        repository: &Path,
        environment: &[(&OsStr, &OsStr)],
        removed_environment: &[&str],
        timeout: Duration,
    ) -> io::Result<Self> {
        let errors = tempfile::tempfile()?;
        let mut command = Command::new(executable);
        command
            .args(global_arguments)
            .args(["update-ref", "--stdin"])
            .current_dir(repository)
            .envs(environment.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(errors.try_clone()?));
        for name in removed_environment {
            command.env_remove(name);
        }
        let child = command.spawn()?;
        Ok(Self {
            child,
            errors,
            deadline: Instant::now() + timeout,
        })
    }

    /// Sends the next transaction command.
    ///
    /// # Errors
    ///
    /// Returns an error if the deadline passed or the command could not be sent.
    pub fn send(&mut self, command: &str) -> io::Result<()> {
        if Instant::now() >= self.deadline {
            return Err(no_response());
        }
        self.child
            .stdin
            .as_mut()
            .ok_or_else(no_response)?
            .write_all(command.as_bytes())
    }

    /// Reads and checks the exact response under the transaction deadline.
    ///
    /// # Errors
    ///
    /// Returns an error if the expected response cannot be read by the deadline.
    pub fn expect(&mut self, expected: &[u8]) -> io::Result<()> {
        let stdout = self.child.stdout.as_mut().ok_or_else(no_response)?;
        let mut scratch = [0];
        for byte in expected {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(no_response());
            }
            let timeout = Timespec::try_from(remaining).map_err(|_| no_response())?;
            let mut fds = [PollFd::new(&*stdout, PollFlags::IN)];
            if poll(&mut fds, Some(&timeout)).ok() != Some(1) {
                return Err(no_response());
            }
            stdout.read_exact(&mut scratch)?;
            if scratch[0] != *byte {
                return Err(no_response());
            }
        }
        Ok(())
    }
}

fn no_response() -> io::Error {
    io::Error::other("Git ref transaction did not complete")
}

const MAX_ERROR_BYTES: u64 = 64 * 1024;

impl GitRefTransaction {
    /// Ends the transaction, as dropping it does, and returns how git ended and
    /// the start of what it wrote on standard error.
    #[must_use]
    pub fn finish(mut self) -> Option<CompletedProcess> {
        self.close();
        let status = self.child.wait().ok()?;
        let mut stderr = Vec::new();
        self.errors.rewind().ok()?;
        (&mut self.errors)
            .take(MAX_ERROR_BYTES)
            .read_to_end(&mut stderr)
            .ok()?;
        Some(CompletedProcess {
            status,
            stdout: Vec::new(),
            stderr,
        })
    }

    fn close(&mut self) {
        // Closing input aborts an uncommitted transaction. Allow Git to clean up
        // its lock before escalating to a signal.
        drop(self.child.stdin.take());
        if wait_briefly(&mut self.child) {
            return;
        }
        if let Some(pid) = i32::try_from(self.child.id())
            .ok()
            .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
        if wait_briefly(&mut self.child) {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for GitRefTransaction {
    fn drop(&mut self) {
        self.close();
    }
}

fn wait_briefly(child: &mut Child) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => break,
        }
    }
    false
}
