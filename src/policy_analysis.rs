// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Symbolic analysis of an authorization policy (FR-115, FR-117).
//!
//! The wire shapes are generated from `typespec/authorization-policy-analysis.tsp`.
//! This module reads the question set, builds each Cedar request, classifies
//! the retained process evidence and writes the result document. It parses no
//! Cedar source and runs nothing; the binary stages files and runs requests.

use std::collections::BTreeSet;

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::generated_schema::{generated_schemas, violation};
use crate::policy_change_impact::{
    ChangeImpact, FROM_POLICIES, TO_POLICIES, binding_is_coherent, steps_are_coherent,
};
use crate::producer_execution::{
    ArgumentBinding, CancellationBinding, ContainmentBinding, ContractBinding, ExecutionBudget,
    ExecutionProcedure, ExitCodeBinding, InputBinding, MAX_STREAM_BYTES,
    PROCESS_EVIDENCE_ADAPTER_KIND, PROCESS_EVIDENCE_PROTOCOL_KIND, PROCESS_EVIDENCE_VERSION,
    PRODUCER_EXECUTION_REQUEST_PROTOCOL, ProcessEvidence, ProducerDescriptor,
    ProducerExecutionRequest, ProducerExecutionState, ResponseBinding, StdinBinding,
    TerminalStatus,
};

/// Protocol identifier of the result document.
pub const RESULT_PROTOCOL: &str = "authorization-policy-analysis-result/v1";
/// Cedar CLI feature that provides the symbolic-analysis primitives.
pub const ANALYSIS_FEATURE: &str = "analyze";
/// Longest stream excerpt a result retains, in bytes.
pub const MAX_EXCERPT_BYTES: usize = 4096;
/// Greatest total size of the files one request stages, in bytes.
pub const MAX_INPUT_BYTES: u64 = 8_388_608;

const SCHEMAS: &[(&str, &str)] = generated_schemas![
    "authorization-policy-analysis":
    "ActionClosedInputs",
    "ActionClosedQuestion",
    "ActionClosedResult",
    "ActionClosedStep",
    "ActionEntityUid",
    "AnalysisText",
    "AnalysisVerdict",
    "AuthorizationPolicyAnalysisResult",
    "AuthorizationPolicyQuestionSet",
    "ChangeImpactBinding",
    "ChangeImpactInputs",
    "ChangeImpactKind",
    "ChangeImpactResult",
    "ChangeImpactStep",
    "Counterexample",
    "EntityTypeName",
    "NeverPermitsInputs",
    "NeverPermitsQuestion",
    "NeverPermitsResult",
    "NeverPermitsStep",
    "PolicyPairInputs",
    "PolicyQuestion",
    "PolicyQuestionResult",
    "PolicySetInputs",
    "QuestionSetStatus",
    "RelativeFilePath",
    "RelativeSchemaPath",
    "ReleaseVersion",
    "RequestEnvironment",
];

/// One request environment: who, which action, on what.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct RequestEnvironment {
    /// Cedar entity type of the principal.
    pub principal_type: String,
    /// Entity UID of the action.
    pub action: String,
    /// Cedar entity type of the resource.
    pub resource_type: String,
}

impl RequestEnvironment {
    /// The one policy whose validation shows that the schema admits this
    /// environment. The question-set schema bounds all three values to plain
    /// names, so none can add policy text.
    #[must_use]
    #[implements("FR-117-AC-10")]
    pub fn guard_policy(&self) -> String {
        format!(
            "permit(principal is {}, action == {}, resource is {});\n",
            self.principal_type, self.action, self.resource_type
        )
    }
}

impl std::fmt::Display for RequestEnvironment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "principal type {}, action {}, resource type {}",
            self.principal_type, self.action, self.resource_type
        )
    }
}

/// Trace ids authored for the change-impact question of one environment.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ChangeImpactBinding {
    /// The environment the trace ids are authored for.
    #[serde(flatten)]
    pub request_env: RequestEnvironment,
    /// The authored trace ids.
    pub trace_ids: Vec<String>,
}

/// One authored question about the application policy.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Question {
    /// Does the application policy permit nothing that another policy describes?
    NeverPermits {
        /// Question id.
        id: String,
        /// Record id of the role in question.
        role_id: String,
        /// Record id of the asset in question.
        asset_id: String,
        /// Permission verb in question.
        verb: String,
        /// Environment to analyze.
        request_env: RequestEnvironment,
        /// Policy file that describes the access that must not be permitted.
        policies2_path: String,
        /// Trace ids authored for this question.
        traces: Vec<String>,
    },
    /// Does the application policy permit nothing in the environment?
    ActionClosed {
        /// Question id.
        id: String,
        /// Environment to analyze.
        request_env: RequestEnvironment,
        /// Trace ids authored for this question.
        traces: Vec<String>,
    },
}

