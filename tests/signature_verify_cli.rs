// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `signature-verify` (FR-036) on real repositories
//! signed with fictional ed25519 keys generated inside each test.

#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    env,
    ffi::OsString,
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "support/key_validity.rs"]
mod key_validity;
#[path = "support/openssh89.rs"]
mod openssh89;
#[path = "support/producer_identity.rs"]
mod producer_identity;
#[path = "support/second_signature.rs"]
mod second;
#[path = "support/unread_signer.rs"]
mod unread_signer;

use key_validity::{UTC_SUFFIXES, git_judges_at_claimed_date, hosts, hours_from_now};
use unread_signer::{UNREAD_ENTRY, add_unread_entry};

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

    fn allowed(&self) -> PathBuf {
        self.root().join("allowed_signers")
    }

    fn public(&self, key: &str) -> PathBuf {
        self.root().join(format!("{key}.pub"))
    }

    /// Fingerprint of `key` as `ssh-keygen` prints it.
    fn fingerprint(&self, key: &str) -> String {
        let output = Command::new("ssh-keygen")
            .arg("-lf")
            .arg(self.public(key))
            .output()
            .expect("ssh-keygen must start");
        let text = String::from_utf8(output.stdout).expect("utf-8");
        text.split_whitespace()
            .nth(1)
            .expect("fingerprint")
            .to_owned()
    }
}

fn run_program(
    program: &str,
    directory: &Path,
    arguments: &[&str],
    input: Option<&[u8]>,
) -> Vec<u8> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program must start");
    let mut stdin = child.stdin.take().expect("stdin");
    if let Some(input) = input {
        stdin.write_all(input).expect("input");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("output");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    output.stdout
}

fn git(repo: &Path, key: Option<&str>, arguments: &[&str]) -> String {
    let mut all: Vec<String> = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        .map(str::to_owned)
        .to_vec();
    if let Some(key) = key {
        all.extend([
            "-c".to_owned(),
            "gpg.format=ssh".to_owned(),
            "-c".to_owned(),
            format!("user.signingkey={key}"),
        ]);
    }
    all.extend(arguments.iter().map(|a| (*a).to_owned()));
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    String::from_utf8(run_program("git", repo, &refs, None)).expect("utf-8")
}

/// A repository, keys `a` and `b`, and an allowed-signers file naming only `a`.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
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
            None,
        );
    }
    let public = fs::read_to_string(root.join("a.pub")).expect("public key");
    fs::write(
        root.join("allowed_signers"),
        format!("signer@example.invalid {public}"),
    )
    .expect("allowed signers");
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, None, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("file"), "content\n").expect("file");
    git(&repo, None, &["add", "file"]);
    Fixture { dir }
}

fn signed_commit(fixture: &Fixture, key: &str, message: &str) -> String {
    let public = fixture.public(key);
    let repo = fixture.repo();
    git(
        &repo,
        Some(public.to_str().expect("utf-8")),
        &["commit", "-q", "-S", "--allow-empty", "-m", message],
    );
    git(&repo, None, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn plain_commit(fixture: &Fixture, message: &str) -> String {
    let repo = fixture.repo();
    git(
        &repo,
        None,
        &["commit", "-q", "--allow-empty", "-m", message],
    );
    git(&repo, None, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn signed_tag(fixture: &Fixture, key: &str, name: &str) {
    let public = fixture.public(key);
    git(
        &fixture.repo(),
        Some(public.to_str().expect("utf-8")),
        &["tag", "-s", "-m", "tag message", name],
    );
}

/// Rewrites an object's bytes with `edit` and stores the result. A rewritten
/// tag gets a separate ref so the original fixture remains available as a control.
fn rewrite(fixture: &Fixture, kind: &str, revision: &str, edit: impl Fn(&str) -> String) -> String {
    let repo = fixture.repo();
    let object = git(&repo, None, &["cat-file", kind, revision]);
    let edited = edit(&object);
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "--literally", "-t", kind, "-w", "--stdin"],
        Some(edited.as_bytes()),
    );
    let id = String::from_utf8(id).expect("utf-8").trim().to_owned();
    if kind == "tag" {
        let ref_name = revision.strip_prefix("refs/tags/").unwrap_or(revision);
        let rewritten_ref = format!("refs/tags/{ref_name}-rewritten");
        git(&repo, None, &["update-ref", &rewritten_ref, &id]);
        rewritten_ref
    } else {
        id
    }
}

const FORGED_PGP: &str = "-----BEGIN PGP SIGNATURE-----\nAAAA\n-----END PGP SIGNATURE-----\n";

fn request(fixture: &Fixture, revision: &str, kind: &str) -> Value {
    json!({
        "protocol": "engineering-assurance.signature-verify-request/v1",
        "repository": fixture.repo().display().to_string(),
        "revision": revision,
        "kind": kind,
        "allowed_signers": fixture.allowed().display().to_string(),
    })
}

fn run_with(body: &[u8], path: Option<&Path>) -> Output {
    run_with_temp(body, path, None)
}

fn run_with_temp(body: &[u8], path: Option<&Path>, temp: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command
        .args(["signature-verify", "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    if let Some(temp) = temp {
        command.env("TMPDIR", temp);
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

fn run_with_timezone(body: &[u8], path: &Path, home: &Path, timezone: &str) -> Output {
    let path = openssh89::with_system_path(path);
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["signature-verify", "--request", "-"])
        .env("PATH", path)
        .env("HOME", home)
        .env("TZ", timezone)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body)
        .expect("write request");
    child.wait_with_output().expect("CLI output")
}

fn verdict_with(request: &Value, path: Option<&Path>) -> Value {
    let output = run_with(request.to_string().as_bytes(), path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(
        value["protocol"],
        "engineering-assurance.signature-verify-result/v1"
    );
    producer_identity::assert_producer(&value);
    value
}

fn verdict(request: &Value) -> Value {
    verdict_with(request, None)
}

fn status(fixture: &Fixture, revision: &str, kind: &str) -> Value {
    verdict(&request(fixture, revision, kind))
}

fn status_with_trailer_keys(fixture: &Fixture, revision: &str, kind: &str, keys: Value) -> Value {
    let mut body = request(fixture, revision, kind);
    body["trailer_keys"] = keys;
    verdict(&body)
}

/// A directory holding only the named programs, found on the real `PATH`.
fn path_with(fixture: &Fixture, name: &str, programs: &[&str]) -> PathBuf {
    let directory = fixture.root().join(name);
    fs::create_dir(&directory).expect("bin dir");
    let search = env::var_os("PATH").expect("PATH");
    for program in programs {
        let found = env::split_paths(&search)
            .map(|dir| dir.join(program))
            .find(|candidate| candidate.is_file())
            .expect("program on PATH");
        symlink(found, directory.join(program)).expect("symlink");
    }
    directory
}

fn git_recording_path(fixture: &Fixture, name: &str, log: &Path, fail_cat_file: bool) -> PathBuf {
    let directory = fixture.root().join(name);
    fs::create_dir(&directory).expect("bin dir");
    let real_git = env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("real git on PATH");
    let script = directory.join("git");
    let fail = if fail_cat_file {
        "case \"$*\" in *' cat-file commit '*) exit 1 ;; esac\n"
    } else {
        ""
    };
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n{fail}exec '{}' \"$@\"\n",
            log.display(),
            real_git.display()
        ),
    )
    .expect("git recorder");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    directory
}

#[test]
#[trace("FR-036-AC-1", "FR-036-AC-15", "FR-036-CON-1")]
fn tc_250_valid_commit_and_tag_are_signed_valid() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    signed_tag(&fixture, "a", "v-valid");
    let commit = status(&fixture, &id, "commit");
    assert_eq!(commit["status"], "signed_valid");
    assert_eq!(commit["kind"], "commit");
    assert_eq!(commit["verified_commit_id"], id);
    assert_eq!(commit["key_fingerprint"], fixture.fingerprint("a"));
    assert!(commit.get("reason").is_none());
    let tag = status(&fixture, "v-valid", "tag");
    assert_eq!(tag["status"], "signed_valid");
    assert_eq!(tag["kind"], "tag");
    assert!(tag.get("key_fingerprint").is_none());
    // A branch name resolves like an id.
    assert_eq!(status(&fixture, "main", "commit")["status"], "signed_valid");
}

#[test]
#[trace("FR-036-AC-26")]
fn only_a_valid_tag_signature_is_replaced_by_a_tag_name_mismatch() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    let repo = fixture.repo();
    signed_tag(&fixture, "a", "valid");
    git(&repo, None, &["tag", "-a", "-m", "plain tag", "unsigned"]);
    for name in ["valid", "unsigned"] {
        let object = git(&repo, None, &["rev-parse", &format!("refs/tags/{name}")]);
        let other = format!("refs/tags/{name}-other");
        git(&repo, None, &["update-ref", &other, object.trim()]);
    }
    let altered = rewrite(&fixture, "tag", "valid", |object| {
        object.replace("tag message", "altered message")
    });
    assert_eq!(status(&fixture, "valid", "tag")["status"], "signed_valid");
    let mismatch = status(&fixture, "valid-other", "tag");
    assert_eq!(mismatch["status"], "unverifiable", "{mismatch}");
    assert_eq!(mismatch["reason"], "tag_name_mismatch", "{mismatch}");
    assert!(mismatch.get("signer").is_none(), "{mismatch}");
    for (revision, expected) in [("unsigned-other", "unsigned"), (&altered, "signed_bad")] {
        let result = status(&fixture, revision, "tag");
        assert_eq!(result["status"], expected, "{result}");
    }
}

#[test]
#[trace("FR-036-AC-2")]
fn tc_251_unsigned_commit_and_tag_are_unsigned() {
    let fixture = fixture();
    let id = plain_commit(&fixture, "plain");
    git(
        &fixture.repo(),
        None,
        &["tag", "-a", "-m", "plain tag", "v-plain"],
    );
    let commit = status(&fixture, &id, "commit");
    assert_eq!(commit["status"], "unsigned");
    assert!(commit.get("reason").is_none());
    assert!(commit.get("key_fingerprint").is_none());
    let tag = status(&fixture, "v-plain", "tag");
    assert_eq!(tag["status"], "unsigned");
    assert!(tag.get("reason").is_none());
}

#[test]
#[trace("FR-036-AC-16")]
fn tc_1200_unsigned_and_unverifiable_verdicts_carry_producer_identity() {
    let fixture = fixture();
    let commit = plain_commit(&fixture, "unsigned");
    let unsigned = status(&fixture, &commit, "commit");
    assert_eq!(unsigned["status"], "unsigned");

    let unresolved = status(&fixture, "no-such-revision", "commit");
    assert_eq!(unresolved["status"], "unverifiable");
    assert_eq!(unresolved["reason"], "revision_unresolved");
}

#[test]
#[trace("FR-036-AC-3", "FR-036-AC-15")]
fn tc_252_unlisted_key_is_untrusted_and_altered_objects_are_bad() {
    let fixture = fixture();
    let untrusted = signed_commit(&fixture, "b", "signed by b");
    signed_tag(&fixture, "b", "v-untrusted");
    let commit = status(&fixture, &untrusted, "commit");
    assert_eq!(commit["status"], "signed_untrusted");
    assert_eq!(commit["verified_commit_id"], untrusted);
    assert_eq!(commit["key_fingerprint"], fixture.fingerprint("b"));
    assert_eq!(
        status(&fixture, "v-untrusted", "tag")["status"],
        "signed_untrusted"
    );

    let good = signed_commit(&fixture, "a", "signed by a");
    let altered = rewrite(&fixture, "commit", &good, |o| {
        o.replace("signed by a", "signed by x")
    });
    let bad_commit = status(&fixture, &altered, "commit");
    assert_eq!(bad_commit["status"], "signed_bad");
    assert_eq!(bad_commit["verified_commit_id"], altered);
    signed_tag(&fixture, "a", "v-altered");
    let altered_tag = rewrite(&fixture, "tag", "v-altered", |o| {
        o.replace("tag message", "tag messagf")
    });
    assert_eq!(
        status(&fixture, &altered_tag, "tag")["status"],
        "signed_bad"
    );
}

#[test]
#[trace("FR-036-AC-4")]
fn tc_253_lightweight_tag_is_unsigned_with_its_reason() {
    let fixture = fixture();
    signed_commit(&fixture, "a", "signed by a");
    git(&fixture.repo(), None, &["tag", "v-light"]);
    let tag = status(&fixture, "v-light", "tag");
    assert_eq!(tag["status"], "unsigned");
    assert_eq!(tag["reason"], "lightweight_tag");
}

#[test]
#[trace("FR-036-AC-5")]
fn tc_254_unavailable_git_repository_or_revision_is_unverifiable() {
    let fixture = fixture();
    signed_commit(&fixture, "a", "signed by a");
    for kind in ["commit", "tag"] {
        let unknown = status(&fixture, "no-such-revision", kind);
        assert_eq!(unknown["status"], "unverifiable", "{kind}");
        assert_eq!(unknown["reason"], "revision_unresolved");
        if kind == "commit" {
            assert_eq!(unknown["verified_commit_id"], Value::Null);
        }
    }
    let plain = tempfile::tempdir().expect("tempdir");
    let mut elsewhere = request(&fixture, "HEAD", "commit");
    elsewhere["repository"] = json!(plain.path().display().to_string());
    let not_repository = verdict(&elsewhere);
    assert_eq!(not_repository["status"], "unverifiable");
    assert_eq!(not_repository["reason"], "repository_unavailable");
    elsewhere["repository"] = json!(fixture.root().join("missing").display().to_string());
    assert_eq!(verdict(&elsewhere)["reason"], "repository_unavailable");

    let empty = path_with(&fixture, "empty-bin", &[]);
    let no_git = verdict_with(&request(&fixture, "HEAD", "commit"), Some(&empty));
    assert_eq!(no_git["status"], "unverifiable");
    assert_eq!(no_git["reason"], "git_not_started");
}

#[test]
#[trace("FR-036-AC-13", "FR-036-AC-15")]
fn tc_278_commit_alias_and_id_return_one_identity_used_by_git_verifiers() {
    let fixture = fixture();
    let id = plain_commit(&fixture, "unsigned commit");
    let log = fixture.root().join("git-args");
    let path = git_recording_path(&fixture, "recording-bin", &log, false);

    let alias = verdict_with(&request(&fixture, "HEAD", "commit"), Some(&path));
    let alias_calls = fs::read_to_string(&log).expect("recorded git calls");
    assert_eq!(alias["status"], "unsigned");
    assert_eq!(alias["verified_commit_id"], id);
    assert!(
        alias_calls
            .lines()
            .any(|call| call.ends_with(&format!("verify-commit {id}")))
    );
    assert!(alias_calls.lines().any(|call| {
        call.ends_with(&format!(
            "log -1 --no-show-signature --format=%G?%x00%GF%x00%GS%x00%GG {id}"
        ))
    }));

    fs::write(&log, "").expect("clear git call log");
    let by_id = verdict_with(&request(&fixture, &id, "commit"), Some(&path));
    assert_eq!(by_id["verified_commit_id"], id);
    assert_eq!(by_id["verified_commit_id"], alias["verified_commit_id"]);
}

#[test]
#[trace("FR-036-AC-15")]
fn tc_279_commit_id_survives_failure_after_resolution() {
    let fixture = fixture();
    let id = plain_commit(&fixture, "resolved before cat-file fails");
    let log = fixture.root().join("git-args");
    let path = git_recording_path(&fixture, "failing-bin", &log, true);
    let result = verdict_with(&request(&fixture, "HEAD", "commit"), Some(&path));
    assert_eq!(result["status"], "unverifiable");
    assert_eq!(result["verified_commit_id"], id);
}

#[test]
#[trace("FR-036-AC-14", "FR-036-AC-15")]
fn tc_280_tag_and_pre_resolution_verdicts_have_null_commit_identity() {
    let fixture = fixture();
    plain_commit(&fixture, "tag target");
    git(&fixture.repo(), None, &["tag", "v-light"]);
    let lightweight = status(&fixture, "v-light", "tag");
    assert_eq!(lightweight["verified_commit_id"], Value::Null);
    assert_eq!(lightweight["reason"], "lightweight_tag");

    signed_tag(&fixture, "a", "v-signed");
    assert_eq!(
        status(&fixture, "v-signed", "tag")["verified_commit_id"],
        Value::Null
    );
    assert_eq!(
        status(&fixture, "missing", "commit")["verified_commit_id"],
        Value::Null
    );
}

