// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Rust-owned executable fixture for the bounded producer contract tests.

#![forbid(unsafe_code)]

use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::Path,
    process::{self, Command},
    thread,
    time::Duration,
};

fn argument(arguments: &mut impl Iterator<Item = OsString>) -> OsString {
    arguments
        .next()
        .unwrap_or_else(|| fail("missing fixture argument"))
}

fn text(value: OsString) -> String {
    value
        .into_string()
        .unwrap_or_else(|_| fail("fixture argument must be UTF-8"))
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    process::exit(125);
}

fn wait_for(path: &Path) {
    while !path.exists() {
        thread::sleep(Duration::from_millis(1));
    }
}

fn fixture_executable() -> OsString {
    env::var_os("EA_FIXTURE_EXECUTABLE")
        .unwrap_or_else(|| fail("missing retained fixture executable binding"))
}

fn write_stdout(bytes: &[u8]) {
    io::stdout()
        .write_all(bytes)
        .unwrap_or_else(|_| fail("cannot write fixture stdout"));
}

fn copy_stdin(arguments: &mut impl Iterator<Item = OsString>) {
    let output = argument(arguments);
    let mut bytes = Vec::new();
    io::stdin()
        .read_to_end(&mut bytes)
        .unwrap_or_else(|_| fail("cannot read fixture stdin"));
    fs::write(output, &bytes).unwrap_or_else(|_| fail("cannot write fixture output"));
    write_stdout(&bytes);
}

fn emit_tree(arguments: &mut impl Iterator<Item = OsString>) {
    let root = argument(arguments);
    let nested = Path::new(&root).join("nested");
    fs::create_dir_all(&nested).unwrap_or_else(|_| fail("cannot create output tree"));
    fs::write(nested.join("report.json"), b"{\"passed\":true}\n")
        .unwrap_or_else(|_| fail("cannot write tree output"));
}

#[cfg(unix)]
fn emit_tree_link(arguments: &mut impl Iterator<Item = OsString>) {
    let root = argument(arguments);
    std::os::unix::fs::symlink("/etc/passwd", Path::new(&root).join("external"))
        .unwrap_or_else(|_| fail("cannot create output symlink"));
}

fn wait_read(arguments: &mut impl Iterator<Item = OsString>) {
    let ready = argument(arguments);
    let release = argument(arguments);
    let input = argument(arguments);
    fs::write(&ready, b"ready").unwrap_or_else(|_| fail("cannot write ready marker"));
    wait_for(Path::new(&release));
    let bytes = fs::read(input).unwrap_or_else(|_| fail("cannot read retained input"));
    write_stdout(&bytes);
}

fn exit_with_output(arguments: &mut impl Iterator<Item = OsString>) -> ! {
    let code = text(argument(arguments))
        .parse::<i32>()
        .unwrap_or_else(|_| fail("invalid exit code"));
    write_stdout(argument(arguments).as_encoded_bytes());
    process::exit(code);
}

fn write_and_exit(arguments: &mut impl Iterator<Item = OsString>) -> ! {
    let output = argument(arguments);
    let code = text(argument(arguments))
        .parse::<i32>()
        .unwrap_or_else(|_| fail("invalid exit code"));
    fs::write(output, b"unaccepted output")
        .unwrap_or_else(|_| fail("cannot write unaccepted output"));
    process::exit(code);
}

fn wait(arguments: &mut impl Iterator<Item = OsString>) {
    let millis = text(argument(arguments))
        .parse::<u64>()
        .unwrap_or_else(|_| fail("invalid wait duration"));
    thread::sleep(Duration::from_millis(millis));
}

fn spawn_child(arguments: &mut impl Iterator<Item = OsString>) {
    let ready = argument(arguments);
    let completed = argument(arguments);
    // Outlives the caller's rendezvous timeout (30s): the child must only end
    // by the caller cancelling or timing out the request, never on its own.
    let mut child = Command::new(fixture_executable())
        .args(["wait", "60000"])
        .spawn()
        .unwrap_or_else(|_| fail("cannot spawn fixture child"));
    fs::write(ready, b"ready").unwrap_or_else(|_| fail("cannot write ready marker"));
    let _ = child.wait();
    fs::write(completed, b"completed").unwrap_or_else(|_| fail("cannot write completion marker"));
}

