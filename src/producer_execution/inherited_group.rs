// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Cleanup for a single CLI invocation running in an executor-owned group.

use std::{
    fs::File,
    io::{self, Read},
    os::fd::AsFd,
    process::{Child, ExitStatus},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use ix_trace_rs::implements;
use rustix::{
    fs::{
        Dir, Mode, OFlags, PROC_SUPER_MAGIC, ResolveFlags, fcntl_getfl, fcntl_setfl, fstatfs,
        openat2,
    },
    io::Errno,
    process::{Pid, Signal, WaitOptions, getpgrp, getpid, kill_process, set_child_subreaper, wait},
};

use super::KernelConclusion;

const CLEANUP_LIMIT: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(1);
static TASKS: OnceLock<File> = OnceLock::new();

#[implements("FR-041-AC-38")]
pub(super) fn enable() -> io::Result<()> {
    let pid = getpid();
    if getpgrp() != pid {
        return Err(io::Error::other(
            "approval verifier must lead the invocation process group",
        ));
    }
    adopt()
}

/// Makes this process the reaper of its descendants, without the condition of
/// [`enable`] that it leads its process group: that condition protects the
/// group of an executor, and this cleanup signals children one by one.
pub(super) fn adopt() -> io::Result<()> {
    let pid = getpid();
    let process = File::open("/proc/self")?;
    if fstatfs(&process)?.f_type != PROC_SUPER_MAGIC {
        return Err(io::Error::other("process cleanup requires procfs"));
    }
    let tasks = verified_tasks(&process, pid).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot observe child processes: {error}"),
        )
    })?;
    set_child_subreaper(Some(pid))?;
    let _ = TASKS.set(tasks);
    Ok(())
}

pub(super) fn enabled() -> bool {
    TASKS.get().is_some()
}

fn verified_tasks(process: &File, pid: Pid) -> io::Result<File> {
    let mut status = String::new();
    open_proc_entry(process, "status", OFlags::empty())?.read_to_string(&mut status)?;
    // NSpid lists identifiers from the procfs mount's namespace down to the
    // process's own. A single local identifier establishes that they agree.
    let namespace_pid = status
        .lines()
        .find_map(|line| line.strip_prefix("NSpid:"))
        .and_then(|ids| ids.trim().parse::<i32>().ok());
    let raw_pid = pid.as_raw_pid();
    if namespace_pid != Some(raw_pid) {
        return Err(io::Error::other(
            "cannot establish procfs PID namespace agreement",
        ));
    }
    let tasks = open_proc_entry(process, "task", OFlags::DIRECTORY)?;
    let current = open_proc_entry(&tasks, raw_pid.to_string(), OFlags::DIRECTORY)?;
    read_children(&current)?;
    Ok(tasks)
}

fn open_proc_entry(
    directory: &File,
    path: impl rustix::path::Arg,
    flags: OFlags,
) -> io::Result<File> {
    let file = openat2(
        directory,
        path,
        flags | OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?;
    Ok(File::from(file))
}

fn read_children(task: &File) -> io::Result<String> {
    let mut children = String::new();
    open_proc_entry(task, "children", OFlags::empty())?.read_to_string(&mut children)?;
    Ok(children)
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
    let tasks = TASKS
        .get()
        .ok_or_else(|| io::Error::other("verifier child observation was not enabled"))?;
    for entry in Dir::read_from(tasks)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == c"." || name == c".." {
            continue;
        }
        let children = match open_proc_entry(tasks, name, OFlags::DIRECTORY)
            .and_then(|task| read_children(&task))
        {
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

#[cfg(test)]
mod tests {
    use std::fs;

    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-041-AC-38")]
    fn inherited_group_preflight_rejects_unknown_or_different_pid_namespaces() {
        let proc = tempfile::tempdir().expect("procfs fixture");
        let task = proc.path().join("task/42");
        fs::create_dir_all(&task).expect("fixture task");
        fs::write(task.join("children"), "").expect("fixture child list");
        let process = File::open(proc.path()).expect("fixture process");
        let pid = Pid::from_raw(42).expect("fixture PID");
        for status in ["Name: verifier\n", "NSpid:\t41\n", "NSpid:\t42\t42\n"] {
            fs::write(proc.path().join("status"), status).expect("fixture namespace");
            let error = verified_tasks(&process, pid).expect_err("namespace must be refused");
            assert!(error.to_string().contains("PID namespace agreement"));
        }
        fs::write(proc.path().join("status"), "NSpid:\t42\n").expect("fixture namespace");
        assert!(verified_tasks(&process, pid).is_ok());
    }

    #[test]
    #[trace("FR-041-AC-38")]
    fn inherited_group_preflight_requires_a_readable_child_list() {
        let proc = tempfile::tempdir().expect("procfs fixture");
        let task = proc.path().join("task/42");
        fs::create_dir_all(&task).expect("fixture task");
        fs::write(proc.path().join("status"), "NSpid:\t42\n").expect("fixture namespace");
        let process = File::open(proc.path()).expect("fixture process");
        let pid = Pid::from_raw(42).expect("fixture PID");
        let error =
            verified_tasks(&process, pid).expect_err("absent children file must be refused");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        fs::create_dir(task.join("children")).expect("unreadable child list");
        assert!(verified_tasks(&process, pid).is_err());
    }
}