impl Question {
    /// The question id.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::NeverPermits { id, .. } | Self::ActionClosed { id, .. } => id,
        }
    }

    /// The environment to analyze.
    #[must_use]
    pub const fn request_env(&self) -> &RequestEnvironment {
        match self {
            Self::NeverPermits { request_env, .. } | Self::ActionClosed { request_env, .. } => {
                request_env
            }
        }
    }
}

/// Whether the question set asks anything of the application policy.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionSetStatus {
    /// The set holds questions.
    Ready,
    /// The generator selected no question.
    NoWork,
}

/// A decoded `authorization-policy-analysis-question-set/v1` document.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct QuestionSet {
    /// Protocol identifier.
    pub schema: String,
    /// Whether the set holds questions.
    pub status: QuestionSetStatus,
    /// Staged application policy, relative to the question-set file.
    pub policy_path: String,
    /// Staged Cedar schema, relative to the question-set file.
    pub schema_path: String,
    /// Application policy path in its repository.
    pub source_policy_path: String,
    /// Cedar schema path in its repository.
    pub source_schema_path: String,
    /// Every mapped environment, sorted and unique.
    pub environments: Vec<RequestEnvironment>,
    /// Trace ids for change-impact questions, sorted by environment.
    pub change_impact_bindings: Vec<ChangeImpactBinding>,
    /// The questions, in the order the result keeps.
    pub questions: Vec<Question>,
}

/// Why a question-set or result document is refused.
#[derive(Debug, Error)]
pub enum DocumentError {
    /// The bytes are not one JSON document.
    #[error("the document is not readable JSON")]
    Unreadable,
    /// The document does not satisfy its generated schema.
    #[error("the document does not satisfy {schema} at {detail}")]
    Shape {
        /// Name of the generated schema.
        schema: &'static str,
        /// Location and reason.
        detail: String,
    },
    /// Two parts of the document disagree, or an id occurs twice.
    #[error("{field} is inconsistent: {value}")]
    Inconsistent {
        /// The field that carries the value.
        field: &'static str,
        /// The value at fault.
        value: String,
    },
}

fn inconsistent(field: &'static str, value: impl Into<String>) -> DocumentError {
    DocumentError::Inconsistent {
        field,
        value: value.into(),
    }
}

fn decode<T: for<'de> Deserialize<'de>>(
    schema: &'static str,
    bytes: &[u8],
) -> Result<T, DocumentError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| DocumentError::Unreadable)?;
    if let Some(detail) = violation(SCHEMAS, schema, &value) {
        return Err(DocumentError::Shape { schema, detail });
    }
    serde_json::from_value(value).map_err(|error| DocumentError::Shape {
        schema,
        detail: error.to_string(),
    })
}

/// The first value that is not greater than the one before it.
fn first_out_of_order<T: Ord>(values: impl IntoIterator<Item = T>) -> Option<T> {
    let mut previous: Option<T> = None;
    for value in values {
        if previous.as_ref().is_some_and(|earlier| *earlier >= value) {
            return Some(value);
        }
        previous = Some(value);
    }
    None
}

/// The first value that occurs twice.
fn first_duplicate<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut seen = BTreeSet::new();
    values.into_iter().find(|value| !seen.insert(*value))
}

impl QuestionSet {
    /// Reads a document that conforms to the shared closed protocol.
    ///
    /// # Errors
    ///
    /// [`DocumentError`] names the field and value that do not conform.
    #[implements("FR-115-AC-11", "FR-117-AC-8")]
    pub fn parse(bytes: &[u8]) -> Result<Self, DocumentError> {
        let set: Self = decode("AuthorizationPolicyQuestionSet", bytes)?;
        if (set.status == QuestionSetStatus::NoWork) != set.questions.is_empty() {
            return Err(inconsistent("status", "it disagrees with questions"));
        }
        if let Some(id) = first_duplicate(set.questions.iter().map(Question::id)) {
            return Err(inconsistent("questions.id", id));
        }
        if let Some(environment) = first_out_of_order(&set.environments) {
            return Err(inconsistent("environments", environment.to_string()));
        }
        let bindings = &set.change_impact_bindings;
        if let Some(environment) =
            first_out_of_order(bindings.iter().map(|binding| &binding.request_env))
        {
            return Err(inconsistent(
                "change_impact_bindings",
                environment.to_string(),
            ));
        }
        if let Some(id) = bindings
            .iter()
            .find_map(|binding| first_out_of_order(&binding.trace_ids))
        {
            return Err(inconsistent("change_impact_bindings.trace_ids", id));
        }
        Ok(set)
    }
}

/// One `cedar symcc` primitive.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Primitive {
    /// No request is permitted by both policy sets.
    Disjoint,
    /// No request is permitted by the policy set.
    AlwaysDenies,
    /// Both policy sets permit the same requests.
    Equivalent,
    /// Every request the first set permits, the second set permits.
    Implies,
}

