// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `gitlab-release-sign` (FR-111) on a real
//! repository, with fictional keys and a fictional project. The test signs the job
//! token in the name of the only issuer the command admits.
#![cfg(all(feature = "full", unix))]

#[path = "support/key_validity.rs"]
mod key_validity;

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use aws_lc_rs::{
    rand::SystemRandom,
    rsa::KeySize,
    signature::{KeyPair as _, RSA_PKCS1_SHA256, RsaKeyPair},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use engineering_assurance::release_provenance::GITLAB_ISSUER;
use ix_trace_rs::trace;
use key_validity::{ZONES, git_judges_at_claimed_date, hours_from_now};
use serde_json::{Value, json};
use sigstore_verify::crypto::sha256;

const OWNER: &str = "owner@example.invalid";
const APPROVER: &str = "approver@example.invalid";
const TEST_JOB: &str = "tests@example.invalid";
const SIGNER: &str = "provider:42:501:7001";
const TAG: &str = "v1.2.3";
const RECORD: &str = "release.md";
const SBOM: &str = r#"{"bomFormat":"CycloneDX","specVersion":"1.6"}"#;
/// The meaning of the release tag, unless a test gives another one.
const TAG_MEANING: &str = "approved for release";
/// The time every role approval claims.
const ROLE_TIME: &str = "2026-12-20T00:00:00Z";

/// What one signing run is given besides the tagged release.
struct Inputs {
    role_meaning: &'static str,
    /// The predicate of the test evidence.
    tests: Value,
    /// The receiver's `approving_meanings`; `None` leaves the member out.
    approving: Option<Value>,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            role_meaning: "approved",
            tests: json!({
                "result": "PASSED", "configuration": [], "passedTests": ["fixture"],
                "warnedTests": [], "failedTests": [],
            }),
            approving: Some(approving(TAG_MEANING, "approved")),
        }
    }
}

/// An `approving_meanings` with one meaning for the tag and one for the role.
fn approving(tag: &str, role: &str) -> Value {
    json!({"release_tag": [tag], "roles": {"reviewer": [role]}})
}

/// Runs `program`, which must succeed, with `input` as its standard input.
fn run(program: &str, directory: &Path, arguments: &[&str], input: &[u8]) -> String {
    run_at(None, program, directory, arguments, input)
}

