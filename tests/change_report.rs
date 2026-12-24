// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Unit tests for the baseline identifiers of a change report (FR-103).

use engineering_assurance::change_report::{
    BaselinePair, ChangeReport, ReportOutcome, named_baselines,
};
use engineering_assurance::release::Check;
use ix_trace_rs::trace;
use serde_json::json;

const PREVIOUS: &str = "1111111111111111111111111111111111111111";
const CURRENT: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn previous() -> String {
    format!("- Previous baseline: `{PREVIOUS}`\n")
}

fn current() -> String {
    format!("- Current baseline: `{CURRENT}`\n")
}

/// The previous and the current baseline that `report` names.
fn named(report: &str) -> (Option<String>, Option<String>) {
    let pair = named_baselines(report.as_bytes());
    (pair.previous_baseline_commit, pair.baseline_commit)
}

fn both() -> (Option<String>, Option<String>) {
    (Some(PREVIOUS.to_owned()), Some(CURRENT.to_owned()))
}

fn only_previous() -> (Option<String>, Option<String>) {
    (Some(PREVIOUS.to_owned()), None)
}

#[trace("FR-103-AC-2")]
#[test]
fn reads_the_two_items_of_the_releases_section() {
    let (previous, current) = (previous(), current());
    let tight = format!("## Releases\n\n{previous}{current}");
    let report = format!(
        "---\nid: REPORT-1\ntitle: Releases\n---\n\n# Release change report\n\nAn introduction.\n\n\
         ## Releases\n\n{previous}- Previous as of: `2026-01-01T00:00:00Z`\n{current}\
         - Previous baseline note: kept in the archive\n- Previous release tag: `v1`\n\n\
         ### Detail\n\n1. Something else\n\n## Gaps\n\nNone.\n"
    );
    for text in [
        tight.clone(),
        tight.replace('\n', "\r\n"),
        tight.trim_end().to_owned(),
        format!("## Releases\n{current}\n\n{previous}"),
        format!("## Releases\n\n### Pair\n\n{previous}\nText between.\n\n{current}"),
        report,
    ] {
        assert_eq!(named(&text), both(), "{text}");
    }
}

#[trace("FR-103-AC-7")]
#[test]
fn a_report_without_one_written_heading_names_nothing() {
    let items = format!("\n{}{}", previous(), current());
    for text in [
        String::new(),
        items.clone(),
        format!("# Releases\n{items}"),
        format!("### Releases\n{items}"),
        format!("## Release\n{items}"),
        format!("Releases\n--------\n{items}"),
        format!("## Releases ##\n{items}"),
        format!("## **Releases**\n{items}"),
        format!("  ## Releases\n{items}"),
        format!("> ## Releases\n{items}"),
        format!("- ## Releases\n{items}"),
        format!("```\n## Releases\n{items}```\n"),
        format!("<!--\n## Releases\n{items}-->\n"),
        format!("---\nnote: |\n  x\n## Releases\n{items}---\n\n# Report\n"),
        format!("## Releases\n{items}\n## Releases\n"),
        format!("## Releases\n{items}\n## Other\n\n## Releases\n{items}"),
        format!("## Releases\n{items}\nReleases\n---\n"),
        format!("## Releases\n\nNone.\n\n## Other\n{items}"),
        format!("## Releases\n\n# Other\n{items}"),
    ] {
        assert_eq!(named(&text), (None, None), "{text}");
    }
}