#[test]
#[trace("FR-036-AC-13", "FR-036-AC-15")]
fn tc_281_gitsign_receives_the_resolved_commit_id() {
    let fixture = fixture();
    let base = plain_commit(&fixture, "CMS commit");
    let id = rewrite(&fixture, "commit", &base, |object| {
        object.replacen(
            "\n\n",
            "\ngpgsig -----BEGIN SIGNED MESSAGE-----\n AAAA\n\n",
            1,
        )
    });
    git(
        &fixture.repo(),
        None,
        &["update-ref", "refs/heads/main", &id],
    );
    let path = path_with(&fixture, "gitsign-bin", &["git"]);
    let gitsign_log = fixture.root().join("gitsign-args");
    let gitsign = path.join("gitsign");
    fs::write(
        &gitsign,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 1\n",
            gitsign_log.display()
        ),
    )
    .expect("gitsign recorder");
    fs::set_permissions(&gitsign, fs::Permissions::from_mode(0o755)).expect("mode");

    // The registry that names the person is committed apart from the signed commit.
    let registry = json!({
        "protocol": "engineering-assurance.gitsign-identity-registry/v1",
        "entries": [{
            "certificate_identity": "builder@example.invalid",
            "certificate_oidc_issuer": "fictional-issuer",
            "principal": "builder",
        }],
    })
    .to_string();
    let blob = run_program(
        "git",
        &fixture.repo(),
        &["hash-object", "-t", "blob", "-w", "--stdin"],
        Some(registry.as_bytes()),
    );
    let blob = String::from_utf8(blob).expect("utf-8").trim().to_owned();
    let tree = run_program(
        "git",
        &fixture.repo(),
        &["mktree"],
        Some(format!("100644 blob {blob}\tregistry.json\n").as_bytes()),
    );
    let tree = String::from_utf8(tree).expect("utf-8").trim().to_owned();
    let registry_commit = git(
        &fixture.repo(),
        None,
        &["commit-tree", &tree, "-m", "registry"],
    )
    .trim()
    .to_owned();
    git(
        &fixture.repo(),
        None,
        &["update-ref", "refs/heads/registry", &registry_commit],
    );
    let mut body = request(&fixture, "HEAD", "commit");
    body["gitsign"] = json!({
        "certificate_identity": "builder@example.invalid",
        "certificate_oidc_issuer": "fictional-issuer",
    });
    body["identity_registry"] = json!("registry:registry.json");
    let result = verdict_with(&body, Some(&path));
    assert_eq!(result["verified_commit_id"], id);
    let calls = fs::read_to_string(gitsign_log).expect("recorded gitsign calls");
    assert!(
        calls
            .lines()
            .next()
            .is_some_and(|call| call.ends_with(&format!("-- {id}")))
    );
}

