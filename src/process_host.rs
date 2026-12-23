// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Compatibility facade for binary-only host adapters.
//!
//! Process creation, supervision, containment, timeout handling, and bounded
//! stream capture are owned by the library's producer-execution kernel.

use std::{ffi::OsStr, io::Write as _, path::Path};

use engineering_assurance::{
    content_rights::split_protected_tokens,
    producer_execution::{ProcessEvidence, TerminalStatus},
};
use ix_trace_rs::implements;
use unicode_casefold::UnicodeCaseFold as _;

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_FOREGROUND_RESTORE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) use engineering_assurance::producer_execution::__private::{
    CompletedProcess, ProcessError, ProcessLimits,
};

pub(crate) fn run(
    executable: &OsStr,
    arguments: &[&OsStr],
    limits: ProcessLimits,
) -> Result<CompletedProcess, ProcessError> {
    engineering_assurance::producer_execution::__private::run(executable, arguments, limits)
}

pub(crate) fn run_configured(
    executable: &OsStr,
    arguments: &[&OsStr],
    current_directory: Option<&Path>,
    environment: &[(&OsStr, &OsStr)],
    removed_environment: &[&OsStr],
    limits: ProcessLimits,
) -> Result<CompletedProcess, ProcessError> {
    engineering_assurance::producer_execution::__private::run_configured(
        executable,
        arguments,
        current_directory,
        environment,
        removed_environment,
        limits,
    )
}

/// How much of each end of a failed program's text is shown.
const REASON_END_CHARS: usize = 1_000;

/// Variables whose values are never shown.
const SECRET_VARIABLES: [&str; 4] = [
    "ASSURANCE_PROTECTED_TOKENS",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "STORE_TOKEN",
];

thread_local! {
    /// While a write is being tried again: the line of its last failed run.
    static HELD: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    static REPORTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The lines this test thread has reported since the last call.
#[cfg(test)]
pub(crate) fn take_reports() -> String {
    REPORTS.with(|reports| reports.take().join("\n"))
}

/// A stand-in program that fails and says `stand-in-program-reason`.
#[cfg(test)]
pub(crate) fn failing_program(directory: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let program = directory.join("stand-in");
    std::fs::write(
        &program,
        "#!/bin/sh\necho stand-in-program-reason >&2\nexit 3\n",
    )
    .expect("stand-in program");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
        .expect("executable stand-in");
    program
}

/// Makes `directory` a repository that every git run refuses with a reason that
/// names `stand-in-git-dir`.
#[cfg(test)]
pub(crate) fn broken_repository(directory: &Path) {
    std::fs::write(
        directory.join(".git"),
        "gitdir: /nonexistent/stand-in-git-dir\n",
    )
    .expect("broken .git file");
}

/// Why a program failed, as one bounded line: why it could not be run, or how
/// it ended and what it wrote on standard error, else on standard output. No
/// argument or environment variable of the run is part of it.
#[implements("FR-094-AC-15", "FR-120-AC-1", "FR-120-AC-2")]
pub(crate) fn failure_reason(outcome: Result<&CompletedProcess, &ProcessError>) -> String {
    reason_without(outcome, &secrets())
}

fn secrets() -> Vec<String> {
    SECRET_VARIABLES
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|value| split_protected_tokens(&value.to_string_lossy()))
        .collect()
}

fn reason_without(outcome: Result<&CompletedProcess, &ProcessError>, secrets: &[String]) -> String {
    match outcome {
        Err(error) => format!(
            "could not be run to its end: {}",
            one_line(&error.to_string(), secrets)
        ),
        Ok(completed) => ended(
            &completed.status.to_string(),
            &completed.stderr,
            &completed.stdout,
            secrets,
        ),
    }
}

fn ended(status: &str, stderr: &[u8], stdout: &[u8], secrets: &[String]) -> String {
    let said = [stderr, stdout]
        .into_iter()
        .map(|stream| one_line(&String::from_utf8_lossy(stream), secrets))
        .find(|text| !text.is_empty());
    match said {
        Some(said) => format!("ended with {status} and said: {said}"),
        None => format!("ended with {status} and wrote nothing"),
    }
}

