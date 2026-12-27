// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded execution of caller-declared native producers.
//!
//! This is the sole process-capable public library module. It owns retained
//! executable and input identity, capability-rooted artifact access,
//! environment isolation, bounded capture, cooperative cancellation, and the
//! explicitly cooperative process-group confinement profile. Callers retain
//! their response types and domain semantics through [`ProducerResponseAdapter`].

#[cfg(feature = "private-git-store")]
pub mod private_git_store;

#[cfg(feature = "full")]
mod contained;

#[cfg(feature = "guided-approval")]
mod git_ref_transaction;

#[cfg(all(target_os = "linux", feature = "full"))]
mod inherited_group;

#[cfg(all(windows, feature = "full"))]
mod windows_host;

#[cfg(all(any(target_os = "macos", windows), feature = "full"))]
mod native;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[cfg(unix)]
use std::{
    io::Read,
    process::{Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use std::{
    io::Write,
    os::{
        fd::AsRawFd,
        unix::process::{CommandExt, ExitStatusExt},
    },
};

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Closed producer-execution request protocol.
pub const PRODUCER_EXECUTION_REQUEST_PROTOCOL: &str =
    "engineering-assurance.producer-execution-request/v1";
/// Closed producer-execution result protocol.
pub const PRODUCER_EXECUTION_RESULT_PROTOCOL: &str =
    "engineering-assurance.producer-execution-result/v1";
/// Response protocol kind of the built-in adapter that reports a normal exit.
pub const PROCESS_EVIDENCE_PROTOCOL_KIND: &str = "engineering-assurance.process-evidence";
/// Implementation kind of the built-in adapter that reports a normal exit.
pub const PROCESS_EVIDENCE_ADAPTER_KIND: &str =
    "engineering-assurance.cli-process-evidence-adapter";
/// Version of both built-in process-evidence contracts.
pub const PROCESS_EVIDENCE_VERSION: &str = "1";
/// Maximum accepted wall-clock budget in milliseconds (24 hours).
pub const MAX_TIMEOUT_MILLIS: u64 = 86_400_000;
/// Maximum accepted capture budget for either process stream.
pub const MAX_STREAM_BYTES: usize = 8_388_608;
/// Maximum aggregate selected-input byte budget.
pub const MAX_INPUT_BYTES: u64 = 1_073_741_824;
/// Maximum aggregate selected-output byte budget.
pub const MAX_OUTPUT_BYTES: u64 = 1_073_741_824;
/// Maximum argument population.
pub const MAX_ARGUMENTS: usize = 4_096;
/// Maximum selected input or output population.
pub const MAX_ARTIFACTS: usize = 4_096;
/// Maximum observable descendant population per invocation.
pub const MAX_DESCENDANTS: usize = 4_096;
/// Maximum explicit environment population.
pub const MAX_ENVIRONMENT: usize = 512;
/// Maximum executor-wide concurrent process population.
pub const MAX_CONCURRENCY: usize = 64;
const MAX_TEXT_BYTES: usize = 32_768;

/// Exact versioned identity of a caller contract or implementation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractBinding {
    /// Stable contract kind.
    pub kind: String,
    /// Exact contract version.
    pub version: String,
}

/// Exact identity and provenance for the selected producer executable.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProducerDescriptor {
    /// Stable producer name governed by the caller.
    pub name: String,
    /// Exact producer version governed by the caller.
    pub version: String,
    /// Absolute executable path; ambient `PATH` lookup is forbidden.
    pub executable: String,
}

/// The closed invocation procedure.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionProcedure {
    /// Execute the executable path named in the request directly without a shell.
    Direct,
}

/// One ordered producer argument.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArgumentBinding {
    /// One exact literal argument.
    Literal {
        /// Argument value.
        value: String,
    },
    /// A retained selected input exposed through its descriptor path.
    InputArtifact {
        /// Unique input role declared by the request.
        role: String,
    },
    /// A declared output path relative to the capability root.
    OutputArtifact {
        /// Unique output role declared by the request.
        role: String,
    },
}

/// One selected regular-file input.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputBinding {
    /// Caller-owned unique role of the input.
    pub role: String,
    /// Normal relative path beneath the capability root.
    pub path: String,
    /// Declared executable mode; not enforced.
    #[serde(default, skip_serializing_if = "is_false")]
    pub executable: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde skip predicate requires a reference.
fn is_false(value: &bool) -> bool {
    !*value
}

/// Closed stdin source.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StdinBinding {
    /// Deliver an immediate end-of-file.
    Null,
    /// Deliver bytes from an exact retained selected input.
    InputArtifact {
        /// Unique input role declared by the request.
        role: String,
    },
}

/// One selected regular-file output bound before launch.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputBinding {
    /// Caller-owned unique role of the output.
    pub role: String,
    /// Normal relative path beneath the capability root.
    pub path: String,
    /// Whether absence after execution is an executor failure.
    pub required: bool,
}

/// One bounded directory of dynamic regular-file outputs.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputTreeBinding {
    /// Caller-owned unique role; observed file roles append `/relative/path`.
    pub role: String,
    /// Normal relative directory path beneath the capability root.
    pub path: String,
    /// Whether absence after execution is an executor failure.
    pub required: bool,
}

/// Exit-code behavior declared by a response protocol.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "codes", rename_all = "snake_case")]
pub enum ExitCodeBinding {
    /// Give every normal exit code to the typed response adapter.
    Any,
    /// Give only this normalized set of normal exits to the adapter.
    Exact(BTreeSet<i32>),
}

/// Identity of the caller-owned response contract and decoder.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseBinding {
    /// Exact response-protocol contract.
    pub protocol: ContractBinding,
    /// Exact response-adapter implementation.
    pub adapter: ContractBinding,
    /// Normal exit codes admitted to the response adapter.
    pub exit_codes: ExitCodeBinding,
}

/// Explicitly cooperative process-group confinement.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "profile", rename_all = "kebab-case")]
pub enum ContainmentBinding {
    /// POSIX process group plus an exact producer contract prohibiting escape.
    ProcessGroupV1 {
        /// Contract that prohibits `setsid`, daemonization and untracked children.
        contract: ContractBinding,
    },
}

/// Identity of the authority and event allowed to cancel an invocation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CancellationBinding {
    /// The request cannot be cancelled by a caller event.
    Disabled,
    /// One exact caller-owned cancellation event.
    Event {
        /// Stable authority identity.
        authority: String,
        /// Unique event identity in that authority's domain.
        event_id: String,
    },
}

/// Caller-selected execution ceilings beneath the library hard limits.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionBudget {
    /// Maximum wall-clock duration in milliseconds.
    pub timeout_millis: u64,
    /// Maximum captured stdout bytes.
    pub max_stdout_bytes: usize,
    /// Maximum captured stderr bytes.
    pub max_stderr_bytes: usize,
    /// Maximum aggregate bytes across selected inputs.
    pub max_input_bytes: u64,
    /// Maximum declared output-artifact population.
    pub max_output_artifacts: usize,
    /// Maximum aggregate bytes across observed output artifacts.
    pub max_output_bytes: u64,
    /// Maximum observable descendant population for this invocation.
    pub max_descendants: usize,
    /// Exact executor-wide concurrency ceiling expected by this request.
    pub max_concurrency: usize,
}

/// One exact producer invocation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProducerExecutionRequest {
    /// Exact [`PRODUCER_EXECUTION_REQUEST_PROTOCOL`] discriminator.
    pub protocol: String,
    /// Selected producer executable and provenance.
    pub producer: ProducerDescriptor,
    /// Exact caller domain request or context contract.
    pub caller: ContractBinding,
    /// Direct execution procedure.
    pub procedure: ExecutionProcedure,
    /// Absolute process capability root opened without following links.
    pub capability_root: String,
    /// Ordered argument bindings excluding argv zero.
    pub arguments: Vec<ArgumentBinding>,
    /// Complete explicit child environment; the ambient environment is cleared.
    pub environment: BTreeMap<String, String>,
    /// Ordered input-artifact bindings.
    pub inputs: Vec<InputBinding>,
    /// Closed stdin binding.
    pub stdin: StdinBinding,
    /// Ordered output-artifact bindings.
    pub outputs: Vec<OutputBinding>,
    /// Dynamic output trees, whose files are individually snapshotted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_trees: Vec<OutputTreeBinding>,
    /// Explicit cooperative confinement contract.
    pub containment: ContainmentBinding,
    /// Exact cancellation authority and event.
    pub cancellation: CancellationBinding,
    /// Caller-selected resource ceilings.
    pub budget: ExecutionBudget,
    /// Expected caller-owned response protocol and adapter.
    pub response: ResponseBinding,
}

impl ProducerExecutionRequest {
    /// Parses a retained request without accepting fields or encodings that
    /// the typed request would discard before replay.
    ///
    /// # Errors
    ///
    /// Returns [`RetainedRequestError`] if the wire shape is invalid, differs
    /// from the typed serialization, or fails the request's structural checks.
    pub fn from_retained_value(value: &serde_json::Value) -> Result<Self, RetainedRequestError> {
        let request: Self =
            serde_json::from_value(value.clone()).map_err(|_| RetainedRequestError::Wire)?;
        if serde_json::to_value(&request).map_err(|_| RetainedRequestError::Wire)? != *value {
            return Err(RetainedRequestError::Shape);
        }
        request.validate()?;
        Ok(request)
    }

    /// Validates the closed request structure.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidExecutionRequest`] when any closed request field is
    /// structurally invalid.
    pub fn validate(&self) -> Result<(), InvalidExecutionRequest> {
        validate_structure(self)
    }
}

/// Refusal to interpret retained producer-request bytes as an exact request.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum RetainedRequestError {
    /// The retained JSON is not a typed request.
    #[error("invalid retained producer-request wire shape")]
    Wire,
    /// Deserialization would discard or normalize part of the retained shape.
    #[error("retained producer-request shape is not exact")]
    Shape,
    /// The typed request fails the executor's structural validation.
    #[error("invalid retained producer-request structure: {0}")]
    Structure(#[from] InvalidExecutionRequest),
}

/// Structurally invalid requests produce no result.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum InvalidExecutionRequest {
    /// The request protocol is unsupported.
    #[error("unsupported producer-execution request protocol")]
    Protocol,
    /// Producer or caller provenance is empty or over its limit.
    #[error("invalid producer or caller binding")]
    Provenance,
    /// The capability root or an artifact path is not syntactically admissible.
    #[error("invalid capability path")]
    Path,
    /// An argument binding is invalid or references an undeclared role.
    #[error("invalid argument binding")]
    Argument,
    /// An input binding is invalid or duplicated.
    #[error("invalid input binding")]
    Input,
    /// An output binding is invalid or duplicated.
    #[error("invalid output binding")]
    Output,
    /// A stdin binding references an undeclared input.
    #[error("invalid stdin binding")]
    Stdin,
    /// The explicit environment is invalid.
    #[error("invalid environment binding")]
    Environment,
    /// One caller-selected ceiling is invalid.
    #[error("invalid execution budget")]
    Budget,
    /// A response or confinement contract is invalid.
    #[error("invalid response or confinement binding")]
    Contract,
    /// A cancellation binding is invalid.
    #[error("invalid cancellation binding")]
    Cancellation,
}

/// Cooperative cancellation shared between a caller and an execution.
#[derive(Debug)]
pub struct CancellationToken {
    binding: CancellationBinding,
    requested: AtomicBool,
}

impl CancellationToken {
    /// Creates a token for the exact request cancellation binding.
    #[must_use]
    pub const fn new(binding: CancellationBinding) -> Self {
        Self {
            binding,
            requested: AtomicBool::new(false),
        }
    }

    /// Requests the bound event. Returns false for a disabled token.
    pub fn cancel(&self) -> bool {
        if matches!(self.binding, CancellationBinding::Disabled) {
            return false;
        }
        self.requested.store(true, Ordering::Release);
        true
    }

    fn is_cancelled(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }
}

/// One bounded captured stream.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedStream {
    /// Retained bytes, never exceeding the request limit.
    pub bytes: Vec<u8>,
    /// Whether additional bytes existed beyond the retained limit.
    pub truncated: bool,
}

/// Closed terminal status observed from the direct producer process.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TerminalStatus {
    /// Normal process exit.
    ExitCode(i32),
    /// Signal termination on the supported Linux host.
    Signal(i32),
}

/// Bounded raw process evidence retained with every observable launched state.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessEvidence {
    /// Terminal status, absent when observation ended before one was available.
    pub terminal_status: Option<TerminalStatus>,
    /// Bounded stdout capture.
    pub stdout: CapturedStream,
    /// Bounded stderr capture.
    pub stderr: CapturedStream,
}

/// Exact observed output-artifact reference.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputArtifact {
    /// Caller-owned output role.
    pub role: String,
    /// Declared relative path beneath the capability root.
    pub path: String,
    /// Observed regular-file byte length.
    pub byte_length: u64,
    /// Snapshot descriptor for the exact bytes represented by the metadata.
    #[serde(skip)]
    snapshot: Arc<File>,
}

impl OutputArtifact {
    /// Returns an independently positioned read-only reader for the retained bytes.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when an independent reader cannot be obtained from
    /// the retained snapshot. The producer pathname is never reopened.
    pub fn try_reader(&self) -> io::Result<File> {
        #[cfg(target_os = "linux")]
        let mut reader = File::open(descriptor_path(&self.snapshot))?;
        #[cfg(all(any(target_os = "macos", windows), feature = "full"))]
        let mut reader = native::reopen_snapshot(&self.snapshot, self.byte_length)?;
        #[cfg(not(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "full")
        )))]
        let mut reader = self.snapshot.try_clone()?;
        reader.seek(SeekFrom::Start(0))?;
        Ok(reader)
    }
}

