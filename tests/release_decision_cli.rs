// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for the `release-decision` workflow command (FR-048)
//! against a real `ix-flow`, real git repositories and fictional ed25519 keys
//! generated inside each test.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

const OWNER: &str = "alice@example.test";
const NAME: &str = "Juniper service";
const RECORD_PATH: &str = "release/REL-1.md";
const SNAPSHOT_PATH: &str = "release/snapshot.json";
const SNAPSHOT_TEXT: &str = "{ \"evidence\" :  \"snapshot\" ,\n  not: [json\n\n";
const RESULT_PROTOCOL: &str = "engineering-assurance.release-decision-result/v1";
const REQUEST_PROTOCOL: &str = "engineering-assurance.release-decision-request/v1";

struct Fixture {
    dir: tempfile::TempDir,
    baseline: String,
}

impl Fixture {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn repo(&self) -> PathBuf {
        self.root().join("repo")
    }

    fn state(&self) -> PathBuf {
        self.root().join("state")
    }

    fn input(&self, name: &str, content: &str) -> String {
        let path = self.root().join(name);
        fs::write(&path, content).expect("input file");
        path.display().to_string()
    }
}

fn run_program(program: &str, directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .output()
        .expect("program must start");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim_end()
        .to_owned()
}

fn git(repo: &Path, arguments: &[&str]) -> String {
    let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    all.extend_from_slice(arguments);
    run_program("git", repo, &all)
}

fn commit_files(repo: &Path, files: &[(&str, &str)], message: &str) -> String {
    for (path, content) in files {
        let target = repo.join(path);
        fs::create_dir_all(target.parent().expect("parent")).expect("directories");
        fs::write(target, content).expect("file");
        git(repo, &["add", "--", path]);
    }
    git(repo, &["commit", "-q", "-m", message]);
    git(repo, &["rev-parse", "HEAD"])
}

/// A repository whose baseline commit holds three files, and a key `a` mapped
/// to the owner in an allowed-signers file.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    run_program(
        "ssh-keygen",
        root,
        &["-q", "-t", "ed25519", "-N", "", "-C", "a", "-f", "a"],
    );
    let public = fs::read_to_string(root.join("a.pub")).expect("key");
    fs::write(root.join("allowed_signers"), format!("{OWNER} {public}")).expect("signers");
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("repo");
    fs::create_dir(root.join("state")).expect("state");
    git(&repo, &["init", "-q", "-b", "main"]);
    let commit = commit_files(
        &repo,
        &[
            ("spec/a.md", "spec a\n"),
            ("soup/s.md", "soup s\n"),
            ("evidence/e.txt", "evidence e\n"),
        ],
        "baseline",
    );
    Fixture {
        dir,
        baseline: commit,
    }
}

fn skill_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("engineering_assurance/skills/assurance-onboarding")
        .canonicalize()
        .expect("canonical skill")
}

fn base(fixture: &Fixture, run: &str, operation: &str) -> Value {
    json!({
        "protocol": REQUEST_PROTOCOL,
        "operation": operation,
        "state_dir": fixture.state(),
        "skill_root": skill_root(),
        "ix_flow_executable": "ix-flow",
        "run_id": run,
        "decision_owner": OWNER,
        "repository": fixture.repo(),
        "name": NAME,
        "baseline_commit": fixture.baseline,
        "snapshot_path": SNAPSHOT_PATH,
    })
}

fn present_request(fixture: &Fixture, run: &str) -> Value {
    let mut request = base(fixture, run, "present");
    request["release_id"] = json!("REL-1");
    request["record_path"] = json!(RECORD_PATH);
    request["anomalies"] = json!(fixture.input("anomalies-empty.json", r#"{"anomalies":[]}"#));
    request
}

fn decide_request(fixture: &Fixture, run: &str, choice: Option<&str>) -> Value {
    let mut request = base(fixture, run, "decide");
    if let Some(choice) = choice {
        request["choice"] = json!(choice);
    }
    if choice == Some("release") {
        request["meaning"] = json!("approved for release");
    }
    request
}

fn command(subcommand: &str, request: &Value) -> (Output, Value) {
    // `workflow-host` reads its request from stdin without a flag.
    let arguments: &[&str] = if subcommand == "workflow-host" {
        &[subcommand]
    } else {
        &[subcommand, "--request", "-"]
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(request.to_string().as_bytes())
        .expect("request");
    let output = child.wait_with_output().expect("output");
    let value = serde_json::from_slice(&output.stdout).expect("one JSON line");
    (output, value)
}

fn ok(request: &Value) -> Value {
    let (output, value) = command("release-decision", request);
    assert_eq!(output.status.code(), Some(0), "{value}");
    assert_eq!(value["protocol"], RESULT_PROTOCOL);
    value
}

fn refused(request: &Value, code: &str) -> Value {
    let (output, value) = command("release-decision", request);
    assert_eq!(output.status.code(), Some(2), "{value}");
    assert_eq!(value["code"], code, "{value}");
    assert!(value.get("release").is_none() && value.get("decision").is_none());
    value
}

fn ix_flow(fixture: &Fixture, arguments: &[&str]) -> Value {
    let output = Command::new("ix-flow")
        .args(arguments)
        .args([
            "--state-dir",
            fixture.state().to_str().expect("utf-8"),
            "--json",
        ])
        .output()
        .expect("ix-flow must be installed");
    serde_json::from_slice(&output.stdout).expect("ix-flow JSON")
}

fn phase(fixture: &Fixture, run: &str) -> String {
    ix_flow(fixture, &["status", run])["data"]["phase"]
        .as_str()
        .expect("phase")
        .to_owned()
}

fn acknowledgements(fixture: &Fixture, run: &str) -> usize {
    ix_flow(fixture, &["status", run])["data"]["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter(|event| event["kind"] == "gate.acknowledged")
        .count()
}

fn tree_snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).expect("readable").flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let bytes = fs::read(&path).expect("readable");
            (path.strip_prefix(root).expect("relative").to_owned(), bytes)
        })
        .collect()
}

fn refs(fixture: &Fixture) -> String {
    git(&fixture.repo(), &["for-each-ref"])
}

const EVIDENCE: &str = r#"{"requirements":[{"id":"FR-1","criteria":[
  {"id":"FR-1-AC-1","evidence_status":"bound"},
  {"id":"FR-1-AC-2","evidence_status":"stale"},
  {"id":"FR-1-AC-3","evidence_status":"suspect"},
  {"id":"FR-1-AC-4","evidence_status":"undischarged"},
  {"id":"FR-1-AC-5","evidence_status":"no run evidence"}]}]}"#;
const SOUP: &str = r#"{"rows":[{"purl":"pkg:cargo/serde@1.0.0","id":"SOUP-1","unresolved_advisory":true,"policy_status":"policy findings not assessed: licence-policy not run"}],"scans":[{"tool":"osv-scanner","state":"not run"}]}"#;
const ANOMALIES: &str =
    r#"{"anomalies":[{"id":"ANOM-1","status":"open"},{"id":"ANOM-2","status":null}]}"#;

/// A run presented with every input supplied.
fn present_all(fixture: &Fixture, run: &str, anomalies: &str) -> Value {
    let mut request = present_request(fixture, run);
    request["evidence_status"] = json!(fixture.input("evidence.json", EVIDENCE));
    request["soup_report"] = json!(fixture.input("soup.json", SOUP));
    request["anomalies"] = json!(fixture.input("anomalies.json", anomalies));
    request["snapshot_file"] = json!(fixture.input("snapshot.json", SNAPSHOT_TEXT));
    ok(&request)
}

#[test]
#[trace("FR-048-AC-1")]
fn tc_450_every_terminal_transition_is_hitl_and_an_automatic_override_fails_closed() {
    let bytes = fs::read(skill_root().join("workflows/release-decision/def.yaml"))
        .expect("the canonical definition must exist");
    let definition: Value = yaml_serde::from_slice(&bytes).expect("definition");
    let terminal: Vec<&str> = definition["phases"]
        .as_array()
        .expect("phases")
        .iter()
        .filter(|phase| phase["terminal"] == true)
        .map(|phase| phase["name"].as_str().expect("name"))
        .collect();
    assert_eq!(terminal, ["released", "rejected"]);
    let into_terminal: Vec<&Value> = definition["transitions"]
        .as_array()
        .expect("transitions")
        .iter()
        .filter(|t| terminal.contains(&t["to"].as_str().expect("to")))
        .collect();
    assert_eq!(into_terminal.len(), 2);
    for transition in into_terminal {
        assert_eq!(transition["defaultGate"], "hitl", "{transition}");
    }

    let fixture = fixture();
    let created = ix_flow(
        &fixture,
        &[
            "run",
            "release-decision",
            "--path",
            skill_root().to_str().expect("utf-8"),
            "--id",
            "override-run",
            "--gate",
            "decision_ready->released=auto",
        ],
    );
    assert_eq!(created["ok"], true, "{created}");
    let before = tree_snapshot(&fixture.state());
    refused(
        &present_request(&fixture, "override-run"),
        "workflow_binding_invalid",
    );
    assert_eq!(tree_snapshot(&fixture.state()), before);
    assert_eq!(phase(&fixture, "override-run"), "capture");
}