/// [`failure_reason`] for a run of the producer executor, which keeps its own
/// record of the process.
#[implements("FR-120-AC-1", "FR-120-AC-2", "FR-120-AC-4")]
pub(crate) fn evidence_reason(process: Option<&ProcessEvidence>) -> String {
    let Some(process) = process else {
        return "was not observed to run".to_owned();
    };
    let status = match process.terminal_status {
        Some(TerminalStatus::ExitCode(code)) => format!("exit status: {code}"),
        Some(TerminalStatus::Signal(signal)) => format!("signal: {signal}"),
        None => "no observed status".to_owned(),
    };
    ended(
        &status,
        &process.stderr.bytes,
        &process.stdout.bytes,
        &secrets(),
    )
}

/// The text with secrets masked, as one line that keeps its first and last
/// characters when it is long.
fn one_line(text: &str, secrets: &[String]) -> String {
    let text = without_url_user_information(&without_secrets(text, secrets));
    let line: Vec<char> = text
        .trim()
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    if line.len() <= 2 * REASON_END_CHARS {
        return line.into_iter().collect();
    }
    let mut shortened: String = line.iter().take(REASON_END_CHARS).collect();
    shortened.push_str(" [...] ");
    shortened.extend(line.iter().skip(line.len() - REASON_END_CHARS));
    shortened
}

/// Replaces every part of `text` that any secret covers, matched by Unicode
/// case folding as the content-rights scan matches (FR-017). Occurrences that
/// overlap or touch become one mask, so no tail of a longer secret is left.
fn without_secrets(text: &str, secrets: &[String]) -> String {
    let mut folded = String::new();
    // For each byte of `folded`, the bytes of the character of `text` it is from.
    let mut sources = Vec::new();
    for (start, character) in text.char_indices() {
        folded.extend(character.case_fold());
        sources.resize(folded.len(), (start, start + character.len_utf8()));
    }
    let mut hidden = vec![false; text.len()];
    for secret in secrets {
        let secret: String = secret.trim().case_fold().collect();
        let Some(first) = secret.chars().next() else {
            continue;
        };
        let mut from = 0;
        while let Some(found) = folded[from..].find(&secret) {
            let at = from + found;
            let (start, _) = sources[at];
            let (_, end) = sources[at + secret.len() - 1];
            hidden[start..end].fill(true);
            from = at + first.len_utf8();
        }
    }
    let mut masked = String::new();
    let mut in_mask = false;
    for (start, character) in text.char_indices() {
        if !hidden[start] {
            masked.push(character);
        } else if !in_mask {
            masked.push_str("[masked]");
        }
        in_mask = hidden[start];
    }
    masked
}

/// Replaces the `user:password` part of every URL in `text`.
fn without_url_user_information(text: &str) -> String {
    let mut parts = text.split("://");
    let mut masked = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        masked.push_str("://");
        let authority_end = part
            .find(|character: char| {
                character.is_whitespace() || matches!(character, '/' | '?' | '#' | '\'' | '"')
            })
            .unwrap_or(part.len());
        match part[..authority_end].rfind('@') {
            Some(at) => {
                masked.push_str("[masked]");
                masked.push_str(&part[at..]);
            }
            None => masked.push_str(part),
        }
    }
    masked
}

/// Whether the run failed because there is no such program. For a program that a
/// command can succeed without, that is an answer rather than a failure.
#[implements("FR-120-AC-7")]
pub(crate) fn not_installed(error: &ProcessError) -> bool {
    // ENOENT, and `ERROR_FILE_NOT_FOUND` on Windows.
    let not_found = std::io::Error::from_raw_os_error(2).to_string();
    matches!(error, ProcessError::Unavailable { detail } if *detail == not_found)
}

/// Writes why `program` failed to standard error.
#[implements("FR-120-AC-1")]
pub(crate) fn report_failure(program: &str, outcome: Result<&CompletedProcess, &ProcessError>) {
    let line = format!("{program} {}", failure_reason(outcome));
    let line = HELD.with_borrow_mut(|held| match held {
        Some(last) => {
            last.clear();
            last.push(line);
            None
        }
        None => Some(line),
    });
    if let Some(line) = line {
        write_report(&line);
    }
}

/// Runs the tries of one write and explains only its final failure.
#[implements("FR-120-AC-6")]
pub(crate) fn report_last_try_only<T, E>(run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    HELD.set(Some(Vec::new()));
    let result = run();
    let last = HELD.take().and_then(|mut held| held.pop());
    if let (true, Some(line)) = (result.is_err(), last) {
        write_report(&line);
    }
    result
}

