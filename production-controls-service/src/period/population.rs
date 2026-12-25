// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Approved stream scope and interval collection reconciliation.

use std::collections::{BTreeMap, BTreeSet};

use engineering_assurance::release_history::{is_commit_hash, is_tag_name};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{Artifact, PeriodError, canonical_digest, is_digest, text, utc};

const MAX_EXACT_JSON_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Definition {
    pub(super) control: String,
    pub(super) system: String,
    pub(super) owner: String,
    pub(super) risk: String,
    pub(super) corrective_action_route: String,
    pub(super) governance: Artifact,
    pub(super) access_policy: Artifact,
    /// Named exactly when a stream has a site register as its source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) site_policy: Option<Artifact>,
    pub(super) period: String,
    pub(super) window: Window,
    streams: Vec<Stream>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Window {
    pub(super) start: String,
    pub(super) end: String,
}

impl Window {
    fn bounds(&self) -> Result<(OffsetDateTime, OffsetDateTime), PeriodError> {
        let start = utc(&self.start)?;
        let end = utc(&self.end)?;
        if start >= end {
            return Err(PeriodError::Invalid);
        }
        Ok((start, end))
    }
}

impl Definition {
    /// The stream ID, source and scope of each approved access stream.
    pub(super) fn access_scopes(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.streams
            .iter()
            .filter_map(|stream| match &stream.source {
                Scope::Access { source, scope } => {
                    Some((stream.id.as_str(), source.as_str(), scope.as_str()))
                }
                _ => None,
            })
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stream {
    id: String,
    provider: String,
    source: Scope,
    query: String,
    method: Method,
}

#[derive(Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Scope {
    Change {
        repository: String,
    },
    Deployment {
        repository: String,
        environment: String,
    },
    Access {
        source: String,
        scope: String,
    },
    SiteChange {
        source: String,
        scope: String,
    },
    SiteDeployment {
        source: String,
        scope: String,
    },
}

impl Scope {
    fn kind(&self) -> Kind {
        match self {
            Self::Change { .. } | Self::SiteChange { .. } => Kind::Change,
            Self::Deployment { .. } | Self::SiteDeployment { .. } => Kind::Deployment,
            Self::Access { .. } => Kind::Access,
        }
    }

    fn is_site(&self) -> bool {
        matches!(self, Self::SiteChange { .. } | Self::SiteDeployment { .. })
    }

    fn valid(&self) -> bool {
        match self {
            Self::Change { repository } => text(repository),
            Self::Deployment {
                repository,
                environment,
            } => text(repository) && text(environment),
            Self::Access { source, scope }
            | Self::SiteChange { source, scope }
            | Self::SiteDeployment { source, scope } => text(source) && text(scope),
        }
    }

    #[implements("FR-110-AC-1", "FR-110-AC-15")]
    fn matches(&self, facts: &Facts) -> bool {
        match (self, facts) {
            (
                Self::Change { repository },
                Facts::Change {
                    repository: got,
                    author_event,
                },
            ) => got == repository && text(author_event),
            (
                Self::Deployment {
                    repository,
                    environment,
                },
                Facts::Deployment {
                    repository: got,
                    environment: got_env,
                    deployment_id,
                    status_id,
                    tag,
                    commit,
                },
            ) => {
                got == repository
                    && got_env == environment
                    && (1..=MAX_EXACT_JSON_INTEGER).contains(deployment_id)
                    && (1..=MAX_EXACT_JSON_INTEGER).contains(status_id)
                    && is_tag_name(tag)
                    && is_commit_hash(commit)
            }
            (Self::Access { source, scope }, Facts::Access(got)) => {
                &got.source == source
                    && &got.scope == scope
                    && [&got.actor, &got.principal, &got.permission]
                        .into_iter()
                        .all(|value| text(value))
                    && got.ends_grant.is_some() == (got.action == AccessAction::Removal)
                    && got.ends_grant.as_deref().is_none_or(text)
            }
            (Self::SiteChange { source, scope }, Facts::SiteChange(got))
            | (Self::SiteDeployment { source, scope }, Facts::SiteDeployment(got)) => {
                &got.source == source && &got.scope == scope && got.valid_items()
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Change,
    Deployment,
    Access,
}

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EventKey {
    pub(super) kind: Kind,
    pub(super) stream: String,
    pub(super) id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    pub(super) key: EventKey,
    pub(super) occurred_at: String,
    pub(super) evidence: Artifact,
    pub(super) facts: Facts,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Facts {
    Change {
        repository: String,
        author_event: String,
    },
    Deployment {
        repository: String,
        environment: String,
        deployment_id: u64,
        status_id: u64,
        tag: String,
        commit: String,
    },
    Access(AccessFacts),
    SiteChange(SiteFacts),
    SiteDeployment(SiteFacts),
}

/// What a site register says about one change or deployment. The event ID is
/// the native record ID.
#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SiteFacts {
    source: String,
    scope: String,
    items: Vec<String>,
}

impl SiteFacts {
    fn valid_items(&self) -> bool {
        let distinct: BTreeSet<_> = self.items.iter().collect();
        !self.items.is_empty()
            && distinct.len() == self.items.len()
            && self.items.iter().all(|item| text(item))
    }
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AccessFacts {
    source: String,
    scope: String,
    pub(super) area: AccessArea,
    pub(super) principal: String,
    pub(super) permission: String,
    actor: String,
    pub(super) action: AccessAction,
    /// The event ID, in the same stream, of the grant that a removal ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ends_grant: Option<String>,
}

/// A grant of the population that no removal names.
#[derive(Serialize)]
pub(super) struct HeldGrant<'a> {
    event: &'a EventKey,
    source: &'a str,
    scope: &'a str,
    area: &'a AccessArea,
    principal: &'a str,
    permission: &'a str,
    granted_by: &'a str,
    granted_at: &'a str,
}

#[derive(Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum AccessArea {
    Code,
    Production,
    Data,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum AccessAction {
    Grant,
    Removal,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Method {
    Paginated,
    Checkpoint,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    stream: String,
    provider: String,
    source: Scope,
    query: String,
    window: Window,
    read: Artifact,
    completion: Completion,
    members: Vec<Member>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Member {
    id: String,
    digest: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Completion {
    Paginated {
        first_page: bool,
        contiguous: bool,
        terminal_page: bool,
        finalized_through: String,
        terminal: Artifact,
    },
    Checkpoint {
        contiguous: bool,
        finalized_through: String,
        expected_start: Artifact,
        high_water: Artifact,
    },
    Incomplete,
}

impl Completion {
    fn finalized(&self, method: &Method, end: OffsetDateTime) -> Result<bool, PeriodError> {
        let (correct_method, finished, cutoff, first, last) = match self {
            Self::Incomplete => return Ok(false),
            Self::Paginated {
                first_page,
                contiguous,
                terminal_page,
                finalized_through,
                terminal,
            } => (
                *method == Method::Paginated,
                *first_page && *contiguous && *terminal_page,
                finalized_through,
                terminal,
                None,
            ),
            Self::Checkpoint {
                contiguous,
                finalized_through,
                expected_start,
                high_water,
            } => (
                *method == Method::Checkpoint,
                *contiguous,
                finalized_through,
                expected_start,
                Some(high_water),
            ),
        };
        if !correct_method || !first.valid() || last.is_some_and(|artifact| !artifact.valid()) {
            return Err(PeriodError::Invalid);
        }
        Ok(finished && utc(cutoff)? >= end)
    }
}

#[derive(Serialize)]
struct Issue<'a> {
    stream: &'a str,
    window: Window,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    change: Option<&'a str>,
}

#[derive(Serialize)]
pub(super) struct Collection<'a> {
    receipts: &'a [Receipt],
    issues: Vec<Issue<'a>>,
}

pub(super) struct Population<'a> {
    pub(super) definition: &'a Definition,
    pub(super) definition_digest: &'a str,
    pub(super) digest: String,
    pub(super) events: BTreeMap<&'a EventKey, &'a Event>,
    pub(super) collection: Collection<'a>,
}

type TimedEvents<'a> = BTreeMap<(OffsetDateTime, &'a str), &'a str>;

impl Definition {
    #[implements("FR-110-AC-1", "FR-110-AC-15")]
    fn roster(&self) -> Result<BTreeMap<&str, &Stream>, PeriodError> {
        if [
            &self.control,
            &self.system,
            &self.owner,
            &self.risk,
            &self.corrective_action_route,
            &self.period,
        ]
        .into_iter()
        .any(|field| !text(field))
            || !self.governance.valid()
            || !self.access_policy.valid()
            || self
                .site_policy
                .as_ref()
                .is_some_and(|policy| !policy.valid())
        {
            return Err(PeriodError::Invalid);
        }
        let mut roster = BTreeMap::new();
        let mut sources = BTreeSet::new();
        let mut kinds = BTreeSet::new();
        let mut has_site = false;
        for stream in &self.streams {
            if [&stream.id, &stream.provider, &stream.query]
                .into_iter()
                .any(|field| !text(field))
                || !stream.source.valid()
                || roster.insert(stream.id.as_str(), stream).is_some()
                || !sources.insert((&stream.provider, &stream.source))
            {
                return Err(PeriodError::Invalid);
            }
            kinds.insert(stream.source.kind());
            has_site |= stream.source.is_site();
        }
        if kinds != BTreeSet::from([Kind::Change, Kind::Deployment, Kind::Access])
            || has_site != self.site_policy.is_some()
        {
            return Err(PeriodError::Invalid);
        }
        Ok(roster)
    }
}

impl<'a> Population<'a> {
    #[implements("FR-110-AC-1", "FR-110-AC-2", "FR-110-AC-7")]
    pub(super) fn new(
        definition: &'a Definition,
        definition_digest: &'a str,
        events: &'a [Event],
        receipts: &'a mut [Receipt],
    ) -> Result<Self, PeriodError> {
        let period = definition.window.bounds()?;
        let roster = definition.roster()?;
        let mut by_key = BTreeMap::new();
        let mut by_time: BTreeMap<&str, TimedEvents<'a>> = BTreeMap::new();
        for event in events {
            let Some(stream) = roster.get(event.key.stream.as_str()) else {
                return Err(PeriodError::Invalid);
            };
            let time = utc(&event.occurred_at)?;
            if time < period.0
                || time >= period.1
                || event.key.kind != stream.source.kind()
                || !text(&event.key.id)
                || !event.evidence.valid()
                || !stream.source.matches(&event.facts)
                || by_key.insert(&event.key, event).is_some()
            {
                return Err(PeriodError::Invalid);
            }
            if let Facts::Deployment { status_id, .. } = &event.facts
                && event.key.id != status_id.to_string()
            {
                return Err(PeriodError::Invalid);
            }
            by_time
                .entry(event.key.stream.as_str())
                .or_default()
                .insert(
                    (time, event.key.id.as_str()),
                    event.evidence.digest.as_str(),
                );
        }

        check_ended_grants(&by_key)?;
        let collection = collect(&roster, &by_time, receipts, period)?;
        let digest = identity(definition_digest, &by_key, &collection)?;
        Ok(Self {
            definition,
            definition_digest,
            digest,
            events: by_key,
            collection,
        })
    }

    /// Report each change that a release lists, was authored within the period
    /// and is absent from the change population of the release's repository. An
    /// absence is reported on the repository's change stream, or on the
    /// deployment's stream when the roster has none.
    #[implements("FR-110-AC-2")]
    pub(super) fn reconcile_releases<'c, L>(
        &mut self,
        releases: impl IntoIterator<Item = (&'a str, &'a EventKey, L)>,
    ) -> Result<(), PeriodError>
    where
        'c: 'a,
        L: IntoIterator<Item = (&'c str, Option<OffsetDateTime>)>,
    {
        let definition = self.definition;
        let (start, end) = definition.window.bounds()?;
        let mut streams = BTreeMap::new();
        for stream in &definition.streams {
            if let Scope::Change { repository } = &stream.source {
                streams
                    .entry(repository.as_str())
                    .or_insert(stream.id.as_str());
            }
        }
        let collected: BTreeSet<(&str, &str)> = self
            .events
            .values()
            .filter_map(|&event| match &event.facts {
                Facts::Change { repository, .. } => {
                    Some((repository.as_str(), event.key.id.as_str()))
                }
                _ => None,
            })
            .collect();
        let mut named: BTreeSet<(&str, &str)> = self
            .collection
            .issues
            .iter()
            .filter_map(|issue| issue.change.map(|change| (issue.stream, change)))
            .collect();
        let found = self.collection.issues.len();
        for (repository, deployment, listed) in releases {
            let stream = streams
                .get(repository)
                .copied()
                .unwrap_or(deployment.stream.as_str());
            for (id, authored) in listed {
                let outside = authored.is_some_and(|at| at < start || at >= end);
                if !outside && !collected.contains(&(repository, id)) && named.insert((stream, id))
                {
                    let mut absent = issue(stream, start, end, "release_change_missing")?;
                    absent.change = Some(id);
                    self.collection.issues.push(absent);
                }
            }
        }
        if self.collection.issues.len() != found {
            self.digest = identity(self.definition_digest, &self.events, &self.collection)?;
        }
        Ok(())
    }

    pub(super) fn collected(&self) -> bool {
        self.collection.issues.is_empty()
    }

    /// Grants that no removal of the period names.
    #[implements("FR-110-AC-11")]
    pub(super) fn grants_held(&self) -> Vec<HeldGrant<'a>> {
        let ended: BTreeSet<(&str, &str)> = self
            .events
            .values()
            .filter_map(|event| match &event.facts {
                Facts::Access(facts) => facts
                    .ends_grant
                    .as_deref()
                    .map(|grant| (event.key.stream.as_str(), grant)),
                _ => None,
            })
            .collect();
        self.events
            .values()
            .filter_map(|&event| match &event.facts {
                Facts::Access(facts)
                    if facts.action == AccessAction::Grant
                        && !ended.contains(&(event.key.stream.as_str(), event.key.id.as_str())) =>
                {
                    Some(HeldGrant {
                        event: &event.key,
                        source: &facts.source,
                        scope: &facts.scope,
                        area: &facts.area,
                        principal: &facts.principal,
                        permission: &facts.permission,
                        granted_by: &facts.actor,
                        granted_at: &event.occurred_at,
                    })
                }
                _ => None,
            })
            .collect()
    }
}

/// A removal that names a grant of this period must name an earlier grant of
/// the same access. A grant made before the period is not in the population.
#[implements("FR-110-AC-11")]
fn check_ended_grants(events: &BTreeMap<&EventKey, &Event>) -> Result<(), PeriodError> {
    for event in events.values() {
        let Facts::Access(removal) = &event.facts else {
            continue;
        };
        let Some(id) = &removal.ends_grant else {
            continue;
        };
        let key = EventKey {
            kind: Kind::Access,
            stream: event.key.stream.clone(),
            id: id.clone(),
        };
        let Some(named) = events.get(&key) else {
            continue;
        };
        let same_access = matches!(&named.facts, Facts::Access(grant)
            if grant.action == AccessAction::Grant
                && grant.area == removal.area
                && grant.principal == removal.principal
                && grant.permission == removal.permission);
        if !same_access || utc(&named.occurred_at)? >= utc(&event.occurred_at)? {
            return Err(PeriodError::Invalid);
        }
    }
    Ok(())
}

/// The population identity over exactly what the report carries.
fn identity(
    definition_digest: &str,
    events: &BTreeMap<&EventKey, &Event>,
    collection: &Collection<'_>,
) -> Result<String, PeriodError> {
    canonical_digest(&(
        "engineering-assurance.control-period-population/v1",
        definition_digest,
        events.values().collect::<Vec<_>>(),
        collection,
    ))
}

fn issue<'a>(
    stream: &'a str,
    start: OffsetDateTime,
    end: OffsetDateTime,
    reason: &'static str,
) -> Result<Issue<'a>, PeriodError> {
    let format = |time: OffsetDateTime| time.format(&Rfc3339).map_err(|_| PeriodError::Encoding);
    Ok(Issue {
        stream,
        window: Window {
            start: format(start)?,
            end: format(end)?,
        },
        reason,
        change: None,
    })
}

fn membership_matches(
    receipt: &Receipt,
    events: &TimedEvents<'_>,
    start: OffsetDateTime,
    end: OffsetDateTime,
) -> bool {
    let expected: BTreeMap<_, _> = events
        .range((start, "")..(end, ""))
        .map(|((_, key), digest)| (*key, *digest))
        .collect();
    receipt
        .members
        .iter()
        .map(|member| (member.id.as_str(), member.digest.as_str()))
        .eq(expected)
}

#[implements("FR-110-AC-2")]
fn collect<'a>(
    roster: &BTreeMap<&'a str, &Stream>,
    events: &BTreeMap<&str, TimedEvents<'_>>,
    receipts: &'a mut [Receipt],
    (period_start, period_end): (OffsetDateTime, OffsetDateTime),
) -> Result<Collection<'a>, PeriodError> {
    for receipt in &mut *receipts {
        receipt
            .members
            .sort_unstable_by(|left, right| left.id.cmp(&right.id));
        if receipt
            .members
            .iter()
            .any(|member| !text(&member.id) || !is_digest(&member.digest))
            || receipt
                .members
                .windows(2)
                .any(|pair| pair[0].id == pair[1].id)
            || !receipt.read.valid()
            || !roster.contains_key(receipt.stream.as_str())
        {
            return Err(PeriodError::Invalid);
        }
        receipt.window.bounds()?;
    }
    // A canonical UTC timestamp's byte order agrees with time except at
    // fractional seconds, so use the parsed instant for ordering.
    let mut ordered: Vec<_> = receipts
        .iter()
        .map(|receipt| {
            Ok((
                receipt.stream.as_str(),
                utc(&receipt.window.start)?,
                receipt,
            ))
        })
        .collect::<Result<_, PeriodError>>()?;
    ordered.sort_unstable_by_key(|(stream, start, _)| (*stream, *start));
    let mut cursor = ordered.into_iter().peekable();
    let mut issues = Vec::new();
    let empty = BTreeMap::new();
    for (&id, stream) in roster {
        let mut covered_until = period_start;
        while cursor.peek().is_some_and(|(stream, _, _)| *stream == id) {
            let Some((_, start, receipt)) = cursor.next() else {
                break;
            };
            let end = utc(&receipt.window.end)?;
            if start < covered_until
                || end > period_end
                || receipt.source != stream.source
                || receipt.provider != stream.provider
                || receipt.query != stream.query
            {
                return Err(PeriodError::Invalid);
            }
            if covered_until < start {
                issues.push(issue(id, covered_until, start, "missing_interval")?);
            }
            if !receipt.completion.finalized(&stream.method, end)? {
                issues.push(issue(id, start, end, "collection_not_finalized")?);
            }
            if !membership_matches(receipt, events.get(id).unwrap_or(&empty), start, end) {
                issues.push(issue(id, start, end, "membership_mismatch")?);
            }
            covered_until = end;
        }
        if covered_until < period_end {
            issues.push(issue(id, covered_until, period_end, "missing_interval")?);
        }
    }

    drop(cursor);
    receipts.sort_by(|left, right| {
        left.stream
            .cmp(&right.stream)
            .then_with(|| left.window.start.cmp(&right.window.start))
    });
    Ok(Collection { receipts, issues })
}