#[test]
#[trace("FR-036-AC-7")]
fn tc_256_invalid_revisions_are_refused_before_git_starts() {
    let fixture = fixture();
    let marker = fixture.root().join("git-was-started");
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    let script = shim.join("git");
    fs::write(
        &script,
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("shim");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    let long = "a".repeat(257);
    for revision in [
        "",
        long.as_str(),
        "-x",
        "--output=x",
        "a b",
        "a\tb",
        "a\nb",
        "a\u{7}b",
    ] {
        let output = run_with(
            request(&fixture, revision, "commit").to_string().as_bytes(),
            Some(&shim),
        );
        assert_eq!(output.status.code(), Some(2), "{revision:?}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["protocol"], "engineering-assurance.error/v1");
        assert_eq!(error["capability"], "signature-verify");
        assert_eq!(error["code"], "signature_verify_revision_invalid");
        assert_ne!(output.stderr, [] as [u8; 0]);
    }
    assert!(!marker.exists(), "an invalid revision must not start git");
    let valid = request(&fixture, "HEAD", "commit").to_string();
    run_with(valid.as_bytes(), Some(&shim));
    assert!(marker.exists(), "a valid request must start git");
}

#[test]
#[trace("FR-036-AC-8")]
fn tc_257_unreadable_and_nonconforming_requests_are_machine_errors() {
    let fixture = fixture();
    let valid = request(&fixture, "HEAD", "commit");
    let mut cases: Vec<(Vec<u8>, &str)> = vec![
        (b"not json".to_vec(), "signature_verify_request_unreadable"),
        (b"[]".to_vec(), "signature_verify_request_invalid"),
    ];
    let mut mutate = |edit: &dyn Fn(&mut Value)| {
        let mut body = valid.clone();
        edit(&mut body);
        cases.push((
            body.to_string().into_bytes(),
            "signature_verify_request_invalid",
        ));
    };
    mutate(&|v| {
        v.as_object_mut().expect("object").remove("allowed_signers");
    });
    mutate(&|v| v["allowed_signers"] = json!("relative/allowed"));
    mutate(&|v| v["repository"] = json!("relative/repo"));
    mutate(&|v| v["protocol"] = json!("engineering-assurance.signature-verify-request/v2"));
    mutate(&|v| v["kind"] = json!("branch"));
    mutate(&|v| v["extra"] = json!(1));
    mutate(&|v| {
        v.as_object_mut().expect("object").remove("revision");
    });
    for (body, code) in cases {
        let output = run_with(&body, None);
        assert_eq!(output.status.code(), Some(2), "{code}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["protocol"], "engineering-assurance.error/v1");
        assert_eq!(error["capability"], "signature-verify");
        assert_eq!(error["code"], code);
        assert_ne!(output.stderr, [] as [u8; 0]);
    }
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["signature-verify", "--request", "not json"])
        .output()
        .expect("start");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
#[trace("FR-036-AC-10")]
fn tc_258_openpgp_commit_and_tag_are_unsupported() {
    let fixture = fixture();
    let base = plain_commit(&fixture, "plain");
    let forged = rewrite(&fixture, "commit", &base, |o| {
        o.replacen(
            "\n\n",
            "\ngpgsig -----BEGIN PGP SIGNATURE-----\n AAAA\n -----END PGP SIGNATURE-----\n\n",
            1,
        )
    });
    let commit = status(&fixture, &forged, "commit");
    assert_eq!(commit["status"], "unverifiable");
    assert_eq!(commit["reason"], "unsupported_signature_format");
    git(
        &fixture.repo(),
        None,
        &["tag", "-a", "-m", "plain tag", "v-pgp"],
    );
    let tag_id = rewrite(&fixture, "tag", "v-pgp", |o| format!("{o}{FORGED_PGP}"));
    let tag = status(&fixture, &tag_id, "tag");
    assert_eq!(tag["status"], "unverifiable");
    assert_eq!(tag["reason"], "unsupported_signature_format");
}

#[test]
#[trace("FR-036-AC-11")]
fn tc_259_missing_ssh_keygen_makes_a_rejected_tag_unverifiable_only() {
    let fixture = fixture();
    signed_commit(&fixture, "a", "signed by a");
    signed_tag(&fixture, "b", "v-untrusted");
    git(
        &fixture.repo(),
        None,
        &["tag", "-a", "-m", "plain tag", "v-plain"],
    );
    let pgp = rewrite(&fixture, "tag", "v-plain", |o| format!("{o}{FORGED_PGP}"));
    let git_only = path_with(&fixture, "git-only", &["git"]);

    let rejected = verdict_with(&request(&fixture, "v-untrusted", "tag"), Some(&git_only));
    assert_eq!(rejected["status"], "unverifiable");
    assert_eq!(rejected["reason"], "ssh_keygen_not_started");
    let unsigned = verdict_with(&request(&fixture, "v-plain", "tag"), Some(&git_only));
    assert_eq!(unsigned["status"], "unsigned");
    let unsupported = verdict_with(&request(&fixture, &pgp, "tag"), Some(&git_only));
    assert_eq!(unsupported["reason"], "unsupported_signature_format");
}

/// Makes the repository's own config name a `gpg` that reports a trusted good
/// signature for anything.
fn install_lying_gpg(fixture: &Fixture) {
    let script = fixture.root().join("lying-gpg");
    fs::write(
        &script,
        "#!/bin/sh\necho '[GNUPG:] NEWSIG'\necho '[GNUPG:] GOODSIG ABCDEF0123456789 signer'\necho '[GNUPG:] VALIDSIG ABCDEF0123456789 2026-01-01 1 0 4 0 1 10 00 ABCDEF0123456789'\necho '[GNUPG:] TRUST_ULTIMATE 0 pgp'\nexit 0\n",
    )
    .expect("script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    let path = script.to_str().expect("utf-8").to_owned();
    for key in ["gpg.program", "gpg.openpgp.program", "gpg.x509.program"] {
        git(&fixture.repo(), None, &["config", key, &path]);
    }
}

#[test]
#[trace("FR-036-AC-10", "FR-036-CON-1")]
fn tc_260_a_tag_whose_last_header_line_is_not_ssh_never_verifies_as_valid() {
    let fixture = fixture();
    signed_commit(&fixture, "b", "signed by b");
    signed_tag(&fixture, "b", "v-crafted");
    install_lying_gpg(&fixture);
    // A prefix-only PGP header after the SSH block is the signature to git.
    let crafted = rewrite(&fixture, "tag", "v-crafted", |o| {
        format!("{o}-----BEGIN PGP SIGNATURE----- \nAAAA\n-----END PGP SIGNATURE-----\n")
    });
    let tag = status(&fixture, &crafted, "tag");
    assert_eq!(tag["status"], "unverifiable");
    assert_eq!(tag["reason"], "unsupported_signature_format");
}

#[test]
#[trace("FR-036-AC-10", "FR-036-CON-1")]
fn tc_261_a_commit_with_any_non_ssh_signature_header_never_verifies_as_valid() {
    let fixture = fixture();
    let base = plain_commit(&fixture, "plain");
    install_lying_gpg(&fixture);
    let crafted = rewrite(&fixture, "commit", &base, |o| {
        o.replacen(
            "\n\n",
            "\ngpgsig-sha256 -----BEGIN SSH SIGNATURE-----\n AAAA\n -----END SSH SIGNATURE-----\ngpgsig -----BEGIN PGP SIGNATURE-----\n AAAA\n -----END PGP SIGNATURE-----\n\n",
            1,
        )
    });
    let commit = status(&fixture, &crafted, "commit");
    assert_eq!(commit["status"], "unverifiable");
    assert_eq!(commit["reason"], "unsupported_signature_format");
    assert!(commit.get("key_fingerprint").is_none());
}

#[test]
#[trace("FR-036-AC-1")]
fn tc_262_repository_signature_display_config_does_not_change_the_grade() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    git(
        &fixture.repo(),
        None,
        &["config", "log.showSignature", "true"],
    );
    let commit = status(&fixture, &id, "commit");
    assert_eq!(commit["status"], "signed_valid");
    assert_eq!(commit["key_fingerprint"], fixture.fingerprint("a"));
}

#[test]
#[trace("FR-036-AC-4")]
fn tc_263_only_a_tag_ref_to_a_commit_is_a_lightweight_tag() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    git(&fixture.repo(), None, &["tag", "v-light"]);
    assert_eq!(
        status(&fixture, "v-light", "tag")["reason"],
        "lightweight_tag"
    );
    assert_eq!(
        status(&fixture, "refs/tags/v-light", "tag")["reason"],
        "lightweight_tag"
    );
    for revision in [id.as_str(), "main", "HEAD"] {
        let verdict = status(&fixture, revision, "tag");
        assert_eq!(verdict["status"], "unverifiable", "{revision}");
        assert_eq!(verdict["reason"], "revision_unresolved", "{revision}");
    }
}

const PRINCIPAL: &str = "signer@example.invalid";

fn public_line(fixture: &Fixture, key: &str) -> String {
    fs::read_to_string(fixture.public(key)).expect("public key")
}

fn set_allowed(fixture: &Fixture, contents: &str) {
    fs::write(fixture.allowed(), contents).expect("allowed signers");
}

fn signed_commit_with(fixture: &Fixture, key: &str, messages: &[&str]) -> String {
    let public = fixture.public(key);
    let repo = fixture.repo();
    let mut arguments = vec!["commit", "-q", "-S", "--allow-empty"];
    for message in messages {
        arguments.extend(["-m", message]);
    }
    git(&repo, Some(public.to_str().expect("utf-8")), &arguments);
    git(&repo, None, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn signed_tag_with(fixture: &Fixture, key: &str, name: &str, message: &str) {
    let public = fixture.public(key);
    git(
        &fixture.repo(),
        Some(public.to_str().expect("utf-8")),
        &["tag", "-s", "-m", message, name],
    );
}

fn meaning(verdict: &Value) -> (&str, Vec<&str>) {
    let meaning = &verdict["signed_off_meaning"];
    let values = meaning
        .get("values")
        .and_then(Value::as_array)
        .map_or_default(|values| values.iter().map(|v| v.as_str().expect("string")).collect());
    (meaning["presence"].as_str().expect("presence"), values)
}

#[test]
#[trace("FR-037-AC-1", "FR-037-CON-1")]
fn tc_264_valid_commit_and_tag_are_mapped_to_the_principal_in_the_file() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    signed_tag(&fixture, "a", "v-valid");
    let commit = status(&fixture, &id, "commit");
    assert_eq!(commit["status"], "signed_valid");
    assert_eq!(commit["signer"]["mapping"], "mapped");
    assert_eq!(commit["signer"]["principal"], PRINCIPAL);
    assert_eq!(commit["key_fingerprint"], fixture.fingerprint("a"));
    let tag = status(&fixture, "v-valid", "tag");
    assert_eq!(tag["status"], "signed_valid");
    assert_eq!(tag["signer"]["mapping"], "mapped");
    assert_eq!(tag["signer"]["principal"], PRINCIPAL);
    assert!(tag.get("key_fingerprint").is_none());
}

#[test]
#[trace("FR-037-AC-2", "FR-037-CON-1")]
fn tc_265_a_key_the_file_does_not_name_is_unmapped_without_a_principal() {
    let fixture = fixture();
    // The committer identity matches the principal; it must not be used.
    let repo = fixture.repo();
    let public = fixture.public("b");
    git(
        &repo,
        Some(public.to_str().expect("utf-8")),
        &[
            "-c",
            &format!("user.email={PRINCIPAL}"),
            "commit",
            "-q",
            "-S",
            "--allow-empty",
            "-m",
            "signed by b",
        ],
    );
    let id = git(&repo, None, &["rev-parse", "HEAD"]).trim().to_owned();
    let commit = status(&fixture, &id, "commit");
    assert_eq!(commit["status"], "signed_untrusted");
    assert_eq!(commit["signer"]["mapping"], "unmapped");
    assert!(commit["signer"].get("principal").is_none());
    signed_tag(&fixture, "b", "v-untrusted");
    let tag = status(&fixture, "v-untrusted", "tag");
    assert_eq!(tag["status"], "signed_untrusted");
    assert_eq!(tag["signer"]["mapping"], "unmapped");
    assert!(tag["signer"].get("principal").is_none());
    let bad_or_unsigned = plain_commit(&fixture, "plain");
    assert!(
        status(&fixture, &bad_or_unsigned, "commit")
            .get("signer")
            .is_none()
    );
}

/// Runs the command on another thread and fails the test if it hangs.
fn run_guarded(body: Vec<u8>, path: Option<PathBuf>) -> Output {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(run_with(&body, path.as_deref()));
    });
    receiver
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the command must not hang")
}

#[test]
#[trace("FR-037-AC-3")]
fn tc_266_an_invalid_allowed_signers_file_is_refused_before_git_starts() {
    let fixture = fixture();
    signed_commit(&fixture, "a", "signed by a");
    let marker = fixture.root().join("git-was-started");
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    let script = shim.join("git");
    fs::write(
        &script,
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("shim");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    let oversized = fixture.root().join("oversized");
    fs::write(&oversized, vec![b'#'; 1024 * 1024 + 1]).expect("oversized");
    let not_utf8 = fixture.root().join("not-utf8");
    fs::write(&not_utf8, [0xff, 0xfe, b'\n']).expect("not utf-8");
    let directory = fixture.root().join("a-directory");
    fs::create_dir(&directory).expect("directory");
    let missing = fixture.root().join("missing");
    let fifo = fixture.root().join("a-fifo");
    run_program(
        "mkfifo",
        fixture.root(),
        &[fifo.to_str().expect("utf-8")],
        None,
    );
    for path in [&missing, &directory, &oversized, &not_utf8, &fifo] {
        let mut body = request(&fixture, "HEAD", "commit");
        body["allowed_signers"] = json!(path.display().to_string());
        let output = run_guarded(body.to_string().into_bytes(), Some(shim.clone()));
        assert_eq!(output.status.code(), Some(2), "{path:?}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["protocol"], "engineering-assurance.error/v1");
        assert_eq!(error["capability"], "signature-verify");
        assert_eq!(error["code"], "signature_verify_allowed_signers_invalid");
        assert_ne!(output.stderr, [] as [u8; 0]);
    }
    assert!(!marker.exists(), "an invalid file must not start git");
    let valid = request(&fixture, "HEAD", "commit").to_string();
    run_with(valid.as_bytes(), Some(&shim));
    assert!(marker.exists(), "a valid request must start git");
    // A file of exactly 1 MiB is accepted.
    let limit = fixture.root().join("limit");
    let mut contents = format!("{PRINCIPAL} {}", public_line(&fixture, "a")).into_bytes();
    contents.resize(1024 * 1024, b'\n');
    fs::write(&limit, contents).expect("limit file");
    let mut body = request(&fixture, "HEAD", "commit");
    body["allowed_signers"] = json!(limit.display().to_string());
    assert_eq!(verdict(&body)["status"], "signed_valid");
}

#[test]
#[trace("FR-037-AC-4")]
fn tc_267_unparsable_lines_authorize_nothing_and_the_rest_still_grades() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    set_allowed(&fixture, "this is not an allowed signers line\n");
    let only = status(&fixture, &id, "commit");
    assert_eq!(only["status"], "signed_untrusted");
    assert_eq!(only["signer"]["mapping"], "unmapped");
    set_allowed(
        &fixture,
        &format!(
            "this is not an allowed signers line\n{PRINCIPAL} {}",
            public_line(&fixture, "a")
        ),
    );
    let mixed = status(&fixture, &id, "commit");
    assert_eq!(mixed["status"], "signed_valid");
    assert_eq!(mixed["signer"]["principal"], PRINCIPAL);
}

#[test]
#[trace("FR-037-AC-9")]
fn tc_268_an_expired_entry_is_untrusted_and_unmapped() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    signed_tag(&fixture, "a", "v-expired");
    set_allowed(
        &fixture,
        &format!(
            "{PRINCIPAL} valid-before=\"20200101\" {}",
            public_line(&fixture, "a")
        ),
    );
    for (revision, kind) in [(id.as_str(), "commit"), ("v-expired", "tag")] {
        let verdict = status(&fixture, revision, kind);
        assert_eq!(verdict["status"], "signed_untrusted", "{kind}");
        assert_eq!(verdict["signer"]["mapping"], "unmapped", "{kind}");
        assert!(verdict["signer"].get("principal").is_none(), "{kind}");
    }
}

#[test]
#[trace("FR-037-AC-1", "FR-037-AC-23")]
fn tag_principal_lookup_uses_an_openssh_89_utc_verify_time() {
    if !git_judges_at_claimed_date() {
        return;
    }
    let fixture = fixture();
    plain_commit(&fixture, "base");
    dated_tag(&fixture, "a", "v-utc", 1_738_553_660);
    let bin = path_with(&fixture, "openssh-89-bin", &["git"]);
    openssh89::install(&bin);
    set_allowed(
        &fixture,
        &format!(
            "{PRINCIPAL} valid-after=\"20250203033419\",valid-before=\"20250203033421\" {}",
            public_line(&fixture, "a")
        ),
    );

    let output = run_with_timezone(
        request(&fixture, "v-utc", "tag").to_string().as_bytes(),
        &bin,
        fixture.root(),
        "America/Los_Angeles",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).expect("verdict JSON");
    assert_eq!(result["status"], "signed_valid", "{result}");
    assert_eq!(result["signer"]["principal"], PRINCIPAL, "{result}");
    openssh89::assert_timed_principal_lookup(fixture.root(), "20250203033420");
}

#[test]
#[trace("FR-037-AC-5")]
fn tc_269_trailers_are_read_in_order_from_the_trailer_block_only() {
    let fixture = fixture();
    let one = signed_commit_with(&fixture, "a", &["subject", "Signed-off-meaning: reviewed"]);
    assert_eq!(
        meaning(&status(&fixture, &one, "commit")),
        ("present", vec!["reviewed"])
    );
    let two = signed_commit_with(
        &fixture,
        "a",
        &[
            "subject",
            "Signed-off-meaning: reviewed\nSigned-off-meaning: approved for release",
        ],
    );
    assert_eq!(
        meaning(&status(&fixture, &two, "commit")),
        ("present", vec!["reviewed", "approved for release"])
    );
    let divided = signed_commit_with(
        &fixture,
        "a",
        &["subject", "---", "Signed-off-meaning: after a divider line"],
    );
    assert_eq!(
        meaning(&status(&fixture, &divided, "commit")),
        ("present", vec!["after a divider line"])
    );
    let outside = signed_commit_with(
        &fixture,
        "a",
        &[
            "subject",
            "Signed-off-meaning: not a trailer",
            "closing text",
        ],
    );
    assert_eq!(
        meaning(&status(&fixture, &outside, "commit")),
        ("missing", vec![])
    );
}

#[test]
#[trace("FR-037-AC-6", "FR-037-CON-2")]
fn tc_270_a_missing_trailer_is_missing_and_an_empty_one_is_present() {
    let fixture = fixture();
    let none = signed_commit(&fixture, "a", "no trailer here");
    let verdict = status(&fixture, &none, "commit");
    assert_eq!(meaning(&verdict), ("missing", vec![]));
    assert!(verdict["signed_off_meaning"].get("values").is_none());
    let empty = signed_commit_with(&fixture, "a", &["subject", "Signed-off-meaning:"]);
    assert_eq!(
        meaning(&status(&fixture, &empty, "commit")),
        ("present", vec![""])
    );
}

#[test]
#[trace("FR-037-AC-7")]
fn tc_271_a_bad_and_an_unsigned_commit_report_the_trailer_and_keep_their_status() {
    let fixture = fixture();
    let good = signed_commit_with(&fixture, "a", &["subject", "Signed-off-meaning: reviewed"]);
    let altered = rewrite(&fixture, "commit", &good, |o| {
        o.replace("subject", "subjecu")
    });
    let bad = status(&fixture, &altered, "commit");
    assert_eq!(bad["status"], "signed_bad");
    assert_eq!(meaning(&bad), ("present", vec!["reviewed"]));
    assert!(bad.get("signer").is_none());
    let unsigned = plain_commit_with(&fixture, &["subject", "Signed-off-meaning: authored"]);
    let verdict = status(&fixture, &unsigned, "commit");
    assert_eq!(verdict["status"], "unsigned");
    assert_eq!(meaning(&verdict), ("present", vec!["authored"]));
}

fn plain_commit_with(fixture: &Fixture, messages: &[&str]) -> String {
    let repo = fixture.repo();
    let mut arguments = vec!["commit", "-q", "--allow-empty"];
    for message in messages {
        arguments.extend(["-m", message]);
    }
    git(&repo, None, &arguments);
    git(&repo, None, &["rev-parse", "HEAD"]).trim().to_owned()
}

#[test]
#[trace("FR-037-AC-8")]
fn tc_272_a_signed_tags_trailer_comes_from_the_tag_message() {
    let fixture = fixture();
    signed_commit_with(
        &fixture,
        "a",
        &["subject", "Signed-off-meaning: from commit"],
    );
    signed_tag_with(
        &fixture,
        "a",
        "v-meaning",
        "release\n\nSigned-off-meaning: from tag",
    );
    let tag = status(&fixture, "v-meaning", "tag");
    assert_eq!(tag["status"], "signed_valid");
    assert_eq!(meaning(&tag), ("present", vec!["from tag"]));
    signed_tag_with(&fixture, "a", "v-no-meaning", "release");
    assert_eq!(
        meaning(&status(&fixture, "v-no-meaning", "tag")),
        ("missing", vec![])
    );
}

#[test]
#[trace("FR-037-AC-6", "FR-037-CON-2")]
fn tc_276_repository_trailer_config_cannot_inject_or_hide_the_trailer() {
    let fixture = fixture();
    let repo = fixture.repo();
    let injected = signed_commit_with(&fixture, "a", &["subject", "Fake: injected"]);
    let real = signed_commit_with(&fixture, "a", &["subject", "Signed-off-meaning: real"]);
    git(
        &repo,
        None,
        &["config", "trailer.fake.key", "Signed-off-meaning"],
    );
    git(&repo, None, &["config", "core.commentChar", "S"]);
    assert_eq!(
        meaning(&status(&fixture, &injected, "commit")),
        ("missing", vec![])
    );
    assert_eq!(
        meaning(&status(&fixture, &real, "commit")),
        ("present", vec!["real"])
    );
}

#[test]
#[trace("FR-037-AC-6", "FR-037-CON-2")]
fn tc_277_a_temp_dir_inside_the_verified_repository_cannot_inject_the_trailer() {
    let fixture = fixture();
    let repo = fixture.repo();
    let injected = signed_commit_with(&fixture, "a", &["subject", "fake: injected"]);
    git(
        &repo,
        None,
        &["config", "trailer.fake.key", "Signed-off-meaning"],
    );
    let inside = repo.join("scratch");
    fs::create_dir(&inside).expect("scratch dir");
    let body = request(&fixture, &injected, "commit");
    let output = run_with_temp(body.to_string().as_bytes(), None, Some(&inside));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let verdict: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(verdict["status"], "signed_valid");
    assert_eq!(meaning(&verdict), ("missing", vec![]));
}

#[test]
#[trace("FR-037-AC-10")]
fn trailer_keys_return_every_value_in_order_and_preserve_request_spelling() {
    let fixture = fixture();
    let revision = signed_commit_with(
        &fixture,
        "a",
        &["subject\n\nFormal-rule: qsl:a.native::P1\nFormal-rule: qsl:a.native::P2"],
    );
    let verdict = status_with_trailer_keys(&fixture, &revision, "commit", json!(["Formal-rule"]));
    assert_eq!(verdict["status"], "signed_valid");
    assert_eq!(
        verdict["trailers"],
        json!({"Formal-rule": ["qsl:a.native::P1", "qsl:a.native::P2"]})
    );
    let lowercase = status_with_trailer_keys(&fixture, &revision, "commit", json!(["formal-rule"]));
    assert_eq!(
        lowercase["trailers"],
        json!({"formal-rule": ["qsl:a.native::P1", "qsl:a.native::P2"]})
    );
}

#[test]
#[trace("FR-037-AC-11", "FR-037-AC-12", "FR-037-AC-16")]
fn requested_trailers_ignore_repository_aliases_and_parse_only_the_trailer_block() {
    let fixture = fixture();
    let repo = fixture.repo();
    let alias = signed_commit_with(&fixture, "a", &["subject", "fr: injected", "sm: injected"]);
    git(&repo, None, &["config", "trailer.fr.key", "Formal-rule"]);
    git(
        &repo,
        None,
        &["config", "trailer.sm.key", "Signed-off-meaning"],
    );
    git(
        &repo,
        None,
        &["config", "trailer.fr.command", "printf injected"],
    );
    git(
        &repo,
        None,
        &["config", "trailer.formal-rule.command", "printf injected"],
    );
    let alias_result = status_with_trailer_keys(&fixture, &alias, "commit", json!(["Formal-rule"]));
    assert_eq!(alias_result["trailers"], json!({"Formal-rule": []}));
    assert_eq!(meaning(&alias_result), ("missing", vec![]));

    let separated = signed_commit_with(
        &fixture,
        "a",
        &[
            "subject",
            "body text",
            "---",
            "Formal-rule: qsl:a.native::P1",
        ],
    );
    let separated_result =
        status_with_trailer_keys(&fixture, &separated, "commit", json!(["Formal-rule"]));
    assert_eq!(
        separated_result["trailers"],
        json!({"Formal-rule": ["qsl:a.native::P1"]})
    );

    let body_only = signed_commit_with(
        &fixture,
        "a",
        &["subject", "Formal-rule: body-only", "more body text"],
    );
    let body_result =
        status_with_trailer_keys(&fixture, &body_only, "commit", json!(["Formal-rule"]));
    assert_eq!(body_result["trailers"], json!({"Formal-rule": []}));
}

#[test]
#[trace("FR-037-AC-13", "FR-037-AC-15")]
fn trailer_results_are_omitted_without_a_readable_message_and_do_not_change_status() {
    let fixture = fixture();
    let unsigned = plain_commit_with(&fixture, &["subject", "Formal-rule: qsl:a.native::P1"]);
    let unsigned_result =
        status_with_trailer_keys(&fixture, &unsigned, "commit", json!(["Formal-rule"]));
    assert_eq!(unsigned_result["status"], "unsigned");
    assert_eq!(
        unsigned_result["trailers"],
        json!({"Formal-rule": ["qsl:a.native::P1"]})
    );

    let signed = signed_commit_with(&fixture, "a", &["subject", "Formal-rule: qsl:a.native::P2"]);
    let bad = rewrite(&fixture, "commit", &signed, |object| {
        object.replace("subject", "changed subject")
    });
    let bad_result = status_with_trailer_keys(&fixture, &bad, "commit", json!(["Formal-rule"]));
    assert_eq!(bad_result["status"], "signed_bad");
    assert_eq!(
        bad_result["trailers"],
        json!({"Formal-rule": ["qsl:a.native::P2"]})
    );

    let no_keys = status(&fixture, &unsigned, "commit");
    assert!(no_keys.get("trailers").is_none());
    let empty_keys = status_with_trailer_keys(&fixture, &unsigned, "commit", json!([]));
    assert!(empty_keys.get("trailers").is_none());

    git(&fixture.repo(), None, &["tag", "v-light-rule"]);
    let lightweight =
        status_with_trailer_keys(&fixture, "v-light-rule", "tag", json!(["Formal-rule"]));
    assert_eq!(lightweight["status"], "unsigned");
    assert!(lightweight.get("trailers").is_none());

    let nul_base = signed_commit_with(&fixture, "a", &["subject", "Formal-rule: hidden-by-nul"]);
    let nul_message = rewrite(&fixture, "commit", &nul_base, |object| {
        object.replace("subject", "subject\0with-nul")
    });
    let nul_result =
        status_with_trailer_keys(&fixture, &nul_message, "commit", json!(["Formal-rule"]));
    assert!(nul_result.get("trailers").is_none());

    signed_tag_with(
        &fixture,
        "a",
        "v-rule",
        "release\n\nFormal-rule: qsl:a.native::P3",
    );
    let tag = status_with_trailer_keys(&fixture, "v-rule", "tag", json!(["Formal-rule"]));
    assert_eq!(tag["status"], "signed_valid");
    assert_eq!(
        tag["trailers"],
        json!({"Formal-rule": ["qsl:a.native::P3"]})
    );
}

#[test]
#[trace("FR-037-AC-14", "FR-037-AC-17", "FR-037-AC-18")]
fn trailer_key_requests_are_validated_before_git_and_before_allowed_signers() {
    let fixture = fixture();
    let marker = fixture.root().join("git-was-started");
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    let script = shim.join("git");
    fs::write(
        &script,
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("shim");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");

    let mut invalid = vec![
        json!("Formal-rule"),
        json!({"key":"Formal-rule"}),
        json!([1]),
        json!([""]),
        json!(["A".repeat(65)]),
        json!(["1Key"]),
        json!(["-Key"]),
        json!(["Key With Space"]),
        json!(["Key:Colon"]),
        json!(["Key_Underscore"]),
        json!(["Étiquette"]),
        json!(["Formal-rule", "formal-RULE"]),
        json!([
            "Formal-rule",
            "Rule-1",
            "Rule-2",
            "Rule-3",
            "Rule-4",
            "Rule-5",
            "Rule-6",
            "Rule-7",
            "Rule-8",
            "Rule-9",
            "Rule-10",
            "Rule-11",
            "Rule-12",
            "Rule-13",
            "Rule-14",
            "Rule-15",
            "Rule-16"
        ]),
    ];
    invalid.push(Value::Null);
    for keys in invalid {
        let mut body = request(&fixture, "HEAD", "commit");
        body["trailer_keys"] = keys;
        let output = run_with(body.to_string().as_bytes(), Some(&shim));
        assert_eq!(output.status.code(), Some(2), "{body}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["code"], "signature_verify_trailer_keys_invalid");
    }
    assert!(!marker.exists(), "invalid trailer keys must not start git");
    let valid = request(&fixture, "HEAD", "commit").to_string();
    run_with(valid.as_bytes(), Some(&shim));
    assert!(marker.exists(), "a valid request must start git");

    let revision = signed_commit(&fixture, "a", "valid keys");
    let long = format!("A{}", "b".repeat(63));
    let requested = vec![
        long.clone(),
        "Key0".to_owned(),
        "Key1".to_owned(),
        "Key2".to_owned(),
        "Key3".to_owned(),
        "Key4".to_owned(),
        "Key5".to_owned(),
        "Key6".to_owned(),
        "Key7".to_owned(),
        "Key8".to_owned(),
        "Key9".to_owned(),
        "Key10".to_owned(),
        "Key11".to_owned(),
        "Key12".to_owned(),
        "Key13".to_owned(),
        "Key14".to_owned(),
    ];
    let valid = status_with_trailer_keys(&fixture, &revision, "commit", json!(requested));
    let actual = valid["trailers"].as_object().expect("trailers");
    let mut expected_keys = requested;
    let mut actual_keys: Vec<String> = actual.keys().cloned().collect();
    expected_keys.sort();
    actual_keys.sort();
    assert_eq!(actual_keys, expected_keys);
    assert_eq!(actual.get(&long), Some(&json!([])));

    let mut both_invalid = request(&fixture, "HEAD", "commit");
    both_invalid["trailer_keys"] = json!(["1bad"]);
    both_invalid["allowed_signers"] = json!(fixture.root().join("missing").display().to_string());
    let output = run_with(both_invalid.to_string().as_bytes(), Some(&shim));
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "signature_verify_trailer_keys_invalid");

    let mut valid_missing_allowed = request(&fixture, "HEAD", "commit");
    valid_missing_allowed["trailer_keys"] = json!(["Formal-rule"]);
    valid_missing_allowed["allowed_signers"] =
        json!(fixture.root().join("missing").display().to_string());
    let output = run_with(valid_missing_allowed.to_string().as_bytes(), None);
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "signature_verify_allowed_signers_invalid");
}

// ---------------------------------------------------------------------------
// FR-084: the gesture a signature evidences.
// ---------------------------------------------------------------------------

/// A stand-in `ssh-keygen` that runs the real one and, for the `-vv` verify run
/// only, records the signature file it was given and then prints what the real
/// one prints for a security-key signature, as scripted in the `mode` file: a
/// flags byte in hex prints the full `debug2` line (with a carriage return and a
/// line feed), `none` prints nothing more, `fail` exits 1.
const SECURITY_KEY_STAND_IN: &str = r#"#!/bin/sh
d=${0%/*}
vv=0
sig=
prev=
for a in "$@"; do
  [ "$a" = "-vv" ] && vv=1
  [ "$prev" = "-s" ] && sig=$a
  prev=$a
done
REAL "$@"
rc=$?
if [ "$vv" = 1 ]; then
  echo "$*" >> "$d/vv_calls"
  /bin/cp "$sig" "$d/sig_seen"
  read -r mode < "$d/mode"
  case "$mode" in
    none) ;;
    fail) exit 1 ;;
    *) printf 'debug2: sig_verify: signature details: counter = 3, flags = 0x%s\r\n' "$mode" >&2 ;;
  esac
fi
exit "$rc"
"#;

/// A `PATH` directory holding git and the security-key stand-in, scripted with
/// `mode`.
fn security_key_path(fixture: &Fixture, mode: &str) -> PathBuf {
    let directory = path_with(fixture, "sk-bin", &["git"]);
    let real = env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("ssh-keygen"))
        .find(|candidate| candidate.is_file())
        .expect("real ssh-keygen on PATH");
    let script = directory.join("ssh-keygen");
    fs::write(
        &script,
        SECURITY_KEY_STAND_IN.replace("REAL", &real.display().to_string()),
    )
    .expect("stand-in");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    fs::write(directory.join("mode"), format!("{mode}\n")).expect("mode file");
    directory
}

fn gesture_of(fixture: &Fixture, revision: &str, kind: &str, path: Option<&Path>) -> Value {
    verdict_with(&request(fixture, revision, kind), path)
}

#[test]
#[trace("FR-084-AC-1")]
fn a_software_key_tag_is_signed_valid_with_no_evidenced_gesture() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    signed_tag(&fixture, "a", "v1");
    let result = status(&fixture, "v1", "tag");
    assert_eq!(result["status"], "signed_valid", "{result}");
    assert_eq!(result["gesture"], json!({"evidenced": "none"}));
}

#[test]
#[trace("FR-084-AC-2", "FR-084-AC-3", "FR-084-AC-4", "FR-097-AC-14")]
fn the_evidenced_gesture_is_read_from_the_flags_of_the_signature_run() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    signed_tag(&fixture, "a", "v1");
    for (mode, expected) in [
        ("05", "device_touch_and_pin"),
        ("01", "device_touch"),
        ("00", "none"),
        ("04", "none"),
        ("none", "none"),
        ("fail", "none"),
    ] {
        let path = security_key_path(&fixture, mode);
        let result = gesture_of(&fixture, "v1", "tag", Some(&path));
        // A failed signature run reports no key, so nothing can be graded.
        if mode == "fail" {
            assert_eq!(result["status"], "unverifiable", "{result}");
            assert_eq!(result["reason"], "key_type_unobserved");
        } else {
            assert_eq!(result["status"], "signed_valid", "{mode}: {result}");
        }
        assert_eq!(result["gesture"], json!({"evidenced": expected}), "{mode}");
        fs::remove_dir_all(&path).expect("remove stand-in bin");
    }
}

/// Commits the allowed-signers file at `trust/allowed` and tags it `pin`.
fn pin_allowed(fixture: &Fixture) {
    let repo = fixture.repo();
    fs::create_dir_all(repo.join("trust")).expect("trust dir");
    fs::copy(fixture.allowed(), repo.join("trust/allowed")).expect("copy");
    git(&repo, None, &["add", "trust/allowed"]);
    git(&repo, None, &["commit", "-q", "-m", "mapping in force"]);
    git(&repo, None, &["tag", "pin"]);
}

fn committed_request(fixture: &Fixture, revision: &str, kind: &str, source: &str) -> Value {
    let mut body = request(fixture, revision, kind);
    body["allowed_signers"] = json!(source);
    body
}

fn error_code(output: &Output) -> String {
    let value: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    value["code"].as_str().expect("code").to_owned()
}

#[test]
#[trace("FR-037-AC-24", "FR-036-AC-3")]
fn a_committed_allowed_signers_source_decides_over_the_working_tree() {
    let fixture = fixture();
    set_allowed(
        &fixture,
        &format!("{PRINCIPAL} {}", public_line(&fixture, "a")),
    );
    pin_allowed(&fixture);
    let id = signed_commit(&fixture, "a", "signed by a");
    signed_tag(&fixture, "a", "v-valid");
    // The working-tree copy now names a different key; the committed one rules.
    fs::write(
        fixture.repo().join("trust/allowed"),
        format!("{PRINCIPAL} {}", public_line(&fixture, "b")),
    )
    .expect("edit working tree");
    for (revision, kind) in [(id.as_str(), "commit"), ("v-valid", "tag")] {
        let body = committed_request(&fixture, revision, kind, "pin:trust/allowed");
        let committed = verdict(&body);
        assert_eq!(committed["status"], "signed_valid", "{kind}: {committed}");
        assert_eq!(committed["signer"]["principal"], PRINCIPAL, "{kind}");
    }
}

#[test]
#[trace("FR-084-AC-6")]
fn only_a_signed_valid_verdict_carries_a_gesture() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    let path = security_key_path(&fixture, "05");
    signed_tag(&fixture, "b", "untrusted");
    signed_tag(&fixture, "a", "good");
    let bad = rewrite(&fixture, "tag", "good", |object| {
        object.replace("tag message", "altered message")
    });
    git(
        &fixture.repo(),
        None,
        &["tag", "-a", "-m", "plain", "unsigned"],
    );
    for (revision, expected) in [
        ("untrusted", "signed_untrusted"),
        (bad.as_str(), "signed_bad"),
        ("unsigned", "unsigned"),
        ("no-such-tag", "unverifiable"),
    ] {
        let result = gesture_of(&fixture, revision, "tag", Some(&path));
        assert_eq!(result["status"], expected, "{result}");
        assert!(result.get("gesture").is_none(), "{expected}: {result}");
    }
}

#[test]
#[trace("FR-084-AC-7")]
fn a_signing_gesture_trailer_in_the_message_is_not_evidence() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    signed_tag_with(
        &fixture,
        "a",
        "v1",
        "release\n\nSigning-Gesture: device_touch",
    );
    let result = status(&fixture, "v1", "tag");
    assert_eq!(result["status"], "signed_valid", "{result}");
    assert_eq!(result["gesture"], json!({"evidenced": "none"}));
}

#[test]
#[trace("FR-084-AC-5")]
fn a_signed_commit_reports_none_whatever_the_key_shows() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed");
    let path = security_key_path(&fixture, "05");
    let result = gesture_of(&fixture, &id, "commit", Some(&path));
    assert_eq!(result["status"], "signed_valid", "{result}");
    assert_eq!(result["gesture"], json!({"evidenced": "none"}));
    assert!(
        !path.join("vv_calls").exists(),
        "no flags run is made for a commit"
    );
}

/// The verdict without `grading.evaluated_at`, each run's own clock second.
fn without_instant(mut verdict: Value) -> Value {
    let removed = verdict["grading"]
        .as_object_mut()
        .and_then(|grading| grading.remove("evaluated_at"));
    assert!(removed.is_some(), "graded verdict: {verdict}");
    verdict
}

#[test]
#[trace("FR-084-AC-9")]
fn gesture_is_the_only_member_added_to_a_signed_valid_result() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    signed_tag(&fixture, "a", "v1");
    let mut touched = without_instant(gesture_of(
        &fixture,
        "v1",
        "tag",
        Some(&security_key_path(&fixture, "01")),
    ));
    assert_eq!(touched["gesture"], json!({"evidenced": "device_touch"}));
    let mut plain = without_instant(status(&fixture, "v1", "tag"));
    assert_eq!(touched["status"], "signed_valid");
    let members = |value: &Value| -> Vec<String> {
        let mut names: Vec<String> = value.as_object().expect("object").keys().cloned().collect();
        names.sort();
        names
    };
    assert_eq!(members(&touched), members(&plain));
    touched.as_object_mut().expect("object").remove("gesture");
    plain.as_object_mut().expect("object").remove("gesture");
    // Each invocation's host-clock timestamp is validated by verdict_with.
    touched
        .as_object_mut()
        .expect("object")
        .remove("generated_at");
    plain
        .as_object_mut()
        .expect("object")
        .remove("generated_at");
    assert_eq!(touched, plain);
    assert_eq!(
        touched["protocol"],
        "engineering-assurance.signature-verify-result/v1"
    );
    let expected: Vec<&str> = vec![
        "identity_registry_commit",
        "kind",
        "protocol",
        "signature_kind",
        "signed_off_meaning",
        "signer",
        "status",
        "verified_commit_id",
    ];
    let present: Vec<String> = members(&touched)
        .into_iter()
        .filter(|name| expected.contains(&name.as_str()))
        .collect();
    assert!(present.iter().all(|name| name != "gesture"), "{present:?}");
}

#[test]
#[trace("FR-084-AC-10")]
fn the_run_gets_the_tag_signature_block_byte_for_byte() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    signed_tag(&fixture, "a", "v1");
    let path = security_key_path(&fixture, "01");
    let result = gesture_of(&fixture, "v1", "tag", Some(&path));
    assert_eq!(result["gesture"], json!({"evidenced": "device_touch"}));
    let object = run_program("git", &fixture.repo(), &["cat-file", "tag", "v1"], None);
    let begin = b"-----BEGIN SSH SIGNATURE-----";
    let start = object
        .windows(begin.len())
        .position(|window| window == begin)
        .expect("armored block in the tag object");
    let seen = fs::read(path.join("sig_seen")).expect("signature the stand-in was given");
    assert_eq!(seen, &object[start..]);
    let calls = fs::read_to_string(path.join("vv_calls")).expect("calls");
    assert_eq!(calls.lines().count(), 1, "{calls}");
    let line = calls.trim_end();
    assert!(line.starts_with("-Y verify -vv -O verify-time="), "{line}");
    assert!(
        line.contains(" -O verify-time=") && line.contains(" -I signer@example.invalid -n git -s "),
        "{line}"
    );
}

#[test]
#[trace("FR-037-AC-24")]
fn a_refused_allowed_signers_source_starts_no_verifier() {
    let fixture = fixture();
    set_allowed(
        &fixture,
        &format!("{PRINCIPAL} {}", public_line(&fixture, "a")),
    );
    pin_allowed(&fixture);
    let repo = fixture.repo();
    fs::write(repo.join("big"), vec![b'#'; 1024 * 1024 + 1]).expect("big");
    git(&repo, None, &["add", "big"]);
    git(&repo, None, &["commit", "-q", "-m", "oversized"]);
    let id = signed_commit(&fixture, "a", "signed by a");
    signed_tag(&fixture, "a", "v-valid");

    // A recording `ssh-keygen` and `gitsign` that mark any start; git is real.
    let bin = path_with(&fixture, "marking-bin", &["git"]);
    let marker = fixture.root().join("verifier-started");
    for program in ["ssh-keygen", "gitsign"] {
        let script = bin.join(program);
        fs::write(
            &script,
            format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
        )
        .expect("marker");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    for source in [
        "missing-revision:trust/allowed",
        "pin:trust/absent",
        "pin:big",
        "pin:trust",
    ] {
        let body = committed_request(&fixture, &id, "commit", source);
        let output = run_with(body.to_string().as_bytes(), Some(&bin));
        assert_eq!(output.status.code(), Some(2), "{source}: {output:?}");
        assert_eq!(
            error_code(&output),
            "signature_verify_allowed_signers_invalid",
            "{source}"
        );
    }
    for source in ["relative/allowed", "pin:/abs", "pin:trust/../allowed", ":x"] {
        let body = committed_request(&fixture, "v-valid", "tag", source);
        let output = run_with(body.to_string().as_bytes(), Some(&bin));
        assert_eq!(output.status.code(), Some(2), "{source}: {output:?}");
        assert_eq!(
            error_code(&output),
            "signature_verify_request_invalid",
            "{source}"
        );
    }
    assert!(!marker.exists(), "a refused source started a verifier");
    let valid = committed_request(&fixture, "v-valid", "tag", "pin:trust/allowed").to_string();
    run_with(valid.as_bytes(), Some(&bin));
    assert!(marker.exists(), "a usable source must start a verifier");
}

#[test]
#[trace("FR-037-AC-24")]
fn a_git_that_cannot_answer_for_a_committed_source_is_unverifiable() {
    let fixture = fixture();
    let plain = fixture.root().join("plain");
    fs::create_dir(&plain).expect("plain directory");
    let mut body = committed_request(&fixture, "HEAD", "commit", "pin:trust/allowed");
    body["repository"] = json!(plain.display().to_string());
    let unverifiable = verdict(&body);
    assert_eq!(unverifiable["status"], "unverifiable", "{unverifiable}");
    assert_eq!(unverifiable["reason"], "repository_unavailable");
    assert!(unverifiable.get("allowed_signers_sha256").is_none());
}

#[test]
#[trace("FR-037-AC-23")]
fn git_2_35_judges_a_backdated_tag_at_the_claimed_date() {
    if !git_judges_at_claimed_date() {
        return;
    }
    let fixture = fixture();
    // An annotated tag always names the current commit; this fixture otherwise
    // has only an index and an unborn `main` branch.
    plain_commit(&fixture, "backdated tag target");
    set_allowed(
        &fixture,
        &format!(
            "{PRINCIPAL} valid-before=\"20200101\" {}",
            public_line(&fixture, "a")
        ),
    );
    let public = fixture.public("a");
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "gpg.format=ssh",
            "-c",
            &format!("user.signingkey={}", public.display()),
            "tag",
            "-s",
            "-m",
            "backdated",
            "v-backdated",
        ])
        .current_dir(fixture.repo())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_DATE", "2019-06-01T12:00:00+0000")
        .env_remove("GIT_DIR")
        .output()
        .expect("git tag");
    assert!(output.status.success(), "{output:?}");
    let backdated = status(&fixture, "v-backdated", "tag");
    assert_eq!(backdated["status"], "signed_valid", "{backdated}");
}

fn enrollment_path(fixture: &Fixture) -> PathBuf {
    fixture.root().join("allowed_signers.enrollment.json")
}

/// The principal each fixture key is enrolled for.
fn enrolled_principal(key: &str) -> &'static str {
    if key == "a" {
        "signer@example.invalid"
    } else {
        "other@example.invalid"
    }
}

/// A version 2 enrollment of the software ed25519 fixture keys. A class that
/// requires a companion gets one with a fictional fingerprint.
fn enrollment_document(fixture: &Fixture, entries: &[(&str, &str)]) -> Value {
    use engineering_assurance::signature_verify::{
        AUTHENTICATOR_ENROLLMENT_PROTOCOL, AuthenticatorClass, AuthenticatorEnrollment,
        AuthenticatorEnrollmentEntry, KeyRole, KeyType,
    };
    let bytes = fs::read(fixture.allowed()).expect("signers");
    let mut enrolled = Vec::new();
    for (key, class) in entries {
        let class = serde_json::from_value::<AuthenticatorClass>(json!(class)).expect("class");
        let primary = AuthenticatorEnrollmentEntry {
            principal: enrolled_principal(key).into(),
            role: KeyRole::Primary,
            key_type: KeyType::Ed25519,
            key_fingerprint: fixture.fingerprint(key),
            authenticator_class: class,
        };
        if matches!(
            class,
            AuthenticatorClass::MacosSeBiometric | AuthenticatorClass::WindowsHelloTpm
        ) {
            enrolled.push(AuthenticatorEnrollmentEntry {
                role: KeyRole::Companion,
                key_type: KeyType::Mldsa44Ed25519,
                key_fingerprint: format!("SHA256:{}A", key.to_uppercase().repeat(42)),
                authenticator_class: AuthenticatorClass::Software,
                ..primary.clone()
            });
        }
        enrolled.push(primary);
    }
    let document = AuthenticatorEnrollment {
        protocol: AUTHENTICATOR_ENROLLMENT_PROTOCOL.into(),
        allowed_signers_sha256: format!(
            "sha256:{}",
            sigstore_verify::crypto::sha256(&bytes).to_hex()
        ),
        entries: enrolled,
    };
    serde_json::to_value(document).expect("enrollment")
}

#[test]
#[trace("FR-095-AC-1", "FR-095-AC-2", "FR-097-AC-16")]
fn enrollment_classes_follow_the_actual_key() {
    let fixture = fixture();
    let public_b = fs::read_to_string(fixture.public("b")).expect("b");
    let mut allowed = fs::read_to_string(fixture.allowed()).expect("allowed");
    allowed.push_str("other@example.invalid ");
    allowed.push_str(&public_b);
    fs::write(fixture.allowed(), allowed).expect("both keys");
    let commit = signed_commit(&fixture, "a", "signed");
    signed_tag(&fixture, "a", "a-tag");
    signed_tag(&fixture, "b", "b-tag");
    for class in [
        "yubikey_fido2",
        "macos_se_biometric",
        "windows_hello_tpm",
        "software",
    ] {
        let enrollment = enrollment_document(&fixture, &[("a", class), ("b", "software")]);
        fs::write(enrollment_path(&fixture), enrollment.to_string()).expect("metadata");
        for (revision, kind, key, expected) in [
            (&*commit, "commit", "a", class),
            ("a-tag", "tag", "a", class),
            ("b-tag", "tag", "b", "software"),
        ] {
            let result = status(&fixture, revision, kind);
            // These classes enroll a companion, which a tag must also be
            // signed by.
            let companion = matches!(expected, "macos_se_biometric" | "windows_hello_tpm");
            if kind == "tag" && companion {
                assert_eq!(result["status"], "second_signature_missing", "{result}");
                assert!(result.get("gesture").is_none(), "{result}");
                assert!(result.get("authenticator").is_none(), "{result}");
                continue;
            }
            assert_eq!(result["status"], "signed_valid", "{result}");
            assert_eq!(result["gesture"], json!({"evidenced":"none"}));
            assert_eq!(result["authenticator"]["declared"], expected, "{result}");
            assert_eq!(result["authenticator"]["role"], "primary");
            assert_eq!(result["authenticator"]["key_type"], "ed25519");
            assert_eq!(
                result["authenticator"]["key_fingerprint"],
                fixture.fingerprint(key)
            );
            assert!(result["authenticator"].get("enrollment_commit").is_none());
            assert!(result["authenticator"].get("evidenced").is_none());
            if kind == "tag" {
                assert!(result.get("key_fingerprint").is_none());
            }
        }
    }
    fs::write(
        enrollment_path(&fixture),
        enrollment_document(&fixture, &[("b", "software")]).to_string(),
    )
    .expect("other key");
    assert!(
        status(&fixture, "a-tag", "tag")
            .get("authenticator")
            .is_none()
    );
    fs::remove_file(enrollment_path(&fixture)).expect("remove");
    assert!(
        status(&fixture, "b-tag", "tag")
            .get("authenticator")
            .is_none()
    );
}

#[test]
#[trace("FR-095-AC-2")]
fn enrollment_is_omitted_for_all_unaccepted_signature_states() {
    let fixture = fixture();
    let unsigned = plain_commit(&fixture, "plain");
    let good = signed_commit(&fixture, "a", "original message");
    let bad = rewrite(&fixture, "commit", &good, |object| {
        object.replace("original message", "tampered message")
    });
    let untrusted = signed_commit(&fixture, "b", "untrusted");
    let document = enrollment_document(&fixture, &[("a", "software"), ("b", "yubikey_fido2")]);
    fs::write(enrollment_path(&fixture), document.to_string()).expect("metadata");
    for (revision, expected) in [
        (&*unsigned, "unsigned"),
        (&*bad, "signed_bad"),
        (&*untrusted, "signed_untrusted"),
        ("absent", "unverifiable"),
    ] {
        let result = status(&fixture, revision, "commit");
        assert_eq!(result["status"], expected, "{result}");
        assert!(result.get("authenticator").is_none());
    }
}

#[test]
#[trace("FR-095-AC-3")]
#[allow(clippy::too_many_lines, reason = "one table of refused documents")]
fn enrollment_invalid_present_documents_refuse_before_verification() {
    let fixture = fixture();
    signed_commit(&fixture, "a", "signed");
    let good = enrollment_document(&fixture, &[("a", "software")]);
    let mut documents = vec![json!([]), json!({})];
    for (key, value) in [
        ("protocol", json!("wrong")),
        ("extra", json!(true)),
        (
            "allowed_signers_sha256",
            json!(format!("sha256:{}", "0".repeat(64))),
        ),
        ("entries", json!("wrong")),
    ] {
        let mut document = good.clone();
        document[key] = value;
        documents.push(document);
    }
    for (key, value) in [
        ("key_fingerprint", json!("SHA256:short")),
        ("authenticator_class", json!("biometric")),
        ("extra", json!(true)),
        ("authenticator_class", json!(3)),
        ("principal", json!("")),
        ("role", json!("backup")),
        ("key_type", json!("ssh-ed25519")),
        ("key_type", json!("rsa")),
        ("key_type", json!("dsa")),
        // No primary for the principal.
        ("role", json!("companion")),
        // A hardware class with no companion.
        ("authenticator_class", json!("macos_se_biometric")),
        ("authenticator_class", json!("windows_hello_tpm")),
    ] {
        let mut document = good.clone();
        document["entries"][0][key] = value;
        documents.push(document);
    }
    for member in ["principal", "role", "key_type"] {
        let mut document = good.clone();
        document["entries"][0]
            .as_object_mut()
            .expect("entry")
            .remove(member);
        documents.push(document);
    }
    let paired = enrollment_document(&fixture, &[("a", "macos_se_biometric")]);
    // A companion that is not of the companion key type.
    let mut companion_type = paired.clone();
    companion_type["entries"][0]["key_type"] = json!("ed25519");
    documents.push(companion_type);
    // Two companions, then two primaries, for one principal.
    for position in [0, 1] {
        let mut second = paired["entries"][position].clone();
        second["key_fingerprint"] = json!(format!("SHA256:{}A", "Z".repeat(42)));
        let mut document = paired.clone();
        document["entries"]
            .as_array_mut()
            .expect("entries")
            .push(second);
        documents.push(document);
    }
    let mut empty = good.clone();
    empty["entries"] = json!([]);
    documents.push(empty);
    let mut version_one = good.clone();
    version_one["protocol"] = json!("engineering-assurance.authenticator-enrollment/v1");
    version_one["entries"] = json!([{
        "key_fingerprint": good["entries"][0]["key_fingerprint"],
        "authenticator_class": "software",
    }]);
    documents.push(version_one);
    let mut duplicate = good.clone();
    duplicate["entries"] = json!([good["entries"][0], good["entries"][0]]);
    documents.push(duplicate);
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let unique_entries: Vec<Value> = (0_usize..4097)
        .map(|index| {
            let fingerprint = format!(
                "SHA256:{}{}{}{}A",
                "A".repeat(39),
                char::from(alphabet[index / 4096]),
                char::from(alphabet[index / 64 % 64]),
                char::from(alphabet[index % 64])
            );
            json!({
                "principal": format!("signer-{index}@example.invalid"),
                "role": "primary",
                "key_type": "ed25519",
                "key_fingerprint": fingerprint,
                "authenticator_class": "software",
            })
        })
        .collect();
    let mut many = good.clone();
    many["entries"] = json!(unique_entries);
    documents.push(many);
    let marker = fixture.root().join("verifier-started");
    let bin = fixture.root().join("enrollment-shim");
    fs::create_dir(&bin).expect("bin");
    fs::write(bin.join("git"), format!("#!/bin/sh\ncase \"$*\" in *verify-commit*|*verify-tag*) /usr/bin/touch '{}' ;; esac\nexec /usr/bin/git \"$@\"\n", marker.display())).expect("shim");
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    for document in documents {
        fs::write(enrollment_path(&fixture), document.to_string()).expect("metadata");
        let output = run_with(
            request(&fixture, "HEAD", "commit").to_string().as_bytes(),
            Some(&bin),
        );
        assert_eq!(output.status.code(), Some(2), "{document}: {output:?}");
        assert_eq!(
            error_code(&output),
            "signature_verify_allowed_signers_invalid"
        );
    }
    let mut oversized = serde_json::to_vec(&good).expect("valid JSON");
    oversized.resize(1024 * 1024 + 1, b' ');
    for bytes in [oversized, vec![0xff], b"{".to_vec()] {
        fs::write(enrollment_path(&fixture), bytes).expect("invalid bytes");
        let output = run_with(
            request(&fixture, "HEAD", "commit").to_string().as_bytes(),
            Some(&bin),
        );
        assert_eq!(output.status.code(), Some(2));
    }
    fs::remove_file(enrollment_path(&fixture)).expect("remove");
    fs::create_dir(enrollment_path(&fixture)).expect("directory");
    let output = run_with(
        request(&fixture, "HEAD", "commit").to_string().as_bytes(),
        Some(&bin),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(!marker.exists());
}

#[test]
#[trace("FR-095-AC-3")]
fn enrollment_absolute_symlink_to_regular_file_refuses_before_verification() {
    let fixture = fixture();
    signed_commit(&fixture, "a", "signed");
    let target = fixture.root().join("external-enrollment.json");
    let document = enrollment_document(&fixture, &[("a", "software")]);
    fs::write(&target, document.to_string()).expect("external metadata");
    symlink(&target, enrollment_path(&fixture)).expect("absolute enrollment symlink");

    let marker = fixture.root().join("verifier-started");
    let bin = fixture.root().join("enrollment-symlink-shim");
    fs::create_dir(&bin).expect("bin");
    fs::write(
        bin.join("git"),
        format!(
            "#!/bin/sh\ncase \"$*\" in *verify-commit*|*verify-tag*) /usr/bin/touch '{}' ;; esac\nexec /usr/bin/git \"$@\"\n",
            marker.display()
        ),
    )
    .expect("git shim");
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");

    let output = run_with(
        request(&fixture, "HEAD", "commit").to_string().as_bytes(),
        Some(&bin),
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(
        error_code(&output),
        "signature_verify_allowed_signers_invalid"
    );
    assert!(!marker.exists(), "verification started before refusal");
}

#[test]
#[trace("FR-095-AC-4")]
fn enrollment_committed_pair_ignores_worktree_and_uses_one_revision() {
    let fixture = fixture();
    let commit = signed_commit(&fixture, "a", "signed");
    signed_tag(&fixture, "a", "signed-tag");
    let trust = fixture.repo().join("trust");
    fs::create_dir(&trust).expect("trust");
    fs::copy(fixture.allowed(), trust.join("allowed")).expect("signers");
    let document = enrollment_document(&fixture, &[("a", "yubikey_fido2")]).to_string();
    fs::write(trust.join("allowed.enrollment.json"), &document).expect("metadata");
    git(&fixture.repo(), None, &["add", "trust"]);
    git(&fixture.repo(), None, &["commit", "-qm", "trust"]);
    let pin = git(&fixture.repo(), None, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    git(&fixture.repo(), None, &["tag", "trust-pin"]);
    fs::write(trust.join("allowed.enrollment.json"), "malformed").expect("worktree changed");
    for (revision, kind) in [(&*commit, "commit"), ("signed-tag", "tag")] {
        let result = verdict(&committed_request(
            &fixture,
            revision,
            kind,
            "trust-pin:trust/allowed",
        ));
        assert_eq!(
            result["authenticator"]["declared"], "yubikey_fido2",
            "{result}"
        );
        assert_eq!(result["authenticator"]["enrollment_commit"], pin);
        assert_eq!(
            result["authenticator"]["enrollment_sha256"],
            format!(
                "sha256:{}",
                sigstore_verify::crypto::sha256(document.as_bytes()).to_hex()
            )
        );
    }
    fs::remove_file(trust.join("allowed.enrollment.json")).expect("remove");
    symlink("allowed", trust.join("allowed.enrollment.json")).expect("symlink");
    git(&fixture.repo(), None, &["add", "trust"]);
    git(&fixture.repo(), None, &["commit", "-qm", "invalid trust"]);
    let output = run_with(
        committed_request(&fixture, &commit, "commit", "HEAD:trust/allowed")
            .to_string()
            .as_bytes(),
        None,
    );
    assert_eq!(
        error_code(&output),
        "signature_verify_allowed_signers_invalid"
    );
    let invalid_commit = git(&fixture.repo(), None, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    git(
        &fixture.repo(),
        None,
        &["update-ref", "refs/tags/trust-moving", &pin],
    );
    let bin = fixture.root().join("moving-bin");
    fs::create_dir(&bin).expect("bin");
    symlink("/usr/bin/ssh-keygen", bin.join("ssh-keygen")).expect("ssh-keygen");
    fs::write(bin.join("git"), format!("#!/bin/sh\ncase \"$*\" in *\"rev-parse --verify --quiet --end-of-options trust-moving^{{commit}}\"*) /usr/bin/git \"$@\"; /usr/bin/git -C '{}' update-ref refs/tags/trust-moving {}; exit 0 ;; esac\nexec /usr/bin/git \"$@\"\n", fixture.repo().display(), invalid_commit)).expect("shim");
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    let result = verdict_with(
        &committed_request(&fixture, "signed-tag", "tag", "trust-moving:trust/allowed"),
        Some(&bin),
    );
    assert_eq!(
        result["authenticator"]["enrollment_commit"], pin,
        "{result}"
    );
    assert_eq!(result["authenticator"]["declared"], "yubikey_fido2");
    assert_eq!(
        git(&fixture.repo(), None, &["rev-parse", "trust-moving"]).trim(),
        invalid_commit
    );
}

#[test]
#[trace("FR-095-AC-5", "FR-097-AC-14")]
fn enrollment_tag_lookup_failures_leave_the_tag_ungraded_and_keep_the_gesture() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    signed_tag(&fixture, "a", "v1");
    let document = enrollment_document(&fixture, &[("a", "yubikey_fido2")]);
    fs::write(enrollment_path(&fixture), document.to_string()).expect("metadata");
    let bin = path_with(&fixture, "lookup-bin", &["git"]);
    let real = env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("ssh-keygen"))
        .find(|path| path.is_file())
        .expect("ssh-keygen");
    let script = format!(
        r#"#!/bin/sh
case "$*" in *-vv*)
  '{}' "$@" >/dev/null
  rc=$?
  printf 'debug2: sig_verify: signature details: counter = 3, flags = 0x05\r\n' >&2
  /bin/cat "${{0%/*}}/record"
  read -r override < "${{0%/*}}/exit"
  [ "$override" = 1 ] && exit 1
  exit "$rc"
  ;;
*) exec '{}' "$@" ;;
esac
"#,
        real.display(),
        real.display()
    );
    fs::write(bin.join("ssh-keygen"), script).expect("shim");
    fs::set_permissions(bin.join("ssh-keygen"), fs::Permissions::from_mode(0o755)).expect("mode");
    let record = format!(
        "Good \"git\" signature for signer@example.invalid with ED25519 key {}\n",
        fixture.fingerprint("a")
    );
    for (stdout, fail, expected_gesture, class_present) in [
        (record.clone(), false, "device_touch_and_pin", true),
        (String::new(), false, "device_touch_and_pin", false),
        (
            format!("{record}{record}"),
            false,
            "device_touch_and_pin",
            false,
        ),
        (
            record.replace("ED25519", "unknown"),
            false,
            "device_touch_and_pin",
            false,
        ),
        (record, true, "none", false),
    ] {
        fs::write(bin.join("record"), stdout).expect("record");
        fs::write(bin.join("exit"), if fail { "1\n" } else { "0\n" }).expect("exit");
        let result = verdict_with(&request(&fixture, "v1", "tag"), Some(&bin));
        if class_present {
            assert_eq!(result["status"], "signed_valid", "{result}");
        } else {
            assert_eq!(result["status"], "unverifiable", "{result}");
            assert_eq!(result["reason"], "key_type_unobserved");
            assert!(result.get("signer").is_none(), "{result}");
        }
        assert_eq!(result["gesture"], json!({"evidenced":expected_gesture}));
        assert_eq!(
            result.get("authenticator").is_some(),
            class_present,
            "{result}"
        );
    }
}

#[test]
#[trace("FR-036-AC-1", "FR-084-AC-1", "FR-095-AC-1")]
fn shared_observation_retains_ea_tag_payload_limits() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    let message = fixture.root().join("large-message");
    fs::write(&message, "fictional approval text\n".repeat(50_000)).expect("message");
    assert!(fs::metadata(&message).expect("metadata").len() > 1_048_576);
    let public = fixture.public("a");
    git(
        &fixture.repo(),
        Some(public.to_str().expect("UTF-8")),
        &[
            "tag",
            "-s",
            "-F",
            message.to_str().expect("UTF-8"),
            "large-tag",
        ],
    );
    let enrollment = enrollment_document(&fixture, &[("a", "software")]);
    fs::write(enrollment_path(&fixture), enrollment.to_string()).expect("enrollment");
    let result = status(&fixture, "large-tag", "tag");
    assert_eq!(result["status"], "signed_valid", "{result}");
    assert_eq!(result["gesture"], json!({"evidenced":"none"}));
    assert_eq!(result["authenticator"]["declared"], "software");
    assert_eq!(
        result["authenticator"]["key_fingerprint"],
        fixture.fingerprint("a")
    );
}

/// A commit and an annotated tag signed by `key`, each altered after signing.
fn altered_objects(fixture: &Fixture, key: &str) -> [(String, &'static str); 2] {
    let message = format!("signed by {key}");
    let commit = signed_commit(fixture, key, &message);
    let commit = rewrite(fixture, "commit", &commit, |object| {
        object.replace(&message, "altered")
    });
    let tag = format!("v-{key}");
    signed_tag(fixture, key, &tag);
    let tag = rewrite(fixture, "tag", &tag, |object| {
        object.replace("tag message", "altered message")
    });
    [(commit, "commit"), (tag, "tag")]
}

fn assert_unsupported_key_type(result: &Value) {
    assert_eq!(result["status"], "unverifiable", "{result}");
    assert_eq!(result["reason"], "unsupported_key_type", "{result}");
    assert!(result.get("signer").is_none(), "{result}");
}

#[test]
#[trace("FR-036-AC-17", "FR-036-AC-20")]
fn an_unread_trusted_entry_makes_every_failed_check_unverifiable() {
    let fixture = fixture();
    let by_listed = altered_objects(&fixture, "a");
    let by_unlisted = altered_objects(&fixture, "b");
    let readable = fs::read_to_string(fixture.allowed()).expect("allowed signers");
    for (revision, kind) in by_listed.iter().chain(&by_unlisted) {
        assert_eq!(status(&fixture, revision, kind)["status"], "signed_bad");
    }
    // Before or after the readable entry, whoever made the signature.
    for allowed in [
        format!("{readable}{UNREAD_ENTRY}"),
        format!("{UNREAD_ENTRY}{readable}"),
    ] {
        fs::write(fixture.allowed(), allowed).expect("allowed signers");
        for (revision, kind) in by_listed.iter().chain(&by_unlisted) {
            assert_unsupported_key_type(&status(&fixture, revision, kind));
        }
    }
}

#[test]
#[trace("FR-036-AC-19")]
fn an_unread_trusted_entry_changes_no_other_outcome() {
    let fixture = fixture();
    let unsigned = plain_commit(&fixture, "unsigned");
    let valid = signed_commit(&fixture, "a", "signed by a");
    let untrusted = signed_commit(&fixture, "b", "signed by b");
    signed_tag(&fixture, "a", "v-valid");
    signed_tag(&fixture, "b", "v-untrusted");
    add_unread_entry(&fixture.allowed());
    for (revision, kind, expected) in [
        (valid.as_str(), "commit", "signed_valid"),
        (untrusted.as_str(), "commit", "signed_untrusted"),
        (unsigned.as_str(), "commit", "unsigned"),
        ("v-valid", "tag", "signed_valid"),
        ("v-untrusted", "tag", "signed_untrusted"),
    ] {
        let result = status(&fixture, revision, kind);
        assert_eq!(result["status"], expected, "{revision}: {result}");
    }
}

#[test]
#[trace("FR-036-AC-21")]
fn every_entry_shape_is_read_and_an_entry_without_a_readable_key_is_not() {
    let fixture = fixture();
    let altered = altered_objects(&fixture, "a");
    let public = fs::read_to_string(fixture.public("a")).expect("public key");
    let key = public.trim_end();
    let verdicts = |allowed: &str| {
        fs::write(fixture.allowed(), allowed).expect("allowed signers");
        altered
            .clone()
            .map(|(revision, kind)| status(&fixture, &revision, kind))
    };
    for entry in [
        format!("signer@example.invalid {key}"),
        format!("\"A Signer,other@example.invalid\" {key}"),
        format!("signer@example.invalid namespaces=\"git\" {key}"),
        format!("signer@example.invalid namespaces=\"git\",valid-after=\"20200101\" {key}"),
        format!("signer@example.invalid cert-authority {key}"),
        format!("signer@example.invalid {key} a trailing comment"),
        format!("# comment\n\n   \n\tsigner@example.invalid\t{key}"),
    ] {
        for result in verdicts(&format!("{entry}\n")) {
            assert_eq!(result["status"], "signed_bad", "{entry}: {result}");
        }
    }
    for entry in [
        UNREAD_ENTRY.trim_end().to_owned(),
        "signer@example.invalid not-a-key".to_owned(),
        "signer@example.invalid ssh-ed25519 not-base64".to_owned(),
        "signer@example.invalid".to_owned(),
    ] {
        for result in verdicts(&format!("signer@example.invalid {key}\n{entry}\n")) {
            assert_unsupported_key_type(&result);
        }
    }
}

/// Signs with a composite post-quantum key. The `ssh-keygen` `PATH` selects must
/// implement the type; another on `PATH` that does not read the key stands for
/// the incapable tool.
#[test]
#[ignore = "needs an ssh-keygen with mldsa44-ed25519 first on PATH and one without it later; run with --include-ignored"]
#[trace("FR-036-AC-3", "FR-036-AC-22")]
fn a_tool_without_the_key_type_reports_unverifiable_and_a_capable_one_decides() {
    const KEY_TYPE: &str = "mldsa44-ed25519";
    let fixture = fixture();
    let key = fixture.root().join("q");
    let generated = Command::new("ssh-keygen")
        .args(["-q", "-t", KEY_TYPE, "-N", "", "-C", "q", "-f"])
        .arg(&key)
        .stdin(Stdio::null())
        .output()
        .expect("ssh-keygen must start");
    assert!(
        generated.status.success(),
        "the ssh-keygen first on PATH must implement {KEY_TYPE}: {generated:?}"
    );
    let public = fs::read_to_string(fixture.public("q")).expect("public key");
    fs::write(
        fixture.allowed(),
        format!("signer@example.invalid {public}"),
    )
    .expect("allowed signers");
    let commit = signed_commit(&fixture, "q", "signed by q");
    signed_tag(&fixture, "q", "v-good");
    let good = [(commit, "commit"), ("v-good".to_owned(), "tag")];
    let altered = altered_objects(&fixture, "q");
    for (revision, kind) in &good {
        let result = status(&fixture, revision, kind);
        assert_eq!(result["status"], "signed_valid", "{result}");
    }
    for (revision, kind) in &altered {
        let result = status(&fixture, revision, kind);
        assert_eq!(result["status"], "signed_bad", "{result}");
    }

    let search = env::var_os("PATH").expect("PATH");
    let incapable = env::split_paths(&search)
        .map(|directory| directory.join("ssh-keygen"))
        .filter(|tool| tool.is_file())
        .find(|tool| {
            !Command::new(tool)
                .args(["-l", "-f"])
                .arg(fixture.public("q"))
                .stdin(Stdio::null())
                .output()
                .expect("ssh-keygen must start")
                .status
                .success()
        })
        .expect("an ssh-keygen on PATH without mldsa44-ed25519");
    let path = path_with(&fixture, "incapable-bin", &["git"]);
    symlink(incapable, path.join("ssh-keygen")).expect("symlink");
    for (revision, kind) in good.iter().chain(&altered) {
        let result = verdict_with(&request(&fixture, revision, kind), Some(&path));
        assert_unsupported_key_type(&result);
    }
}

fn policy_path(fixture: &Fixture) -> PathBuf {
    fixture.root().join("allowed_signers.verifier-policy.json")
}

/// A verifier policy whose one rule accepts `accepted` at `minimum`.
fn policy_document(accepted: &[&str], minimum: &str, require_post_quantum: bool) -> Value {
    json!({
        "protocol": "engineering-assurance.verifier-policy/v1",
        "default_rule": {
            "accepted_key_types": accepted,
            "minimum_tier": minimum,
            "require_post_quantum": require_post_quantum,
        },
    })
}

#[test]
#[trace("FR-097-AC-2")]
fn a_broken_policy_refuses_before_any_verifier() {
    let fixture = fixture();
    signed_commit(&fixture, "a", "signed");
    let marker = fixture.root().join("verifier-started");
    let bin = fixture.root().join("policy-shim");
    fs::create_dir(&bin).expect("bin");
    fs::write(bin.join("git"), format!("#!/bin/sh\ncase \"$*\" in *verify-commit*|*verify-tag*) /usr/bin/touch '{}' ;; esac\nexec /usr/bin/git \"$@\"\n", marker.display())).expect("shim");
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    let refused = |request: Value| {
        let output = run_with(request.to_string().as_bytes(), Some(&bin));
        assert_eq!(output.status.code(), Some(2), "{request}: {output:?}");
        assert_eq!(
            error_code(&output),
            "signature_verify_allowed_signers_invalid"
        );
        assert!(!marker.exists(), "{request}: a verifier was started");
    };
    let absolute = || request(&fixture, "HEAD", "commit");
    let good = policy_document(&["ed25519"], "classical_256", false);
    let mut unknown = good.clone();
    unknown["extra"] = json!(true);
    let mut oversized = serde_json::to_vec(&good).expect("policy");
    oversized.resize(65_537, b' ');
    for bytes in [
        b"{}".to_vec(),
        b"{".to_vec(),
        vec![0xff],
        unknown.to_string().into_bytes(),
        policy_document(&["mldsa87_p384"], "classical_256", false)
            .to_string()
            .into_bytes(),
        policy_document(&["rsa"], "classical_256", false)
            .to_string()
            .into_bytes(),
        oversized,
    ] {
        fs::write(policy_path(&fixture), bytes).expect("policy");
        refused(absolute());
    }
    fs::set_permissions(policy_path(&fixture), fs::Permissions::from_mode(0o000)).expect("mode");
    refused(absolute());
    fs::remove_file(policy_path(&fixture)).expect("remove");
    symlink("absent", policy_path(&fixture)).expect("dangling link");
    refused(absolute());
    fs::remove_file(policy_path(&fixture)).expect("remove");
    fs::create_dir(policy_path(&fixture)).expect("directory");
    refused(absolute());
    fs::remove_dir(policy_path(&fixture)).expect("remove");

    // A committed symlink or directory is not an absent policy.
    let trust = fixture.repo().join("trust");
    fs::create_dir(&trust).expect("trust");
    fs::copy(fixture.allowed(), trust.join("allowed")).expect("signers");
    fs::write(trust.join("good.json"), good.to_string()).expect("target");
    let sibling = trust.join("allowed.verifier-policy.json");
    symlink("good.json", &sibling).expect("symlink");
    git(&fixture.repo(), None, &["add", "trust"]);
    git(&fixture.repo(), None, &["commit", "-qm", "linked policy"]);
    refused(committed_request(
        &fixture,
        "HEAD",
        "commit",
        "HEAD:trust/allowed",
    ));
    fs::remove_file(&sibling).expect("remove");
    fs::create_dir(&sibling).expect("directory");
    fs::write(sibling.join("inner"), good.to_string()).expect("inner");
    git(&fixture.repo(), None, &["add", "-A", "trust"]);
    git(
        &fixture.repo(),
        None,
        &["commit", "-qm", "directory policy"],
    );
    refused(committed_request(
        &fixture,
        "HEAD",
        "commit",
        "HEAD:trust/allowed",
    ));

    // With a usable policy the same shim sees the verifier start.
    fs::write(policy_path(&fixture), good.to_string()).expect("policy");
    run_with(absolute().to_string().as_bytes(), Some(&bin));
    assert!(marker.exists());
}

/// Adds a fictional key of `algorithm` as `name`, listed for the signer.
fn add_signer_key(fixture: &Fixture, name: &str, algorithm: &[&str]) {
    let path = fixture.root().join(name);
    let mut arguments = vec!["-q", "-t"];
    arguments.extend(algorithm);
    arguments.extend(["-N", "", "-C", name, "-f", path.to_str().expect("utf-8")]);
    run_program("ssh-keygen", fixture.root(), &arguments, None);
    let mut allowed = fs::read_to_string(fixture.allowed()).expect("allowed");
    allowed.push_str("signer@example.invalid ");
    allowed.push_str(&public_line(fixture, name));
    set_allowed(fixture, &allowed);
}

fn write_policy(fixture: &Fixture, policy: &Value) {
    fs::write(policy_path(fixture), policy.to_string()).expect("policy");
}

#[test]
#[trace("FR-097-AC-1", "FR-097-CON-1")]
fn an_ed25519_signature_is_graded_under_the_built_in_or_the_file_policy() {
    let fixture = fixture();
    let commit = signed_commit(&fixture, "a", "signed");
    signed_tag(&fixture, "a", "v1");
    let targets = [(commit.as_str(), "commit"), ("v1", "tag")];
    for (revision, kind) in targets {
        let result = status(&fixture, revision, kind);
        assert_eq!(result["status"], "signed_valid", "{result}");
        let grading = &result["grading"];
        assert_eq!(grading["rule"], "built_in_default");
        assert_eq!(grading["policy_source"], "built_in");
        assert_eq!(grading["tier"], "classical_256");
        assert_eq!(grading["evaluated_at"], result["generated_at"]);
        assert_eq!(grading["signatures"][0]["key_type"], "ed25519");
        assert_eq!(
            grading["signatures"][0]["key_fingerprint"],
            fixture.fingerprint("a")
        );
        assert!(grading.get("policy_sha256").is_none());
    }
    write_policy(
        &fixture,
        &policy_document(&["ed25519"], "classical_256", false),
    );
    let bytes = fs::read(policy_path(&fixture)).expect("policy");
    for (revision, kind) in targets {
        let grading = status(&fixture, revision, kind)["grading"].clone();
        assert_eq!(grading["rule"], "configured_default");
        assert_eq!(grading["policy_source"], "file");
        assert_eq!(
            grading["policy_sha256"],
            format!(
                "sha256:{}",
                sigstore_verify::crypto::sha256(&bytes).to_hex()
            )
        );
    }
}

#[test]
#[trace("FR-097-AC-3")]
fn a_committed_policy_is_read_at_the_commit_the_source_resolved() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    signed_tag(&fixture, "a", "v1");
    let trust = fixture.repo().join("trust");
    fs::create_dir(&trust).expect("trust");
    fs::copy(fixture.allowed(), trust.join("allowed")).expect("signers");
    let sibling = trust.join("allowed.verifier-policy.json");
    let pinned = policy_document(&["ed25519", "ecdsa384_sk"], "classical_384", false).to_string();
    fs::write(&sibling, &pinned).expect("policy");
    git(&fixture.repo(), None, &["add", "trust"]);
    git(&fixture.repo(), None, &["commit", "-qm", "policy in force"]);
    git(&fixture.repo(), None, &["tag", "pin"]);
    let request = committed_request(&fixture, "v1", "tag", "pin:trust/allowed");
    let before = verdict(&request);
    assert_eq!(before["status"], "below_policy", "{before}");
    // Neither the worktree file nor a later commit changes what `pin` holds.
    let looser = policy_document(&["ed25519"], "classical_256", false).to_string();
    fs::write(&sibling, looser).expect("policy");
    git(&fixture.repo(), None, &["commit", "-qam", "looser"]);
    let after = verdict(&request);
    assert_eq!(after["status"], "below_policy", "{after}");
    assert_eq!(
        after["grading"]["policy_sha256"],
        before["grading"]["policy_sha256"]
    );
    assert_eq!(
        after["grading"]["policy_sha256"],
        format!(
            "sha256:{}",
            sigstore_verify::crypto::sha256(pinned.as_bytes()).to_hex()
        )
    );
}

#[test]
#[trace("FR-097-AC-5", "FR-097-AC-16")]
fn a_key_enrolled_with_another_key_type_is_a_key_type_mismatch() {
    let fixture = fixture();
    let commit = signed_commit(&fixture, "a", "signed");
    signed_tag(&fixture, "a", "v1");
    let mut document = enrollment_document(&fixture, &[("a", "software")]);
    fs::write(enrollment_path(&fixture), document.to_string()).expect("enrollment");
    assert_eq!(status(&fixture, "v1", "tag")["status"], "signed_valid");
    document["entries"][0]["key_type"] = json!("ecdsa");
    fs::write(enrollment_path(&fixture), document.to_string()).expect("enrollment");
    for (revision, kind) in [(commit.as_str(), "commit"), ("v1", "tag")] {
        let result = status(&fixture, revision, kind);
        assert_eq!(result["status"], "key_type_mismatch", "{result}");
        assert_eq!(result["signer"]["principal"], "signer@example.invalid");
        assert_eq!(result["grading"]["signatures"][0]["key_type"], "ed25519");
        assert_eq!(
            result["grading"]["signatures"][0]["enrolled_key_type"],
            "ecdsa"
        );
        assert!(result.get("authenticator").is_none());
        assert!(result.get("gesture").is_none());
    }
}

#[test]
#[trace("FR-097-AC-7", "FR-097-AC-19", "FR-097-AC-16")]
fn a_key_type_the_rule_does_not_accept_is_a_weak_algorithm() {
    let fixture = fixture();
    add_signer_key(&fixture, "rsa", &["rsa", "-b", "3072"]);
    add_signer_key(&fixture, "ecdsa", &["ecdsa", "-b", "256"]);
    let rsa_commit = signed_commit(&fixture, "rsa", "rsa signed");
    signed_tag(&fixture, "rsa", "rsa-tag");
    let ecdsa_commit = signed_commit(&fixture, "ecdsa", "ecdsa signed");
    signed_tag(&fixture, "ecdsa", "ecdsa-tag");
    let check = |revision: &str, kind: &str, key_type: &str| {
        let result = status(&fixture, revision, kind);
        assert_eq!(result["status"], "weak_algorithm", "{result}");
        assert_eq!(result["grading"]["signatures"][0]["key_type"], key_type);
        assert_eq!(result["grading"]["signatures"][0]["type_accepted"], false);
    };
    // With no policy file the built-in rule already refuses RSA.
    check(&rsa_commit, "commit", "rsa");
    check("rsa-tag", "tag", "rsa");
    write_policy(
        &fixture,
        &policy_document(&["ed25519"], "classical_256", false),
    );
    check(&ecdsa_commit, "commit", "ecdsa");
    check("ecdsa-tag", "tag", "ecdsa");
}

#[test]
#[trace("FR-097-AC-9", "FR-097-AC-10", "FR-097-AC-11", "FR-097-CON-2")]
fn a_cut_over_defers_only_the_post_quantum_requirement() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    // Two tags whose tagger lines claim instants on both sides of the cut-over.
    signed_tag(&fixture, "a", "now");
    for (name, epoch) in [("early", 978_307_200_u64), ("late", 7_258_118_400)] {
        dated_tag(&fixture, "a", name, epoch);
        let object = git(&fixture.repo(), None, &["cat-file", "tag", name]);
        assert!(object.contains(&format!("> {epoch} +0000\n")), "{object}");
    }
    let rule = |accepted: &[&str], minimum: &str, cut_over: Option<&str>| {
        let mut policy = policy_document(accepted, minimum, true);
        if let Some(cut_over) = cut_over {
            policy["cut_over"] = json!(cut_over);
        }
        policy
    };
    let accepted = ["ed25519", "mldsa44_ed25519"];
    write_policy(
        &fixture,
        &rule(&accepted, "classical_256", Some("2999-01-01T00:00:00Z")),
    );
    for tag in ["early", "late"] {
        let result = status(&fixture, tag, "tag");
        assert_eq!(result["status"], "signed_valid", "{result}");
        assert_eq!(result["grading"]["post_quantum_deferred"], true);
        assert_eq!(
            result["grading"]["status_after_cut_over"],
            "post_quantum_missing"
        );
    }
    for cut_over in [Some("2001-01-01T00:00:00Z"), None] {
        write_policy(&fixture, &rule(&accepted, "classical_256", cut_over));
        for tag in ["early", "late"] {
            let result = status(&fixture, tag, "tag");
            assert_eq!(result["status"], "post_quantum_missing", "{result}");
            assert_eq!(result["grading"]["post_quantum_deferred"], false);
        }
    }
    // Before the cut-over the other two checks still apply.
    let future = Some("2999-01-01T00:00:00Z");
    for (types, minimum, expected) in [
        (
            ["ecdsa", "mldsa44_ed25519"],
            "classical_256",
            "weak_algorithm",
        ),
        (accepted, "classical_384", "below_policy"),
    ] {
        write_policy(&fixture, &rule(&types, minimum, future));
        let result = status(&fixture, "early", "tag");
        assert_eq!(result["status"], expected, "{result}");
    }
}

#[test]
#[trace("FR-097-AC-17")]
fn the_requested_approval_kind_selects_the_kind_rule() {
    let fixture = fixture();
    let commit = signed_commit(&fixture, "a", "signed");
    let mut policy = policy_document(&["ed25519"], "classical_256", false);
    policy["kind_rules"] = json!([{
        "kind": "risk_rating",
        "rule": {
            "accepted_key_types": ["ed25519", "ecdsa384_sk"],
            "minimum_tier": "classical_384",
            "require_post_quantum": false,
        },
    }]);
    write_policy(&fixture, &policy);
    let mut body = request(&fixture, &commit, "commit");
    let plain = verdict(&body);
    assert_eq!(plain["status"], "signed_valid", "{plain}");
    assert!(plain["grading"].get("kind").is_none());
    body["approval_kind"] = json!("risk_rating");
    let rated = verdict(&body);
    assert_eq!(rated["status"], "below_policy", "{rated}");
    assert_eq!(rated["grading"]["kind"], "risk_rating");
    assert_eq!(rated["grading"]["rule"], "risk_rating");
    for unknown in [json!("deployment"), json!(""), json!(null), json!(1)] {
        body["approval_kind"] = unknown.clone();
        let output = run_with(body.to_string().as_bytes(), None);
        assert_eq!(output.status.code(), Some(2), "{unknown}: {output:?}");
        assert_eq!(error_code(&output), "signature_verify_request_invalid");
    }
}

#[test]
#[trace("FR-097-AC-15")]
fn a_verdict_that_is_not_a_mapped_valid_signature_is_not_graded() {
    let fixture = fixture();
    let unsigned = plain_commit(&fixture, "plain");
    let good = signed_commit(&fixture, "a", "original message");
    let bad = rewrite(&fixture, "commit", &good, |object| {
        object.replace("original message", "tampered message")
    });
    let untrusted = signed_commit(&fixture, "b", "untrusted");
    let mut policy = policy_document(&["ecdsa", "mldsa44_ed25519"], "classical_256", true);
    for _ in 0..2 {
        write_policy(&fixture, &policy);
        for (revision, expected) in [
            (unsigned.as_str(), "unsigned"),
            (bad.as_str(), "signed_bad"),
            (untrusted.as_str(), "signed_untrusted"),
            ("no-such-revision", "unverifiable"),
        ] {
            let result = status(&fixture, revision, "commit");
            assert_eq!(result["status"], expected, "{result}");
            assert!(result.get("grading").is_none(), "{result}");
        }
        policy = policy_document(&["ed25519"], "classical_256", false);
    }
}

const SIGNER_PRINCIPAL: &str = "signer@example.invalid";

/// A repository with one commit whose signer also has the keys `names`, each
/// listed by a published signer line.
fn dual_fixture(names: &[(&str, &str)]) -> Fixture {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    let mut allowed = second::signer_line(SIGNER_PRINCIPAL, fixture.root(), "a");
    for (name, key_type) in names {
        if !fixture.root().join(name).exists() {
            second::generate(fixture.root(), name, key_type);
        }
        allowed.push_str(&second::signer_line(SIGNER_PRINCIPAL, fixture.root(), name));
    }
    set_allowed(&fixture, &allowed);
    fixture
}

fn dual_tag(fixture: &Fixture, name: &str, tag_key: &str, second_key: &str) {
    second::dual_tag(
        &fixture.repo(),
        name,
        &fixture.root().join(tag_key),
        &fixture.root().join(second_key),
        "approve\n\nSigned-off-meaning: reviewed\n",
    );
}

/// An enrollment of `signer`'s keys as `(key, role, enrolled key type, class)`.
fn enroll(fixture: &Fixture, entries: &[(&str, &str, &str, &str)]) {
    let bytes = fs::read(fixture.allowed()).expect("signers");
    let entries: Vec<Value> = entries
        .iter()
        .map(|(key, role, key_type, class)| {
            json!({
                "principal": SIGNER_PRINCIPAL,
                "role": role,
                "key_type": key_type,
                "key_fingerprint": fixture.fingerprint(key),
                "authenticator_class": class,
            })
        })
        .collect();
    let document = json!({
        "protocol": "engineering-assurance.authenticator-enrollment/v2",
        "allowed_signers_sha256":
            format!("sha256:{}", sigstore_verify::crypto::sha256(&bytes).to_hex()),
        "entries": entries,
    });
    fs::write(enrollment_path(fixture), document.to_string()).expect("enrollment");
}

#[test]
#[trace("FR-097-AC-8", "FR-098-CON-1")]
fn a_second_signature_by_another_listed_key_is_verified_and_reported() {
    let fixture = dual_fixture(&[("b", "ed25519")]);
    dual_tag(&fixture, "dual", "a", "b");
    let result = status(&fixture, "dual", "tag");
    assert_eq!(result["status"], "signed_valid", "{result}");
    let grading = &result["grading"];
    assert_eq!(grading["second_signature"], "verified", "{result}");
    assert_eq!(grading["tier"], "classical_256");
    assert_eq!(grading["signatures"][1]["role"], "second");
    assert_eq!(grading["signatures"][1]["signature_kind"], "ssh");
    assert_eq!(grading["signatures"][1]["key_type"], "ed25519");
    assert_eq!(
        grading["signatures"][1]["key_fingerprint"],
        fixture.fingerprint("b")
    );
}

#[test]
#[trace("FR-098-AC-2")]
fn a_byte_changed_after_the_second_signature_is_second_signature_bad() {
    let fixture = dual_fixture(&[("b", "ed25519")]);
    let first = git(&fixture.repo(), None, &["rev-parse", "HEAD"]);
    let other = plain_commit(&fixture, "another");
    let repo = fixture.repo();
    let signed = second::payload(
        &repo,
        "approval",
        first.trim(),
        "approve record one\n\nSigned-off-meaning: reviewed\n",
    );
    let value = second::second_value(&fixture.root().join("b"), &signed);
    let tagger = signed
        .lines()
        .find(|line| line.starts_with("tagger "))
        .expect("tagger");
    let date = tagger.rsplit(' ').nth(1).expect("date");
    let earlier = (date.parse::<u64>().expect("seconds") - 86_400).to_string();
    let cases = [
        ("unchanged", signed.clone()),
        ("tag-name", signed.replace("tag approval", "tag approvel")),
        ("object", signed.replace(first.trim(), &other)),
        (
            "trailer",
            signed.replace("meaning: reviewed", "meaning: released"),
        ),
        ("subject", signed.replace("record one", "record two")),
        (
            "tagger-name",
            signed.replace("tagger Fixture", "tagger Forged"),
        ),
        ("tagger-email", signed.replace("tagger@", "forged@")),
        ("tagger-date", signed.replace(date, &earlier)),
    ];
    for (name, changed) in cases {
        let same = name == "unchanged";
        assert_eq!(changed == signed, same, "{name}");
        // The ref has the name inside the tag, which one case changes.
        let tag = if name == "tag-name" {
            "approvel"
        } else {
            "approval"
        };
        second::write_tag(
            &repo,
            tag,
            &fixture.root().join("a"),
            &second::carried(&changed, &value),
        );
        let result = status(&fixture, tag, "tag");
        let (expected, state) = if same {
            ("signed_valid", "verified")
        } else {
            ("second_signature_bad", "bad")
        };
        assert_eq!(result["status"], expected, "{name}: {result}");
        assert_eq!(result["grading"]["second_signature"], state, "{name}");
    }
}

/// A `PATH` whose `ssh-keygen` records its arguments, and runs `second_run`
/// instead of the real tool's own answer for a second-signature verification.
fn recording_keygen(fixture: &Fixture, name: &str, log: &Path, second_run: &str) -> PathBuf {
    let directory = path_with(fixture, name, &["git"]);
    let real = env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("ssh-keygen"))
        .find(|candidate| candidate.is_file())
        .expect("real ssh-keygen on PATH");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nreal='{}'\ncase \"$*\" in\n  *engineering-assurance-second-signature*) {second_run} ;;\nesac\nexec \"$real\" \"$@\"\n",
        log.display(),
        real.display()
    );
    fs::write(directory.join("ssh-keygen"), script).expect("stand-in");
    fs::set_permissions(
        directory.join("ssh-keygen"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("mode");
    directory
}

#[test]
#[trace("FR-098-AC-3", "FR-098-AC-7", "FR-097-AC-16")]
fn a_malformed_carrier_is_second_signature_bad_and_starts_no_second_check() {
    let fixture = fixture();
    plain_commit(&fixture, "base");
    let log = fixture.root().join("keygen-log");
    let path = recording_keygen(&fixture, "recorder", &log, ":");
    for (name, message) in [
        ("lower", "approve\n\nsecond-signature: AAAA"),
        ("early", "Second-Signature: AAAA\n\nbody"),
        (
            "twice",
            "approve\n\nSecond-Signature: AAAA\nSecond-Signature: AAAA",
        ),
        ("spaced", "approve\n\nSecond-Signature: AA AA"),
        ("padding", "approve\n\nSecond-Signature: A==="),
        ("alphabet", "approve\n\nSecond-Signature: AA-_"),
    ] {
        signed_tag_with(&fixture, "a", name, message);
        let result = verdict_with(&request(&fixture, name, "tag"), Some(&path));
        assert_eq!(result["status"], "second_signature_bad", "{name}: {result}");
        assert_eq!(result["grading"]["second_signature"], "bad");
        assert!(result.get("signer").is_some(), "{result}");
        assert!(result.get("gesture").is_none(), "{result}");
    }
    let oversized = format!("approve\n\nSecond-Signature: {}", "A".repeat(16388));
    signed_tag_with(&fixture, "a", "long", &oversized);
    let result = verdict_with(&request(&fixture, "long", "tag"), Some(&path));
    assert_eq!(result["status"], "second_signature_bad", "{result}");
    let calls = fs::read_to_string(&log).expect("recorded runs");
    assert!(calls.contains("-Y verify"), "{calls}");
    assert!(
        !calls.contains("engineering-assurance-second-signature"),
        "{calls}"
    );
    let commit = signed_commit(&fixture, "a", "approve\n\nSecond-Signature: AAAA");
    let result = status(&fixture, &commit, "commit");
    assert_eq!(result["status"], "signed_valid", "{result}");
    assert_eq!(result["grading"]["second_signature"], "absent");
}

#[test]
#[trace("FR-098-AC-4", "FR-098-AC-5")]
fn an_unlisted_or_repeated_second_key_is_refused() {
    let fixture = dual_fixture(&[]);
    // `b` is generated by the fixture and listed for nobody.
    dual_tag(&fixture, "unlisted", "a", "b");
    dual_tag(&fixture, "own", "a", "a");
    for name in ["unlisted", "own"] {
        let result = status(&fixture, name, "tag");
        assert_eq!(result["status"], "second_signature_bad", "{name}: {result}");
        assert_eq!(result["grading"]["second_signature"], "bad", "{name}");
    }
    // With an entry the tool cannot read, a failed check decides nothing.
    add_unread_entry(&fixture.allowed());
    let result = status(&fixture, "unlisted", "tag");
    assert_eq!(result["status"], "unverifiable", "{result}");
    assert_eq!(result["reason"], "unsupported_key_type", "{result}");
    assert_eq!(result["grading"]["second_signature"], "unverifiable");
    assert!(result.get("signer").is_none(), "{result}");
}

#[test]
#[trace("FR-098-AC-10")]
fn a_second_run_without_exactly_one_success_record_is_unverifiable() {
    let fixture = dual_fixture(&[("b", "ed25519")]);
    dual_tag(&fixture, "dual", "a", "b");
    for (name, second_run) in [
        ("none", "exit 0"),
        (
            "two",
            "out=$(\"$real\" \"$@\"); printf '%s\\n%s\\n' \"$out\" \"$out\"; exit 0",
        ),
    ] {
        let log = fixture.root().join(format!("log-{name}"));
        let path = recording_keygen(&fixture, name, &log, second_run);
        let result = verdict_with(&request(&fixture, "dual", "tag"), Some(&path));
        assert_eq!(result["status"], "unverifiable", "{name}: {result}");
        assert_eq!(result["reason"], "unrecognized_output", "{name}: {result}");
        assert_eq!(result["grading"]["second_signature"], "unverifiable");
    }
}

#[test]
#[trace("FR-097-AC-6")]
fn a_second_signature_must_be_the_enrolled_companions() {
    let fixture = dual_fixture(&[("b", "ed25519"), ("c", "ed25519"), ("d", "ed25519")]);
    // Tag by the unenrolled `a`, second by the enrolled primary `b`.
    enroll(&fixture, &[("b", "primary", "ed25519", "software")]);
    dual_tag(&fixture, "by-primary", "a", "b");
    let result = status(&fixture, "by-primary", "tag");
    assert_eq!(result["status"], "role_mismatch", "{result}");
    assert_eq!(
        result["grading"]["signatures"][1]["enrolled_role"],
        "primary"
    );
    // A listed key that is not the enrolled companion.
    enroll(
        &fixture,
        &[
            ("a", "primary", "ed25519", "software"),
            ("c", "companion", "mldsa44_ed25519", "software"),
        ],
    );
    dual_tag(&fixture, "other-second", "a", "d");
    let result = status(&fixture, "other-second", "tag");
    assert_eq!(result["status"], "role_mismatch", "{result}");
    assert_eq!(
        result["grading"]["signatures"][1]["enrolled_companion_fingerprint"],
        fixture.fingerprint("c")
    );
    // The enrolled companion key is not the type its entry records.
    dual_tag(&fixture, "wrong-type", "a", "c");
    let result = status(&fixture, "wrong-type", "tag");
    assert_eq!(result["status"], "key_type_mismatch", "{result}");
}

/// Real composite keys: the `ssh-keygen` `PATH` selects must implement the type.
#[test]
#[ignore = "needs an ssh-keygen with mldsa44-ed25519 first on PATH; run with --include-ignored"]
#[trace("FR-097-AC-8", "FR-097-AC-21", "FR-095-AC-1", "FR-098-AC-1")]
fn a_composite_second_signature_makes_a_post_quantum_dual_set() {
    let fixture = dual_fixture(&[("q", second::COMPOSITE_KEY_TYPE)]);
    dual_tag(&fixture, "dual", "a", "q");
    signed_tag(&fixture, "a", "single");
    let write_policy = |minimum: &str, require: bool| {
        fs::write(
            policy_path(&fixture),
            policy_document(&["ed25519", "mldsa44_ed25519"], minimum, require).to_string(),
        )
        .expect("policy");
    };
    write_policy("classical_384", false);
    let result = status(&fixture, "single", "tag");
    assert_eq!(result["status"], "below_policy", "{result}");
    // Without an enrolled companion the second key raises nothing.
    let result = status(&fixture, "dual", "tag");
    assert_eq!(result["status"], "below_policy", "{result}");
    assert_eq!(result["grading"]["tier"], "classical_256");
    assert_eq!(result["grading"]["second_signature"], "verified");
    assert_eq!(
        result["grading"]["signatures"][1]["key_type"],
        "mldsa44_ed25519"
    );
    write_policy("classical_256", true);
    let result = status(&fixture, "dual", "tag");
    assert_eq!(result["status"], "post_quantum_missing", "{result}");
    for class in ["macos_se_biometric", "windows_hello_tpm"] {
        enroll(
            &fixture,
            &[
                ("a", "primary", "ed25519", class),
                ("q", "companion", "mldsa44_ed25519", "software"),
            ],
        );
        for (minimum, require) in [("classical_384", false), ("classical_256", true)] {
            write_policy(minimum, require);
            let result = status(&fixture, "dual", "tag");
            assert_eq!(result["status"], "signed_valid", "{class}: {result}");
            assert_eq!(result["grading"]["tier"], "post_quantum_dual");
            assert_eq!(result["authenticator"]["declared"], class);
            assert_eq!(result["authenticator"]["role"], "primary");
            assert_eq!(result["authenticator"]["key_type"], "ed25519");
            assert_eq!(
                result["authenticator"]["key_fingerprint"],
                fixture.fingerprint("a")
            );
        }
        let result = status(&fixture, "single", "tag");
        assert_eq!(result["status"], "second_signature_missing", "{result}");
    }
}

/// As above, with a second `ssh-keygen` later on `PATH` that lacks the type.
#[test]
#[ignore = "needs an ssh-keygen with mldsa44-ed25519 first on PATH and one without it later; run with --include-ignored"]
#[trace("FR-098-AC-4")]
fn a_tool_without_the_key_type_leaves_a_composite_second_signature_undecided() {
    let fixture = dual_fixture(&[("q", second::COMPOSITE_KEY_TYPE)]);
    dual_tag(&fixture, "dual", "a", "q");
    let incapable = env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|directory| directory.join("ssh-keygen"))
        .filter(|tool| tool.is_file())
        .find(|tool| {
            !Command::new(tool)
                .args(["-l", "-f"])
                .arg(fixture.public("q"))
                .stdin(Stdio::null())
                .output()
                .expect("ssh-keygen must start")
                .status
                .success()
        })
        .expect("an ssh-keygen on PATH without mldsa44-ed25519");
    let path = path_with(&fixture, "incapable-bin", &["git"]);
    symlink(incapable, path.join("ssh-keygen")).expect("symlink");
    let result = verdict_with(&request(&fixture, "dual", "tag"), Some(&path));
    assert_eq!(result["status"], "unverifiable", "{result}");
    assert_eq!(result["reason"], "unsupported_key_type", "{result}");
    assert_eq!(result["grading"]["second_signature"], "unverifiable");
}

/// A `PATH` whose `ssh-keygen` renames the key type of every success record
/// to `name`, standing in for a hardware security key.
fn renamed_record_path(fixture: &Fixture, name: &str) -> PathBuf {
    let directory = path_with(fixture, &format!("record-{name}"), &["git"]);
    let real = env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("ssh-keygen"))
        .find(|candidate| candidate.is_file())
        .expect("real ssh-keygen on PATH");
    let script = format!(
        "#!/bin/sh\nout=$('{}' \"$@\")\nrc=$?\nprintf '%s\\n' \"$out\" | /usr/bin/sed 's/ with ED25519 key / with {name} key /'\nexit \"$rc\"\n",
        real.display()
    );
    fs::write(directory.join("ssh-keygen"), script).expect("stand-in");
    fs::set_permissions(
        directory.join("ssh-keygen"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("mode");
    directory
}

#[test]
#[trace("FR-097-AC-1", "FR-097-AC-8", "FR-097-AC-14")]
fn security_key_success_records_are_read_for_a_tag_and_a_commit() {
    let fixture = fixture();
    let commit = signed_commit(&fixture, "a", "signed");
    signed_tag(&fixture, "a", "v1");
    for (name, key_type, tier, expected) in [
        ("ED25519-SK", "ed25519_sk", "classical_256", "signed_valid"),
        (
            "ECDSA384-SK",
            "ecdsa384_sk",
            "classical_384",
            "signed_valid",
        ),
        ("ED25519-UNKNOWN", "", "", "unverifiable"),
    ] {
        let path = renamed_record_path(&fixture, name);
        for (revision, kind) in [(commit.as_str(), "commit"), ("v1", "tag")] {
            let result = verdict_with(&request(&fixture, revision, kind), Some(&path));
            assert_eq!(result["status"], expected, "{name} {kind}: {result}");
            if expected == "signed_valid" {
                assert_eq!(result["grading"]["signatures"][0]["key_type"], key_type);
                assert_eq!(result["grading"]["tier"], tier);
            } else {
                assert_eq!(result["reason"], "key_type_unobserved");
            }
        }
    }
}

/// A tag signed by `key` whose tagger line claims `epoch`.
fn dated_tag(fixture: &Fixture, key: &str, name: &str, epoch: u64) {
    dated(fixture, key, epoch, &["tag", "-s", "-m", "dated", name]);
}

/// Runs a signing git command with `key` and the committer or tagger date `epoch`.
fn dated(fixture: &Fixture, key: &str, epoch: u64, arguments: &[&str]) {
    let status = Command::new("git")
        .current_dir(fixture.repo())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_DATE", format!("@{epoch} +0000"))
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "gpg.format=ssh", "-c"])
        .arg(format!("user.signingkey={}", fixture.public(key).display()))
        .args(arguments)
        .status()
        .expect("git");
    assert!(status.success());
}

#[test]
#[trace("FR-037-AC-27")]
fn an_unusable_temporary_folder_is_not_reported_as_a_bad_signer_list() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    assert_eq!(status(&fixture, &id, "commit")["status"], "signed_valid");
    let usable = request(&fixture, &id, "commit");
    let mut damaged = usable.clone();
    damaged["allowed_signers"] = json!(fixture.root().display().to_string());
    for folder in temporary_folder::unusable(fixture.root()) {
        for (body, code) in [
            (&usable, "signature_verify_temporary_folder_unwritable"),
            (&damaged, "signature_verify_allowed_signers_invalid"),
        ] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
            command.args(["signature-verify", "--request", "-"]);
            let output = temporary_folder::run(&mut command, body.to_string().as_bytes(), &folder);
            temporary_folder::assert_machine_error(&output, code);
        }
    }
}

/// The verdict of the command on a host whose environment holds `zone`.
fn status_in_zone(fixture: &Fixture, revision: &str, kind: &str, zone: &(&str, OsString)) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["signature-verify", "--request"])
        .arg(request(fixture, revision, kind).to_string())
        .env(zone.0, &zone.1)
        .output()
        .expect("CLI launches");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("verdict JSON")
}

#[test]
#[trace("FR-037-AC-28")]
fn the_zone_of_the_host_does_not_move_a_validity_limit() {
    /// 2026-06-01T12:00:00Z.
    const NOON: u64 = 1_780_315_200;
    if !git_judges_at_claimed_date() {
        return;
    }
    let fixture = fixture();
    dated(&fixture, "a", NOON, &["commit", "-q", "-S", "-m", "dated"]);
    dated_tag(&fixture, "a", "v-noon", NOON);
    let zone_files = tempfile::tempdir().expect("zone files");
    for (option, limit, expected) in [
        ("valid-before", "20260601080000", "signed_untrusted"),
        ("valid-before", "20260601150000", "signed_valid"),
        ("valid-after", "20260601080000", "signed_valid"),
        ("valid-after", "20260601150000", "signed_untrusted"),
    ] {
        for suffix in UTC_SUFFIXES {
            set_allowed(
                &fixture,
                &format!(
                    "{PRINCIPAL} {option}=\"{limit}{suffix}\" {}",
                    public_line(&fixture, "a")
                ),
            );
            for zone in &hosts(zone_files.path()) {
                for (revision, kind) in [("main", "commit"), ("v-noon", "tag")] {
                    let verdict = status_in_zone(&fixture, revision, kind, zone);
                    assert_eq!(
                        verdict["status"], expected,
                        "{kind}, {option} {limit}{suffix} in {zone:?}: {verdict}"
                    );
                }
            }
        }
    }
}

#[test]
#[trace("FR-098-AC-16")]
fn the_zone_of_the_host_does_not_move_the_limit_of_a_second_key() {
    let fixture = dual_fixture(&[("b", "ed25519")]);
    dual_tag(&fixture, "dual", "a", "b");
    let first = second::signer_line(SIGNER_PRINCIPAL, fixture.root(), "a");
    let zone_files = tempfile::tempdir().expect("zone files");
    for (option, hours, valid) in [
        ("valid-before", -1, false),
        ("valid-before", 1, true),
        ("valid-after", -1, true),
        ("valid-after", 1, false),
    ] {
        for suffix in UTC_SUFFIXES {
            let limit = format!("{option}=\"{}{suffix}\"", hours_from_now(hours));
            let limited = second::limited_line(SIGNER_PRINCIPAL, fixture.root(), "b", &limit);
            set_allowed(&fixture, &format!("{first}{limited}"));
            for zone in &hosts(zone_files.path()) {
                let verdict = status_in_zone(&fixture, "dual", "tag", zone);
                if valid {
                    assert_eq!(
                        verdict["grading"]["second_signature"], "verified",
                        "{limit} in {zone:?}: {verdict}"
                    );
                } else {
                    assert_eq!(
                        verdict["status"], "second_signature_bad",
                        "{limit} in {zone:?}: {verdict}"
                    );
                }
            }
        }
    }
}

#[test]
#[trace("FR-098-AC-17")]
fn a_second_signature_is_judged_at_the_date_the_tag_claims() {
    const IN_2019: u64 = 1_559_390_400;
    const IN_2021: u64 = 1_622_548_800;
    let fixture = dual_fixture(&[("b", "ed25519")]);
    let first = second::signer_line(SIGNER_PRINCIPAL, fixture.root(), "a");
    let limit = "valid-before=\"20200101Z\"";
    let companion = second::limited_line(SIGNER_PRINCIPAL, fixture.root(), "b", limit);
    set_allowed(&fixture, &format!("{first}{companion}"));
    let keys = [fixture.root().join("a"), fixture.root().join("b")];
    for (name, seconds) in [("before", IN_2019), ("after", IN_2021)] {
        second::dual_tag_at(
            &fixture.repo(),
            (name, "HEAD"),
            (&keys[0], &keys[1]),
            "approve\n\nSigned-off-meaning: reviewed\n",
            seconds,
        );
    }
    let before = status(&fixture, "before", "tag");
    assert_eq!(before["status"], "signed_valid", "{before}");
    assert_eq!(before["grading"]["second_signature"], "verified");
    let after = status(&fixture, "after", "tag");
    assert_eq!(after["status"], "second_signature_bad", "{after}");
}