impl Primitive {
    /// The Cedar subcommand.
    #[must_use]
    pub const fn subcommand(self) -> &'static str {
        match self {
            Self::Disjoint => "disjoint",
            Self::AlwaysDenies => "always-denies",
            Self::Equivalent => "equivalent",
            Self::Implies => "implies",
        }
    }

    /// The property label Cedar prints before the verdict.
    const fn label(self) -> &'static str {
        match self {
            Self::Disjoint => "Policy sets are disjoint",
            Self::AlwaysDenies => "Policy set always denies",
            Self::Equivalent => "Policy sets are equivalent",
            Self::Implies => "Policy set 1 implies policy set 2",
        }
    }
}

/// The policy files of one symbolic-analysis request, by staged path.
#[derive(Clone, Copy, Debug)]
pub enum PolicyFiles<'a> {
    /// The one set of `always-denies`.
    One(&'a str),
    /// The first and second set of a comparison.
    Two(&'a str, &'a str),
}

impl PolicyFiles<'_> {
    fn inputs(self) -> Vec<(&'static str, String)> {
        match self {
            Self::One(policies) => vec![("policies", policies.to_owned())],
            Self::Two(first, second) => vec![
                ("policies1", first.to_owned()),
                ("policies2", second.to_owned()),
            ],
        }
    }
}

/// The two external programs and the releases the caller states for them.
#[derive(Clone, Debug)]
pub struct Tools {
    /// Absolute path of the Cedar CLI.
    pub cedar: String,
    /// Stated release of the Cedar CLI.
    pub cedar_version: String,
    /// Absolute path of the cvc5 solver.
    pub cvc5: String,
    /// Stated release of cvc5.
    pub cvc5_version: String,
}

/// One of the two external programs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tool {
    /// The Cedar CLI.
    Cedar,
    /// The cvc5 solver.
    Cvc5,
}

impl Tool {
    /// Producer name, also used in diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cedar => "cedar",
            Self::Cvc5 => "cvc5",
        }
    }

    /// The release that the first line of `--version` output names.
    #[must_use]
    pub fn reported_version(self, stdout: &[u8]) -> Option<&str> {
        let line = std::str::from_utf8(stdout).ok()?.lines().next()?;
        let prefix = match self {
            Self::Cedar => "cedar-policy-cli ",
            Self::Cvc5 => "This is cvc5 version ",
        };
        let version = line.strip_prefix(prefix)?.split(' ').next();
        version.filter(|version| !version.is_empty())
    }

    /// The release that a completed `--version` run reported. Without one, the
    /// error stands for the step of every question.
    ///
    /// # Errors
    ///
    /// An `unavailable` observation when the run did not complete or named no
    /// release.
    #[implements("FR-117-AC-9")]
    pub fn established_version<'p, T>(
        self,
        state: &ProducerExecutionState<T>,
        process: Option<&'p ProcessEvidence>,
    ) -> Result<&'p str, Observation> {
        completed_exit(state, process)
            .ok()
            .filter(|code| *code == 0)
            .and(process)
            .and_then(|process| self.reported_version(&process.stdout.bytes))
            .ok_or_else(|| not_run(Verdict::Unavailable, process))
    }
}

fn literal(value: &str) -> ArgumentBinding {
    ArgumentBinding::Literal {
        value: value.to_owned(),
    }
}

fn artifact(role: &str) -> ArgumentBinding {
    ArgumentBinding::InputArtifact {
        role: role.to_owned(),
    }
}

/// The schema format that the file name states.
fn schema_format(path: &str) -> &'static str {
    match path.strip_suffix(".cedarschema.json") {
        Some(_) => "json",
        None => "cedar",
    }
}

/// The path under a capability root at which a schema file is staged.
#[must_use]
pub fn staged_schema_path(source: &str) -> &'static str {
    match schema_format(source) {
        "json" => "inputs/schema.cedarschema.json",
        _ => "inputs/schema.cedarschema",
    }
}

/// Builds the FR-019 requests of one capability root.
#[derive(Clone, Copy, Debug)]
pub struct RequestProfile<'a> {
    /// The programs to run.
    pub tools: &'a Tools,
    /// Absolute private directory that holds the staged inputs and `out/`.
    pub capability_root: &'a str,
}

