// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Request rules and the record path grammar of `release-history` (FR-052).
//!
//! The module is pure: it decides which strings are acceptable inputs and which
//! git paths name a change-assurance record. History walking stays in the
//! binary's git adapter.

use std::collections::BTreeSet;
use std::fmt;

use ix_trace_rs::implements;
use serde::de::{Error, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};

/// Most bytes a `record_id` path segment may have.
pub const MAX_RECORD_ID_BYTES: usize = 256;

/// Whether `value` is a full lowercase hexadecimal commit hash of 40 or 64 digits.
#[must_use]
pub fn is_commit_hash(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `dir` is an acceptable `records_dir`: a non-empty, repository-relative
/// directory with no empty, `.` or `..` segment, no glob character and no
/// leading `-`. One trailing `/` is allowed.
#[must_use]
pub fn is_records_dir(dir: &str) -> bool {
    let dir = dir.strip_suffix('/').unwrap_or(dir);
    !dir.starts_with('-')
        && !dir.is_empty()
        && !dir.chars().any(|c| c.is_control() || is_glob(c))
        && dir
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

fn is_glob(c: char) -> bool {
    matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '\\')
}

/// Whether `name` is usable as a tag name under `refs/tags/`: no revision
/// syntax, so that `refs/tags/<name>` can only name a ref.
#[must_use]
pub fn is_tag_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains("//")
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "*?[\\~^:".contains(c))
}

/// What a git path is, relative to `records_dir`.
#[derive(Debug, Eq, PartialEq)]
pub enum RecordPath<'a> {
    /// Not `<records_dir>/<record_id>/<revision>.json`: ignored.
    NotARecord,
    /// A record, with its `record_id` and its `revision`.
    Record(&'a str, u64),
    /// Fits the grammar but cannot be reported: the revision exceeds `u64::MAX`
    /// or the `record_id` is not UTF-8.
    Unrepresentable,
}

/// Classifies the git path `path` under `records_dir` by the exact grammar of FR-052.
#[must_use]
pub fn record_of_path<'a>(records_dir: &str, path: &'a [u8]) -> RecordPath<'a> {
    let dir = records_dir.strip_suffix('/').unwrap_or(records_dir);
    let Some(rest) = path
        .strip_prefix(dir.as_bytes())
        .and_then(|rest| rest.strip_prefix(b"/"))
    else {
        return RecordPath::NotARecord;
    };
    let Some(slash) = rest.iter().position(|byte| *byte == b'/') else {
        return RecordPath::NotARecord;
    };
    let (record_id, file) = (&rest[..slash], &rest[slash + 1..]);
    if record_id.is_empty()
        || record_id.len() > MAX_RECORD_ID_BYTES
        || matches!(record_id, b"." | b"..")
    {
        return RecordPath::NotARecord;
    }
    let Some(digits) = file.strip_suffix(b".json") else {
        return RecordPath::NotARecord;
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) || digits[0] == b'0' {
        return RecordPath::NotARecord;
    }
    let revision = std::str::from_utf8(digits)
        .ok()
        .and_then(|digits| digits.parse::<u64>().ok());
    match (std::str::from_utf8(record_id), revision) {
        (Ok(record_id), Some(revision)) => RecordPath::Record(record_id, revision),
        _ => RecordPath::Unrepresentable,
    }
}

/// The Linear tracker identifier.
pub const LINEAR_TRACKER: &str = "linear";
/// The Jira Cloud tracker identifier.
pub const JIRA_TRACKER: &str = "jira";

/// One tracker issue a change-assurance record links
/// (`ix://agent-ix/quoin/FR-063`, Change requests).
#[derive(Debug, Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "tracker", rename_all = "lowercase", deny_unknown_fields)]
pub enum ChangeRequest {
    /// A Linear issue.
    Linear {
        /// Linear workspace URL key.
        workspace: String,
        /// Tracker issue identifier.
        issue: String,
    },
    /// A Jira Cloud issue.
    Jira {
        /// Site label preceding `.atlassian.net`.
        site: String,
        /// Tracker issue identifier.
        issue: String,
    },
}

impl ChangeRequest {
    #[implements("FR-052-AC-18", "FR-052-AC-19")]
    fn valid(&self) -> bool {
        match self {
            Self::Linear { workspace, issue } => {
                is_linear_workspace(workspace) && is_linear_issue(issue)
            }
            Self::Jira { site, issue } => is_jira_site(site) && is_linear_issue(issue),
        }
    }

    #[implements("FR-052-AC-18", "FR-052-AC-19")]
    fn order_key(&self) -> (&str, &str, &str) {
        match self {
            Self::Linear { workspace, issue } => (issue, LINEAR_TRACKER, workspace),
            Self::Jira { site, issue } => (issue, JIRA_TRACKER, site),
        }
    }
}

