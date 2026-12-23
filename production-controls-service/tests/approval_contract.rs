// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The FR-041 result contract between its writer, `approval-verify` of the
//! root executable, and its reader here, `validate_approval_result`. The reader
//! keeps its own closed copy of the result shape, so every status the writer
//! can give is fed to it as the writer prints it. Keys, people and records are
//! fictional; `gitsign` is a stand-in that exits 0.

#![cfg(unix)]

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use engineering_assurance_production_controls::approval_result::{
    ApprovalExpectation, validate_approval_result,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "../../tests/support/second_signature.rs"]
mod second_signature;
#[path = "../../tests/support/unread_signer.rs"]
mod unread_signer;
#[path = "../../tests/support/verifier_marker.rs"]
#[allow(dead_code, reason = "only the policy fixture is used here")]
mod verifier_marker;

const RECORD_ID: &str = "fictional-review-17";
const DIGEST: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OWNER: &str = "ix://example-org/governance/person-owner";
const ISSUER: &str = "fictional-issuer";
const IDENTITY: &str = "owner@example.test";

struct Fixture {
    directory: tempfile::TempDir,
}

fn git(repository: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(arguments)
        .current_dir(repository)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("fixture directory");
        let root = directory.path();
        for name in ["owner", "second", "stranger"] {
            second_signature::generate(root, name, "ed25519");
        }
        let fixture = Self { directory };
        fs::write(fixture.signers(), fixture.signer_lines()).expect("signers");
        fs::create_dir(fixture.repository()).expect("repository");
        git(&fixture.repository(), &["init", "-q", "-b", "main"]);
        fs::create_dir(fixture.repository().join("trust")).expect("trust directory");
        fs::write(
            fixture.repository().join("trust/signers"),
            fixture.signer_lines(),
        )
        .expect("committed signers");
        let registry = json!({
            "protocol": "engineering-assurance.gitsign-identity-registry/v1",
            "entries": [{
                "certificate_identity": IDENTITY,
                "certificate_oidc_issuer": ISSUER,
                "principal": OWNER,
            }],
        });
        fs::write(
            fixture.repository().join("trust/registry.json"),
            registry.to_string(),
        )
        .expect("committed registry");
        git(&fixture.repository(), &["add", "trust"]);
        git(&fixture.repository(), &["commit", "-qm", "base"]);
        fixture
    }

    fn root(&self) -> &Path {
        self.directory.path()
    }

    fn repository(&self) -> PathBuf {
        self.root().join("repository")
    }

    fn signers(&self) -> PathBuf {
        self.root().join("signers")
    }

    fn signer_lines(&self) -> String {
        second_signature::signer_line(OWNER, self.root(), "owner")
    }

    /// Writes a tag of `HEAD` with `message`, signed by the key `signer`.
    fn tag(&self, name: &str, signer: &str, message: &str) {
        let payload = second_signature::payload(&self.repository(), name, "HEAD", message);
        second_signature::write_tag(
            &self.repository(),
            name,
            &self.root().join(signer),
            &payload,
        );
    }

    /// Points the tag `name` at the object with these bytes.
    fn write_object(&self, name: &str, object: &str) {
        let file = self.root().join("object");
        fs::write(&file, object).expect("object bytes");
        let file = file.to_str().expect("utf-8");
        let id = git(
            &self.repository(),
            &["hash-object", "-t", "tag", "-w", file],
        );
        git(
            &self.repository(),
            &["update-ref", &format!("refs/tags/{name}"), &id],
        );
    }

    /// The request the review verification sends (FR-106), with its absent
    /// optional members written as null.
    fn request(&self, tag: &str) -> Value {
        json!({
            "protocol": "engineering-assurance.approval-verify-request/v1",
            "repository": self.repository(),
            "tag": tag,
            "record_id": RECORD_ID,
            "record_digest": DIGEST,
            "allowed_signers": self.signers(),
            "gitsign": null,
            "identity_registry": null,
        })
    }
}

fn message(meaning: Option<&str>, digest: &str) -> String {
    let meaning = meaning.map_or(String::new(), |meaning| {
        format!("Signed-off-meaning: {meaning}\n")
    });
    format!(
        "Confirm the review\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {digest}\n{meaning}"
    )
}