impl RequestProfile<'_> {
    fn request(
        &self,
        tool: Tool,
        arguments: Vec<ArgumentBinding>,
        inputs: Vec<(&'static str, String)>,
        exit_codes: &[i32],
    ) -> ProducerExecutionRequest {
        let contract = |kind: &str| ContractBinding {
            kind: kind.to_owned(),
            version: "1".to_owned(),
        };
        let process_evidence = |kind: &str| ContractBinding {
            kind: kind.to_owned(),
            version: PROCESS_EVIDENCE_VERSION.to_owned(),
        };
        let (executable, version) = match tool {
            Tool::Cedar => (&self.tools.cedar, &self.tools.cedar_version),
            Tool::Cvc5 => (&self.tools.cvc5, &self.tools.cvc5_version),
        };
        ProducerExecutionRequest {
            protocol: PRODUCER_EXECUTION_REQUEST_PROTOCOL.to_owned(),
            producer: ProducerDescriptor {
                name: tool.name().to_owned(),
                version: version.clone(),
                executable: executable.clone(),
            },
            caller: contract("engineering-assurance.authorization-policy-analysis"),
            procedure: ExecutionProcedure::Direct,
            capability_root: self.capability_root.to_owned(),
            arguments,
            environment: PRIVATE_DIRECTORIES
                .iter()
                .map(|(name, path)| {
                    (
                        (*name).to_owned(),
                        format!("{}/{path}", self.capability_root),
                    )
                })
                .collect(),
            inputs: inputs
                .into_iter()
                .map(|(role, path)| InputBinding {
                    role: role.to_owned(),
                    path,
                    executable: false,
                })
                .collect(),
            stdin: StdinBinding::Null,
            outputs: Vec::new(),
            output_trees: Vec::new(),
            containment: ContainmentBinding::ProcessGroupV1 {
                contract: contract("engineering-assurance.cedar-containment"),
            },
            cancellation: CancellationBinding::Disabled,
            budget: ExecutionBudget {
                timeout_millis: 120_000,
                max_stdout_bytes: 1_048_576,
                max_stderr_bytes: 65_536,
                max_input_bytes: MAX_INPUT_BYTES,
                max_output_artifacts: 0,
                max_output_bytes: 0,
                max_descendants: 1,
                max_concurrency: 1,
            },
            response: ResponseBinding {
                protocol: process_evidence(PROCESS_EVIDENCE_PROTOCOL_KIND),
                adapter: process_evidence(PROCESS_EVIDENCE_ADAPTER_KIND),
                exit_codes: ExitCodeBinding::Exact(exit_codes.iter().copied().collect()),
            },
        }
    }

    /// Asks one program for its release.
    #[must_use]
    #[implements("FR-117-AC-9")]
    pub fn version(&self, tool: Tool) -> ProducerExecutionRequest {
        self.request(tool, vec![literal("--version")], Vec::new(), &[0])
    }

    /// Validates the environment policy staged at `policies`.
    #[must_use]
    #[implements("FR-117-AC-10")]
    pub fn environment_guard(&self, policies: &str, schema: &str) -> ProducerExecutionRequest {
        let arguments = vec![
            literal("validate"),
            literal("--deny-warnings"),
            literal("--policies"),
            artifact("policies"),
            literal("--policy-format"),
            literal("cedar"),
            literal("--schema"),
            artifact("schema"),
            literal("--schema-format"),
            literal(schema_format(schema)),
        ];
        let mut inputs = PolicyFiles::One(policies).inputs();
        inputs.push(("schema", schema.to_owned()));
        self.request(Tool::Cedar, arguments, inputs, &[0, 1, 3])
    }

    /// Asks Cedar for a Cedar-format schema in JSON format, with every type
    /// name resolved.
    #[must_use]
    #[implements("FR-117-AC-1")]
    pub fn schema_translation(&self, schema: &str) -> ProducerExecutionRequest {
        let arguments = vec![
            literal("translate-schema"),
            literal("--direction"),
            literal("cedar-to-json-with-resolved-types"),
            literal("--schema"),
            artifact("schema"),
        ];
        let inputs = vec![("schema", schema.to_owned())];
        let mut request = self.request(Tool::Cedar, arguments, inputs, &[0, 1]);
        // The indented JSON is several times longer than the Cedar text.
        request.budget.max_stdout_bytes = MAX_STREAM_BYTES;
        request
    }

    /// Runs one symbolic-analysis primitive in one environment.
    #[must_use]
    #[implements("FR-117-AC-1", "FR-117-AC-4", "FR-115-AC-13")]
    pub fn symbolic_analysis(
        &self,
        primitive: Primitive,
        environment: &RequestEnvironment,
        policies: PolicyFiles<'_>,
        schema: &str,
    ) -> ProducerExecutionRequest {
        let mut arguments = vec![
            literal("symcc"),
            literal("--cvc5-path"),
            literal(&self.tools.cvc5),
            literal("--principal-type"),
            literal(&environment.principal_type),
            literal("--action"),
            literal(&environment.action),
            literal("--resource-type"),
            literal(&environment.resource_type),
            literal("--schema"),
            artifact("schema"),
            literal("--schema-format"),
            literal(schema_format(schema)),
            literal("--counterexample"),
            literal(primitive.subcommand()),
        ];
        let mut inputs = policies.inputs();
        for (role, _) in &inputs {
            arguments.push(literal(&format!("--{role}")));
            arguments.push(artifact(role));
        }
        inputs.push(("schema", schema.to_owned()));
        self.request(Tool::Cedar, arguments, inputs, &[0, 1, 2])
    }
}

/// The declared environment variables and the directory each one names.
pub const PRIVATE_DIRECTORIES: [(&str, &str); 3] = [
    ("HOME", "out/home"),
    ("XDG_CONFIG_HOME", "out/config"),
    ("TMPDIR", "out/tmp"),
];