fn escape(arguments: &mut impl Iterator<Item = OsString>) {
    let pid_path = argument(arguments);
    let mut child = Command::new(fixture_executable())
        .arg("escape-child")
        .arg(pid_path)
        .spawn()
        .unwrap_or_else(|_| fail("cannot spawn escaping fixture"));
    let _ = child.wait();
}

fn escape_child(arguments: &mut impl Iterator<Item = OsString>) {
    #[cfg(unix)]
    let session = rustix::process::setsid().is_ok();
    #[cfg(not(unix))]
    let session = false;
    if !session {
        fail("cannot create fixture session");
    }
    fs::write(argument(arguments), process::id().to_string())
        .unwrap_or_else(|_| fail("cannot write escaped pid"));
    thread::sleep(Duration::from_secs(10));
}

#[cfg(unix)]
fn spawn_group_escape(arguments: &mut impl Iterator<Item = OsString>) {
    let producer_pid = argument(arguments);
    let descendant_pid = argument(arguments);
    let mut child = Command::new(fixture_executable())
        .arg("group-escape-child")
        .arg(&descendant_pid)
        .spawn()
        .unwrap_or_else(|_| fail("cannot spawn nested fixture child"));
    let ready_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !Path::new(&descendant_pid).exists() {
        if std::time::Instant::now() >= ready_deadline {
            fail("nested fixture child did not become ready");
        }
        thread::sleep(Duration::from_millis(1));
    }
    fs::write(producer_pid, process::id().to_string())
        .unwrap_or_else(|_| fail("cannot write producer pid"));
    let _ = child.wait();
}

#[cfg(unix)]
fn group_escape_child(arguments: &mut impl Iterator<Item = OsString>) {
    let Some(pid) = rustix::process::Pid::from_raw(
        i32::try_from(process::id()).unwrap_or_else(|_| fail("fixture pid is out of range")),
    ) else {
        fail("fixture pid is invalid");
    };
    rustix::process::setpgid(Some(pid), Some(pid))
        .unwrap_or_else(|_| fail("cannot move nested child to its own process group"));
    fs::write(argument(arguments), process::id().to_string())
        .unwrap_or_else(|_| fail("cannot write nested child pid"));
    thread::sleep(Duration::from_secs(60));
}

fn own_path() -> std::path::PathBuf {
    env::current_exe().unwrap_or_else(|_| fail("cannot resolve current executable"))
}

fn self_exe() {
    write_stdout(own_path().as_os_str().as_encoded_bytes());
}

fn argv0() {
    let argv0 = env::args_os()
        .next()
        .unwrap_or_else(|| fail("missing argv[0]"));
    write_stdout(argv0.as_encoded_bytes());
}

fn reexec() {
    let output = Command::new(own_path())
        .args(["emit", "reexecuted"])
        .output()
        .unwrap_or_else(|_| fail("cannot re-execute current executable"));
    if !output.status.success() {
        fail("re-executed fixture failed");
    }
    write_stdout(&output.stdout);
}

fn sibling(arguments: &mut impl Iterator<Item = OsString>) {
    let name = argument(arguments);
    let path = own_path();
    let directory = path
        .parent()
        .unwrap_or_else(|| fail("current executable has no directory"));
    let output = Command::new(directory.join(name))
        .args(["emit", "sibling-ran"])
        .output()
        .unwrap_or_else(|_| fail("cannot run sibling executable"));
    if !output.status.success() {
        fail("sibling fixture failed");
    }
    write_stdout(&output.stdout);
}