#[test]
#[trace("FR-048-AC-2")]
fn tc_451_with_no_owner_choice_the_run_stays_at_the_gate_with_no_document_and_no_tag() {
    let fixture = fixture();
    let refs_before = refs(&fixture);
    let presented = present_all(&fixture, "run-gate", ANOMALIES);
    assert_eq!(presented["kind"], "presentation");
    assert_eq!(presented["snapshot"]["phase"], "decision_ready");

    let waiting = ok(&decide_request(&fixture, "run-gate", None));
    assert_eq!(waiting["kind"], "waiting");
    assert_eq!(waiting["snapshot"]["phase"], "decision_ready");
    assert_eq!(waiting["snapshot"]["open_gates"], json!([]));
    assert!(waiting.get("release").is_none() && waiting.get("decision").is_none());
    assert_eq!(acknowledgements(&fixture, "run-gate"), 0);
    assert_eq!(phase(&fixture, "run-gate"), "decision_ready");
    assert_eq!(git(&fixture.repo(), &["tag", "-l"]), "");
    assert_eq!(refs(&fixture), refs_before);
    assert!(!fixture.repo().join(RECORD_PATH).exists());
}

#[test]
#[trace("FR-048-AC-3")]
fn tc_452_the_presentation_shows_each_source_as_data_or_not_provided() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-all");
    request["evidence_status"] = json!(fixture.input("evidence.json", EVIDENCE));
    request["soup_report"] = json!(fixture.input("soup.json", SOUP));
    request["anomalies"] = json!(fixture.input("anomalies.json", ANOMALIES));
    let all = ok(&request)["presentation"].clone();
    assert_eq!(all["baseline_commit"], fixture.baseline);
    assert_eq!(all["name"], NAME);
    assert!(all.get("baseline").is_none(), "{all}");
    assert_eq!(all["evidence_status"]["state"], "supplied");
    let statuses: Vec<&str> = all["evidence_status"]["criteria"]
        .as_array()
        .expect("criteria")
        .iter()
        .map(|c| c["evidence_status"].as_str().expect("status"))
        .collect();
    assert_eq!(
        statuses,
        [
            "bound",
            "stale",
            "suspect",
            "undischarged",
            "no run evidence"
        ]
    );
    assert!(all["soup"].get("baseline_records").is_none(), "{all}");
    // The supplied reports are carried verbatim, so a member the presentation
    // does not select is still shown.
    assert_eq!(
        all["evidence_status"]["document"],
        serde_json::from_str::<Value>(EVIDENCE).expect("fixture")
    );
    assert_eq!(
        all["soup"]["report"]["document"],
        serde_json::from_str::<Value>(SOUP).expect("fixture")
    );
    assert_eq!(
        all["anomalies"]["document"],
        serde_json::from_str::<Value>(ANOMALIES).expect("fixture")
    );
    assert_eq!(
        all["anomalies"]["items"],
        json!([{"id": "ANOM-1", "status": "open"}, {"id": "ANOM-2", "status": null}])
    );

    let empty = present_all(&fixture, "run-empty", r#"{"anomalies":[]}"#)["presentation"].clone();
    assert_eq!(empty["anomalies"]["state"], "supplied");
    assert_eq!(empty["anomalies"]["items"], json!([]));

    let none = ok(&present_request(&fixture, "run-none"))["presentation"].clone();
    assert_eq!(none["anomalies"]["state"], "supplied");
    for member in [
        &none["evidence_status"],
        &none["soup"]["report"],
        &none["snapshot"]["file"],
    ] {
        assert_eq!(member, &json!({"state": "not provided"}));
    }
}

#[test]
#[trace("FR-048-AC-4")]
fn tc_453_a_release_names_each_unresolved_anomaly_or_writes_no_document() {
    let fixture = fixture();
    present_all(&fixture, "run-anom", ANOMALIES);
    let mut request = decide_request(&fixture, "run-anom", Some("release"));
    let value = refused(&request, "anomaly_not_accepted");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("ANOM-1")
    );
    request["accepted_anomalies"] = json!(["ANOM-1"]);
    let value = refused(&request, "anomaly_not_accepted");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("ANOM-2")
    );
    assert_eq!(phase(&fixture, "run-anom"), "decision_ready");
    assert_eq!(acknowledgements(&fixture, "run-anom"), 0);

    request["accepted_anomalies"] = json!(["ANOM-2", "ANOM-1"]);
    let decided = ok(&request);
    let document = decided["release"]["document"].as_str().expect("document");
    assert!(
        document.contains("accepted_anomalies:\n  - \"ANOM-2\"\n  - \"ANOM-1\"\n---"),
        "{document}"
    );
}

#[test]
#[trace("FR-048-AC-5")]
fn tc_454_a_reject_retains_the_rejection_and_writes_no_document_and_no_tag() {
    let fixture = fixture();
    present_all(&fixture, "run-reject", ANOMALIES);
    let refs_before = refs(&fixture);
    let decided = ok(&decide_request(&fixture, "run-reject", Some("reject")));
    assert_eq!(decided["decision"]["outcome"], "rejected");
    assert_eq!(decided["decision"]["choice"], "reject");
    assert!(decided.get("release").is_none());
    assert_eq!(phase(&fixture, "run-reject"), "rejected");
    assert_eq!(git(&fixture.repo(), &["tag", "-l"]), "");
    assert_eq!(refs(&fixture), refs_before);
    assert!(!fixture.repo().join(RECORD_PATH).exists());
}