/// The closed verdict vocabulary.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Cedar verified the property for conforming requests and entities.
    Holds,
    /// Cedar printed a counterexample.
    DoesNotHold,
    /// Cedar, the solver or the run failed.
    AnalysisFailed,
    /// Cedar exited 0 without exactly one expected verdict.
    UnrecognizedOutput,
    /// A program is missing or has no symbolic analysis.
    Unavailable,
    /// The run reached its time limit.
    TimedOut,
}

/// What one retained process result showed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Observation {
    /// The verdict.
    pub verdict: Verdict,
    /// Exit code of a completed run of the primitive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// The request, context and entities Cedar printed, verbatim.
    pub counterexample: Option<String>,
    /// Start of stdout.
    pub stdout_excerpt: String,
    /// Start of stderr, or of the diagnostic of the guard that decided.
    pub stderr_excerpt: String,
}

/// The first [`MAX_EXCERPT_BYTES`] bytes, cut at a UTF-8 boundary.
fn excerpt(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text[..text.floor_char_boundary(MAX_EXCERPT_BYTES)].to_owned()
}

/// Stderr without terminal control sequences and Cedar's line wrapping.
fn unwrapped(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' && characters.next_if_eq(&'[').is_some() {
            // A control sequence ends at its first byte in `@` to `~`.
            characters.by_ref().find(|end| ('@'..='~').contains(end));
        } else {
            plain.push(character);
        }
    }
    let lines = plain
        .lines()
        .map(str::trim_start)
        .map(|line| line.strip_prefix('│').unwrap_or(line));
    lines
        .flat_map(str::split_ascii_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether the diagnostic says that Cedar has no symbolic analysis or cannot
/// start the solver. The solver path is not matched: Cedar wraps it anywhere.
fn names_a_missing_tool(exit_code: i32, stderr: &[u8]) -> bool {
    let phrase = match exit_code {
        1 => "CVC5 solver not found or failed to start",
        2 => "error: unexpected argument '--cvc5-path' found",
        _ => return false,
    };
    unwrapped(stderr).contains(phrase)
}

/// Whether `witness` is the block Cedar prints after the counterexample marker:
/// a request line, a context line, and an entity list that ends the output.
/// Nothing inside the list is read.
fn is_counterexample(witness: &str) -> bool {
    let Some((request, rest)) = witness.split_once('\n') else {
        return false;
    };
    let Some((context, entities)) = rest.split_once('\n') else {
        return false;
    };
    let request_is_complete = request
        .strip_prefix("principal: ")
        .and_then(|rest| rest.split_once(", action: "))
        .and_then(|(principal, rest)| Some((principal, rest.split_once(", resource: ")?)))
        .is_some_and(|(principal, (action, resource))| {
            !principal.is_empty() && !action.is_empty() && !resource.is_empty()
        });
    let context_is_present = context
        .strip_prefix("context: ")
        .is_some_and(|value| !value.is_empty());
    let body = entities
        .strip_prefix("entities: [\n")
        .and_then(|rest| rest.strip_suffix("\n]\n"));
    request_is_complete
        && context_is_present
        && body
            .is_some_and(|body| !body.trim().is_empty() && body.split('\n').all(|line| line != "]"))
}

/// The whole stdout of `primitive` when the property holds.
fn verified(primitive: Primitive) -> String {
    format!("✓ {}: VERIFIED\n", primitive.label())
}

/// What `primitive` prints before the witness when the property does not hold.
fn refuted(primitive: Primitive) -> String {
    let label = primitive.label();
    format!("✗ {label}: DOES NOT HOLD\n  Counterexample found:\n")
}

/// Reads the exact stdout of a run that exited 0 with an empty stderr.
fn read_verdict(primitive: Primitive, stdout: &[u8]) -> (Verdict, Option<String>) {
    let Ok(stdout) = std::str::from_utf8(stdout) else {
        return (Verdict::UnrecognizedOutput, None);
    };
    if stdout == verified(primitive) {
        return (Verdict::Holds, None);
    }
    match stdout.strip_prefix(&refuted(primitive)) {
        Some(witness) if is_counterexample(witness) => {
            (Verdict::DoesNotHold, Some(witness.to_owned()))
        }
        _ => (Verdict::UnrecognizedOutput, None),
    }
}

/// The exit code of a run that the executor reports as completed.
fn completed_exit<T>(
    state: &ProducerExecutionState<T>,
    process: Option<&ProcessEvidence>,
) -> Result<i32, Verdict> {
    match (state, process.and_then(|process| process.terminal_status)) {
        (ProducerExecutionState::Completed { .. }, Some(TerminalStatus::ExitCode(code))) => {
            Ok(code)
        }
        (ProducerExecutionState::Unavailable, _) => Err(Verdict::Unavailable),
        (ProducerExecutionState::TimedOut, _) => Err(Verdict::TimedOut),
        _ => Err(Verdict::AnalysisFailed),
    }
}

/// Classifies one retained run of `primitive`.
#[implements(
    "FR-115-AC-2",
    "FR-115-AC-3",
    "FR-115-AC-4",
    "FR-115-AC-9",
    "FR-115-AC-10",
    "FR-115-AC-14",
    "FR-117-AC-5"
)]
#[must_use]
pub fn classify<T>(
    primitive: Primitive,
    state: &ProducerExecutionState<T>,
    process: Option<&ProcessEvidence>,
) -> Observation {
    let stdout: &[u8] = process.map_or(&[], |process| &process.stdout.bytes);
    let stderr: &[u8] = process.map_or(&[], |process| &process.stderr.bytes);
    let exit = completed_exit(state, process);
    let (verdict, counterexample) = match exit {
        Err(verdict) => (verdict, None),
        Ok(code) if names_a_missing_tool(code, stderr) => (Verdict::Unavailable, None),
        // Cedar verifies a set with a template by ignoring the template, and
        // says so only on stderr.
        Ok(code) if code != 0 || !stderr.is_empty() => (Verdict::AnalysisFailed, None),
        Ok(_) => read_verdict(primitive, stdout),
    };
    Observation {
        verdict,
        exit_code: exit.ok(),
        counterexample,
        stdout_excerpt: excerpt(stdout),
        stderr_excerpt: excerpt(stderr),
    }
}