impl PartialEq for OutputArtifact {
    fn eq(&self, other: &Self) -> bool {
        self.role == other.role && self.path == other.path && self.byte_length == other.byte_length
    }
}

impl Eq for OutputArtifact {}

/// A caller-owned typed decoder for one exact response binding.
pub trait ProducerResponseAdapter {
    /// Consumer-owned typed observation.
    type Observation: Serialize;

    /// Returns the exact response protocol and adapter implementation binding.
    fn binding(&self) -> &ResponseBinding;

    /// Converts one admitted bounded terminal response into a typed observation.
    ///
    /// # Errors
    ///
    /// Returns [`MalformedResponse`] when the evidence does not conform to the
    /// exact response contract implemented by this adapter.
    fn decode(
        &self,
        process: &ProcessEvidence,
        artifacts: &[OutputArtifact],
    ) -> Result<Self::Observation, MalformedResponse>;
}

/// Typed rejection by a caller-owned response adapter.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("producer response is malformed for the declared binding")]
pub struct MalformedResponse;

/// Identity-bearing request refusal decided before producer launch.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionRefusal {
    /// The producer executable is not a regular file.
    Executable,
    /// The capability root cannot be safely opened.
    CapabilityRoot,
    /// An input is missing, linked, unreadable, over-budget or has wrong bytes.
    Input,
    /// An output parent cannot be admitted without following links, or an
    /// entry at a declared fixed output path cannot be removed before launch.
    Output,
    /// The request and runtime adapter differ.
    AdapterBinding,
    /// The request and runtime cancellation authority/event differ.
    CancellationBinding,
    /// The executor has no available concurrency slot.
    Concurrency,
}

/// Process failure categories not interpreted from diagnostic prose.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ExecutionFailure {
    /// The process exited normally with a code the response binding rejects.
    ExitCode(i32),
    /// The direct process terminated from a signal.
    Signal(i32),
    /// Stdout exceeded its exact request ceiling.
    StdoutTooLarge,
    /// Stderr exceeded its exact request ceiling.
    StderrTooLarge,
    /// The bounded process observation failed.
    Observation,
    /// A required or bounded output artifact could not be observed safely.
    OutputArtifact,
}

/// Closed execution state. Only [`Self::Completed`] carries `T`.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProducerExecutionState<T> {
    /// The selected executable could not be opened or launched.
    Unavailable,
    /// An identity-bearing request was refused before producer launch.
    Refused {
        /// Closed pre-launch refusal category.
        reason: ExecutionRefusal,
    },
    /// A launched process failed before a response could be accepted.
    Failed {
        /// Closed process failure category.
        reason: ExecutionFailure,
    },
    /// Monotonic execution time reached the request deadline.
    TimedOut,
    /// The exact caller-owned adapter rejected the bounded response.
    MalformedResponse,
    /// The selected confinement profile was unavailable or breached.
    ContainmentFailure,
    /// The exact bound caller cancellation event terminated the process.
    Cancelled,
    /// The caller-owned adapter produced a typed domain observation.
    Completed {
        /// Consumer-owned observation returned by the bound adapter.
        observation: T,
    },
}

/// Measured monotonic durations for one execution attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionTiming {
    /// Structure, identity and capability preflight duration.
    pub preflight_nanos: u64,
    /// Launched-process duration, absent when no launch occurred.
    pub execution_nanos: Option<u64>,
    /// Total executor-call duration.
    pub total_nanos: u64,
}

/// Executor-observed host class for comparable native measurements.
///
/// No machine identifier is read or recorded.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedHostContext {
    /// Operating-system class.
    pub os: String,
    /// Running kernel release.
    pub kernel_release: String,
    /// Native architecture class.
    pub architecture: String,
    /// Kernel-reported processor model or exact ARM CPU-ID tuple.
    pub cpu_model: String,
    /// Present when `cpu_model` is an ARM CPU-ID tuple rather than a model name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_model_source: Option<CpuModelSource>,
    /// CPUs available to this process at sampling time.
    pub logical_cpus: u32,
    /// Kernel-reported total physical memory in bytes.
    pub memory_bytes: u64,
    /// Executor runtime and confinement class.
    pub runtime_class: String,
}

/// Explicit origin for a CPU descriptor that is not a model name.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuModelSource {
    /// The exact ARM implementation/architecture/variant/part/revision tuple.
    ArmCpuId,
}

/// Result of one structurally valid producer-execution attempt.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProducerExecutionResult<T> {
    /// Exact result contract discriminator.
    pub protocol: &'static str,
    /// Exact caller-supplied producer provenance.
    pub producer: ProducerDescriptor,
    /// Bound cancellation event when it was observed.
    pub cancellation_event: Option<CancellationBinding>,
    /// Measured monotonic durations.
    pub timing: ExecutionTiming,
    /// Execution-host context observed by the executor before launch, if complete.
    pub observed_host: Option<ObservedHostContext>,
    /// Bounded raw process evidence when a launch was observable.
    pub process: Option<ProcessEvidence>,
    /// Safely observed output artifact references.
    pub artifacts: Vec<OutputArtifact>,
    /// Closed execution state.
    pub state: ProducerExecutionState<T>,
}

impl<T: Serialize> ProducerExecutionResult<T> {
    /// Returns RFC 8785 canonical JSON bytes for every portable result field.
    ///
    /// The live descriptors retained by output artifacts are deliberately not
    /// encoded; their role, path and byte length are encoded instead.
    ///
    /// # Errors
    ///
    /// Returns [`ResultEncodingError`] when the caller-owned observation or any
    /// result field cannot be represented as canonical JSON.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ResultEncodingError> {
        serde_json_canonicalizer::to_vec(self).map_err(|_| ResultEncodingError)
    }
}

/// The complete portable result could not be represented canonically.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("producer execution result encoding failed")]
pub struct ResultEncodingError;

/// Construction failure for a shared executor.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ExecutorConfigurationError {
    /// The concurrency ceiling is zero or exceeds [`MAX_CONCURRENCY`].
    #[error("executor concurrency is outside one through {MAX_CONCURRENCY}")]
    Concurrency,
}

/// Shared bounded executor whose clones share one concurrency ceiling.
pub struct ProducerExecutor {
    maximum_concurrency: usize,
    #[cfg(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "full")
    ))]
    active: Mutex<usize>,
    #[cfg(all(target_os = "macos", feature = "full"))]
    macos_launcher: Option<PathBuf>,
}

impl ProducerExecutor {
    /// Creates an executor with a fixed concurrency ceiling.
    ///
    /// # Errors
    ///
    /// Returns [`ExecutorConfigurationError::Concurrency`] when the ceiling is
    /// zero or exceeds [`MAX_CONCURRENCY`].
    pub fn new(maximum_concurrency: usize) -> Result<Self, ExecutorConfigurationError> {
        if !(1..=MAX_CONCURRENCY).contains(&maximum_concurrency) {
            return Err(ExecutorConfigurationError::Concurrency);
        }
        Ok(Self {
            maximum_concurrency,
            #[cfg(any(
                target_os = "linux",
                all(any(target_os = "macos", windows), feature = "full")
            ))]
            active: Mutex::new(0),
            #[cfg(all(target_os = "macos", feature = "full"))]
            macos_launcher: None,
        })
    }

    /// Binds the native CLI's own executable as the macOS directory bootstrap.
    #[cfg(all(target_os = "macos", feature = "full"))]
    #[doc(hidden)]
    #[must_use]
    pub fn with_macos_export_launcher(mut self, executable: Option<PathBuf>) -> Self {
        self.macos_launcher = executable;
        self
    }

    /// Executes one exact request and returns a closed typed state.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidExecutionRequest`] without a result
    /// when the closed request structure is invalid.
    pub fn execute<A: ProducerResponseAdapter>(
        &self,
        request: &ProducerExecutionRequest,
        cancellation: &CancellationToken,
        adapter: &A,
    ) -> Result<ProducerExecutionResult<A::Observation>, InvalidExecutionRequest> {
        self.execute_with_platform_diagnostic(request, cancellation, adapter, &mut None)
    }

    /// Executes with a separate platform diagnostic for the CLI.
    ///
    /// The diagnostic is static host information and is outside the result wire format.
    /// # Errors
    /// Returns the same structural errors as [`Self::execute`].
    #[doc(hidden)]
    pub fn execute_with_platform_diagnostic<A: ProducerResponseAdapter>(
        &self,
        request: &ProducerExecutionRequest,
        cancellation: &CancellationToken,
        adapter: &A,
        diagnostic: &mut Option<&'static str>,
    ) -> Result<ProducerExecutionResult<A::Observation>, InvalidExecutionRequest> {
        *diagnostic = None;
        let call_started = monotonic_now();
        request.validate()?;
        let producer = request.producer.clone();

        if adapter.binding() != &request.response {
            return Ok(prelaunch_result(
                call_started,
                producer,
                ProducerExecutionState::Refused {
                    reason: ExecutionRefusal::AdapterBinding,
                },
            ));
        }
        if cancellation.binding != request.cancellation {
            return Ok(prelaunch_result(
                call_started,
                producer,
                ProducerExecutionState::Refused {
                    reason: ExecutionRefusal::CancellationBinding,
                },
            ));
        }
        if request.budget.max_concurrency != self.maximum_concurrency {
            return Ok(prelaunch_result(
                call_started,
                producer,
                ProducerExecutionState::Refused {
                    reason: ExecutionRefusal::Concurrency,
                },
            ));
        }
        if cancellation.is_cancelled() {
            return Ok(prelaunch_result_with_cancellation(
                call_started,
                producer,
                request.cancellation.clone(),
            ));
        }

        #[cfg(all(
            not(target_os = "linux"),
            not(all(any(target_os = "macos", windows), feature = "full"))
        ))]
        {
            *diagnostic = Some("bounded producer containment is unavailable on this host or build");
            Ok(prelaunch_result(
                call_started,
                producer,
                ProducerExecutionState::ContainmentFailure,
            ))
        }

        #[cfg(target_os = "linux")]
        {
            Ok(self.execute_linux(request, cancellation, adapter, call_started, producer))
        }

        #[cfg(all(any(target_os = "macos", windows), feature = "full"))]
        {
            Ok(native::execute(
                self,
                request,
                adapter,
                call_started,
                producer,
                diagnostic,
            ))
        }
    }

    #[cfg(target_os = "linux")]
    fn execute_linux<A: ProducerResponseAdapter>(
        &self,
        request: &ProducerExecutionRequest,
        cancellation: &CancellationToken,
        adapter: &A,
        call_started: Instant,
        producer: ProducerDescriptor,
    ) -> ProducerExecutionResult<A::Observation> {
        let validated = match validate_capabilities(request, cancellation) {
            Ok(value) => value,
            Err(failure) => {
                return preflight_failure_result(
                    call_started,
                    producer,
                    &request.cancellation,
                    failure,
                );
            }
        };
        let _slot = match self.try_acquire() {
            Ok(slot) => slot,
            Err(failure) => {
                return acquisition_failure_result(call_started, producer, failure);
            }
        };
        if let Err(failure) = remove_declared_outputs(request, &validated) {
            return preflight_failure_result(
                call_started,
                producer,
                &request.cancellation,
                failure,
            );
        }
        let preflight_nanos = elapsed_nanos(call_started);
        let observed_host = observe_host_context();
        let launched = monotonic_now();
        let outcome = run_process(request, &validated, cancellation);
        let execution_nanos = elapsed_nanos(launched);
        let (state, process, artifacts, cancellation_event) =
            finish_outcome(request, adapter, outcome);
        ProducerExecutionResult {
            protocol: PRODUCER_EXECUTION_RESULT_PROTOCOL,
            producer,
            cancellation_event,
            timing: ExecutionTiming {
                preflight_nanos,
                execution_nanos: Some(execution_nanos),
                total_nanos: elapsed_nanos(call_started),
            },
            observed_host,
            process,
            artifacts,
            state,
        }
    }

    #[cfg(any(
        target_os = "linux",
        all(any(target_os = "macos", windows), feature = "full")
    ))]
    fn try_acquire(&self) -> Result<ExecutionSlot<'_>, AcquireFailure> {
        let mut active = self.active.lock().map_err(|_| AcquireFailure::Poisoned)?;
        if *active >= self.maximum_concurrency {
            return Err(AcquireFailure::Full);
        }
        *active = active.saturating_add(1);
        Ok(ExecutionSlot { executor: self })
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
struct ExecutionSlot<'a> {
    executor: &'a ProducerExecutor,
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
impl Drop for ExecutionSlot<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.executor.active.lock() {
            *active = active.saturating_sub(1);
        }
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
#[derive(Clone, Copy)]
enum AcquireFailure {
    Full,
    Poisoned,
}

#[cfg(target_os = "linux")]
struct ValidatedExecution {
    root: File,
    inputs: Vec<ValidatedInput>,
}

