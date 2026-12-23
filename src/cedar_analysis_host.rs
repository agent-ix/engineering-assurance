// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Host adapter of the `cedar-analysis` command (FR-115 to FR-117).
//!
//! It reads each input once, stages private capability roots and runs every
//! Cedar and cvc5 process through the bounded producer executor. The library
//! decides what a run means.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use engineering_assurance::{
    atomic_publish::write_file_atomic_no_replace,
    policy_analysis::{
        AnalysisResult, DocumentError, Guard, MAX_INPUT_BYTES, Observation, PRIVATE_DIRECTORIES,
        PolicyFiles, Primitive, Question, QuestionResult, QuestionSet, QuestionSetStatus,
        RequestEnvironment, RequestProfile, Tool, Tools, classify, diagnostic, environment_guard,
        not_analysed, question_guard, staged_schema_path, translated_schema,
    },
    policy_change_impact::{
        Comparison, Revisions, SchemaEnvironmentsError, TO_POLICIES, compare, schema_environments,
    },
    producer_execution::{ProducerExecutionRequest, ProducerExecutionResult},
};
use ix_trace_rs::implements;
use thiserror::Error;

use crate::{
    attestation_verify_host::read_bounded,
    cedar_change_impact_host::read_revisions,
    process_host,
    producer_execute_host::{self, ExitObservation, ProducerExecuteError},
};

const POLICIES: &str = "inputs/policies.cedar";
const POLICIES1: &str = "inputs/policies1.cedar";
const POLICIES2: &str = "inputs/policies2.cedar";

/// The options of one invocation.
pub(crate) struct Options {
    pub(crate) questions: PathBuf,
    pub(crate) result: PathBuf,
    pub(crate) cedar: PathBuf,
    pub(crate) cedar_version: String,
    pub(crate) cvc5: PathBuf,
    pub(crate) cvc5_version: String,
    /// Compares two revisions instead of answering the set's own questions.
    pub(crate) change_impact: Option<ChangeImpactOptions>,
}

/// The repository and revisions of a change-impact run.
pub(crate) struct ChangeImpactOptions {
    pub(crate) repository: PathBuf,
    pub(crate) from: String,
    pub(crate) to: String,
}

/// Typed refusal that writes no result file.
#[derive(Debug, Error)]
pub(crate) enum CedarAnalysisError {
    #[error("cannot read the question set: {0}")]
    QuestionSet(DocumentError),
    #[error("{field} does not name a readable regular file: {path}")]
    Input { field: &'static str, path: String },
    #[error("the question set holds no question")]
    NoQuestions,
    #[error("the question set maps no request environment")]
    NoEnvironments,
    #[error("--repository does not name the root of a git repository: {0}")]
    Repository(String),
    #[error("revision {revision} names no commit to read {path} from")]
    Revision { revision: String, path: String },
    #[error("{path} is not a regular file that can be read at revision {revision}")]
    Source { revision: String, path: String },
    #[error("{0} differs between the two revisions")]
    SchemaChanged(String),
    #[error("--result names a path that already exists: {0}")]
    ResultExists(String),
    #[error("cannot write the result file: {0}")]
    ResultUnwritable(String),
    #[error("cannot encode the result: {0}")]
    ResultInvalid(DocumentError),
    #[error("--{0} must be an absolute path in UTF-8")]
    ToolPath(&'static str),
    #[error("{tool} was stated as version {stated} but reported {reported}")]
    ToolVersion {
        tool: &'static str,
        stated: String,
        reported: String,
    },
    #[error("Cedar did not accept the request environment {environment}: {diagnostic}")]
    Environment {
        environment: RequestEnvironment,
        diagnostic: String,
    },
    #[error(transparent)]
    Environments(SchemaEnvironmentsError),
    #[error("the policy of question {0} matches no request in its environment")]
    MatchesNothing(String),
    #[error("cannot prepare a private directory for a run: {0}")]
    Staging(std::io::Error),
    #[error(transparent)]
    Execution(ProducerExecuteError),
}

impl CedarAnalysisError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::QuestionSet(_) => "cedar_analysis_question_set_invalid",
            Self::Input { .. } => "cedar_analysis_input_invalid",
            Self::NoQuestions => "cedar_analysis_no_questions",
            Self::NoEnvironments => "cedar_analysis_no_environments",
            Self::Repository(_) => "cedar_analysis_repository_invalid",
            Self::Revision { .. } => "cedar_analysis_revision_unresolved",
            Self::Source { .. } => "cedar_analysis_source_invalid",
            Self::SchemaChanged(_) => "schema_changed",
            Self::ResultExists(_) => "cedar_analysis_result_exists",
            Self::ResultUnwritable(_) => "cedar_analysis_result_unwritable",
            Self::ResultInvalid(_) => "cedar_analysis_result_invalid",
            Self::ToolPath(_) => "cedar_analysis_tool_path_invalid",
            Self::ToolVersion { .. } => "tool_version_mismatch",
            Self::Environment { .. } => "cedar_environment_invalid",
            Self::Environments(_) => "cedar_analysis_too_many_environments",
            Self::MatchesNothing(_) => "cedar_question_matches_nothing",
            Self::Staging(_) => "cedar_analysis_staging_failed",
            Self::Execution(_) => "cedar_analysis_request_invalid",
        }
    }
}