#[test]
#[trace("FR-048-AC-6", "FR-051-AC-7")]
fn tc_455_a_release_emits_one_terminal_event_and_runs_no_git_write() {
    let fixture = fixture();
    present_all(&fixture, "run-event", r#"{"anomalies":[]}"#);
    let refs_before = refs(&fixture);
    let head_before = git(&fixture.repo(), &["rev-parse", "HEAD"]);
    let request = decide_request(&fixture, "run-event", Some("release"));
    let decided = ok(&request);
    let event = &decided["decision"];
    assert_eq!(event["run_id"], "run-event");
    assert_eq!(event["workflow"], "release-decision");
    assert_eq!(event["workflow_version"], "0.1.0");
    assert_eq!(event["owner"], OWNER);
    assert_eq!(event["choice"], "release");
    assert_eq!(event["outcome"], "released");
    assert!(
        event["timestamp"]
            .as_str()
            .expect("timestamp")
            .ends_with('Z')
    );
    assert_eq!(acknowledgements(&fixture, "run-event"), 1);
    // A repeated choice returns the same event and acknowledges nothing more.
    assert_eq!(ok(&request)["decision"], *event);
    assert_eq!(acknowledgements(&fixture, "run-event"), 1);

    assert_eq!(git(&fixture.repo(), &["rev-parse", "HEAD"]), head_before);
    assert_eq!(refs(&fixture), refs_before);
    assert_eq!(git(&fixture.repo(), &["tag", "-l"]), "");
    assert_eq!(git(&fixture.repo(), &["status", "--porcelain"]), "");
}

#[test]
#[trace("FR-048-AC-7")]
fn tc_456_no_evidence_state_an_empty_list_or_a_failed_read_produces_a_release() {
    let fixture = fixture();
    let all_bound = fixture.input(
        "bound.json",
        r#"{"requirements":[{"id":"FR-1","criteria":[{"id":"FR-1-AC-1","evidence_status":"bound"}]}]}"#,
    );
    let mut request = present_request(&fixture, "run-bound");
    request["evidence_status"] = json!(all_bound);
    request["anomalies"] = json!(fixture.input("none.json", r#"{"anomalies":[]}"#));
    ok(&request);
    let waiting = ok(&decide_request(&fixture, "run-bound", None));
    assert_eq!(waiting["snapshot"]["phase"], "decision_ready");
    assert_eq!(acknowledgements(&fixture, "run-bound"), 0);

    let mut failed = present_request(&fixture, "run-failed");
    failed["evidence_status"] = json!(fixture.root().join("absent.json"));
    refused(&failed, "release_input_unreadable");
    assert_eq!(phase(&fixture, "run-failed"), "capture");
    refused(
        &decide_request(&fixture, "run-failed", Some("release")),
        "release_presentation_missing",
    );
    assert_eq!(acknowledgements(&fixture, "run-failed"), 0);
}

#[test]
#[trace("FR-048-AC-8")]
fn tc_457_a_reused_run_id_is_refused_unchanged_and_an_interrupted_run_resumes() {
    let fixture = fixture();
    present_all(&fixture, "run-id", ANOMALIES);
    let before = tree_snapshot(&fixture.state());
    let other_commit = commit_files(&fixture.repo(), &[("later.md", "later\n")], "later");
    for (member, value) in [
        ("baseline_commit", json!(other_commit)),
        ("name", json!("Another service")),
        ("snapshot_path", json!("release/other.json")),
        ("decision_owner", json!("bob@example.test")),
        ("repository", json!(fixture.root().join("elsewhere"))),
    ] {
        let mut request = decide_request(&fixture, "run-id", Some("reject"));
        request[member] = value;
        refused(&request, "workflow_binding_invalid");
        assert_eq!(tree_snapshot(&fixture.state()), before, "{member}");
    }
    assert_eq!(phase(&fixture, "run-id"), "decision_ready");

    // Interrupted before the presentation: the run exists at `capture`, and the
    // next call completes it without a second binding.
    let mut failed = present_request(&fixture, "run-resume");
    failed["soup_report"] = json!(fixture.root().join("absent.json"));
    refused(&failed, "release_input_unreadable");
    assert_eq!(phase(&fixture, "run-resume"), "capture");
    let resumed = ok(&present_request(&fixture, "run-resume"));
    assert_eq!(resumed["snapshot"]["phase"], "decision_ready");
    let status = ix_flow(&fixture, &["status", "run-resume"]);
    assert_eq!(
        status["data"]["items"]["run_binding"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    // Resuming a presented run returns the retained presentation unchanged.
    assert_eq!(
        ok(&present_request(&fixture, "run-resume"))["presentation"],
        resumed["presentation"]
    );
}

#[test]
#[trace("FR-048-AC-9")]
fn tc_458_an_unknown_accepted_id_or_an_unreadable_input_stops_before_the_gate() {
    let fixture = fixture();
    present_all(&fixture, "run-unknown", ANOMALIES);
    let mut request = decide_request(&fixture, "run-unknown", Some("release"));
    request["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2", "ANOM-9"]);
    let value = refused(&request, "accepted_anomaly_unknown");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("ANOM-9")
    );
    assert_eq!(phase(&fixture, "run-unknown"), "decision_ready");
    assert_eq!(acknowledgements(&fixture, "run-unknown"), 0);

    let cases = [
        ("evidence_status", "{\"requirements\":[{\"id\":\"FR-1\"}]}"),
        (
            "evidence_status",
            "{\"requirements\":[{\"criteria\":[{\"id\":\"x\",\"evidence_status\":\"none\"}]}]}",
        ),
        ("soup_report", "{\"rows\":[{\"id\":\"SOUP-1\"}]}"),
        ("anomalies", "{\"anomalies\":[{\"id\":\"A\"}]}"),
        ("anomalies", "[1]"),
        ("anomalies", "not json"),
    ];
    for (index, (member, content)) in cases.into_iter().enumerate() {
        let run = format!("run-bad-{index}");
        let path = fixture.input(&format!("bad-{index}.json"), content);
        let mut request = present_request(&fixture, &run);
        request[member] = json!(path);
        let value = refused(&request, "release_input_unreadable");
        assert!(
            value["message"].as_str().expect("message").contains(&path),
            "{value}"
        );
        assert_eq!(phase(&fixture, &run), "capture", "{member}: {content}");
    }
}

/// Mints a release commit's worth of files for the document the workflow emitted.
fn commit_release(fixture: &Fixture, release: &Value, snapshot: &str) -> String {
    let record_path = release["record_path"].as_str().expect("record_path");
    let document = release["document"].as_str().expect("document");
    commit_files(
        &fixture.repo(),
        &[(record_path, document), (SNAPSHOT_PATH, snapshot)],
        "release",
    )
}

#[test]
#[trace("FR-048-AC-10")]
fn tc_459_the_emitted_record_and_message_yield_released_after_the_owner_commits_and_signs() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-e2e");
    request["snapshot_file"] = json!(fixture.input("snapshot.json", SNAPSHOT_TEXT));
    request["anomalies"] = json!(fixture.input("anomalies.json", ANOMALIES));
    ok(&request);
    let head_before = git(&fixture.repo(), &["rev-parse", "HEAD"]);

    let mut decide = decide_request(&fixture, "run-e2e", Some("release"));
    decide["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2"]);
    let release = ok(&decide)["release"].clone();
    assert_eq!(git(&fixture.repo(), &["rev-parse", "HEAD"]), head_before);
    assert_eq!(release["record_path"], RECORD_PATH);

    // The owner commits the record and the snapshot as one child of the
    // baseline commit, completes the digest line and signs with `git tag -s`.
    let commit = commit_release(&fixture, &release, SNAPSHOT_TEXT);
    let id = git(
        &fixture.repo(),
        &["rev-parse", &format!("{commit}:{RECORD_PATH}")],
    );
    let message = release["tag_message"]
        .as_str()
        .expect("tag message")
        .replace(
            "Approved-Record-Digest: git-blob:",
            &format!("Approved-Record-Digest: git-blob:{id}"),
        );
    let public = fixture.root().join("a.pub");
    git(
        &fixture.repo(),
        &[
            "-c",
            "gpg.format=ssh",
            "-c",
            &format!("user.signingkey={}", public.display()),
            "tag",
            "-s",
            "-m",
            &message,
            "v1",
            &commit,
        ],
    );
    let (output, verdict) = command(
        "release-verify",
        &json!({
            "protocol": "engineering-assurance.release-verify-request/v1",
            "repository": fixture.repo(),
            "tag": "v1",
            "record_path": RECORD_PATH,
            "allowed_signers": fixture.root().join("allowed_signers"),
        }),
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(verdict["status"], "released", "{verdict}");
    assert_eq!(verdict["approver"], OWNER);
    assert_eq!(verdict["meaning"], json!(["approved for release"]));
    assert_eq!(verdict["accepted_anomalies"], json!(["ANOM-1", "ANOM-2"]));
    assert_eq!(verdict["release"]["snapshot_path"], SNAPSHOT_PATH);
}

#[test]
#[trace("FR-048-AC-11")]
fn tc_460_a_snapshot_path_at_the_baseline_or_breaking_the_path_rules_is_refused() {
    let fixture = fixture();
    for (index, path) in ["soup/s.md", "spec/a.md", "spec"].into_iter().enumerate() {
        let run = format!("run-present-{index}");
        let mut request = present_request(&fixture, &run);
        request["snapshot_path"] = json!(path);
        ok(&request);
        let mut decide = decide_request(&fixture, &run, Some("release"));
        decide["snapshot_path"] = json!(path);
        refused(&decide, "snapshot_path_present_at_baseline");
        assert_eq!(phase(&fixture, &run), "decision_ready", "{path}");
        assert_eq!(acknowledgements(&fixture, &run), 0, "{path}");
    }
    for (index, path) in [
        "/abs/snapshot.json",
        "a/../b.json",
        "a/*.json",
        "a/\u{1}b",
        " lead/x.json",
    ]
    .into_iter()
    .enumerate()
    {
        let run = format!("run-invalid-{index}");
        let mut request = present_request(&fixture, &run);
        request["snapshot_path"] = json!(path);
        ok(&request);
        let mut decide = decide_request(&fixture, &run, Some("release"));
        decide["snapshot_path"] = json!(path);
        refused(&decide, "release_snapshot_path_invalid");
        assert_eq!(phase(&fixture, &run), "decision_ready", "{path:?}");
        assert_eq!(acknowledgements(&fixture, &run), 0, "{path:?}");
    }
}

#[test]
#[trace("FR-048-AC-12")]
fn tc_461_a_supplied_snapshot_is_shown_verbatim_with_its_path_and_an_unsupplied_one_is_not_provided()
 {
    let fixture = fixture();
    let shown = present_all(&fixture, "run-snap", ANOMALIES)["presentation"]["snapshot"].clone();
    assert_eq!(shown["snapshot_path"], SNAPSHOT_PATH);
    assert_eq!(shown["file"]["state"], "supplied");
    assert_eq!(shown["file"]["text"], SNAPSHOT_TEXT);
    let retained = ix_flow(&fixture, &["status", "run-snap"])["data"]["items"]["release_presentation"][0]["snapshot"]["file"]["text"].clone();
    assert_eq!(retained, SNAPSHOT_TEXT);

    let none = ok(&present_request(&fixture, "run-nosnap"))["presentation"]["snapshot"].clone();
    assert_eq!(none["snapshot_path"], SNAPSHOT_PATH);
    assert_eq!(none["file"], json!({"state": "not provided"}));
}

#[test]
#[trace("FR-048-AC-22")]
fn the_release_decision_keeps_the_presented_sbom_binding() {
    let fixture = fixture();
    let run_id = "run-sbom";
    let binding = json!({
        "artifact_ref": "release/shipped.cdx.json",
        "media_type": "application/vnd.cyclonedx+json",
        "digest": format!("sha256:{}", "7".repeat(64)),
    });
    let mut request = present_request(&fixture, run_id);
    request["sbom_artifact"] = binding.clone();
    assert_eq!(ok(&request)["presentation"]["sbom_artifact"], binding);
    let before = tree_snapshot(&fixture.state());
    let mut decision = decide_request(&fixture, run_id, Some("release"));
    for (member, value) in [
        ("artifact_ref", json!("release/substituted.cdx.json")),
        ("digest", json!(format!("sha256:{}", "2".repeat(64)))),
    ] {
        decision["sbom_artifact"] = binding.clone();
        decision["sbom_artifact"][member] = value;
        refused(&decision, "workflow_binding_invalid");
        assert_eq!(tree_snapshot(&fixture.state()), before);
    }
    decision["sbom_artifact"] = binding.clone();
    let release = ok(&decision);
    let document = release["release"]["document"]
        .as_str()
        .expect("release document");
    let frontmatter = engineering_assurance::release::frontmatter(document).expect("frontmatter");
    let frontmatter =
        engineering_assurance::structured_yaml::parse_unambiguous_yaml_json(frontmatter.as_bytes())
            .expect("valid frontmatter");
    assert_eq!(frontmatter["sbom_artifact"], binding);
}

#[test]
#[trace("FR-048-AC-13")]
fn tc_462_the_choice_cannot_change_after_the_gate_is_acknowledged() {
    let fixture = fixture();
    present_all(&fixture, "run-fixed", ANOMALIES);
    let mut request = decide_request(&fixture, "run-fixed", Some("release"));
    request["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2"]);
    let first = ok(&request);
    let before = tree_snapshot(&fixture.state());

    // The same choice returns the stored document and message unchanged.
    let repeated = ok(&request);
    assert_eq!(repeated["release"], first["release"]);
    assert_eq!(repeated["decision"], first["decision"]);

    let mut other_meaning = request.clone();
    other_meaning["meaning"] = json!("a different meaning");
    refused(&other_meaning, "release_decision_changed");
    let mut other_order = request.clone();
    other_order["accepted_anomalies"] = json!(["ANOM-2", "ANOM-1"]);
    refused(&other_order, "release_decision_changed");
    assert_eq!(tree_snapshot(&fixture.state()), before);
}

#[test]
#[trace("FR-048-AC-14")]
fn tc_463_the_generic_workflow_host_cannot_reach_released_without_a_presentation() {
    let fixture = fixture();
    let binding = json!({
        "run_id": "run-generic",
        "repository_id": fixture.repo(),
        "workflow": "release-decision",
        "workflow_version": "0.1.0",
        "decision_boundary": "generic",
        "decision_owner": OWNER,
    });
    let host = |operation: &str, choice: Option<&str>| {
        let mut request = json!({
            "protocol": "engineering-assurance.workflow-host/v1",
            "operation": operation,
            "state_dir": fixture.state(),
            "skill_root": skill_root(),
            "ix_flow_executable": "ix-flow",
            "binding": binding,
        });
        if let Some(choice) = choice {
            request["choice"] = json!(choice);
        }
        command("workflow-host", &request)
    };
    let (output, _) = host("start_or_resume", None);
    assert_eq!(output.status.code(), Some(0));
    let answers = r#"{"release_id":"REL-1","name":"n","baseline_commit":"c","snapshot_path":"s","record_path":"r","owner":"o"}"#;
    ix_flow(
        &fixture,
        &[
            "record-answers",
            "run-generic",
            "release",
            "--answers",
            answers,
        ],
    );
    assert_eq!(
        ix_flow(&fixture, &["advance", "run-generic", "evidence_ready"])["ok"],
        true
    );
    let blocked = ix_flow(&fixture, &["advance", "run-generic", "decision_ready"]);
    assert_eq!(blocked["state"], "invariant_failed", "{blocked}");
    assert_eq!(
        blocked["error"]["details"]["invariantCode"],
        "release_presentation_missing"
    );

    let (output, value) = host("decide", Some("release"));
    assert_eq!(output.status.code(), Some(2), "{value}");
    assert_eq!(value["code"], "workflow_transition_invalid", "{value}");
    assert_eq!(phase(&fixture, "run-generic"), "evidence_ready");
    assert_eq!(acknowledgements(&fixture, "run-generic"), 0);
}

/// A JSON document whose `pad` member nests `count` zeros `depth` deep: small
/// compact, large once an indenting printer gives each zero its own indented line.
fn nested_evidence(count: usize, depth: usize) -> String {
    format!(
        "{{\"requirements\":[],\"pad\":{}{}0{}}}",
        "[".repeat(depth),
        "0,".repeat(count),
        "]".repeat(depth)
    )
}

/// The one bound on every supplied input and on the printed presentation.
const BOUND: usize = 8 * 1024 * 1024;
/// What the host reads of one ix-flow answer.
const HOST_READ: usize = 16 * 1024 * 1024;

/// The printed size a refused presentation reports in its message.
fn reported_size(message: &str) -> usize {
    message
        .split_whitespace()
        .skip_while(|word| *word != "is")
        .nth(1)
        .and_then(|word| word.parse().ok())
        .unwrap_or_else(|| panic!("no printed size in {message}"))
}

#[test]
#[trace("FR-048-AC-15")]
fn tc_464_the_printed_presentation_is_bounded_so_no_input_can_wedge_a_run() {
    let fixture = fixture();
    // 1.5 MiB of U+0001 is within the file limit and 9 MiB once escaped.
    let heavy = "\u{1}".repeat(3 * 512 * 1024);
    let mut request = present_request(&fixture, "run-heavy");
    request["snapshot_file"] = json!(fixture.input("heavy.txt", &heavy));
    refused(&request, "release_presentation_too_large");
    assert_eq!(phase(&fixture, "run-heavy"), "capture");
    // A file over the raw limit is refused naming the file.
    let huge = fixture.input("huge.txt", &"\u{1}".repeat(BOUND + 1));
    request["snapshot_file"] = json!(huge);
    let value = refused(&request, "release_input_unreadable");
    assert!(value["message"].as_str().expect("message").contains(&huge));

    // A 4 MiB file of zeros nested 20 deep is small compact but huge as ix-flow
    // prints it; it is refused before the run changes.
    let mut nested = present_request(&fixture, "run-nested");
    nested["evidence_status"] =
        json!(fixture.input("nested.json", &nested_evidence(2_000_000, 20)));
    refused(&nested, "release_presentation_too_large");
    assert_eq!(phase(&fixture, "run-nested"), "capture");
    let status = ix_flow(&fixture, &["status", "run-nested"]);
    assert_eq!(status["data"]["items"]["release_presentation"], Value::Null);

    // A few KiB under the bound the run is presented, ix-flow still prints it
    // within the host read, and it is still decidable. The printed overhead is
    // taken from the workflow's own refusal of a known input, so the near input
    // is built from the bound.
    let escaped = 6;
    let probe_chars = 2 * 1024 * 1024;
    let mut probe = present_request(&fixture, "run-probe");
    probe["snapshot_file"] = json!(fixture.input("probe.txt", &"\u{1}".repeat(probe_chars)));
    let message = refused(&probe, "release_presentation_too_large")["message"]
        .as_str()
        .expect("message")
        .to_owned();
    let overhead = reported_size(&message) - probe_chars * escaped;
    let near_chars = (BOUND - 4 * 1024 - overhead) / escaped;
    let mut near = present_request(&fixture, "run-near");
    near["snapshot_file"] = json!(fixture.input("near.txt", &"\u{1}".repeat(near_chars)));
    ok(&near);
    let printed = Command::new("ix-flow")
        .args(["status", "run-near", "--json", "--state-dir"])
        .arg(fixture.state())
        .output()
        .expect("ix-flow");
    assert!(
        printed.stdout.len() > BOUND - 16 * 1024,
        "{}",
        printed.stdout.len()
    );
    assert!(printed.stdout.len() < HOST_READ, "{}", printed.stdout.len());
    let decided = ok(&decide_request(&fixture, "run-near", Some("reject")));
    assert_eq!(decided["decision"]["outcome"], "rejected");
}

#[test]
#[trace("FR-048-AC-15")]
fn tc_465_a_fifo_or_non_utf8_input_is_unreadable_and_never_hangs() {
    let fixture = fixture();
    let fifo = fixture.root().join("fifo.json");
    run_program("mkfifo", fixture.root(), &[fifo.to_str().expect("utf-8")]);
    let mut request = present_request(&fixture, "run-fifo");
    request["evidence_status"] = json!(fifo);
    let value = refused(&request, "release_input_unreadable");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("fifo.json")
    );

    let binary = fixture.root().join("snapshot.bin");
    fs::write(&binary, [0xff, 0xfe, 0x00]).expect("binary file");
    let mut request = present_request(&fixture, "run-binary");
    request["snapshot_file"] = json!(binary);
    let value = refused(&request, "release_input_unreadable");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("snapshot.bin")
    );
    assert_eq!(phase(&fixture, "run-binary"), "capture");
}

