// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Focused behavioral checks for release-attestation workflow policy.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use ix_trace_rs::trace;
use serde_json::Value;

fn repository_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn workflow() -> Value {
    let path = repository_root().join(".github/workflows/release-attestation.yml");
    let bytes = fs::read(path).expect("release-attestation workflow exists");
    yaml_serde::from_slice(&bytes).expect("release-attestation workflow parses")
}

fn git(repo: &Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git starts");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn release_verify_script() -> String {
    let reusable = workflow();
    let steps = reusable["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    steps
        .iter()
        .find(|step| step["name"] == "Verify the signed release tag against protected policy")
        .expect("release-verify workflow step")["run"]
        .as_str()
        .expect("release-verify script")
        .to_owned()
}

#[trace("FR-067-AC-3", "FR-067-AC-16")]
#[test]
fn release_verification_reads_allowed_signers_from_the_protected_base() {
    let temp = tempfile::tempdir().expect("temporary directory");
    let protected_base = temp.path().join("protected-base");
    fs::create_dir(&protected_base).expect("protected-base directory");
    git(&protected_base, &["init", "-q"]);
    git(&protected_base, &["config", "user.name", "Fixture"]);
    git(
        &protected_base,
        &["config", "user.email", "fixture@example.test"],
    );
    fs::write(protected_base.join("allowed_signers"), "protected signer\n")
        .expect("protected policy");
    git(&protected_base, &["add", "allowed_signers"]);
    git(&protected_base, &["commit", "-q", "-m", "protected policy"]);

    let source = temp.path().join("source");
    fs::create_dir(&source).expect("source directory");
    git(&source, &["init", "-q"]);
    fs::write(source.join("allowed_signers"), "tag-commit signer\n").expect("tag policy");
    assert_eq!(
        fs::read(source.join("allowed_signers")).expect("tag policy contents"),
        b"tag-commit signer\n"
    );

    let runner_temp = temp.path().join("runner-temp");
    let tooling = runner_temp.join("ea-tooling");
    fs::create_dir_all(&tooling).expect("tooling directory");
    let observed_request = temp.path().join("observed-request.json");
    let executable = tooling.join("engineering-assurance");
    let fake_source = temp.path().join("fake-verifier.rs");
    fs::write(
        &fake_source,
        "use std::{env, fs};\n\
         fn main() {\n\
             let args = env::args().collect::<Vec<_>>();\n\
             let request_index = args.iter().position(|arg| arg == \"--request\").expect(\"request flag\");\n\
             fs::write(env::var_os(\"OBSERVED_REQUEST\").expect(\"observed request path\"), &args[request_index + 1]).expect(\"write request\");\n\
             println!(\"{{\\\"status\\\":\\\"released\\\",\\\"signer_current_until\\\":\\\"2030-01-02T03:04:05Z\\\"}}\");\n\
         }\n",
    )
    .expect("Rust fake verifier source");
    let compilation = Command::new("rustc")
        .args(["--edition=2024"])
        .arg(&fake_source)
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("rustc starts for fake verifier");
    assert!(
        compilation.status.success(),
        "fake verifier compilation failed: {}",
        String::from_utf8_lossy(&compilation.stderr)
    );

    let output = Command::new("bash")
        .arg("-euo")
        .arg("pipefail")
        .arg("-c")
        .arg(release_verify_script())
        .current_dir(temp.path())
        .env("RUNNER_TEMP", &runner_temp)
        .env("INPUT_TAG", "v1.2.3")
        .env("RECORD_PATH", "release/record.md")
        .env("ALLOWED_SIGNERS_PATH", "allowed_signers")
        .env("GITHUB_WORKSPACE", temp.path())
        .env("GITHUB_OUTPUT", temp.path().join("github-output"))
        .env("GITHUB_RUN_ATTEMPT", "1")
        .env("OBSERVED_REQUEST", &observed_request)
        .output()
        .expect("release-verify workflow step starts");
    assert!(
        output.status.success(),
        "workflow step failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let request: Value =
        serde_json::from_slice(&fs::read(observed_request).expect("request received by verifier"))
            .expect("verifier request JSON");
    let base_commit = String::from_utf8(git(&protected_base, &["rev-parse", "HEAD"]).stdout)
        .expect("base commit is UTF-8")
        .trim()
        .to_owned();
    assert_eq!(
        request["allowed_signers"],
        format!("{base_commit}:allowed_signers")
    );
    assert_eq!(
        request["approving_meanings"],
        format!("{base_commit}:.engineering-assurance/release-meanings.json")
    );
    // The address resolves to the protected bytes in the repository the request
    // names, whose own `allowed_signers` differs. `release_verify_cli` runs this
    // step with the real verifier.
    let requested = Path::new(
        request["repository"]
            .as_str()
            .expect("requested repository"),
    );
    assert_eq!(requested, source);
    let address = request["allowed_signers"].as_str().expect("trust address");
    assert_eq!(
        git(requested, &["show", address]).stdout,
        b"protected signer\n"
    );
}
