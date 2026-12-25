// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Offline evaluation of retained private control-period evidence (FR-110).

mod assessment;
mod population;
mod review;

use std::{
    collections::BTreeSet,
    io::{self, Write},
};

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use self::{
    assessment::{
        AccessAssessment, ChangeAssessment, DeploymentAssessment, Outcome, SiteAssessment,
    },
    population::{Definition, Event, EventKey, Population, Receipt},
    review::ReviewAcquisition,
};

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_PROTOCOL: &str = "engineering-assurance.control-period-request/v2";
const REPORT_PROTOCOL: &str = "engineering-assurance.control-period-report/v2";

#[derive(Debug, Error)]
pub(super) enum PeriodError {
    #[error("invalid control-period request")]
    Invalid,
    #[error("control definition does not match the approved digest")]
    Definition,
    #[error("acquired evidence does not match the control-period event")]
    Association,
    #[error("retained sample does not match the control-period population")]
    Selection,
    #[error("control-period request or report exceeds 8 MiB")]
    TooLarge,
    #[error("control-period evidence could not be encoded")]
    Encoding,
}

impl PeriodError {
    pub(super) const fn code(&self) -> &'static str {
        match self {
            Self::Invalid => "controls_period_request_invalid",
            Self::Definition => "controls_period_definition_mismatch",
            Self::Association => "controls_period_evidence_mismatch",
            Self::Selection => "controls_period_sample_mismatch",
            Self::TooLarge => "controls_period_size_limit",
            Self::Encoding => "controls_period_encoding_failed",
        }
    }
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    reference: String,
    digest: String,
}

impl Artifact {
    fn valid(&self) -> bool {
        text(&self.reference) && is_digest(&self.digest)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Retained {
    artifact: Artifact,
    bytes: String,
}

impl Retained {
    fn decode<T: DeserializeOwned>(&self, error: PeriodError) -> Result<T, PeriodError> {
        if !self.artifact.valid() || self.artifact.digest != hash(self.bytes.as_bytes()) {
            return Err(error);
        }
        serde_json::from_str(&self.bytes).map_err(|_| error)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EventBinding {
    definition_digest: String,
    event: EventKey,
    evidence_digest: String,
}

impl EventBinding {
    fn resolve<'a>(&self, population: &Population<'a>) -> Result<&'a Event, PeriodError> {
        population
            .events
            .get(&self.event)
            .copied()
            .filter(|event| {
                self.definition_digest == population.definition_digest
                    && self.evidence_digest == event.evidence.digest
            })
            .ok_or(PeriodError::Association)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    definition: Definition,
    events: Vec<Event>,
    receipts: Vec<Receipt>,
    deployments: Vec<DeploymentAssessment>,
    changes: Vec<ChangeAssessment>,
    access: Vec<AccessAssessment>,
    #[serde(default)]
    sites: Vec<SiteAssessment>,
    reviews: Vec<ReviewAcquisition>,
    selection: Option<Retained>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    protocol: String,
    definition_digest: String,
    population_digest: String,
    sampler: String,
    independence_reported: Option<bool>,
    events: Vec<EventKey>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    NotSampled,
    Pass,
    InsufficientEvidence,
    Fail,
}

#[derive(Serialize)]
struct Sample<'a> {
    artifact: Option<&'a Artifact>,
    sampler_reported: Option<String>,
    independence_reported: Option<bool>,
    verdict: Verdict,
    has_insufficient_evidence: bool,
    events: Vec<assessment::SampleEvent<'a>>,
}

#[implements("FR-110-AC-4", "FR-110-AC-12")]
fn sample<'a>(
    retained: Option<&'a Retained>,
    population: &Population<'a>,
    outcomes: &[Outcome<'a>],
    reviewed: bool,
) -> Result<Sample<'a>, PeriodError> {
    let Some(retained) = retained else {
        return Ok(Sample {
            artifact: None,
            sampler_reported: None,
            independence_reported: None,
            verdict: Verdict::NotSampled,
            has_insufficient_evidence: false,
            events: Vec::new(),
        });
    };
    let got: Selection = retained.decode(PeriodError::Selection)?;
    if got.protocol != "engineering-assurance.control-period-selection/v1"
        || got.definition_digest != population.definition_digest
        || got.population_digest != population.digest
        || !text(&got.sampler)
    {
        return Err(PeriodError::Selection);
    }
    let mut keys = BTreeSet::new();
    for key in &got.events {
        let Some((event, _)) = population.events.get_key_value(key) else {
            return Err(PeriodError::Selection);
        };
        if !keys.insert(*event) {
            return Err(PeriodError::Selection);
        }
    }
    let selected = outcomes
        .iter()
        .filter(|outcome| keys.contains(outcome.event));
    // A sample cannot pass while the reviews leave access of the period out.
    let has_insufficient_evidence =
        (!reviewed && !keys.is_empty()) || selected.clone().any(Outcome::insufficient);
    let verdict = if keys.is_empty() {
        Verdict::NotSampled
    } else if selected.clone().any(Outcome::failed) {
        Verdict::Fail
    } else if has_insufficient_evidence {
        Verdict::InsufficientEvidence
    } else {
        Verdict::Pass
    };
    Ok(Sample {
        artifact: Some(&retained.artifact),
        sampler_reported: Some(got.sampler),
        independence_reported: got.independence_reported,
        verdict,
        has_insufficient_evidence,
        events: selected.map(Outcome::sample_evidence).collect(),
    })
}

fn text(value: &str) -> bool {
    !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control)
}

