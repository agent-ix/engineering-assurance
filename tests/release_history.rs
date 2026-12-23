// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Unit tests for the `release-history` request rules and record path grammar
//! (FR-052), and for the reading of git's tree comparison (FR-102).

use engineering_assurance::release_changes::{ChangedPath, ComparisonError, changed_paths};
use engineering_assurance::release_history::{
    RecordPath, change_requests_of, is_commit_hash, is_jira_site, is_linear_issue,
    is_linear_workspace, is_records_dir, is_tag_name, record_of_path,
};
use ix_trace_rs::trace;
use serde_json::json;

#[trace("FR-052-AC-11", "FR-052-AC-17")]
#[test]
fn tc_513_the_record_id_is_one_to_256_bytes_and_the_revision_is_an_unsigned_integer_from_one() {
    let long = "k".repeat(256);
    let too_long = "k".repeat(257);
    assert_eq!(
        record_of_path("records", format!("records/{long}/1.json").as_bytes()),
        RecordPath::Record(long.as_str(), 1)
    );
    assert_eq!(
        record_of_path("records/", b"records/a/18446744073709551615.json"),
        RecordPath::Record("a", u64::MAX)
    );
    for path in [
        format!("records/{too_long}/1.json"),
        "records/../1.json".to_owned(),
        "records/./1.json".to_owned(),
        "records//1.json".to_owned(),
        "records/a/0.json".to_owned(),
        "records/a/01.json".to_owned(),
        "records/a/-1.json".to_owned(),
        "records/a/.json".to_owned(),
        "other/a/1.json".to_owned(),
        "records-x/a/1.json".to_owned(),
    ] {
        assert_eq!(
            record_of_path("records", path.as_bytes()),
            RecordPath::NotARecord,
            "{path}"
        );
    }
    assert_eq!(
        record_of_path("records", b"records/a/18446744073709551616.json"),
        RecordPath::Unrepresentable
    );
    assert_eq!(
        record_of_path("records", b"records/\xff/1.json"),
        RecordPath::Unrepresentable
    );
    assert_eq!(
        record_of_path("records", b"records/\xff/x.json"),
        RecordPath::NotARecord
    );
}

#[trace("FR-052-AC-12")]
#[test]
fn tc_514_request_values_outside_the_grammar_are_not_accepted() {
    assert!(is_commit_hash(&"a".repeat(40)));
    assert!(is_commit_hash(&"0".repeat(64)));
    for hash in [
        "",
        "main",
        &"a".repeat(39),
        &"A".repeat(40),
        &"g".repeat(40),
    ] {
        assert!(!is_commit_hash(hash), "{hash}");
    }
    assert!(is_records_dir("records") && is_records_dir("a/b/"));
    for dir in ["", "/a", "a/../b", "a/*", "-a", "a//b", "."] {
        assert!(!is_records_dir(dir), "{dir}");
    }
    assert!(is_tag_name("v1.0") && is_tag_name("rel/1"));
    assert!(is_tag_name("v{1}"));
    for tag in [
        "", "-v", "v^{tree}", "a..b", "a b", "v~1", "a:b", "v1/", "a@{1}", "a\u{7}",
    ] {
        assert!(!is_tag_name(tag), "{tag}");
    }
}