#[test]
#[trace("FR-048-AC-15")]
fn tc_466_deciding_an_unknown_run_makes_no_run() {
    let fixture = fixture();
    let before = tree_snapshot(&fixture.state());
    for choice in [None, Some("reject"), Some("release")] {
        refused(
            &decide_request(&fixture, "run-unknown-id", choice),
            "workflow_run_not_found",
        );
    }
    assert_eq!(tree_snapshot(&fixture.state()), before);
}

#[test]
#[trace("FR-048-AC-16")]
fn tc_467_a_record_path_at_the_baseline_refuses_the_release_and_reject_stays_available() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-record");
    request["record_path"] = json!("spec/a.md");
    ok(&request);
    refused(
        &decide_request(&fixture, "run-record", Some("release")),
        "record_path_present_at_baseline",
    );
    assert_eq!(acknowledgements(&fixture, "run-record"), 0);
    let reject = decide_request(&fixture, "run-record", Some("reject"));
    assert_eq!(ok(&reject)["decision"]["outcome"], "rejected");
}

#[test]
#[trace("FR-048-AC-8")]
fn tc_468_an_interrupted_run_resumes_from_evidence_ready() {
    let fixture = fixture();
    let mut failed = present_request(&fixture, "run-mid");
    failed["soup_report"] = json!(fixture.root().join("absent.json"));
    refused(&failed, "release_input_unreadable");
    let answers = json!({
        "release_id": "REL-1",
        "name": NAME,
        "baseline_commit": fixture.baseline,
        "snapshot_path": SNAPSHOT_PATH,
        "record_path": RECORD_PATH,
        "owner": OWNER,
    })
    .to_string();
    ix_flow(
        &fixture,
        &[
            "record-answers",
            "run-mid",
            "release",
            "--answers",
            &answers,
        ],
    );
    ix_flow(&fixture, &["advance", "run-mid", "evidence_ready"]);
    assert_eq!(phase(&fixture, "run-mid"), "evidence_ready");

    let resumed = ok(&present_request(&fixture, "run-mid"));
    assert_eq!(resumed["snapshot"]["phase"], "decision_ready");
    let status = ix_flow(&fixture, &["status", "run-mid"]);
    assert_eq!(
        status["data"]["items"]["release_presentation"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        status["data"]["items"]["release_request"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
#[trace("FR-048-AC-17")]
fn tc_469_an_unreadable_anomaly_document_is_shown_and_must_be_named_as_accepted() {
    let fixture = fixture();
    let report = r#"{"anomalies":[],"unreadable":[{"path":"spec/anomalies/AN-9.md","code":"anomaly.no-record"}]}"#;
    let presented = present_all(&fixture, "run-unreadable", report);
    assert_eq!(
        presented["presentation"]["anomalies"]["unreadable"],
        json!([{"path": "spec/anomalies/AN-9.md", "code": "anomaly.no-record"}])
    );
    assert_eq!(
        presented["presentation"]["anomalies"]["document"],
        serde_json::from_str::<Value>(report).expect("fixture")
    );
    let mut request = decide_request(&fixture, "run-unreadable", Some("release"));
    let value = refused(&request, "anomaly_not_accepted");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("AN-9.md")
    );
    request["accepted_anomalies"] = json!(["spec/anomalies/AN-9.md"]);
    let decided = ok(&request);
    assert!(
        decided["release"]["document"]
            .as_str()
            .expect("document")
            .contains("accepted_anomalies:\n  - \"spec/anomalies/AN-9.md\"\n")
    );
}

/// A run presented with two anomalies and nothing accepted.
fn presented_with_anomalies(fixture: &Fixture, run: &str) {
    present_all(fixture, run, ANOMALIES);
}

#[test]
#[trace("FR-048-AC-14")]
fn tc_471_the_generic_host_cannot_release_a_presented_run_without_a_stored_outcome() {
    let fixture = fixture();
    presented_with_anomalies(&fixture, "run-generic-presented");
    let binding = json!({
        "run_id": "run-generic-presented",
        "repository_id": fixture.repo(),
        "workflow": "release-decision",
        "workflow_version": "0.1.0",
        "decision_boundary": format!(
            r#"{{"name":"{NAME}","baseline_commit":"{}","snapshot_path":"{SNAPSHOT_PATH}"}}"#,
            fixture.baseline
        ),
        "decision_owner": OWNER,
    });
    let before = tree_snapshot(&fixture.state());
    let (output, value) = command(
        "workflow-host",
        &json!({
            "protocol": "engineering-assurance.workflow-host/v1",
            "operation": "decide",
            "state_dir": fixture.state(),
            "skill_root": skill_root(),
            "ix_flow_executable": "ix-flow",
            "binding": binding,
            "choice": "release",
        }),
    );
    assert_eq!(output.status.code(), Some(2), "{value}");
    // A deterministic refusal names the invariant; it is not an unknown outcome.
    assert_eq!(value["code"], "workflow_invariant_refused", "{value}");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("release_outcome_missing"),
        "{value}"
    );
    assert_eq!(tree_snapshot(&fixture.state()), before);
    assert_eq!(phase(&fixture, "run-generic-presented"), "decision_ready");
    assert_eq!(acknowledgements(&fixture, "run-generic-presented"), 0);
    // Nor can the terminal be reached with a raw advance.
    let blocked = ix_flow(&fixture, &["advance", "run-generic-presented", "released"]);
    assert_eq!(
        blocked["error"]["details"]["invariantCode"], "release_outcome_missing",
        "{blocked}"
    );
    assert_eq!(phase(&fixture, "run-generic-presented"), "decision_ready");
}

#[test]
#[trace("FR-048-AC-13")]
fn tc_472_a_refused_release_on_a_rejected_run_changes_no_state() {
    let fixture = fixture();
    presented_with_anomalies(&fixture, "run-rejected");
    ok(&decide_request(&fixture, "run-rejected", Some("reject")));
    let before = tree_snapshot(&fixture.state());
    let mut request = decide_request(&fixture, "run-rejected", Some("release"));
    request["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2"]);
    refused(&request, "workflow_decision_conflict");
    assert_eq!(tree_snapshot(&fixture.state()), before);
    let status = ix_flow(&fixture, &["status", "run-rejected"]);
    assert_eq!(status["data"]["items"]["release_outcome"], Value::Null);
}

#[test]
#[trace("FR-048-AC-13")]
fn tc_473_the_outcome_is_fixed_once_the_gate_is_acknowledged_even_before_the_terminal_advance() {
    let fixture = fixture();
    present_all(&fixture, "run-interrupted", r#"{"anomalies":[]}"#);
    // The state an interruption leaves: the outcome stored, the gate
    // acknowledged by the owner, the terminal advance not made.
    let outcome = json!({
        "id": "outcome",
        "meaning": "first meaning",
        "accepted_anomalies": [],
        "document": "---\nid: REL-1\n---\n",
        "record_path": RECORD_PATH,
        "tag_message": "Release x\n",
    })
    .to_string();
    ix_flow(
        &fixture,
        &[
            "add-item",
            "run-interrupted",
            "release_outcome",
            "--item",
            &outcome,
        ],
    );
    let gate = ix_flow(&fixture, &["advance", "run-interrupted", "released"]);
    let token = gate["open_gates"][0]["token"]
        .as_str()
        .expect("gate token")
        .to_owned();
    let acked = ix_flow(
        &fixture,
        &[
            "ack",
            "run-interrupted",
            &token,
            "--reviewer",
            OWNER,
            "--kind",
            "decision",
            "--note",
            "release",
        ],
    );
    assert_eq!(acked["ok"], true, "{acked}");
    assert_eq!(phase(&fixture, "run-interrupted"), "decision_ready");

    let before = tree_snapshot(&fixture.state());
    let mut changed = decide_request(&fixture, "run-interrupted", Some("release"));
    changed["meaning"] = json!("second meaning");
    refused(&changed, "release_decision_changed");
    assert_eq!(tree_snapshot(&fixture.state()), before);

    // The unchanged choice completes the interrupted advance with the stored outcome.
    let mut same = decide_request(&fixture, "run-interrupted", Some("release"));
    same["meaning"] = json!("first meaning");
    let decided = ok(&same);
    assert_eq!(decided["decision"]["outcome"], "released");
    assert_eq!(decided["release"]["tag_message"], "Release x\n");
}

const RISK_SUMMARY: &str = r#"{"attribution":"Regions come from the project's policy.","rows":[{"hazard":"HAZ-1","situation":null}]}"#;

fn evaluation_document(decision: &str) -> String {
    format!(
        "---\nid: ORE-1\ntitle: \"Overall\"\ntype: overall_residual_risk_evaluation\n---\n\n\
         | Product | Decision | Rationale | Decided by |\n| - | - | - | - |\n\
         | Brake | {decision} | Because. | A. Person |\n"
    )
}

fn review_document(plan_executed: &str, readiness: &str) -> String {
    format!(
        "---\nid: RMR-1\ntitle: \"Review\"\ntype: risk_management_review\n---\n\n\
         | Reviewer | Plan executed | Post-production readiness | Statement |\n| - | - | - | - |\n\
         | A. Reviewer | {plan_executed} | {readiness} | Said so. |\n"
    )
}

fn present_with_risk(fixture: &Fixture, run: &str, evaluation: &str, review: &str) -> Value {
    let mut request = present_request(fixture, run);
    request["anomalies"] = json!(fixture.input("anomalies.json", ANOMALIES));
    request["risk_summary"] = json!(fixture.input("risk.json", RISK_SUMMARY));
    request["overall_evaluation"] = json!(fixture.input("evaluation.md", evaluation));
    request["risk_review"] = json!(fixture.input("review.md", review));
    ok(&request)
}

#[test]
#[trace("FR-048-AC-18")]
fn the_presentation_shows_the_risk_files_verbatim_or_not_provided() {
    let fixture = fixture();
    let evaluation = evaluation_document("accepted");
    let review = review_document("yes", "ready");
    let presented = present_with_risk(&fixture, "run-risk", &evaluation, &review);
    let risk = &presented["presentation"]["risk"];
    assert_eq!(risk["summary"]["state"], "supplied");
    assert_eq!(
        risk["summary"]["document"],
        serde_json::from_str::<Value>(RISK_SUMMARY).expect("fixture")
    );
    assert_eq!(risk["overall_evaluation"]["state"], "supplied");
    assert_eq!(risk["overall_evaluation"]["text"], evaluation);
    assert_eq!(risk["review"]["text"], review);
    assert!(
        risk["review"]["source"]
            .as_str()
            .expect("source")
            .ends_with("review.md")
    );
    let retained = ix_flow(&fixture, &["status", "run-risk"])["data"]["items"]["release_presentation"][0]["risk"]["review"]["text"].clone();
    assert_eq!(retained, review);

    let none = ok(&present_request(&fixture, "run-norisk"))["presentation"]["risk"].clone();
    for member in ["summary", "overall_evaluation", "review"] {
        assert_eq!(none[member], json!({"state": "not provided"}), "{member}");
    }
}

#[test]
#[trace("FR-048-AC-19")]
fn the_release_choice_does_not_depend_on_what_the_risk_files_say() {
    let fixture = fixture();
    let cases = [
        ("accepted", "yes", "ready"),
        ("not_accepted", "no", "not_ready"),
        ("undecided", "partly", "not_ready"),
    ];
    for (index, (decision, executed, readiness)) in cases.into_iter().enumerate() {
        let run = format!("run-risk-{index}");
        let presented = present_with_risk(
            &fixture,
            &run,
            &evaluation_document(decision),
            &review_document(executed, readiness),
        );
        // The presentation names no verdict of its own: the risk member holds
        // exactly the three supplied sources, each exactly its own members.
        assert_eq!(
            keys(&presented["presentation"]["risk"]),
            ["overall_evaluation", "review", "summary"]
        );
        let risk = &presented["presentation"]["risk"];
        assert_eq!(keys(&risk["summary"]), ["document", "source", "state"]);
        assert_eq!(
            keys(&risk["overall_evaluation"]),
            ["source", "state", "text"]
        );
        assert_eq!(keys(&risk["review"]), ["source", "state", "text"]);

        // Both refusal grounds and the success behave as they do with no risk
        // files supplied.
        let mut request = decide_request(&fixture, &run, Some("release"));
        refused(&request, "anomaly_not_accepted");
        request["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2", "ANOM-9"]);
        refused(&request, "accepted_anomaly_unknown");
        assert_eq!(phase(&fixture, &run), "decision_ready", "{decision}");
        request["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2"]);
        let decided = ok(&request);
        assert!(decided["release"]["document"].is_string(), "{decision}");
        assert_eq!(phase(&fixture, &run), "released", "{decision}");
    }

    let mut bare = present_request(&fixture, "run-risk-none");
    bare["anomalies"] = json!(fixture.input("anomalies.json", ANOMALIES));
    ok(&bare);
    let mut request = decide_request(&fixture, "run-risk-none", Some("release"));
    refused(&request, "anomaly_not_accepted");
    request["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2", "ANOM-9"]);
    refused(&request, "accepted_anomaly_unknown");
    request["accepted_anomalies"] = json!(["ANOM-1", "ANOM-2"]);
    assert!(ok(&request)["release"]["document"].is_string());
}

