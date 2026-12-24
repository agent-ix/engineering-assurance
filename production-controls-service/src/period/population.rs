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
}

impl Scope {
    fn kind(&self) -> Kind {
        match self {
            Self::Change { .. } => Kind::Change,
            Self::Deployment { .. } => Kind::Deployment,
            Self::Access { .. } => Kind::Access,
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Change { repository } => text(repository),
            Self::Deployment {
                repository,
                environment,
            } => text(repository) && text(environment),
            Self::Access { source, scope } => text(source) && text(scope),
        }
    }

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
    stream: String,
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
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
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
        {
            return Err(PeriodError::Invalid);
        }
        let mut roster = BTreeMap::new();
        let mut sources = BTreeSet::new();
        let mut kinds = BTreeSet::new();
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
        }
        if kinds != BTreeSet::from([Kind::Change, Kind::Deployment, Kind::Access]) {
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

    /// Report each change that a release of `repository` lists, was authored
    /// within the period and is absent from the change population. An absence
    /// is reported on the repository's change stream, or on `deployment` when
    /// the roster has none.
    #[implements("FR-110-AC-2")]
    pub(super) fn reconcile_release<'c>(
        &mut self,
        repository: &str,
        deployment: &'a EventKey,
        listed: impl Iterator<Item = (&'c str, Option<OffsetDateTime>)>,
    ) -> Result<(), PeriodError>
    where
        'c: 'a,
    {
        let definition = self.definition;
        let (start, end) = definition.window.bounds()?;
        let stream = definition
            .streams
            .iter()
            .find(|stream| {
                matches!(&stream.source, Scope::Change { repository: got } if got == repository)
            })
            .map_or(deployment.stream.as_str(), |stream| stream.id.as_str());
        for (id, authored) in listed {
            let outside = authored.is_some_and(|at| at < start || at >= end);
            let collected = self.events.values().any(|event| {
                event.key.id == id
                    && matches!(&event.facts, Facts::Change { repository: got, .. } if got == repository)
            });
            let named = self
                .collection
                .issues
                .iter()
                .any(|issue| issue.stream == stream && issue.change == Some(id));
            if !outside && !collected && !named {
                let mut absent = issue(stream, start, end, "release_change_missing")?;
                absent.change = Some(id);
                self.collection.issues.push(absent);
                self.digest = identity(self.definition_digest, &self.events, &self.collection)?;
            }
        }
        Ok(())
    }

    pub(super) fn completeness(&self) -> &'static str {
        if self.collection.issues.is_empty() {
            "complete"
        } else {
            "incomplete"
        }
    }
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