fn write_report(line: &str) {
    // A closed standard error loses the explanation, not the refusal.
    let _ = writeln!(std::io::stderr(), "engineering-assurance: {line}");
    #[cfg(test)]
    REPORTS.with(|reports| reports.borrow_mut().push(line.to_owned()));
}

/// Explains a failed git run of the private record store, which the library
/// starts itself.
#[implements("FR-120-AC-1", "FR-120-AC-3")]
pub(crate) fn report_store_git(outcome: Result<&std::process::Output, &str>) {
    match outcome {
        Ok(output) => report_failure(
            "git",
            Ok(&CompletedProcess {
                status: output.status,
                stdout: output.stdout.clone(),
                stderr: output.stderr.clone(),
            }),
        ),
        Err(detail) => report_failure(
            "git",
            Err(&ProcessError::Observation {
                detail: detail.to_owned(),
            }),
        ),
    }
}

/// Passes `outcome` on, after reporting it when the program could not be run or
/// ended with a status that is not in `expected`.
#[implements("FR-120-AC-1")]
pub(crate) fn watched(
    program: &str,
    expected: &[i32],
    outcome: Result<CompletedProcess, ProcessError>,
) -> Result<CompletedProcess, ProcessError> {
    let as_expected = outcome.as_ref().is_ok_and(|completed| {
        completed
            .status
            .code()
            .is_some_and(|code| expected.contains(&code))
    });
    if !as_expected {
        report_failure(program, outcome.as_ref());
    }
    outcome
}

/// Whether the process has a controlling terminal to hand to a child.
pub(crate) fn has_controlling_terminal() -> bool {
    std::fs::File::open("/dev/tty").is_ok()
}

/// Runs with the child's group in the terminal's foreground and its standard
/// error passed through (FR-085).
pub(crate) fn run_configured_foreground(
    executable: &OsStr,
    arguments: &[&OsStr],
    current_directory: Option<&Path>,
    environment: &[(&OsStr, &OsStr)],
    removed_environment: &[&OsStr],
    limits: ProcessLimits,
) -> Result<CompletedProcess, ProcessError> {
    let result = engineering_assurance::producer_execution::__private::run_configured_foreground(
        executable,
        arguments,
        current_directory,
        environment,
        removed_environment,
        limits,
    );
    #[cfg(test)]
    if FAIL_NEXT_FOREGROUND_RESTORE.with(|failure| failure.replace(false))
        && result.as_ref().is_ok_and(|output| output.status.success())
    {
        return Err(ProcessError::Observation {
            detail: "injected foreground restoration failure after successful child run".to_owned(),
        });
    }
    result
}

#[cfg(test)]
pub(crate) fn fail_next_foreground_restore() {
    FAIL_NEXT_FOREGROUND_RESTORE.with(|failure| failure.set(true));
}