/// The writer's answer to `request`, exactly as it prints it.
fn written(request: &Value, path: Option<&Path>) -> Vec<u8> {
    let writer = std::env::var_os("EA_CONTROL_VERIFIER")
        .expect("EA_CONTROL_VERIFIER must name the root EA binary built from this checkout");
    let mut command = Command::new(writer);
    command
        .args(["approval-verify", "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let mut child = command.spawn().expect("the writer starts");
    child
        .stdin
        .take()
        .expect("piped input")
        .write_all(request.to_string().as_bytes())
        .expect("the writer reads its request");
    let output = child.wait_with_output().expect("the writer ends");
    assert_eq!(output.status.code(), Some(0), "{request}: {output:?}");
    output.stdout
}

fn read(bytes: &[u8], request: &Value) -> Option<Value> {
    let text = |member: &str| request[member].as_str().expect("text member");
    validate_approval_result(
        bytes,
        &ApprovalExpectation {
            tag: text("tag"),
            record_id: text("record_id"),
            record_digest: text("record_digest"),
            allowed_signers: text("allowed_signers"),
            gitsign: Some(&request["gitsign"]).filter(|gitsign| !gitsign.is_null()),
            identity_registry: request["identity_registry"].as_str(),
        },
    )
    .map(|approval| approval.as_value().clone())
}

/// Checks that the reader takes the writer's result for `request` unchanged and
/// that it says `status`; returns it.
#[track_caller]
fn assert_agreed(request: &Value, status: &str, path: Option<&Path>) -> Value {
    let bytes = written(request, path);
    let result: Value = serde_json::from_slice(&bytes).expect("the writer prints JSON");
    assert_eq!(result["status"], status, "writer: {result}");
    let accepted = read(&bytes, request);
    assert_eq!(accepted.as_ref(), Some(&result), "reader refused {result}");
    result
}

#[test]
#[trace("FR-106-AC-6", "FR-106-AC-8")]
fn the_reader_takes_every_ssh_status_as_the_writer_prints_it() {
    let fixture = Fixture::new();
    let good = message(Some("Access review confirmed"), DIGEST);
    fixture.tag("approved", "owner", &good);
    fixture.tag("stranger", "stranger", &good);
    fixture.tag("meaning", "owner", &message(None, DIGEST));
    fixture.tag(
        "record",
        "owner",
        &message(Some("reviewed"), "sha256:other"),
    );
    let repository = fixture.repository();
    let object = git(&repository, &["cat-file", "tag", "approved"]);
    fixture.write_object(
        "altered",
        &format!("{}\n", object.replace("tag approved", "tag altered")),
    );
    git(&repository, &["tag", "-a", "-m", good.as_str(), "unsigned"]);
    git(&repository, &["tag", "lightweight"]);

    let mut statuses = BTreeSet::new();
    for (tag, status) in [
        ("approved", "approved"),
        ("refs/tags/approved", "approved"),
        ("stranger", "untrusted_signer"),
        ("meaning", "meaning_missing"),
        ("record", "wrong_record"),
        ("altered", "signed_bad"),
        ("unsigned", "unsigned"),
        ("lightweight", "unsigned"),
        ("absent", "unverifiable"),
    ] {
        statuses.insert(status);
        let result = assert_agreed(&fixture.request(tag), status, None);
        if status == "approved" {
            assert_eq!(result["approver"], OWNER);
        }
    }
    assert_eq!(statuses.len(), 7, "every status without a grade");

    let mut committed = fixture.request("approved");
    committed["allowed_signers"] = json!("main:trust/signers");
    let result = assert_agreed(&committed, "approved", None);
    assert_eq!(
        result["trust"]["allowed_signers_commit"],
        git(&repository, &["rev-parse", "main"])
    );
    committed["allowed_signers"] = json!("main:trust/absent");
    assert_agreed(&committed, "unverifiable", None);

    unread_signer::add_unread_entry(&fixture.signers());
    assert_agreed(&fixture.request("altered"), "unverifiable", None);
}

#[test]
#[trace("FR-106-AC-6", "FR-106-AC-8")]
fn the_reader_takes_every_graded_result_as_the_writer_prints_it() {
    let fixture = Fixture::new();
    let good = message(Some("reviewed"), DIGEST);
    fixture.tag("plain", "owner", &good);
    fixture.tag(
        "bad-second",
        "owner",
        &format!("{good}Second-Signature: AA AA\n"),
    );
    let root = fixture.root();
    second_signature::dual_tag(
        &fixture.repository(),
        "dual",
        &root.join("owner"),
        &root.join("second"),
        &good,
    );
    assert_agreed(&fixture.request("bad-second"), "second_signature_bad", None);
    // The second key is not a listed signer yet.
    let bytes = written(&fixture.request("dual"), None);
    let unlisted: Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_ne!(unlisted["status"], "approved", "{unlisted}");
    assert_eq!(
        read(&bytes, &fixture.request("dual")).as_ref(),
        Some(&unlisted)
    );
    let both = format!(
        "{}{}",
        fixture.signer_lines(),
        second_signature::signer_line(OWNER, root, "second")
    );
    fs::write(fixture.signers(), both).expect("signers");
    let dual = assert_agreed(&fixture.request("dual"), "approved", None);
    let grading = &dual["signature"]["grading"];
    assert_eq!(grading["second_signature"], "verified", "{dual}");
    assert_eq!(grading["signatures"].as_array().map(Vec::len), Some(2));

    verifier_marker::strict_kind_policy(&fixture.signers(), "change_approval");
    assert_agreed(&fixture.request("plain"), "below_policy", None);
}

#[test]
#[trace("FR-106-AC-6", "FR-106-AC-8")]
fn the_reader_takes_a_gitsign_result_as_the_writer_prints_it() {
    let fixture = Fixture::new();
    let programs = fixture.root().join("programs");
    fs::create_dir(&programs).expect("programs");
    let gitsign = programs.join("gitsign");
    fs::write(&gitsign, "#!/bin/sh\nexit 0\n").expect("stand-in");
    fs::set_permissions(&gitsign, fs::Permissions::from_mode(0o755)).expect("mode");
    let path = format!(
        "{}:{}",
        programs.display(),
        std::env::var("PATH").expect("PATH")
    );
    let payload = second_signature::payload(
        &fixture.repository(),
        "gitsign",
        "HEAD",
        &message(Some("reviewed"), DIGEST),
    );
    fixture.write_object(
        "gitsign",
        &format!("{payload}-----BEGIN SIGNED MESSAGE-----\nAAAA\n-----END SIGNED MESSAGE-----\n"),
    );
    let mut request = fixture.request("gitsign");
    request["gitsign"] = json!({
        "certificate_identity": IDENTITY,
        "certificate_oidc_issuer": ISSUER,
    });
    request["identity_registry"] = json!("main:trust/registry.json");
    let approved = assert_agreed(&request, "approved", Some(Path::new(&path)));
    assert_eq!(approved["signature_kind"], "gitsign");
    assert_eq!(approved["approver"], OWNER);

    // Without a registry nobody is named; a changed requested identity is not
    // the one the registry names.
    let mut unnamed = request.clone();
    unnamed["gitsign"]["certificate_identity"] = json!("somebody@example.test");
    assert_agreed(&unnamed, "untrusted_signer", Some(Path::new(&path)));
    let mut without_trust = request;
    without_trust["gitsign"] = Value::Null;
    without_trust["identity_registry"] = Value::Null;
    assert_agreed(&without_trust, "unverifiable", Some(Path::new(&path)));
}

/// Every JSON pointer of `value` that names an object member.
fn members(value: &Value, at: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (name, value) in object {
                let at = format!("{at}/{name}");
                found.push(at.clone());
                members(value, &at, found);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                members(item, &format!("{at}/{index}"), found);
            }
        }
        _ => {}
    }
}