/// As [`run`], with the tagger date of git fixed when one is given.
fn run_at(
    date: Option<&str>,
    program: &str,
    directory: &Path,
    arguments: &[&str],
    input: &[u8],
) -> String {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .envs(date.map(|date| ("GIT_COMMITTER_DATE", date)))
        .env_remove("SSH_AUTH_SOCK")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program starts");
    let mut stdin = child.stdin.take().expect("stdin");
    if !input.is_empty() {
        stdin.write_all(input).expect("input");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("output");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

/// A tagged release with its evidence, and a receiver that accepts it.
struct Release {
    root: tempfile::TempDir,
    issuer: RsaKeyPair,
    commit: String,
}

impl Release {
    fn new() -> Self {
        Self::tagged_at(None)
    }

    /// A release whose tag claims `date`.
    fn tagged_at(date: Option<&str>) -> Self {
        Self::tagged(date, TAG_MEANING)
    }

    /// A release whose tag claims `date` and states `meaning`.
    fn tagged(date: Option<&str>, meaning: &str) -> Self {
        let root = tempfile::tempdir().expect("fixture directory");
        for key in [OWNER, APPROVER, TEST_JOB, SIGNER] {
            let arguments = ["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", key];
            run("ssh-keygen", root.path(), &arguments, b"");
        }
        let mut release = Self {
            root,
            issuer: RsaKeyPair::generate(KeySize::Rsa2048).expect("issuer key"),
            commit: String::new(),
        };
        fs::create_dir_all(release.path("repository/release-artifacts")).expect("repository");
        release.git(&["init", "-q", "-b", "main"]);
        release.write("README.md", "Baseline\n");
        let baseline = release.commit("baseline");
        let record = json!({
            "id": "REL-1", "title": "Release one", "type": "Release", "name": "Release one",
            "baseline_commit": baseline, "snapshot_path": "snapshot.json",
            "decision_owner": OWNER, "accepted_anomalies": [],
            "sbom_artifact": {
                "artifact_ref": "sbom.json", "media_type": "application/vnd.cyclonedx+json",
                "digest": format!("sha256:{}", sha256(SBOM.as_bytes()).to_hex()),
            },
        });
        release.write(RECORD, &format!("---\n{record}\n---\n"));
        release.write("snapshot.json", "{}\n");
        release.write("sbom.json", SBOM);
        release.commit = release.commit("release");
        let blob = release.git(&["rev-parse", &format!("HEAD:{RECORD}")]);
        let message = format!(
            "Release one\n\nApproved-Record-Id: REL-1\nApproved-Record-Digest: git-blob:{blob}\n\
             Signed-off-meaning: {meaning}"
        );
        let key = format!("user.signingkey={}", release.path(OWNER).display());
        let sign = ["-c", "gpg.format=ssh", "-c", &key, "tag", "-s", "-m"];
        release.git_at(date, &[&sign[..], &[&message, TAG]].concat());
        release.write("release-artifacts/release.zip", "artifact");
        release
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.path("repository").join(path), text).expect("repository file");
    }

    fn git(&self, arguments: &[&str]) -> String {
        self.git_at(None, arguments)
    }

    fn git_at(&self, date: Option<&str>, arguments: &[&str]) -> String {
        let identity = [
            "-c",
            "user.name=Owner",
            "-c",
            "user.email=owner@example.invalid",
        ];
        let all = [&identity[..], arguments].concat();
        run_at(date, "git", &self.path("repository"), &all, b"")
            .trim_end()
            .to_owned()
    }

    fn commit(&self, subject: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", subject]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// An SSH signature by `key` over the canonical form of `record`.
    fn sign(&self, key: &str, namespace: &str, record: &Value) -> String {
        let bytes = serde_json_canonicalizer::to_vec(record).expect("canonical record");
        let arguments = ["-Y", "sign", "-q", "-f", key, "-n", namespace];
        run("ssh-keygen", self.root.path(), &arguments, &bytes)
    }

    /// Writes the receiver's signer list, with the option `limit` for `limited`.
    fn list_signers(&self, limited: &str, limit: &str) {
        let mut lines = String::new();
        for name in [OWNER, APPROVER, TEST_JOB, SIGNER] {
            let public = fs::read_to_string(self.path(&format!("{name}.pub"))).expect("key");
            let options = if name == limited { limit } else { "" };
            lines.push_str(&[name, options, public.trim_end()].join(" "));
            lines.push('\n');
        }
        fs::write(self.path("allowed_signers"), lines).expect("signer list");
    }

    /// The provider's token for the job `jti`, signed by the issuer key.
    fn token(&self, jti: &str) -> String {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let claims = json!({
            "iss": GITLAB_ISSUER, "aud": "urn:release", "exp": now + 300, "nbf": now - 5,
            "iat": now - 5, "jti": jti, "project_id": "42", "project_path": "example/demo",
            "sha": self.commit, "ref_path": format!("refs/tags/{TAG}"), "ref_protected": "true",
            "pipeline_id": "501", "job_id": "7001", "ci_config_ref_uri": "ci-config",
            "ci_config_sha": self.commit,
        });
        let header = json!({"alg": "RS256", "kid": "issuer", "typ": "JWT"});
        let encode = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", encode(&header), encode(&claims));
        let mut signature = vec![0; self.issuer.public_modulus_len()];
        self.issuer
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .expect("token signature");
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    /// An evidence record of the job `jti` with the member `name`.
    fn evidence(&self, jti: &str, protocol: &str, name: &str, value: Value) -> Value {
        let mut record = json!({
            "protocol": protocol, "project_id": "42", "project_path": "example/demo",
            "commit_sha": self.commit, "pipeline_id": "501", "job_id": "7001", "jti": jti,
        });
        record[name] = value;
        record
    }

    /// The approval record of the job `jti` with `meaning`, signed by the approver.
    fn role_evidence(&self, jti: &str, meaning: &str) -> Value {
        const PROTOCOL: &str = "provider-role-evidence/v1";
        let mut approval = json!({
            "principal": APPROVER, "role": "reviewer", "meaning": meaning,
            "timestamp": ROLE_TIME, "change_reference": "example/demo!1",
        });
        let unsigned = self.evidence(jti, PROTOCOL, "approval", approval.clone());
        approval["signature"] = json!(self.sign(APPROVER, "provider-role-approval-v1", &unsigned));
        self.evidence(jti, PROTOCOL, "approvals", json!([approval]))
    }

    /// The test result `predicate` of the job `jti`, signed by the test job.
    fn test_evidence(&self, jti: &str, predicate: &Value) -> Value {
        let statement = json!({
            "_type": "https://in-toto.io/Statement/v1",
            "predicateType": "https://in-toto.io/attestation/test-result/v0.1",
            "subject": [{
                "name": "release.zip", "digest": {"sha256": sha256(b"artifact").to_hex()},
            }],
            "predicate": predicate,
        });
        let mut record = self.evidence(jti, "provider-test-evidence/v1", "statement", statement);
        record["principal"] = json!(TEST_JOB);
        let signature = self.sign(TEST_JOB, "provider-test-evidence-v1", &record);
        record["signature"] = json!(signature);
        record
    }

    fn receiver(&self, approving: Option<&Value>) -> Value {
        // The public key is in PKCS #1 form: for 2048 bits, nine bytes come
        // before the modulus, and the exponent 65537 follows it.
        let modulus = &self.issuer.public_key().as_ref()[9..265];
        let keys = json!({"keys": [{
            "kty": "RSA", "alg": "RS256", "kid": "issuer", "e": "AQAB",
            "n": URL_SAFE_NO_PAD.encode(modulus),
        }]});
        let mut receiver = json!({
            "run_policy": {
                "issuer": GITLAB_ISSUER, "audience": "urn:release", "project_id": "42",
                "project_path": "example/demo", "protected_ref": format!("refs/tags/{TAG}"),
                "config_uri": "ci-config", "config_sha": self.commit,
                "jwks_json": keys.to_string(),
            },
            "role_policy": {
                "protocol": "engineering-assurance.approval-policy/v1",
                "required_roles": ["reviewer"],
                "individuals": {"approver": [{"source": "provider-local", "id": APPROVER}]},
                "roles": {"reviewer": ["approver"]}, "agents": [],
            },
            "test_evidence_principal": TEST_JOB, "base_branch": "main", "record_path": RECORD,
            "allowed_signers_path": self.path("allowed_signers"), "identity_registry": null,
            "signer": {
                "private_key_path": self.path(SIGNER),
                "allowed_signers_path": self.path("allowed_signers"),
                "principal": SIGNER, "replay_directory": self.path("replay"),
            },
        });
        if let Some(approving) = approving {
            receiver["approving_meanings"] = approving.clone();
        }
        receiver
    }

    /// Runs the command for the job `jti` on a host whose zone is `zone`.
    fn sign_release(&self, jti: &str, zone: &str) -> Output {
        self.sign_with(jti, zone, &Inputs::default())
    }

    /// As [`Self::sign_release`], with other evidence or receiver entries.
    fn sign_with(&self, jti: &str, zone: &str, inputs: &Inputs) -> Output {
        for (name, document) in [
            ("roles.json", self.role_evidence(jti, inputs.role_meaning)),
            ("tests.json", self.test_evidence(jti, &inputs.tests)),
            ("receiver.json", self.receiver(inputs.approving.as_ref())),
        ] {
            fs::write(self.path(name), document.to_string()).expect("evidence");
        }
        let repository = self.path("repository");
        let request = json!({
            "protocol": "release-sign-request/v1", "token": self.token(jti),
            "repository": repository,
            "artifact_paths": [repository.join("release-artifacts/release.zip")],
            "sbom_path": repository.join("sbom.json"),
            "test_result_path": self.path("tests.json"),
            "role_evidence_path": self.path("roles.json"),
        });
        Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["gitlab-release-sign", "--request", &request.to_string()])
            .env(
                "EA_GITLAB_RELEASE_RECEIVER_CONFIG",
                self.path("receiver.json"),
            )
            .env("TZ", zone)
            .output()
            .expect("gitlab-release-sign launches")
    }
}

#[test]
#[trace("FR-111-AC-9")]
fn the_zone_of_the_host_does_not_let_an_expired_key_support_a_release() {
    let release = Release::new();
    for limited in [APPROVER, TEST_JOB] {
        for (hours, valid) in [(-3, false), (3, true)] {
            let limit = format!("valid-before=\"{}\"", hours_from_now(hours));
            release.list_signers(limited, &limit);
            for zone in ZONES {
                let output = release.sign_release(&format!("{limited} {hours} {zone}"), zone);
                let result: Value = serde_json::from_slice(&output.stdout).expect("result JSON");
                let context = format!("{limited}, {limit} in {zone}: {result}");
                if valid {
                    let envelopes = result["envelopes"].as_array().map(Vec::len);
                    assert_eq!(envelopes, Some(4), "{context}");
                } else {
                    assert_eq!(
                        result["code"], "gitlab_release_sign_key_not_current",
                        "{context}"
                    );
                }
            }
        }
    }
}

#[test]
#[trace("FR-111-AC-15")]
fn a_release_that_is_not_released_is_refused_with_its_reasons() {
    let release = Release::new();
    let refusal = |job: &str| -> Value {
        let output = release.sign_release(job, "UTC0");
        serde_json::from_slice(&output.stdout).expect("result JSON")
    };
    release.list_signers(OWNER, &format!("valid-before=\"{}Z\"", hours_from_now(-24)));
    let expired = refusal("expired");
    fs::remove_file(release.path("allowed_signers")).expect("remove the signer list");
    let unreadable = refusal("unreadable");
    for (result, parts) in [
        (
            &expired,
            ["untrusted_signer: ", "does not list", "validity dates"].as_slice(),
        ),
        (
            &unreadable,
            ["release_verify_allowed_signers_invalid"].as_slice(),
        ),
    ] {
        assert_eq!(
            result["code"], "gitlab_release_sign_not_released",
            "{result}"
        );
        assert!(result.get("envelopes").is_none(), "{result}");
        for part in parts {
            assert!(result.to_string().contains(part), "{part}: {result}");
        }
    }
    release.list_signers(OWNER, &format!("valid-before=\"{}Z\"", hours_from_now(24)));
    let signed = refusal("valid");
    let envelopes = signed["envelopes"].as_array().map(Vec::len);
    assert_eq!(envelopes, Some(4), "{signed}");
}

#[test]
#[trace("FR-111-AC-10")]
fn a_release_tag_by_an_expired_key_with_an_earlier_date_is_not_signed() {
    if !git_judges_at_claimed_date() {
        return;
    }
    let release = Release::tagged_at(Some("2019-06-01T12:00:00Z"));
    for (limit, current) in [
        ("valid-before=\"20200101Z\"", false),
        ("valid-before=\"20900101Z\"", true),
    ] {
        release.list_signers(OWNER, limit);
        let plain = json!({
            "protocol": "engineering-assurance.release-verify-request/v1",
            "repository": release.path("repository"), "tag": TAG, "record_path": RECORD,
            "allowed_signers": release.path("allowed_signers"),
        });
        let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["release-verify", "--request", &plain.to_string()])
            .output()
            .expect("release-verify launches");
        let verified: Value = serde_json::from_slice(&output.stdout).expect("result JSON");
        assert_eq!(verified["status"], "released", "{limit}: {verified}");

        let output = release.sign_release(if current { "current" } else { "expired" }, "UTC0");
        let result: Value = serde_json::from_slice(&output.stdout).expect("result JSON");
        if current {
            let envelopes = result["envelopes"].as_array().map(Vec::len);
            assert_eq!(envelopes, Some(4), "{limit}: {result}");
        } else {
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert_eq!(
                result["code"], "gitlab_release_sign_signer_not_current",
                "{result}"
            );
            assert!(result.get("envelopes").is_none(), "{result}");
            assert!(
                result
                    .to_string()
                    .contains("sign the release tag again with a key that is valid now"),
                "{result}"
            );
        }
    }
}

/// The signed set `output` holds; it must have all four envelopes.
fn signed(output: &Output) -> Value {
    let result: Value = serde_json::from_slice(&output.stdout).expect("result JSON");
    let envelopes = result["envelopes"].as_array().map(Vec::len);
    assert_eq!(envelopes, Some(4), "{result}");
    result
}

/// Asserts that nothing is signed, with `code` and every one of `parts`.
fn assert_refused(output: &Output, code: &str, parts: &[&str]) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    assert_eq!(error["code"], code, "{error}");
    assert!(error.get("envelopes").is_none(), "{error}");
    let message = error.to_string();
    for part in parts {
        assert!(message.contains(part), "{part}: {message}");
    }
}

