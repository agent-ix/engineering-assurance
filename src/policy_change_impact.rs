// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Whether a policy change widens or narrows access in one environment (FR-116).
//!
//! One equivalence check decides an unchanged policy. When it fails, two
//! implication checks find the direction. This module owns the order of the
//! checks, what their verdicts mean together and which traces apply.

use std::fmt::Write as _;

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use crate::policy_analysis::{
    ChangeImpactBinding, Observation, Primitive, QuestionInputs, QuestionKind, QuestionResult,
    QuestionSet, RequestEnvironment, StepInputs, StepResult, Verdict,
};

/// Staged path of the policy at the earlier revision.
pub const FROM_POLICIES: &str = "inputs/policies-from.cedar";
/// Staged path of the policy at the later revision.
pub const TO_POLICIES: &str = "inputs/policies-to.cedar";

/// How access changed from one revision to the other.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeImpact {
    /// Both revisions permit the same requests.
    Unchanged,
    /// The later revision permits fewer requests.
    Narrowed,
    /// The later revision permits more requests.
    Widened,
    /// The later revision permits some more requests and some fewer.
    WidenedAndNarrowed,
}

/// One check of a comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comparison {
    /// Both revisions permit the same requests.
    Equivalent,
    /// Everything the later revision permits, the earlier one permits. A
    /// counterexample is a widening.
    ToImpliesFrom,
    /// Everything the earlier revision permits, the later one permits. A
    /// counterexample is a narrowing.
    FromImpliesTo,
}

impl Comparison {
    /// The primitive that performs this check.
    #[must_use]
    pub const fn primitive(self) -> Primitive {
        match self {
            Self::Equivalent => Primitive::Equivalent,
            Self::ToImpliesFrom | Self::FromImpliesTo => Primitive::Implies,
        }
    }

    /// Staged paths of the first and second policy set of this check.
    #[must_use]
    #[implements("FR-116-AC-12")]
    pub const fn policies(self) -> (&'static str, &'static str) {
        match self {
            Self::Equivalent | Self::FromImpliesTo => (FROM_POLICIES, TO_POLICIES),
            Self::ToImpliesFrom => (TO_POLICIES, FROM_POLICIES),
        }
    }

    const fn step_name(self) -> &'static str {
        match self {
            Self::Equivalent => "equivalent",
            Self::ToImpliesFrom => "to-implies-from",
            Self::FromImpliesTo => "from-implies-to",
        }
    }
}

/// What the verdicts so far call for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    /// Another check is needed.
    Run(Comparison),
    /// The comparison is decided.
    Done(Verdict, Option<ChangeImpact>),
}

/// Reads the verdicts of the checks that ran, in order. A verdict other than
/// `holds` and `does_not_hold` ends the comparison with that verdict.
#[implements(
    "FR-115-AC-7",
    "FR-115-AC-12",
    "FR-116-AC-1",
    "FR-116-AC-2",
    "FR-116-AC-3",
    "FR-116-AC-7"
)]
#[must_use]
pub fn progress(verdicts: &[Verdict]) -> Progress {
    use ChangeImpact::{Narrowed, Unchanged, Widened, WidenedAndNarrowed};
    use Verdict::{AnalysisFailed, DoesNotHold, Holds};

    let undecided = verdicts
        .iter()
        .find(|verdict| !matches!(verdict, Holds | DoesNotHold));
    if let Some(verdict) = undecided {
        return Progress::Done(*verdict, None);
    }
    match verdicts {
        [] => Progress::Run(Comparison::Equivalent),
        [Holds] => Progress::Done(Holds, Some(Unchanged)),
        [DoesNotHold] => Progress::Run(Comparison::ToImpliesFrom),
        [DoesNotHold, _] => Progress::Run(Comparison::FromImpliesTo),
        [DoesNotHold, Holds, DoesNotHold] => Progress::Done(Holds, Some(Narrowed)),
        [DoesNotHold, DoesNotHold, Holds] => Progress::Done(DoesNotHold, Some(Widened)),
        [DoesNotHold, DoesNotHold, DoesNotHold] => {
            Progress::Done(DoesNotHold, Some(WidenedAndNarrowed))
        }
        // Both implications hold although the sets are not equivalent.
        _ => Progress::Done(AnalysisFailed, None),
    }
}