/// The decision rests on every member FR-106 names: the result without one of
/// them, or a result with a member the reader does not know, is refused.
#[test]
#[trace("FR-106-AC-8")]
fn an_approved_result_without_one_of_its_members_is_refused() {
    let fixture = Fixture::new();
    fixture.tag("approved", "owner", &message(Some("reviewed"), DIGEST));
    let request = fixture.request("approved");
    let result = assert_agreed(&request, "approved", None);
    let mut found = Vec::new();
    members(&result, "", &mut found);
    let mut optional = BTreeSet::new();
    for member in &found {
        let (parent, name) = member.rsplit_once('/').expect("a member has a parent");
        let mut without = result.clone();
        let parent = if parent.is_empty() {
            &mut without
        } else {
            without.pointer_mut(parent).expect("parent")
        };
        parent.as_object_mut().expect("object").remove(name);
        if read(without.to_string().as_bytes(), &request).is_some() {
            optional.insert(member.as_str());
        }
    }
    // What FR-106 does not require of an approved result: observations beside
    // the decision, which the writer itself omits when it has none.
    let expected: BTreeSet<&str> = [
        "/gesture",
        "/gesture/declared",
        "/signature/gesture",
        "/signature/gesture/evidenced",
        "/signature/grading/signatures/0/evidenced_gesture",
        "/trust/git_version",
    ]
    .into();
    assert_eq!(optional, expected);
    for parent in ["", "/signature", "/trust", "/binding", "/signature/signer"] {
        let mut extended = result.clone();
        extended
            .pointer_mut(parent)
            .and_then(Value::as_object_mut)
            .expect("object")
            .insert("unknown_member".to_owned(), json!(true));
        assert!(
            read(extended.to_string().as_bytes(), &request).is_none(),
            "{parent}"
        );
    }
}

/// A retained result of another release names that release, and the reader takes
/// only the release it is built with (FR-106, `docs/production-controls.md`).
#[test]
#[trace("FR-106-AC-8")]
fn a_result_of_another_release_is_refused() {
    let fixture = Fixture::new();
    fixture.tag("approved", "owner", &message(Some("reviewed"), DIGEST));
    let request = fixture.request("approved");
    let current = assert_agreed(&request, "approved", None);
    for pointers in [
        &["/ea_version"][..],
        &["/trust/ea_version"],
        &["/ea_version", "/trust/ea_version"],
    ] {
        let mut older = current.clone();
        for pointer in pointers {
            *older.pointer_mut(pointer).expect("version") = json!("0.19.0");
        }
        assert!(read(older.to_string().as_bytes(), &request).is_none());
    }
}
