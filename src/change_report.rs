// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The two baseline identifiers of a change report in a release commit, and the
//! outcome of checking them (FR-103).
//!
//! The module is pure. It reads the identifiers from the Markdown structure of
//! the report, so text in frontmatter, code, quotations or another section
//! supplies none. It interprets nothing else in the report.

use ix_trace_rs::implements;
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use serde::Serialize;

use crate::release::{Check, frontmatter};
use crate::release_history::is_commit_hash;

const SECTION: &str = "Releases";
const PREVIOUS_BASELINE: &str = "Previous baseline";
const CURRENT_BASELINE: &str = "Current baseline";

/// The two baselines of a release pair. Git always gives both; a report gives
/// `None` for an identifier that is missing, malformed or ambiguous.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct BaselinePair {
    /// The single parent of the previous release commit.
    pub previous_baseline_commit: Option<String>,
    /// The single parent of the current release commit.
    pub baseline_commit: Option<String>,
}

/// The `change_report` member of a release verdict.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeReport {
    /// The release record names no change report.
    Absent,
    /// The release record names a change report.
    #[serde(untagged)]
    Named {
        /// The report path in the record.
        path: String,
        /// The first failed check, or that every check passed.
        #[serde(flatten)]
        outcome: ReportOutcome,
    },
}

/// The result of checking a named change report.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status")]
pub enum ReportOutcome {
    /// Every report check passed.
    #[serde(rename = "present")]
    Present,
    /// The release commit does not add the report as a regular file.
    #[serde(rename = "change_report_missing")]
    Missing,
    /// The previous tag names no release that the current baseline follows.
    #[serde(rename = "change_report_previous_invalid")]
    PreviousInvalid,
    /// The report does not name the baselines git gives.
    #[serde(rename = "change_report_mismatch")]
    Mismatch {
        /// The baselines git gives.
        expected: BaselinePair,
        /// The baselines the report names.
        found: BaselinePair,
    },
}

impl ReportOutcome {
    /// Compares the committed report with the baselines git gives.
    #[implements("FR-103-AC-2", "FR-103-AC-3", "FR-103-AC-7")]
    #[must_use]
    pub fn of_report(report: &[u8], previous_baseline: &str, baseline: &str) -> Self {
        let expected = BaselinePair {
            previous_baseline_commit: Some(previous_baseline.to_owned()),
            baseline_commit: Some(baseline.to_owned()),
        };
        let found = named_baselines(report);
        if found == expected {
            Self::Present
        } else {
            Self::Mismatch { expected, found }
        }
    }

    /// The reason this outcome gives for a release not being released.
    #[must_use]
    pub const fn failed_check(&self) -> Option<Check> {
        match self {
            Self::Present => None,
            Self::Missing => Some(Check::ChangeReportMissing),
            Self::PreviousInvalid => Some(Check::ChangeReportPreviousInvalid),
            Self::Mismatch { .. } => Some(Check::ChangeReportMismatch),
        }
    }
}

/// The baseline identifiers in the `Releases` section of `report`.
#[implements("FR-103-AC-7")]
#[must_use]
pub fn named_baselines(report: &[u8]) -> BaselinePair {
    let Ok(report) = std::str::from_utf8(report) else {
        return BaselinePair::default();
    };
    let section = ReleasesSection::read(body(report));
    if section.headings != 1 || !section.heading_as_written {
        return BaselinePair::default();
    }
    BaselinePair {
        previous_baseline_commit: section.previous.identifier(),
        baseline_commit: section.current.identifier(),
    }
}

/// The Markdown after the frontmatter, or the whole document without one.
fn body(document: &str) -> &str {
    let Some(yaml) = frontmatter(document) else {
        return document;
    };
    let opening = document.find('\n').map_or(0, |end| end + 1);
    let closing = &document[opening + yaml.len()..];
    closing.split_once('\n').map_or("", |(_, body)| body)
}

/// The list items that carry one label.
#[derive(Default)]
struct Field {
    items: usize,
    identifier: Option<String>,
}

impl Field {
    fn add(&mut self, identifier: Option<String>) {
        self.items += 1;
        self.identifier = identifier;
    }

    fn identifier(self) -> Option<String> {
        self.identifier.filter(|_| self.items == 1)
    }
}

/// The text that opens one list item: its first paragraph or heading.
#[derive(Default)]
struct ItemText {
    text: String,
    without_code: String,
    ended: bool,
}

impl ItemText {
    fn push(&mut self, text: &str, code: bool) {
        if !self.ended {
            self.text.push_str(text);
            if !code {
                self.without_code.push_str(text);
            }
        }
    }

