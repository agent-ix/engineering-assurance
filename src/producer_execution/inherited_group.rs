// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Cleanup for a single CLI invocation running in an executor-owned group.

use std::{
    io,
    os::fd::AsFd,
    process::{Child, ExitStatus},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use ix_trace_rs::implements;
use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    io::Errno,
    process::{Pid, Signal, WaitOptions, getpgrp, getpid, kill_process, set_child_subreaper, wait},
};

use super::KernelConclusion;

const CLEANUP_LIMIT: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(1);
static ENABLED: AtomicBool = AtomicBool::new(false);

#[implements("FR-041-AC-38")]
pub(super) fn enable() -> io::Result<()> {
    let pid = getpid();
    if getpgrp() != pid {
        return Err(io::Error::other(
            "approval verifier must lead the invocation process group",
        ));
    }
    std::fs::read_dir("/proc/self/task")?;
    set_child_subreaper(Some(pid))?;
    ENABLED.store(true, Ordering::Release);
    Ok(())
}

pub(super) fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

pub(super) fn nonblocking(pipe: &impl AsFd) -> io::Result<()> {
    let flags = fcntl_getfl(pipe)?;
    fcntl_setfl(pipe, flags | OFlags::NONBLOCK)?;
    Ok(())
}

pub(super) fn supervise(
    child: &mut Child,
    timeout: Duration,
) -> (KernelConclusion, Option<ExitStatus>) {
    let started = Instant::now();
    let (conclusion, status) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (KernelConclusion::Terminal(status), Some(status)),
            Ok(None) if started.elapsed() < timeout => thread::sleep(POLL_INTERVAL),
            Ok(None) => break (KernelConclusion::TimedOut, None),
            Err(error) => break (KernelConclusion::Observation(error.to_string()), None),
        }
    };
    match clean(child, status) {
        Ok(status) => (conclusion, status),
        Err(error) => (KernelConclusion::Observation(error.to_string()), status),
    }
}

#[implements("FR-041-AC-39")]
pub(super) fn clean(
    child: &mut Child,
    mut status: Option<ExitStatus>,
) -> io::Result<Option<ExitStatus>> {
    let started = Instant::now();
    if status.is_none() {
        let _ = child.kill();
    }
    while started.elapsed() < CLEANUP_LIMIT {
        if status.is_none() {
            status = child.try_wait()?;
        }
        if status.is_some() {
            // Reap the direct tool via Child first. After that, adopted
            // orphans are the only children of this synchronous CLI.
            match wait(WaitOptions::NOHANG) {
                Err(Errno::CHILD) => return Ok(status),
                Ok(Some(_)) | Err(Errno::INTR) => continue,
                Ok(None) => signal_owned_children()?,
                Err(error) => return Err(error.into()),
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "could not confirm verifier subprocess cleanup",
    ))
}

fn signal_owned_children() -> io::Result<()> {
    for task in std::fs::read_dir("/proc/self/task")? {
        let children = match std::fs::read_to_string(task?.path().join("children")) {
            Ok(children) => children,
            Err(error) if super::is_vanished_process_error(&error) => continue,
            Err(error) => return Err(error),
        };
        for child in children.split_whitespace() {
            let pid = child
                .parse::<i32>()
                .ok()
                .and_then(Pid::from_raw)
                .ok_or_else(|| io::Error::other("invalid child process ID"))?;
            // The sole waiter has not reaped this child since reading its PID.
            match kill_process(pid, Signal::KILL) {
                Ok(()) | Err(Errno::SRCH) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(())
}