#[cfg(target_os = "linux")]
struct ValidatedInput {
    role: String,
    file: File,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
enum PreflightFailure {
    Unavailable,
    Refused(ExecutionRefusal),
    Cancelled,
}

#[cfg(target_os = "linux")]
fn preflight_failure_result<T>(
    started: Instant,
    producer: ProducerDescriptor,
    cancellation: &CancellationBinding,
    failure: PreflightFailure,
) -> ProducerExecutionResult<T> {
    match failure {
        PreflightFailure::Unavailable => {
            prelaunch_result(started, producer, ProducerExecutionState::Unavailable)
        }
        PreflightFailure::Refused(reason) => prelaunch_result(
            started,
            producer,
            ProducerExecutionState::Refused { reason },
        ),
        PreflightFailure::Cancelled => {
            prelaunch_result_with_cancellation(started, producer, cancellation.clone())
        }
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
fn acquisition_failure_result<T>(
    started: std::time::Instant,
    producer: ProducerDescriptor,
    failure: AcquireFailure,
) -> ProducerExecutionResult<T> {
    let state = match failure {
        AcquireFailure::Full => ProducerExecutionState::Refused {
            reason: ExecutionRefusal::Concurrency,
        },
        AcquireFailure::Poisoned => ProducerExecutionState::ContainmentFailure,
    };
    prelaunch_result(started, producer, state)
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
struct ProcessOutcome {
    conclusion: ProcessConclusion,
    evidence: Option<ProcessEvidence>,
    artifacts: Vec<OutputArtifact>,
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
struct CapturedProcessOutcome {
    conclusion: ProcessConclusion,
    evidence: Option<ProcessEvidence>,
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
#[derive(Clone, Copy)]
enum ProcessConclusion {
    #[cfg(target_os = "linux")]
    Unavailable,
    Failed(ExecutionFailure),
    TimedOut,
    ContainmentFailure,
    #[cfg(target_os = "linux")]
    Cancelled,
    Terminal(TerminalStatus),
}

#[cfg(unix)]
#[derive(Clone, Copy)]
struct KernelBudget {
    timeout: Duration,
    max_stdout_bytes: usize,
    max_stderr_bytes: usize,
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum DescendantPolicy {
    ProcessGroup,
    #[cfg(all(target_os = "linux", feature = "full"))]
    InheritedGroup,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Observed {
        maximum: usize,
    },
}

#[cfg(unix)]
enum KernelConclusion {
    Unavailable(String),
    PipeUnavailable(&'static str),
    Observation(String),
    OutputUnreadable {
        stream: &'static str,
        detail: String,
    },
    TimedOut,
    ContainmentFailure,
    Cancelled,
    Terminal(ExitStatus),
}

#[cfg(unix)]
struct KernelCapture {
    conclusion: KernelConclusion,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    terminal_status: Option<ExitStatus>,
    stdout: Option<CapturedBytes>,
    stderr: Option<CapturedBytes>,
}

#[cfg(unix)]
impl KernelCapture {
    fn without_evidence(conclusion: KernelConclusion) -> Self {
        Self::without_streams(conclusion, None)
    }

    fn without_streams(conclusion: KernelConclusion, terminal_status: Option<ExitStatus>) -> Self {
        Self {
            conclusion,
            terminal_status,
            stdout: None,
            stderr: None,
        }
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
fn finish_outcome<A: ProducerResponseAdapter>(
    request: &ProducerExecutionRequest,
    adapter: &A,
    outcome: ProcessOutcome,
) -> (
    ProducerExecutionState<A::Observation>,
    Option<ProcessEvidence>,
    Vec<OutputArtifact>,
    Option<CancellationBinding>,
) {
    let ProcessOutcome {
        conclusion,
        evidence,
        artifacts,
    } = outcome;
    #[cfg(target_os = "linux")]
    let cancellation_event =
        matches!(&conclusion, ProcessConclusion::Cancelled).then(|| request.cancellation.clone());
    #[cfg(not(target_os = "linux"))]
    let cancellation_event = None;
    let state = match conclusion {
        #[cfg(target_os = "linux")]
        ProcessConclusion::Unavailable => ProducerExecutionState::Unavailable,
        ProcessConclusion::Failed(reason) => ProducerExecutionState::Failed { reason },
        ProcessConclusion::TimedOut => ProducerExecutionState::TimedOut,
        ProcessConclusion::ContainmentFailure => ProducerExecutionState::ContainmentFailure,
        #[cfg(target_os = "linux")]
        ProcessConclusion::Cancelled => ProducerExecutionState::Cancelled,
        ProcessConclusion::Terminal(TerminalStatus::ExitCode(code))
            if exit_code_accepted(&request.response.exit_codes, code) =>
        {
            match evidence.as_ref() {
                Some(process) => match adapter.decode(process, &artifacts) {
                    Ok(observation) => ProducerExecutionState::Completed { observation },
                    Err(MalformedResponse) => ProducerExecutionState::MalformedResponse,
                },
                None => ProducerExecutionState::Failed {
                    reason: ExecutionFailure::Observation,
                },
            }
        }
        ProcessConclusion::Terminal(TerminalStatus::ExitCode(code)) => {
            ProducerExecutionState::Failed {
                reason: ExecutionFailure::ExitCode(code),
            }
        }
        ProcessConclusion::Terminal(TerminalStatus::Signal(signal)) => {
            ProducerExecutionState::Failed {
                reason: ExecutionFailure::Signal(signal),
            }
        }
    };
    // Output artifacts are response inputs, not failure evidence. Keep the
    // captured process evidence for diagnosis, but expose output only after
    // the response adapter has accepted the producer result.
    let artifacts = if matches!(&state, ProducerExecutionState::Completed { .. }) {
        artifacts
    } else {
        Vec::new()
    };
    (state, evidence, artifacts, cancellation_event)
}

fn validate_structure(request: &ProducerExecutionRequest) -> Result<(), InvalidExecutionRequest> {
    if request.protocol != PRODUCER_EXECUTION_REQUEST_PROTOCOL {
        return Err(InvalidExecutionRequest::Protocol);
    }
    validate_contract(&request.caller)?;
    validate_contract(&request.response.protocol)?;
    validate_contract(&request.response.adapter)?;
    let confinement_contract = match &request.containment {
        ContainmentBinding::ProcessGroupV1 { contract } => contract,
    };
    validate_contract(confinement_contract)?;
    for value in [&request.producer.name, &request.producer.version] {
        validate_text(value).map_err(|()| InvalidExecutionRequest::Provenance)?;
    }
    validate_absolute_normal_path(&request.capability_root)?;
    validate_absolute_normal_path(&request.producer.executable)?;
    validate_budget(request.budget)?;
    if matches!(
        &request.response.exit_codes,
        ExitCodeBinding::Exact(codes)
            if codes.is_empty()
                || codes.len() > 256
                || codes.iter().any(|code| !(0..=255).contains(code))
    ) {
        return Err(InvalidExecutionRequest::Contract);
    }
    if request.environment.len() > MAX_ENVIRONMENT
        || request.environment.iter().any(|(name, value)| {
            name.is_empty()
                || name.contains(['=', '\0'])
                || name.len() > MAX_TEXT_BYTES
                || value.contains('\0')
                || value.len() > MAX_TEXT_BYTES
        })
    {
        return Err(InvalidExecutionRequest::Environment);
    }
    let (input_roles, fixed_output_roles) = validate_artifact_bindings(request)?;
    if request.arguments.len() > MAX_ARGUMENTS {
        return Err(InvalidExecutionRequest::Argument);
    }
    for argument in &request.arguments {
        let valid = match argument {
            ArgumentBinding::Literal { value } => validate_text(value).is_ok(),
            ArgumentBinding::InputArtifact { role } => input_roles.contains(role.as_str()),
            ArgumentBinding::OutputArtifact { role } => fixed_output_roles.contains(role.as_str()),
        };
        if !valid {
            return Err(InvalidExecutionRequest::Argument);
        }
    }
    if let StdinBinding::InputArtifact { role } = &request.stdin
        && !input_roles.contains(role.as_str())
    {
        return Err(InvalidExecutionRequest::Stdin);
    }
    match &request.cancellation {
        CancellationBinding::Disabled => {}
        CancellationBinding::Event {
            authority,
            event_id,
        } => {
            validate_text(authority).map_err(|()| InvalidExecutionRequest::Cancellation)?;
            validate_text(event_id).map_err(|()| InvalidExecutionRequest::Cancellation)?;
        }
    }
    Ok(())
}

fn validate_artifact_bindings(
    request: &ProducerExecutionRequest,
) -> Result<(BTreeSet<&str>, BTreeSet<&str>), InvalidExecutionRequest> {
    if request.inputs.len() > MAX_ARTIFACTS {
        return Err(InvalidExecutionRequest::Input);
    }
    if request.outputs.len() > request.budget.max_output_artifacts
        || request.outputs.len() + request.output_trees.len() > MAX_ARTIFACTS
    {
        return Err(InvalidExecutionRequest::Output);
    }
    let mut input_roles = BTreeSet::new();
    for input in &request.inputs {
        if validate_text(&input.role).is_err()
            || validate_relative_normal_path(&input.path).is_err()
            || !input_roles.insert(input.role.as_str())
        {
            return Err(InvalidExecutionRequest::Input);
        }
    }
    let mut output_roles = BTreeSet::new();
    let mut output_paths = BTreeSet::new();
    for output in &request.outputs {
        if validate_text(&output.role).is_err()
            || validate_relative_normal_path(&output.path).is_err()
            || !output_roles.insert(output.role.as_str())
            || !output_paths.insert(output.path.as_str())
        {
            return Err(InvalidExecutionRequest::Output);
        }
    }
    let fixed_output_roles = output_roles.clone();
    for tree in &request.output_trees {
        if validate_text(&tree.role).is_err()
            || validate_relative_normal_path(&tree.path).is_err()
            || !output_roles.insert(tree.role.as_str())
            || request
                .inputs
                .iter()
                .any(|input| paths_overlap(&input.path, &tree.path))
            || request
                .outputs
                .iter()
                .any(|output| paths_overlap(&output.path, &tree.path))
            || request
                .output_trees
                .iter()
                .any(|other| other.role != tree.role && paths_overlap(&other.path, &tree.path))
        {
            return Err(InvalidExecutionRequest::Output);
        }
    }
    Ok((input_roles, fixed_output_roles))
}

fn validate_contract(binding: &ContractBinding) -> Result<(), InvalidExecutionRequest> {
    for value in [&binding.kind, &binding.version] {
        validate_text(value).map_err(|()| InvalidExecutionRequest::Contract)?;
    }
    Ok(())
}

fn validate_budget(budget: ExecutionBudget) -> Result<(), InvalidExecutionRequest> {
    if budget.timeout_millis == 0
        || budget.timeout_millis > MAX_TIMEOUT_MILLIS
        || budget.max_stdout_bytes == 0
        || budget.max_stdout_bytes > MAX_STREAM_BYTES
        || budget.max_stderr_bytes == 0
        || budget.max_stderr_bytes > MAX_STREAM_BYTES
        || budget.max_input_bytes > MAX_INPUT_BYTES
        || budget.max_output_artifacts > MAX_ARTIFACTS
        || budget.max_output_bytes > MAX_OUTPUT_BYTES
        || !(1..=MAX_DESCENDANTS).contains(&budget.max_descendants)
        || !(1..=MAX_CONCURRENCY).contains(&budget.max_concurrency)
    {
        return Err(InvalidExecutionRequest::Budget);
    }
    Ok(())
}

fn validate_text(value: &str) -> Result<(), ()> {
    if value.is_empty() || value.len() > MAX_TEXT_BYTES || value.contains('\0') {
        return Err(());
    }
    Ok(())
}

fn validate_absolute_normal_path(value: &str) -> Result<(), InvalidExecutionRequest> {
    let path = Path::new(value);
    #[cfg(windows)]
    {
        validate_windows_absolute_path(path)
    }
    #[cfg(not(windows))]
    {
        if !path.is_absolute()
            || path.components().any(|component| {
                matches!(
                    component,
                    Component::ParentDir | Component::CurDir | Component::Prefix(_)
                )
            })
        {
            return Err(InvalidExecutionRequest::Path);
        }
        Ok(())
    }
}

#[cfg(windows)]
fn validate_windows_absolute_path(path: &Path) -> Result<(), InvalidExecutionRequest> {
    use std::path::Prefix;

    let mut components = path.components();
    let disk_prefix = matches!(
        components.next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    if !disk_prefix
        || components.next() != Some(Component::RootDir)
        || !components.all(|component| {
            matches!(component, Component::Normal(name) if valid_windows_name(name.to_str()))
        })
    {
        return Err(InvalidExecutionRequest::Path);
    }
    Ok(())
}

#[cfg(windows)]
fn valid_windows_name(name: Option<&str>) -> bool {
    let Some(name) = name else { return false };
    if name.is_empty()
        || name.contains(['<', '>', ':', '"', '|', '?', '*'])
        || name.ends_with([' ', '.'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn validate_relative_normal_path(value: &str) -> Result<(), InvalidExecutionRequest> {
    let path = Path::new(value);
    if value.is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(InvalidExecutionRequest::Path);
    }
    #[cfg(windows)]
    if value.contains('\\') || !value.split('/').all(|name| valid_windows_name(Some(name))) {
        return Err(InvalidExecutionRequest::Path);
    }
    Ok(())
}

fn paths_overlap(left: &str, right: &str) -> bool {
    left == right
        || left
            .strip_prefix(right)
            .is_some_and(|suffix| suffix.starts_with('/'))
        || right
            .strip_prefix(left)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

#[cfg(target_os = "linux")]
fn validate_capabilities(
    request: &ProducerExecutionRequest,
    cancellation: &CancellationToken,
) -> Result<ValidatedExecution, PreflightFailure> {
    let root = open_capability_root(&request.capability_root)?;
    open_executable(request)?;
    let inputs = open_inputs(request, &root, cancellation)?;
    Ok(ValidatedExecution { root, inputs })
}

/// Removes each declared fixed output that exists beneath the capability root,
/// so every declared fixed output is absent when the producer starts.
///
/// A missing parent or a missing file is nothing to remove. A symlink at the
/// declared path is removed as a link, never followed. Any other failure, such
/// as a directory at the path, refuses the request before launch.
#[cfg(target_os = "linux")]
fn remove_declared_outputs(
    request: &ProducerExecutionRequest,
    validated: &ValidatedExecution,
) -> Result<(), PreflightFailure> {
    use rustix::{
        fs::{AtFlags, unlinkat},
        io::Errno,
    };

    let refused = || PreflightFailure::Refused(ExecutionRefusal::Output);
    for output in &request.outputs {
        let (directory, name) = output
            .path
            .rsplit_once('/')
            .map_or((None, output.path.as_str()), |(directory, name)| {
                (Some(directory), name)
            });
        let opened;
        let parent = match directory {
            None => &validated.root,
            Some(directory) => {
                opened = match open_beneath(&validated.root, directory, true) {
                    Ok(parent) => parent,
                    Err(Errno::NOENT) => continue,
                    Err(_) => return Err(refused()),
                };
                &opened
            }
        };
        match unlinkat(parent, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => {}
            Err(_) => return Err(refused()),
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn open_capability_root(path: &str) -> Result<File, PreflightFailure> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};

    let slash =
        File::open("/").map_err(|_| PreflightFailure::Refused(ExecutionRefusal::CapabilityRoot))?;
    let root_relative = path.trim_start_matches('/');
    let root_fd = openat2(
        &slash,
        root_relative,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_MAGICLINKS | ResolveFlags::NO_SYMLINKS,
    )
    .map_err(|_| PreflightFailure::Refused(ExecutionRefusal::CapabilityRoot))?;
    Ok(File::from(root_fd))
}

#[cfg(target_os = "linux")]
fn open_executable(request: &ProducerExecutionRequest) -> Result<(), PreflightFailure> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};

    let slash = File::open("/").map_err(|_| PreflightFailure::Unavailable)?;
    let executable_relative = request.producer.executable.trim_start_matches('/');
    let executable_fd = openat2(
        &slash,
        executable_relative,
        OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_MAGICLINKS | ResolveFlags::NO_SYMLINKS,
    )
    .map_err(|_| PreflightFailure::Unavailable)?;
    let executable_metadata = File::from(executable_fd)
        .metadata()
        .map_err(|_| PreflightFailure::Unavailable)?;
    if !executable_metadata.is_file() {
        return Err(PreflightFailure::Refused(ExecutionRefusal::Executable));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn open_inputs(
    request: &ProducerExecutionRequest,
    root: &File,
    cancellation: &CancellationToken,
) -> Result<Vec<ValidatedInput>, PreflightFailure> {
    let mut remaining = request.budget.max_input_bytes;
    let mut inputs = Vec::with_capacity(request.inputs.len());
    for input in &request.inputs {
        if cancellation.is_cancelled() {
            return Err(PreflightFailure::Cancelled);
        }
        let file = open_input(input, root, cancellation, &mut remaining)?;
        inputs.push(ValidatedInput {
            role: input.role.clone(),
            file,
        });
    }
    Ok(inputs)
}

#[cfg(target_os = "linux")]
fn open_input(
    input: &InputBinding,
    root: &File,
    cancellation: &CancellationToken,
    remaining: &mut u64,
) -> Result<File, PreflightFailure> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};

    let refused = || PreflightFailure::Refused(ExecutionRefusal::Input);
    let fd = openat2(
        root,
        &input.path,
        OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_MAGICLINKS | ResolveFlags::NO_SYMLINKS,
    )
    .map_err(|_| refused())?;
    let mut selected = File::from(fd);
    let metadata = selected.metadata().map_err(|_| refused())?;
    if !metadata.is_file() {
        return Err(refused());
    }
    *remaining = remaining.checked_sub(metadata.len()).ok_or_else(refused)?;
    snapshot_reader(
        &mut selected,
        metadata.len(),
        cancellation,
        "producer-input",
    )
    .map_err(|failure| match failure {
        SnapshotError::Cancelled => PreflightFailure::Cancelled,
        SnapshotError::TooLarge | SnapshotError::Unreadable => refused(),
    })
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
enum SnapshotError {
    Cancelled,
    TooLarge,
    Unreadable,
}

/// Copies a bounded reader into an immutable in-memory snapshot descriptor.
#[cfg(target_os = "linux")]
fn snapshot_reader(
    source: &mut impl Read,
    maximum: u64,
    cancellation: &CancellationToken,
    name: &str,
) -> Result<File, SnapshotError> {
    use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};

    let descriptor = memfd_create(name, MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)
        .map_err(|_| SnapshotError::Unreadable)?;
    let mut snapshot = File::from(descriptor);
    let mut total = 0_u64;
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        if cancellation.is_cancelled() {
            return Err(SnapshotError::Cancelled);
        }
        let read = source
            .read(&mut buffer)
            .map_err(|_| SnapshotError::Unreadable)?;
        if read == 0 {
            break;
        }
        total = total
            .checked_add(u64::try_from(read).map_err(|_| SnapshotError::TooLarge)?)
            .ok_or(SnapshotError::TooLarge)?;
        if total > maximum {
            return Err(SnapshotError::TooLarge);
        }
        snapshot
            .write_all(&buffer[..read])
            .map_err(|_| SnapshotError::Unreadable)?;
    }
    fcntl_add_seals(
        &snapshot,
        SealFlags::SEAL | SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE,
    )
    .map_err(|_| SnapshotError::Unreadable)?;
    snapshot
        .seek(SeekFrom::Start(0))
        .map_err(|_| SnapshotError::Unreadable)?;
    Ok(snapshot)
}

#[cfg(target_os = "linux")]
fn run_process(
    request: &ProducerExecutionRequest,
    validated: &ValidatedExecution,
    cancellation: &CancellationToken,
) -> ProcessOutcome {
    let Some(command) = build_command(request, validated) else {
        return ProcessOutcome {
            conclusion: ProcessConclusion::Failed(ExecutionFailure::Observation),
            evidence: None,
            artifacts: Vec::new(),
        };
    };
    let captured = capture_process(command, request.budget, cancellation);
    let (artifacts, artifact_failed) = observe_outputs(request, &validated.root, cancellation);
    let conclusion = qualify_captured_process(&captured, artifact_failed);
    ProcessOutcome {
        conclusion,
        evidence: captured.evidence,
        artifacts,
    }
}

#[cfg(target_os = "linux")]
fn build_command(
    request: &ProducerExecutionRequest,
    validated: &ValidatedExecution,
) -> Option<Command> {
    let arguments = resolve_arguments(request, validated)?;
    let stdin = resolve_stdin(request, validated)?;
    let mut command = Command::new(&request.producer.executable);
    command
        .args(arguments)
        .current_dir(descriptor_path(&validated.root))
        .env_clear()
        .envs(&request.environment)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    Some(command)
}

#[cfg(target_os = "linux")]
fn resolve_arguments(
    request: &ProducerExecutionRequest,
    validated: &ValidatedExecution,
) -> Option<Vec<String>> {
    request
        .arguments
        .iter()
        .map(|argument| match argument {
            ArgumentBinding::Literal { value } => Some(value.clone()),
            ArgumentBinding::InputArtifact { role } => validated
                .inputs
                .iter()
                .find(|input| input.role == *role)
                .map(|input| descriptor_path(&input.file)),
            ArgumentBinding::OutputArtifact { role } => request
                .outputs
                .iter()
                .find(|output| output.role == *role)
                .map(|output| output.path.clone()),
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn resolve_stdin(
    request: &ProducerExecutionRequest,
    validated: &ValidatedExecution,
) -> Option<Stdio> {
    match &request.stdin {
        StdinBinding::Null => Some(Stdio::null()),
        StdinBinding::InputArtifact { role } => validated
            .inputs
            .iter()
            .find(|input| input.role == *role)
            .and_then(|input| input.file.try_clone().ok())
            .map(Stdio::from),
    }
}

#[cfg(target_os = "linux")]
fn descriptor_path(file: &File) -> String {
    format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd())
}

#[cfg(target_os = "linux")]
fn capture_process(
    command: Command,
    budget: ExecutionBudget,
    cancellation: &CancellationToken,
) -> CapturedProcessOutcome {
    let captured = capture_command(
        command,
        KernelBudget {
            timeout: Duration::from_millis(budget.timeout_millis),
            max_stdout_bytes: budget.max_stdout_bytes,
            max_stderr_bytes: budget.max_stderr_bytes,
        },
        DescendantPolicy::Observed {
            maximum: budget.max_descendants,
        },
        Some(cancellation),
        Terminal::Detached,
        None,
    );
    let KernelCapture {
        conclusion,
        terminal_status,
        stdout,
        stderr,
    } = captured;
    let Some((stdout, stderr)) = stdout.zip(stderr) else {
        return CapturedProcessOutcome {
            conclusion: match conclusion {
                KernelConclusion::Unavailable(_) => ProcessConclusion::Unavailable,
                KernelConclusion::ContainmentFailure | KernelConclusion::PipeUnavailable(_) => {
                    ProcessConclusion::ContainmentFailure
                }
                KernelConclusion::Observation(_)
                | KernelConclusion::OutputUnreadable { .. }
                | KernelConclusion::Terminal(_) => {
                    ProcessConclusion::Failed(ExecutionFailure::Observation)
                }
                KernelConclusion::TimedOut => ProcessConclusion::TimedOut,
                KernelConclusion::Cancelled => ProcessConclusion::Cancelled,
            },
            evidence: None,
        };
    };
    CapturedProcessOutcome {
        evidence: Some(ProcessEvidence {
            terminal_status: terminal_status.map(status_to_terminal),
            stdout: captured_stream(stdout),
            stderr: captured_stream(stderr),
        }),
        conclusion: match conclusion {
            KernelConclusion::Unavailable(_) => ProcessConclusion::Unavailable,
            KernelConclusion::PipeUnavailable(_)
            | KernelConclusion::Observation(_)
            | KernelConclusion::OutputUnreadable { .. } => {
                ProcessConclusion::Failed(ExecutionFailure::Observation)
            }
            KernelConclusion::TimedOut => ProcessConclusion::TimedOut,
            KernelConclusion::ContainmentFailure => ProcessConclusion::ContainmentFailure,
            KernelConclusion::Cancelled => ProcessConclusion::Cancelled,
            KernelConclusion::Terminal(status) => terminal_conclusion(status),
        },
    }
}

#[cfg(unix)]
#[allow(
    clippy::too_many_lines,
    reason = "capture setup, supervision and reader cleanup form one resource-lifetime boundary"
)]
fn capture_command(
    mut command: Command,
    budget: KernelBudget,
    descendant_policy: DescendantPolicy,
    cancellation: Option<&CancellationToken>,
    terminal: Terminal,
    gate: Option<TerminalGate>,
) -> KernelCapture {
    if terminal == Terminal::Foreground {
        // The caller's own standard error: a signer's prompt, URL or code
        // reaches the person while the run is still going.
        command.stderr(Stdio::inherit());
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return KernelCapture::without_evidence(KernelConclusion::Unavailable(
                error.to_string(),
            ));
        }
    };
    let mut foreground = if terminal == Terminal::Foreground {
        match ForegroundGroup::acquire(child.id()) {
            Ok(group) => Some(group),
            Err(error) => {
                terminate_group(&mut child, &BTreeSet::new());
                return KernelCapture::without_evidence(KernelConclusion::Observation(error));
            }
        }
    } else {
        None
    };
    if let Some(gate) = gate
        && let Err(error) = gate.release()
    {
        terminate_group(&mut child, &BTreeSet::new());
        if let Some(foreground) = foreground.as_mut() {
            let _ = foreground.restore();
        }
        return KernelCapture::without_evidence(KernelConclusion::Observation(format!(
            "cannot release terminal handoff gate: {error}"
        )));
    }
    let capture = (|| {
        let Some(stdout) = child.stdout.take() else {
            return failed_capture_setup(
                &mut child,
                descendant_policy,
                KernelConclusion::PipeUnavailable("stdout"),
            );
        };
        let stderr = child.stderr.take();
        if stderr.is_none() && terminal != Terminal::Foreground {
            return failed_capture_setup(
                &mut child,
                descendant_policy,
                KernelConclusion::PipeUnavailable("stderr"),
            );
        }
        #[cfg(all(target_os = "linux", feature = "full"))]
        let pipe_stop = if let DescendantPolicy::InheritedGroup = descendant_policy {
            let configured = inherited_group::nonblocking(&stdout)
                .and_then(|()| stderr.as_ref().map_or(Ok(()), inherited_group::nonblocking));
            if let Err(error) = configured {
                return failed_capture_setup(
                    &mut child,
                    descendant_policy,
                    KernelConclusion::Observation(error.to_string()),
                );
            }
            Some(Arc::new(AtomicBool::new(false)))
        } else {
            None
        };
        #[cfg(not(all(target_os = "linux", feature = "full")))]
        let pipe_stop = None;
        let stderr_reader = match stderr {
            Some(stderr) => bounded_reader(stderr, budget.max_stderr_bytes, pipe_stop.clone()),
            None => bounded_reader(io::empty(), 0, None),
        };
        let stdout_reader = bounded_reader(stdout, budget.max_stdout_bytes, pipe_stop.clone());
        let (conclusion, terminal_status) =
            supervise_child(&mut child, budget.timeout, descendant_policy, cancellation);
        if let Some(stop) = pipe_stop {
            stop.store(true, Ordering::Release);
        }
        let stdout = join_reader(stdout_reader);
        let stderr = join_reader(stderr_reader);
        if matches!(&conclusion, KernelConclusion::Observation(_))
            && (stdout.is_err() || stderr.is_err())
        {
            return KernelCapture::without_streams(conclusion, terminal_status);
        }
        let stdout = match stdout {
            Ok(captured) => captured,
            Err(detail) => {
                return KernelCapture::without_evidence(KernelConclusion::OutputUnreadable {
                    stream: "stdout",
                    detail,
                });
            }
        };
        let stderr = match stderr {
            Ok(captured) => captured,
            Err(detail) => {
                return KernelCapture::without_evidence(KernelConclusion::OutputUnreadable {
                    stream: "stderr",
                    detail,
                });
            }
        };
        KernelCapture {
            conclusion,
            terminal_status,
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    })();
    if let Some(foreground) = foreground.as_mut()
        && let Err(error) = foreground.restore()
    {
        return KernelCapture::without_evidence(KernelConclusion::Observation(error));
    }
    capture
}

#[cfg(unix)]
fn failed_capture_setup(
    child: &mut std::process::Child,
    #[cfg_attr(
        not(all(target_os = "linux", feature = "full")),
        allow(unused_variables)
    )]
    descendant_policy: DescendantPolicy,
    conclusion: KernelConclusion,
) -> KernelCapture {
    #[cfg(all(target_os = "linux", feature = "full"))]
    if let DescendantPolicy::InheritedGroup = descendant_policy {
        return match inherited_group::clean(child, None) {
            Ok(status) => KernelCapture::without_streams(conclusion, status),
            Err(error) => {
                KernelCapture::without_evidence(KernelConclusion::Observation(error.to_string()))
            }
        };
    }
    let status = terminate_group(child, &BTreeSet::new());
    KernelCapture::without_streams(conclusion, status)
}

/// Whether a run takes the caller's terminal.
#[cfg(unix)]
#[derive(Clone, Copy, Eq, PartialEq)]
enum Terminal {
    /// No terminal handling: the child's group is not the foreground group and
    /// its standard error is captured.
    Detached,
    /// The child's group is the controlling terminal's foreground group for the
    /// run, so that a signer can read `/dev/tty`, and its standard error is the
    /// caller's own.
    Foreground,
}

#[cfg(unix)]
static NEXT_TERMINAL_GATE: AtomicU64 = AtomicU64::new(0);

/// A private FIFO that keeps the shell wrapper from execing git until the
/// parent has successfully promoted its process group.
#[cfg(unix)]
struct TerminalGate {
    directory: PathBuf,
    path: PathBuf,
}

#[cfg(unix)]
impl TerminalGate {
    fn new() -> io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;

        let root = std::env::temp_dir();
        let (directory, path) = loop {
            let sequence = NEXT_TERMINAL_GATE.fetch_add(1, Ordering::Relaxed);
            let directory = root.join(format!(
                "ea-terminal-gate-{}-{sequence}",
                std::process::id()
            ));
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&directory) {
                Ok(()) => break (directory.clone(), directory.join("ready")),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        if let Err(error) = nix::unistd::mkfifo(
            &path,
            nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
        ) {
            let _ = std::fs::remove_dir(&directory);
            return Err(io::Error::other(error));
        }
        Ok(Self { directory, path })
    }

    fn release(self) -> io::Result<()> {
        use std::io::Write;
        use std::{os::unix::fs::OpenOptionsExt, time::Duration};

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match File::options()
                .write(true)
                .custom_flags(nix::libc::O_NONBLOCK)
                .open(&self.path)
            {
                Ok(mut writer) => return writer.write_all(b"ready\n"),
                Err(error)
                    if error.raw_os_error() == Some(nix::libc::ENXIO)
                        && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(error) => return Err(error),
            }
        }
    }
}

#[cfg(unix)]
impl Drop for TerminalGate {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(&self.directory);
    }
}

/// The foreground process group of the controlling terminal, taken for a child
/// group and given back to the previous one when dropped.
#[cfg(unix)]
struct ForegroundGroup {
    tty: File,
    previous: nix::unistd::Pid,
    restored: bool,
}

#[cfg(unix)]
impl ForegroundGroup {
    /// Makes the group of the child `child` the foreground group.
    fn acquire(child: u32) -> Result<Self, String> {
        let tty = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .map_err(|error| format!("cannot open controlling terminal: {error}"))?;
        let previous = nix::unistd::tcgetpgrp(&tty)
            .map_err(|error| format!("cannot read terminal foreground group: {error}"))?;
        let raw = i32::try_from(child).map_err(|error| error.to_string())?;
        let group = nix::unistd::Pid::from_raw(raw);
        let mut foreground = Self {
            tty,
            previous,
            restored: false,
        };
        if let Err(error) = Self::set(&foreground.tty, group) {
            let _ = foreground.restore();
            return Err(format!("cannot acquire terminal foreground group: {error}"));
        }
        Ok(foreground)
    }

    fn restore(&mut self) -> Result<(), String> {
        self.restore_with(Self::set)
    }

    fn restore_with(
        &mut self,
        mut set_foreground: impl FnMut(&File, nix::unistd::Pid) -> nix::Result<()>,
    ) -> Result<(), String> {
        if self.restored {
            return Ok(());
        }
        match set_foreground(&self.tty, self.previous) {
            Ok(()) => {
                self.restored = true;
                Ok(())
            }
            Err(first_error) => {
                if set_foreground(&self.tty, self.previous).is_ok() {
                    self.restored = true;
                }
                Err(format!(
                    "cannot restore terminal foreground group: {first_error}"
                ))
            }
        }
    }

    /// `tcsetpgrp` with `SIGTTOU` blocked: a caller outside the foreground group
    /// is otherwise stopped by it.
    fn set(tty: &File, group: nix::unistd::Pid) -> nix::Result<()> {
        use nix::sys::signal::{SigSet, SigmaskHow, Signal, pthread_sigmask};
        let mut blocked = SigSet::empty();
        blocked.add(Signal::SIGTTOU);
        let mut previous_mask = SigSet::empty();
        pthread_sigmask(
            SigmaskHow::SIG_BLOCK,
            Some(&blocked),
            Some(&mut previous_mask),
        )?;
        let result = nix::unistd::tcsetpgrp(tty, group);
        let restored = pthread_sigmask(SigmaskHow::SIG_SETMASK, Some(&previous_mask), None);
        result.and(restored)
    }
}

#[cfg(unix)]
impl Drop for ForegroundGroup {
    fn drop(&mut self) {
        // Retry restoration on every unwind/early-return path. The ordinary
        // path reports an error through `KernelConclusion::Observation`.
        let _ = self.restore();
    }
}

#[cfg(all(test, unix))]
mod foreground_group_tests {
    use std::{cell::Cell, fs::File};

    use ix_trace_rs::trace;
    use nix::{errno::Errno, unistd::Pid};

    use super::ForegroundGroup;

    #[test]
    #[trace("FR-085-AC-13")]
    fn restoration_failure_is_reported_after_a_cleanup_retry() {
        let mut group = ForegroundGroup {
            tty: File::open("/dev/null").expect("null device"),
            previous: Pid::from_raw(1),
            restored: false,
        };
        let attempts = Cell::new(0);
        let result = group.restore_with(|_, _| {
            let attempt = attempts.get() + 1;
            attempts.set(attempt);
            if attempt == 1 {
                Err(Errno::EPERM)
            } else {
                Ok(())
            }
        });
        assert!(result.is_err(), "a failed first restore fails the run");
        assert_eq!(attempts.get(), 2, "cleanup retries restoration once");
        assert!(group.restored, "the retry restored the original group");
    }
}

#[cfg(unix)]
fn supervise_child(
    child: &mut std::process::Child,
    timeout: Duration,
    descendant_policy: DescendantPolicy,
    cancellation: Option<&CancellationToken>,
) -> (KernelConclusion, Option<ExitStatus>) {
    #[cfg(all(target_os = "linux", feature = "full"))]
    if let DescendantPolicy::InheritedGroup = descendant_policy {
        return inherited_group::supervise(child, timeout);
    }
    let started = Instant::now();
    #[cfg(target_os = "linux")]
    let mut tracked_descendants = BTreeSet::new();
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut escaped_descendant = false;
    #[cfg(not(target_os = "linux"))]
    let tracked_descendants = BTreeSet::new();
    loop {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            let status = terminate_group(child, &tracked_descendants);
            return (KernelConclusion::Cancelled, status);
        }
        if let DescendantPolicy::Observed { maximum } = descendant_policy {
            #[cfg(not(target_os = "linux"))]
            {
                let _ = maximum;
                let status = terminate_group(child, &tracked_descendants);
                return (KernelConclusion::ContainmentFailure, status);
            }
            #[cfg(target_os = "linux")]
            {
                let Ok(observation) = inspect_descendants(child.id(), maximum) else {
                    let status = terminate_group(child, &tracked_descendants);
                    return (KernelConclusion::ContainmentFailure, status);
                };
                tracked_descendants.extend(observation.descendants);
                escaped_descendant |= observation.escaped;
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if escaped_descendant {
                    let status = terminate_group(child, &tracked_descendants);
                    return (KernelConclusion::ContainmentFailure, status);
                }
                terminate_process_group(child.id());
                return (KernelConclusion::Terminal(status), Some(status));
            }
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(1)),
            Ok(None) => {
                let status = terminate_group(child, &tracked_descendants);
                return (
                    if escaped_descendant {
                        KernelConclusion::ContainmentFailure
                    } else {
                        KernelConclusion::TimedOut
                    },
                    status,
                );
            }
            Err(error) => {
                let status = terminate_group(child, &tracked_descendants);
                return (KernelConclusion::Observation(error.to_string()), status);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn qualify_captured_process(
    captured: &CapturedProcessOutcome,
    artifact_failed: bool,
) -> ProcessConclusion {
    let Some(evidence) = &captured.evidence else {
        return match captured.conclusion {
            ProcessConclusion::Unavailable => ProcessConclusion::Unavailable,
            _ => ProcessConclusion::Failed(ExecutionFailure::Observation),
        };
    };
    if evidence.stdout.truncated {
        return ProcessConclusion::Failed(ExecutionFailure::StdoutTooLarge);
    }
    if evidence.stderr.truncated {
        return ProcessConclusion::Failed(ExecutionFailure::StderrTooLarge);
    }
    if artifact_failed && matches!(captured.conclusion, ProcessConclusion::Terminal(_)) {
        return ProcessConclusion::Failed(ExecutionFailure::OutputArtifact);
    }
    captured.conclusion
}

#[cfg(target_os = "linux")]
fn terminal_conclusion(status: ExitStatus) -> ProcessConclusion {
    ProcessConclusion::Terminal(status_to_terminal(status))
}

#[cfg(target_os = "linux")]
struct OutputCollector {
    artifacts: Vec<OutputArtifact>,
    remaining: u64,
    directories: usize,
}

#[cfg(target_os = "linux")]
fn open_beneath(root: &File, path: &str, directory: bool) -> Result<File, rustix::io::Errno> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};

    let mut flags = OFlags::RDONLY | OFlags::CLOEXEC;
    if directory {
        flags |= OFlags::DIRECTORY;
    }
    openat2(
        root,
        path,
        flags,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_MAGICLINKS | ResolveFlags::NO_SYMLINKS,
    )
    .map(File::from)
}

/// Snapshots one regular output file within the remaining byte budget, or
/// returns `None` when it cannot be read or exceeds the budget.
#[cfg(target_os = "linux")]
fn snapshot_output(
    file: &mut File,
    collector: &mut OutputCollector,
    cancellation: &CancellationToken,
    label: &str,
) -> Option<(File, u64)> {
    let snapshot = snapshot_reader(file, collector.remaining, cancellation, label).ok()?;
    let length = snapshot.metadata().ok()?.len();
    collector.remaining = collector.remaining.checked_sub(length)?;
    Some((snapshot, length))
}

#[cfg(target_os = "linux")]
fn observe_outputs(
    request: &ProducerExecutionRequest,
    root: &File,
    cancellation: &CancellationToken,
) -> (Vec<OutputArtifact>, bool) {
    let mut collector = OutputCollector {
        artifacts: Vec::new(),
        remaining: request.budget.max_output_bytes,
        directories: 0,
    };
    let failed = observe_fixed_outputs(request, root, cancellation, &mut collector)
        || observe_output_trees(request, root, cancellation, &mut collector);
    let mut artifacts = collector.artifacts;
    if !failed {
        artifacts.sort_by(|left, right| left.role.cmp(&right.role));
    }
    (artifacts, failed)
}

/// Observes every declared fixed output; returns `true` on failure.
#[cfg(target_os = "linux")]
fn observe_fixed_outputs(
    request: &ProducerExecutionRequest,
    root: &File,
    cancellation: &CancellationToken,
    collector: &mut OutputCollector,
) -> bool {
    for output in &request.outputs {
        let mut file = match open_beneath(root, &output.path, false) {
            Ok(file) => file,
            Err(_) if !output.required => continue,
            Err(_) => return true,
        };
        let Ok(metadata) = file.metadata() else {
            return true;
        };
        if !metadata.is_file() {
            return true;
        }
        let Some((snapshot, byte_length)) =
            snapshot_output(&mut file, collector, cancellation, "producer-output")
        else {
            return true;
        };
        collector.artifacts.push(OutputArtifact {
            role: output.role.clone(),
            path: output.path.clone(),
            byte_length,
            snapshot: Arc::new(snapshot),
        });
    }
    false
}

/// Observes every declared output tree; returns `true` on failure.
#[cfg(target_os = "linux")]
fn observe_output_trees(
    request: &ProducerExecutionRequest,
    root: &File,
    cancellation: &CancellationToken,
    collector: &mut OutputCollector,
) -> bool {
    for tree in &request.output_trees {
        let mut pending = vec![tree.path.clone()];
        while let Some(path) = pending.pop() {
            if cancellation.is_cancelled() || collector.directories >= MAX_ARTIFACTS {
                return true;
            }
            collector.directories += 1;
            let directory = match open_beneath(root, &path, true) {
                Ok(directory) => directory,
                Err(rustix::io::Errno::NOENT) if path == tree.path && !tree.required => break,
                Err(_) => return true,
            };
            let Ok(entries) = std::fs::read_dir(descriptor_path(&directory)) else {
                return true;
            };
            let mut children = Vec::new();
            for entry in entries {
                if children.len()
                    + pending.len()
                    + collector.directories
                    + collector.artifacts.len()
                    >= MAX_ARTIFACTS
                {
                    return true;
                }
                let Ok(entry) = entry else {
                    return true;
                };
                let Ok(name) = entry.file_name().into_string() else {
                    return true;
                };
                if validate_relative_normal_path(&name).is_err() {
                    return true;
                }
                children.push(format!("{path}/{name}"));
            }
            children.sort();
            for child in children {
                let Ok(mut file) = open_beneath(root, &child, false) else {
                    return true;
                };
                let Ok(metadata) = file.metadata() else {
                    return true;
                };
                if metadata.is_dir() {
                    pending.push(child);
                    continue;
                }
                if !metadata.is_file()
                    || collector.artifacts.len() >= request.budget.max_output_artifacts
                {
                    return true;
                }
                let Some((snapshot, byte_length)) =
                    snapshot_output(&mut file, collector, cancellation, "producer-output-tree")
                else {
                    return true;
                };
                let Some(relative) = child
                    .strip_prefix(&tree.path)
                    .and_then(|p| p.strip_prefix('/'))
                else {
                    return true;
                };
                collector.artifacts.push(OutputArtifact {
                    role: format!("{}/{relative}", tree.role),
                    path: child,
                    byte_length,
                    snapshot: Arc::new(snapshot),
                });
            }
        }
    }
    false
}

#[cfg(target_os = "linux")]
struct DescendantObservation {
    descendants: BTreeSet<i32>,
    escaped: bool,
}

#[cfg(target_os = "linux")]
fn inspect_descendants(root: u32, maximum: usize) -> Result<DescendantObservation, ()> {
    inspect_descendants_with(root, maximum, |parent| {
        let path = format!("/proc/{parent}/task/{parent}/children");
        std::fs::read_to_string(path)
    })
}

#[cfg(target_os = "linux")]
fn inspect_descendants_with(
    root: u32,
    maximum: usize,
    mut read_children: impl FnMut(i32) -> io::Result<String>,
) -> Result<DescendantObservation, ()> {
    let root_raw = i32::try_from(root).map_err(|_| ())?;
    let Some(root_pid) = rustix::process::Pid::from_raw(root_raw) else {
        return Err(());
    };
    let mut pending = vec![root_raw];
    let mut descendants = BTreeSet::new();
    let mut escaped = false;
    while let Some(parent) = pending.pop() {
        let children = match read_children(parent) {
            Ok(value) => value,
            Err(error) if is_vanished_process_error(&error) && parent != root_raw => continue,
            Err(error) if is_vanished_process_error(&error) => {
                return Ok(DescendantObservation {
                    descendants,
                    escaped,
                });
            }
            Err(_) => return Err(()),
        };
        for child in children.split_whitespace() {
            let Ok(raw) = child.parse::<i32>() else {
                return Err(());
            };
            if !descendants.insert(raw) {
                continue;
            }
            if descendants.len() > maximum {
                return Err(());
            }
            pending.push(raw);
            if let Some(pid) = rustix::process::Pid::from_raw(raw)
                && let Ok(group) = rustix::process::getpgid(Some(pid))
                && group != root_pid
            {
                escaped = true;
            }
        }
    }
    Ok(DescendantObservation {
        descendants,
        escaped,
    })
}

#[cfg(target_os = "linux")]
fn is_vanished_process_error(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || error.raw_os_error() == Some(rustix::io::Errno::SRCH.raw_os_error())
}

#[cfg(all(test, target_os = "linux"))]
mod descendant_inspection_tests {
    use super::inspect_descendants_with;
    use ix_trace_rs::trace;
    use std::collections::BTreeSet;
    use std::io;

    #[test]
    #[trace("FR-019-AC-4")]
    fn tc_125_vanished_process_esrch_is_tolerated_but_other_errors_fail() {
        let root = std::process::id();
        let root_raw = i32::try_from(root).expect("test process ID fits a Linux pid");
        let esrch = rustix::io::Errno::SRCH.raw_os_error();

        let root_result =
            inspect_descendants_with(root, 64, |_| Err(io::Error::from_raw_os_error(esrch)))
                .expect("an ESRCH for the root means its process entry vanished");
        assert!(root_result.descendants.is_empty());
        assert!(!root_result.escaped);

        let child_pid = i32::MAX;
        assert_ne!(child_pid, root_raw);
        let mut read_root = false;
        let descendant_result = inspect_descendants_with(root, 64, |parent| {
            if parent == root_raw {
                read_root = true;
                Ok(format!("{child_pid}\n"))
            } else {
                assert_eq!(parent, child_pid, "only the listed child should be read");
                Err(io::Error::from_raw_os_error(esrch))
            }
        })
        .expect("an ESRCH for a descendant means that process entry vanished");
        assert!(read_root);
        assert_eq!(descendant_result.descendants, BTreeSet::from([child_pid]));
        assert!(!descendant_result.escaped);

        let eacces = rustix::io::Errno::ACCESS.raw_os_error();
        let other_error =
            inspect_descendants_with(root, 64, |_| Err(io::Error::from_raw_os_error(eacces)));
        assert!(
            other_error.is_err(),
            "an unreadable child list is still a containment observation failure"
        );
    }
}

#[cfg(unix)]
fn terminate_group(
    child: &mut std::process::Child,
    descendants: &BTreeSet<i32>,
) -> Option<ExitStatus> {
    terminate_process_group(child.id());
    for raw in descendants {
        if let Some(pid) = rustix::process::Pid::from_raw(*raw) {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
        }
    }
    let _ = child.kill();
    child.wait().ok()
}

#[cfg(target_os = "linux")]
fn status_to_terminal(status: ExitStatus) -> TerminalStatus {
    status.code().map_or_else(
        || TerminalStatus::Signal(status.signal().unwrap_or(0)),
        TerminalStatus::ExitCode,
    )
}

#[cfg(unix)]
fn terminate_process_group(id: u32) {
    let Ok(raw) = i32::try_from(id) else {
        return;
    };
    let Some(group) = rustix::process::Pid::from_raw(raw) else {
        return;
    };
    let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
}

#[cfg(unix)]
fn bounded_reader<R>(
    reader: R,
    maximum: usize,
    stop: Option<Arc<AtomicBool>>,
) -> thread::JoinHandle<io::Result<CapturedBytes>>
where
    R: Read + Send + 'static,
{
    thread::spawn(move || {
        let limit = u64::try_from(maximum).unwrap_or(u64::MAX).saturating_add(1);
        let mut bytes = Vec::new();
        CapturePipeReader { reader, stop }
            .take(limit)
            .read_to_end(&mut bytes)?;
        let truncated = bytes.len() > maximum;
        bytes.truncate(maximum);
        Ok(CapturedBytes { bytes, truncated })
    })
}

#[cfg(unix)]
struct CapturePipeReader<R> {
    reader: R,
    stop: Option<Arc<AtomicBool>>,
}

#[cfg(unix)]
impl<R: Read> Read for CapturePipeReader<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        loop {
            let stopped = self
                .stop
                .as_ref()
                .is_some_and(|stop| stop.load(Ordering::Acquire));
            match self.reader.read(bytes) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if self.stop.is_none() {
                        return Err(error);
                    }
                    if stopped {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "verifier subprocess did not close its capture pipe",
                        ));
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                result => return result,
            }
        }
    }
}

#[cfg(unix)]
fn join_reader(
    handle: thread::JoinHandle<io::Result<CapturedBytes>>,
) -> Result<CapturedBytes, String> {
    handle
        .join()
        .map_err(|_| "reader thread panicked".to_owned())?
        .map_err(|error| error.to_string())
}

#[cfg(unix)]
struct CapturedBytes {
    bytes: Vec<u8>,
    truncated: bool,
}

#[cfg(target_os = "linux")]
fn captured_stream(captured: CapturedBytes) -> CapturedStream {
    CapturedStream {
        bytes: captured.bytes,
        truncated: captured.truncated,
    }
}

/// Unstable package-internal bridge for EA's existing binary-only adapters.
///
/// This API is public only because Cargo builds the package library and binary
/// as separate crates. New external consumers should use [`ProducerExecutor`]
/// and the closed producer-execution protocol instead. No compatibility is
/// promised for anything beneath this namespace.
#[doc(hidden)]
pub mod __private {
    /// Internal argument selecting the macOS confined child bootstrap.
    #[cfg(all(target_os = "macos", feature = "full"))]
    pub const MACOS_EXPORT_CHILD_ARG: &str = "--ea-contained-export-child";

    /// Carries the exact producer environment as inert data through the macOS bootstrap.
    #[cfg(all(target_os = "macos", feature = "full"))]
    pub const MACOS_EXPORT_CHILD_ENV: &str = "EA_MACOS_PRODUCER_ENV";

    #[cfg(feature = "guided-approval")]
    pub use super::git_ref_transaction::GitRefTransaction;

    #[cfg(feature = "full")]
    pub use super::contained::{EndedProcess, adopt_descendants, run_to_end};

    use std::{ffi::OsStr, path::Path, process::ExitStatus, time::Duration};

    use thiserror::Error;

    /// Selects inherited process-group cleanup for an isolated Linux CLI that
    /// owns all its children and runs one bounded tool at a time.
    ///
    /// # Errors
    ///
    /// Refuses if the CLI does not lead its process group or cannot become a
    /// subreaper. Select this only on an explicit invocation contract.
    #[cfg(all(target_os = "linux", feature = "full"))]
    pub fn enable_inherited_process_group() -> std::io::Result<()> {
        super::inherited_group::enable()
    }

    /// Timeout and per-stream capture limits for a legacy host invocation.
    #[derive(Clone, Copy)]
    pub struct ProcessLimits {
        /// Maximum wall-clock duration.
        pub timeout: Duration,
        /// Maximum retained bytes for each output stream.
        pub max_output_bytes: usize,
    }

    /// Terminal result returned to an existing binary adapter.
    pub struct CompletedProcess {
        /// Direct child terminal status.
        pub status: ExitStatus,
        /// Bounded standard output.
        pub stdout: Vec<u8>,
        /// Bounded standard error.
        pub stderr: Vec<u8>,
    }

    /// Process-mechanics failure returned to an existing binary adapter.
    #[derive(Debug, Error)]
    pub enum ProcessError {
        /// The selected child could not be launched on this host.
        #[error("child process is unavailable: {detail}")]
        Unavailable {
            /// Host diagnostic retained for the adapter's existing mapping.
            detail: String,
        },
        /// A configured output pipe was unavailable after launch.
        #[error("child process {stream} pipe is unavailable")]
        PipeUnavailable {
            /// Missing stream name.
            stream: &'static str,
        },
        /// The child could not be observed or reaped.
        #[error("cannot observe child process: {detail}")]
        Observation {
            /// Host diagnostic retained for the adapter's existing mapping.
            detail: String,
        },
        /// The child exceeded its wall-clock limit.
        #[error("child process exceeded the {timeout:?} time limit")]
        TimedOut {
            /// Configured wall-clock limit.
            timeout: Duration,
        },
        /// One captured stream could not be read.
        #[error("cannot read child process {stream}: {detail}")]
        OutputUnreadable {
            /// Unreadable stream name.
            stream: &'static str,
            /// Host diagnostic retained for the adapter's existing mapping.
            detail: String,
        },
        /// One captured stream exceeded its byte limit.
        #[error("child process {stream} exceeded the {limit}-byte limit")]
        OutputTooLarge {
            /// Oversized stream name.
            stream: &'static str,
            /// Configured byte ceiling.
            limit: usize,
        },
    }

    /// Runs an existing binary adapter with inherited environment and no cwd.
    ///
    /// # Errors
    ///
    /// Returns a typed process-mechanics failure while preserving the legacy
    /// adapter contract.
    pub fn run(
        executable: &OsStr,
        arguments: &[&OsStr],
        limits: ProcessLimits,
    ) -> Result<CompletedProcess, ProcessError> {
        run_configured(executable, arguments, None, &[], &[], limits)
    }

    /// How the child's standard input and terminal are set up.
    #[derive(Default)]
    struct Launch {
        /// An already opened file for standard input; the null device when absent.
        stdin: Option<std::fs::File>,
        /// Whether the child takes the terminal's foreground (FR-085).
        foreground: bool,
    }

    /// Runs an existing binary adapter through the shared execution kernel.
    ///
    /// # Errors
    ///
    /// Returns a typed process-mechanics failure while preserving inherited
    /// environment, explicit overrides/removals, and optional cwd.
    pub fn run_configured(
        executable: &OsStr,
        arguments: &[&OsStr],
        current_directory: Option<&Path>,
        environment: &[(&OsStr, &OsStr)],
        removed_environment: &[&OsStr],
        limits: ProcessLimits,
    ) -> Result<CompletedProcess, ProcessError> {
        run_with_stdin(
            executable,
            arguments,
            current_directory,
            environment,
            removed_environment,
            Launch::default(),
            limits,
        )
    }

    /// Like [`run_configured`], with the child's process group made the
    /// foreground group of the caller's controlling terminal for the run and
    /// the previous foreground group restored when the run ends, however it
    /// ends, and with the child's standard error passed through to the caller's
    /// own. The child's standard input stays the null device and its standard
    /// output stays captured. Without a controlling terminal it runs as
    /// [`run_configured`] does, with the caller's standard error.
    ///
    /// # Errors
    ///
    /// Returns a typed process-mechanics failure, as [`run_configured`] does.
    pub fn run_configured_foreground(
        executable: &OsStr,
        arguments: &[&OsStr],
        current_directory: Option<&Path>,
        environment: &[(&OsStr, &OsStr)],
        removed_environment: &[&OsStr],
        limits: ProcessLimits,
    ) -> Result<CompletedProcess, ProcessError> {
        run_with_stdin(
            executable,
            arguments,
            current_directory,
            environment,
            removed_environment,
            Launch {
                stdin: None,
                foreground: true,
            },
            limits,
        )
    }

    /// Like [`run_configured`], with the child's standard input bound to an
    /// already opened file instead of the null device.
    ///
    /// # Errors
    ///
    /// Returns a typed process-mechanics failure, as [`run_configured`] does.
    pub fn run_configured_stdin(
        executable: &OsStr,
        arguments: &[&OsStr],
        current_directory: Option<&Path>,
        environment: &[(&OsStr, &OsStr)],
        removed_environment: &[&OsStr],
        stdin: std::fs::File,
        limits: ProcessLimits,
    ) -> Result<CompletedProcess, ProcessError> {
        run_with_stdin(
            executable,
            arguments,
            current_directory,
            environment,
            removed_environment,
            Launch {
                stdin: Some(stdin),
                foreground: false,
            },
            limits,
        )
    }

    fn run_with_stdin(
        executable: &OsStr,
        arguments: &[&OsStr],
        current_directory: Option<&Path>,
        environment: &[(&OsStr, &OsStr)],
        removed_environment: &[&OsStr],
        launch: Launch,
        limits: ProcessLimits,
    ) -> Result<CompletedProcess, ProcessError> {
        #[cfg(unix)]
        {
            run_unix(
                executable,
                arguments,
                current_directory,
                environment,
                removed_environment,
                launch,
                limits,
            )
        }
        #[cfg(all(windows, feature = "full"))]
        {
            use std::process::{Command, Stdio};

            if launch.foreground {
                return Err(ProcessError::Unavailable {
                    detail: "foreground terminal handoff is unavailable on Windows".to_owned(),
                });
            }
            let mut command = Command::new(executable);
            command.args(arguments).envs(environment.iter().copied());
            if let Some(directory) = current_directory {
                command.current_dir(directory);
            }
            for name in removed_environment {
                command.env_remove(name);
            }
            command.stdin(launch.stdin.map_or_else(Stdio::null, Stdio::from));
            super::windows_host::run(command, limits)
        }
        #[cfg(not(any(unix, all(windows, feature = "full"))))]
        {
            let _ = (
                executable,
                arguments,
                current_directory,
                environment,
                removed_environment,
                launch,
                limits,
            );
            Err(ProcessError::Unavailable {
                detail: "descendant process-group containment is unavailable on this host"
                    .to_owned(),
            })
        }
    }

    #[cfg(unix)]
    fn run_unix(
        executable: &OsStr,
        arguments: &[&OsStr],
        current_directory: Option<&Path>,
        environment: &[(&OsStr, &OsStr)],
        removed_environment: &[&OsStr],
        launch: Launch,
        limits: ProcessLimits,
    ) -> Result<CompletedProcess, ProcessError> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        use super::{
            DescendantPolicy, KernelBudget, KernelCapture, KernelConclusion, Terminal,
            TerminalGate, capture_command,
        };

        let Launch { stdin, foreground } = launch;
        let gate = if foreground {
            Some(
                TerminalGate::new().map_err(|error| ProcessError::Unavailable {
                    detail: format!("cannot create terminal handoff gate: {error}"),
                })?,
            )
        } else {
            None
        };
        let mut command = if let Some(gate) = &gate {
            let mut command = Command::new("/bin/sh");
            command.args([
                OsStr::new("-c"),
                OsStr::new("IFS= read -r _ < \"$1\"; shift; exec \"$@\""),
                OsStr::new("foreground-gate"),
                gate.path.as_os_str(),
                executable,
            ]);
            command.args(arguments);
            command
        } else {
            let mut command = Command::new(executable);
            command.args(arguments);
            command
        };
        if let Some(directory) = current_directory {
            command.current_dir(directory);
        }
        command.envs(environment.iter().copied());
        for name in removed_environment {
            command.env_remove(name);
        }
        let descendant_policy = DescendantPolicy::ProcessGroup;
        #[cfg(all(target_os = "linux", feature = "full"))]
        let descendant_policy = if super::inherited_group::enabled() && !foreground {
            DescendantPolicy::InheritedGroup
        } else {
            descendant_policy
        };
        command
            .stdin(stdin.map_or_else(Stdio::null, Stdio::from))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if matches!(descendant_policy, DescendantPolicy::ProcessGroup) {
            command.process_group(0);
        }
        let KernelCapture {
            conclusion,
            stdout,
            stderr,
            ..
        } = capture_command(
            command,
            KernelBudget {
                timeout: limits.timeout,
                max_stdout_bytes: limits.max_output_bytes,
                max_stderr_bytes: limits.max_output_bytes,
            },
            descendant_policy,
            None,
            if foreground {
                Terminal::Foreground
            } else {
                Terminal::Detached
            },
            gate,
        );
        match conclusion {
            KernelConclusion::Unavailable(detail) => Err(ProcessError::Unavailable { detail }),
            KernelConclusion::PipeUnavailable(stream) => {
                Err(ProcessError::PipeUnavailable { stream })
            }
            KernelConclusion::Observation(detail) => Err(ProcessError::Observation { detail }),
            KernelConclusion::OutputUnreadable { stream, detail } => {
                Err(ProcessError::OutputUnreadable { stream, detail })
            }
            KernelConclusion::TimedOut => Err(ProcessError::TimedOut {
                timeout: limits.timeout,
            }),
            KernelConclusion::ContainmentFailure | KernelConclusion::Cancelled => {
                Err(ProcessError::Observation {
                    detail: "shared execution kernel lost process containment".to_owned(),
                })
            }
            KernelConclusion::Terminal(status) => finish(status, stdout, stderr, limits),
        }
    }

    #[cfg(unix)]
    fn finish(
        status: ExitStatus,
        stdout: Option<super::CapturedBytes>,
        stderr: Option<super::CapturedBytes>,
        limits: ProcessLimits,
    ) -> Result<CompletedProcess, ProcessError> {
        let stdout = stdout.ok_or(ProcessError::OutputUnreadable {
            stream: "stdout",
            detail: "bounded capture was unavailable".to_owned(),
        })?;
        let stderr = stderr.ok_or(ProcessError::OutputUnreadable {
            stream: "stderr",
            detail: "bounded capture was unavailable".to_owned(),
        })?;
        if stdout.truncated {
            return Err(ProcessError::OutputTooLarge {
                stream: "stdout",
                limit: limits.max_output_bytes,
            });
        }
        if stderr.truncated {
            return Err(ProcessError::OutputTooLarge {
                stream: "stderr",
                limit: limits.max_output_bytes,
            });
        }
        Ok(CompletedProcess {
            status,
            stdout: stdout.bytes,
            stderr: stderr.bytes,
        })
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "full")
))]
fn exit_code_accepted(binding: &ExitCodeBinding, code: i32) -> bool {
    match binding {
        ExitCodeBinding::Any => true,
        ExitCodeBinding::Exact(codes) => codes.contains(&code),
    }
}

#[cfg(target_os = "linux")]
fn monotonic_now() -> Instant {
    Instant::now()
}

#[cfg(not(target_os = "linux"))]
fn monotonic_now() -> std::time::Instant {
    std::time::Instant::now()
}

fn elapsed_nanos(started: std::time::Instant) -> u64 {
    u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(target_os = "linux")]
fn read_host_text(path: &str, maximum: u64) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut text = String::new();
    file.take(maximum.checked_add(1)?)
        .read_to_string(&mut text)
        .ok()?;
    (u64::try_from(text.len()).ok()? <= maximum).then_some(text)
}