/// Whether `value` is a Jira Cloud site label of 1 to 63 lowercase ASCII
/// letters, digits and interior hyphens.
#[must_use]
#[implements("FR-052-AC-19")]
pub fn is_jira_site(value: &str) -> bool {
    value.len() <= 63 && !value.ends_with('-') && is_linear_workspace(value)
}

/// Whether `value` is a Linear workspace URL key: 1 to 64 characters from
/// `a-z`, `0-9` and `-`, not starting with `-`.
#[must_use]
#[implements("FR-052-AC-18")]
pub fn is_linear_workspace(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Whether `value` is a tracker issue identifier `KEY-N`: `KEY` of 1 to 10
/// characters from `A-Z` and `0-9` starting with a letter, `N` of 1 to 9 digits
/// without a leading zero.
#[must_use]
#[implements("FR-052-AC-18", "FR-052-AC-19")]
pub fn is_linear_issue(value: &str) -> bool {
    value.split_once('-').is_some_and(|(team, number)| {
        (1..=10).contains(&team.len())
            && team
                .bytes()
                .next()
                .is_some_and(|byte| byte.is_ascii_uppercase())
            && team
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            && (1..=9).contains(&number.len())
            && !number.starts_with('0')
            && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// The `change_requests` of a record from its committed bytes, in the record's
/// order: `Some([])` when the record has no such member, and `None` when the
/// bytes are not a JSON object, contain duplicate object names or the member
/// breaks the grammar. No other member of the record is interpreted.
#[must_use]
#[implements("FR-052-AC-6", "FR-052-AC-14", "FR-052-AC-18", "FR-052-AC-19")]
pub fn change_requests_of(bytes: &[u8]) -> Option<Vec<ChangeRequest>> {
    let RecordLinks(requests) = serde_json::from_slice(bytes).ok()?;
    Some(requests)
}

/// A record is an object. Only the link member is retained.
struct RecordLinks(Vec<ChangeRequest>);

impl<'de> Deserialize<'de> for RecordLinks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RecordVisitor;

        impl<'de> Visitor<'de> for RecordVisitor {
            type Value = RecordLinks;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a record object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut names = BTreeSet::new();
                let mut requests = Vec::new();
                while let Some(name) = map.next_key::<String>()? {
                    let is_links = name == "change_requests";
                    if !names.insert(name) {
                        return Err(A::Error::custom("duplicate record member name"));
                    }
                    if is_links {
                        let entries: Vec<ChangeRequestObject> = map.next_value()?;
                        requests = entries.into_iter().map(|entry| entry.0).collect();
                        let valid = !requests.is_empty()
                            && requests.iter().all(ChangeRequest::valid)
                            // Strict ordering also excludes repeated links.
                            && requests.windows(2).all(|pair| {
                                matches!(pair, [left, right]
                                    if left.order_key() < right.order_key())
                            });
                        if !valid {
                            return Err(A::Error::custom("malformed change_requests"));
                        }
                    } else {
                        map.next_value::<UnambiguousJson>()?;
                    }
                }
                Ok(RecordLinks(requests))
            }
        }

        deserializer.deserialize_map(RecordVisitor)
    }
}

/// Require the closed object form, since derived struct deserializers also
/// accept positional JSON arrays. The derived type rejects unknown, missing
/// and duplicate field names.
struct ChangeRequestObject(ChangeRequest);

impl<'de> Deserialize<'de> for ChangeRequestObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;

        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = ChangeRequestObject;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a change request object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                ChangeRequest::deserialize(MapAccessDeserializer::new(map)).map(ChangeRequestObject)
            }
        }

        deserializer.deserialize_map(ObjectVisitor)
    }
}

/// Check JSON syntax and unique object names recursively without retaining
/// or interpreting the values of other record members.
struct UnambiguousJson;

impl<'de> Deserialize<'de> for UnambiguousJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct JsonVisitor;

        impl<'de> Visitor<'de> for JsonVisitor {
            type Value = UnambiguousJson;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("JSON with unique object names")
            }

            fn visit_bool<E: Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(UnambiguousJson)
            }

            fn visit_i64<E: Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(UnambiguousJson)
            }

            fn visit_u64<E: Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(UnambiguousJson)
            }

            fn visit_f64<E: Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(UnambiguousJson)
            }

            fn visit_str<E: Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(UnambiguousJson)
            }

            fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
                Ok(UnambiguousJson)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<UnambiguousJson>()?.is_some() {}
                Ok(UnambiguousJson)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut names = BTreeSet::new();
                while let Some(name) = map.next_key::<String>()? {
                    if !names.insert(name) {
                        return Err(A::Error::custom("duplicate object member name"));
                    }
                    map.next_value::<UnambiguousJson>()?;
                }
                Ok(UnambiguousJson)
            }
        }

        deserializer.deserialize_any(JsonVisitor)
    }
}