type Run = ProducerExecutionResult<ExitObservation>;

/// An environment and the observation that decides its steps, or none when its
/// primitives may run.
type Guarded = (RequestEnvironment, Option<Observation>);

/// Reads the regular file `relative` under `root`, following no link below it.
#[implements("FR-117-AC-8")]
fn read_input(
    root: &Path,
    field: &'static str,
    relative: &str,
) -> Result<Vec<u8>, CedarAnalysisError> {
    let mut path = root.to_path_buf();
    let mut linked = false;
    for part in relative.split('/') {
        path.push(part);
        linked |= fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink());
    }
    if linked {
        return Err(CedarAnalysisError::Input {
            field,
            path: relative.to_owned(),
        });
    }
    read_bounded(&path, MAX_INPUT_BYTES).map_err(|()| CedarAnalysisError::Input {
        field,
        path: relative.to_owned(),
    })
}

/// The absolute path of a stated program, without links when it exists.
fn tool_path(option: &'static str, path: &Path) -> Result<String, CedarAnalysisError> {
    if !path.is_absolute() {
        return Err(CedarAnalysisError::ToolPath(option));
    }
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    resolved
        .into_os_string()
        .into_string()
        .map_err(|_| CedarAnalysisError::ToolPath(option))
}

/// Runs requests over one schema, each in its own private capability root.
struct Runner<'a> {
    tools: &'a Tools,
    schema_path: &'static str,
    schema: &'a [u8],
    root: tempfile::TempDir,
}

impl<'a> Runner<'a> {
    fn new(
        tools: &'a Tools,
        source_schema_path: &str,
        schema: &'a [u8],
    ) -> Result<Self, CedarAnalysisError> {
        Ok(Self {
            tools,
            schema_path: staged_schema_path(source_schema_path),
            schema,
            root: tempfile::tempdir().map_err(CedarAnalysisError::Staging)?,
        })
    }