#[cfg(target_os = "linux")]
fn observe_host_context() -> Option<ObservedHostContext> {
    let kernel_release = read_host_text("/proc/sys/kernel/osrelease", 256)?;
    let cpuinfo = read_host_text("/proc/cpuinfo", 1_048_576)?;
    let status = read_host_text("/proc/self/status", 65_536);
    let logical_cpus = u32::try_from(std::thread::available_parallelism().ok()?.get()).ok()?;
    let meminfo = read_host_text("/proc/meminfo", 65_536)?;
    parse_host_context(
        &kernel_release,
        &cpuinfo,
        status.as_deref(),
        &meminfo,
        logical_cpus,
    )
}

#[cfg(any(test, target_os = "linux"))]
fn parse_host_context(
    kernel_release: &str,
    cpuinfo: &str,
    status: Option<&str>,
    meminfo: &str,
    logical_cpus: u32,
) -> Option<ObservedHostContext> {
    let kernel_release = kernel_release.trim().to_owned();
    let reported_model = cpuinfo
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            matches!(name.trim(), "model name" | "Processor" | "Hardware")
                .then(|| value.trim().to_owned())
        })
        .filter(|value| !value.is_empty());
    let arm_ids_present = cpuinfo.lines().any(|line| {
        line.split_once(':')
            .is_some_and(|(name, _)| name.trim() == "CPU implementer")
    });
    let affinity = if arm_ids_present || reported_model.is_none() {
        Some(parse_cpu_affinity(status?)?)
    } else {
        None
    };
    let (cpu_model, cpu_model_source) = if arm_ids_present || reported_model.is_none() {
        let selected = affinity.as_ref()?;
        (
            arm_cpu_id(cpuinfo, selected)?,
            Some(CpuModelSource::ArmCpuId),
        )
    } else {
        (reported_model?, None)
    };
    let memory_kib = meminfo.lines().find_map(|line| {
        let value = line.strip_prefix("MemTotal:")?;
        value.split_whitespace().next()?.parse::<u64>().ok()
    })?;
    let memory_bytes = memory_kib.checked_mul(1024)?;
    if kernel_release.is_empty()
        || cpu_model.is_empty()
        || cpu_model.len() > 256
        || logical_cpus == 0
        || memory_bytes == 0
    {
        return None;
    }
    Some(ObservedHostContext {
        os: "linux".to_owned(),
        kernel_release,
        architecture: std::env::consts::ARCH.to_owned(),
        cpu_model,
        cpu_model_source,
        logical_cpus,
        memory_bytes,
        runtime_class: "linux-process-group-v1".to_owned(),
    })
}