#[test]
#[trace("FR-111-AC-14")]
fn a_key_that_is_not_valid_now_is_named_with_the_way_out() {
    let release = Release::new();
    let (past, ahead) = (hours_from_now(-3), hours_from_now(3));
    for (limited, advice) in [
        (APPROVER, "approve again with a key that is valid now"),
        (TEST_JOB, "run the job again"),
        (SIGNER, "run the job again"),
    ] {
        for limit in [
            format!("valid-before=\"{past}\""),
            format!("valid-after=\"{ahead}\""),
        ] {
            release.list_signers(limited, &limit);
            assert_refused(
                &release.sign_release(&format!("{limited} {limit}"), "UTC0"),
                "gitlab_release_sign_key_not_current",
                &[limited, advice],
            );
        }
        release.list_signers(limited, &format!("valid-before=\"{ahead}\""));
        signed(&release.sign_release(&format!("{limited} current"), "UTC0"));
    }

    // The entry of the approver has expired, and it lists another key.
    release.list_signers(APPROVER, &format!("valid-before=\"{past}\""));
    let list = fs::read_to_string(release.path("allowed_signers")).expect("signer list");
    let key = |name: &str| {
        let public = fs::read_to_string(release.path(&format!("{name}.pub"))).expect("key");
        public.trim_end().to_owned()
    };
    let other = list.replace(&key(APPROVER), &key(TEST_JOB));
    assert_ne!(other, list);
    fs::write(release.path("allowed_signers"), other).expect("signer list");
    assert_refused(
        &release.sign_release("another key", "UTC0"),
        "gitlab_release_sign_refused",
        &[],
    );
}

