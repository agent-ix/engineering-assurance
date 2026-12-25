// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Exact event assessment and corrective-action routing.

use std::collections::{BTreeMap, BTreeSet};

use engineering_assurance::approval_gate::AccountType;
use engineering_assurance_production_controls::controls::{
    ActorEvent, Change, DeploymentEvidence, DeploymentRequest, Exception, Finding, PrincipalKind,
    ReleaseInventory, assess_deployment,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use super::{
    Artifact, EventBinding, PeriodError, canonical_digest, instant,
    population::{AccessFacts, Event, EventKey, Facts, Population, SiteFacts},
    text, utc,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeploymentAssessment {
    binding: EventBinding,
    artifact: Artifact,
    request: DeploymentRequest,
    absent_approvals: Vec<ApprovalAbsence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalAbsence {
    change_id: String,
    cutoff: String,
    evidence: Artifact,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChangeAssessment {
    binding: EventBinding,
    linkage: Artifact,
    deployments: Vec<EventBinding>,
}

/// A typed authorization observation of one event against an approved policy.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AuthorizationAssessment<F> {
    binding: EventBinding,
    occurred_at: String,
    facts: F,
    policy: Artifact,
    decision: Authorization,
}

pub(super) type AccessAssessment = AuthorizationAssessment<AccessFacts>;
pub(super) type SiteAssessment = AuthorizationAssessment<SiteFacts>;

#[derive(Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case", deny_unknown_fields)]
enum Authorization {
    Authorized { evidence: Artifact },
    Violation { rule: String, evidence: Artifact },
    Unknown,
}

#[derive(Clone, Serialize)]
struct Observation<'a> {
    reason: &'a str,
    confirmed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    change: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    evidence: Option<&'a Artifact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    finding: Option<Finding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_event: Option<ActorEvent>,
}

impl<'a> Observation<'a> {
    fn insufficient(reason: &'a str, evidence: Option<&'a Artifact>) -> Self {
        Self {
            reason,
            confirmed: false,
            change: None,
            evidence,
            finding: None,
            source_event: None,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Outcome<'a> {
    pub(super) event: &'a EventKey,
    source_evidence: &'a Artifact,
    assessment_evidence: Vec<&'a Artifact>,
    status: &'static str,
    has_insufficient_evidence: bool,
    findings: Vec<Observation<'a>>,
    #[serde(skip)]
    release: Option<Release<'a>>,
}

/// What one deployment came from, read from the digest-checked FR-106 request.
#[derive(Clone, Serialize)]
pub(super) struct Release<'a> {
    tag: &'a str,
    commit: &'a str,
    changes: &'a [Change],
    deployer: ActorEvent,
}

impl<'a> Release<'a> {
    fn new(release: &'a ReleaseInventory, deployer: ActorEvent) -> Self {
        Self {
            tag: &release.tag,
            commit: &release.commit,
            changes: &release.changes,
            deployer,
        }
    }
}

#[derive(Serialize)]
pub(super) struct SampleEvent<'a> {
    event: &'a EventKey,
    source_evidence: &'a Artifact,
    assessment_evidence: Vec<&'a Artifact>,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<Release<'a>>,
}

impl<'a> Outcome<'a> {
    pub(super) fn insufficient(&self) -> bool {
        self.has_insufficient_evidence
    }

    pub(super) fn failed(&self) -> bool {
        self.status == "fail"
    }

    pub(super) fn sample_evidence(&self) -> SampleEvent<'a> {
        SampleEvent {
            event: self.event,
            source_evidence: self.source_evidence,
            assessment_evidence: self.assessment_evidence.clone(),
            status: self.status,
            release: self.release.clone(),
        }
    }
}

struct DeploymentResult<'a> {
    artifact: &'a Artifact,
    // Each value holds the exact release inventory row and all its findings.
    changes: Option<BTreeMap<&'a str, (&'a Change, Vec<Observation<'a>>)>>,
    release: Option<Release<'a>>,
}

fn exact_deployment(event: &Event, assessed: &DeploymentEvidence<'_>) -> Result<(), PeriodError> {
    let Facts::Deployment {
        repository,
        environment,
        deployment_id,
        status_id,
        tag,
        commit,
    } = &event.facts
    else {
        return Err(PeriodError::Association);
    };
    let facts = &assessed.deployment;
    if facts.repository != *repository
        || facts.environment != *environment
        || facts.deployment_id != *deployment_id
        || facts.status_id != *status_id
        || facts.tag != *tag
        || facts.commit != *commit
        || instant(&facts.completed_at) != instant(&event.occurred_at)
    {
        return Err(PeriodError::Association);
    }
    Ok(())
}