#[cfg(any(test, target_os = "linux"))]
fn parse_cpu_affinity(status: &str) -> Option<std::collections::BTreeSet<u32>> {
    let allowed = status
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:").map(str::trim))?;
    if allowed.is_empty() || allowed.len() > 4096 {
        return None;
    }
    let mut selected = std::collections::BTreeSet::new();
    for range in allowed.split(',') {
        let mut bounds = range.split('-');
        let first = bounds.next()?.parse::<u32>().ok()?;
        let last = bounds
            .next()
            .map_or(Some(first), |value| value.parse::<u32>().ok())?;
        if bounds.next().is_some() || last < first || last - first > 4096 {
            return None;
        }
        for cpu in first..=last {
            if !selected.insert(cpu) || selected.len() > 4096 {
                return None;
            }
        }
    }
    Some(selected)
}

#[cfg(any(test, target_os = "linux"))]
fn arm_cpu_id(cpuinfo: &str, selected: &std::collections::BTreeSet<u32>) -> Option<String> {
    let mut observed = std::collections::BTreeSet::new();
    let mut common = None;
    for processor in cpuinfo.split("\n\n") {
        let field = |key: &str| {
            processor.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                (name.trim() == key).then(|| value.trim())
            })
        };
        let Some(index) = field("processor") else {
            continue;
        };
        let index = index.parse::<u32>().ok()?;
        if !selected.contains(&index) {
            continue;
        }
        let implementer = field("CPU implementer")?;
        let architecture = field("CPU architecture")?;
        let variant = field("CPU variant")?;
        let part = field("CPU part")?;
        let revision = field("CPU revision")?;
        for value in [implementer, architecture, variant, part, revision] {
            let digits = value.strip_prefix("0x").unwrap_or(value);
            if digits.is_empty()
                || digits.len() > 16
                || !digits.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return None;
            }
        }
        let tuple = format!(
            "arm-cpu-id:implementer={implementer},architecture={architecture},variant={variant},part={part},revision={revision}"
        );
        if common.as_ref().is_some_and(|prior| prior != &tuple) || !observed.insert(index) {
            return None;
        }
        common = Some(tuple);
    }
    if observed != *selected {
        return None;
    }
    common
}

