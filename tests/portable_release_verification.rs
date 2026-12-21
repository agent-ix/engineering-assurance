// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Shares one Git bundle between the native release verification jobs.
#![cfg(feature = "full")]

use std::{env, fs, path::Path, process::Command};

use ix_trace_rs::trace;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const TAG: &str = "v0.1.0-fixture";
const SIGNERS: &str = ".engineering-assurance/allowed_signers";
const RECORD_PATH: &str = "release/record.md";
const SNAPSHOT_PATH: &str = "release/snapshot.json";
const RECORD_ID: &str = "REL-PORTABLE";
const PRINCIPAL: &str = "fixture@example.invalid";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Provenance {
    os: String,
    architecture: String,
    git_version: String,
    ssh_version: String,
    tag_object: String,
    policy_commit: String,
    record_digest: String,
}

fn system_null_device() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

fn process(command: &mut Command) -> std::process::Output {
    let output = command.output().expect("fixture tool starts");
    assert!(output.status.success(), "{command:?}: {output:?}");
    output
}

fn git(repository: &Path, args: &[&str]) -> String {
    let output = process(
        Command::new("git")
            .current_dir(repository)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", system_null_device())
            .args(args),
    );
    String::from_utf8(output.stdout)
        .expect("git output")
        .trim_end()
        .to_owned()
}

fn create_bundle(out: &Path) {
    let temp = tempfile::tempdir().expect("fixtures");
    let repo = temp.path().join("source repository");
    fs::create_dir_all(repo.join(".engineering-assurance")).expect("policy directory");
    fs::create_dir_all(repo.join("release")).expect("release directory");
    fs::create_dir_all(out).expect("artifact directory");
    let key = temp.path().join("fixture-key");
    process(
        Command::new("ssh-keygen")
            .args(["-q", "-N", "", "-t", "ed25519", "-f"])
            .arg(&key),
    );
    let public = fs::read_to_string(key.with_extension("pub")).expect("fixture public key");
    fs::write(repo.join(SIGNERS), format!("{PRINCIPAL} {public}")).expect("allowed signers");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Fixture"]);
    git(&repo, &["config", "user.email", PRINCIPAL]);
    git(&repo, &["config", "user.useConfigOnly", "true"]);
    git(&repo, &["config", "gpg.format", "ssh"]);
    git(
        &repo,
        &["config", "user.signingkey", key.to_str().expect("key path")],
    );
    git(&repo, &["add", SIGNERS]);
    git(&repo, &["commit", "-qm", "trusted policy"]);
    let policy_commit = git(&repo, &["rev-parse", "HEAD"]);

    let record = format!(
        "---\nid: {RECORD_ID}\ntitle: Portable release\ntype: Release\nname: Portable release\n\
         baseline_commit: \"{policy_commit}\"\nsnapshot_path: {SNAPSHOT_PATH}\n\
         decision_owner: {PRINCIPAL}\n---\n\nPortable release fixture.\n"
    );
    fs::write(repo.join(RECORD_PATH), &record).expect("release record");
    fs::write(repo.join(SNAPSHOT_PATH), "{}\n").expect("release snapshot");
    git(&repo, &["add", RECORD_PATH, SNAPSHOT_PATH]);
    git(&repo, &["commit", "-qm", "fixture release"]);
    let blob = git(&repo, &["rev-parse", &format!("HEAD:{RECORD_PATH}")]);
    let record_digest = format!("git-blob:{blob}");
    let message = format!(
        "Portable release\n\nApproved-Record-Id: {RECORD_ID}\n\
         Approved-Record-Digest: {record_digest}\nSigned-off-meaning: approved for release"
    );
    git(&repo, &["tag", "-s", "-m", &message, TAG]);
    let tag_object = git(&repo, &["rev-parse", &format!("refs/tags/{TAG}")]);
    git(
        &repo,
        &[
            "bundle",
            "create",
            out.join("fixture.bundle").to_str().expect("bundle path"),
            "--all",
        ],
    );
    let ssh = process(Command::new("ssh").arg("-V"));
    let meta = Provenance {
        os: env::consts::OS.to_owned(),
        architecture: env::consts::ARCH.to_owned(),
        git_version: git(&repo, &["--version"]),
        ssh_version: String::from_utf8_lossy(&ssh.stderr).trim().to_owned(),
        tag_object,
        policy_commit,
        record_digest,
    };
    fs::write(
        out.join("provenance.json"),
        serde_json::to_vec_pretty(&meta).expect("provenance"),
    )
    .expect("write provenance");
}