/// What a run that precedes the first primitive decided.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Guard {
    /// The primitives that depend on it may run.
    Admitted,
    /// Cedar would verify the question vacuously, or did not accept its
    /// environment.
    Refused,
    /// The guard itself did not finish; this stands for the question's step.
    Undecided(Observation),
}

/// The start of what a guard printed: its stderr, or its stdout when stderr is
/// empty, because `cedar validate` reports on stdout.
#[must_use]
pub fn diagnostic(process: Option<&ProcessEvidence>) -> String {
    process.map_or_else(String::new, |process| {
        excerpt(if process.stderr.bytes.is_empty() {
            &process.stdout.bytes
        } else {
            &process.stderr.bytes
        })
    })
}

/// The step of a primitive that did not run, because `process` came first.
fn not_run(verdict: Verdict, process: Option<&ProcessEvidence>) -> Observation {
    Observation {
        verdict,
        exit_code: None,
        counterexample: None,
        stdout_excerpt: String::new(),
        stderr_excerpt: diagnostic(process),
    }
}

/// Reads a run of [`RequestProfile::environment_guard`]. Exit 3 means that Cedar
/// reported an error or any warning; it does not say which.
#[implements("FR-117-AC-10")]
#[must_use]
pub fn environment_guard<T>(
    state: &ProducerExecutionState<T>,
    process: Option<&ProcessEvidence>,
) -> Guard {
    match completed_exit(state, process) {
        Ok(0) => Guard::Admitted,
        Ok(3) => Guard::Refused,
        Ok(_) => Guard::Undecided(not_run(Verdict::AnalysisFailed, process)),
        Err(verdict) => Guard::Undecided(not_run(verdict, process)),
    }
}

/// The schema that a run of [`RequestProfile::schema_translation`] printed.
/// Without one, the error stands for the step of every question.
///
/// # Errors
///
/// An observation with the failure category of the run. When the output was cut
/// off, it names the limit and not the part of the schema that was printed.
#[implements("FR-116-AC-15")]
pub fn translated_schema<'p, T>(
    state: &ProducerExecutionState<T>,
    process: Option<&'p ProcessEvidence>,
) -> Result<&'p [u8], Observation> {
    if process.is_some_and(|process| process.stdout.truncated) {
        return Err(not_analysed(&format!(
            "the schema that Cedar translated to JSON is larger than {MAX_STREAM_BYTES} bytes"
        )));
    }
    match (completed_exit(state, process), process) {
        (Ok(0), Some(process)) => Ok(&process.stdout.bytes),
        (Ok(_), _) => Err(not_run(Verdict::AnalysisFailed, process)),
        (Err(verdict), _) => Err(not_run(verdict, process)),
    }
}

/// The step of a primitive that did not run for the reason that `diagnostic`
/// gives.
#[must_use]
pub fn not_analysed(diagnostic: &str) -> Observation {
    Observation {
        stderr_excerpt: excerpt(diagnostic.as_bytes()),
        ..not_run(Verdict::AnalysisFailed, None)
    }
}

/// Reads an `always-denies` run on the policy of a `never_permits` question.
#[implements("FR-117-AC-11")]
#[must_use]
pub fn question_guard<T>(
    state: &ProducerExecutionState<T>,
    process: Option<&ProcessEvidence>,
) -> Guard {
    match classify(Primitive::AlwaysDenies, state, process).verdict {
        Verdict::DoesNotHold => Guard::Admitted,
        Verdict::Holds => Guard::Refused,
        verdict => Guard::Undecided(not_run(verdict, process)),
    }
}

/// Input names of one step.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StepInputs {
    /// A comparison of two policy sets.
    Pair {
        /// The first policy set.
        policies1_path: String,
        /// The second policy set.
        policies2_path: String,
        /// The Cedar schema.
        schema_path: String,
    },
    /// An analysis of one policy set.
    Set {
        /// The policy set.
        policies_path: String,
        /// The Cedar schema.
        schema_path: String,
    },
}