    /// Stages `files` in a new root and runs the one request built for it.
    fn run(
        &self,
        files: &[(&str, &[u8])],
        request: impl FnOnce(&RequestProfile<'_>) -> ProducerExecutionRequest,
    ) -> Result<Run, CedarAnalysisError> {
        let child = tempfile::tempdir_in(self.root.path()).map_err(CedarAnalysisError::Staging)?;
        let root = fs::canonicalize(child.path()).map_err(CedarAnalysisError::Staging)?;
        let directories = PRIVATE_DIRECTORIES.map(|(_, directory)| directory);
        for directory in directories.into_iter().chain(["inputs"]) {
            fs::create_dir_all(root.join(directory)).map_err(CedarAnalysisError::Staging)?;
        }
        for (path, bytes) in files {
            fs::write(root.join(path), bytes).map_err(CedarAnalysisError::Staging)?;
        }
        let capability_root = root.to_str().ok_or_else(|| {
            CedarAnalysisError::Staging(std::io::Error::other("the path is not UTF-8"))
        })?;
        producer_execute_host::run(&request(&RequestProfile {
            tools: self.tools,
            capability_root,
        }))
        .map_err(CedarAnalysisError::Execution)
    }

    /// Refuses a program that reports another release than the stated one. When
    /// the release of a program is not established, the program is named on
    /// stderr and the returned observation stands for every step: a program that
    /// the executor cannot start may still run as a child of Cedar.
    #[implements("FR-117-AC-9")]
    fn check_versions(&self) -> Result<Option<Observation>, CedarAnalysisError> {
        let mut unestablished = None;
        for (tool, stated, path) in [
            (Tool::Cedar, &self.tools.cedar_version, &self.tools.cedar),
            (Tool::Cvc5, &self.tools.cvc5_version, &self.tools.cvc5),
        ] {
            let run = self.run(&[], |profile| profile.version(tool))?;
            match tool.established_version(&run.state, run.process.as_ref()) {
                Ok(reported) if reported == stated => {}
                Ok(reported) => {
                    return Err(CedarAnalysisError::ToolVersion {
                        tool: tool.name(),
                        stated: stated.clone(),
                        reported: reported.to_owned(),
                    });
                }
                Err(observation) => {
                    eprintln!(
                        "cedar-analysis: {} is unavailable: no version established for {path}: it {}",
                        tool.name(),
                        process_host::evidence_reason(run.process.as_ref())
                    );
                    unestablished.get_or_insert(observation);
                }
            }
        }
        Ok(unestablished)
    }

    /// Checks the tools and then each distinct environment, before anything
    /// else runs. An environment has the observation that decides its steps, or
    /// none when its primitives may run.
    fn admit<'e>(
        &self,
        environments: impl IntoIterator<Item = &'e RequestEnvironment>,
    ) -> Result<BTreeMap<&'e RequestEnvironment, Option<Observation>>, CedarAnalysisError> {
        match self.check_versions()? {
            Some(unavailable) => Ok(environments
                .into_iter()
                .map(|environment| (environment, Some(unavailable.clone())))
                .collect()),
            None => self.guard_environments(environments),
        }
    }

    /// Checks each distinct environment. One that Cedar does not accept is
    /// refused: Cedar verifies any property of a request that cannot occur.
    #[implements("FR-117-AC-10")]
    fn guard_environments<'e>(
        &self,
        environments: impl IntoIterator<Item = &'e RequestEnvironment>,
    ) -> Result<BTreeMap<&'e RequestEnvironment, Option<Observation>>, CedarAnalysisError> {
        let mut decided = BTreeMap::new();
        for environment in environments {
            if !decided.contains_key(environment) {
                decided.insert(environment, self.guard_environment(environment)?);
            }
        }
        Ok(decided)
    }

    fn guard_environment(
        &self,
        environment: &RequestEnvironment,
    ) -> Result<Option<Observation>, CedarAnalysisError> {
        let policy = environment.guard_policy();
        let run = self.run(
            &[
                (POLICIES, policy.as_bytes()),
                (self.schema_path, self.schema),
            ],
            |profile| profile.environment_guard(POLICIES, self.schema_path),
        )?;
        match environment_guard(&run.state, run.process.as_ref()) {
            Guard::Admitted => Ok(None),
            Guard::Refused => Err(CedarAnalysisError::Environment {
                environment: environment.clone(),
                diagnostic: diagnostic(run.process.as_ref()),
            }),
            Guard::Undecided(observation) => Ok(Some(observation)),
        }
    }

    /// The environments that the schema allows, or what stands for every step
    /// when they cannot be established.
    fn schema_environments(
        &self,
    ) -> Result<Result<BTreeSet<RequestEnvironment>, Observation>, CedarAnalysisError> {
        let translation;
        let schema = if Path::new(self.schema_path).extension() == Some("json".as_ref()) {
            self.schema
        } else {
            translation = self.run(&[(self.schema_path, self.schema)], |profile| {
                profile.schema_translation(self.schema_path)
            })?;
            match translated_schema(&translation.state, translation.process.as_ref()) {
                Ok(schema) => schema,
                Err(observation) => return Ok(Err(observation)),
            }
        };
        match schema_environments(schema) {
            Ok(environments) => Ok(Ok(environments)),
            Err(error @ SchemaEnvironmentsError::Unreadable(_)) => {
                Ok(Err(not_analysed(&error.to_string())))
            }
            Err(error @ SchemaEnvironmentsError::TooMany) => {
                Err(CedarAnalysisError::Environments(error))
            }
        }
    }

    /// The listed environments and then each other one that the schema allows.
    /// No comparison runs when these others cannot be established, because the
    /// result would then read as complete.
    #[implements("FR-116-AC-13", "FR-116-AC-15")]
    fn environments_to_compare(
        &self,
        listed: &[RequestEnvironment],
    ) -> Result<Vec<Guarded>, CedarAnalysisError> {
        let guards = self.admit(listed)?;
        let mut environments: Vec<Guarded> = guards
            .into_iter()
            .map(|(environment, undecided)| (environment.clone(), undecided))
            .collect();
        if environments.iter().all(|(_, decided)| decided.is_some()) {
            return Ok(environments);
        }
        let allowed = match self.schema_environments()? {
            Ok(allowed) => allowed,
            Err(observation) => {
                for (_, decided) in &mut environments {
                    decided.get_or_insert_with(|| observation.clone());
                }
                return Ok(environments);
            }
        };
        for environment in allowed {
            if listed.contains(&environment) {
                continue;
            }
            eprintln!(
                "cedar-analysis: the question set does not list {environment}; \
                 the schema allows it, so it is compared too"
            );
            let decided = match self.guard_environment(&environment) {
                // The caller did not write this name and cannot correct it.
                Err(CedarAnalysisError::Environment { diagnostic, .. }) => {
                    Some(not_analysed(&diagnostic))
                }
                decided => decided?,
            };
            environments.push((environment, decided));
        }
        Ok(environments)
    }

    fn always_denies(
        &self,
        environment: &RequestEnvironment,
        policies: &[u8],
    ) -> Result<Run, CedarAnalysisError> {
        self.run(
            &[(POLICIES, policies), (self.schema_path, self.schema)],
            |profile| {
                profile.symbolic_analysis(
                    Primitive::AlwaysDenies,
                    environment,
                    PolicyFiles::One(POLICIES),
                    self.schema_path,
                )
            },
        )
    }

    /// Runs one primitive over two policy sets, each a staged path and its bytes.
    fn compare(
        &self,
        primitive: Primitive,
        environment: &RequestEnvironment,
        first: (&str, &[u8]),
        second: (&str, &[u8]),
    ) -> Result<Run, CedarAnalysisError> {
        self.run(
            &[first, second, (self.schema_path, self.schema)],
            |profile| {
                profile.symbolic_analysis(
                    primitive,
                    environment,
                    PolicyFiles::Two(first.0, second.0),
                    self.schema_path,
                )
            },
        )
    }
}