fn positively_non_person(
    finding: &Finding,
    source_event: Option<&ActorEvent>,
    evidence: &DeploymentEvidence<'_>,
) -> bool {
    let classified_account =
        source_event.is_some_and(|actor| actor.account_type == AccountType::BotOrApp);
    let classified_principal = evidence.governance.principals.iter().any(|principal| {
        finding.principal.as_deref() == Some(principal.id.as_str())
            && matches!(
                principal.kind,
                PrincipalKind::Agent | PrincipalKind::Service
            )
    });
    classified_account || classified_principal
}

fn confirmed(
    finding: &Finding,
    source_event: Option<&ActorEvent>,
    deployment: &DeploymentEvidence<'_>,
    absence: Option<&ApprovalAbsence>,
) -> bool {
    match finding.reason {
        Exception::OverlappingDuties => true,
        Exception::Unauthorized => deployment.governance.principals.iter().any(|principal| {
            finding.principal.as_deref() == Some(principal.id.as_str())
                && principal.kind == PrincipalKind::Person
        }),
        Exception::NonPerson => positively_non_person(finding, source_event, deployment),
        Exception::MissingApproval => absence.is_some(),
        Exception::UnknownPrincipal => false,
    }
}

#[implements("FR-110-AC-3", "FR-110-AC-6", "FR-110-AC-13")]
fn deployment<'a>(
    acquisition: &'a DeploymentAssessment,
    event: &Event,
    population: &Population<'_>,
) -> Result<DeploymentResult<'a>, PeriodError> {
    let request = &acquisition.request;
    let governance = &population.definition.governance;
    if !matches!(&event.facts, Facts::Deployment { .. })
        || !acquisition.artifact.valid()
        || acquisition.artifact.digest != canonical_digest(request)?
        || event.evidence.digest != canonical_digest(&request.event)?
        || request.governance.system != population.definition.system
        || request.governance.source != governance.reference
        || canonical_digest(&request.governance)? != governance.digest
    {
        return Err(PeriodError::Association);
    }
    let Ok(assessed) = assess_deployment(request) else {
        return Ok(DeploymentResult {
            artifact: &acquisition.artifact,
            changes: None,
            release: None,
        });
    };
    exact_deployment(event, &assessed)?;
    let mut absences = BTreeMap::new();
    for proof in &acquisition.absent_approvals {
        if !proof.evidence.valid()
            || utc(&proof.cutoff).ok() != instant(&assessed.deployment.deployer.at)
            || absences.insert(proof.change_id.as_str(), proof).is_some()
        {
            return Err(PeriodError::Association);
        }
    }
    let mut changes = BTreeMap::new();
    for (raw_change, checked) in assessed.release.changes.iter().zip(&assessed.changes) {
        let absence = absences.remove(raw_change.id.as_str());
        if absence.is_some() && !raw_change.approvers.is_empty() {
            return Err(PeriodError::Association);
        }
        let findings = checked
            .findings
            .iter()
            .map(|finding| {
                let source_event = finding.source_event(raw_change, &assessed.deployment);
                let evidence = if finding.reason == Exception::MissingApproval {
                    absence.map_or(&acquisition.artifact, |proof| &proof.evidence)
                } else {
                    &acquisition.artifact
                };
                Observation {
                    reason: "fr106_finding",
                    confirmed: confirmed(finding, source_event, &assessed, absence),
                    change: Some(raw_change.id.as_str()),
                    evidence: Some(evidence),
                    finding: Some(finding.clone()),
                    source_event: source_event.cloned(),
                }
            })
            .collect();
        changes.insert(raw_change.id.as_str(), (raw_change, findings));
    }
    if !absences.is_empty() {
        return Err(PeriodError::Association);
    }
    Ok(DeploymentResult {
        artifact: &acquisition.artifact,
        changes: Some(changes),
        release: Some(Release::new(
            assessed.release,
            assessed.deployment.deployer.clone(),
        )),
    })
}

