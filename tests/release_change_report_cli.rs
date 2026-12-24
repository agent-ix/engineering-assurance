// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for the change report check of `release-verify`
//! (FR-103). Each test builds two releases in a fictional repository whose tags
//! are signed with a key generated inside the test.

use std::{fs, os::unix::fs::symlink};

use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "support/release_fixture.rs"]
mod release_fixture;

use release_fixture::{
    ALICE, Fixture, assert_not_released, commit_files, fixture, git, head, reasons, request,
    rewrite_tag, run_command, sign, standard,
};

const RECORD: &str = "release/REL-2.md";
const SNAPSHOT: &str = "release/REL-2.snapshot.json";
const REPORT: &str = "release/REL-2.changes.md";
const BOTH_FIELDS: &str =
    "previous_release_tag: v1\nchange_report_path: release/REL-2.changes.md\n";

/// The first release, signed and tagged `v1`, and a commit of work after it.
struct Scenario {
    fixture: Fixture,
    /// The baseline of the first release.
    previous_baseline: String,
    /// The baseline of the second release.
    baseline: String,
}

fn scenario(baseline_files: &[(&str, &str)]) -> Scenario {
    let fixture = fixture();
    let (previous_baseline, _) = standard(&fixture);
    let mut files = vec![("src/change.txt", "changed\n")];
    files.extend_from_slice(baseline_files);
    let baseline = commit_files(&fixture, &files, "work");
    Scenario {
        fixture,
        previous_baseline,
        baseline,
    }
}