#[cfg(all(target_os = "linux", feature = "full"))]
fn inherited_group_host(arguments: &mut impl Iterator<Item = OsString>) {
    use std::{ffi::OsStr, time::Instant};

    use engineering_assurance::producer_execution::__private::{
        ProcessError, ProcessLimits, enable_inherited_process_group, run,
    };

    enable_inherited_process_group().unwrap_or_else(|error| fail(&error.to_string()));
    let mode = argument(arguments);
    let pid_path = argument(arguments);
    let timeout = Duration::from_secs(1);
    let started = Instant::now();
    let result = run(
        own_path().as_os_str(),
        &[OsStr::new("inherited-group-tool"), &mode, &pid_path],
        ProcessLimits {
            timeout,
            max_output_bytes: 1024,
        },
    );
    let cleanup = Duration::from_secs(1);
    // For a prompt tool exit, the entire invocation must fit in the cleanup
    // ceiling. Counting from before launch is stricter than from tool exit.
    let bound = if mode == "exit" {
        cleanup
    } else {
        timeout + cleanup
    };
    if started.elapsed() >= bound {
        fail("inherited tool cleanup exceeded its deadline");
    }
    let pid = fs::read_to_string(pid_path).unwrap_or_else(|_| fail("missing descendant PID"));
    if Path::new("/proc").join(pid).exists() {
        fail("inherited tool's descendant was not reaped by the host");
    }
    match result {
        Ok(output)
            if mode == "exit"
                && output.status.success()
                && output.stdout == b"tool stdout"
                && output.stderr == b"tool stderr" =>
        {
            write_stdout(b"tool exited");
        }
        Err(ProcessError::TimedOut { timeout: observed })
            if mode == "timeout" && observed == timeout =>
        {
            write_stdout(b"tool timed out");
        }
        Err(error) => fail(&error.to_string()),
        Ok(_) => fail("unexpected inherited tool outcome"),
    }
}

#[cfg(all(target_os = "linux", feature = "full"))]
#[allow(
    clippy::zombie_processes,
    reason = "in exit mode the subreaper under test must adopt and reap the live descendant"
)]
fn inherited_group_tool(arguments: &mut impl Iterator<Item = OsString>) {
    let mode = argument(arguments);
    let pid_path = argument(arguments);
    let mut descendant = Command::new(own_path())
        .args(["wait", "60000"])
        .spawn()
        .unwrap_or_else(|_| fail("cannot spawn descendant holding both streams"));
    fs::write(pid_path, descendant.id().to_string())
        .unwrap_or_else(|_| fail("cannot write descendant PID"));
    write_stdout(b"tool stdout");
    eprint!("tool stderr");
    if mode == "timeout" {
        let _ = descendant.wait();
    }
    // In exit mode the subreaper must adopt the live descendant and reap it.
}

fn main() {
    let mut arguments = env::args_os();
    let executable = argument(&mut arguments);
    #[cfg(all(target_os = "linux", feature = "full"))]
    {
        let path = Path::new(&executable);
        if matches!(
            path.file_name().and_then(|name| name.to_str()),
            Some("git" | "ssh-keygen" | "gitsign")
        ) {
            fs::write(path.with_extension("started"), b"started")
                .unwrap_or_else(|_| fail("cannot write verifier startup marker"));
            return;
        }
    }
    #[cfg(not(all(target_os = "linux", feature = "full")))]
    let _ = executable;
    match text(argument(&mut arguments)).as_str() {
        "emit" => write_stdout(argument(&mut arguments).as_encoded_bytes()),
        "copy-stdin" => copy_stdin(&mut arguments),
        "emit-tree" => emit_tree(&mut arguments),
        #[cfg(unix)]
        "emit-tree-link" => emit_tree_link(&mut arguments),
        "environment" => println!(
            "ONLY={}",
            env::var("ONLY").unwrap_or_else(|_| fail("missing ONLY environment"))
        ),
        "touch" => fs::write(argument(&mut arguments), b"launched")
            .unwrap_or_else(|_| fail("cannot write launch marker")),
        "write-exit" => write_and_exit(&mut arguments),
        "wait-read" => wait_read(&mut arguments),
        "exit" => exit_with_output(&mut arguments),
        "wait" => wait(&mut arguments),
        "spawn-child" => spawn_child(&mut arguments),
        "escape" => escape(&mut arguments),
        "escape-child" => escape_child(&mut arguments),
        #[cfg(unix)]
        "spawn-group-escape" => spawn_group_escape(&mut arguments),
        #[cfg(unix)]
        "group-escape-child" => group_escape_child(&mut arguments),
        "self-exe" => self_exe(),
        "argv0" => argv0(),
        "reexec" => reexec(),
        "sibling" => sibling(&mut arguments),
        #[cfg(all(target_os = "linux", feature = "full"))]
        "inherited-group-host" => inherited_group_host(&mut arguments),
        #[cfg(all(target_os = "linux", feature = "full"))]
        "inherited-group-tool" => inherited_group_tool(&mut arguments),
        _ => fail("unknown fixture mode"),
    }
}
