// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Native backends for the fixed-output export contract.

use std::{fs::File, io, sync::Arc, time::Instant};

use ix_trace_rs::implements;

use super::{
    ArgumentBinding, CancellationBinding, ContainmentBinding, ExecutionFailure, ExecutionRefusal,
    ExecutionTiming, OutputArtifact, PRODUCER_EXECUTION_RESULT_PROTOCOL, ProcessConclusion,
    ProcessOutcome, ProducerDescriptor, ProducerExecutionRequest, ProducerExecutionResult,
    ProducerExecutionState, ProducerExecutor, ProducerResponseAdapter, StdinBinding,
    TerminalStatus, acquisition_failure_result, elapsed_nanos, exit_code_accepted, finish_outcome,
    prelaunch_result,
};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

#[cfg(windows)]
#[implements("FR-019-AC-16")]
pub(super) fn reopen_snapshot(file: &File, _byte_length: u64) -> io::Result<File> {
    windows::reopen_snapshot(file)
}

#[cfg(target_os = "macos")]
#[implements("FR-019-AC-16")]
pub(super) fn reopen_snapshot(file: &File, byte_length: u64) -> io::Result<File> {
    use std::os::unix::fs::FileExt as _;

    struct PositionalReader<'a> {
        file: &'a File,
        offset: u64,
    }

    impl io::Read for PositionalReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = self.file.read_at(buffer, self.offset)?;
            self.offset += count as u64;
            Ok(count)
        }
    }

    let (reader, bytes) = snapshot(PositionalReader { file, offset: 0 }, byte_length)?;
    if bytes != byte_length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(reader)
}

pub(super) struct PrelaunchFailure {
    cause: PrelaunchCause,
    diagnostic: &'static str,
}

enum PrelaunchCause {
    Unavailable,
    Refused(ExecutionRefusal),
    Containment,
    #[cfg(windows)]
    TimedOut,
}

impl PrelaunchFailure {
    pub(super) const fn unavailable(diagnostic: &'static str) -> Self {
        Self {
            cause: PrelaunchCause::Unavailable,
            diagnostic,
        }
    }

    const fn refused(reason: ExecutionRefusal, diagnostic: &'static str) -> Self {
        Self {
            cause: PrelaunchCause::Refused(reason),
            diagnostic,
        }
    }

    pub(super) const fn containment(diagnostic: &'static str) -> Self {
        Self {
            cause: PrelaunchCause::Containment,
            diagnostic,
        }
    }

    #[cfg(windows)]
    pub(super) const fn timed_out(diagnostic: &'static str) -> Self {
        Self {
            cause: PrelaunchCause::TimedOut,
            diagnostic,
        }
    }

    fn into_result<T>(
        self,
        started: Instant,
        producer: ProducerDescriptor,
        diagnostic: &mut Option<&'static str>,
    ) -> ProducerExecutionResult<T> {
        *diagnostic = Some(self.diagnostic);
        let state = match self.cause {
            PrelaunchCause::Unavailable => ProducerExecutionState::Unavailable,
            PrelaunchCause::Refused(reason) => ProducerExecutionState::Refused { reason },
            PrelaunchCause::Containment => ProducerExecutionState::ContainmentFailure,
            #[cfg(windows)]
            PrelaunchCause::TimedOut => ProducerExecutionState::TimedOut,
        };
        prelaunch_result(started, producer, state)
    }
}

fn admit(request: &ProducerExecutionRequest) -> Result<(), PrelaunchFailure> {
    let unsupported = PrelaunchFailure::containment;
    let ContainmentBinding::ProcessGroupV1 { contract } = &request.containment;
    if contract.kind != "quire.export-containment" || contract.version != "1" {
        return Err(unsupported(
            "no native backend for the requested containment contract",
        ));
    }
    if !request.inputs.is_empty() || !matches!(request.stdin, StdinBinding::Null) {
        return Err(unsupported(
            "native producer execution cannot retain descriptor-bound input or stdin snapshots",
        ));
    }
    if !matches!(request.cancellation, CancellationBinding::Disabled) {
        return Err(unsupported(
            "native producer execution does not support caller-event cancellation",
        ));
    }
    if !request.output_trees.is_empty() {
        return Err(unsupported(
            "native producer execution cannot guarantee anchored output-tree custody",
        ));
    }
    if request.outputs.len() != 1 {
        return Err(unsupported(
            "native export confinement requires one fixed output",
        ));
    }
    if request
        .arguments
        .iter()
        .any(|argument| !matches!(argument, ArgumentBinding::Literal { .. }))
    {
        return Err(unsupported(
            "native producer execution requires literal export arguments",
        ));
    }
    Ok(())
}