#[test]
#[trace("FR-111-AC-11")]
fn an_approval_that_says_rejected_is_not_signed() {
    let release = Release::new();
    release.list_signers("", "");
    let rejected = Inputs {
        role_meaning: "rejected",
        ..Inputs::default()
    };
    assert_refused(
        &release.sign_with("rejected role", "UTC0", &rejected),
        "gitlab_release_sign_meaning_not_approving",
        &[APPROVER, "rejected", "approving_meanings.roles.reviewer"],
    );
    signed(&release.sign_release("approved role", "UTC0"));

    let release = Release::tagged(None, "rejected");
    release.list_signers("", "");
    assert_refused(
        &release.sign_release("rejected tag", "UTC0"),
        "gitlab_release_sign_meaning_not_approving",
        &["rejected", "approving_meanings.release_tag"],
    );
    // The wording alone stops it: a receiver that lists it gets the set.
    let listed = Inputs {
        approving: Some(approving("rejected", Inputs::default().role_meaning)),
        ..Inputs::default()
    };
    signed(&release.sign_with("listed tag", "UTC0", &listed));
}

#[test]
#[trace("FR-111-AC-11")]
fn the_receiver_names_the_wording_that_approves() {
    const TAG_WORDING: &str = "Freigabe erteilt";
    const ROLE_WORDING: &str = "gesehen und freigegeben";
    let release = Release::tagged(None, TAG_WORDING);
    release.list_signers("", "");
    let with = |approving: Option<Value>| Inputs {
        role_meaning: ROLE_WORDING,
        approving,
        ..Inputs::default()
    };
    let missing = "gitlab_release_sign_approving_meanings_missing";
    let other = "gitlab_release_sign_meaning_not_approving";
    for (jti, approving, code, part) in [
        ("no entry", None, missing, "approving_meanings"),
        (
            "no list for the role",
            Some(json!({"release_tag": [TAG_WORDING], "roles": {"author": [ROLE_WORDING]}})),
            missing,
            "approving_meanings.roles.reviewer",
        ),
        (
            "other tag wording",
            Some(approving("freigabe erteilt", ROLE_WORDING)),
            other,
            "approving_meanings.release_tag",
        ),
        (
            "other role wording",
            Some(approving(TAG_WORDING, "gesehen und freigegeben ")),
            other,
            "approving_meanings.roles.reviewer",
        ),
    ] {
        assert_refused(
            &release.sign_with(jti, "UTC0", &with(approving)),
            code,
            &[part],
        );
    }
    for (jti, approving) in [
        (
            "empty tag list",
            json!({"release_tag": [], "roles": {"reviewer": [ROLE_WORDING]}}),
        ),
        (
            "empty role list",
            json!({"release_tag": [TAG_WORDING], "roles": {"reviewer": []}}),
        ),
        (
            "unknown member",
            json!({"release_tag": [TAG_WORDING], "roles": {}, "tags": []}),
        ),
    ] {
        assert_refused(
            &release.sign_with(jti, "UTC0", &with(Some(approving))),
            "gitlab_release_sign_config_invalid",
            &[],
        );
    }
    signed(&release.sign_with(
        "own wording",
        "UTC0",
        &with(Some(approving(TAG_WORDING, ROLE_WORDING))),
    ));
}