fn verify_bundle(artifact: &Path, expect_macos: bool) {
    let temp = tempfile::tempdir().expect("test directory");
    let destination = temp.path().join("clone with spaces");
    git(
        temp.path(),
        &[
            "clone",
            "-q",
            artifact
                .join("fixture.bundle")
                .to_str()
                .expect("bundle path"),
            destination.to_str().expect("checkout path"),
        ],
    );
    let meta: Provenance =
        serde_json::from_slice(&fs::read(artifact.join("provenance.json")).expect("provenance"))
            .expect("valid provenance");
    if expect_macos {
        assert_eq!((&*meta.os, &*meta.architecture), ("macos", "aarch64"));
    }
    assert!(meta.git_version.starts_with("git version"));
    assert!(
        meta.ssh_version.contains("OpenSSH"),
        "{:?}",
        meta.ssh_version
    );
    assert_eq!(
        git(&destination, &["rev-parse", &format!("refs/tags/{TAG}")]),
        meta.tag_object
    );

    let committed_signers = format!("{}:{SIGNERS}", meta.policy_commit);
    let request = json!({
        "protocol":"engineering-assurance.release-verify-request/v1",
        "repository":destination, "tag":TAG, "record_path":RECORD_PATH,
        "allowed_signers":committed_signers,
    });
    let release = verdict("release-verify", &request);
    assert_eq!(release["status"], "released", "{release}");
    assert_eq!(release["approval"]["status"], "approved");
    assert_eq!(release["approver"], PRINCIPAL);
    assert_eq!(
        release["trust"]["allowed_signers_commit"],
        meta.policy_commit
    );

    let mut request = json!({
        "protocol":"engineering-assurance.approval-verify-request/v1",
        "repository":destination, "tag":TAG,
        "record_id":RECORD_ID, "record_digest":meta.record_digest,
        "allowed_signers":committed_signers,
    });
    let approval = verdict("approval-verify", &request);
    assert_eq!(approval["status"], "approved", "{approval}");
    assert_eq!(approval["tag_object_id"], meta.tag_object);
    assert_eq!(
        approval["trust"]["allowed_signers_commit"],
        meta.policy_commit
    );
    request["allowed_signers"] = json!(destination.join(SIGNERS));
    let by_path = verdict("approval-verify", &request);
    assert_eq!(by_path["status"], "approved", "{by_path}");
    assert_eq!(
        by_path["trust"]["allowed_signers_sha256"],
        approval["trust"]["allowed_signers_sha256"]
    );
}

fn verdict(command: &str, request: &Value) -> Value {
    let output = process(
        Command::new(env!("CARGO_BIN_EXE_engineering-assurance")).args([
            command,
            "--request",
            &request.to_string(),
        ]),
    );
    serde_json::from_slice(&output.stdout).expect("verdict JSON")
}

#[test]
#[trace("FR-036-AC-1", "FR-037-AC-26", "FR-041-AC-1", "FR-047-AC-19")]
fn native_release_and_approval_verify_the_same_bundle() {
    let artifact = tempfile::tempdir().expect("temporary artifact");
    match env::var("EA_PORTABLE_RELEASE_PHASE").as_deref() {
        Ok("produce") | Ok("verify") => {
            let production = env::var("EA_PORTABLE_RELEASE_PHASE").as_deref() == Ok("produce");
            let dir = env::var_os("EA_PORTABLE_RELEASE_ARTIFACT").expect("artifact path");
            let dir = Path::new(&dir);
            if production {
                assert_eq!((env::consts::OS, env::consts::ARCH), ("macos", "aarch64"));
                create_bundle(dir);
            }
            verify_bundle(dir, true);
        }
        Err(env::VarError::NotPresent) => {
            create_bundle(artifact.path());
            verify_bundle(artifact.path(), false);
        }
        _ => panic!("unknown release qualification phase"),
    }
}