fn prelaunch_result<T>(
    started: std::time::Instant,
    producer: ProducerDescriptor,
    state: ProducerExecutionState<T>,
) -> ProducerExecutionResult<T> {
    let total_nanos = elapsed_nanos(started);
    ProducerExecutionResult {
        protocol: PRODUCER_EXECUTION_RESULT_PROTOCOL,
        producer,
        cancellation_event: None,
        timing: ExecutionTiming {
            preflight_nanos: total_nanos,
            execution_nanos: None,
            total_nanos,
        },
        observed_host: None,
        process: None,
        artifacts: Vec::new(),
        state,
    }
}

fn prelaunch_result_with_cancellation<T>(
    started: std::time::Instant,
    producer: ProducerDescriptor,
    cancellation: CancellationBinding,
) -> ProducerExecutionResult<T> {
    let mut result = prelaunch_result(started, producer, ProducerExecutionState::Cancelled);
    result.cancellation_event = Some(cancellation);
    result
}

#[cfg(test)]
mod host_context_tests {
    use super::{CpuModelSource, parse_host_context};
    use ix_trace_rs::trace;

    const ARM: &str = "processor : 0\nCPU implementer : 0x61\nCPU architecture : 8\nCPU variant : 0x0\nCPU part : 0x000\nCPU revision : 0\n\nprocessor : 1\nCPU implementer : 0x61\nCPU architecture : 8\nCPU variant : 0x0\nCPU part : 0x001\nCPU revision : 0\n\nHardware : Fictional Board\n";
    const MEMORY: &str = "MemTotal: 32768 kB\n";