/// The sorted member names of a JSON object.
fn keys(value: &Value) -> Vec<&str> {
    let mut names: Vec<&str> = value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    names.sort_unstable();
    names
}

#[test]
#[trace("FR-048-AC-18")]
fn risk_documents_saved_with_crlf_line_ends_are_accepted_by_their_type() {
    let fixture = fixture();
    let crlf = |text: String| text.replace('\n', "\r\n");
    let evaluation = crlf(evaluation_document("accepted"));
    let review = crlf(review_document("yes", "ready"));
    let presented = present_with_risk(&fixture, "run-crlf", &evaluation, &review);
    let risk = &presented["presentation"]["risk"];
    assert_eq!(risk["overall_evaluation"]["text"], evaluation);
    assert_eq!(risk["review"]["text"], review);

    let mut request = present_request(&fixture, "run-crlf-wrong");
    request["risk_review"] = json!(fixture.input("wrong.md", &evaluation));
    refused(&request, "release_input_unreadable");
}

#[test]
#[trace("FR-048-AC-20")]
fn a_risk_file_of_the_wrong_shape_is_unreadable_and_stops_before_the_gate() {
    let fixture = fixture();
    let cases = [
        ("risk_summary", "{\"attribution\":\"x\"}".to_owned()),
        ("risk_summary", "[1]".to_owned()),
        ("overall_evaluation", review_document("yes", "ready")),
        ("overall_evaluation", "no frontmatter".to_owned()),
        ("risk_review", evaluation_document("accepted")),
    ];
    for (index, (member, content)) in cases.into_iter().enumerate() {
        let run = format!("run-risk-bad-{index}");
        let path = fixture.input(&format!("risk-bad-{index}.txt"), &content);
        let mut request = present_request(&fixture, &run);
        request[member] = json!(path);
        let value = refused(&request, "release_input_unreadable");
        assert!(
            value["message"].as_str().expect("message").contains(&path),
            "{value}"
        );
        assert_eq!(phase(&fixture, &run), "capture", "{member}");
    }
}