/// One primitive and what its run showed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StepResult {
    /// Stable caller step id.
    pub id: String,
    /// The primitive.
    pub primitive: Primitive,
    /// Names of the files it read.
    pub inputs: StepInputs,
    /// What its run showed.
    #[serde(flatten)]
    pub observation: Observation,
}

/// Input names of one question.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum QuestionInputs {
    /// Inputs of a `change_impact` question.
    ChangeImpact {
        /// The application policy path in the repository.
        source_policy_path: String,
        /// The Cedar schema path in the repository.
        source_schema_path: String,
        /// Staged policy of the earlier revision.
        from_policy_path: String,
        /// Staged policy of the later revision.
        to_policy_path: String,
        /// Staged Cedar schema.
        schema_path: String,
        /// The earlier revision as the caller wrote it.
        from: String,
        /// The later revision as the caller wrote it.
        to: String,
    },
    /// Inputs of a `never_permits` question.
    NeverPermits {
        /// The application policy.
        policy_path: String,
        /// The Cedar schema.
        schema_path: String,
        /// The policy that describes the access that must not be permitted.
        policies2_path: String,
    },
    /// Inputs of an `action_closed` question.
    ActionClosed {
        /// The application policy.
        policy_path: String,
        /// The Cedar schema.
        schema_path: String,
    },
}

/// The kind of a question in a result document.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// The application policy permits nothing that another policy describes.
    NeverPermits,
    /// The application policy permits nothing in the environment.
    ActionClosed,
    /// The application policy did not widen between two revisions.
    ChangeImpact,
}

/// One question and its verdict.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct QuestionResult {
    /// Question id.
    pub id: String,
    /// Question kind.
    pub kind: QuestionKind,
    /// The analyzed environment.
    pub request_env: RequestEnvironment,
    /// Names of the files the question is about.
    pub inputs: QuestionInputs,
    /// The verdict of the question.
    pub verdict: Verdict,
    /// How access changed, when the steps of a change-impact question show it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_impact: Option<ChangeImpact>,
    /// The steps in the order they ran.
    pub steps: Vec<StepResult>,
    /// Trace ids authored for this question.
    pub traces: Vec<String>,
    /// Absent for an ordinary question. For a change-impact question, the
    /// binding that supplied `traces`, or null when none is authored.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub trace_binding: Option<Option<ChangeImpactBinding>>,
}

/// Tells a field that is present and null from an absent one.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

impl QuestionResult {
    /// The result of an ordinary question, from the one run that answers it.
    #[must_use]
    #[implements("FR-115-AC-6", "FR-115-AC-13")]
    pub fn ordinary(set: &QuestionSet, question: &Question, observation: Observation) -> Self {
        let (policy_path, schema_path) = (set.policy_path.clone(), set.schema_path.clone());
        let (kind, policies2, inputs, traces) = match question {
            Question::NeverPermits {
                policies2_path,
                traces,
                ..
            } => (
                QuestionKind::NeverPermits,
                Some(policies2_path),
                QuestionInputs::NeverPermits {
                    policy_path,
                    schema_path,
                    policies2_path: policies2_path.clone(),
                },
                traces,
            ),
            Question::ActionClosed { traces, .. } => (
                QuestionKind::ActionClosed,
                None,
                QuestionInputs::ActionClosed {
                    policy_path,
                    schema_path,
                },
                traces,
            ),
        };
        let (primitive, step_inputs) = ordinary_step(&set.policy_path, &set.schema_path, policies2);
        Self {
            id: question.id().to_owned(),
            kind,
            request_env: question.request_env().clone(),
            inputs,
            verdict: observation.verdict,
            change_impact: None,
            steps: vec![StepResult {
                id: format!("{}:run", question.id()),
                primitive,
                inputs: step_inputs,
                observation,
            }],
            traces: traces.clone(),
            trace_binding: None,
        }
    }

    /// Whether the fields of this question agree with each other.
    #[implements("FR-115-AC-6", "FR-115-AC-12")]
    fn is_coherent(&self) -> bool {
        let steps = match (self.kind, &self.inputs) {
            (
                QuestionKind::NeverPermits,
                QuestionInputs::NeverPermits {
                    policy_path,
                    schema_path,
                    policies2_path,
                },
            ) => self.runs_once(ordinary_step(
                policy_path,
                schema_path,
                Some(policies2_path),
            )),
            (
                QuestionKind::ActionClosed,
                QuestionInputs::ActionClosed {
                    policy_path,
                    schema_path,
                },
            ) => self.runs_once(ordinary_step(policy_path, schema_path, None)),
            (
                QuestionKind::ChangeImpact,
                QuestionInputs::ChangeImpact {
                    from_policy_path,
                    to_policy_path,
                    schema_path,
                    ..
                },
            ) => {
                from_policy_path == FROM_POLICIES
                    && to_policy_path == TO_POLICIES
                    && steps_are_coherent(self, schema_path)
                    && self
                        .trace_binding
                        .as_ref()
                        .is_some_and(|binding| binding_is_coherent(self, binding.as_ref()))
            }
            _ => false,
        };
        steps
            && self
                .steps
                .iter()
                .all(|step| step.observation.is_shown_by(step.primitive))
    }