/// The question id of one environment. Every byte of a component that is not an
/// unreserved URI character is percent-encoded, so two environments never share
/// an id.
#[must_use]
pub fn question_id(environment: &RequestEnvironment) -> String {
    let mut id = "change-impact".to_owned();
    for component in [
        &environment.principal_type,
        &environment.action,
        &environment.resource_type,
    ] {
        id.push(':');
        for byte in component.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                id.push(char::from(byte));
            } else {
                // Writing to a string does not fail.
                let _ = write!(id, "%{byte:02X}");
            }
        }
    }
    id
}

/// The two revisions of one comparison, as the caller wrote them.
#[derive(Clone, Copy, Debug)]
pub struct Revisions<'a> {
    /// The earlier revision.
    pub from: &'a str,
    /// The later revision.
    pub to: &'a str,
}

/// Runs the checks that `run` performs, in order, until the comparison of one
/// environment is decided.
///
/// # Errors
///
/// Returns the first error of `run`.
#[implements("FR-115-AC-7", "FR-115-AC-15", "FR-116-AC-5", "FR-116-AC-11")]
pub fn compare<E>(
    set: &QuestionSet,
    environment: &RequestEnvironment,
    revisions: Revisions<'_>,
    schema_path: &str,
    mut run: impl FnMut(Comparison) -> Result<Observation, E>,
) -> Result<QuestionResult, E> {
    let id = question_id(environment);
    let mut verdicts = Vec::new();
    let mut steps = Vec::new();
    let (verdict, change_impact) = loop {
        let comparison = match progress(&verdicts) {
            Progress::Run(comparison) => comparison,
            Progress::Done(verdict, change_impact) => break (verdict, change_impact),
        };
        let observation = run(comparison)?;
        verdicts.push(observation.verdict);
        steps.push(StepResult {
            id: format!("{id}:{}", comparison.step_name()),
            primitive: comparison.primitive(),
            inputs: step_inputs(comparison, schema_path),
            observation,
        });
    };
    let binding = set
        .change_impact_bindings
        .iter()
        .find(|binding| binding.request_env == *environment)
        .cloned();
    Ok(QuestionResult {
        id,
        kind: QuestionKind::ChangeImpact,
        request_env: environment.clone(),
        inputs: QuestionInputs::ChangeImpact {
            source_policy_path: set.source_policy_path.clone(),
            source_schema_path: set.source_schema_path.clone(),
            from_policy_path: FROM_POLICIES.to_owned(),
            to_policy_path: TO_POLICIES.to_owned(),
            schema_path: schema_path.to_owned(),
            from: revisions.from.to_owned(),
            to: revisions.to.to_owned(),
        },
        verdict,
        change_impact,
        steps,
        traces: binding
            .as_ref()
            .map_or_else(Vec::new, |binding| binding.trace_ids.clone()),
        trace_binding: Some(binding),
    })
}

fn step_inputs(comparison: Comparison, schema_path: &str) -> StepInputs {
    let (first, second) = comparison.policies();
    StepInputs::Pair {
        policies1_path: first.to_owned(),
        policies2_path: second.to_owned(),
        schema_path: schema_path.to_owned(),
    }
}

/// Whether the steps of a change-impact question are the ones its verdicts call
/// for and establish its verdict and classification.
#[implements("FR-115-AC-12")]
pub(crate) fn steps_are_coherent(question: &QuestionResult, schema_path: &str) -> bool {
    let mut verdicts = Vec::new();
    for step in &question.steps {
        let Progress::Run(comparison) = progress(&verdicts) else {
            return false;
        };
        let expected = step.id == format!("{}:{}", question.id, comparison.step_name())
            && step.primitive == comparison.primitive()
            && step.inputs == step_inputs(comparison, schema_path);
        if !expected {
            return false;
        }
        verdicts.push(step.observation.verdict);
    }
    question.id == question_id(&question.request_env)
        && progress(&verdicts) == Progress::Done(question.verdict, question.change_impact)
}

/// Whether the traces of a change-impact question are exactly those of its own
/// binding, and that binding is for its environment.
#[implements("FR-115-AC-16")]
pub(crate) fn binding_is_coherent(
    question: &QuestionResult,
    binding: Option<&ChangeImpactBinding>,
) -> bool {
    match binding {
        None => question.traces.is_empty(),
        Some(binding) => {
            let sorted = |ids: &[String]| {
                let mut ids = ids.to_vec();
                ids.sort();
                ids
            };
            binding.request_env == question.request_env
                && sorted(&binding.trace_ids) == sorted(&question.traces)
        }
    }
}