#[trace("FR-103-AC-7")]
#[test]
fn a_missing_repeated_or_malformed_item_names_no_identifier() {
    let (previous, current) = (previous(), current());
    let upper = "A".repeat(40);
    for other in [
        String::new(),
        // Not the required list item.
        format!("```\n{current}```\n"),
        format!("- ```\n  Current baseline: `{CURRENT}`\n  ```\n"),
        format!("\ntext\n\n    {current}"),
        format!("\n> {current}"),
        format!("\n<!-- {} -->\n", current.trim_end()),
        format!("\nCurrent baseline: `{CURRENT}`\n"),
        format!("\n1. Current baseline: `{CURRENT}`\n"),
        format!("\n* Current baseline: `{CURRENT}`\n"),
        format!("\ntext\n\n {current}"),
        format!("- Other\n  {current}"),
        format!("- Current baseline: `{CURRENT}`\n  and more\n"),
        format!("- Current baseline: `{CURRENT}`\n  - nested\n"),
        format!("- Current baseline: `{CURRENT}` \n"),
        // Not the identifier.
        format!("- Current baseline: {CURRENT}\n"),
        format!("- **Current baseline:** `{CURRENT}`\n"),
        format!("- current baseline: `{CURRENT}`\n"),
        "- Current baseline: `v2`\n".to_owned(),
        format!("- Current baseline: `{}`\n", &CURRENT[1..]),
        format!("- Current baseline: `{upper}`\n"),
        "- Current baseline:\n".to_owned(),
        // The label twice, whatever the form of the second.
        format!("{current}{current}"),
        format!("{current}- Current baseline: unknown\n"),
        format!("{current}- Current baseline\n"),
        format!("{current}- Current baseline `{CURRENT}`\n"),
        format!("{current}- **Current baseline**: `{CURRENT}`\n"),
        format!("{current}- `Current baseline`: `{CURRENT}`\n"),
        format!("{current}- Other\n  {current}"),
        format!("{current}\n1. Current baseline: `{CURRENT}`\n"),
        format!("{current}\n### Detail\n\n{current}"),
    ] {
        let text = format!("## Releases\n\n{previous}{other}");
        assert_eq!(named(&text), only_previous(), "{text}");
    }
    let quoted = format!("## Releases\n\n{previous}{current}\n> {current}\n```\n{current}```\n");
    assert_eq!(named(&quoted), both(), "quoted and fenced text is no item");
    let elsewhere = format!("## Releases\n\n{previous}{current}\n## Notes\n\n{current}");
    assert_eq!(named(&elsewhere), both(), "another section has no fields");
}

#[trace("FR-103-AC-7")]
#[test]
fn a_report_that_is_not_utf8_names_nothing() {
    let mut report = format!("## Releases\n\n{}{}", previous(), current()).into_bytes();
    assert_eq!(
        ReportOutcome::of_report(&report, PREVIOUS, CURRENT),
        ReportOutcome::Present
    );
    report.push(0xff);
    assert_eq!(named_baselines(&report), BaselinePair::default());
}

#[trace("FR-103-AC-7")]
#[test]
fn deep_nesting_is_read_without_exhausting_the_stack() {
    let report = format!(
        "{} x\n\n## Releases\n\n{}{}",
        ">".repeat(100_000),
        previous(),
        current()
    );
    assert_eq!(named(&report), both());
}

#[trace("FR-103-AC-1", "FR-103-AC-2", "FR-103-AC-3")]
#[test]
fn the_verdict_member_carries_the_first_failed_check() {
    let member = |outcome: ReportOutcome| {
        serde_json::to_value(ChangeReport::Named {
            path: "release/v2.changes.md".to_owned(),
            outcome,
        })
        .expect("JSON")
    };
    assert_eq!(
        serde_json::to_value(ChangeReport::Absent).expect("JSON"),
        json!("absent")
    );
    for (outcome, status, check) in [
        (ReportOutcome::Present, "present", None),
        (
            ReportOutcome::Missing,
            "change_report_missing",
            Some(Check::ChangeReportMissing),
        ),
        (
            ReportOutcome::PreviousInvalid,
            "change_report_previous_invalid",
            Some(Check::ChangeReportPreviousInvalid),
        ),
    ] {
        assert_eq!(outcome.failed_check(), check);
        if let Some(check) = check {
            assert_eq!(serde_json::to_value(check).expect("JSON"), json!(status));
        }
        assert_eq!(
            member(outcome),
            json!({ "path": "release/v2.changes.md", "status": status })
        );
    }

    let report = format!("## Releases\n\n{}", previous());
    let outcome = ReportOutcome::of_report(report.as_bytes(), CURRENT, PREVIOUS);
    assert_eq!(outcome.failed_check(), Some(Check::ChangeReportMismatch));
    assert_eq!(
        member(outcome),
        json!({
            "path": "release/v2.changes.md",
            "status": "change_report_mismatch",
            "expected": {
                "previous_baseline_commit": CURRENT,
                "baseline_commit": PREVIOUS,
            },
            "found": { "previous_baseline_commit": PREVIOUS, "baseline_commit": null },
        })
    );
}