#[implements("FR-110-AC-3")]
fn change_checks<'a>(
    acquisition: &'a ChangeAssessment,
    event: &'a Event,
    population: &Population<'a>,
    deployments: &BTreeMap<&EventKey, DeploymentResult<'a>>,
    evidence: &mut Vec<&'a Artifact>,
    findings: &mut Vec<Observation<'a>>,
) -> Result<(), PeriodError> {
    let Facts::Change {
        repository,
        author_event,
    } = &event.facts
    else {
        return Err(PeriodError::Association);
    };
    if !acquisition.linkage.valid() {
        return Err(PeriodError::Association);
    }
    evidence.push(&acquisition.linkage);
    if acquisition.deployments.is_empty() {
        findings.push(Observation::insufficient(
            "release_linkage_missing",
            Some(&acquisition.linkage),
        ));
    }
    let mut linked = BTreeSet::new();
    for binding in &acquisition.deployments {
        let deployment = binding.resolve(population)?;
        if !matches!(&deployment.facts, Facts::Deployment { repository: got, .. } if got == repository)
            || !linked.insert(&deployment.key)
        {
            return Err(PeriodError::Association);
        }
        evidence.push(&deployment.evidence);
        let Some(result) = deployments.get(&deployment.key) else {
            findings.push(Observation::insufficient(
                "deployment_assessment_missing",
                Some(&deployment.evidence),
            ));
            continue;
        };
        evidence.push(result.artifact);
        let Some(changes) = &result.changes else {
            findings.push(Observation::insufficient(
                "deployment_assessment_refused",
                Some(result.artifact),
            ));
            continue;
        };
        let Some((row, checked)) = changes.get(event.key.id.as_str()) else {
            return Err(PeriodError::Association);
        };
        if row.author.source_reference != *author_event
            || instant(&row.author.at) != instant(&event.occurred_at)
        {
            return Err(PeriodError::Association);
        }
        findings.extend(checked.iter().cloned());
    }
    Ok(())
}

#[implements("FR-110-AC-3")]
fn access_check<'a>(
    acquisition: &'a AccessAssessment,
    event: &Event,
    population: &Population<'_>,
    evidence: &mut Vec<&'a Artifact>,
    findings: &mut Vec<Observation<'a>>,
) -> Result<(), PeriodError> {
    let facts = match &event.facts {
        Facts::Access(facts) => Some(facts),
        _ => None,
    };
    let policy = Some(&population.definition.access_policy);
    let unknown = "access_decision_unknown";
    authorization_check(
        acquisition,
        event,
        facts,
        policy,
        unknown,
        evidence,
        findings,
    )
}

#[implements("FR-110-AC-16")]
fn site_check<'a>(
    acquisition: &'a SiteAssessment,
    event: &Event,
    population: &Population<'_>,
    evidence: &mut Vec<&'a Artifact>,
    findings: &mut Vec<Observation<'a>>,
) -> Result<(), PeriodError> {
    let facts = site_facts(&event.facts);
    let policy = population.definition.site_policy.as_ref();
    let unknown = "site_decision_unknown";
    authorization_check(
        acquisition,
        event,
        facts,
        policy,
        unknown,
        evidence,
        findings,
    )
}

/// Check an observation against the event's `facts` and the approved `policy`.
#[implements("FR-110-AC-3", "FR-110-AC-16")]
fn authorization_check<'a, F: PartialEq>(
    acquisition: &'a AuthorizationAssessment<F>,
    event: &Event,
    facts: Option<&F>,
    policy: Option<&Artifact>,
    unknown: &'static str,
    evidence: &mut Vec<&'a Artifact>,
    findings: &mut Vec<Observation<'a>>,
) -> Result<(), PeriodError> {
    if facts != Some(&acquisition.facts)
        || utc(&acquisition.occurred_at)? != utc(&event.occurred_at)?
        || policy != Some(&acquisition.policy)
    {
        return Err(PeriodError::Association);
    }
    match &acquisition.decision {
        Authorization::Authorized { evidence: proof } if proof.valid() => {
            evidence.push(proof);
        }
        Authorization::Violation {
            evidence: proof,
            rule,
        } if proof.valid() && text(rule) => {
            evidence.push(proof);
            findings.push(Observation {
                reason: rule,
                confirmed: true,
                change: None,
                evidence: Some(proof),
                finding: None,
                source_event: None,
            });
        }
        Authorization::Unknown => {
            findings.push(Observation::insufficient(unknown, None));
        }
        _ => return Err(PeriodError::Association),
    }
    Ok(())
}

fn site_facts(facts: &Facts) -> Option<&SiteFacts> {
    match facts {
        Facts::SiteChange(facts) | Facts::SiteDeployment(facts) => Some(facts),
        _ => None,
    }
}

fn index<'a, T>(
    population: &Population<'a>,
    items: &'a [T],
    binding: impl Fn(&T) -> &EventBinding,
    matches: impl Fn(&Facts) -> bool,
) -> Result<BTreeMap<&'a EventKey, &'a T>, PeriodError> {
    let mut indexed = BTreeMap::new();
    for item in items {
        let event = binding(item).resolve(population)?;
        if !matches(&event.facts) || indexed.insert(&event.key, item).is_some() {
            return Err(PeriodError::Association);
        }
    }
    Ok(indexed)
}