/// Answers every question of an ordinary question set, in its order.
#[implements("FR-115-AC-6", "FR-117-AC-1", "FR-117-AC-11")]
fn answer_questions(
    set: &QuestionSet,
    inputs: &Path,
    tools: &Tools,
) -> Result<Vec<QuestionResult>, CedarAnalysisError> {
    let policy = read_input(inputs, "policy_path", &set.policy_path)?;
    let schema = read_input(inputs, "schema_path", &set.schema_path)?;
    let mut questions = Vec::with_capacity(set.questions.len());
    for question in &set.questions {
        let policies2 = match question {
            Question::NeverPermits { policies2_path, .. } => {
                Some(read_input(inputs, "policies2_path", policies2_path)?)
            }
            Question::ActionClosed { .. } => None,
        };
        questions.push((question, policies2));
    }

    let runner = Runner::new(tools, &set.schema_path, &schema)?;
    let environments = runner.admit(set.questions.iter().map(Question::request_env))?;
    let mut guarded = Vec::with_capacity(questions.len());
    for (question, policies2) in &questions {
        let environment = question.request_env();
        let mut undecided = environments.get(environment).cloned().flatten();
        if let (None, Some(policies2)) = (&undecided, policies2) {
            let run = runner.always_denies(environment, policies2)?;
            match question_guard(&run.state, run.process.as_ref()) {
                Guard::Admitted => {}
                Guard::Refused => {
                    return Err(CedarAnalysisError::MatchesNothing(question.id().to_owned()));
                }
                Guard::Undecided(observation) => undecided = Some(observation),
            }
        }
        guarded.push(undecided);
    }

    let mut results = Vec::with_capacity(questions.len());
    for ((question, policies2), undecided) in questions.iter().zip(guarded) {
        let environment = question.request_env();
        let observation = match (undecided, policies2) {
            (Some(observation), _) => observation,
            (None, Some(policies2)) => {
                let run = runner.compare(
                    Primitive::Disjoint,
                    environment,
                    (POLICIES1, &policy),
                    (POLICIES2, policies2),
                )?;
                classify(Primitive::Disjoint, &run.state, run.process.as_ref())
            }
            (None, None) => {
                let run = runner.always_denies(environment, &policy)?;
                classify(Primitive::AlwaysDenies, &run.state, run.process.as_ref())
            }
        };
        results.push(QuestionResult::ordinary(set, question, observation));
    }
    Ok(results)
}