/// What a release commit adds at a path.
enum Entry<'a> {
    File(&'a [u8]),
    Link(&'a str),
}

fn report_text(previous: &str, current: &str) -> String {
    format!(
        "---\nid: CHG-2\ntitle: Changes\n---\n\n# Change report\n\n## Releases\n\n\
         - Previous baseline: `{previous}`\n- Current baseline: `{current}`\n"
    )
}

fn record_text(baseline: &str, fields: &str) -> String {
    format!(
        "---\nid: REL-2\ntitle: Release two\ntype: Release\nname: Release two\n\
         baseline_commit: \"{baseline}\"\nsnapshot_path: {SNAPSHOT}\n{fields}\
         decision_owner: {ALICE}\naccepted_anomalies:\n  - minor cosmetic defect\n---\n\n\
         The second release record.\n"
    )
}

impl Scenario {
    fn report(&self) -> String {
        report_text(&self.previous_baseline, &self.baseline)
    }

    fn repo(&self) -> std::path::PathBuf {
        self.fixture.repo()
    }

    fn git(&self, arguments: &[&str]) -> String {
        git(&self.repo(), None, arguments)
    }

    /// Commits the second release's record, snapshot and `files` on the current
    /// branch, with `fields` among the record's members.
    fn release_commit(&self, fields: &str, files: &[(&str, Entry<'_>)]) -> String {
        let repo = self.repo();
        let record = record_text(&self.baseline, fields);
        let own = [
            (RECORD, Entry::File(record.as_bytes())),
            (SNAPSHOT, Entry::File(b"{\"evidence\":\"two\"}\n")),
        ];
        for (path, entry) in own.iter().chain(files) {
            let target = repo.join(path);
            fs::create_dir_all(target.parent().expect("parent")).expect("directories");
            match entry {
                Entry::File(bytes) => fs::write(&target, bytes).expect("file"),
                Entry::Link(to) => symlink(to, &target).expect("link"),
            }
            git(&repo, None, &["add", "--", path]);
        }
        git(&repo, None, &["commit", "-q", "-m", "release two"]);
        head(&self.fixture)
    }

    /// Signs `commit` as `v2` for the second release record.
    fn sign_release(&self, commit: &str) {
        let id = self.git(&["rev-parse", &format!("{commit}:{RECORD}")]);
        let message = format!(
            "Release two\n\nApproved-Record-Id: REL-2\nApproved-Record-Digest: git-blob:{id}\n\
             Signed-off-meaning: approved for release"
        );
        sign(&self.fixture, "a", "v2", commit, &message);
    }

    /// The release commit with `fields` and `files`, signed as `v2`.
    fn release(&self, fields: &str, files: &[(&str, Entry<'_>)]) -> String {
        let commit = self.release_commit(fields, files);
        self.sign_release(&commit);
        commit
    }

    /// The release with both report fields and the right report.
    fn release_with_report(&self) -> String {
        let report = self.report();
        self.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))])
    }

    fn verdict(&self) -> Value {
        let mut body = request(&self.fixture, "v2");
        body["record_path"] = json!(RECORD);
        release_fixture::result_on(&body, None)
    }
}

fn named(status: &str) -> Value {
    json!({ "path": REPORT, "status": status })
}

/// The verdict is `not_released` for exactly `expected` and, for a named report,
/// carries `member` as `change_report`.
fn assert_refused(verdict: &Value, expected: &[&str], member: &Value) {
    assert_not_released(verdict, expected);
    assert_eq!(&verdict["change_report"], member, "{verdict}");
}

fn mismatch(path_status: &Value, expected: (&str, &str), found: &(Value, Value)) -> Value {
    let mut member = path_status.clone();
    member["status"] = json!("change_report_mismatch");
    member["expected"] =
        json!({ "previous_baseline_commit": expected.0, "baseline_commit": expected.1 });
    member["found"] = json!({ "previous_baseline_commit": found.0, "baseline_commit": found.1 });
    member
}

#[trace("FR-103-AC-1")]
#[test]
fn a_release_without_a_report_verifies_with_the_member_absent() {
    let scenario = scenario(&[]);
    scenario.release("", &[]);
    let verdict = scenario.verdict();
    assert_eq!(verdict["status"], "released", "{verdict}");
    assert_eq!(verdict["change_report"], "absent", "{verdict}");
    assert!(reasons(&verdict).is_empty(), "{verdict}");

    let with_tag_only = self::scenario(&[]);
    with_tag_only.release("previous_release_tag: v1\n", &[]);
    let verdict = with_tag_only.verdict();
    assert_eq!(verdict["status"], "released", "{verdict}");
    assert_eq!(verdict["change_report"], "absent", "{verdict}");
}

#[trace("FR-103-AC-2")]
#[test]
fn two_signed_releases_pair_through_release_changes_and_a_committed_report() {
    let scenario = scenario(&[]);
    let output = run_command(
        "release-changes",
        json!({
            "protocol": "engineering-assurance.release-changes-request/v1",
            "repository": scenario.repo().display().to_string(),
            "baseline_commit": scenario.baseline,
            "previous_release_tag": "v1",
            "max_paths": 100,
        })
        .to_string()
        .as_bytes(),
        None,
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let changes: Value = serde_json::from_slice(&output.stdout).expect("json line");
    assert_eq!(
        changes["previous_baseline_commit"], scenario.previous_baseline,
        "{changes}"
    );
    let paths: Vec<&str> = changes["changed_paths"]
        .as_array()
        .expect("paths")
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .collect();
    assert_eq!(
        paths,
        [
            "release/REL-1.md",
            "release/snapshot.json",
            "src/change.txt"
        ]
    );

    let report = report_text(
        changes["previous_baseline_commit"].as_str().expect("id"),
        changes["baseline_commit"].as_str().expect("id"),
    );
    scenario.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    let verdict = scenario.verdict();
    assert_eq!(verdict["status"], "released", "{verdict}");
    assert_eq!(verdict["change_report"], named("present"));
    assert!(reasons(&verdict).is_empty(), "{verdict}");
    assert_eq!(verdict["baseline_commit"], scenario.baseline, "{verdict}");
}

#[trace("FR-103-AC-3")]
#[test]
fn a_report_that_is_not_added_as_a_file_is_missing() {
    let missing = self::scenario(&[]);
    missing.release(BOTH_FIELDS, &[]);
    assert_refused(
        &missing.verdict(),
        &["change_report_missing"],
        &named("change_report_missing"),
    );

    let present = self::scenario(&[(REPORT, "an earlier report\n")]);
    let report = present.report();
    present.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    assert_refused(
        &present.verdict(),
        &["change_report_missing"],
        &named("change_report_missing"),
    );

    let replaced = self::scenario(&[("release/REL-2.changes.md/index.md", "earlier\n")]);
    replaced.git(&["rm", "-q", "-r", "--", REPORT]);
    let report = replaced.report();
    replaced.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    assert_refused(
        &replaced.verdict(),
        &[
            "release_commit_changes_other_paths",
            "change_report_missing",
        ],
        &named("change_report_missing"),
    );

    let directory = self::scenario(&[]);
    directory.release(
        BOTH_FIELDS,
        &[("release/REL-2.changes.md/index.md", Entry::File(b"x\n"))],
    );
    assert_refused(
        &directory.verdict(),
        &[
            "release_commit_changes_other_paths",
            "change_report_missing",
        ],
        &named("change_report_missing"),
    );

    let link = self::scenario(&[]);
    link.release(BOTH_FIELDS, &[(REPORT, Entry::Link("REL-1.md"))]);
    assert_refused(
        &link.verdict(),
        &["change_report_missing"],
        &named("change_report_missing"),
    );
}

#[trace("FR-103-AC-3")]
#[test]
fn a_report_naming_other_baselines_is_a_mismatch_with_both_values() {
    let wrong = "3".repeat(40);
    for previous_wrong in [true, false] {
        let scenario = scenario(&[]);
        let (previous, current) = (&scenario.previous_baseline, &scenario.baseline);
        let report = if previous_wrong {
            report_text(&wrong, current)
        } else {
            report_text(previous, &wrong)
        };
        scenario.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
        let found = if previous_wrong {
            (json!(wrong), json!(current))
        } else {
            (json!(previous), json!(wrong))
        };
        assert_refused(
            &scenario.verdict(),
            &["change_report_mismatch"],
            &mismatch(&named(""), (previous, current), &found),
        );
    }
}

#[trace("FR-103-AC-4")]
#[test]
fn an_unnamed_extra_file_still_fails_with_or_without_a_report() {
    let with = scenario(&[]);
    let report = with.report();
    with.release(
        BOTH_FIELDS,
        &[
            (REPORT, Entry::File(report.as_bytes())),
            ("notes/extra.txt", Entry::File(b"extra\n")),
        ],
    );
    assert_refused(
        &with.verdict(),
        &["release_commit_changes_other_paths"],
        &named("present"),
    );

    let without = self::scenario(&[]);
    without.release("", &[("notes/extra.txt", Entry::File(b"extra\n"))]);
    assert_refused(
        &without.verdict(),
        &["release_commit_changes_other_paths"],
        &json!("absent"),
    );
}

#[trace("FR-103-AC-5")]
#[test]
fn a_record_that_names_a_report_wrongly_is_invalid() {
    for fields in [
        "change_report_path: release/REL-2.changes.md\n",
        "previous_release_tag: \"v1..v2\"\nchange_report_path: release/REL-2.changes.md\n",
        "previous_release_tag: \"-v1\"\n",
        "previous_release_tag: v1\nchange_report_path: ../REL-2.changes.md\n",
        "previous_release_tag: v1\nchange_report_path: \"release/*.md\"\n",
        "previous_release_tag: v1\nchange_report_path: release/REL-2.md\n",
        "previous_release_tag: v1\nchange_report_path: release/REL-2.snapshot.json\n",
    ] {
        let scenario = scenario(&[]);
        let report = scenario.report();
        scenario.release(fields, &[(REPORT, Entry::File(report.as_bytes()))]);
        let verdict = scenario.verdict();
        assert_not_released(&verdict, &["record_invalid"]);
        assert!(
            verdict.get("change_report").is_none(),
            "{fields}: {verdict}"
        );
    }
}

#[trace("FR-103-AC-6")]
#[test]
fn a_previous_tag_that_gives_no_comparison_pair_is_invalid() {
    let invalid = |name: &str, prepare: &dyn Fn(&Scenario)| {
        let scenario = scenario(&[]);
        prepare(&scenario);
        let report = scenario.report();
        let commit = scenario.release_commit(
            &format!("previous_release_tag: {name}\nchange_report_path: {REPORT}\n"),
            &[(REPORT, Entry::File(report.as_bytes()))],
        );
        scenario.git(&["tag", "self", &commit]);
        scenario.sign_release(&commit);
        assert_refused(
            &scenario.verdict(),
            &["change_report_previous_invalid"],
            &named("change_report_previous_invalid"),
        );
    };
    invalid("v9", &|_| {});
    invalid("only-a-branch", &|scenario| {
        scenario.git(&["branch", "only-a-branch", "HEAD"]);
    });
    invalid("a-tree", &|scenario| {
        let tree = scenario.git(&["rev-parse", "HEAD^{tree}"]);
        scenario.git(&["tag", "a-tree", &tree]);
    });
    invalid("self", &|_| {});
    invalid("a-root", &|scenario| {
        scenario.git(&["tag", "a-root", &scenario.previous_baseline]);
    });
    invalid("a-merge", &|scenario| {
        let tree = scenario.git(&["rev-parse", "HEAD^{tree}"]);
        let merge = scenario.git(&[
            "commit-tree",
            &tree,
            "-p",
            &scenario.previous_baseline,
            "-p",
            &scenario.baseline,
            "-m",
            "merge",
        ]);
        scenario.git(&["tag", "a-merge", &merge]);
    });
    invalid("an-orphan-child", &|scenario| {
        let tree = scenario.git(&["rev-parse", "HEAD^{tree}"]);
        let orphan = scenario.git(&["commit-tree", &tree, "-m", "orphan"]);
        let child = scenario.git(&["commit-tree", &tree, "-p", &orphan, "-m", "child"]);
        scenario.git(&["tag", "an-orphan-child", &child]);
    });
}

#[trace("FR-103-AC-6")]
#[test]
fn a_previous_release_off_the_first_parent_history_is_invalid() {
    let fixture = fixture();
    let (previous_baseline, _) = standard(&fixture);
    git(
        &fixture.repo(),
        None,
        &["checkout", "-q", "-b", "side", &previous_baseline],
    );
    let side = commit_files(&fixture, &[("side/work.txt", "side\n")], "side work");
    git(&fixture.repo(), None, &["checkout", "-q", "main"]);
    git(
        &fixture.repo(),
        None,
        &["merge", "-q", "--no-ff", "-m", "merge", "side"],
    );
    let baseline = head(&fixture);
    let tree = git(&fixture.repo(), None, &["rev-parse", "HEAD^{tree}"]);
    let child = git(
        &fixture.repo(),
        None,
        &["commit-tree", &tree, "-p", &side, "-m", "child"],
    );
    git(&fixture.repo(), None, &["tag", "side-child", &child]);
    let scenario = Scenario {
        fixture,
        previous_baseline,
        baseline,
    };
    let report = scenario.report();
    scenario.release(
        &format!("previous_release_tag: side-child\nchange_report_path: {REPORT}\n"),
        &[(REPORT, Entry::File(report.as_bytes()))],
    );
    assert_refused(
        &scenario.verdict(),
        &["change_report_previous_invalid"],
        &named("change_report_previous_invalid"),
    );
}

#[trace("FR-103-AC-7")]
#[test]
fn a_report_without_the_two_baselines_in_form_is_a_mismatch_with_null_values() {
    /// A report from the two baselines, and whether each is found in it.
    type Case = (fn(&str, &str) -> Vec<u8>, [bool; 2]);
    let cases: [Case; 7] = [
        (
            |_, _| b"## Releases\n\n- Previous baseline: `\xff`\n".to_vec(),
            [false, false],
        ),
        (
            |p, c| {
                format!("# Report\n\n- Previous baseline: `{p}`\n- Current baseline: `{c}`\n")
                    .into_bytes()
            },
            [false, false],
        ),
        (
            |p, c| {
                format!(
                    "## Releases\n\n- Previous baseline: `{p}`\n- Current baseline: `{c}`\n\n## Releases\n\n"
                )
                .into_bytes()
            },
            [false, false],
        ),
        (
            |_, c| format!("## Releases\n\n- Current baseline: `{c}`\n").into_bytes(),
            [false, true],
        ),
        (
            |p, c| {
                format!(
                    "## Releases\n\n- Previous baseline: `{p}`\n- Previous baseline: `{p}`\n- Current baseline: `{c}`\n"
                )
                .into_bytes()
            },
            [false, true],
        ),
        (
            |p, c| {
                format!("## Releases\n\n- Previous baseline: `{p}`\n\n```\n- Current baseline: `{c}`\n```\n")
                    .into_bytes()
            },
            [true, false],
        ),
        (
            |p, _| {
                format!(
                    "## Releases\n\n- Previous baseline: `{p}`\n- Current baseline: `{}`\n",
                    "z".repeat(40)
                )
                .into_bytes()
            },
            [true, false],
        ),
    ];
    for (make, [previous_found, current_found]) in cases {
        let scenario = scenario(&[]);
        let (previous, current) = (&scenario.previous_baseline, &scenario.baseline);
        let report = make(previous, current);
        scenario.release(BOTH_FIELDS, &[(REPORT, Entry::File(&report))]);
        let found = (
            if previous_found {
                json!(previous)
            } else {
                Value::Null
            },
            if current_found {
                json!(current)
            } else {
                Value::Null
            },
        );
        assert_refused(
            &scenario.verdict(),
            &["change_report_mismatch"],
            &mismatch(&named(""), (previous, current), &found),
        );
    }
}

#[trace("FR-103-AC-8")]
#[test]
fn later_edits_leave_the_signed_release_and_a_swapped_commit_is_refused() {
    let scenario = scenario(&[]);
    let release = scenario.release_with_report();
    let released = scenario.verdict();
    assert_eq!(released["status"], "released", "{released}");

    fs::write(scenario.repo().join(REPORT), "edited in the working tree\n").expect("edit");
    still_released(&scenario);
    scenario.git(&["checkout", "--", REPORT]);
    commit_files(
        &scenario.fixture,
        &[(REPORT, "edited in a later commit\n")],
        "later",
    );
    still_released(&scenario);

    scenario.git(&["checkout", "-q", "-b", "alt", &scenario.baseline]);
    let altered = report_text(&"4".repeat(40), &scenario.baseline);
    let replacement =
        scenario.release_commit(BOTH_FIELDS, &[(REPORT, Entry::File(altered.as_bytes()))]);
    scenario.git(&["checkout", "-q", "main"]);
    rewrite_tag(&scenario.fixture, "v2", |object| {
        object.replacen(&release, &replacement, 1)
    });
    let retargeted = scenario.verdict();
    assert_eq!(retargeted["status"], "not_released", "{retargeted}");
    assert_eq!(reasons(&retargeted)[0], "signed_bad", "{retargeted}");
    assert!(
        !reasons(&retargeted).contains(&"record_invalid".to_owned()),
        "{retargeted}"
    );
}

/// The tagged release still verifies with its report present.
fn still_released(scenario: &Scenario) {
    let again = scenario.verdict();
    assert_eq!(again["status"], "released", "{again}");
    assert_eq!(again["change_report"], named("present"), "{again}");
}

#[trace("FR-047-AC-21")]
#[test]
fn a_bad_signature_or_a_mismatched_record_is_not_released_beside_a_passing_report() {
    let signed_bad = scenario(&[]);
    signed_bad.release_with_report();
    rewrite_tag(&signed_bad.fixture, "v2", |object| {
        object.replace("approved for release", "approved for something else")
    });
    assert_refused(&signed_bad.verdict(), &["signed_bad"], &named("present"));

    let wrong_record = scenario(&[]);
    let report = wrong_record.report();
    let commit =
        wrong_record.release_commit(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    let other = wrong_record.git(&["rev-parse", &format!("{commit}:{REPORT}")]);
    let message = format!(
        "Release two\n\nApproved-Record-Id: REL-2\nApproved-Record-Digest: git-blob:{other}\n\
         Signed-off-meaning: approved for release"
    );
    sign(&wrong_record.fixture, "a", "v2", &commit, &message);
    assert_refused(
        &wrong_record.verdict(),
        &["wrong_record"],
        &named("present"),
    );
}

/// What `offline-verify` says of the release the scenario's `v2` tag names: the
/// reasons of `not_released`, or the code of the refusal it stops at, which
/// for a release that passes every check is the missing statements.
fn offline(scenario: &Scenario) -> Result<Vec<String>, String> {
    let root = scenario.fixture.root();
    let file = |name: &str, content: &str| {
        let path = root.join(name);
        fs::write(&path, content).expect("trust file");
        path.display().to_string()
    };
    let statement = |name: &str| {
        json!({
            "payload_path": root.join(format!("{name}.json")).display().to_string(),
            "bundle_path": root.join(format!("{name}.bundle")).display().to_string(),
        })
    };
    let sink = file(
        "sink.json",
        r#"{"protocol":"engineering-assurance.sink-config/v1","sink":"none"}"#,
    );
    let artifact = file("project.tar.gz", "released bytes");
    let check = json!({
        "id": "release",
        "route": "release-attestation",
        "artifact": scenario.repo().display().to_string(),
        "trust": {
            "repository": "fictional/project",
            "base_branch": "main",
            "tag": "v2",
            "record_path": RECORD,
            "allowed_signers_path": scenario.fixture.allowed().display().to_string(),
            "trusted_root_path": root.join("no-root.json").display().to_string(),
            "signer": {
                "repository": "fictional/tooling",
                "workflow_path": ".github/workflows/attest.yml",
                "references": ["refs/tags/v1"],
                "issuer": "https://issuer.example",
                "transparency": "timestamp_only"
            },
            "source": {
                "repository": "fictional/project",
                "workflow_path": ".github/workflows/release.yml",
                "event": "push",
                "source_ref_prefix": "refs/tags/v"
            },
            "sink_config_path": sink,
            "artifacts": [{ "name": "project.tar.gz", "path": artifact }],
            "statements": {
                "provenance": statement("provenance"),
                "sbom": statement("sbom"),
                "test_result": statement("test-result"),
                "summary": statement("summary"),
            }
        }
    });
    let request = json!({ "protocol": "portable-evidence-check/v1", "checks": [check] });
    let output = run_command(
        "offline-verify",
        request.to_string().as_bytes(),
        Some(std::path::Path::new("")),
    );
    let line: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("no result: {}", String::from_utf8_lossy(&output.stderr)));
    let outcome = &line["checks"][0]["outcome"];
    if outcome["kind"] == "refused" {
        return Err(outcome["code"].as_str().expect("code").to_owned());
    }
    let result = &outcome["result"];
    assert_eq!(result["status"], "not_released", "{line}");
    Ok(result["reasons"]
        .as_array()
        .expect("reasons")
        .iter()
        .map(|reason| reason.as_str().expect("reason").to_owned())
        .collect())
}

/// `scenario` with its second release naming `tag` as the previous release.
fn naming(scenario: Scenario, tag: &str) -> Scenario {
    let report = scenario.report();
    scenario.release(
        &format!("previous_release_tag: {tag}\nchange_report_path: {REPORT}\n"),
        &[(REPORT, Entry::File(report.as_bytes()))],
    );
    scenario
}

/// A scenario whose previous release tag names the object that `make` commits
/// from the scenario's tree and its first two commits: `(tree, head, early)`.
fn tagged(make: impl FnOnce(&Scenario, [&str; 3]) -> String) -> Scenario {
    let scenario = scenario(&[]);
    let id = |revision: &str| scenario.git(&["rev-parse", revision]);
    let (tree, head, early) = (id("HEAD^{tree}"), id("HEAD"), id("HEAD~1"));
    let object = make(&scenario, [&tree, &head, &early]);
    scenario.git(&["tag", "wrong-previous", &object]);
    naming(scenario, "wrong-previous")
}

/// Releases whose previous tag is no release commit of the first-parent
/// history: a tree, a root commit, a merge, the release itself and the child of
/// a side branch.
fn wrong_previous_tags() -> Vec<(&'static str, Scenario)> {
    let commit = |scenario: &Scenario, tree: &str, parents: &[&str]| {
        let mut arguments = vec!["commit-tree", tree, "-m", "made"];
        for parent in parents {
            arguments.extend(["-p", *parent]);
        }
        scenario.git(&arguments)
    };
    vec![
        (
            "previous tag on a tree",
            tagged(|_, [tree, ..]| tree.to_owned()),
        ),
        (
            "previous tag on a root commit",
            tagged(|scenario, [tree, ..]| commit(scenario, tree, &[])),
        ),
        (
            "previous tag on a merge",
            tagged(|scenario, [tree, head, early]| commit(scenario, tree, &[head, early])),
        ),
        (
            "previous tag on the child of a side branch",
            tagged(|scenario, [tree, _, early]| {
                let side = commit(scenario, tree, &[early]);
                commit(scenario, tree, &[side.as_str()])
            }),
        ),
        (
            "previous tag on the release commit itself",
            naming(self::scenario(&[]), "v2"),
        ),
    ]
}

/// The releases both verifiers judge: each name with the scenario whose `v2`
/// tag it signs.
fn table() -> Vec<(&'static str, Scenario)> {
    let wrong = "5".repeat(40);
    let with_report = |fields: &str, files: &[(&str, Entry<'_>)]| {
        let scenario = scenario(&[]);
        scenario.release(fields, files);
        scenario
    };
    let fields = |previous: &str, path: &str| {
        format!("previous_release_tag: {previous}\nchange_report_path: {path}\n")
    };
    let mut cases = vec![
        ("valid", {
            let valid = scenario(&[]);
            valid.release_with_report();
            valid
        }),
        ("no report named", with_report("", &[])),
        ("report missing", with_report(BOTH_FIELDS, &[])),
    ];

    let present = scenario(&[(REPORT, "an earlier report\n")]);
    let report = present.report();
    present.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    cases.push(("report present at the baseline", present));

    let replaced = scenario(&[("release/REL-2.changes.md/index.md", "earlier\n")]);
    replaced.git(&["rm", "-q", "-r", "--", REPORT]);
    let report = replaced.report();
    replaced.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    cases.push(("directory at the baseline replaced by the report", replaced));

    let altered = scenario(&[]);
    let report = format!(
        "---\nid: CHG-2\ntitle: Changes\n---\n\n## Releases\n\n```\n- Previous baseline: `{}`\n\
         - Current baseline: `{}`\n```\n",
        altered.previous_baseline, altered.baseline
    );
    altered.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    cases.push(("baselines only in a code block", altered));

    let previous = scenario(&[]);
    let report = report_text(&wrong, &previous.baseline);
    previous.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    cases.push(("wrong previous baseline", previous));

    let current = scenario(&[]);
    let report = report_text(&current.previous_baseline, &wrong);
    current.release(BOTH_FIELDS, &[(REPORT, Entry::File(report.as_bytes()))]);
    cases.push(("wrong current baseline", current));

    for (name, previous_tag) in [
        ("malformed previous tag", "\"v1..v2\""),
        ("unknown previous tag", "v9"),
    ] {
        let scenario = scenario(&[]);
        let report = scenario.report();
        let record = fields(previous_tag, REPORT);
        scenario.release(&record, &[(REPORT, Entry::File(report.as_bytes()))]);
        cases.push((name, scenario));
    }

    let nested = scenario(&[]);
    nested.git(&["tag", "-a", "-m", "nested", "nested", "v1"]);
    cases.push(("previous tag that names a tag", naming(nested, "nested")));

    let branch = scenario(&[]);
    branch.git(&["branch", "only-a-branch", "HEAD"]);
    cases.push((
        "previous tag that is a branch",
        naming(branch, "only-a-branch"),
    ));

    cases.extend(wrong_previous_tags());

    for (name, path) in [
        ("report path equal to the record", RECORD),
        ("report path equal to the snapshot", SNAPSHOT),
    ] {
        let scenario = scenario(&[]);
        scenario.release(&fields("v1", path), &[]);
        cases.push((name, scenario));
    }

    cases.push((
        "symbolic link",
        with_report(BOTH_FIELDS, &[(REPORT, Entry::Link("REL-1.md"))]),
    ));
    cases.push((
        "directory",
        with_report(
            BOTH_FIELDS,
            &[("release/REL-2.changes.md/index.md", Entry::File(b"x\n"))],
        ),
    ));
    let extra = scenario(&[]);
    let report = extra.report();
    extra.release(
        BOTH_FIELDS,
        &[
            (REPORT, Entry::File(report.as_bytes())),
            ("notes/extra.txt", Entry::File(b"extra\n")),
        ],
    );
    cases.push(("an unnamed extra file", extra));
    cases
}

#[trace("FR-114-AC-25", "FR-103-AC-3", "FR-103-AC-5", "FR-103-AC-6")]
#[test]
fn both_verifiers_reach_the_same_verdict_over_one_table_of_releases() {
    let mut released = 0;
    for (name, scenario) in table() {
        let online = scenario.verdict();
        let offline = offline(&scenario);
        if online["status"] == "released" {
            released += 1;
            assert_eq!(
                offline,
                Err("release_statement_unavailable".to_owned()),
                "{name}: {online}"
            );
        } else {
            assert_eq!(offline, Ok(reasons(&online)), "{name}: {online}");
            if name.starts_with("previous tag on") {
                assert_eq!(
                    reasons(&online),
                    ["change_report_previous_invalid"],
                    "{name}: {online}"
                );
            }
        }
    }
    assert_eq!(released, 3, "valid, no report named and the nested tag");
}