#[test]
#[trace("FR-111-AC-11")]
fn the_published_schema_needs_a_meaning_in_every_list() {
    let read = |text: &str| serde_json::from_str::<Value>(text).expect("schema");
    let list = read(include_str!(
        "../engineering_assurance/schemas/release-records/ApprovingMeaningList.json"
    ));
    let meanings = read(include_str!(
        "../engineering_assurance/schemas/release-records/ReleaseApprovingMeanings.json"
    ));
    let registry = jsonschema::Registry::new()
        .add(list["$id"].as_str().expect("address"), &list)
        .expect("list schema")
        .prepare()
        .expect("registry");
    let validator = jsonschema::options()
        .with_registry(&registry)
        .build(&meanings)
        .expect("compiled schema");
    let valid = |tag: Value, role: Value| {
        validator.is_valid(&json!({"release_tag": tag, "roles": {"reviewer": role}}))
    };
    assert!(valid(json!([TAG_MEANING]), json!(["approved"])));
    assert!(!valid(json!([TAG_MEANING]), json!([])));
    assert!(!valid(json!([]), json!(["approved"])));
}

#[test]
#[trace("FR-111-AC-12")]
fn the_signed_set_says_what_the_release_was_admitted_on() {
    let release = Release::tagged_at(Some("2026-12-19T08:30:00Z"));
    release.list_signers("", "");
    let byproducts = |jti: &str, inputs: &Inputs| {
        let result = signed(&release.sign_with(jti, "UTC0", inputs));
        result["envelopes"][0]["statement"]["predicate"]["runDetails"]["byproducts"].clone()
    };
    let named = byproducts("named tests", &Inputs::default());
    assert_eq!(
        named,
        json!([
            {"name": "release-tag-approval", "annotations": {
                "approver": OWNER, "meaning": [TAG_MEANING],
                "claimed_time": "2026-12-19T08:30:00Z",
            }},
            {"name": "role-approval", "annotations": {
                "approver": APPROVER, "role": "reviewer", "meaning": "approved",
                "claimed_time": ROLE_TIME, "change_reference": "example/demo!1",
            }},
            {"name": "test-evidence", "annotations": {
                "signer": TEST_JOB, "result": "PASSED", "named_passed_tests": 1,
            }},
        ])
    );

    // The predicate lets a result name no test; the set must then say so.
    for (jti, tests) in [
        ("empty list", json!({"result": "PASSED", "passedTests": []})),
        ("no list", json!({"result": "PASSED"})),
    ] {
        let unnamed = byproducts(
            jti,
            &Inputs {
                tests,
                ..Inputs::default()
            },
        );
        let evidence = &unnamed[2]["annotations"];
        assert_eq!(evidence["named_passed_tests"], 0, "{jti}: {evidence}");
        assert_eq!(
            evidence["note"], "the test evidence names no test",
            "{jti}: {evidence}"
        );
    }
    for (jti, tests) in [
        (
            "failed",
            json!({"result": "FAILED", "passedTests": ["fixture"]}),
        ),
        (
            "no list of names",
            json!({"result": "PASSED", "passedTests": "fixture"}),
        ),
        (
            "a number as name",
            json!({"result": "PASSED", "passedTests": [1]}),
        ),
    ] {
        let inputs = Inputs {
            tests,
            ..Inputs::default()
        };
        assert_refused(
            &release.sign_with(jti, "UTC0", &inputs),
            "gitlab_release_sign_refused",
            &[],
        );
    }
}