#[test]
#[trace("FR-048-AC-21")]
fn a_present_without_the_anomaly_report_or_with_a_blank_name_or_unknown_commit_is_refused() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-no-report");
    request.as_object_mut().expect("object").remove("anomalies");
    refused(&request, "release_decision_request_invalid");
    let mut request = present_request(&fixture, "run-null-report");
    request["anomalies"] = Value::Null;
    refused(&request, "release_decision_request_invalid");
    let mut request = present_request(&fixture, "run-blank-name");
    request["name"] = json!("  ");
    refused(&request, "release_decision_request_invalid");
    let mut request = present_request(&fixture, "run-unknown-commit");
    request["baseline_commit"] = json!("1".repeat(fixture.baseline.len()));
    refused(&request, "baseline_commit_unknown");
    assert!(
        !fixture.state().join("run-no-report").exists()
            && ix_flow(&fixture, &["status", "run-no-report"])["ok"] != true
    );
}

/// What `quoin anomaly report spec --json` printed, with exit status 1, for a
/// repository of two anomalies and one document Quoin could not read.
const QUOIN_REPORT: &str = include_str!("fixtures/quoin-anomaly-report/with-unreadable.json");

#[test]
#[trace("FR-048-AC-17", "FR-048-AC-21")]
fn a_real_quoin_anomaly_report_is_presented_verbatim_and_every_entry_is_named_as_accepted() {
    let fixture = fixture();
    let presented = present_all(&fixture, "run-quoin", QUOIN_REPORT);
    let anomalies = &presented["presentation"]["anomalies"];
    assert_eq!(
        anomalies["document"],
        serde_json::from_str::<Value>(QUOIN_REPORT).expect("fixture")
    );
    assert_eq!(
        anomalies["items"],
        json!([
            {"id": "AN-001", "status": "identified"},
            {"id": "AN-002", "status": "assessed"},
        ])
    );
    assert_eq!(
        anomalies["unreadable"],
        json!([{"path": "spec/AN-003.md", "code": "missing"}])
    );
    let mut request = decide_request(&fixture, "run-quoin", Some("release"));
    request["accepted_anomalies"] = json!(["AN-001", "AN-002"]);
    let value = refused(&request, "anomaly_not_accepted");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("spec/AN-003.md"),
        "{value}"
    );
    request["accepted_anomalies"] = json!(["AN-001", "AN-002", "spec/AN-003.md"]);
    let release = ok(&request)["release"].clone();
    let document = release["document"].as_str().expect("document");
    assert!(
        document.contains(
            "accepted_anomalies:\n  - \"AN-001\"\n  - \"AN-002\"\n  - \"spec/AN-003.md\"\n---"
        ),
        "{document}"
    );
    assert!(document.contains(&format!("baseline_commit: \"{}\"\n", fixture.baseline)));
    assert!(document.contains(&format!("name: \"{NAME}\"\n")));
    assert!(!document.contains("baseline:\n"), "{document}");
}