#[implements("FR-019-AC-16", "FR-029-AC-6")]
pub(super) fn execute<A: ProducerResponseAdapter>(
    executor: &ProducerExecutor,
    request: &ProducerExecutionRequest,
    adapter: &A,
    call_started: Instant,
    producer: ProducerDescriptor,
    diagnostic: &mut Option<&'static str>,
) -> ProducerExecutionResult<A::Observation> {
    let paths = match admit(request).and_then(|()| {
        #[cfg(target_os = "macos")]
        let paths = platform::prepare(request, executor.macos_launcher.as_deref());
        #[cfg(windows)]
        let paths = platform::prepare(request);
        paths
    }) {
        Ok(paths) => paths,
        Err(failure) => return failure.into_result(call_started, producer, diagnostic),
    };
    let _slot = match executor.try_acquire() {
        Ok(slot) => slot,
        Err(failure) => return acquisition_failure_result(call_started, producer, failure),
    };
    let preflight_nanos = elapsed_nanos(call_started);
    let launched = Instant::now();
    let captured = match platform::capture(request, &paths, diagnostic) {
        Ok(captured) => captured,
        Err(failure) => return failure.into_result(call_started, producer, diagnostic),
    };
    let mut conclusion = captured.conclusion;
    if matches!(conclusion, ProcessConclusion::ContainmentFailure) {
        diagnostic
            .get_or_insert("native producer confinement or bounded cleanup could not be confirmed");
    }
    let mut artifacts = Vec::new();
    if matches!(conclusion, ProcessConclusion::Terminal(TerminalStatus::ExitCode(code))
        if exit_code_accepted(&request.response.exit_codes, code))
    {
        match observe_outputs(request, &paths) {
            Ok(outputs) => artifacts = outputs,
            Err(_) => conclusion = ProcessConclusion::Failed(ExecutionFailure::OutputArtifact),
        }
    }
    let execution_nanos = elapsed_nanos(launched);
    let outcome = ProcessOutcome {
        conclusion,
        evidence: captured.evidence,
        artifacts,
    };
    let (state, process, artifacts, cancellation_event) = finish_outcome(request, adapter, outcome);
    ProducerExecutionResult {
        protocol: PRODUCER_EXECUTION_RESULT_PROTOCOL,
        producer,
        cancellation_event,
        timing: ExecutionTiming {
            preflight_nanos,
            execution_nanos: Some(execution_nanos),
            total_nanos: elapsed_nanos(call_started),
        },
        observed_host: None,
        process,
        artifacts,
        state,
    }
}

fn observe_outputs(
    request: &ProducerExecutionRequest,
    paths: &platform::Paths,
) -> io::Result<Vec<OutputArtifact>> {
    let [output] = request.outputs.as_slice() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let file = match platform::open_output(paths, 0) {
        Err(error) if !output.required && error.kind() == io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        result => result?,
    };
    let metadata = file.metadata()?;
    let maximum = request.budget.max_output_bytes;
    if !metadata.is_file() || metadata.len() > maximum {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // Windows provides a read-only handle that denies sharing with writers or
    // deletions. Holding it also pins the exact bytes for subsequent readers.
    #[cfg(windows)]
    let (snapshot, byte_length) = (file, metadata.len());
    #[cfg(target_os = "macos")]
    let (snapshot, byte_length) = snapshot(file, maximum)?;
    Ok(vec![OutputArtifact {
        role: output.role.clone(),
        path: output.path.clone(),
        byte_length,
        snapshot: Arc::new(snapshot),
    }])
}

/// Unlinks the empty checked scratch inode before copying producer bytes.
#[cfg(target_os = "macos")]
fn snapshot(source: impl io::Read, maximum: u64) -> io::Result<(File, u64)> {
    use std::{io::Read as _, os::unix::fs::MetadataExt as _};

    use rustix::fs::{Mode, OFlags, open};

    let scratch = tempfile::NamedTempFile::new()?;
    let snapshot = File::from(open(
        scratch.path(),
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )?);
    let original = scratch.as_file().metadata()?;
    let observed = snapshot.metadata()?;
    if !observed.is_file() || original.dev() != observed.dev() || original.ino() != observed.ino() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let (mut writer, path) = scratch.into_parts();
    path.close()?;
    let bytes = io::copy(&mut source.take(maximum.saturating_add(1)), &mut writer)?;
    if bytes > maximum {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((snapshot, bytes))
}