    #[test]
    #[trace("FR-019-AC-8")]
    fn tc_175_host_context_is_complete_and_records_no_machine_identifier() {
        let cpu = "processor : 0\nmodel name : Fictional CPU\n";
        let first = parse_host_context("6.1.0", cpu, None, MEMORY, 4)
            .expect("complete synthetic host context");
        assert_eq!(first.memory_bytes, 33_554_432);
        assert_eq!(first.cpu_model, "Fictional CPU");
        assert_eq!(first.cpu_model_source, None);
        let serialized = serde_json::to_value(&first).expect("serialize");
        assert!(serialized.get("cpuModelSource").is_none());
        assert!(parse_host_context("6.1.0", cpu, None, "", 4).is_none());
        assert!(parse_host_context("6.1.0", cpu, None, MEMORY, 0).is_none());
    }

    #[test]
    #[trace("FR-019-AC-8")]
    fn tc_175_arm_container_uses_the_exact_cpu_id() {
        let cpu = "processor : 0\nCPU implementer : 0x61\nCPU architecture : 8\nCPU variant : 0x0\nCPU part : 0x000\nCPU revision : 0\n";
        let affinity = "Name:\tfictional\nCpus_allowed_list:\t0\n";
        let first = parse_host_context("6.1.0", cpu, Some(affinity), MEMORY, 4).unwrap();
        let blank_model = format!("Hardware : \n{cpu}");
        assert_eq!(
            parse_host_context("6.1.0", &blank_model, Some(affinity), MEMORY, 4)
                .unwrap()
                .cpu_model,
            first.cpu_model
        );
        assert_eq!(first.cpu_model_source, Some(CpuModelSource::ArmCpuId));
        assert_eq!(
            first.cpu_model,
            "arm-cpu-id:implementer=0x61,architecture=8,variant=0x0,part=0x000,revision=0"
        );
        let serialized = serde_json::to_value(&first).unwrap();
        assert_eq!(serialized["cpuModelSource"], "arm_cpu_id");
        assert!(!serialized.to_string().contains("Cpus_allowed_list"));
    }