    /// Whether an ordinary question has exactly its one step and its verdict.
    fn runs_once(&self, (primitive, inputs): (Primitive, StepInputs)) -> bool {
        let [step] = self.steps.as_slice() else {
            return false;
        };
        step.id == format!("{}:run", self.id)
            && step.primitive == primitive
            && step.inputs == inputs
            && step.observation.verdict == self.verdict
            && self.change_impact.is_none()
            && self.trace_binding.is_none()
    }
}

/// The primitive and input names that answer an ordinary question.
fn ordinary_step(
    policy_path: &str,
    schema_path: &str,
    policies2_path: Option<&String>,
) -> (Primitive, StepInputs) {
    let schema_path = schema_path.to_owned();
    match policies2_path {
        Some(policies2_path) => (
            Primitive::Disjoint,
            StepInputs::Pair {
                policies1_path: policy_path.to_owned(),
                policies2_path: policies2_path.clone(),
                schema_path,
            },
        ),
        None => (
            Primitive::AlwaysDenies,
            StepInputs::Set {
                policies_path: policy_path.to_owned(),
                schema_path,
            },
        ),
    }
}

impl Observation {
    /// Whether the evidence shows a `holds` or `does_not_hold` verdict of
    /// `primitive`, and no other verdict has a counterexample.
    #[implements("FR-115-AC-17")]
    fn is_shown_by(&self, primitive: Primitive) -> bool {
        let clean_exit = self.exit_code == Some(0) && self.stderr_excerpt.is_empty();
        match (self.verdict, &self.counterexample) {
            (Verdict::Holds, None) => clean_exit && self.stdout_excerpt == verified(primitive),
            (Verdict::DoesNotHold, Some(witness)) => {
                let stdout = format!("{}{witness}", refuted(primitive));
                clean_exit
                    && is_counterexample(witness)
                    && self.stdout_excerpt == excerpt(stdout.as_bytes())
            }
            (Verdict::Holds | Verdict::DoesNotHold, _) => false,
            (_, counterexample) => counterexample.is_none(),
        }
    }
}

/// An `authorization-policy-analysis-result/v1` document.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AnalysisResult {
    /// Protocol identifier.
    pub schema: String,
    /// Release of the Cedar CLI.
    pub cedar_version: String,
    /// Cedar CLI feature that ran the analysis.
    pub analysis_feature: String,
    /// Release of cvc5.
    pub cvc5_version: String,
    /// One result for each question, in question-set order.
    pub questions: Vec<QuestionResult>,
}

impl AnalysisResult {
    /// The document for one run of the question set.
    #[must_use]
    pub fn new(tools: &Tools, questions: Vec<QuestionResult>) -> Self {
        Self {
            schema: RESULT_PROTOCOL.to_owned(),
            cedar_version: tools.cedar_version.clone(),
            analysis_feature: ANALYSIS_FEATURE.to_owned(),
            cvc5_version: tools.cvc5_version.clone(),
            questions,
        }
    }

    fn check(&self) -> Result<(), DocumentError> {
        let questions = self.questions.iter();
        if let Some(id) = first_duplicate(questions.clone().map(|question| question.id.as_str())) {
            return Err(inconsistent("questions.id", id));
        }
        let steps = questions.clone().flat_map(|question| &question.steps);
        if let Some(id) = first_duplicate(steps.map(|step| step.id.as_str())) {
            return Err(inconsistent("steps.id", id));
        }
        for question in questions {
            if !question.is_coherent() {
                return Err(inconsistent("questions", question.id.as_str()));
            }
        }
        Ok(())
    }

    /// Reads a document and checks what its schema cannot express.
    ///
    /// # Errors
    ///
    /// [`DocumentError`] names the field and value that do not conform.
    #[implements("FR-115-AC-11")]
    pub fn parse(bytes: &[u8]) -> Result<Self, DocumentError> {
        let result: Self = decode("AuthorizationPolicyAnalysisResult", bytes)?;
        result.check()?;
        Ok(result)
    }

    /// The document bytes: one JSON line, with the same bytes for the same value.
    ///
    /// # Errors
    ///
    /// [`DocumentError`] when a question contradicts its own steps or a value
    /// does not satisfy the generated schema.
    #[implements("FR-115-AC-1", "FR-115-AC-5")]
    pub fn encode(&self) -> Result<Vec<u8>, DocumentError> {
        self.check()?;
        let schema = "AuthorizationPolicyAnalysisResult";
        let shape = |detail| DocumentError::Shape { schema, detail };
        let value = serde_json::to_value(self).map_err(|error| shape(error.to_string()))?;
        if let Some(detail) = violation(SCHEMAS, schema, &value) {
            return Err(shape(detail));
        }
        let mut bytes = serde_json::to_vec(self).map_err(|error| shape(error.to_string()))?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}