/// Evidence status shaped as Quoin writes it: requirements carrying large
/// per-requirement detail that the workflow does not read, around a few
/// criteria it does.
fn padded_evidence(padding_bytes: usize) -> String {
    let padding = "x".repeat(padding_bytes);
    json!({
        "requirements": [{
            "id": "FR-1",
            "detail": padding,
            "criteria": [{"id": "FR-1-AC-1", "evidence_status": "bound"}],
        }]
    })
    .to_string()
}

#[test]
#[trace("FR-048-AC-15")]
fn a_real_size_evidence_status_over_one_mebibyte_is_accepted() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-real-size");
    let text = padded_evidence(2 * 1024 * 1024);
    assert!(text.len() > 1024 * 1024);
    request["evidence_status"] = json!(fixture.input("evidence-large.json", &text));
    let presented = ok(&request);
    assert_eq!(
        presented["presentation"]["evidence_status"]["state"],
        "supplied"
    );
}

#[test]
#[trace("FR-048-AC-15")]
fn an_input_over_eight_mebibytes_is_refused_naming_the_file() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-over-bound");
    let path = fixture.input("evidence-over.json", &padded_evidence(8 * 1024 * 1024));
    request["evidence_status"] = json!(path);
    let value = refused(&request, "release_input_unreadable");
    assert!(value["message"].as_str().expect("message").contains(&path));
}