/// Compares the policy of two revisions in every environment of the set and in
/// every other one that the schema allows.
#[implements(
    "FR-116-AC-1",
    "FR-116-AC-2",
    "FR-116-AC-3",
    "FR-116-AC-10",
    "FR-116-AC-12"
)]
fn compare_revisions(
    set: &QuestionSet,
    options: &ChangeImpactOptions,
    tools: &Tools,
) -> Result<Vec<QuestionResult>, CedarAnalysisError> {
    if set.environments.is_empty() {
        return Err(CedarAnalysisError::NoEnvironments);
    }
    let sources = read_revisions(set, &options.repository, &options.from, &options.to)?;
    let runner = Runner::new(tools, &set.source_schema_path, &sources.schema)?;
    let environments = runner.environments_to_compare(&set.environments)?;
    let revisions = Revisions {
        from: &options.from,
        to: &options.to,
    };
    let policy = |path| match path {
        TO_POLICIES => (path, sources.to.as_slice()),
        _ => (path, sources.from.as_slice()),
    };
    let check = |(environment, decided): &Guarded, comparison: Comparison| {
        if let Some(decided) = decided {
            return Ok(decided.clone());
        }
        let (first, second) = comparison.policies();
        let primitive = comparison.primitive();
        let run = runner.compare(primitive, environment, policy(first), policy(second))?;
        Ok(classify(primitive, &run.state, run.process.as_ref()))
    };
    environments
        .iter()
        .map(|guarded| {
            compare(
                set,
                &guarded.0,
                revisions,
                runner.schema_path,
                |comparison| check(guarded, comparison),
            )
        })
        .collect()
}

/// Runs one invocation and writes its result file.
#[implements("FR-117-AC-13")]
pub(crate) fn execute(options: &Options) -> Result<(), CedarAnalysisError> {
    let result_path = options.result.display().to_string();
    if fs::symlink_metadata(&options.result).is_ok() {
        return Err(CedarAnalysisError::ResultExists(result_path));
    }
    let tools = Tools {
        cedar: tool_path("cedar", &options.cedar)?,
        cedar_version: options.cedar_version.clone(),
        cvc5: tool_path("cvc5", &options.cvc5)?,
        cvc5_version: options.cvc5_version.clone(),
    };
    let unreadable = |_| CedarAnalysisError::Input {
        field: "--questions",
        path: options.questions.display().to_string(),
    };
    let questions = fs::canonicalize(&options.questions).map_err(unreadable)?;
    let bytes =
        read_bounded(&questions, MAX_INPUT_BYTES).map_err(|()| CedarAnalysisError::Input {
            field: "--questions",
            path: options.questions.display().to_string(),
        })?;
    let set = QuestionSet::parse(&bytes).map_err(CedarAnalysisError::QuestionSet)?;
    let results = match &options.change_impact {
        Some(change_impact) => compare_revisions(&set, change_impact, &tools)?,
        None if set.status == QuestionSetStatus::NoWork => {
            return Err(CedarAnalysisError::NoQuestions);
        }
        None => {
            let inputs = questions.parent().unwrap_or(Path::new("/"));
            answer_questions(&set, inputs, &tools)?
        }
    };
    let document = AnalysisResult::new(&tools, results)
        .encode()
        .map_err(CedarAnalysisError::ResultInvalid)?;
    write_file_atomic_no_replace(&options.result, &document, "the result file exists")
        .map_err(|error| CedarAnalysisError::ResultUnwritable(error.to_string()))?;
    Ok(())
}
