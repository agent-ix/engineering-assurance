// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `approval-tag` (FR-042) on real repositories. SSH
//! tags are signed with fictional ed25519 keys generated inside each test and
//! verified by `approval-verify`. gitsign tags are signed by a stand-in signing
//! program that emits a CMS-shaped block and verified with the FR-040 stand-in
//! `gitsign`; the identities are fictional.

#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use ix_trace_rs::trace;
use nix::unistd::{getpgrp, tcgetpgrp};
use serde_json::{Value, json};

#[path = "support/openssh89.rs"]
mod openssh89;
#[path = "support/script.rs"]
mod script;
#[path = "support/second_signature.rs"]
mod second;

const RECORD_ID: &str = "change-record-17";
const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const TAG_PROTOCOL: &str = "engineering-assurance.approval-tag-request/v1";
const TAG_RESULT: &str = "engineering-assurance.approval-tag-result/v1";
const VERIFY_PROTOCOL: &str = "engineering-assurance.approval-verify-request/v1";
const ALICE: &str = "alice@example.test";
const BOB: &str = "bob@example.test";
const IDENTITY: &str = "carol@example.test";
const ISSUER: &str = "https://issuer.example.test";
const PRINCIPAL: &str = "Carol Example";
const REGISTRY: &str = "HEAD:identity-registry.json";

/// Verifies as the FR-040 stand-in does: exits 0 unless `exit_exact_exact` says
/// otherwise.
const GITSIGN: &str = "#!/bin/sh\nexit 0\n";