/// A `present` request that supplies every input.
fn every_input(fixture: &Fixture, run: &str) -> Value {
    let mut request = present_request(fixture, run);
    for (member, name, text) in [
        ("evidence_status", "evidence.json", EVIDENCE),
        ("soup_report", "soup.json", SOUP),
        ("anomalies", "anomalies.json", ANOMALIES),
        ("risk_summary", "risk.json", r#"{"rows":[{"score":1.0}]}"#),
        ("snapshot_file", "snapshot.json", SNAPSHOT_TEXT),
    ] {
        request[member] = json!(fixture.input(name, text));
    }
    request["overall_evaluation"] =
        json!(fixture.input("evaluation.md", &evaluation_document("acceptable")));
    request["risk_review"] = json!(fixture.input("review.md", &review_document("yes", "ready")));
    request
}

fn digest_of(answer: &Value) -> &str {
    answer["presentation_sha256"]
        .as_str()
        .expect("presentation_sha256")
}

fn retained(fixture: &Fixture, run: &str) -> Value {
    ix_flow(fixture, &["status", run])["data"]["items"]["release_presentation"][0].clone()
}

#[test]
#[trace("FR-048-AC-23")]
fn presented_again_the_run_shows_each_input_as_it_is_now_and_names_it() {
    let fixture = fixture();
    let other_text = |name: &str, text: &str| json!(fixture.input(name, text));
    let changes: [(&str, Value, &str, &str); 9] = [
        ("release_id", json!("REL-2"), "/release_id", "REL-2"),
        (
            "record_path",
            json!("release/REL-2.md"),
            "/record_path",
            "release/REL-2.md",
        ),
        (
            "evidence_status",
            other_text(
                "evidence-2.json",
                r#"{"requirements":[{"criteria":[{"id":"FR-9-AC-1","evidence_status":"stale"}]}]}"#,
            ),
            "/evidence_status/criteria/0/id",
            "FR-9-AC-1",
        ),
        (
            "soup_report",
            other_text(
                "soup-2.json",
                r#"{"rows":[{"purl":"pkg:cargo/serde@2.0.0"}]}"#,
            ),
            "/soup/report/document/rows/0/purl",
            "pkg:cargo/serde@2.0.0",
        ),
        (
            "anomalies",
            other_text(
                "anomalies-2.json",
                r#"{"anomalies":[{"id":"ANOM-7","status":"open"}]}"#,
            ),
            "/anomalies/items/0/id",
            "ANOM-7",
        ),
        (
            "risk_summary",
            other_text("risk-2.json", r#"{"rows":[{"score":"high"}]}"#),
            "/risk/summary/document/rows/0/score",
            "high",
        ),
        (
            "overall_evaluation",
            other_text("evaluation-2.md", &evaluation_document("not_acceptable")),
            "/risk/overall_evaluation/text",
            &evaluation_document("not_acceptable"),
        ),
        (
            "risk_review",
            other_text("review-2.md", &review_document("no", "not ready")),
            "/risk/review/text",
            &review_document("no", "not ready"),
        ),
        (
            "snapshot_file",
            other_text("snapshot-2.json", "other snapshot"),
            "/snapshot/file/text",
            "other snapshot",
        ),
    ];
    for (member, value, shown_at, shown) in changes {
        let run = format!("run-again-{}", member.replace('_', "-"));
        let mut request = every_input(&fixture, &run);
        let first = ok(&request);
        assert!(first.get("replaced").is_none(), "{first}");

        request[member] = value;
        let second = ok(&request);
        assert_eq!(second["replaced"]["inputs"], json!([member]), "{second}");
        assert_eq!(
            second["replaced"]["presentation_sha256"],
            digest_of(&first),
            "{member}"
        );
        assert_ne!(digest_of(&second), digest_of(&first), "{member}");
        assert_eq!(
            second["presentation"].pointer(shown_at),
            Some(&json!(shown))
        );
        assert_eq!(retained(&fixture, &run), second["presentation"], "{member}");

        let third = ok(&request);
        assert!(third.get("replaced").is_none(), "{third}");
        assert_eq!(third["presentation"], second["presentation"], "{member}");
        assert_eq!(digest_of(&third), digest_of(&second), "{member}");
    }
}

#[test]
#[trace("FR-048-AC-23")]
fn presented_again_a_baseline_revision_that_moved_shows_its_new_commit() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-moved");
    request["baseline_commit"] = json!("main");
    let first = ok(&request);
    assert_eq!(first["presentation"]["baseline_commit"], fixture.baseline);

    let moved = commit_files(&fixture.repo(), &[("spec/b.md", "spec b\n")], "next");
    let second = ok(&request);
    assert_eq!(second["replaced"]["inputs"], json!(["baseline_commit"]));
    assert_eq!(second["presentation"]["baseline_commit"], moved);
}

#[test]
#[trace("FR-048-AC-23")]
fn presented_again_with_equal_content_the_presentation_and_its_digest_stay() {
    let fixture = fixture();
    let mut request = every_input(&fixture, "run-equal");
    let first = ok(&request);
    request["anomalies"] = json!(fixture.input("renamed.json", &format!("\n{ANOMALIES}\n")));
    let second = ok(&request);
    assert!(second.get("replaced").is_none(), "{second}");
    assert_eq!(second["presentation"], first["presentation"]);
    assert_eq!(digest_of(&second), digest_of(&first));
    // A caller can compute the digest from the answer.
    assert_eq!(
        digest_of(&first),
        engineering_assurance::change_record::canonical_digest(&first["presentation"])
            .expect("canonical JSON")
    );
}

const NEW_ANOMALY: &str = r#"{"anomalies":[{"id":"ANOM-7","status":"open"}]}"#;

#[test]
#[trace("FR-048-AC-24")]
fn presented_again_a_new_open_anomaly_must_be_named_as_accepted() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-new-anomaly");
    request["anomalies"] = json!(fixture.input("report.json", r#"{"anomalies":[]}"#));
    ok(&request);
    fixture.input("report.json", NEW_ANOMALY);
    let shown = ok(&request);
    assert_eq!(
        shown["presentation"]["anomalies"]["items"][0]["id"],
        "ANOM-7"
    );

    let mut decide = decide_request(&fixture, "run-new-anomaly", Some("release"));
    decide["presentation_sha256"] = shown["presentation_sha256"].clone();
    let value = refused(&decide, "anomaly_not_accepted");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("ANOM-7")
    );
    decide["accepted_anomalies"] = json!(["ANOM-7"]);
    let document = ok(&decide)["release"]["document"].clone();
    assert!(
        document
            .as_str()
            .expect("document")
            .contains("accepted_anomalies:\n  - \"ANOM-7\"\n")
    );
}

#[test]
#[trace("FR-048-AC-24")]
fn in_a_new_run_the_same_open_anomaly_must_be_named_as_accepted() {
    let fixture = fixture();
    let mut request = present_request(&fixture, "run-control");
    request["anomalies"] = json!(fixture.input("report.json", NEW_ANOMALY));
    ok(&request);
    let mut decide = decide_request(&fixture, "run-control", Some("release"));
    refused(&decide, "anomaly_not_accepted");
    decide["accepted_anomalies"] = json!(["ANOM-7"]);
    assert_eq!(ok(&decide)["decision"]["choice"], "release");
}

#[test]
#[trace("FR-048-AC-25")]
fn presented_again_only_a_choice_on_the_last_presentation_is_recorded() {
    let fixture = fixture();
    for choice in ["release", "reject"] {
        let run = format!("run-digest-{choice}");
        let mut request = present_request(&fixture, &run);
        let first = ok(&request);
        request["soup_report"] = json!(fixture.input("soup.json", SOUP));
        let second = ok(&request);

        let before = tree_snapshot(&fixture.state());
        let mut decide = decide_request(&fixture, &run, Some(choice));
        refused(&decide, "release_presentation_outdated");
        decide["presentation_sha256"] = first["presentation_sha256"].clone();
        let value = refused(&decide, "release_presentation_outdated");
        assert!(
            value["message"]
                .as_str()
                .expect("message")
                .contains("run `present` again")
        );
        assert_eq!(tree_snapshot(&fixture.state()), before);

        decide["presentation_sha256"] = second["presentation_sha256"].clone();
        assert_eq!(ok(&decide)["decision"]["choice"], choice);
        // The recorded choice can be read again in the same way.
        assert_eq!(ok(&decide)["decision"]["choice"], choice);
    }
}

#[test]
#[trace("FR-048-AC-25")]
fn a_run_presented_once_takes_a_choice_with_or_without_the_digest() {
    let fixture = fixture();
    ok(&present_request(&fixture, "run-once"));
    ok(&decide_request(&fixture, "run-once", Some("release")));

    let shown = ok(&present_request(&fixture, "run-once-digest"));
    let mut decide = decide_request(&fixture, "run-once-digest", None);
    decide["presentation_sha256"] = shown["presentation_sha256"].clone();
    refused(&decide, "release_decision_request_invalid");
    decide["choice"] = json!("reject");
    ok(&decide);
}

#[test]
#[trace("FR-048-AC-26")]
fn presented_again_after_a_choice_other_content_is_refused_by_name() {
    let fixture = fixture();
    for choice in ["release", "reject"] {
        let run = format!("run-chosen-{choice}");
        let mut request = present_request(&fixture, &run);
        let first = ok(&request);
        ok(&decide_request(&fixture, &run, Some(choice)));

        let same = ok(&request);
        assert_eq!(same["presentation"], first["presentation"]);

        let before = tree_snapshot(&fixture.state());
        request["anomalies"] = json!(fixture.input("report.json", NEW_ANOMALY));
        request["record_path"] = json!("release/other.md");
        let value = refused(&request, "release_decision_changed");
        let message = value["message"].as_str().expect("message");
        assert!(message.contains("record_path, anomalies;"), "{message}");
        assert!(message.contains("another run_id"), "{message}");
        assert_eq!(tree_snapshot(&fixture.state()), before);
    }
}

#[test]
#[trace("FR-048-AC-26")]
fn presented_again_a_stored_outcome_without_an_acknowledgement_is_withdrawn() {
    let fixture = fixture();
    let run = "run-withdrawn";
    let mut request = present_request(&fixture, run);
    ok(&request);
    // The state an interruption leaves: the outcome stored, the gate open.
    let outcome = json!({
        "id": "outcome",
        "meaning": "approved for release",
        "accepted_anomalies": [],
        "document": "---\nid: REL-1\n---\n",
        "record_path": RECORD_PATH,
        "tag_message": "Release x\n",
    })
    .to_string();
    ix_flow(
        &fixture,
        &["add-item", run, "release_outcome", "--item", &outcome],
    );
    request["anomalies"] = json!(fixture.input("report.json", NEW_ANOMALY));
    let shown = ok(&request);

    let (output, value) = command(
        "workflow-host",
        &json!({
            "protocol": "engineering-assurance.workflow-host/v1",
            "operation": "decide",
            "state_dir": fixture.state(),
            "skill_root": skill_root(),
            "ix_flow_executable": "ix-flow",
            "binding": {
                "run_id": run,
                "repository_id": fixture.repo(),
                "workflow": "release-decision",
                "workflow_version": "0.1.0",
                "decision_boundary": format!(
                    r#"{{"name":"{NAME}","baseline_commit":"{}","snapshot_path":"{SNAPSHOT_PATH}"}}"#,
                    fixture.baseline
                ),
                "decision_owner": OWNER,
            },
            "choice": "release",
        }),
    );
    assert_eq!(output.status.code(), Some(2), "{value}");
    assert_eq!(value["code"], "workflow_invariant_refused", "{value}");
    assert_eq!(phase(&fixture, run), "decision_ready");

    let mut decide = decide_request(&fixture, run, Some("release"));
    decide["presentation_sha256"] = shown["presentation_sha256"].clone();
    refused(&decide, "anomaly_not_accepted");
    decide["accepted_anomalies"] = json!(["ANOM-7"]);
    let release = ok(&decide)["release"].clone();
    assert!(
        release["document"]
            .as_str()
            .expect("document")
            .contains("ANOM-7"),
        "{release}"
    );
}

/// Leaves each retained presentation of `state` as a version before
/// `release_id` wrote it.
fn as_an_earlier_version_left_it(state: &Path) {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(members) => {
                if let Some(Value::Array(items)) = members.get_mut("release_presentation") {
                    for item in items.iter_mut().filter_map(Value::as_object_mut) {
                        item.remove("release_id");
                        item.remove("record_path");
                    }
                }
                members.values_mut().for_each(strip);
            }
            Value::Array(values) => values.iter_mut().for_each(strip),
            _ => {}
        }
    }
    for (path, bytes) in tree_snapshot(state) {
        if let Ok(mut value) = serde_json::from_slice::<Value>(&bytes) {
            strip(&mut value);
            fs::write(state.join(path), value.to_string()).expect("state file");
        }
    }
}

#[test]
#[trace("FR-048-AC-27")]
fn a_run_left_open_by_an_earlier_version_is_presented_again_before_a_choice() {
    let fixture = fixture();
    let run = "run-earlier";
    let request = present_request(&fixture, run);
    let first = ok(&request);
    as_an_earlier_version_left_it(&fixture.state());
    assert_eq!(retained(&fixture, run).get("release_id"), None);

    let mut decide = decide_request(&fixture, run, Some("release"));
    refused(&decide, "release_presentation_outdated");
    decide["presentation_sha256"] = first["presentation_sha256"].clone();
    refused(&decide, "release_presentation_outdated");

    let shown = ok(&request);
    assert!(shown["presentation"]["release_id"].is_string(), "{shown}");
    decide["presentation_sha256"] = shown["presentation_sha256"].clone();
    assert_eq!(ok(&decide)["decision"]["choice"], "release");
}
