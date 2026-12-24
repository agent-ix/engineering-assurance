// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded publication of an already verified annotated tag.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use engineering_assurance::producer_execution::__private::GitRefTransaction;
use ix_trace_rs::implements;

use crate::{
    process_host::{self, CompletedProcess, ProcessError, ProcessLimits},
    signature_verify_host::{REMOVED_ENVIRONMENT, resolve_program},
};

use super::GuidedError;

const GIT_LIMITS: ProcessLimits = ProcessLimits {
    timeout: Duration::from_secs(10),
    max_output_bytes: 128 * 1024,
};

pub(super) struct Publication<'a> {
    repository: &'a Path,
    executable: PathBuf,
    search: OsString,
    hooks_setting: OsString,
    hooks: tempfile::TempDir,
}

impl<'a> Publication<'a> {
    pub(super) fn new(repository: &'a Path) -> Result<Self, GuidedError> {
        let hooks = tempfile::tempdir().map_err(|_| GuidedError::LocalIo)?;
        let mut hooks_setting = OsString::from("core.hooksPath=");
        hooks_setting.push(hooks.path());
        let (executable, search) = resolve_program("git").map_err(|_| GuidedError::Publication)?;
        Ok(Self {
            repository,
            executable,
            search,
            hooks_setting,
            hooks,
        })
    }

