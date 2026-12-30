// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Rust host adapter for the release qualification evidence boundary.
//!
//! It owns bounded Quire invocation, typed coverage decoding, and the
//! governing tool versions handed to the agent-evals provider. The
//! evaluation-report adapter remains the sole owner of report and transcript
//! decoding.

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::{OsStr, OsString},
    fmt, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use engineering_assurance::evidence::VersionIdentity;
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::process_host::{self, ProcessError, ProcessLimits};

const COVERAGE_TIMEOUT: Duration = Duration::from_secs(60);
const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
#[derive(Debug, Error)]
pub(crate) enum IntegrationEvidenceError {
    #[error("integration-evidence repository root is invalid")]
    RootInvalid,
    #[error("quire coverage process is unavailable")]
    QuireUnavailable,
    #[error("quire coverage did not terminate before its time limit")]
    QuireTimedOut,
    #[error("quire coverage output exceeded its byte limit")]
    QuireOutputTooLarge,
    #[error("quire coverage process could not be observed")]
    QuireObservationFailed,
    #[error("quire coverage exited unsuccessfully")]
    QuireFailed,
    #[error("a repository to try Quire on could not be written")]
    ProbeUnavailable,
    #[error("quire coverage returned a document that could not be decoded: {0}")]
    CoverageUnparseable(String),
    #[error("{0}")]
    CoverageRefused(CoverageRefusals),
    #[error("governing version document is unavailable or invalid")]
    GoverningVersionInvalid,
    #[error("governing executable is unavailable or invalid")]
    GoverningExecutableInvalid,
    #[error("governing runtime package is unavailable or invalid")]
    GoverningRuntimeInvalid,
}

impl IntegrationEvidenceError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::RootInvalid => "integration_evidence_root_invalid",
            Self::QuireUnavailable => "integration_evidence_quire_unavailable",
            Self::QuireTimedOut => "integration_evidence_quire_timed_out",
            Self::QuireOutputTooLarge => "integration_evidence_quire_output_too_large",
            Self::QuireObservationFailed => "integration_evidence_quire_observation_failed",
            Self::QuireFailed => "integration_evidence_quire_failed",
            Self::ProbeUnavailable => "integration_evidence_probe_unavailable",
            Self::CoverageUnparseable(_) => "integration_evidence_coverage_unparseable",
            Self::CoverageRefused(refusals) => refusals.code(),
            Self::GoverningVersionInvalid => "integration_evidence_governing_version_invalid",
            Self::GoverningExecutableInvalid => "integration_evidence_governing_executable_invalid",
            Self::GoverningRuntimeInvalid => "integration_evidence_governing_runtime_invalid",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct IntegrationEvidence {
    /// The files that Quire could not read and that name no requirement.
    pub(crate) unread_sources: Vec<String>,
}

/// One failing coverage condition, with its own code and the authored
/// locations that caused it.
///
/// The shared error envelope carries a single `code`, so a refusal set reports
/// the first condition in declaration order as the result code while every
/// condition still appears, named, in the message. Collapsing them into one
/// code is what made a repository gap indistinguishable from a coverage-tool
/// malfunction (FR-017-AC-10).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CoverageRefusal {
    code: &'static str,
    detail: String,
}

impl fmt::Display for CoverageRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.detail)
    }
}

/// Every failing coverage condition, in fixed severity order and never empty.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CoverageRefusals(Vec<CoverageRefusal>);

impl CoverageRefusals {
    fn code(&self) -> &'static str {
        self.0
            .first()
            .map_or("integration_evidence_coverage_refused", |refusal| {
                refusal.code
            })
    }
}