#[implements("FR-110-AC-2", "FR-110-AC-3", "FR-110-AC-6", "FR-110-AC-16")]
pub(super) fn evaluate<'a>(
    population: &mut Population<'a>,
    deployments: &'a [DeploymentAssessment],
    changes: &'a [ChangeAssessment],
    access: &'a [AccessAssessment],
    sites: &'a [SiteAssessment],
) -> Result<Vec<Outcome<'a>>, PeriodError> {
    let mut checked = BTreeMap::new();
    for item in deployments {
        let event = item.binding.resolve(population)?;
        if checked
            .insert(&event.key, deployment(item, event, population)?)
            .is_some()
        {
            return Err(PeriodError::Association);
        }
    }
    let releases: Vec<_> = checked
        .iter()
        .filter_map(|(&key, result)| {
            let event = population.events.get(key).copied()?;
            let Facts::Deployment { repository, .. } = &event.facts else {
                return None;
            };
            let listed = result
                .changes
                .as_ref()?
                .iter()
                .map(|(&id, (change, _))| (id, instant(&change.author.at)));
            Some((repository.as_str(), key, listed))
        })
        .collect();
    population.reconcile_releases(releases)?;
    let changes = index(
        population,
        changes,
        |item| &item.binding,
        |facts| matches!(facts, Facts::Change { .. }),
    )?;
    let access = index(
        population,
        access,
        |item| &item.binding,
        |facts| matches!(facts, Facts::Access(_)),
    )?;
    let sites = index(
        population,
        sites,
        |item| &item.binding,
        |facts| site_facts(facts).is_some(),
    )?;
    let mut outcomes = Vec::new();
    for (&key, &event) in &population.events {
        let mut evidence = Vec::new();
        let mut findings = Vec::new();
        let mut release = None;
        if let Some(acquisition) = changes.get(key) {
            change_checks(
                acquisition,
                event,
                population,
                &checked,
                &mut evidence,
                &mut findings,
            )?;
        } else if let Some(acquisition) = access.get(key) {
            access_check(acquisition, event, population, &mut evidence, &mut findings)?;
        } else if let Some(acquisition) = sites.get(key) {
            site_check(acquisition, event, population, &mut evidence, &mut findings)?;
        } else if let Some(result) = checked.get(key) {
            evidence.push(result.artifact);
            release.clone_from(&result.release);
            if let Some(changes) = &result.changes {
                findings.extend(
                    changes
                        .values()
                        .flat_map(|(_, checks)| checks.iter().cloned()),
                );
            } else {
                findings.push(Observation::insufficient(
                    "deployment_assessment_refused",
                    Some(result.artifact),
                ));
            }
        } else {
            findings.push(Observation::insufficient("event_assessment_missing", None));
        }
        outcomes.push(Outcome {
            release,
            ..outcome(event, evidence, findings)?
        });
    }
    Ok(outcomes)
}

fn outcome<'a>(
    event: &'a Event,
    mut evidence: Vec<&'a Artifact>,
    findings: Vec<Observation<'a>>,
) -> Result<Outcome<'a>, PeriodError> {
    evidence.sort_unstable_by(|left, right| {
        (&left.reference, &left.digest).cmp(&(&right.reference, &right.digest))
    });
    evidence.dedup();
    let mut distinct = BTreeMap::new();
    for finding in findings {
        distinct.insert(canonical_digest(&finding)?, finding);
    }
    let has_insufficient_evidence = distinct.values().any(|finding| !finding.confirmed);
    let status = if distinct.values().any(|finding| finding.confirmed) {
        "fail"
    } else if has_insufficient_evidence {
        "insufficient_evidence"
    } else {
        "pass"
    };
    Ok(Outcome {
        event: &event.key,
        source_evidence: &event.evidence,
        assessment_evidence: evidence,
        status,
        has_insufficient_evidence,
        findings: distinct.into_values().collect(),
        release: None,
    })
}

#[derive(Serialize)]
pub(super) struct Deficiency<'a, 'o> {
    id: String,
    status: &'static str,
    event: &'a EventKey,
    owner: &'a str,
    route: &'a str,
    evidence: &'a Artifact,
    findings: Vec<&'o Observation<'a>>,
}

#[implements("FR-110-AC-6")]
pub(super) fn deficiencies<'a, 'o>(
    population: &Population<'a>,
    outcomes: &'o [Outcome<'a>],
) -> Result<Vec<Deficiency<'a, 'o>>, PeriodError> {
    let definition = population.definition;
    outcomes
        .iter()
        .filter(|outcome| outcome.failed())
        .map(|outcome| {
            Ok(Deficiency {
                id: canonical_digest(&(
                    "engineering-assurance.control-deficiency/v1",
                    &definition.system,
                    &definition.control,
                    &definition.period,
                    &definition.window,
                    outcome.event,
                ))?,
                status: "open",
                event: outcome.event,
                owner: &definition.owner,
                route: &definition.corrective_action_route,
                evidence: outcome.source_evidence,
                findings: outcome
                    .findings
                    .iter()
                    .filter(|finding| finding.confirmed)
                    .collect(),
            })
        })
        .collect()
}