    /// Whether the text before the first colon is `label`, also when the
    /// identifier follows it as code without a colon.
    fn has_label(&self, label: &str) -> bool {
        [&self.text, &self.without_code]
            .into_iter()
            .any(|text| text.split(':').next().is_some_and(|it| it.trim() == label))
    }
}

/// An open list item.
struct OpenItem<'a> {
    source: &'a str,
    /// An item of a top-level unordered list.
    direct: bool,
    /// An item inside a block quote.
    quoted: bool,
    text: ItemText,
}

/// What the document says in its top-level `Releases` sections.
#[derive(Default)]
struct ReleasesSection {
    headings: usize,
    heading_as_written: bool,
    previous: Field,
    current: Field,
}

impl ReleasesSection {
    fn read(body: &str) -> Self {
        let mut section = Self::default();
        let mut inside = false;
        // The open elements, outermost first, and how many are block quotes.
        let mut open: Vec<Tag<'_>> = Vec::new();
        let mut quotes = 0_usize;
        let mut heading = String::new();
        let mut items: Vec<OpenItem<'_>> = Vec::new();
        for (event, range) in Parser::new(body).into_offset_iter() {
            let (text, code) = match &event {
                Event::Text(text) => (text.as_ref(), false),
                Event::Code(text) => (text.as_ref(), true),
                Event::SoftBreak | Event::HardBreak => (" ", false),
                _ => ("", false),
            };
            if matches!(open.first(), Some(Tag::Heading { .. })) {
                heading.push_str(text);
            }
            if let Some(item) = items.last_mut() {
                item.text.push(text, code);
                item.text.ended |= ends_item_text(&event);
            }
            match event {
                Event::Start(tag) => {
                    if matches!(tag, Tag::BlockQuote(_)) {
                        quotes += 1;
                    }
                    if matches!(tag, Tag::Item) {
                        items.push(OpenItem {
                            source: body.get(range).unwrap_or_default(),
                            direct: matches!(open.as_slice(), [Tag::List(None)]),
                            quoted: quotes > 0,
                            text: ItemText::default(),
                        });
                    }
                    open.push(tag);
                }
                Event::End(end) => {
                    open.pop();
                    match end {
                        TagEnd::BlockQuote(_) => quotes -= 1,
                        TagEnd::Item => {
                            if let Some(item) = items.pop()
                                && inside
                            {
                                section.add(&item);
                            }
                        }
                        TagEnd::Heading(level) if open.is_empty() => {
                            if level <= HeadingLevel::H2 {
                                inside = level == HeadingLevel::H2 && heading.trim() == SECTION;
                            }
                            if level == HeadingLevel::H2 && inside {
                                section.headings += 1;
                                section.heading_as_written = starts_line(body, range.start)
                                    && body.get(range).and_then(only_line) == Some("## Releases");
                            }
                            heading.clear();
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        section
    }

    /// Counts a labelled item, wherever its list is nested, and keeps the
    /// identifier only of an item in the required form.
    fn add(&mut self, item: &OpenItem<'_>) {
        if item.quoted {
            return;
        }
        for (label, field) in [
            (PREVIOUS_BASELINE, &mut self.previous),
            (CURRENT_BASELINE, &mut self.current),
        ] {
            if item.text.has_label(label) {
                field.add(
                    only_line(item.source)
                        .filter(|_| item.direct)
                        .and_then(|line| line.strip_prefix("- "))
                        .and_then(|line| line.strip_prefix(label))
                        .and_then(|line| line.strip_prefix(": `"))
                        .and_then(|line| line.strip_suffix('`'))
                        .filter(|id| is_commit_hash(id))
                        .map(str::to_owned),
                );
            }
        }
    }
}

/// Whether `event` ends the first paragraph or heading of the open list item.
const fn ends_item_text(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Start(Tag::List(_) | Tag::BlockQuote(_) | Tag::CodeBlock(_) | Tag::HtmlBlock)
            | Event::End(TagEnd::Paragraph | TagEnd::Heading(_))
    )
}

/// Whether a line of `text` starts at `offset`.
fn starts_line(text: &str, offset: usize) -> bool {
    text.get(..offset)
        .is_some_and(|before| before.is_empty() || before.ends_with('\n'))
}

/// The one line of `source` without its line ending, or `None` when another
/// line of it is not blank.
fn only_line(source: &str) -> Option<&str> {
    let (line, rest) = source.split_once('\n').unwrap_or((source, ""));
    rest.trim()
        .is_empty()
        .then(|| line.strip_suffix('\r').unwrap_or(line))
}