fn is_digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

fn hash(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn canonical_digest(value: &impl Serialize) -> Result<String, PeriodError> {
    let bytes = serde_json_canonicalizer::to_vec(value).map_err(|_| PeriodError::Encoding)?;
    Ok(hash(&bytes))
}

fn instant(value: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).ok()
}

fn utc(value: &str) -> Result<OffsetDateTime, PeriodError> {
    instant(value)
        .filter(|time| {
            value.ends_with('Z') && time.format(&Rfc3339).is_ok_and(|text| text == value)
        })
        .ok_or(PeriodError::Invalid)
}

#[derive(Default)]
struct BoundedReport {
    bytes: Vec<u8>,
    overflow: bool,
}

impl Write for BoundedReport {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES - self.bytes.len() {
            self.overflow = true;
            return Err(io::Error::other("report exceeds byte limit"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl BoundedReport {
    fn chunk(&mut self, bytes: &[u8]) -> Result<(), PeriodError> {
        self.write_all(bytes).map_err(|_| PeriodError::TooLarge)
    }

    fn field(&mut self, prefix: &[u8], value: &impl Serialize) -> Result<(), PeriodError> {
        self.chunk(prefix)?;
        serde_json_canonicalizer::to_writer(value, self).map_err(|_| {
            if self.overflow {
                PeriodError::TooLarge
            } else {
                PeriodError::Encoding
            }
        })
    }
}

#[implements("FR-110-AC-1", "FR-110-AC-4", "FR-110-AC-6", "FR-110-AC-7")]
pub(super) fn report(input: &[u8], approved: &str) -> Result<Vec<u8>, PeriodError> {
    if input.len() > MAX_BYTES {
        return Err(PeriodError::TooLarge);
    }
    let mut request: Request = serde_json::from_slice(input).map_err(|_| PeriodError::Invalid)?;
    if request.protocol != REQUEST_PROTOCOL {
        return Err(PeriodError::Invalid);
    }
    let definition_digest = canonical_digest(&request.definition)?;
    if !is_digest(approved) || definition_digest != approved {
        return Err(PeriodError::Definition);
    }

    let mut population = Population::new(
        &request.definition,
        &definition_digest,
        &request.events,
        &mut request.receipts,
    )?;
    let outcomes = assessment::evaluate(
        &mut population,
        &request.deployments,
        &request.changes,
        &request.access,
        &request.sites,
    )?;
    let reviews = review::corroborate(&request.reviews, &population)?;
    let coverage = review::coverage(&population, &reviews);
    let completeness = if population.collected() && coverage.complete() {
        "complete"
    } else {
        "incomplete"
    };
    let sample = sample(
        request.selection.as_ref(),
        &population,
        &outcomes,
        coverage.complete(),
    )?;
    let deficiencies = assessment::deficiencies(&population, &outcomes)?;

    // The outer keys are in RFC 8785 order. Encode fields individually so the
    // canonicalizer streams array elements into the bounded staging buffer.
    let mut output = BoundedReport::default();
    output.field(br#"{"assessments":"#, &outcomes)?;
    output.field(br#","collection":"#, &population.collection)?;
    output.field(br#","completeness":"#, &completeness)?;
    output.field(br#","deficiencies":"#, &deficiencies)?;
    output.field(br#","definition":"#, &request.definition)?;
    output.field(br#","definition_digest":"#, &definition_digest)?;
    output.field(br#","grants_held":"#, &population.grants_held())?;
    output.field(
        br#","population":"#,
        &population.events.values().collect::<Vec<_>>(),
    )?;
    output.field(br#","population_digest":"#, &population.digest)?;
    output.field(br#","protocol":"#, &REPORT_PROTOCOL)?;
    output.field(br#","review_coverage":"#, &coverage)?;
    output.field(br#","reviews":"#, &reviews)?;
    output.field(br#","sample":"#, &sample)?;
    output.chunk(b"}\n")?;
    Ok(output.bytes)
}