pub(crate) fn run_configured_stdin(
    executable: &OsStr,
    arguments: &[&OsStr],
    current_directory: Option<&Path>,
    environment: &[(&OsStr, &OsStr)],
    removed_environment: &[&OsStr],
    stdin: std::fs::File,
    limits: ProcessLimits,
) -> Result<CompletedProcess, ProcessError> {
    engineering_assurance::producer_execution::__private::run_configured_stdin(
        executable,
        arguments,
        current_directory,
        environment,
        removed_environment,
        stdin,
        limits,
    )
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        ffi::OsString,
        fs, thread,
        time::{Duration, Instant},
    };

    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-017-AC-3", "FR-017-CON-3")]
    fn timeout_terminates_descendants_before_joining_output() {
        let directory = tempfile::tempdir().expect("temporary directory must be available");
        let pid_path = directory.path().join("descendant.pid");
        let completion_path = directory.path().join("descendant.completed");
        let pid_argument = pid_path.as_os_str().to_owned();
        let completion_argument = completion_path.as_os_str().to_owned();
        let arguments = [
            OsStr::new("-c"),
            OsStr::new("(sleep 2; touch \"$2\") & echo $! > \"$1\"; wait"),
            OsStr::new("process-host-test"),
            pid_argument.as_os_str(),
            completion_argument.as_os_str(),
        ];
        let result = run_configured(
            OsStr::new("sh"),
            &arguments,
            None,
            &[],
            &[],
            ProcessLimits {
                timeout: Duration::from_secs(1),
                max_output_bytes: 1024,
            },
        );
        assert!(matches!(result, Err(ProcessError::TimedOut { .. })));

        let raw = fs::read_to_string(pid_path).expect("fixture must publish its descendant pid");
        let pid = raw
            .trim()
            .parse::<i32>()
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .expect("fixture descendant pid must be valid");
        let deadline = Instant::now() + Duration::from_secs(2);
        while rustix::process::test_kill_process(pid).is_ok() {
            assert!(
                Instant::now() < deadline,
                "descendant remained alive after process-host timeout"
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !completion_path.exists(),
            "terminated descendant must not complete after the adapter returns"
        );
    }

    #[test]
    #[trace("FR-017-AC-3", "FR-017-CON-3")]
    fn configured_environment_can_remove_protected_input() {
        let variable = OsString::from("ASSURANCE_PROTECTED_TOKENS");
        let protected = OsString::from("private-marker");
        let arguments = [
            OsStr::new("-c"),
            OsStr::new("test -z \"${ASSURANCE_PROTECTED_TOKENS+x}\""),
        ];
        let result = run_configured(
            OsStr::new("sh"),
            &arguments,
            None,
            &[(variable.as_os_str(), protected.as_os_str())],
            &[variable.as_os_str()],
            ProcessLimits {
                timeout: Duration::from_secs(1),
                max_output_bytes: 1024,
            },
        )
        .expect("environment probe must terminate");
        assert!(result.status.success());
    }

    fn shell(script: &str) -> Result<CompletedProcess, ProcessError> {
        run(
            OsStr::new("sh"),
            &[OsStr::new("-c"), OsStr::new(script)],
            ProcessLimits {
                timeout: Duration::from_secs(10),
                max_output_bytes: 8 * 1024,
            },
        )
    }

    #[test]
    #[trace("FR-120-AC-1")]
    fn a_failed_program_is_explained_on_one_bounded_line() {
        take_reports();
        let _ = watched("git", &[0], shell("printf 'first\\nsecond\\n' >&2; exit 3"));
        assert_eq!(
            take_reports(),
            "git ended with exit status: 3 and said: first second"
        );
        let _ = watched("git", &[0], shell("echo only-stdout; exit 1"));
        assert!(take_reports().ends_with("and said: only-stdout"));
        let _ = watched("git", &[0], shell("kill -9 $$"));
        assert!(take_reports().contains("signal: 9"));
        let _ = watched("git", &[0, 1], shell("exit 1"));
        let _ = watched("git", &[0], shell("exit 0"));
        assert_eq!(take_reports(), "");
        let _ = watched(
            "tool",
            &[0],
            run(
                OsStr::new("/nonexistent-ea-program"),
                &[],
                ProcessLimits {
                    timeout: Duration::from_secs(1),
                    max_output_bytes: 16,
                },
            ),
        );
        assert!(take_reports().starts_with("tool could not be run to its end: "));
        let long = reason_without(
            shell("printf 'a%.0s' $(seq 3000) >&2; exit 2").as_ref(),
            &[],
        );
        assert!(long.contains(" [...] "), "{long}");
        assert!(long.len() < 2_200, "{}", long.len());
    }

    #[test]
    #[trace("FR-120-AC-2")]
    fn secrets_and_url_user_information_are_masked_before_the_cut() {
        let secrets = vec!["sekrit-value".to_owned()];
        let text = one_line(
            "fatal: sekrit-value at https://user:pw@example.test/repo.git and ssh://example.test/x@y",
            &secrets,
        );
        assert_eq!(
            text,
            concat!(
                "fatal: [masked] at https:",
                "//[masked]@example.test/repo.git and ssh://example.test/x@y"
            )
        );
        let divided = format!(
            "{}sekrit-value{}",
            "a".repeat(REASON_END_CHARS - 6),
            "b".repeat(3 * REASON_END_CHARS)
        );
        assert!(!one_line(&divided, &secrets).contains("sekrit"));
    }

    #[test]
    #[trace("FR-120-AC-2")]
    fn a_secret_is_masked_in_another_case_and_where_secrets_overlap() {
        let secrets =
            split_protected_tokens("acme\u{2028}acme-falcon-9\rStraße\u{b}falcon-kite\nkite-nine");
        assert_eq!(
            one_line(
                "no /nonexistent/Acme-Falcon-9, STRASSE, falcon-KITE-nine.",
                &secrets
            ),
            "no /nonexistent/[masked], [masked], [masked]."
        );
    }
}