/// Runs `gitlab-release-verify` on a set as a consumer does: an empty home, no
/// environment of the signing job, no token, no private key.
fn verify_set(release: &Release, request: &Value) -> Output {
    let home = release.path("consumer-home");
    fs::create_dir_all(&home).expect("home");
    Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["gitlab-release-verify", "--request", &request.to_string()])
        .current_dir(&home)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("PATH"))
        .env("HOME", &home)
        .output()
        .expect("gitlab-release-verify launches")
}

#[test]
#[trace("FR-111-AC-16")]
fn a_signed_set_is_verified_by_a_consumer_and_refused_when_anything_differs() {
    let release = Release::new();
    release.list_signers("", "");
    let set = signed(&release.sign_release("consumer", "UTC0"));
    fs::write(release.path("set.json"), set.to_string()).expect("set");
    let files = release.path("shipped");
    fs::create_dir(&files).expect("release files");
    fs::write(files.join("release.zip"), "artifact").expect("artifact");
    let list = fs::read_to_string(release.path("allowed_signers")).expect("signer list");
    fs::write(release.path("consumer_signers"), &list).expect("signer list");
    let request = json!({
        "protocol": "engineering-assurance.gitlab-release-verify-request/v1",
        "set_path": release.path("set.json"),
        "run_policy": release.receiver(None)["run_policy"],
        "allowed_signers_path": release.path("consumer_signers"),
        "principal": SIGNER,
        "commit_sha": release.commit,
        "artifact_root": files,
    });
    fs::remove_file(release.path(SIGNER)).expect("the private key is not needed");

    let verified = verify_set(&release, &request);
    let result: Value = serde_json::from_slice(&verified.stdout).expect("result JSON");
    assert_eq!(result["status"], "verified", "{verified:?}");

    let refused = |case: &str, request: &Value| {
        let output = verify_set(&release, request);
        assert!(!output.status.success(), "{case}: {output:?}");
        let text = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
        assert!(
            text.contains("gitlab_release_set_refused"),
            "{case}: {text}"
        );
    };
    let with = |member: &str, value: Value| {
        let mut changed = request.clone();
        changed[member] = value;
        changed
    };
    refused("another commit", &with("commit_sha", json!("0".repeat(40))));
    refused(
        "a missing signer list",
        &with("allowed_signers_path", json!(release.path("absent"))),
    );

    // The signer is revoked: its entry is gone from the consumer's list.
    let kept: String = list
        .lines()
        .filter(|line| !line.starts_with(SIGNER))
        .flat_map(|line| [line, "\n"])
        .collect();
    fs::write(release.path("consumer_signers"), kept).expect("signer list");
    refused("a revoked signer", &request);
    fs::write(release.path("consumer_signers"), &list).expect("signer list");

    fs::write(files.join("release.zip"), "changed").expect("artifact");
    refused("a changed file", &request);
}