    #[test]
    #[trace("FR-019-AC-8")]
    fn tc_175_arm_affinity_selects_the_observed_cpu_class() {
        let observe = |allowed| parse_host_context("6.1.0", ARM, Some(allowed), MEMORY, 1);
        let first = observe("Cpus_allowed_list:\t0\n").unwrap();
        let second = observe("Cpus_allowed_list:\t1\n").unwrap();
        assert_ne!(first.cpu_model, second.cpu_model);
        assert_eq!(second.cpu_model_source, Some(CpuModelSource::ArmCpuId));
        assert!(observe("Cpus_allowed_list:\t0-1\n").is_none());
        assert!(observe("Cpus_allowed_list:\t2\n").is_none());
        assert!(parse_host_context("6.1.0", ARM, None, MEMORY, 1).is_none());
    }

    #[test]
    #[trace("FR-019-AC-8")]
    fn tc_175_arm_host_refuses_missing_or_malformed_inputs() {
        let cpu = "processor : 0\nCPU implementer : 0x61\nCPU architecture : 8\nCPU variant : 0x0\nCPU part : 0x000\nCPU revision : 0\n";
        let affinity = "Cpus_allowed_list:\t0\n";
        assert!(parse_host_context("6.1.0", cpu, None, MEMORY, 4).is_none());
        assert!(
            parse_host_context("6.1.0", cpu, Some("Cpus_allowed_list: 0-x"), MEMORY, 4).is_none()
        );
        assert!(parse_host_context("6.1.0", "processor : 0", Some(affinity), MEMORY, 4).is_none());
        assert!(
            parse_host_context(
                "6.1.0",
                &cpu.replace("0x61", "0xx"),
                Some(affinity),
                MEMORY,
                4
            )
            .is_none()
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run in a provisioned Linux host or container with observable host files"]
    #[trace("FR-019-AC-8")]
    fn tc_175_live_linux_host_observation_is_complete() {
        assert!(super::observe_host_context().is_some());
    }
}

#[cfg(all(feature = "campaign", unix))]
mod campaign_source_projection {
    use super::{BTreeSet, Component, File, InputBinding, MAX_ARTIFACTS, MAX_INPUT_BYTES, Path};
    use crate::campaign::{CampaignError, CampaignSource, OmittedSourceLink, SourceTreeBinding};

    /// Expands an exact Git tree inventory into FR-019 regular-file inputs.
    /// Every listed file is opened beneath the capability root without
    /// following links.
    pub(crate) fn validate_source_tree(
        tree: &SourceTreeBinding,
        source: &CampaignSource,
        root: &str,
    ) -> Result<(Vec<InputBinding>, Vec<OmittedSourceLink>), CampaignError> {
        if tree.repository != source.repository {
            return Err(CampaignError::Binding {
                field: "sourceTree.repository",
            });
        }
        if tree.manifest.is_empty()
            || tree.manifest.len() > 8 * 1024 * 1024
            || !tree.manifest.ends_with(&[0])
        {
            return Err(CampaignError::SourceTree { field: "manifest" });
        }
        let root = Path::new(root);
        if !root.is_absolute() {
            return Err(CampaignError::SourceTree {
                field: "capability root",
            });
        }
        let mut seen = BTreeSet::new();
        let mut inputs = Vec::new();
        let mut omitted_links = Vec::new();
        let mut total = 0_u64;
        for record in tree.manifest[..tree.manifest.len() - 1].split(|byte| *byte == 0) {
            let (mode, path) = parse_source_record(record)?;
            if !seen.insert(path) {
                return Err(CampaignError::Duplicate {
                    kind: "source path",
                    name: path.to_owned(),
                });
            }
            if inputs.len() + omitted_links.len() >= MAX_ARTIFACTS {
                return Err(CampaignError::Limit {
                    field: "source file population",
                });
            }
            if mode == "120000" {
                omitted_links.push(verify_source_link(root, path, &mut total)?);
                continue;
            }
            inputs.push(verify_source_file(
                root,
                path,
                mode == "100755",
                &mut total,
            )?);
        }
        if inputs.is_empty() {
            return Err(CampaignError::NoEntries {
                field: "source tree files",
            });
        }
        Ok((inputs, omitted_links))
    }

    fn parse_source_record(record: &[u8]) -> Result<(&str, &str), CampaignError> {
        let separator =
            record
                .iter()
                .position(|byte| *byte == b'\t')
                .ok_or(CampaignError::SourceTree {
                    field: "manifest record",
                })?;
        let (header, path_with_tab) = record.split_at(separator);
        let header = std::str::from_utf8(header).map_err(|_| CampaignError::SourceTree {
            field: "manifest header",
        })?;
        let mut tokens = header.split(' ');
        let (Some(mode), Some(kind), Some(_object), None) =
            (tokens.next(), tokens.next(), tokens.next(), tokens.next())
        else {
            return Err(CampaignError::SourceTree {
                field: "manifest header",
            });
        };
        if kind != "blob" || !matches!(mode, "100644" | "100755" | "120000") {
            return Err(CampaignError::SourceTree {
                field: "unsupported Git mode",
            });
        }
        let path =
            std::str::from_utf8(&path_with_tab[1..]).map_err(|_| CampaignError::SourceTree {
                field: "source path encoding",
            })?;
        let relative = Path::new(path);
        if path.is_empty()
            || relative.is_absolute()
            || relative
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(CampaignError::SourceTree {
                field: "source path",
            });
        }
        Ok((mode, path))
    }

    fn verify_source_link(
        root: &Path,
        path: &str,
        total: &mut u64,
    ) -> Result<OmittedSourceLink, CampaignError> {
        let (parent, leaf) = source_parent(root, path)?;
        let target = rustix::fs::readlinkat(&parent, leaf, Vec::new()).map_err(|_| {
            CampaignError::SourceTree {
                field: "source link read",
            }
        })?;
        let target = target.to_str().map_err(|_| CampaignError::SourceTree {
            field: "source link encoding",
        })?;
        let length = u64::try_from(target.len()).map_err(|_| CampaignError::Limit {
            field: "source byte population",
        })?;
        *total = total.checked_add(length).ok_or(CampaignError::Limit {
            field: "source byte population",
        })?;
        if *total > MAX_INPUT_BYTES {
            return Err(CampaignError::Limit {
                field: "source byte population",
            });
        }
        Ok(OmittedSourceLink {
            path: path.to_owned(),
        })
    }

    fn verify_source_file(
        root: &Path,
        path: &str,
        executable: bool,
        total: &mut u64,
    ) -> Result<InputBinding, CampaignError> {
        use rustix::fs::{Mode, OFlags, openat};

        let (parent, leaf) = source_parent(root, path)?;
        let descriptor = openat(
            &parent,
            leaf,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| CampaignError::SourceTree {
            field: "source file open",
        })?;
        let file = File::from(descriptor);
        let metadata = file.metadata().map_err(|_| CampaignError::SourceTree {
            field: "source file metadata",
        })?;
        if !metadata.is_file() {
            return Err(CampaignError::SourceTree {
                field: "source file type",
            });
        }
        *total = total
            .checked_add(metadata.len())
            .ok_or(CampaignError::Limit {
                field: "source byte population",
            })?;
        if *total > MAX_INPUT_BYTES {
            return Err(CampaignError::Limit {
                field: "source byte population",
            });
        }
        let role = if executable {
            format!("source-exec/{path}")
        } else {
            format!("source/{path}")
        };
        Ok(InputBinding {
            role,
            path: path.to_owned(),
            executable,
        })
    }

    /// Open every root and parent component relative to a verified directory
    /// descriptor. No path component may be replaced by a symlink between a
    /// separate metadata check and the read of its child.
    fn source_parent<'a>(root: &Path, path: &'a str) -> Result<(File, &'a str), CampaignError> {
        use rustix::fs::{Mode, OFlags, openat};

        if !root.is_absolute() {
            return Err(CampaignError::SourceTree {
                field: "capability root",
            });
        }
        let mut directory = File::open("/").map_err(|_| CampaignError::SourceTree {
            field: "source root open",
        })?;
        let open_directory = |directory: File, name: &std::ffi::OsStr| {
            openat(
                &directory,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map(File::from)
            .map_err(|_| CampaignError::SourceTree {
                field: "source parent directory",
            })
        };
        for component in root.components() {
            match component {
                Component::RootDir => {}
                Component::Normal(name) => directory = open_directory(directory, name)?,
                _ => {
                    return Err(CampaignError::SourceTree {
                        field: "capability root",
                    });
                }
            }
        }
        let (parents, leaf) = path.rsplit_once('/').unwrap_or(("", path));
        for name in parents.split('/').filter(|name| !name.is_empty()) {
            directory = open_directory(directory, std::ffi::OsStr::new(name))?;
        }
        Ok((directory, leaf))
    }
}

#[cfg(all(feature = "campaign", unix))]
pub(crate) use campaign_source_projection::validate_source_tree;

/// Source-tree verification opens every path component relative to a held
/// directory descriptor without following links; there is no such primitive
/// here, so the campaign is refused rather than verified by path.
#[cfg(all(feature = "campaign", not(unix)))]
pub(crate) fn validate_source_tree(
    _tree: &crate::campaign::SourceTreeBinding,
    _source: &crate::campaign::CampaignSource,
    _root: &str,
) -> Result<
    (Vec<InputBinding>, Vec<crate::campaign::OmittedSourceLink>),
    crate::campaign::CampaignError,
> {
    Err(crate::campaign::CampaignError::SourceTreeUnavailable)
}