#[trace("FR-052-AC-18")]
#[test]
fn tc_519_the_linear_change_request_grammar() {
    for good in ["a", "example-co", "co2", &"a".repeat(64)] {
        assert!(is_linear_workspace(good), "{good}");
    }
    for bad in ["", "-co", "Example", "ex_co", "ex.co", &"a".repeat(65)] {
        assert!(!is_linear_workspace(bad), "{bad}");
    }
    for good in ["A-1", "ENG-12", "ABCDEFGHIJ-999999999", "E2E-3"] {
        assert!(is_linear_issue(good), "{good}");
    }
    for bad in [
        "",
        "ENG",
        "ENG-",
        "-1",
        "eng-1",
        "ENG-01",
        "ENG-0",
        "1EN-1",
        "ABCDEFGHIJK-1",
        "ENG-1234567890",
        "ENG-1-2",
        "ENG 1",
    ] {
        assert!(!is_linear_issue(bad), "{bad}");
    }

    assert_eq!(
        change_requests_of(br#"{"record_id":"r"}"#),
        Some(Vec::new())
    );
    let two = change_requests_of(
        br#"{"change_requests":[{"tracker":"linear","workspace":"example-co","issue":"APP-2"},{"tracker":"linear","workspace":"example-co","issue":"ENG-9"}]}"#,
    )
    .expect("two links");
    assert_eq!(
        serde_json::to_value(two).unwrap(),
        json!([
            {"tracker":"linear","workspace":"example-co","issue":"APP-2"},
            {"tracker":"linear","workspace":"example-co","issue":"ENG-9"}
        ])
    );
    let same_issue = change_requests_of(
        br#"{"change_requests":[{"tracker":"linear","workspace":"a","issue":"ENG-9"},{"tracker":"linear","workspace":"b","issue":"ENG-9"}]}"#,
    )
    .expect("the same issue identifier in different workspaces");
    assert_eq!(
        serde_json::to_value(same_issue).unwrap(),
        json!([
            {"tracker":"linear","workspace":"a","issue":"ENG-9"},
            {"tracker":"linear","workspace":"b","issue":"ENG-9"}
        ])
    );
    for bad in [
        &b"not json"[..],
        b"[]",
        br#"{"change_requests":[]}"#,
        br#"{"change_requests":null}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"example-co"}]}"#,
        br#"{"change_requests":[["linear","example-co","ENG-1"]]}"#,
        br#"{"change_requests":[{"tracker":"jira","tracker":"linear","workspace":"example-co","issue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"example-co","issue":"ENG-1","\u0069ssue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"example-co","issue":"ENG-1"}],"change_requests":[{"tracker":"linear","workspace":"example-co","issue":"ENG-2"}]}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"example-co","issue":"ENG-1"},{"tracker":"linear","workspace":"example-co","issue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"example-co","issue":"ENG-9"},{"tracker":"linear","workspace":"example-co","issue":"APP-2"}]}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"b","issue":"ENG-9"},{"tracker":"linear","workspace":"a","issue":"ENG-9"}]}"#,
    ] {
        assert_eq!(
            change_requests_of(bad),
            None,
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[trace("FR-052-AC-19")]
#[test]
fn jira_links_have_closed_tracker_specific_fields_and_canonical_order() {
    for good in ["a", "2", "example-co", &"a".repeat(63)] {
        assert!(is_jira_site(good), "{good}");
    }
    for bad in ["", "-a", "a-", "Example", "ex_co", "ex.co", &"a".repeat(64)] {
        assert!(!is_jira_site(bad), "{bad}");
    }
    let links = json!([
        { "tracker": "linear", "workspace": "example-co", "issue": "APP-2" },
        { "tracker": "jira", "site": "a", "issue": "ENG-9" },
        { "tracker": "jira", "site": "b", "issue": "ENG-9" },
        { "tracker": "linear", "workspace": "a", "issue": "ENG-9" }
    ]);
    let record = json!({ "change_requests": links });
    let parsed = change_requests_of(record.to_string().as_bytes()).expect("mixed links");
    assert_eq!(serde_json::to_value(parsed).unwrap(), links);

    for bad in [
        br#"{"change_requests":[{"tracker":"jira","issue":"ENG-1"}]}"#.as_slice(),
        br#"{"change_requests":[{"tracker":"jira","site":null,"issue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"a-","issue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"a","issue":null}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"a","issue":"ENG-01"}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"a","issue":"ENG-1","workspace":null}]}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"a","issue":"ENG-1","site":null}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"a","site":"b","issue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"a","issue":"ENG-1","url":"x"}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"a","issue":"ENG-1"},{"tracker":"jira","site":"a","issue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"jira","site":"b","issue":"ENG-1"},{"tracker":"jira","site":"a","issue":"ENG-1"}]}"#,
        br#"{"change_requests":[{"tracker":"linear","workspace":"a","issue":"ENG-1"},{"tracker":"jira","site":"a","issue":"ENG-1"}]}"#,
    ] {
        assert_eq!(change_requests_of(bad), None, "{}", String::from_utf8_lossy(bad));
    }
}

#[trace("FR-052-AC-6", "FR-052-AC-18")]
#[test]
fn tc_520_other_record_members_must_be_unambiguous_json() {
    assert_eq!(
        change_requests_of(br#"{"unrelated":[null,true,false,-1,1,1.5,"text",{"a":1},{"a":2}]}"#),
        Some(Vec::new()),
        "Other members have no release-history schema"
    );
    for bad in [
        &br#"{"other":1,"other":2}"#[..],
        br#"{"other":[{"key":1,"\u006bey":2}]}"#,
        br#"{"other":{"key":1,"key":2}}"#,
        br#"{"other":[1,]}"#,
    ] {
        assert_eq!(
            change_requests_of(bad),
            None,
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[trace("FR-102-AC-1", "FR-102-AC-4", "FR-102-AC-7")]
#[test]
fn the_tree_comparison_is_ordered_bounded_and_refused_when_unreadable() {
    let output = b"T\0z\0R087\0old\0b\0A\0\xff\0";
    let modified = ChangedPath::Modified { path: "z".into() };
    let renamed = ChangedPath::Renamed {
        path: "b".into(),
        from: "old".into(),
    };
    assert_eq!(changed_paths(b"", 1), Ok((vec![], false)));
    assert_eq!(
        changed_paths(b"T\0z\0R087\0old\0b\0", 2),
        Ok((vec![renamed.clone(), modified.clone()], false))
    );
    assert_eq!(
        changed_paths(output, 2),
        Ok((vec![renamed, modified.clone()], true)),
        "a path that is not reported need not be UTF-8"
    );
    assert_eq!(
        changed_paths(output, 3),
        Err(ComparisonError::PathUnrepresentable)
    );
    assert_eq!(
        changed_paths(b"R100\0\xff\0b\0", 1),
        Err(ComparisonError::PathUnrepresentable)
    );
    for bytes in [
        &b"A\0a"[..],
        b"A\0",
        b"R100\0a\0",
        b"C100\0a\0b\0",
        b"X\0a\0",
        b"\0",
    ] {
        assert_eq!(
            changed_paths(bytes, 1),
            Err(ComparisonError::Malformed),
            "{bytes:?}"
        );
    }
    assert_eq!(
        serde_json::to_value(&modified).expect("JSON"),
        json!({ "path": "z", "change": "modified" })
    );
}