    fn args<'b>(&'b self, operation: &[&'b OsStr]) -> Vec<&'b OsStr> {
        let mut args = vec![
            OsStr::new("--no-replace-objects"),
            OsStr::new("-c"),
            &self.hooks_setting,
            OsStr::new("-c"),
            OsStr::new("core.filesRefLockTimeout=1000"),
            OsStr::new("-c"),
            OsStr::new("core.packedRefsTimeout=1000"),
        ];
        args.extend_from_slice(operation);
        args
    }

    fn environment(&self) -> [(&OsStr, &OsStr); 3] {
        [
            (OsStr::new("PATH"), &self.search),
            (OsStr::new("GIT_TERMINAL_PROMPT"), OsStr::new("0")),
            (OsStr::new("GIT_NO_LAZY_FETCH"), OsStr::new("1")),
        ]
    }

    fn run(
        &self,
        operation: &[&OsStr],
        input: Option<File>,
    ) -> Result<CompletedProcess, GuidedError> {
        let args = self.args(operation);
        let directory = Some(self.repository);
        let removed = REMOVED_ENVIRONMENT.map(OsStr::new);
        let outcome = match input {
            Some(input) => process_host::run_configured_stdin(
                self.executable.as_os_str(),
                &args,
                directory,
                &self.environment(),
                &removed,
                input,
                GIT_LIMITS,
            ),
            None => process_host::run_configured(
                self.executable.as_os_str(),
                &args,
                directory,
                &self.environment(),
                &removed,
                GIT_LIMITS,
            ),
        };
        process_host::watched("git", &[0, 1], outcome).map_err(|_| GuidedError::Publication)
    }

    fn capture(&self, operation: &[&str]) -> Result<Vec<u8>, GuidedError> {
        let args: Vec<_> = operation.iter().map(OsStr::new).collect();
        let result = self.run(&args, None)?;
        if !result.status.success() {
            if result.status.code() == Some(1) {
                process_host::report_failure("git", Ok(&result));
            }
            return Err(GuidedError::Publication);
        }
        Ok(result.stdout)
    }

    pub(super) fn is_symbolic(&self, reference: &str) -> Result<bool, GuidedError> {
        match self
            .run(
                &["symbolic-ref", "--quiet", "--no-recurse", reference].map(OsStr::new),
                None,
            )?
            .status
            .code()
        {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(GuidedError::Publication),
        }
    }

    #[implements("FR-042-AC-15")]
    pub(super) fn write(&self, reference: &str, bytes: &[u8]) -> Result<String, GuidedError> {
        let mut input = tempfile::tempfile().map_err(|_| GuidedError::LocalIo)?;
        input
            .write_all(bytes)
            .and_then(|()| input.rewind())
            .map_err(|_| GuidedError::LocalIo)?;
        let created = self.run(&[OsStr::new("mktag")], Some(input))?;
        let oid = std::str::from_utf8(&created.stdout)
            .ok()
            .and_then(|line| line.strip_suffix('\n'))
            .filter(|oid| {
                matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .filter(|_| created.status.success())
            .ok_or(GuidedError::Publication)?;
        if self.capture(&["cat-file", "tag", oid])? != bytes {
            return Err(GuidedError::Publication);
        }
        self.publish(reference, oid, |transaction| {
            transaction.expect(b"commit: ok\n").is_ok()
        })?;
        Ok(oid.to_owned())
    }

    #[implements("FR-120-AC-3")]
    fn publish(
        &self,
        reference: &str,
        oid: &str,
        acknowledged: impl FnOnce(&mut GitRefTransaction) -> bool,
    ) -> Result<(), GuidedError> {
        let mut transaction = GitRefTransaction::start(
            &self.executable,
            &self.args(&[]),
            self.repository,
            &self.environment(),
            &REMOVED_ENVIRONMENT,
            GIT_LIMITS.timeout,
        )
        .map_err(|error| {
            process_host::report_failure(
                "git update-ref",
                Err(&ProcessError::Unavailable {
                    detail: error.to_string(),
                }),
            );
            GuidedError::Publication
        })?;
        match self.run_transaction(&mut transaction, reference, oid, acknowledged) {
            Ok(confirmed) => {
                drop(transaction);
                if confirmed || self.names_direct(reference, oid) {
                    Ok(())
                } else {
                    Err(GuidedError::Publication)
                }
            }
            Err(error) => {
                if let Some(ended) = transaction.finish()
                    && !ended.status.success()
                {
                    process_host::report_failure("git update-ref", Ok(&ended));
                }
                Err(error)
            }
        }
    }

    /// Creates `reference` in the open transaction and says whether git
    /// acknowledged the commit.
    fn run_transaction(
        &self,
        transaction: &mut GitRefTransaction,
        reference: &str,
        oid: &str,
        acknowledged: impl FnOnce(&mut GitRefTransaction) -> bool,
    ) -> Result<bool, GuidedError> {
        let failed = |_| GuidedError::Publication;
        transaction.send("start\n").map_err(failed)?;
        transaction.expect(b"start: ok\n").map_err(failed)?;
        transaction
            .send(&format!(
                "option no-deref\ncreate {reference} {oid}\nprepare\n"
            ))
            .map_err(failed)?;
        transaction.expect(b"prepare: ok\n").map_err(failed)?;
        // Git's create checks the old object ID. A dangling symref can look
        // absent to that check. Inspect the direct ref while Git holds its lock.
        if self.is_symbolic(reference)? {
            transaction.send("abort\n").map_err(failed)?;
            transaction.expect(b"abort: ok\n").map_err(failed)?;
            return Err(GuidedError::Publication);
        }
        transaction.send("commit\n").map_err(failed)?;
        Ok(acknowledged(transaction))
    }

    fn names_direct(&self, reference: &str, oid: &str) -> bool {
        // The flag and object name come from the same ref enumeration entry.
        // A symref can report the expected object ID with a different flag.
        let direct = format!("{reference}\0{oid}\0");
        let packed = format!("{direct}packed");
        self.capture(&[
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(flag)",
            "--",
            reference,
        ])
        .is_ok_and(|output| {
            output
                .split(|byte| *byte == b'\n')
                .any(|line| line == direct.as_bytes() || line == packed.as_bytes())
        })
    }

    pub(super) fn initialize_fixture(&self) -> Result<(), GuidedError> {
        let mut template = OsString::from("--template=");
        template.push(self.hooks.path());
        let initialized = self.run(
            &[OsStr::new("init"), OsStr::new("--quiet"), &template],
            None,
        )?;
        if !initialized.status.success() {
            return Err(GuidedError::Publication);
        }
        self.capture(&["config", "--local", "user.name", "EA device-touch check"])?;
        self.capture(&["config", "--local", "user.email", "fixture@example.test"])?;
        self.capture(&[
            "commit",
            "--quiet",
            "--no-gpg-sign",
            "--allow-empty",
            "-m",
            "Device-touch fixture",
        ])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-042-AC-15")]
    fn lost_commit_acknowledgement_requires_the_exact_direct_ref() {
        let repo = tempfile::tempdir().expect("fixture repo");
        let git = Publication::new(repo.path()).expect("isolated publication");
        git.initialize_fixture().expect("initial commit");
        let head = git.capture(&["rev-parse", "HEAD"]).expect("object ID");
        let oid = std::str::from_utf8(&head).expect("Git text").trim_end();
        let acknowledge = |transaction: &mut GitRefTransaction| {
            transaction.expect(b"commit: ok\n").expect("Git committed");
            false
        };
        git.publish("refs/tags/direct", oid, acknowledge)
            .expect("the direct ref proves the commit");
        let result = git.publish("refs/tags/symbolic", oid, |transaction| {
            acknowledge(transaction);
            git.capture(&["symbolic-ref", "refs/tags/symbolic", "refs/tags/direct"])
                .expect("another writer replaces the ref");
            false
        });
        assert!(matches!(result, Err(GuidedError::Publication)));
        assert!(git.is_symbolic("refs/tags/symbolic").expect("symbolic ref"));
    }
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, take_reports};

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_refused_ref_transaction_shows_gits_reason() {
        let repo = tempfile::tempdir().expect("fixture repo");
        let git = Publication::new(repo.path()).expect("isolated publication");
        git.initialize_fixture().expect("initial commit");
        let head = git.capture(&["rev-parse", "HEAD"]).expect("object ID");
        let oid = std::str::from_utf8(&head).expect("Git text").trim_end();
        git.capture(&["update-ref", "refs/tags/taken", oid])
            .expect("existing ref");
        take_reports();
        assert!(git.publish("refs/tags/taken", oid, |_| false).is_err());
        let reports = take_reports();
        assert!(
            reports.contains("git update-ref") && reports.contains("refs/tags/taken"),
            "{reports}"
        );
    }

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_git_run_of_the_approval_publication_shows_gits_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        broken_repository(directory.path());
        let publication = Publication::new(directory.path()).expect("publication");
        assert!(publication.capture(&["rev-parse", "HEAD"]).is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
    }
}