impl fmt::Display for CoverageRefusals {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "integration-evidence refused the repository coverage"
        )?;
        for refusal in &self.0 {
            write!(formatter, "\n{refusal}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct CoverageDocument {
    totals: CoverageTotals,
    #[serde(default)]
    unbacked_rows: Vec<CoverageReference>,
    #[serde(default)]
    status_lies: Vec<CoverageReference>,
    #[serde(default)]
    untracked_symbols: Vec<CoverageReference>,
    #[serde(default)]
    diagnostics: Vec<CoverageDiagnostic>,
    #[serde(default)]
    unread_documents: Vec<UnreadInput>,
    #[serde(default)]
    unread_sources: Vec<UnreadInput>,
    #[serde(default)]
    minted_targets: Vec<MintedTarget>,
}

/// An id that a requirement document gives.
#[derive(Debug, Default, Deserialize)]
struct MintedTarget {
    #[serde(default)]
    id: String,
}

/// A document or source file that Quire left out of its counts.
#[derive(Debug, Default, Deserialize)]
struct UnreadInput {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

impl UnreadInput {
    fn locate(&self) -> String {
        let place = self.path.as_deref().unwrap_or("<unlocated>");
        let reason = self.reason.as_deref().unwrap_or("<unnamed reason>");
        match self.message.as_deref() {
            Some(message) => format!("{place} {reason}: {message}"),
            None => format!("{place} {reason}"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct CoverageTotals {
    backed: usize,
    total: usize,
}

/// One offending coverage row.
///
/// Quire authors `document`, `row_id`, `line`, `path`, `symbol`, and
/// `trace_id` on its findings; decoding only `path` is what left the host
/// unable to name a single offending row (FR-017-AC-10).
#[derive(Clone, Debug, Default, Deserialize)]
struct CoverageReference {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    document: Option<String>,
    #[serde(default)]
    row_id: Option<String>,
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    trace_id: Option<String>,
    #[serde(default)]
    line: Option<u64>,
}

impl CoverageReference {
    /// `document:line row_id -> trace_id`, using whichever locators the
    /// finding carries. An error about files must say where in those files the
    /// error is, so a finding with no locator at all still names itself.
    fn locate(&self) -> String {
        let where_ = self.document.as_deref().or(self.path.as_deref());
        let mut rendered = match (where_, self.line) {
            (Some(place), Some(line)) => format!("{place}:{line}"),
            (Some(place), None) => place.to_owned(),
            (None, Some(line)) => format!("<unlocated>:{line}"),
            (None, None) => "<unlocated>".to_owned(),
        };
        if let Some(subject) = self.row_id.as_deref().or(self.symbol.as_deref()) {
            rendered.push(' ');
            rendered.push_str(subject);
        }
        if let Some(trace_id) = self.trace_id.as_deref() {
            rendered.push_str(" -> ");
            rendered.push_str(trace_id);
        }
        rendered
    }
}

impl CoverageDiagnostic {
    fn locate(&self) -> String {
        let reason = self.reason.as_deref().unwrap_or("<unnamed reason>");
        let place = match (self.path.as_deref(), self.line) {
            (Some(path), Some(line)) => format!("{path}:{line}"),
            (Some(path), None) => path.to_owned(),
            (None, _) => "<unlocated>".to_owned(),
        };
        match self.declaration.as_deref() {
            Some(declaration) => format!("{place} {reason} (declaration `{declaration}`)"),
            None => format!("{place} {reason}"),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct CoverageDiagnostic {
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    line: Option<u64>,
    #[serde(default)]
    declaration: Option<String>,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VersionDocument {
    version: String,
}

#[derive(Serialize)]
pub(crate) struct AgentEvalsSnapshot {
    host: VersionIdentity,
    governing: AgentEvalsGoverning,
    workflows: BTreeMap<String, VersionIdentity>,
}

#[derive(Serialize)]
struct AgentEvalsGoverning {
    module: VersionIdentity,
    plugin: VersionIdentity,
    skill: VersionIdentity,
    quire: VersionIdentity,
    quoin: VersionIdentity,
    ix_flow: VersionIdentity,
    schema: VersionIdentity,
    producer: VersionIdentity,
}

pub(crate) fn agent_evals_snapshot(
    root: &Path,
    agent: &str,
) -> Result<AgentEvalsSnapshot, IntegrationEvidenceError> {
    let root = canonical_root(root)?;
    let path = selected_path(&root);
    let module_version = yaml_version(&root.join("engineering_assurance/manifest.yaml"))?;
    let plugin_version = json_version(&root.join(".codex-plugin/plugin.json"))?;
    let mut workflows = BTreeMap::new();
    for name in ["assurance-intake", "architecture-evaluation"] {
        let definition = root
            .join("engineering_assurance/skills/assurance-onboarding/workflows")
            .join(name)
            .join("def.yaml");
        workflows.insert(
            name.to_owned(),
            version_identity(name, yaml_version(&definition)?),
        );
    }
    Ok(AgentEvalsSnapshot {
        host: executable_identity(agent, &path)?,
        governing: AgentEvalsGoverning {
            module: version_identity("engineering-assurance", module_version),
            plugin: version_identity("engineering-assurance-plugin", plugin_version.clone()),
            skill: version_identity("assurance-onboarding", plugin_version),
            quire: executable_identity("quire", &path)?,
            quoin: executable_identity("quoin", &path)?,
            ix_flow: runtime_identity("ix-flow", &path)?,
            schema: version_identity(
                "evaluation-result-contract",
                "evaluation-result-v1".to_owned(),
            ),
            producer: runtime_identity("cli-evals", &path)?,
        },
        workflows,
    })
}

pub(crate) fn traceability(
    root: &Path,
    quire: &OsStr,
) -> Result<IntegrationEvidence, IntegrationEvidenceError> {
    let root = canonical_root(root)?;
    let mut coverage = run_coverage(&root, None, quire)?;
    let families = id_families(&coverage.minted_targets);
    let (unread, harmless) = (coverage.unread_sources.drain(..))
        .partition(|unread| can_hold_a_test(unread, &root, &families));
    coverage.unread_sources = unread;
    validate_coverage(&coverage, &untold(quire)?, &root)?;
    Ok(IntegrationEvidence {
        unread_sources: harmless.iter().map(UnreadInput::locate).collect(),
    })
}

/// The letters that the ids of the requirements begin with, in small letters.
/// `FR-002-AC-1` gives `fr`.
fn id_families(minted: &[MintedTarget]) -> BTreeSet<String> {
    (minted.iter())
        .map(|target| {
            let letters = target.id.chars().take_while(|sign| sign.is_alphabetic());
            letters.flat_map(char::to_lowercase).collect::<String>()
        })
        .filter(|family| !family.is_empty())
        .collect()
}

/// Whether a file that Quire could not read can be the test of a requirement:
/// a test names its requirement, so the file holds such an id, or nobody can
/// look. The text is read without zero bytes, for a file in UTF-16.
#[implements("FR-017-AC-18")]
fn can_hold_a_test(unread: &UnreadInput, root: &Path, families: &BTreeSet<String>) -> bool {
    let Some(bytes) = (unread.path.as_ref())
        .filter(|path| is_local_diagnostic(path, root))
        .filter(|_| !families.is_empty())
        .and_then(|path| fs::read(root.join(path)).ok())
    else {
        return true;
    };
    let text: Vec<u8> = bytes.into_iter().filter(|byte| *byte != 0).collect();
    names_an_id(&text, families)
}

/// Whether `text` holds an id of one of the families, such as `FR-002` or
/// `fr_002`, one with more capitals before it, such as `NFR-002`, or the id of a
/// criterion of any kind, such as `NFR-001-AC-1`: the documents need not give the
/// requirement that a test names.
fn names_an_id(text: &[u8], families: &BTreeSet<String>) -> bool {
    let is_sign = |at: usize| (text.get(at)).is_some_and(|sign| b"-_.".contains(sign));
    // The end of the run of letters or of digits that begins at `from`.
    let end_of = |from: usize, is_in: fn(&u8) -> bool| {
        from + text[from.min(text.len())..]
            .iter()
            .take_while(|sign| is_in(sign))
            .count()
    };
    let mut start = 0;
    while start < text.len() {
        let end = end_of(start, u8::is_ascii_alphabetic);
        let is_after_digit = (start.checked_sub(1)).is_some_and(|at| text[at].is_ascii_digit());
        let digits = end + usize::from(is_sign(end));
        let after = end_of(digits, u8::is_ascii_digit);
        if end == start || after == digits || is_after_digit {
            start = end.max(start + 1);
            continue;
        }
        let word = &text[start..end];
        let small = word.to_ascii_lowercase();
        let is_family = families.iter().any(|family| {
            let family = family.as_bytes();
            small == family
                || (word.iter().all(u8::is_ascii_uppercase)
                    && small.ends_with(family)
                    && small.len() <= family.len() + 2)
        });
        let letters = after + 1;
        let number = end_of(letters, u8::is_ascii_alphabetic);
        let is_criterion = word.len() > 1
            && is_sign(end)
            && is_sign(after)
            && number > letters
            && is_sign(number)
            && text.get(number + 1).is_some_and(u8::is_ascii_digit);
        if is_family || is_criterion {
            return true;
        }
        start = after;
    }
    false
}

/// A module and four requirements with three faults: `empty.md` states no
/// criterion, `again.md` has the id of `one.md`, and `other.md` gives a
/// criterion of `one.md` other words.
const PROBE_MODULE: &str = "name: coverage-probe
version: 0.1.0
artifact_types:
- name: ProbeRequirement
  defaults:
    id_pattern: PROBE-{next:03d}
traceability:
  trace_targets:
  - name: probe-criterion
    archetype: ProbeRequirement
    section: Probe Criteria
    id_column: ID
  obligations:
  - name: probe-criterion
    target: probe-criterion
    statement_column: Criteria
    method_column: Verification
";
const PROBE: [(&str, &str, &str); 4] = [
    (
        "again.md",
        "PROBE-001",
        "| PROBE-001-AC-2 | It starts. | Test |\n",
    ),
    ("empty.md", "PROBE-002", ""),
    (
        "one.md",
        "PROBE-001",
        "| PROBE-001-AC-1 | It stops. | Test |\n",
    ),
    (
        "other.md",
        "PROBE-003",
        "| PROBE-001-AC-1 | It never stops. | Test |\n",
    ),
];

/// What this Quire leaves out without a word. An answer without a finding is
/// no answer from a Quire that cannot make the finding, so it reads a small
/// repository with each fault first.
#[implements("FR-017-AC-17")]
fn untold(quire: &OsStr) -> Result<Vec<&'static str>, IntegrationEvidenceError> {
    let probe = tempfile::tempdir().map_err(|_| IntegrationEvidenceError::ProbeUnavailable)?;
    let write = |path: &str, text: &str| {
        let path = probe.path().join(path);
        fs::create_dir_all(path.parent().unwrap_or(&path)).and_then(|()| fs::write(path, text))
    };
    write("module/manifest.yaml", PROBE_MODULE)
        .map_err(|_| IntegrationEvidenceError::ProbeUnavailable)?;
    for (name, id, row) in PROBE {
        let text = format!(
            "---\nid: {id}\ntitle: Probe\ntype: ProbeRequirement\n---\n\n## Probe Criteria\n\n\
             | ID | Criteria | Verification |\n| --- | --- | --- |\n{row}"
        );
        write(&format!("spec/{name}"), &text)
            .map_err(|_| IntegrationEvidenceError::ProbeUnavailable)?;
    }
    let answer = run_coverage(probe.path(), Some(&probe.path().join("module")), quire)?;
    let is_unread = (answer.unread_documents.iter())
        .any(|unread| unread.path.as_deref() == Some("spec/empty.md"));
    let is_said = |reason: &str| {
        let mut found = answer.diagnostics.iter();
        found.any(|found| found.reason.as_deref() == Some(reason))
    };
    Ok([
        (is_unread, "a requirement without a criterion"),
        (
            is_said("repeated-document-id"),
            "one number for two requirements",
        ),
        (
            is_said("repeated-row-id"),
            "one criterion number in two requirements",
        ),
    ]
    .into_iter()
    .filter_map(|(is_told, fault)| (!is_told).then_some(fault))
    .collect())
}

fn canonical_root(root: &Path) -> Result<PathBuf, IntegrationEvidenceError> {
    let metadata = fs::symlink_metadata(root).map_err(|_| IntegrationEvidenceError::RootInvalid)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(IntegrationEvidenceError::RootInvalid);
    }
    fs::canonicalize(root).map_err(|_| IntegrationEvidenceError::RootInvalid)
}

fn run_coverage(
    root: &Path,
    module: Option<&Path>,
    quire: &OsStr,
) -> Result<CoverageDocument, IntegrationEvidenceError> {
    let mut arguments = vec![
        OsStr::new("coverage"),
        OsStr::new("--scope"),
        root.as_os_str(),
        OsStr::new("--json"),
    ];
    if let Some(module) = module {
        arguments.extend([OsStr::new("--module"), module.as_os_str()]);
    }
    let output = process_host::watched(
        "quire coverage",
        &[0],
        process_host::run_configured(
            quire,
            &arguments,
            Some(root),
            &[],
            &[],
            ProcessLimits {
                timeout: COVERAGE_TIMEOUT,
                max_output_bytes: MAX_OUTPUT_BYTES,
            },
        ),
    )
    .map_err(|error| map_quire_process(&error))?;
    if !output.status.success() {
        return Err(IntegrationEvidenceError::QuireFailed);
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| IntegrationEvidenceError::CoverageUnparseable(error.to_string()))
}

fn map_quire_process(error: &ProcessError) -> IntegrationEvidenceError {
    match error {
        ProcessError::Unavailable { .. } => IntegrationEvidenceError::QuireUnavailable,
        ProcessError::TimedOut { .. } => IntegrationEvidenceError::QuireTimedOut,
        ProcessError::OutputTooLarge { .. } => IntegrationEvidenceError::QuireOutputTooLarge,
        ProcessError::PipeUnavailable { .. }
        | ProcessError::Observation { .. }
        | ProcessError::OutputUnreadable { .. } => IntegrationEvidenceError::QuireObservationFailed,
    }
}

/// Diagnostic reasons that make the census itself untrustworthy.
///
/// `hollow-denominator`, `marker-form-mismatch`, and `section-matches-nothing`
/// each mean a population was counted wrongly or not at all, so a complete
/// result computed over it asserts more than was measured.
/// `status-column-matches-nothing` is the same failure in its most dangerous
/// form: the tool reports that status classification was *skipped*, after
/// which `status_lies` is empty because nothing ran, not because the rows are
/// honest. Accepting that emptiness certified an unmeasured property
/// (FR-017-AC-10). A number that is given twice counts two texts as one, and an
/// id outside the id column is a criterion in no count, so Quire's own strict
/// run refuses them too (FR-017-AC-16).
const CENSUS_FATAL_REASONS: [&str; 8] = [
    "hollow-denominator",
    "id-outside-id-column",
    "marker-form-mismatch",
    "repeated-document-id",
    "repeated-frontmatter-key",
    "repeated-row-id",
    "section-matches-nothing",
    "status-column-matches-nothing",
];

/// Render at most `LOCATION_SAMPLE` locations, then say how many remain, so a
/// large gap stays readable without hiding its size.
const LOCATION_SAMPLE: usize = 20;

fn render_locations(locations: &[String]) -> String {
    let shown = locations
        .iter()
        .take(LOCATION_SAMPLE)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n    ");
    if locations.len() > LOCATION_SAMPLE {
        format!(
            "{shown}\n    ... and {} more",
            locations.len() - LOCATION_SAMPLE
        )
    } else {
        shown
    }
}

/// A refusal naming every row in `references`, or `None` when there are none.
fn located_refusal(
    code: &'static str,
    summary: &str,
    references: &[CoverageReference],
) -> Option<CoverageRefusal> {
    if references.is_empty() {
        return None;
    }
    let locations = references
        .iter()
        .map(CoverageReference::locate)
        .collect::<Vec<_>>();
    Some(CoverageRefusal {
        code,
        detail: format!(
            "{} {summary}:\n    {}",
            locations.len(),
            render_locations(&locations)
        ),
    })
}

/// A partial census means every count below it was measured over a population
/// the tool could not fully classify, so it is reported first.
fn census_refusal(coverage: &CoverageDocument, root: &Path) -> Option<CoverageRefusal> {
    let locations = coverage
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.reason.as_deref().is_some_and(|reason| {
                CENSUS_FATAL_REASONS.contains(&reason)
                        // Without a value it speaks of a whole table, not of a criterion.
                        || (reason == "obligation-row-states-nothing" && diagnostic.value.is_some())
            }) && diagnostic
                .path
                .as_deref()
                .is_none_or(|path| is_local_diagnostic(path, root))
        })
        .map(CoverageDiagnostic::locate)
        .collect::<Vec<_>>();
    if locations.is_empty() {
        return None;
    }
    Some(CoverageRefusal {
        code: "integration_evidence_coverage_census_partial",
        detail: format!(
            "repository traceability census is partial, so the counts below were measured \
             over an incomplete population:\n    {}",
            render_locations(&locations)
        ),
    })
}

/// The files that Quire names as left out: a requirement in one of them is in
/// no count, so the totals say nothing about it.
fn unread_refusal(coverage: &CoverageDocument) -> Option<CoverageRefusal> {
    let locations = coverage
        .unread_documents
        .iter()
        .chain(&coverage.unread_sources)
        .map(UnreadInput::locate)
        .collect::<Vec<_>>();
    if locations.is_empty() {
        return None;
    }
    Some(CoverageRefusal {
        code: "integration_evidence_coverage_unread_inputs",
        detail: format!(
            "{} file(s) were left out of the counts below:\n    {}",
            locations.len(),
            render_locations(&locations)
        ),
    })
}

fn totals_refusal(totals: &CoverageTotals) -> Option<CoverageRefusal> {
    if totals.total == 0 {
        return Some(CoverageRefusal {
            code: "integration_evidence_coverage_population_empty",
            detail: "traceability totals report no population at all".to_owned(),
        });
    }
    if totals.backed == totals.total {
        return None;
    }
    Some(CoverageRefusal {
        code: "integration_evidence_coverage_incomplete",
        detail: format!(
            "traceability is {}/{}, expected complete backing",
            totals.backed, totals.total
        ),
    })
}

/// A Quire that cannot name a fault says nothing about it, and that is no proof.
fn untold_refusal(untold: &[&str]) -> Option<CoverageRefusal> {
    (!untold.is_empty()).then(|| CoverageRefusal {
        code: "integration_evidence_quire_cannot_tell",
        detail: format!(
            "this Quire does not name each of these faults, so its silence proves nothing; \
             use a newer one:\n    {}",
            untold.join("\n    ")
        ),
    })
}

/// Collect every failing condition, in fixed severity order.
///
/// Each condition is evaluated independently: stopping at the first one is
/// what made a multi-cause failure look like a single defect (FR-017-AC-10).
fn validate_coverage(
    coverage: &CoverageDocument,
    untold: &[&str],
    root: &Path,
) -> Result<(), IntegrationEvidenceError> {
    let refusals = [
        unread_refusal(coverage),
        census_refusal(coverage, root),
        totals_refusal(&coverage.totals),
        located_refusal(
            "integration_evidence_coverage_unbacked_rows",
            "row(s) name no backing test",
            &coverage.unbacked_rows,
        ),
        located_refusal(
            "integration_evidence_coverage_status_lies",
            "row(s) claim a status their backing does not support",
            &coverage.status_lies,
        ),
        located_refusal(
            "integration_evidence_coverage_untracked_symbols",
            "first-party trace tag(s) bind to nothing the specification declares",
            &coverage.untracked_symbols,
        ),
        untold_refusal(untold),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();

    if refusals.is_empty() {
        Ok(())
    } else {
        Err(IntegrationEvidenceError::CoverageRefused(CoverageRefusals(
            refusals,
        )))
    }
}

fn is_local_diagnostic(value: &str, root: &Path) -> bool {
    let path = Path::new(value);
    !path.is_absolute() || path.starts_with(root)
}

fn yaml_version(path: &Path) -> Result<String, IntegrationEvidenceError> {
    let bytes = fs::read(path).map_err(|_| IntegrationEvidenceError::GoverningVersionInvalid)?;
    let document: VersionDocument = yaml_serde::from_slice(&bytes)
        .map_err(|_| IntegrationEvidenceError::GoverningVersionInvalid)?;
    if document.version.is_empty() {
        return Err(IntegrationEvidenceError::GoverningVersionInvalid);
    }
    Ok(document.version)
}

fn json_version(path: &Path) -> Result<String, IntegrationEvidenceError> {
    #[derive(Deserialize)]
    struct PackageVersion {
        version: String,
    }
    let bytes = fs::read(path).map_err(|_| IntegrationEvidenceError::GoverningVersionInvalid)?;
    let document: PackageVersion = serde_json::from_slice(&bytes)
        .map_err(|_| IntegrationEvidenceError::GoverningVersionInvalid)?;
    if document.version.is_empty() {
        return Err(IntegrationEvidenceError::GoverningVersionInvalid);
    }
    Ok(document.version)
}

fn version_identity(name: &str, version: String) -> VersionIdentity {
    VersionIdentity {
        name: name.to_owned(),
        version,
    }
}

fn selected_path(root: &Path) -> OsString {
    let mut paths = vec![root.join(".agent-evals/bin")];
    paths.extend(
        env::var_os("PATH")
            .as_deref()
            .map(env::split_paths)
            .into_iter()
            .flatten(),
    );
    env::join_paths(paths).unwrap_or_default()
}

fn executable_identity(
    name: &str,
    path: &OsStr,
) -> Result<VersionIdentity, IntegrationEvidenceError> {
    let executable =
        find_executable(name, path).ok_or(IntegrationEvidenceError::GoverningExecutableInvalid)?;
    let version =
        command_version(&executable).ok_or(IntegrationEvidenceError::GoverningExecutableInvalid)?;
    Ok(version_identity(name, version))
}

fn runtime_identity(name: &str, path: &OsStr) -> Result<VersionIdentity, IntegrationEvidenceError> {
    let executable =
        find_executable(name, path).ok_or(IntegrationEvidenceError::GoverningRuntimeInvalid)?;
    let version =
        command_version(&executable).ok_or(IntegrationEvidenceError::GoverningRuntimeInvalid)?;
    Ok(version_identity(name, version))
}

fn find_executable(name: &str, path: &OsStr) -> Option<PathBuf> {
    env::split_paths(path)
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

fn command_version(executable: &Path) -> Option<String> {
    let output = process_host::watched(
        &executable.display().to_string(),
        &[0],
        process_host::run(
            executable.as_os_str(),
            &[OsStr::new("--version")],
            ProcessLimits {
                timeout: VERSION_TIMEOUT,
                max_output_bytes: 8 * 1024,
            },
        ),
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let bytes = if output.stdout.is_empty() {
        &output.stderr
    } else {
        &output.stdout
    };
    std::str::from_utf8(bytes)
        .ok()?
        .lines()
        .next()
        .map(str::to_owned)
        .filter(|line| !line.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[test]
    #[trace("FR-017-AC-3")]
    fn tc_111_any_untracked_symbol_is_a_gate_failure() {
        let root = tempfile::tempdir().expect("fixture root");
        let document = |paths: &[Option<&str>]| CoverageDocument {
            totals: CoverageTotals {
                backed: 92,
                total: 92,
            },
            unbacked_rows: vec![],
            status_lies: vec![],
            untracked_symbols: paths
                .iter()
                .map(|path| CoverageReference {
                    path: path.map(str::to_owned),
                    ..CoverageReference::default()
                })
                .collect(),
            diagnostics: vec![],
            unread_documents: vec![],
            unread_sources: vec![],
            minted_targets: vec![],
        };
        assert!(validate_coverage(&document(&[]), &[], root.path()).is_ok());
        let orphan = validate_coverage(&document(&[Some("src/evaluation.rs")]), &[], root.path())
            .expect_err("an untracked tag must refuse");
        assert_eq!(
            orphan.code(),
            "integration_evidence_coverage_untracked_symbols"
        );
        assert!(orphan.to_string().contains("src/evaluation.rs"));
        assert_eq!(
            validate_coverage(&document(&[None]), &[], root.path())
                .expect_err("a path-less reference must refuse")
                .code(),
            "integration_evidence_coverage_untracked_symbols"
        );
    }

    #[test]
    #[trace("FR-017-AC-3")]
    fn tc_111_coverage_requires_the_complete_closed_population() {
        let complete = CoverageDocument {
            totals: CoverageTotals {
                backed: 92,
                total: 92,
            },
            unbacked_rows: vec![],
            status_lies: vec![],
            untracked_symbols: vec![],
            diagnostics: vec![],
            unread_documents: vec![],
            unread_sources: vec![],
            minted_targets: vec![],
        };
        let root = tempfile::tempdir().expect("fixture root");
        assert!(validate_coverage(&complete, &[], root.path()).is_ok());
        let incomplete = CoverageDocument {
            totals: CoverageTotals {
                backed: 91,
                total: 92,
            },
            ..complete
        };
        let refusal = validate_coverage(&incomplete, &[], root.path())
            .expect_err("incomplete backing must refuse");
        assert_eq!(refusal.code(), "integration_evidence_coverage_incomplete");
        assert!(refusal.to_string().contains("91/92"));
    }

    fn complete_coverage() -> CoverageDocument {
        CoverageDocument {
            totals: CoverageTotals {
                backed: 92,
                total: 92,
            },
            unbacked_rows: vec![],
            status_lies: vec![],
            untracked_symbols: vec![],
            diagnostics: vec![],
            unread_documents: vec![],
            unread_sources: vec![],
            minted_targets: vec![],
        }
    }

    fn matrix_row(row_id: &str, line: u64) -> CoverageReference {
        CoverageReference {
            document: Some("spec/functional/example.md".to_owned()),
            row_id: Some(row_id.to_owned()),
            line: Some(line),
            ..CoverageReference::default()
        }
    }

    #[test]
    #[trace("FR-017-AC-10")]
    fn tc_137_each_failing_coverage_condition_has_its_own_code_and_location() {
        let root = tempfile::tempdir().expect("fixture root");
        assert!(validate_coverage(&complete_coverage(), &[], root.path()).is_ok());

        // A skipped status classification is a refusal in its own right. This
        // is the regression that mattered most: `status_lies` is empty because
        // nothing ran, and the gate used to read that emptiness as honesty.
        let skipped = CoverageDocument {
            diagnostics: vec![CoverageDiagnostic {
                reason: Some("status-column-matches-nothing".to_owned()),
                path: Some("spec/functional/example.md".to_owned()),
                line: Some(67),
                declaration: Some("functional-coverage".to_owned()),
                value: None,
            }],
            ..complete_coverage()
        };
        let refusal = validate_coverage(&skipped, &[], root.path())
            .expect_err("a skipped status classification must refuse");
        assert_eq!(
            refusal.code(),
            "integration_evidence_coverage_census_partial"
        );
        let rendered = refusal.to_string();
        assert!(
            rendered.contains("spec/functional/example.md:67"),
            "a census refusal must name the authored location, got: {rendered}"
        );
        assert!(rendered.contains("functional-coverage"));

        // A status lie is its own condition, distinct from an unbacked row.
        let lie = CoverageDocument {
            status_lies: vec![matrix_row("FR-001", 69)],
            ..complete_coverage()
        };
        let refusal =
            validate_coverage(&lie, &[], root.path()).expect_err("a status lie must refuse");
        assert_eq!(refusal.code(), "integration_evidence_coverage_status_lies");
        assert!(
            refusal
                .to_string()
                .contains("spec/functional/example.md:69 FR-001")
        );
    }

    /// Tracked by PLAT-3567: each of these was in Quire's answer, and the gate passed.
    #[test]
    #[trace("FR-017-AC-16")]
    fn what_quire_left_out_or_counted_twice_refuses() {
        let root = tempfile::tempdir().expect("fixture root");
        let answer = |members: &str| -> CoverageDocument {
            serde_json::from_str(&format!(
                r#"{{"totals": {{"backed": 2, "total": 2}}, {members}}}"#
            ))
            .expect("a coverage answer")
        };
        for (members, code, named) in [
            (
                r#""unread_documents": [{"path": "spec/FR-002.md", "reason": "criteria-not-read",
                    "message": "it states no criterion"}]"#,
                "integration_evidence_coverage_unread_inputs",
                "spec/FR-002.md criteria-not-read: it states no criterion",
            ),
            (
                r#""unread_sources": [{"path": "src/lib.rs", "reason": "not-utf8"}]"#,
                "integration_evidence_coverage_unread_inputs",
                "src/lib.rs not-utf8",
            ),
            (
                r#""diagnostics": [{"reason": "repeated-document-id", "path": "spec/FR-001-b.md"}]"#,
                "integration_evidence_coverage_census_partial",
                "spec/FR-001-b.md repeated-document-id",
            ),
            (
                r#""diagnostics": [{"reason": "repeated-row-id", "path": "spec/FR-001.md", "line": 18}]"#,
                "integration_evidence_coverage_census_partial",
                "spec/FR-001.md:18 repeated-row-id",
            ),
            (
                r#""diagnostics": [{"reason": "obligation-row-states-nothing",
                    "path": "spec/FR-001.md", "line": 9, "value": "FR-001-AC-2"}]"#,
                "integration_evidence_coverage_census_partial",
                "spec/FR-001.md:9",
            ),
        ] {
            let refusal = validate_coverage(&answer(members), &[], root.path()).expect_err(members);
            assert_eq!(refusal.code(), code, "{members}");
            assert!(refusal.to_string().contains(named), "{refusal}");
        }
        for harmless in [
            r#""diagnostics": [{"reason": "obligation-row-states-nothing", "path": "spec/FR-001.md"}]"#,
            r#""diagnostics": [{"reason": "archetype-matches-nothing", "path": "spec/FR-001.md"}]"#,
        ] {
            assert!(
                validate_coverage(&answer(harmless), &[], root.path()).is_ok(),
                "{harmless}"
            );
        }
    }

    /// Tracked by PLAT-3582: a script of a guide stopped a complete repository.
    #[test]
    #[trace("FR-017-AC-18")]
    fn an_unread_file_counts_only_when_it_can_name_a_requirement() {
        let root = tempfile::tempdir().expect("fixture root");
        let minted =
            [("FR-002-AC-1",), ("StR-1",), ("7",)].map(|(id,)| MintedTarget { id: id.to_owned() });
        let families = id_families(&minted);
        assert_eq!(families.iter().collect::<Vec<_>>(), ["fr", "str"]);
        let wide: Vec<u8> = "// FR-002"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for (bytes, expected) in [
            (&b"#[trace(\"FR-002-AC-1\")] // Br\xe9mse"[..], true),
            (b"fn fr_002() {} // \xe9", true),
            (b"\xe9 fr002", true),
            (&wide, true),
            (b"// Br\xe9mse\nfn x() {}", false),
            (b"\xe9 #[trace(\"NFR-001-AC-1\")]", true),
            (b"\xe9 fn nfr_001_ac_1()", true),
            (b"\xe9 us-7-con-2", true),
            (b"\xe9 // NFR-001", true),
            (b"\xe9 from 1 to 2, afr-002, utf-8, fr- 2", false),
            (b"\xe9 SHA-256, LATIN-1, 0x1fr2, v-1-2-3, TLSFR-1", false),
            (b"", false),
        ] {
            fs::write(root.path().join("a.rs"), bytes).expect("a file");
            let unread = UnreadInput {
                path: Some("a.rs".to_owned()),
                ..UnreadInput::default()
            };
            let text = String::from_utf8_lossy(bytes);
            let can = |families| can_hold_a_test(&unread, root.path(), families);
            assert_eq!(can(&families), expected, "{text}");
            assert!(can(&BTreeSet::new()), "no id is known");
        }
        for path in [None, Some("gone.rs"), Some("/etc/hostname")] {
            let unread = UnreadInput {
                path: path.map(str::to_owned),
                ..UnreadInput::default()
            };
            assert!(can_hold_a_test(&unread, root.path(), &families));
        }
    }

    #[test]
    #[trace("FR-017-AC-10")]
    fn tc_137_all_failing_conditions_are_reported_without_blaming_the_coverage_tool() {
        let root = tempfile::tempdir().expect("fixture root");
        let unbacked = CoverageDocument {
            totals: CoverageTotals {
                backed: 91,
                total: 92,
            },
            unbacked_rows: vec![matrix_row("FR-016", 123)],
            ..complete_coverage()
        };
        let refusal = validate_coverage(&unbacked, &[], root.path())
            .expect_err("an unbacked row must refuse");
        let rendered = refusal.to_string();

        assert!(
            rendered.contains("spec/functional/example.md:123 FR-016"),
            "an unbacked row must be located, got: {rendered}"
        );
        // Both failing conditions appear, each under its own code.
        assert!(rendered.contains("integration_evidence_coverage_incomplete"));
        assert!(rendered.contains("integration_evidence_coverage_unbacked_rows"));
        assert_eq!(
            refusal.code(),
            "integration_evidence_coverage_incomplete",
            "the result code is the first condition in severity order"
        );

        // A repository gap is never described as a coverage-tool failure.
        assert_ne!(
            refusal.code(),
            "integration_evidence_coverage_unparseable",
            "a repository gap must not reuse the decoding code"
        );
        assert!(
            !rendered.contains("invalid document"),
            "a repository gap must not be described as a tool malfunction"
        );
    }
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{failing_program, take_reports};

    #[trace("FR-120-AC-4")]
    #[test]
    fn a_failed_quire_or_runtime_run_shows_its_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        let program = failing_program(directory.path());
        assert!(run_coverage(directory.path(), None, program.as_os_str()).is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-program-reason"), "{reports}");
        assert!(command_version(&program).is_none());
        let reports = take_reports();
        assert!(reports.contains("stand-in-program-reason"), "{reports}");
    }
}