/// A stand-in signing program for `gpg.x509.program`: records its arguments,
/// exits 1 when a `fail` file sits beside it, and otherwise reports a created
/// signature on the status descriptor and prints a CMS-shaped block. Git accepts
/// a signature only when `SIG_CREATED` follows an earlier status line, as it does
/// from gpg, so the stand-in states the key it considered first; without that
/// line git accepted the signature only when its read of the status pipe
/// happened to split the output, which made the tests fail under load. The
/// signer runs with a `PATH` holding only the fixture's `bin`, so it drains its
/// input with shell builtins: with no `cat` to run, it exited without reading,
/// and git failed with a broken pipe whenever it wrote the message after that.
const SIGNER: &str = r#"#!/bin/sh
d=${0%/*}
echo "$@" > "$d/sign_args"
while read -r line || [ -n "$line" ]; do :; done
if [ -e "$d/fail" ]; then exit 1; fi
echo "[GNUPG:] KEY_CONSIDERED AAAA 0" >&2
echo "[GNUPG:] SIG_CREATED D 1 8 00 1700000000 00 AAAA" >&2
printf -- '-----BEGIN SIGNED MESSAGE-----\nAAAA\n-----END SIGNED MESSAGE-----\n'
"#;

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn repo(&self) -> PathBuf {
        self.root().join("repo")
    }

    fn bin(&self) -> PathBuf {
        self.root().join("bin")
    }

    fn global(&self) -> PathBuf {
        self.root().join("gitconfig")
    }

    fn record(&self) -> PathBuf {
        self.root().join("records").join(RECORD_ID).join("1.json")
    }

    fn public(&self, key: &str) -> PathBuf {
        self.root().join(format!("{key}.pub"))
    }

    /// Writes the caller's global git configuration: an identity and `body`.
    fn config(&self, body: &str) {
        fs::write(
            self.global(),
            format!("[user]\n\tname = t\n\temail = t@example.test\n{body}"),
        )
        .expect("global config");
    }

    fn ssh_config(&self, key: &str) {
        self.config(&format!(
            "[gpg]\n\tformat = ssh\n[user]\n\tsigningkey = {}\n",
            self.public(key).display()
        ));
    }

    fn x509_config(&self) {
        self.config(&format!(
            "[gpg]\n\tformat = x509\n[gpg \"x509\"]\n\tprogram = {}\n",
            self.bin().join("sign-standin").display()
        ));
    }

    fn executable(&self, name: &str, body: &str) {
        let path = self.bin().join(name);
        fs::write(&path, body).expect("executable");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    }
}

/// A schema 2 change-assurance record as the store holds it: no digest member.
fn record_body() -> Value {
    json!({
        "schema_version": 2,
        "record_type": "change_assurance",
        "record_id": RECORD_ID,
        "revision": 1,
        "subject": {"repository": "example", "base_revision": "main"},
        "review_workflow": {
            "run_id": "run-1",
            "decision_event_kind": "change_assurance.review_decided",
            "signed_approval": {"required": false},
        },
    })
}

fn which(program: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
        .expect("program on PATH")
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
    String::from_utf8(output.stdout).expect("utf-8")
}

fn git(repo: &Path, arguments: &[&str]) -> String {
    let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.test"];
    all.extend_from_slice(arguments);
    run_program("git", repo, &all)
}

/// A repository with one commit and a bare remote, keys `a` (alice), `b` (bob),
/// a record file, an allowed-signers file mapping both keys, and a `bin`
/// directory with `git`, `ssh-keygen`, the stand-in `gitsign` and the stand-in
/// signing program. The global configuration starts empty of signing settings.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let fixture = Fixture { dir };
    let root = fixture.root();
    for key in ["a", "b"] {
        let path = root.join(key);
        run_program(
            "ssh-keygen",
            root,
            &[
                "-q",
                "-t",
                "ed25519",
                "-N",
                "",
                "-C",
                key,
                "-f",
                path.to_str().expect("utf-8"),
            ],
        );
    }
    let public = |key: &str| fs::read_to_string(root.join(format!("{key}.pub"))).expect("key");
    fs::write(
        root.join("allowed_signers"),
        format!("{ALICE} {}{BOB} {}", public("a"), public("b")),
    )
    .expect("allowed signers");
    fs::create_dir(fixture.bin()).expect("bin");
    fixture.executable(
        "git",
        &format!("#!/bin/sh\nexec {} \"$@\"\n", which("git").display()),
    );
    fixture.executable(
        "ssh-keygen",
        &format!("#!/bin/sh\nexec {} \"$@\"\n", which("ssh-keygen").display()),
    );
    fixture.executable("gitsign", GITSIGN);
    fixture.executable("sign-standin", SIGNER);
    fs::create_dir_all(fixture.record().parent().expect("parent")).expect("records");
    fs::write(fixture.record(), record_body().to_string()).expect("record");
    let remote = root.join("remote.git");
    fs::create_dir(&remote).expect("remote dir");
    git(&remote, &["init", "-q", "--bare"]);
    let repo = fixture.repo();
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().expect("utf-8")],
    );
    fixture.config("");
    fixture
}

fn tag_request(fixture: &Fixture, tag: &str, meaning: &str) -> Value {
    json!({
        "protocol": TAG_PROTOCOL,
        "repository": fixture.repo().display().to_string(),
        "tag": tag,
        "record": fixture.record().display().to_string(),
        "record_id": RECORD_ID,
        "record_digest": DIGEST,
        "meaning": meaning,
    })
}

/// Runs `subcommand` with the caller's environment: `path` as `PATH`, a home
/// directory, and the fixture's global git configuration.
fn run(fixture: &Fixture, subcommand: &str, body: &[u8], path: &Path) -> Output {
    run_with_environment(fixture, subcommand, body, path, None, None)
}

fn run_with_environment(
    fixture: &Fixture,
    subcommand: &str,
    body: &[u8],
    path: &Path,
    committer_date: Option<&str>,
    timezone: Option<&str>,
) -> Output {
    let path = timezone.map_or_else(
        || path.to_path_buf(),
        |_| openssh89::with_system_path(path).into(),
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command
        .args([subcommand, "--request", "-"])
        .current_dir(fixture.repo())
        .env_clear()
        .env("PATH", path)
        .env("HOME", fixture.root())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", fixture.global())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(committer_date) = committer_date {
        command.env("GIT_COMMITTER_DATE", committer_date);
    }
    if let Some(timezone) = timezone {
        command.env("TZ", timezone);
    }
    let mut child = command.spawn().expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body)
        .expect("request");
    child.wait_with_output().expect("output")
}

fn create(fixture: &Fixture, request: &Value) -> Output {
    run(
        fixture,
        "approval-tag",
        request.to_string().as_bytes(),
        &fixture.bin(),
    )
}

/// A created tag: exit 0 and one `created` result line.
fn created(fixture: &Fixture, request: &Value) -> Value {
    let output = create(fixture, request);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(value["protocol"], TAG_RESULT);
    assert_eq!(value["status"], "created");
    value
}

/// A refusal: exit 2, the machine error with `code`, a message, and no tag.
fn refused(fixture: &Fixture, request: &Value, code: &str) -> (Value, String) {
    let output = create(fixture, request);
    assert_eq!(output.status.code(), Some(2), "{code}: {output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["protocol"], "engineering-assurance.error/v1");
    assert_eq!(error["capability"], "approval-tag");
    assert_eq!(error["code"], code, "{error}");
    let message = String::from_utf8(output.stderr).expect("utf-8");
    assert_ne!(message, "");
    assert_eq!(tags(fixture), "", "a refusal must not write a tag");
    (error, message)
}

fn tags(fixture: &Fixture) -> String {
    git(&fixture.repo(), &["tag", "-l"])
}

fn verify_request(fixture: &Fixture, tag: &str, gitsign: bool) -> Value {
    let mut value = json!({
        "protocol": VERIFY_PROTOCOL,
        "repository": fixture.repo().display().to_string(),
        "tag": tag,
        "record_id": RECORD_ID,
        "record_digest": DIGEST,
        "allowed_signers": fixture.root().join("allowed_signers").display().to_string(),
    });
    if gitsign {
        value["gitsign"] = json!({
            "certificate_identity": IDENTITY,
            "certificate_oidc_issuer": ISSUER,
        });
        value["identity_registry"] = json!(REGISTRY);
    }
    value
}

/// The `approval-verify` result for `tag`.
fn verified(fixture: &Fixture, tag: &str, gitsign: bool) -> Value {
    let request = verify_request(fixture, tag, gitsign);
    let output = run(
        fixture,
        "approval-verify",
        request.to_string().as_bytes(),
        &fixture.bin(),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("json line")
}

fn created_at(fixture: &Fixture, request: &Value, committer_date: &str) -> Value {
    let output = run_with_environment(
        fixture,
        "approval-tag",
        request.to_string().as_bytes(),
        &fixture.bin(),
        Some(committer_date),
        Some("America/Los_Angeles"),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("json line")
}

fn verified_at(fixture: &Fixture, tag: &str, gitsign: bool, timezone: &str) -> Value {
    let output = run_with_environment(
        fixture,
        "approval-verify",
        verify_request(fixture, tag, gitsign).to_string().as_bytes(),
        &fixture.bin(),
        None,
        Some(timezone),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("json line")
}

#[test]
#[trace("FR-042-AC-1", "FR-042-AC-3")]
fn tc_341_an_ssh_signed_tag_is_approved_by_approval_verify() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let result = created_at(
        &fixture,
        &tag_request(&fixture, "approve-17", "reviewed for release"),
        "@1738553660 +0000",
    );
    assert_eq!(result["tag"], "approve-17");
    assert_eq!(result["record_id"], RECORD_ID);
    assert_eq!(result["record_digest"], DIGEST);
    assert_eq!(result["meaning"], "reviewed for release");
    let head = git(&fixture.repo(), &["rev-parse", "HEAD"]);
    assert_eq!(result["target"], head.trim());
    let object = git(&fixture.repo(), &["rev-parse", "refs/tags/approve-17"]);
    assert_eq!(result["tag_object"], object.trim());
    assert_eq!(
        git(&fixture.repo(), &["cat-file", "-t", object.trim()]),
        "tag\n"
    );

    openssh89::install(&fixture.bin());
    let approved = verified_at(&fixture, "approve-17", false, "America/Los_Angeles");
    let ssh_calls = fs::read_to_string(fixture.root().join("openssh89-calls.log"))
        .unwrap_or_else(|_| "no ssh-keygen call log".to_owned());
    assert_eq!(approved["status"], "approved", "{approved}\n{ssh_calls}");
    assert_eq!(approved["approver"], ALICE);
    assert_eq!(approved["meaning"], json!(["reviewed for release"]));
    assert_eq!(approved["signature_kind"], "ssh");
    openssh89::assert_timed_principal_lookup(fixture.root(), "20250203033420");

    let message = git(&fixture.repo(), &["cat-file", "tag", object.trim()]);
    let body = message.split_once("\n\n").expect("headers then message").1;
    let body = body
        .split("-----BEGIN SSH SIGNATURE-----")
        .next()
        .expect("message");
    assert_eq!(
        body,
        format!(
            "Approve change-assurance record {RECORD_ID}\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {DIGEST}\nSigned-off-meaning: reviewed for release\n"
        )
    );
}

#[test]
#[trace("FR-042-AC-2")]
fn tc_342_a_gitsign_style_tag_is_approved_with_the_stand_in_gitsign() {
    let fixture = fixture();
    fixture.x509_config();
    // The registry that names the approver is committed in the repository.
    let registry = json!({
        "protocol": "engineering-assurance.gitsign-identity-registry/v1",
        "entries": [{
            "certificate_identity": IDENTITY,
            "certificate_oidc_issuer": ISSUER,
            "principal": PRINCIPAL,
        }],
    });
    fs::write(
        fixture.repo().join("identity-registry.json"),
        registry.to_string(),
    )
    .expect("registry");
    git(&fixture.repo(), &["add", "identity-registry.json"]);
    git(
        &fixture.repo(),
        &["commit", "-q", "-m", "identity registry"],
    );
    created(&fixture, &tag_request(&fixture, "approve-17", "reviewed"));
    let arguments = fs::read_to_string(fixture.bin().join("sign_args")).expect("signer ran");
    assert!(arguments.contains("-bsau"), "{arguments}");
    let approved = verified(&fixture, "approve-17", true);
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(approved["signature_kind"], "gitsign");
    assert_eq!(approved["approver"], PRINCIPAL);
    assert_eq!(approved["meaning"], json!(["reviewed"]));
}

#[test]
#[trace("FR-042-AC-4")]
fn tc_343_the_meaning_must_be_given_and_is_never_defaulted() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let long = "m".repeat(257);
    for meaning in [
        "",
        " ",
        " reviewed",
        "reviewed ",
        "re\nviewed",
        "re\u{7}viewed",
        &long,
    ] {
        refused(
            &fixture,
            &tag_request(&fixture, "approve-17", meaning),
            "approval_tag_request_invalid",
        );
    }
    let mut missing = tag_request(&fixture, "approve-17", "x");
    missing.as_object_mut().expect("object").remove("meaning");
    refused(&fixture, &missing, "approval_tag_request_invalid");

    created(&fixture, &tag_request(&fixture, "approve-17", "reviewed"));
    let approved = verified(&fixture, "approve-17", false);
    assert_eq!(approved["meaning"], json!(["reviewed"]));
}

fn snapshot(fixture: &Fixture) -> (String, Vec<u8>, Vec<u8>, String) {
    let repo = fixture.repo();
    (
        git(&repo, &["for-each-ref"]),
        fs::read(fixture.global()).expect("global config"),
        fs::read(repo.join(".git").join("config")).expect("repository config"),
        git(&repo, &["rev-parse", "HEAD"]),
    )
}

#[test]
#[trace("FR-042-AC-5", "FR-042-CON-1")]
fn tc_344_the_configured_key_signs_and_nothing_else_changes() {
    let fixture = fixture();
    let before = snapshot(&fixture);
    fixture.ssh_config("a");
    let global_a = fs::read(fixture.global()).expect("global config");
    created(&fixture, &tag_request(&fixture, "by-alice", "reviewed"));
    assert_eq!(fs::read(fixture.global()).expect("global"), global_a);
    fixture.ssh_config("b");
    let global_b = fs::read(fixture.global()).expect("global config");
    created(&fixture, &tag_request(&fixture, "by-bob", "reviewed"));
    assert_eq!(fs::read(fixture.global()).expect("global"), global_b);
    assert_eq!(verified(&fixture, "by-alice", false)["approver"], ALICE);
    assert_eq!(verified(&fixture, "by-bob", false)["approver"], BOB);

    let after = snapshot(&fixture);
    assert_eq!(after.2, before.2, "repository configuration is unchanged");
    assert_eq!(after.3, before.3, "no commit is made");
    // Every earlier ref is unchanged; exactly the two new tag refs are added.
    for old in before.0.lines() {
        assert!(
            after.0.lines().any(|line| line == old),
            "ref changed: {old}"
        );
    }
    let new_refs: Vec<&str> = after
        .0
        .lines()
        .filter(|line| !before.0.lines().any(|old| old == *line))
        .collect();
    assert_eq!(new_refs.len(), 2, "{new_refs:?}");
    assert!(
        new_refs
            .iter()
            .all(|line| line.contains(" tag\trefs/tags/by-"))
    );
    let remote = fixture.root().join("remote.git");
    assert_eq!(git(&remote, &["for-each-ref"]), "", "nothing is pushed");
}

#[test]
#[trace("FR-042-AC-6")]
fn tc_345_missing_signing_configuration_is_refused_naming_the_setting() {
    let fixture = fixture();
    let request = tag_request(&fixture, "approve-17", "reviewed");
    let cases = [
        ("", "gpg.format"),
        ("[gpg]\n\tformat = openpgp\n", "gpg.format"),
        ("[gpg]\n\tformat = \n", "gpg.format"),
        ("[gpg]\n\tformat = ssh\n", "user.signingkey"),
        (
            "[gpg]\n\tformat = ssh\n[user]\n\tsigningkey = \n",
            "user.signingkey",
        ),
        ("[gpg]\n\tformat = x509\n", "gpg.x509.program"),
    ];
    for (body, setting) in cases {
        fixture.config(body);
        let (error, message) = refused(&fixture, &request, "approval_tag_signing_unconfigured");
        assert!(message.contains(setting), "{body:?}: {message}");
        assert!(
            error["message"]
                .as_str()
                .expect("message")
                .contains(setting)
        );
    }
    // A repository-local setting counts, as it does for `git tag -s`.
    fixture.config("");
    git(&fixture.repo(), &["config", "--local", "gpg.format", "ssh"]);
    refused(&fixture, &request, "approval_tag_signing_unconfigured");
    git(
        &fixture.repo(),
        &[
            "config",
            "--local",
            "user.signingkey",
            fixture.public("a").to_str().expect("utf-8"),
        ],
    );
    created(&fixture, &request);
}

#[test]
#[trace("FR-042-AC-7")]
fn tc_346_a_record_that_does_not_resolve_is_refused() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let write = |body: &str| fs::write(fixture.record(), body).expect("record");
    let valid = |edit: &dyn Fn(&mut Value)| {
        let mut value = record_body();
        edit(&mut value);
        value.to_string()
    };
    let mut other_id = tag_request(&fixture, "approve-17", "reviewed");
    other_id["record_id"] = json!("another-record");
    refused(&fixture, &other_id, "approval_tag_record_unresolved");

    let bodies = [
        "{not json".to_owned(),
        "[]".to_owned(),
        "\"change_assurance\"".to_owned(),
        valid(&|v| v["schema_version"] = json!(1)),
        valid(&|v| v["schema_version"] = json!("2")),
        valid(&|v| {
            v.as_object_mut().expect("object").remove("schema_version");
        }),
        valid(&|v| v["record_type"] = json!("other")),
        valid(&|v| {
            v.as_object_mut().expect("object").remove("record_type");
        }),
        valid(&|v| v["record_id"] = json!("another-record")),
        valid(&|v| {
            v["review_workflow"]
                .as_object_mut()
                .expect("object")
                .remove("signed_approval");
        }),
        valid(&|v| {
            v.as_object_mut().expect("object").remove("review_workflow");
        }),
        format!("\u{feff}{}", valid(&|_| {})),
    ];
    for body in bodies {
        write(&body);
        refused(
            &fixture,
            &tag_request(&fixture, "approve-17", "reviewed"),
            "approval_tag_record_unresolved",
        );
    }
    write(&" ".repeat(9 * 1024 * 1024));
    refused(
        &fixture,
        &tag_request(&fixture, "approve-17", "reviewed"),
        "approval_tag_record_unresolved",
    );
    fs::remove_file(fixture.record()).expect("remove");
    refused(
        &fixture,
        &tag_request(&fixture, "approve-17", "reviewed"),
        "approval_tag_record_unresolved",
    );
    run_program(
        "mkfifo",
        fixture.root(),
        &[fixture.record().to_str().expect("utf-8")],
    );
    refused(
        &fixture,
        &tag_request(&fixture, "approve-17", "reviewed"),
        "approval_tag_record_unresolved",
    );
    fs::remove_file(fixture.record()).expect("remove fifo");
    fs::create_dir(fixture.record()).expect("directory");
    refused(
        &fixture,
        &tag_request(&fixture, "approve-17", "reviewed"),
        "approval_tag_record_unresolved",
    );
    fs::remove_dir(fixture.record()).expect("remove");
    write(&valid(&|_| {}));
    created(&fixture, &tag_request(&fixture, "approve-17", "reviewed"));
}

#[test]
#[trace("FR-042-AC-8")]
fn tc_347_bad_and_existing_tag_names_and_bad_revisions_are_refused() {
    let fixture = fixture();
    fixture.ssh_config("a");
    for name in [
        "a..b",
        "HEAD",
        "@",
        "heads/main",
        "main",
        "a~b",
        "a^b",
        "a:b",
        "a?b",
        "a*b",
        "a[b",
        "a.lock",
        "a@{b",
        "/a",
        "a/",
        "refs/tags/x",
        "refs/x",
    ] {
        refused(
            &fixture,
            &tag_request(&fixture, name, "reviewed"),
            "approval_tag_tag_invalid",
        );
    }
    let mut bad_revision = tag_request(&fixture, "approve-17", "reviewed");
    bad_revision["revision"] = json!("no-such-branch");
    refused(&fixture, &bad_revision, "approval_tag_revision_unresolved");

    git(&fixture.repo(), &["tag", "-a", "-m", "taken", "approve-17"]);
    let taken = git(&fixture.repo(), &["rev-parse", "refs/tags/approve-17"]);
    let output = create(&fixture, &tag_request(&fixture, "approve-17", "reviewed"));
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "approval_tag_tag_exists");
    assert_eq!(
        git(&fixture.repo(), &["rev-parse", "refs/tags/approve-17"]),
        taken
    );
    assert_eq!(tags(&fixture), "approve-17\n");

    let mut named = tag_request(&fixture, "approve-18", "reviewed");
    named["revision"] = json!("main");
    let result = created(&fixture, &named);
    assert_eq!(
        result["target"],
        git(&fixture.repo(), &["rev-parse", "main"]).trim()
    );
}

#[test]
#[trace("FR-042-AC-9")]
fn tc_348_invalid_requests_are_machine_errors_and_never_start_git() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let marker = fixture.root().join("git-was-started");
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    fs::write(
        shim.join("git"),
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("shim");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    let long = "a".repeat(257);
    let mutations: Vec<(&str, Value)> = vec![
        ("unknown", json!({"extra": 1})),
        ("protocol", json!({"protocol": "wrong"})),
        ("relative repo", json!({"repository": "repo"})),
        ("relative record", json!({"record": "record.json"})),
        ("empty id", json!({"record_id": ""})),
        ("long id", json!({"record_id": long})),
        ("dash id", json!({"record_id": "-id"})),
        ("control id", json!({"record_id": "a\nb"})),
        ("padded id", json!({"record_id": " id"})),
        (
            "missing prefix",
            json!({"record_digest": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}),
        ),
        ("short digest", json!({"record_digest": "sha256:0123"})),
        (
            "upper digest",
            json!({"record_digest": format!("sha256:{}", "A".repeat(64))}),
        ),
        ("empty tag", json!({"tag": ""})),
        ("dash tag", json!({"tag": "--force"})),
        ("tag space", json!({"tag": "v 1"})),
        ("dash revision", json!({"revision": "--all"})),
        ("revision space", json!({"revision": "a b"})),
        ("number meaning", json!({"meaning": 1})),
    ];
    for (label, mutation) in mutations {
        let mut body = tag_request(&fixture, "approve-17", "reviewed");
        for (key, value) in mutation.as_object().expect("object") {
            body[key] = value.clone();
        }
        let output = run(&fixture, "approval-tag", body.to_string().as_bytes(), &shim);
        assert_eq!(output.status.code(), Some(2), "{label}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["capability"], "approval-tag");
        assert_eq!(error["code"], "approval_tag_request_invalid", "{label}");
        assert_ne!(output.stderr, [] as [u8; 0]);
    }
    let output = run(&fixture, "approval-tag", b"{not json", &shim);
    assert_eq!(output.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "approval_tag_request_unreadable");
    assert!(!marker.exists(), "a refused request must not start git");
    let valid = tag_request(&fixture, "approve-17", "reviewed").to_string();
    run(&fixture, "approval-tag", valid.as_bytes(), &shim);
    assert!(marker.exists(), "a valid request must start git");
}

#[test]
#[trace("FR-042-AC-10")]
fn tc_349_a_relative_path_entry_in_the_repository_is_never_run() {
    let fixture = fixture();
    fixture.config("[gpg]\n\tformat = x509\n[gpg \"x509\"]\n\tprogram = sign-standin\n");
    let marker = fixture.root().join("shim-was-run");
    let relative = fixture.repo().join("relbin");
    fs::create_dir(&relative).expect("relbin");
    for name in ["git", "sign-standin"] {
        fs::write(
            relative.join(name),
            format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
        )
        .expect("shim");
        fs::set_permissions(relative.join(name), fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let body = tag_request(&fixture, "approve-17", "reviewed").to_string();

    let only_relative = run(
        &fixture,
        "approval-tag",
        body.as_bytes(),
        Path::new("relbin"),
    );
    assert_eq!(only_relative.status.code(), Some(2), "{only_relative:?}");
    let error: Value = serde_json::from_slice(&only_relative.stdout).expect("error json");
    assert_eq!(error["code"], "approval_tag_git_unavailable");
    assert_eq!(tags(&fixture), "");

    let mixed = std::env::join_paths([Path::new("relbin"), fixture.bin().as_path()]).expect("path");
    let output = run(&fixture, "approval-tag", body.as_bytes(), Path::new(&mixed));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        fixture.bin().join("sign_args").exists(),
        "the absolute signer ran"
    );
    assert!(!marker.exists(), "nothing in the repository may run");
}

#[test]
#[trace("FR-042-AC-11")]
fn tc_350_a_failing_signer_leaves_no_tag_for_x509_and_for_ssh() {
    let fixture = fixture();
    fixture.x509_config();
    fs::write(fixture.bin().join("fail"), "").expect("fail flag");
    refused(
        &fixture,
        &tag_request(&fixture, "approve-17", "reviewed"),
        "approval_tag_create_failed",
    );
    fs::remove_file(fixture.bin().join("fail")).expect("remove flag");
    created(&fixture, &tag_request(&fixture, "approve-17", "reviewed"));

    // Git 2.34 exits 0 and writes an unsigned tag when an SSH signature fails:
    // a missing key file, and a passphrase-protected key with no agent.
    let fixture = self::fixture();
    let locked = fixture.root().join("locked");
    run_program(
        "ssh-keygen",
        fixture.root(),
        &[
            "-q",
            "-t",
            "ed25519",
            "-N",
            "secret",
            "-f",
            locked.to_str().expect("utf-8"),
        ],
    );
    for key in [
        fixture.root().join("missing.pub"),
        fixture.root().join("locked.pub"),
    ] {
        fixture.config(&format!(
            "[gpg]\n\tformat = ssh\n[user]\n\tsigningkey = {}\n",
            key.display()
        ));
        refused(
            &fixture,
            &tag_request(&fixture, "approve-17", "reviewed"),
            "approval_tag_create_failed",
        );
    }
    fixture.ssh_config("a");
    created(&fixture, &tag_request(&fixture, "approve-17", "reviewed"));
}

// ---------------------------------------------------------------------------
// FR-085, FR-086: the declared gesture and the interactive signing run.
// ---------------------------------------------------------------------------

/// As [`run`], with extra environment variables for the CLI.
fn run_env(
    fixture: &Fixture,
    subcommand: &str,
    body: &[u8],
    path: &Path,
    extra: &[(&str, &Path)],
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command
        .args([subcommand, "--request", "-"])
        .current_dir(fixture.repo())
        .env_clear()
        .env("PATH", path)
        .env("HOME", fixture.root())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", fixture.global())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in extra {
        command.env(name, value);
    }
    let mut child = command.spawn().expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body)
        .expect("request");
    child.wait_with_output().expect("output")
}

fn gesture_request(fixture: &Fixture, tag: &str, gesture: &str) -> Value {
    let mut request = tag_request(fixture, tag, "reviewed");
    request["gesture"] = json!(gesture);
    request
}

fn tag_message(fixture: &Fixture, tag: &str) -> String {
    let object = git(&fixture.repo(), &["cat-file", "tag", tag]);
    let body = object.split_once("\n\n").expect("headers then message").1;
    body.split("-----BEGIN SSH SIGNATURE-----")
        .next()
        .expect("message")
        .to_owned()
}

#[test]
#[trace("FR-085-AC-1", "FR-086-AC-1")]
fn a_request_without_gesture_keeps_three_trailers_and_declares_none() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let result = created(&fixture, &tag_request(&fixture, "approve-17", "reviewed"));
    assert!(result.get("gesture").is_none(), "{result}");
    assert_eq!(
        tag_message(&fixture, "approve-17"),
        format!(
            "Approve change-assurance record {RECORD_ID}\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {DIGEST}\nSigned-off-meaning: reviewed\n"
        )
    );
    let approved = verified(&fixture, "approve-17", false);
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(approved["gesture"], json!({"declared": "none"}));
    assert_eq!(
        approved["signature"]["gesture"],
        json!({"evidenced": "none"})
    );
}

#[test]
#[trace("FR-085-AC-3", "FR-085-AC-8", "FR-086-AC-3", "FR-086-AC-8")]
fn a_declared_gesture_is_copied_verbatim_and_never_changes_the_status() {
    let fixture = fixture();
    fixture.ssh_config("a");
    created(&fixture, &tag_request(&fixture, "plain-17", "reviewed"));
    let plain = verified(&fixture, "plain-17", false);
    let run = approval_tag_under_pty(
        &fixture,
        &gesture_request(&fixture, "touch-17", "device_touch"),
        "unused\n",
    );
    assert_eq!(run.code, 0, "{} / {}", run.stdout, run.stderr);
    let result: Value = serde_json::from_str(&run.stdout).expect("created json");
    assert_eq!(result["gesture"], "device_touch");
    assert_eq!(
        tag_message(&fixture, "touch-17"),
        format!(
            "Approve change-assurance record {RECORD_ID}\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {DIGEST}\nSigned-off-meaning: reviewed\nSigning-Gesture: device_touch\n"
        )
    );
    let touched = verified(&fixture, "touch-17", false);
    assert_eq!(touched["status"], "approved", "{touched}");
    assert_eq!(touched["gesture"], json!({"declared": "device_touch"}));
    assert_eq!(
        touched["signature"]["gesture"],
        json!({"evidenced": "none"})
    );
    for member in ["status", "approver", "meaning", "signature_kind"] {
        assert_eq!(touched[member], plain[member], "{member}");
    }
    // No member scores, classes or accepts a gesture.
    assert_eq!(touched["gesture"].as_object().expect("object").len(), 1);
    assert_eq!(
        touched["signature"]["gesture"]
            .as_object()
            .expect("object")
            .len(),
        1
    );
}

#[test]
#[trace("FR-085-AC-4")]
fn a_gesture_outside_the_three_values_is_refused_without_starting_git() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let marker = fixture.root().join("git-was-started");
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    fs::write(
        shim.join("git"),
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("shim");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    for bad in [
        json!("touch"),
        json!(""),
        json!("Device_Touch"),
        json!("DEVICE_TOUCH"),
        json!(5),
        json!(null),
        json!(["device_touch"]),
        json!(true),
    ] {
        let mut body = tag_request(&fixture, "approve-17", "reviewed");
        body["gesture"] = bad.clone();
        let output = run(&fixture, "approval-tag", body.to_string().as_bytes(), &shim);
        assert_eq!(output.status.code(), Some(2), "{bad}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["code"], "approval_tag_request_invalid", "{bad}");
    }
    assert!(!marker.exists(), "a refused request must not start git");
    let valid = tag_request(&fixture, "approve-17", "reviewed").to_string();
    run(&fixture, "approval-tag", valid.as_bytes(), &shim);
    assert!(marker.exists(), "a valid request must start git");
}

#[test]
#[trace("FR-085-AC-10")]
fn the_signing_run_keeps_its_environment_and_passes_stderr_through() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let record = fixture.root().join("git-run");
    fixture.executable(
        "git",
        &format!(
            "#!/bin/sh\ncase \"$*\" in *' tag -s '*|'tag -s '*)\n  {} >/dev/null\n  echo STDERR-REACHED-THE-CALLER >&2 ;;\nesac\nexec {} \"$@\"\n",
            pty_helper("probe"),
            which("git").display()
        ),
    );
    let askpass = fixture.root().join("askpass-program");
    let sock = fixture.root().join("agent-sock");
    let pty_extra = [
        ("SSH_ASKPASS", askpass.as_os_str()),
        ("SSH_ASKPASS_REQUIRE", OsStr::new("force")),
        ("DISPLAY", OsStr::new(":77")),
        ("SSH_AUTH_SOCK", sock.as_os_str()),
    ];
    let extra: [(&str, &Path); 4] = [
        ("SSH_ASKPASS", &askpass),
        ("SSH_ASKPASS_REQUIRE", Path::new("force")),
        ("DISPLAY", Path::new(":77")),
        ("SSH_AUTH_SOCK", &sock),
    ];
    let with = approval_tag_under_pty_with_env(
        &fixture,
        &gesture_request(&fixture, "approve-17", "device_touch"),
        "unused\n",
        &pty_extra,
    );
    assert_eq!(with.code, 0, "{} / {}", with.stdout, with.stderr);
    assert!(
        with.stderr.contains("STDERR-REACHED-THE-CALLER"),
        "{}",
        with.stderr
    );
    let seen = fs::read_to_string(&record).expect("git run record");
    assert_eq!(
        seen,
        format!(
            "stdin=/dev/null\naskpass={}\nrequire=force\ndisplay=:77\nsock={}\n",
            askpass.display(),
            sock.display()
        )
    );
    // Without a gesture the same variables reach git and its stderr stays captured.
    fs::remove_file(&record).expect("reset");
    let without = run_env(
        &fixture,
        "approval-tag",
        tag_request(&fixture, "approve-18", "reviewed")
            .to_string()
            .as_bytes(),
        &fixture.bin(),
        &extra,
    );
    assert_eq!(without.status.code(), Some(0), "{without:?}");
    assert!(
        !String::from_utf8_lossy(&without.stderr).contains("STDERR-REACHED-THE-CALLER"),
        "{without:?}"
    );
    assert_eq!(fs::read_to_string(&record).expect("record"), seen);
}

#[test]
#[trace("FR-086-AC-4", "FR-086-AC-5")]
fn an_unrecognized_or_repeated_declaration_is_unrecognized_and_other_statuses_have_none() {
    let fixture = fixture();
    fixture.ssh_config("a");
    let repo = fixture.repo();
    let public = fixture.public("a");
    let sign = |name: &str, message: &str| {
        git(
            &repo,
            &[
                "-c",
                "gpg.format=ssh",
                "-c",
                &format!("user.signingkey={}", public.display()),
                "tag",
                "-s",
                "--cleanup=verbatim",
                "-m",
                message,
                name,
            ],
        );
    };
    let base = format!(
        "Approve\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {DIGEST}\nSigned-off-meaning: reviewed\n"
    );
    sign("other", &format!("{base}Signing-Gesture: fingerprint\n"));
    sign(
        "repeated",
        &format!("{base}Signing-Gesture: device_touch\nSigning-Gesture: device_touch\n"),
    );
    sign("wrong-record", &base.replace(DIGEST, "sha256:ff"));
    for tag in ["other", "repeated"] {
        let result = verified(&fixture, tag, false);
        assert_eq!(result["status"], "approved", "{result}");
        assert_eq!(
            result["gesture"],
            json!({"declared": "unrecognized"}),
            "{tag}"
        );
    }
    let wrong = verified(&fixture, "wrong-record", false);
    assert_eq!(wrong["status"], "wrong_record", "{wrong}");
    assert!(wrong.get("gesture").is_none());
    git(&repo, &["tag", "-a", "-m", "plain", "unsigned"]);
    let unsigned = verified(&fixture, "unsigned", false);
    assert_eq!(unsigned["status"], "unsigned");
    assert!(unsigned.get("gesture").is_none());
    let missing = verified(&fixture, "no-such-tag", false);
    assert_eq!(missing["status"], "unverifiable");
    assert!(missing.get("gesture").is_none());
    // A key the trust input does not name: untrusted_signer carries none.
    fs::write(fixture.root().join("allowed_signers"), "").expect("empty trust");
    let untrusted = verified(&fixture, "other", false);
    assert_eq!(untrusted["status"], "untrusted_signer", "{untrusted}");
    assert!(untrusted.get("gesture").is_none());
}

#[test]
#[trace("FR-086-AC-2")]
fn an_oidc_interactive_declaration_through_the_gitsign_stand_in_is_declared_only() {
    let fixture = fixture();
    fixture.x509_config();
    let committed = git(&fixture.repo(), &["rev-parse", "HEAD"]);
    assert_ne!(committed, "");
    let registry = json!({
        "protocol": "engineering-assurance.gitsign-identity-registry/v1",
        "entries": [{
            "certificate_identity": IDENTITY,
            "certificate_oidc_issuer": ISSUER,
            "principal": PRINCIPAL,
        }],
    })
    .to_string();
    let repo = fixture.repo();
    fs::write(repo.join("identity-registry.json"), registry).expect("registry");
    git(&repo, &["add", "identity-registry.json"]);
    git(&repo, &["commit", "-q", "-m", "registry"]);
    let message = format!(
        "Approve change-assurance record {RECORD_ID}\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {DIGEST}\nSigned-off-meaning: reviewed\nSigning-Gesture: oidc_interactive\n"
    );
    let signer = format!(
        "gpg.x509.program={}",
        fixture.bin().join("sign-standin").display()
    );
    git(
        &repo,
        &[
            "-c",
            "gpg.format=x509",
            "-c",
            &signer,
            "tag",
            "-s",
            "-m",
            &message,
            "approve-17",
        ],
    );
    let approved = verified(&fixture, "approve-17", true);
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(approved["gesture"], json!({"declared": "oidc_interactive"}));
    assert_eq!(
        approved["signature"]["gesture"],
        json!({"evidenced": "none"})
    );
}

/// A real `ssh-agent` on a socket in the fixture, killed on drop.
struct Agent {
    child: std::process::Child,
    socket: PathBuf,
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts an `ssh-agent` whose confirmation program is `askpass`, and adds key
/// `a` of the fixture with `ssh-add -c`. The configured signing key is the
/// public key given literally, so git signs through the agent.
fn agent_with_confirmed_key(fixture: &Fixture, askpass: &Path) -> Agent {
    let socket = fixture.root().join("agent.sock");
    let child = Command::new("ssh-agent")
        .args(["-D", "-a"])
        .arg(&socket)
        .env("SSH_ASKPASS", askpass)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("DISPLAY", ":0")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("ssh-agent must start");
    let agent = Agent { child, socket };
    for _ in 0..200 {
        if agent.socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let added = Command::new("ssh-add")
        .arg("-c")
        .arg(fixture.root().join("a"))
        .env("SSH_AUTH_SOCK", &agent.socket)
        .env_remove("SSH_ASKPASS")
        .stdin(Stdio::null())
        .output()
        .expect("ssh-add must start");
    assert!(added.status.success(), "{added:?}");
    let public = fs::read_to_string(fixture.public("a")).expect("public key");
    let literal: Vec<&str> = public.split_whitespace().take(2).collect();
    fixture.config(&format!(
        "[gpg]\n\tformat = ssh\n[user]\n\tsigningkey = {}\n",
        literal.join(" ")
    ));
    agent
}

fn askpass_program(fixture: &Fixture) -> (PathBuf, PathBuf) {
    let log = fixture.root().join("askpass.log");
    let deny = fixture.root().join("askpass.deny");
    let path = fixture.root().join("askpass.sh");
    fs::write(
        &path,
        format!(
            "#!/bin/sh\necho call >> '{}'\n[ -e '{}' ] && exit 1\nexit 0\n",
            log.display(),
            deny.display()
        ),
    )
    .expect("askpass");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    (path, log)
}

fn refs(fixture: &Fixture) -> String {
    git(&fixture.repo(), &["for-each-ref"])
}

#[test]
#[trace("FR-085-AC-5", "FR-085-AC-6", "FR-086-AC-2")]
fn ssh_add_c_confirms_each_signature_and_a_denial_creates_no_tag() {
    let fixture = fixture();
    let (askpass, log) = askpass_program(&fixture);
    let agent = agent_with_confirmed_key(&fixture, &askpass);
    let socket = agent.socket.clone();
    let create_as = |tag: &str| {
        approval_tag_under_pty_with_env(
            &fixture,
            &gesture_request(&fixture, tag, "agent_confirm"),
            "unused\n",
            &[("SSH_AUTH_SOCK", socket.as_os_str())],
        )
    };
    for tag in ["approve-1", "approve-2"] {
        let output = create_as(tag);
        assert_eq!(output.code, 0, "{} / {}", output.stdout, output.stderr);
    }
    let calls = fs::read_to_string(&log).expect("askpass log");
    assert_eq!(
        calls.lines().count(),
        2,
        "one confirmation per signature: {calls:?}"
    );
    let approved = verified(&fixture, "approve-1", false);
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(approved["gesture"], json!({"declared": "agent_confirm"}));
    assert_eq!(
        approved["signature"]["gesture"],
        json!({"evidenced": "none"})
    );

    fs::write(fixture.root().join("askpass.deny"), "").expect("deny");
    let before = refs(&fixture);
    let denied = create_as("approve-3");
    assert_eq!(denied.code, 2, "{} / {}", denied.stdout, denied.stderr);
    let error: Value = serde_json::from_str(&denied.stdout).expect("error json");
    assert_eq!(error["code"], "approval_tag_create_failed", "{error}");
    assert_eq!(refs(&fixture), before, "no ref may change");
    assert_eq!(
        fs::read_to_string(&log)
            .expect("askpass log")
            .lines()
            .count(),
        3
    );
}

const PTY_ROLE: &str = "EA_APPROVAL_TAG_PTY_ROLE";
const PTY_ENTRY: &str = "a_signer_reads_the_terminal_in_the_foreground_and_the_group_is_restored";
const PTY_ARGUMENTS: [&str; 5] = [
    "--exact",
    PTY_ENTRY,
    "--quiet",
    "--nocapture",
    "--test-threads=1",
];

fn pty_helper(role: &str) -> String {
    let executable = std::env::current_exe().expect("test binary");
    format!(
        "{PTY_ROLE}={role} {} {}",
        script::quote(executable.to_str().expect("UTF-8 test binary")),
        PTY_ARGUMENTS.join(" "),
    )
}

fn pty_signer(role: &str) -> String {
    // Keep libtest's progress stream away from Git's signature and status pipes.
    format!(
        "#!/bin/sh\n{} 3>&1 4>&2 >/dev/null 2>&1\n",
        pty_helper(role)
    )
}

fn foreground_group() -> i32 {
    let tty = fs::File::open("/dev/tty").expect("controlling terminal");
    tcgetpgrp(tty).expect("foreground group").as_raw()
}

fn pty_fixture(role: &str) {
    let root = PathBuf::from(std::env::var_os("HOME").expect("isolated fixture home"));
    match role {
        "caller" => {
            let before = foreground_group();
            let status = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
                .args(["approval-tag", "--request", "-"])
                .env_remove(PTY_ROLE)
                .stdin(fs::File::open(root.join("pty-request.json")).expect("request"))
                .stdout(fs::File::create(root.join("pty-stdout")).expect("output"))
                .stderr(fs::File::create(root.join("pty-stderr")).expect("diagnostics"))
                .status()
                .expect("approval-tag");
            let after = foreground_group();
            let code = status.code().expect("CLI exit code");
            fs::write(
                root.join("pty-out"),
                format!("before={before}\nrc={code}\nafter={after}\n"),
            )
            .expect("caller record");
        }
        "probe" => {
            let input = rustix::fs::fstat(std::io::stdin()).expect("stdin");
            let null = rustix::fs::stat("/dev/null").expect("null device");
            assert_eq!((input.st_dev, input.st_ino), (null.st_dev, null.st_ino));
            let mut record = fs::File::create(root.join("git-run")).expect("git run record");
            writeln!(record, "stdin=/dev/null").expect("stdin record");
            for (label, name) in [
                ("askpass", "SSH_ASKPASS"),
                ("require", "SSH_ASKPASS_REQUIRE"),
                ("display", "DISPLAY"),
                ("sock", "SSH_AUTH_SOCK"),
            ] {
                writeln!(
                    record,
                    "{label}={}",
                    std::env::var(name).unwrap_or_default()
                )
                .expect("environment record");
            }
        }
        "foreground-signer" | "background-signer" => {
            let bin = root.join("bin");
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).expect("drain tag payload");
            let (group, foreground) = (getpgrp().as_raw(), foreground_group());
            fs::write(bin.join("groups"), format!("{group} {foreground}\n"))
                .expect("signer groups");
            if bin.join("fail").exists() {
                std::process::exit(1);
            }
            if role == "foreground-signer" {
                let mut terminal = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open("/dev/tty")
                    .expect("signer's terminal");
                write!(terminal, "enter the code: ").expect("prompt");
                let mut answer = String::new();
                BufReader::new(terminal)
                    .read_line(&mut answer)
                    .expect("read answer");
                fs::write(bin.join("answer"), answer).expect("answer record");
            }
            let open = |descriptor| {
                fs::OpenOptions::new()
                    .write(true)
                    .open(descriptor)
                    .expect("signer stream")
            };
            writeln!(
                open("/dev/fd/4"),
                "[GNUPG:] KEY_CONSIDERED AAAA 0\n[GNUPG:] SIG_CREATED D 1 8 00 1700000000 00 AAAA"
            )
            .expect("signing status");
            writeln!(
                open("/dev/fd/3"),
                "-----BEGIN SIGNED MESSAGE-----\nAAAA\n-----END SIGNED MESSAGE-----"
            )
            .expect("signature");
        }
        _ => panic!("unrecognized PTY fixture role: {role}"),
    }
}

/// What one `approval-tag` run under a pseudo-terminal left behind.
struct PtyRun {
    /// The terminal's foreground process group before and after the run.
    before: i32,
    after: i32,
    /// Exit status of the CLI.
    code: i32,
    /// The CLI's standard output and standard error.
    stdout: String,
    stderr: String,
    /// The signer's process group and the foreground group it saw.
    signer_group: Option<(i32, i32)>,
    /// The line the signer read from the terminal.
    answer: Option<String>,
}

/// Runs `approval-tag --request -` as the session leader of a pseudo-terminal
/// made by `script`, with the request on standard input and standard output and
/// standard error in files, so that only `/dev/tty` is the terminal. `typed` is
/// what the person types.
fn approval_tag_under_pty(fixture: &Fixture, request: &Value, typed: &str) -> PtyRun {
    approval_tag_under_pty_with_env(fixture, request, typed, &[])
}

fn approval_tag_under_pty_with_env(
    fixture: &Fixture,
    request: &Value,
    typed: &str,
    extra: &[(&str, &OsStr)],
) -> PtyRun {
    let root = fixture.root();
    let (request_file, out, stdout, stderr) = (
        root.join("pty-request.json"),
        root.join("pty-out"),
        root.join("pty-stdout"),
        root.join("pty-stderr"),
    );
    fs::write(&request_file, request.to_string()).expect("request file");
    let executable = std::env::current_exe().expect("test binary");
    let mut command = script::command(&executable, &PTY_ARGUMENTS.map(OsStr::new));
    command
        .current_dir(fixture.repo())
        .env_clear()
        .env(PTY_ROLE, "caller")
        .env("PATH", fixture.bin())
        .env("SHELL", "/bin/sh")
        .env("HOME", root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", fixture.global())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (name, value) in extra {
        command.env(name, value);
    }
    let mut child = command.spawn().expect("script must start");
    let mut terminal_input = child.stdin.take().expect("stdin");
    terminal_input
        .write_all(typed.as_bytes())
        .expect("typed input");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        if child.try_wait().expect("wait").is_some() {
            break;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the run under the pseudo-terminal did not finish: a stopped signer?");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let record = fs::read_to_string(&out).expect("wrapper record");
    let field = |name: &str| -> i32 {
        record
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or_else(|| panic!("{name} missing: {record:?}"))
            .parse()
            .expect("number")
    };
    let signer_group = fs::read_to_string(fixture.bin().join("groups"))
        .ok()
        .map(|text| {
            let mut parts = text
                .split_whitespace()
                .map(|p| p.parse::<i32>().expect("number"));
            (parts.next().expect("pgrp"), parts.next().expect("tpgid"))
        });
    PtyRun {
        before: field("before="),
        after: field("after="),
        code: field("rc="),
        stdout: fs::read_to_string(&stdout).expect("stdout"),
        stderr: fs::read_to_string(&stderr).expect("stderr"),
        signer_group,
        answer: fs::read_to_string(fixture.bin().join("answer"))
            .ok()
            .map(|text| text.trim_end().to_owned()),
    }
}

fn process_group_exists(group: i32) -> bool {
    let pid = rustix::process::Pid::from_raw(group).expect("group id");
    for _ in 0..100 {
        if rustix::process::test_kill_process_group(pid).is_err() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    true
}

#[test]
#[trace("FR-085-AC-2", "FR-085-AC-11")]
fn a_signer_reads_the_terminal_in_the_foreground_and_the_group_is_restored() {
    if let Ok(role) = std::env::var(PTY_ROLE) {
        pty_fixture(&role);
        return;
    }
    let fixture = fixture();
    fixture.x509_config();
    fixture.executable("sign-standin", &pty_signer("foreground-signer"));
    let request = gesture_request(&fixture, "approve-17", "oidc_interactive");
    let run = approval_tag_under_pty(&fixture, &request, "typed-by-the-person\n");
    assert_eq!(run.code, 0, "{} / {}", run.stdout, run.stderr);
    // The line came from the terminal, not from the request on standard input.
    assert_eq!(run.answer.as_deref(), Some("typed-by-the-person"));
    // The signer was not stopped by SIGTTIN: its group was the foreground group.
    let (signer, foreground) = run.signer_group.expect("signer groups");
    assert_eq!(
        signer, foreground,
        "git's group is the terminal's foreground"
    );
    assert_ne!(signer, run.before);
    // Standard output is exactly one created line holding the declaration.
    assert!(run.stdout.ends_with('\n') && run.stdout.matches('\n').count() == 1);
    let line: Value = serde_json::from_str(&run.stdout).expect("json line");
    assert_eq!(line["status"], "created");
    assert_eq!(line["gesture"], "oidc_interactive");
    // The previous foreground group is back and git's group is gone.
    assert_eq!(run.after, run.before);
    assert!(
        !process_group_exists(signer),
        "git's group must not outlive the run"
    );
    assert!(tags(&fixture).contains("approve-17"));
}

#[test]
#[trace("FR-085-AC-11")]
fn the_foreground_group_is_restored_after_a_signer_fails() {
    let fixture = fixture();
    fixture.x509_config();
    fixture.executable("sign-standin", &pty_signer("foreground-signer"));
    fs::write(fixture.bin().join("fail"), "").expect("fail flag");
    let request = gesture_request(&fixture, "approve-17", "oidc_interactive");
    let run = approval_tag_under_pty(&fixture, &request, "unused\n");
    assert_eq!(run.code, 2, "{} / {}", run.stdout, run.stderr);
    let error: Value = serde_json::from_str(&run.stdout).expect("error json");
    assert_eq!(error["code"], "approval_tag_create_failed", "{error}");
    let (signer, foreground) = run.signer_group.expect("signer groups");
    assert_eq!(signer, foreground);
    assert_eq!(run.after, run.before);
    assert!(!process_group_exists(signer));
    assert_eq!(tags(&fixture), "");
}

#[test]
#[trace("FR-085-AC-1")]
fn without_a_gesture_git_runs_outside_the_terminal_foreground_group() {
    let fixture = fixture();
    fixture.x509_config();
    fixture.executable("sign-standin", &pty_signer("background-signer"));
    let request = tag_request(&fixture, "approve-17", "reviewed");
    let run = approval_tag_under_pty(&fixture, &request, "unused\n");

    assert_eq!(run.code, 0, "{} / {}", run.stdout, run.stderr);
    let (signer, foreground) = run.signer_group.expect("signer groups");
    assert_ne!(signer, foreground, "git's group is not foreground");
    assert_eq!(foreground, run.before, "the caller stays foreground");
    assert_eq!(run.after, run.before, "the foreground group is unchanged");
    let line: Value = serde_json::from_str(&run.stdout).expect("json line");
    assert_eq!(line["status"], "created");
    assert!(line.get("gesture").is_none(), "{line}");
    assert!(tags(&fixture).contains("approve-17"));
}

// ---------------------------------------------------------------------------
// The second signature (FR-098)
// ---------------------------------------------------------------------------

const CODE: &str = "approval_tag_second_signature_failed";
const PASSPHRASE: &str = "fictional passphrase";

/// The fixture with `a` signing tags and the companion key `c` of `key_type`
/// listed for the same principal by a published signer line.
fn companion_fixture(key_type: &str) -> Fixture {
    let fixture = fixture();
    fixture.ssh_config("a");
    second::generate(fixture.root(), "c", key_type);
    list(&fixture, ALICE, "c");
    fixture
}

fn list(fixture: &Fixture, principal: &str, key: &str) {
    let path = fixture.root().join("allowed_signers");
    let mut signers = fs::read_to_string(&path).expect("allowed signers");
    signers.push_str(&second::signer_line(principal, fixture.root(), key));
    fs::write(path, signers).expect("allowed signers");
}

fn second_request(fixture: &Fixture, tag: &str, key: &str) -> Value {
    let mut request = tag_request(fixture, tag, "reviewed");
    request["second_signature_key"] = json!(fixture.root().join(key).display().to_string());
    request["allowed_signers"] =
        json!(fixture.root().join("allowed_signers").display().to_string());
    request
}

/// The last line of the message of `tag`.
fn last_line(fixture: &Fixture, tag: &str) -> String {
    tag_message(fixture, tag)
        .lines()
        .last()
        .expect("message")
        .to_owned()
}

fn assert_dual(fixture: &Fixture, tag: &str, key_type: &str, tier: &str) {
    assert!(last_line(fixture, tag).starts_with("Second-Signature: "));
    let approved = verified(fixture, tag, false);
    assert_eq!(approved["status"], "approved", "{approved}");
    let grading = &approved["signature"]["grading"];
    assert_eq!(grading["second_signature"], "verified", "{approved}");
    assert_eq!(grading["tier"], tier, "{approved}");
    assert_eq!(grading["signatures"][1]["role"], "second");
    assert_eq!(grading["signatures"][1]["key_type"], key_type);
}

#[test]
#[trace("FR-098-AC-11", "FR-042-AC-3")]
fn a_requested_second_signature_covers_the_tagger_line_git_writes() {
    let fixture = companion_fixture("ed25519");
    // Git drops angle brackets from a name, and the local zone is not UTC.
    fixture.config(&format!(
        "[gpg]\n\tformat = ssh\n[user]\n\tsigningkey = {}\n\tname = Fixture <Name>\n",
        fixture.public("a").display()
    ));
    let request = second_request(&fixture, "approve-17", "c");
    let output = run_env(
        &fixture,
        "approval-tag",
        request.to_string().as_bytes(),
        &fixture.bin(),
        &[("TZ", Path::new("Etc/GMT-5"))],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let object = git(&fixture.repo(), &["cat-file", "tag", "approve-17"]);
    let tagger = object
        .lines()
        .find(|line| line.starts_with("tagger "))
        .expect("tagger");
    assert!(
        tagger.starts_with("tagger Fixture Name <t@example.test> "),
        "{tagger}"
    );
    assert!(tagger.ends_with(" +0000"), "{tagger}");
    assert_dual(&fixture, "approve-17", "ed25519", "classical_256");
}

/// The `ssh-keygen` on `PATH` must implement the composite key type.
#[test]
#[ignore = "needs an ssh-keygen with mldsa44-ed25519 first on PATH; run with --include-ignored"]
#[trace("FR-098-AC-1")]
fn a_composite_companion_makes_an_approved_post_quantum_dual_tag() {
    let fixture = companion_fixture(second::COMPOSITE_KEY_TYPE);
    created(&fixture, &second_request(&fixture, "approve-17", "c"));
    // No enrollment names the key a companion, so it raises no tier.
    assert_dual(&fixture, "approve-17", "mldsa44_ed25519", "classical_256");
}

#[test]
#[trace("FR-098-AC-8", "FR-098-AC-15")]
fn a_second_signature_that_cannot_be_made_or_verified_leaves_no_tag() {
    let fixture = companion_fixture("ed25519");
    second::generate(fixture.root(), "unlisted", "ed25519");
    run_program(
        "ssh-keygen",
        fixture.root(),
        &[
            "-q", "-t", "ed25519", "-N", PASSPHRASE, "-C", "locked", "-f", "locked",
        ],
    );
    list(&fixture, ALICE, "locked");
    // `a` is the tag key itself.
    for key in ["missing", "unlisted", "locked", "a"] {
        let (_, message) = refused(&fixture, &second_request(&fixture, "t", key), CODE);
        let path = fixture.root().join(key).display().to_string();
        assert!(!message.contains(&path), "{key}: {message}");
        assert!(!message.contains(PASSPHRASE), "{key}: {message}");
    }
    let mut unread = second_request(&fixture, "t", "c");
    unread["allowed_signers"] = json!(fixture.root().join("absent").display().to_string());
    refused(&fixture, &unread, CODE);
    // One entry now names two principals for the tag key. `ssh-keygen` answers
    // with the principals of the first entry that holds a key, so it leads.
    let path = fixture.root().join("allowed_signers");
    let signers = fs::read_to_string(&path).expect("allowed signers");
    let shared = second::signer_line(&format!("{ALICE},{BOB}"), fixture.root(), "a");
    fs::write(&path, format!("{shared}{signers}")).expect("allowed signers");
    refused(&fixture, &second_request(&fixture, "t", "c"), CODE);
}

#[test]
#[trace("FR-042-AC-9", "FR-098-AC-8")]
fn the_two_second_signature_members_come_together() {
    let fixture = companion_fixture("ed25519");
    let whole = second_request(&fixture, "t", "c");
    let mut cases = Vec::new();
    for member in ["second_signature_key", "allowed_signers"] {
        let mut alone = whole.clone();
        alone.as_object_mut().expect("object").remove(member);
        cases.push(alone);
        let mut null = whole.clone();
        null[member] = Value::Null;
        cases.push(null);
    }
    let mut relative = whole.clone();
    relative["second_signature_key"] = json!("c");
    cases.push(relative);
    let mut source = whole;
    source["allowed_signers"] = json!("not a source");
    cases.push(source);
    for request in cases {
        refused(&fixture, &request, "approval_tag_request_invalid");
    }
}

#[test]
#[trace("FR-098-AC-12", "FR-042-CON-1")]
fn a_tag_another_writer_put_there_survives_a_failed_run() {
    let fixture = companion_fixture("ed25519");
    let real = which("git");
    let head = git(&fixture.repo(), &["rev-parse", "HEAD"]);
    git(
        &fixture.repo(),
        &["tag", "-a", "-m", "other writer", "other"],
    );
    let other = git(&fixture.repo(), &["rev-parse", "refs/tags/other"]);
    let named = |name: &str| {
        git(
            &fixture.repo(),
            &["rev-parse", &format!("refs/tags/{name}")],
        )
    };
    let plant = |name: &str| {
        format!(
            "'{}' update-ref refs/tags/{name} {}",
            real.display(),
            other.trim()
        )
    };
    // Planted before `git tag -s`, which then fails; and put in place of the
    // tag `git tag -s` wrote.
    for (name, script) in [
        (
            "before",
            format!(
                "case \"$*\" in 'tag -s'*) {} ;; esac\nexec '{}' \"$@\"\n",
                plant("before"),
                real.display()
            ),
        ),
        (
            "after",
            format!(
                "case \"$*\" in 'tag -s'*) '{}' \"$@\" || exit 1; {}; exit 0 ;; esac\nexec '{}' \"$@\"\n",
                real.display(),
                plant("after"),
                real.display()
            ),
        ),
    ] {
        fixture.executable("git", &format!("#!/bin/sh\n{script}"));
        let output = create(&fixture, &second_request(&fixture, name, "c"));
        assert_eq!(output.status.code(), Some(2), "{name}: {output:?}");
        assert_eq!(named(name), other, "{name}");
    }
    // Put in place of the written tag while its second signature is checked.
    fixture.executable(
        "git",
        &format!("#!/bin/sh\nexec '{}' \"$@\"\n", real.display()),
    );
    fixture.executable(
        "ssh-keygen",
        &format!(
            "#!/bin/sh\ncase \"$*\" in *find-principals*) cd '{}' && {}; exit 1 ;; esac\nexec '{}' \"$@\"\n",
            fixture.repo().display(),
            plant("during"),
            which("ssh-keygen").display()
        ),
    );
    let output = create(&fixture, &second_request(&fixture, "during", "c"));
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], CODE, "{output:?}");
    assert_eq!(named("during"), other);
    assert_eq!(head, git(&fixture.repo(), &["rev-parse", "HEAD"]));
}

/// A companion fixture whose key `locked` has a passphrase, whose `ssh-keygen`
/// records the environment and input of each `-Y sign` run, and an askpass
/// program that answers with the passphrase.
struct Locked {
    fixture: Fixture,
    environment: PathBuf,
    input: PathBuf,
    askpass: PathBuf,
    asked: PathBuf,
}

fn locked_fixture() -> Locked {
    let fixture = companion_fixture("ed25519");
    run_program(
        "ssh-keygen",
        fixture.root(),
        &[
            "-q", "-t", "ed25519", "-N", PASSPHRASE, "-C", "locked", "-f", "locked",
        ],
    );
    list(&fixture, ALICE, "locked");
    let environment = fixture.root().join("sign.env");
    let input = fixture.root().join("sign.input");
    fixture.executable(
        "ssh-keygen",
        &format!(
            "#!/bin/sh\ncase \"$*\" in *engineering-assurance-second-signature*) case \"$*\" in *'-Y sign'*) /usr/bin/env > '{}'; /usr/bin/wc -c > '{}' ;; esac ;; esac\nexec '{}' \"$@\"\n",
            environment.display(),
            input.display(),
            which("ssh-keygen").display()
        ),
    );
    let asked = fixture.root().join("asked");
    let askpass = fixture.root().join("askpass.sh");
    fs::write(
        &askpass,
        format!(
            "#!/bin/sh\necho call >> '{}'\necho '{PASSPHRASE}'\n",
            asked.display()
        ),
    )
    .expect("askpass");
    fs::set_permissions(&askpass, fs::Permissions::from_mode(0o755)).expect("mode");
    Locked {
        fixture,
        environment,
        input,
        askpass,
        asked,
    }
}

impl Locked {
    /// The caller's environment: askpass forced, and a variable of no use.
    fn caller(&self) -> [(&'static str, &Path); 5] {
        [
            ("SSH_ASKPASS", &self.askpass),
            ("SSH_ASKPASS_REQUIRE", Path::new("force")),
            ("DISPLAY", Path::new(":0")),
            ("SSH_AUTH_SOCK", Path::new("/nonexistent/agent")),
            ("FIXTURE_UNLISTED", Path::new("leak")),
        ]
    }

    /// The names of the variables the companion run saw, and the bytes it
    /// could read from standard input.
    fn observed(&self) -> (Vec<String>, String) {
        let text = fs::read_to_string(&self.environment).expect("environment");
        let mut names: Vec<String> = text
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(name, _)| name.to_owned())
            // A shell adds these itself.
            .filter(|name| !matches!(name.as_str(), "PWD" | "SHLVL" | "_" | "OLDPWD"))
            .collect();
        names.sort();
        let input = fs::read_to_string(&self.input).expect("input");
        (names, input.trim().to_owned())
    }

    fn assert_silent(&self, text: &str) {
        let key = self.fixture.root().join("locked").display().to_string();
        assert!(!text.contains(PASSPHRASE) && !text.contains(&key), "{text}");
    }
}

#[test]
#[trace("FR-098-AC-13")]
fn without_a_gesture_the_companion_run_cannot_prompt() {
    let locked = locked_fixture();
    let request = second_request(&locked.fixture, "quiet", "locked");
    let output = run_env(
        &locked.fixture,
        "approval-tag",
        request.to_string().as_bytes(),
        &locked.fixture.bin(),
        &locked.caller(),
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        !locked.asked.exists(),
        "askpass must not run without a gesture"
    );
    let (names, input) = locked.observed();
    assert_eq!(
        names,
        [
            "HOME",
            "PATH",
            "SSH_ASKPASS",
            "SSH_ASKPASS_REQUIRE",
            "SSH_AUTH_SOCK"
        ]
    );
    assert_eq!(input, "0");
    let environment = fs::read_to_string(&locked.environment).expect("environment");
    assert!(environment.contains("SSH_ASKPASS=/dev/null\n"));
    assert!(environment.contains("SSH_ASKPASS_REQUIRE=force\n"));
    locked.assert_silent(&String::from_utf8_lossy(&output.stdout));
    locked.assert_silent(&String::from_utf8_lossy(&output.stderr));
}

#[test]
#[trace("FR-098-AC-13")]
fn from_a_terminal_without_a_gesture_the_companion_run_fails_at_once() {
    let locked = locked_fixture();
    let request = second_request(&locked.fixture, "quiet", "locked");
    let caller = locked.caller();
    let caller: Vec<(&str, &OsStr)> = caller
        .iter()
        .map(|(name, value)| (*name, value.as_os_str()))
        .collect();
    let started = std::time::Instant::now();
    let run = approval_tag_under_pty_with_env(&locked.fixture, &request, "", &caller);
    let elapsed = started.elapsed();
    // A run stopped on a terminal prompt would last its whole 60 second limit.
    assert!(elapsed < std::time::Duration::from_secs(30), "{elapsed:?}");
    assert_eq!(run.code, 2, "{} {}", run.stdout, run.stderr);
    let error: Value = serde_json::from_str(&run.stdout).expect("error json");
    assert_eq!(error["code"], CODE);
    assert!(run.stderr.contains("cannot prompt"), "{}", run.stderr);
    assert!(!locked.asked.exists(), "askpass must not run");
    assert_eq!(tags(&locked.fixture), "");
    locked.assert_silent(&run.stdout);
    locked.assert_silent(&run.stderr);
}

/// A private `ssh-agent`, never the caller's, holding the key `locked`.
fn agent_with_locked_key(locked: &Locked) -> Agent {
    let socket = locked.fixture.root().join("agent.sock");
    let child = Command::new(which("ssh-agent"))
        .args(["-D", "-a"])
        .arg(&socket)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("ssh-agent must start");
    let agent = Agent { child, socket };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !agent.socket.exists() {
        assert!(std::time::Instant::now() < deadline, "no agent socket");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let added = Command::new(which("ssh-add"))
        .arg(locked.fixture.root().join("locked"))
        .env("SSH_AUTH_SOCK", &agent.socket)
        .env("SSH_ASKPASS", &locked.askpass)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .stdin(Stdio::null())
        .output()
        .expect("ssh-add must start");
    assert!(added.status.success(), "{added:?}");
    agent
}

#[test]
#[trace("FR-098-AC-13")]
fn an_agent_held_passphrase_key_signs_without_a_gesture() {
    let locked = locked_fixture();
    let agent = agent_with_locked_key(&locked);
    fs::remove_file(&locked.asked).expect("ssh-add asked once");
    let request = second_request(&locked.fixture, "held", "locked");
    let output = run_env(
        &locked.fixture,
        "approval-tag",
        request.to_string().as_bytes(),
        &locked.fixture.bin(),
        &[("SSH_AUTH_SOCK", &agent.socket)],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(!locked.asked.exists(), "nothing prompts");
    assert_dual(&locked.fixture, "held", "ed25519", "classical_256");
}

#[test]
#[trace("FR-098-AC-13", "FR-098-AC-8")]
fn with_a_gesture_askpass_answers_the_companion_key() {
    let locked = locked_fixture();
    let mut request = second_request(&locked.fixture, "asked", "locked");
    request["gesture"] = json!("agent_confirm");
    let caller = locked.caller();
    let caller: Vec<(&str, &OsStr)> = caller
        .iter()
        .map(|(name, value)| (*name, value.as_os_str()))
        .collect();
    let run = approval_tag_under_pty_with_env(&locked.fixture, &request, "", &caller);
    assert_eq!(run.code, 0, "{} {}", run.stdout, run.stderr);
    assert!(locked.asked.exists(), "askpass answers with a gesture");
    let (names, input) = locked.observed();
    assert_eq!(
        names,
        [
            "DISPLAY",
            "HOME",
            "PATH",
            "SSH_ASKPASS",
            "SSH_ASKPASS_REQUIRE",
            "SSH_AUTH_SOCK"
        ]
    );
    assert_eq!(input, "0");
    assert_dual(&locked.fixture, "asked", "ed25519", "classical_256");
    locked.assert_silent(&run.stdout);
    locked.assert_silent(&run.stderr);
}

#[test]
#[trace("FR-098-AC-6", "FR-098-AC-8")]
fn a_gitsign_style_tag_takes_its_second_principal_from_the_second_key() {
    let fixture = companion_fixture("ed25519");
    fixture.x509_config();
    let registry = json!({
        "protocol": "engineering-assurance.gitsign-identity-registry/v1",
        "entries": [{
            "certificate_identity": IDENTITY,
            "certificate_oidc_issuer": ISSUER,
            "principal": ALICE,
        }],
    });
    fs::write(
        fixture.repo().join("identity-registry.json"),
        registry.to_string(),
    )
    .expect("registry");
    git(&fixture.repo(), &["add", "identity-registry.json"]);
    git(
        &fixture.repo(),
        &["commit", "-q", "-m", "identity registry"],
    );
    created(&fixture, &second_request(&fixture, "approve-17", "c"));
    let approved = verified(&fixture, "approve-17", true);
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(
        approved["signature"]["grading"]["second_signature"], "verified",
        "{approved}"
    );
    second::generate(fixture.root(), "unlisted", "ed25519");
    let output = create(&fixture, &second_request(&fixture, "other", "unlisted"));
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], CODE, "{output:?}");
    assert_eq!(tags(&fixture), "approve-17\n");
}

#[test]
#[trace("FR-037-AC-27", "FR-098-AC-8")]
fn an_unusable_temporary_folder_stops_a_second_signature_with_its_own_code() {
    let fixture = companion_fixture("ed25519");
    let request = second_request(&fixture, "approve-17", "c");
    for folder in temporary_folder::unusable(fixture.root()) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        command
            .args(["approval-tag", "--request", "-"])
            .current_dir(fixture.repo())
            .env_clear()
            .env("PATH", fixture.bin())
            .env("HOME", fixture.root())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", fixture.global());
        let output = temporary_folder::run(&mut command, request.to_string().as_bytes(), &folder);
        temporary_folder::assert_machine_error(&output, "approval_tag_temporary_folder_unwritable");
        assert_eq!(tags(&fixture), "", "a refusal must not write a tag");
    }
}
