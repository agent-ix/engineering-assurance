// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `release-setup` and `release` (FR-093, FR-094)
//! against real git, a real `ix-flow` and fictional software ed25519 keys made
//! inside each test.

use std::{
    ffi::{OsStr, OsString},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

use engineering_assurance::release::{MAX_SBOM_BYTES, SBOM_MEDIA_TYPE};
use ix_trace_rs::trace;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(feature = "real-tool-tests")]
#[path = "support/quoin_releases.rs"]
mod quoin_releases;
#[path = "support/second_signature.rs"]
mod second;
#[path = "support/temporary_folder.rs"]
mod temporary_folder;

const OWNER: &str = "owner@example.test";
const NAME: &str = "Service";
const TAG: &str = "v0.0.1";
const SBOM_PATH: &str = "release/shipped.cdx.json";
const SBOM: &[u8] =
    b"{\"bomFormat\":\"CycloneDX\",\"specVersion\":\"1.7\",\"version\":1,\"components\":[]}\n";
/// What `quoin anomaly report spec --json` printed, with exit status 1, for a
/// repository of two anomalies and one document Quoin could not read.
const QUOIN_REPORT: &str = include_str!("fixtures/quoin-anomaly-report/with-unreadable.json");
const EMPTY_REPORT: &str = "{\"anomalies\":[]}\n";
/// Numbers the stand-in `quoin` directories of the default report.
static RUNS: AtomicUsize = AtomicUsize::new(0);

struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn repo(&self) -> PathBuf {
        self.path("repo")
    }

    fn key(&self) -> PathBuf {
        self.path("key")
    }
}

fn run(program: &str, directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("program starts");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

fn git(repo: &Path, arguments: &[&str]) -> String {
    run("git", repo, arguments)
}

fn keygen(directory: &Path, name: &str) {
    run(
        "ssh-keygen",
        directory,
        &["-q", "-t", "ed25519", "-N", "", "-f", name],
    );
}

/// A repository and signing key, with a baseline when an email is configured.
fn fixture(with_email: bool) -> Fixture {
    let root = tempfile::tempdir().expect("tempdir");
    let fixture = Fixture { root };
    keygen(fixture.root.path(), "key");
    let repo = fixture.repo();
    fs::create_dir(&repo).expect("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Owner"]);
    if !with_email {
        return fixture;
    }
    git(&repo, &["config", "user.email", OWNER]);
    fs::write(repo.join("a.md"), "item\n").expect("item");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "baseline"]);
    fixture
}

fn cli_command(repo: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command
        .args(arguments)
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    command
}

fn cli(repo: &Path, arguments: &[&str]) -> Output {
    cli_command(repo, arguments)
        .output()
        .expect("command starts")
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("JSON line: {output:?}"))
}

fn skill_root() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("engineering_assurance/skills/assurance-onboarding")
        .canonicalize()
        .expect("skill")
        .display()
        .to_string()
}

fn setup(fixture: &Fixture) {
    let key = fixture.key();
    let output = cli(
        &fixture.repo(),
        &[
            "release-setup",
            "--reuse",
            "--key",
            &key.display().to_string(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    git(&fixture.repo(), &["add", ".engineering-assurance"]);
    git(
        &fixture.repo(),
        &["commit", "-q", "-m", "trust the release key"],
    );
}

/// A stand-in `quoin` that records its arguments and directory, prints `output`
/// and exits with `status`, as `quoin anomaly report --json` does. Returns its path.
fn fake_quoin(fixture: &Fixture, label: &str, output: &str, status: i32) -> String {
    let directory = fixture.path(&format!("quoin-{label}"));
    fs::create_dir(&directory).expect("stand-in directory");
    fs::write(directory.join("out"), output).expect("output");
    let script = directory.join("quoin");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nd=${{0%/*}}\nprintf '%s\\n' \"$@\" > \"$d/argv\"\npwd -P > \"$d/cwd\"\ncat \"$d/out\"\nexit {status}\n"
        ),
    )
    .expect("stand-in");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    script.display().to_string()
}

/// `release` with the empty report and the name `Service` unless `extra` sets them.
fn release_invocation(fixture: &Fixture, directory: &Path, extra: &[&str]) -> Command {
    let skill = skill_root();
    let label = format!("default{}", RUNS.fetch_add(1, Ordering::Relaxed));
    let quoin = fake_quoin(fixture, &label, EMPTY_REPORT, 0);
    let mut arguments = vec!["release", TAG, "--skill-root", &skill];
    if !extra.contains(&"--name") {
        arguments.extend(["--name", NAME]);
    }
    if !extra.contains(&"--quoin") {
        arguments.extend(["--quoin", &quoin]);
    }
    arguments.extend_from_slice(extra);
    cli_command(directory, &arguments)
}

fn release_in(fixture: &Fixture, directory: &Path, extra: &[&str]) -> Output {
    release_invocation(fixture, directory, extra)
        .output()
        .expect("release starts")
}

fn flow_that_changes_the_sbom(fixture: &Fixture, shown: &str) -> PathBuf {
    let inherited = std::env::var_os("PATH").expect("PATH");
    let program = std::env::split_paths(&inherited)
        .map(|dir| dir.join("ix-flow"))
        .find(|path| path.is_file())
        .expect("real ix-flow");
    fs::write(
        fixture.path("real-ix-flow"),
        program.as_os_str().as_encoded_bytes(),
    )
    .expect("ix-flow path");
    fs::write(fixture.path("expected-display"), shown).expect("expected release diagnostics");
    let shim = fixture.path("ix-flow-mutation");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let built = Command::new(rustc)
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/release_ix_flow_sbom_change.rs"),
        )
        .arg("-o")
        .arg(&shim)
        .output()
        .expect("build ix-flow fixture");
    assert!(built.status.success(), "{built:?}");
    shim
}

fn release(fixture: &Fixture, extra: &[&str]) -> Output {
    release_in(fixture, &fixture.repo(), extra)
}

fn refused(output: &Output, code: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(json(output)["code"], code, "{output:?}");
}

fn local_tags(repo: &Path) -> String {
    git(repo, &["tag", "--list"])
}

#[trace("FR-093-AC-1")]
#[test]
fn release_setup_reuses_a_key_lists_it_and_configures_git_idempotently() {
    let fixture = fixture(true);
    let key = fixture.key().display().to_string();
    let public = fs::read_to_string(fixture.path("key.pub")).expect("public key");
    let mut fields = public.split_whitespace();
    let expected = format!(
        "{OWNER} {} {}\n",
        fields.next().expect("type"),
        fields.next().expect("body")
    );

    let first = cli(
        &fixture.repo(),
        &["release-setup", "--reuse", "--key", &key],
    );
    assert!(first.status.success(), "{first:?}");
    let result = json(&first);
    assert_eq!(result["allowed_signers_change"], "added");
    assert_eq!(result["key_generated"], false);
    assert_eq!(result["key_passphrase"], "none");
    let signers = fixture
        .repo()
        .join(".engineering-assurance/allowed_signers");
    assert_eq!(fs::read_to_string(&signers).expect("signers"), expected);
    assert_eq!(
        git(&fixture.repo(), &["config", "--local", "gpg.format"]),
        "ssh"
    );
    assert_eq!(
        git(&fixture.repo(), &["config", "--local", "user.signingkey"]),
        key
    );

    let second = cli(
        &fixture.repo(),
        &["release-setup", "--reuse", "--key", &key],
    );
    assert!(second.status.success(), "{second:?}");
    assert_eq!(json(&second)["allowed_signers_change"], "present");
    assert_eq!(fs::read_to_string(&signers).expect("signers"), expected);
}

/// A stand-in `ssh-keygen` that records its arguments and writes a key pair.
const KEYGEN_STAND_IN: &str = r#"#!/bin/sh
d=${0%/*}
[ "$1" = "-y" ] && exit 0
printf '%s\n' "$@" > "$d/argv"
echo run >> "$d/runs"
prev=
for a in "$@"; do
  [ "$prev" = "-f" ] && f=$a
  prev=$a
done
: > "$f"
echo "ssh-ed25519 AAAAFIXTUREKEY comment" > "$f.pub"
"#;

#[trace("FR-093-AC-2", "FR-093-CON-1")]
#[test]
fn release_setup_passes_any_key_type_to_ssh_keygen_unchanged() {
    let fixture = fixture(true);
    let bin = fixture.path("bin");
    fs::create_dir(&bin).expect("bin");
    let script = bin.join("ssh-keygen");
    fs::write(&script, KEYGEN_STAND_IN).expect("stand-in");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    let path = std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(
        &std::env::var_os("PATH").expect("PATH"),
    )))
    .expect("PATH");
    let key = fixture.path("generated").display().to_string();
    let untouched = fixture.path("existing");
    fs::write(&untouched, "private key bytes\n").expect("existing key");
    let stamp = |path: &Path| {
        let metadata = fs::metadata(path).expect("metadata");
        (
            fs::read(path).expect("bytes"),
            metadata.modified().expect("mtime"),
        )
    };
    let before = stamp(&untouched);

    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["release-setup", "--key-type", "pq-future-sk", "--key", &key])
        .current_dir(fixture.repo())
        .env("PATH", &path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("command starts");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["key_generated"], true);
    assert_eq!(
        fs::read_to_string(bin.join("argv")).expect("argv"),
        format!("-t\npq-future-sk\n-O\nresident\n-O\nverify-required\n-f\n{key}\n")
    );

    let again = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["release-setup", "--key-type", "pq-future-sk", "--key", &key])
        .current_dir(fixture.repo())
        .env("PATH", &path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("command starts");
    refused(&again, "release_setup_key_exists");
    let existing = untouched.display().to_string();
    let kept = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args([
            "release-setup",
            "--key-type",
            "pq-future-sk",
            "--key",
            &existing,
        ])
        .current_dir(fixture.repo())
        .env("PATH", &path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("command starts");
    refused(&kept, "release_setup_key_exists");
    assert_eq!(stamp(&untouched), before);
    assert_eq!(
        fs::read_to_string(bin.join("runs"))
            .expect("runs")
            .lines()
            .count(),
        1
    );
}

/// `release-setup` with no terminal, making a software key at `key`. The
/// program that `ssh-keygen` asks for a passphrase answers `passphrase`.
fn setup_without_a_terminal(fixture: &Fixture, key: &str, passphrase: &str) -> Output {
    let askpass = fixture.path(&format!("askpass-{}", passphrase.len()));
    fs::write(&askpass, format!("#!/bin/sh\necho '{passphrase}'\n")).expect("askpass");
    fs::set_permissions(&askpass, fs::Permissions::from_mode(0o755)).expect("mode");
    cli_command(
        &fixture.repo(),
        &["release-setup", "--key-type", "ed25519", "--key", key],
    )
    .env("SSH_ASKPASS", &askpass)
    .env("SSH_ASKPASS_REQUIRE", "force")
    .stdin(Stdio::null())
    .output()
    .expect("command starts")
}

#[trace("FR-093-AC-6")]
#[test]
fn release_setup_says_when_the_key_it_made_has_no_passphrase() {
    let fixture = fixture(true);
    let open = fixture.path("open").display().to_string();
    let output = setup_without_a_terminal(&fixture, &open, "");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("has no passphrase"), "{stderr}");
    assert!(
        stderr.contains(&format!("ssh-keygen -p -f \"{open}\"")),
        "{stderr}"
    );
    assert_eq!(json(&output)["key_passphrase"], "none");

    let locked = fixture.path("locked").display().to_string();
    let output = setup_without_a_terminal(&fixture, &locked, "fictional-passphrase");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("warning:"), "{stderr}");
    assert_eq!(json(&output)["key_passphrase"], "set");

    // A reused key is checked in the same way.
    let reuse = |key: &str| cli(&fixture.repo(), &["release-setup", "--reuse", "--key", key]);
    let output = reuse(&open);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["key_passphrase"], "none");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("has no passphrase"), "{stderr}");

    // A public key with no private key file cannot be checked.
    let lone = fixture.path("lone").display().to_string();
    fs::copy(format!("{open}.pub"), format!("{lone}.pub")).expect("public key");
    let output = reuse(&lone);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["key_passphrase"], "unknown");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("may have no passphrase"), "{stderr}");

    // A refusal after the check keeps the warning.
    let signers = fixture
        .repo()
        .join(".engineering-assurance/allowed_signers");
    fs::remove_file(&signers).expect("signers");
    fs::create_dir(&signers).expect("a directory where the list belongs");
    let output = reuse(&open);
    refused(&output, "release_setup_io_failed");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("has no passphrase"), "{stderr}");
}

#[trace("FR-093-AC-3")]
#[test]
fn release_setup_refusals_change_nothing() {
    let fixture = fixture(true);
    let repo = fixture.repo();
    let missing = fixture.path("absent").display().to_string();
    refused(
        &cli(&repo, &["release-setup", "--reuse", "--key", &missing]),
        "release_setup_key_missing",
    );
    let key = fixture.key().display().to_string();
    refused(
        &cli(
            &repo,
            &[
                "release-setup",
                "--reuse",
                "--key",
                &key,
                "--principal",
                "a b",
            ],
        ),
        "release_setup_principal_invalid",
    );
    let bare = self::fixture(false);
    refused(
        &cli(
            &bare.repo(),
            &[
                "release-setup",
                "--reuse",
                "--key",
                &bare.key().display().to_string(),
            ],
        ),
        "release_setup_principal_missing",
    );
    // A file where the key directory belongs.
    let blocker = fixture.path("blocker");
    fs::write(&blocker, "").expect("blocker");
    let below = blocker.join("key").display().to_string();
    refused(
        &cli(&repo, &["release-setup", "--key", &below]),
        "release_setup_io_failed",
    );
    for checked in [&repo, &bare.repo()] {
        assert!(!checked.join(".engineering-assurance").exists());
        let configured = Command::new("git")
            .args(["config", "--local", "gpg.format"])
            .current_dir(checked)
            .output()
            .expect("git");
        assert!(!configured.status.success());
    }
}

#[trace("FR-094-AC-1")]
#[test]
fn release_builds_a_one_parent_commit_and_a_verified_tag_without_moving_the_branch() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let head = git(&repo, &["rev-parse", "HEAD"]);

    let output = release(&fixture, &["--no-push"]);
    assert!(output.status.success(), "{output:?}");
    let result = json(&output);
    assert_eq!(result["status"], "released");
    assert_eq!(result["pushed"], false);
    assert_eq!(result["baseline_commit"], head);

    let release_commit = git(&repo, &["rev-parse", &format!("{TAG}^{{commit}}")]);
    assert_eq!(result["release_commit"], release_commit);
    assert_eq!(
        git(
            &repo,
            &["rev-list", "--parents", "-n", "1", &release_commit]
        ),
        format!("{release_commit} {head}")
    );
    assert_eq!(
        git(&repo, &["diff", "--name-status", &head, &release_commit]),
        format!("A\trelease/{TAG}.md\nA\trelease/{TAG}.snapshot.json")
    );
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&repo, &["rev-parse", "main"]), head);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    assert_eq!(git(&repo, &["cat-file", "-t", TAG]), "tag");
}

#[trace("FR-094-AC-9")]
#[test]
fn release_presents_and_commits_the_exact_sbom_it_verifies() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let baseline = git(&repo, &["rev-parse", "HEAD"]);
    let source = fixture.path("input.json");
    fs::write(&source, SBOM).expect("SBOM input");
    let digest = format!("sha256:{:x}", Sha256::digest(SBOM));
    let shown = format!(
        "Release SBOM\n  Artifact: {SBOM_PATH:?}\n  Media type: {SBOM_MEDIA_TYPE}\n  Digest: {digest}\n"
    );
    let flow = flow_that_changes_the_sbom(&fixture, &shown);
    let diagnostics = fixture.path("release-stderr");
    let stderr = fs::File::create(&diagnostics).expect("release diagnostic file");
    let output = release_invocation(
        &fixture,
        &repo,
        &[
            "--no-push",
            "--ix-flow",
            flow.to_str().expect("ix-flow fixture path"),
            "--sbom",
            source.to_str().expect("source path"),
            "--sbom-path",
            SBOM_PATH,
        ],
    )
    .stderr(Stdio::from(stderr))
    .output()
    .expect("release starts");
    let diagnostics = fs::read_to_string(diagnostics).expect("release diagnostics");
    assert!(output.status.success(), "{output:?}\n{diagnostics}");
    assert!(diagnostics.contains(&shown), "{diagnostics}");
    assert_eq!(
        fs::read(source).expect("mutated SBOM"),
        b"changed after presentation\n"
    );
    let result = json(&output);
    let commit = result["release_commit"].as_str().expect("release commit");
    assert_eq!(
        git(&repo, &["rev-parse", &format!("{TAG}^{{commit}}")]),
        commit
    );
    let changes = git(&repo, &["diff", "--name-status", &baseline, commit]);
    assert_eq!(
        changes,
        format!("A\t{SBOM_PATH}\nA\trelease/{TAG}.md\nA\trelease/{TAG}.snapshot.json")
    );
    let blob = Command::new("git")
        .current_dir(&repo)
        .args(["cat-file", "blob", &format!("{commit}:{SBOM_PATH}")])
        .output()
        .expect("SBOM blob");
    assert!(blob.status.success(), "{blob:?}");
    assert_eq!(blob.stdout, SBOM);
    let expected = json!({
        "artifact_ref": SBOM_PATH,
        "media_type": SBOM_MEDIA_TYPE,
        "digest": digest,
    });
    let state_dir = repo.join(".git/engineering-assurance/release");
    let run_id = format!("release-{TAG}-{}", &baseline[..12]);
    let status = run(
        "ix-flow",
        &repo,
        &[
            "status",
            &run_id,
            "--state-dir",
            state_dir.to_str().expect("state path"),
            "--json",
        ],
    );
    let status: Value = serde_json::from_str(&status).expect("release decision state");
    assert_eq!(
        status["data"]["items"]["release_presentation"][0]["sbom_artifact"],
        expected
    );
    let verified = cli(
        &repo,
        &[
            "release-verify",
            "--request",
            &json!({
                "protocol": "engineering-assurance.release-verify-request/v1",
                "repository": repo,
                "tag": TAG,
                "record_path": format!("release/{TAG}.md"),
                "allowed_signers": repo.join(".engineering-assurance/allowed_signers"),
            })
            .to_string(),
        ],
    );
    assert!(verified.status.success(), "{verified:?}");
    let verified = json(&verified);
    assert_eq!(verified["status"], "released", "{verified}");
    assert_eq!(verified["release_commit"], commit);
    assert_eq!(verified["release"]["sbom_artifact"], expected);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), baseline);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
}

#[trace("FR-094-AC-10")]
#[test]
fn release_refuses_bad_sbom_sources_and_targets_before_signing() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let baseline = git(&repo, &["rev-parse", "HEAD"]);
    let source = fixture.path("input.json");
    let oversized = fixture.path("oversized.json");
    let missing = fixture.path("missing.json");
    fs::write(&source, SBOM).expect("SBOM input");
    fs::File::create(&oversized)
        .expect("oversized input")
        .set_len(MAX_SBOM_BYTES + 1)
        .expect("oversized length");
    let path = source.to_str().expect("source path");
    for options in [["--sbom", path], ["--sbom-path", SBOM_PATH]] {
        let output = release(&fixture, &["--no-push", options[0], options[1]]);
        assert!(!output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("required"));
    }
    for source in [oversized.as_path(), missing.as_path(), fixture.root.path()] {
        let output = release(
            &fixture,
            &[
                "--no-push",
                "--sbom",
                source.to_str().expect("source path"),
                "--sbom-path",
                SBOM_PATH,
            ],
        );
        refused(&output, "release_input_unreadable");
    }
    for target in [
        "../other.json",
        "a.md",
        "a.md/subdirectory/shipped.cdx.json",
        "release",
        "release/v0.0.1.md",
        "release/v0.0.1.md/shipped.cdx.json",
        "release/v0.0.1.snapshot.json",
    ] {
        let output = release(
            &fixture,
            &["--no-push", "--sbom", path, "--sbom-path", target],
        );
        refused(&output, "release_sbom_path_invalid");
    }
    assert_eq!(local_tags(&repo), "");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), baseline);
    assert!(!repo.join(".git/engineering-assurance/release").exists());
}

#[trace("FR-094-AC-10")]
#[test]
fn release_refuses_an_sbom_path_below_an_uninitialized_submodule() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let gitlink = "vendor/dependency";
    let absent_commit = "f".repeat(git(&repo, &["rev-parse", "HEAD"]).len());
    fs::create_dir_all(repo.join(gitlink)).expect("uninitialized submodule directory");
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{absent_commit},{gitlink}"),
        ],
    );
    git(&repo, &["commit", "-q", "-m", "add a submodule pointer"]);
    let baseline = git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(
        git(&repo, &["ls-tree", "HEAD", "--", gitlink]),
        format!("160000 commit {absent_commit}\t{gitlink}"),
    );
    let object_check = Command::new("git")
        .current_dir(&repo)
        .args(["cat-file", "-e", &absent_commit])
        .output()
        .expect("check absent object");
    assert!(!object_check.status.success(), "{object_check:?}");
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");

    let source = fixture.path("input.json");
    fs::write(&source, SBOM).expect("SBOM input");
    let nested = format!("{gitlink}/evidence/shipped.cdx.json");
    let output = release(
        &fixture,
        &[
            "--no-push",
            "--sbom",
            source.to_str().expect("source path"),
            "--sbom-path",
            &nested,
        ],
    );
    refused(&output, "release_sbom_path_invalid");
    assert_eq!(local_tags(&repo), "");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), baseline);
    assert!(!repo.join(".git/engineering-assurance/release").exists());
}

#[trace("FR-094-AC-2")]
#[test]
fn release_pushes_only_the_verified_tag() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let remote = fixture.path("remote.git");
    run(
        "git",
        fixture.root.path(),
        &["init", "-q", "--bare", "remote.git"],
    );
    git(
        &repo,
        &["remote", "add", "origin", &remote.display().to_string()],
    );
    // The person's own configuration must not widen the push.
    git(&repo, &["config", "push.followTags", "true"]);
    git(
        &repo,
        &["tag", "-a", "older", "-m", "an unpushed annotated tag"],
    );

    let output = release(&fixture, &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["pushed"], true);
    let refs = run("git", &remote, &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs, format!("refs/tags/{TAG}"));
}

#[trace("FR-094-AC-3")]
#[test]
fn release_refuses_a_dirty_tree_an_existing_tag_and_an_unlisted_signer() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let remote = fixture.path("remote.git");
    run(
        "git",
        fixture.root.path(),
        &["init", "-q", "--bare", "remote.git"],
    );
    git(
        &repo,
        &["remote", "add", "origin", &remote.display().to_string()],
    );

    fs::write(repo.join("scratch.txt"), "untracked\n").expect("scratch");
    refused(
        &release(&fixture, &["--no-push"]),
        "release_working_tree_dirty",
    );
    fs::remove_file(repo.join("scratch.txt")).expect("remove");

    refused(
        &release(
            &fixture,
            &["--no-push", "--decision-owner", "other@example.test"],
        ),
        "release_signer_not_listed",
    );
    keygen(fixture.root.path(), "stranger");
    git(
        &repo,
        &[
            "config",
            "user.signingkey",
            &fixture.path("stranger").display().to_string(),
        ],
    );
    refused(
        &release(&fixture, &["--no-push"]),
        "release_signer_not_listed",
    );
    git(
        &repo,
        &[
            "config",
            "user.signingkey",
            &fixture.key().display().to_string(),
        ],
    );

    git(
        &repo,
        &["push", "-q", "origin", &format!("HEAD:refs/tags/{TAG}")],
    );
    refused(&release(&fixture, &[]), "release_tag_exists");
    assert_eq!(local_tags(&repo), "");
    git(&repo, &["tag", TAG]);
    refused(&release(&fixture, &["--no-push"]), "release_tag_exists");
    assert_eq!(
        run("git", &remote, &["for-each-ref", "--format=%(refname)"]),
        format!("refs/tags/{TAG}")
    );
}

#[trace("FR-094-AC-4")]
#[test]
fn release_removes_a_tag_that_does_not_verify_and_pushes_nothing() {
    let fixture = fixture(true);
    let repo = fixture.repo();
    let remote = fixture.path("remote.git");
    run(
        "git",
        fixture.root.path(),
        &["init", "-q", "--bare", "remote.git"],
    );
    git(
        &repo,
        &["remote", "add", "origin", &remote.display().to_string()],
    );
    let public = fs::read_to_string(fixture.path("key.pub")).expect("public key");
    let mut fields = public.split_whitespace();
    let line = format!(
        "{OWNER} namespaces=\"other\" {} {}\n",
        fields.next().expect("type"),
        fields.next().expect("body")
    );
    fs::create_dir_all(repo.join(".engineering-assurance")).expect("directory");
    fs::write(repo.join(".engineering-assurance/allowed_signers"), line).expect("signers");
    git(&repo, &["config", "gpg.format", "ssh"]);
    git(
        &repo,
        &[
            "config",
            "user.signingkey",
            &fixture.key().display().to_string(),
        ],
    );
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "restrict the key"]);

    refused(&release(&fixture, &[]), "release_not_verified");
    assert_eq!(local_tags(&repo), "");
    assert_eq!(
        run("git", &remote, &["for-each-ref", "--format=%(refname)"]),
        ""
    );
}

#[trace("FR-094-AC-5")]
#[test]
fn release_refuses_a_bad_tag_name_and_a_shallow_clone() {
    let fixture = fixture(true);
    setup(&fixture);
    let skill = skill_root();
    for name in ["a/b", "bad name", ".hidden"] {
        let output = cli(
            &fixture.repo(),
            &[
                "release",
                name,
                "--name",
                NAME,
                "--skill-root",
                &skill,
                "--no-push",
            ],
        );
        refused(&output, "release_tag_invalid");
    }
    let dashed = cli(
        &fixture.repo(),
        &[
            "release",
            "--name",
            NAME,
            "--skill-root",
            &skill,
            "--no-push",
            "--",
            "-v1",
        ],
    );
    refused(&dashed, "release_tag_invalid");
    let shallow = fixture.path("shallow");
    run(
        "git",
        fixture.root.path(),
        &[
            "clone",
            "-q",
            "--depth=1",
            &format!("file://{}", fixture.repo().display()),
            "shallow",
        ],
    );
    refused(
        &release_in(&fixture, &shallow, &["--no-push"]),
        "release_repository_shallow",
    );
    assert_eq!(local_tags(&shallow), "");
    assert_eq!(local_tags(&fixture.repo()), "");
}

#[trace("FR-094-AC-6")]
#[test]
fn release_runs_quoin_at_the_clean_head_and_refuses_every_listed_entry_not_accepted() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let head = git(&repo, &["rev-parse", "HEAD"]);
    // Quoin exits 1 when the report has an unreadable entry and still writes it.
    let quoin = fake_quoin(&fixture, "real", QUOIN_REPORT, 1);
    let quoin_dir = Path::new(&quoin).parent().expect("directory").to_owned();

    let refusal = release(&fixture, &["--no-push", "--quoin", &quoin]);
    refused(&refusal, "anomaly_not_accepted");
    let message = json(&refusal)["message"]
        .as_str()
        .expect("message")
        .to_owned();
    for entry in ["AN-001", "AN-002", "spec/AN-003.md"] {
        assert!(message.contains(entry), "{message}");
    }
    assert_eq!(
        fs::read_to_string(quoin_dir.join("argv")).expect("argv"),
        "anomaly\nreport\n--json\n"
    );
    assert_eq!(
        fs::read_to_string(quoin_dir.join("cwd"))
            .expect("cwd")
            .trim(),
        repo.canonicalize()
            .expect("canonical")
            .display()
            .to_string()
    );
    assert_eq!(local_tags(&repo), "");

    // Naming only the anomalies leaves the unreadable path unnamed.
    let partial = release(
        &fixture,
        &[
            "--no-push",
            "--quoin",
            &quoin,
            "--accept-anomaly",
            "AN-001",
            "--accept-anomaly",
            "AN-002",
        ],
    );
    refused(&partial, "anomaly_not_accepted");
    assert!(
        json(&partial)["message"]
            .as_str()
            .expect("message")
            .contains("spec/AN-003.md")
    );
    refused(
        &release(
            &fixture,
            &["--no-push", "--quoin", &quoin, "--accept-anomaly", "AN-404"],
        ),
        "accepted_anomaly_unknown",
    );
    assert_eq!(local_tags(&repo), "");

    let accepted = release(
        &fixture,
        &[
            "--no-push",
            "--quoin",
            &quoin,
            "--accept-anomaly",
            "AN-001",
            "--accept-anomaly",
            "AN-002",
            "--accept-anomaly",
            "spec/AN-003.md",
        ],
    );
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(json(&accepted)["status"], "released");
    assert_eq!(json(&accepted)["baseline_commit"], head);
    let record = git(&repo, &["show", &format!("{TAG}:release/{TAG}.md")]);
    assert!(
        record.contains(
            "accepted_anomalies:\n  - \"AN-001\"\n  - \"AN-002\"\n  - \"spec/AN-003.md\"\n---"
        ),
        "{record}"
    );
    assert!(
        record.contains(&format!("baseline_commit: \"{head}\"\n")),
        "{record}"
    );
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
}

#[trace("FR-094-AC-6")]
#[test]
fn release_refuses_a_quoin_that_does_not_run_or_prints_no_json_object() {
    let fixture = fixture(true);
    setup(&fixture);
    let missing = fixture.path("no-such-quoin").display().to_string();
    refused(
        &release(&fixture, &["--no-push", "--quoin", &missing]),
        "release_input_unreadable",
    );
    for (label, output) in [("text", "not json\n"), ("array", "[1]\n"), ("empty", "")] {
        let quoin = fake_quoin(&fixture, label, output, 0);
        refused(
            &release(&fixture, &["--no-push", "--quoin", &quoin]),
            "release_input_unreadable",
        );
    }
    let report = fixture.path("evidence.json");
    fs::write(&report, "not json").expect("file");
    let value = json(&release(
        &fixture,
        &[
            "--no-push",
            "--evidence-status",
            &report.display().to_string(),
        ],
    ));
    assert_eq!(value["code"], "release_input_unreadable", "{value}");
    assert!(
        value["message"]
            .as_str()
            .expect("message")
            .contains("evidence.json"),
        "{value}"
    );
    assert_eq!(local_tags(&fixture.repo()), "");
}

/// A stand-in `quoin` whose whole run is `script`. Returns its path.
fn quoin_running(fixture: &Fixture, label: &str, script: &str) -> String {
    let quoin = fixture.path(&format!("quoin-{label}"));
    fs::write(&quoin, format!("#!/bin/sh\n{script}\n")).expect("stand-in");
    fs::set_permissions(&quoin, fs::Permissions::from_mode(0o755)).expect("mode");
    quoin.display().to_string()
}

/// The message of a `release` refused because it could not read the anomaly
/// report of `quoin`. No tag is written.
fn unreadable_report_message(fixture: &Fixture, quoin: &str) -> String {
    let output = release(fixture, &["--no-push", "--quoin", quoin]);
    refused(&output, "release_input_unreadable");
    assert_eq!(local_tags(&fixture.repo()), "");
    let value = json(&output);
    let message = value["message"].as_str().expect("message");
    assert!(message.contains(quoin), "{message}");
    message.to_owned()
}

#[trace("FR-094-AC-16")]
#[test]
fn release_shows_the_reason_the_anomaly_report_gave() {
    let fixture = fixture(true);
    setup(&fixture);
    let cases: [(&str, &str, &[&str]); 6] = [
        (
            "no-spec",
            "echo './spec: No such file or directory' >&2\nexit 1",
            &["./spec: No such file or directory", "exit status: 1"],
        ),
        (
            "stdout-only",
            "echo 'the store is locked'\nexit 3",
            &["the store is locked", "exit status: 3"],
        ),
        (
            "signal",
            "echo 'about to stop' >&2\nkill -KILL $$",
            &["about to stop", "signal: 9"],
        ),
        ("silent", "exit 4", &["exit status: 4", "wrote nothing"]),
        (
            "control",
            "printf 'one\\ntwo\\033[31m\\n' >&2\nexit 1",
            &["one two [31m"],
        ),
        (
            "long",
            "{ printf BEGIN; head -c 5000 /dev/zero | tr '\\0' x; printf END; } >&2\nexit 1",
            &["BEGINxxx", " [...] ", "xxxEND"],
        ),
    ];
    for (label, script, parts) in cases {
        let quoin = quoin_running(&fixture, label, script);
        let message = unreadable_report_message(&fixture, &quoin);
        for part in parts {
            assert!(message.contains(part), "{label}: {part}: {message}");
        }
        assert!(!message.contains(char::is_control), "{label}: {message:?}");
        assert!(message.chars().count() < 2_500, "{label}: {message}");
    }

    // Standard error holds the reason when both streams hold text.
    let quoin = quoin_running(
        &fixture,
        "both",
        "echo 'partial output'\necho 'the real reason' >&2\nexit 1",
    );
    let message = unreadable_report_message(&fixture, &quoin);
    assert!(message.contains("the real reason"), "{message}");
    assert!(!message.contains("partial output"), "{message}");

    let missing = fixture.path("no-such-quoin").display().to_string();
    let message = unreadable_report_message(&fixture, &missing);
    assert!(message.contains("No such file or directory"), "{message}");
}

/// The part of `message` between backticks that starts with `start`.
fn quoted<'a>(message: &'a str, start: &str) -> &'a str {
    message
        .split('`')
        .skip(1)
        .step_by(2)
        .find(|part| part.starts_with(start))
        .unwrap_or_else(|| panic!("{start}: {message}"))
}

/// Checks the refusal of `program`, which lacks `anomaly report`, and does what
/// its message says: runs the install line in the repository, then `release`
/// again with the option it names. `path` is the `PATH` that has `npm`.
fn release_as_the_refusal_says(
    fixture: &Fixture,
    refusal: &Output,
    program: &str,
    path: &OsStr,
    accept: &[&str],
) -> Output {
    refused(refusal, "release_quoin_command_missing");
    let value = json(refusal);
    let message = value["message"].as_str().expect("message");
    for part in [program, "`anomaly report`", "0.46.0"] {
        assert!(message.contains(part), "{part}: {message}");
    }
    let install = quoted(message, "npm install ");
    let option = quoted(message, "--quoin ");
    // The release guide installs to the same path.
    let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/how-to-release.md");
    let guide = fs::read_to_string(guide).expect("guide").replace('"', "");
    assert!(guide.contains(install), "{install}");
    let program = option.strip_prefix("--quoin ").expect("option value");
    assert!(
        guide.contains(&format!("QUOIN_0_46={program}\n")),
        "{program}"
    );

    let home = fixture.path("home");
    fs::create_dir(&home).expect("home");
    let shell = |script: &str| {
        let output = Command::new("sh")
            .args(["-c", script])
            .current_dir(fixture.repo())
            .env("HOME", &home)
            .env("PATH", path)
            .output()
            .expect("shell starts");
        assert!(output.status.success(), "{script}: {output:?}");
        String::from_utf8(output.stdout).expect("utf-8")
    };
    shell(install);
    let option = shell(&format!("printf '%s\\n' {option}"));
    let mut arguments = vec!["--no-push"];
    arguments.extend(option.lines());
    arguments.extend_from_slice(accept);
    release_invocation(fixture, &fixture.repo(), &arguments)
        .env("IX_HOME", fixture.path("ix-home"))
        .output()
        .expect("release starts")
}

/// A `PATH` with a stand-in `npm` first. It puts a Quoin that reports no anomaly
/// where npm would: below the `--prefix` directory, else the working directory.
fn path_with_npm(fixture: &Fixture) -> OsString {
    let quoin = fake_quoin(fixture, "installed", EMPTY_REPORT, 0);
    let directory = fixture.path("npm-bin");
    fs::create_dir(&directory).expect("npm directory");
    let npm = directory.join("npm");
    fs::write(
        &npm,
        format!(
            "#!/bin/sh\nroot=.\nwhile [ $# -gt 0 ]; do\n\
             if [ \"$1\" = --prefix ]; then root=$2; shift; fi\nshift\ndone\n\
             mkdir -p \"$root/node_modules\"\n\
             cp -R '{}' \"$root/node_modules/.bin\"\n\
             echo '{{}}' > \"$root/package.json\"\n",
            Path::new(&quoin).parent().expect("directory").display()
        ),
    )
    .expect("npm");
    fs::set_permissions(&npm, fs::Permissions::from_mode(0o755)).expect("mode");
    prefixed_path(directory)
}

#[trace("FR-094-AC-11")]
#[test]
fn release_succeeds_after_the_install_that_the_missing_command_refusal_prints() {
    let fixture = fixture(true);
    setup(&fixture);
    let not_found = "Error: command anomaly:report not found";
    let release_with_stand_in = |label: &str, stderr: &str, status: i32| {
        let quoin = fixture.path(&format!("quoin-{label}"));
        fs::write(
            &quoin,
            format!("#!/bin/sh\necho '{stderr}' >&2\nexit {status}\n"),
        )
        .expect("stand-in");
        fs::set_permissions(&quoin, fs::Permissions::from_mode(0o755)).expect("mode");
        let quoin = quoin.display().to_string();
        let output = release(&fixture, &["--no-push", "--quoin", &quoin]);
        assert_eq!(local_tags(&fixture.repo()), "");
        (output, quoin)
    };
    // Another status or another message is not that report.
    for (label, stderr, status) in [
        ("status", not_found, 1),
        ("other", "Error: command anomaly:refs not found", 2),
    ] {
        let (output, _) = release_with_stand_in(label, stderr, status);
        refused(&output, "release_input_unreadable");
    }

    let (refusal, quoin) = release_with_stand_in("missing", not_found, 2);
    let path = path_with_npm(&fixture);
    let next = release_as_the_refusal_says(&fixture, &refusal, &quoin, &path, &[]);
    assert!(next.status.success(), "{next:?}");
    assert_eq!(json(&next)["status"], "released");
}

/// `release --no-push` with a published Quoin and no installed module.
#[cfg(feature = "real-tool-tests")]
fn release_with(fixture: &Fixture, version: &str, extra: &[&str]) -> Output {
    let quoin = quoin_releases::quoin(version).display().to_string();
    let mut arguments = vec!["--no-push", "--quoin", &quoin];
    arguments.extend_from_slice(extra);
    release_invocation(fixture, &fixture.repo(), &arguments)
        .env("IX_HOME", fixture.path("ix-home"))
        .output()
        .expect("release starts")
}

#[trace("FR-094-AC-11")]
#[test]
#[cfg(feature = "real-tool-tests")]
fn published_quoin_reports_the_anomalies_of_a_release_or_is_refused_by_name() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();

    // Quoin 0.46.0 reads `spec` and fails without it: not a missing command.
    let without_spec = release_with(&fixture, quoin_releases::WITH_COMMANDS, &[]);
    refused(&without_spec, "release_input_unreadable");
    let value = json(&without_spec);
    let message = value["message"].as_str().expect("message");
    for part in ["spec", "No such file or directory"] {
        assert!(message.contains(part), "{part}: {message}");
    }

    let anomalies = repo.join("spec/anomalies");
    fs::create_dir_all(&anomalies).expect("directory");
    fs::write(
        anomalies.join("AN-001-fixture.md"),
        "---\nid: AN-001\ntitle: \"Fictional anomaly\"\ntype: Anomaly\nstatus: identified\n\
         safety_impact: unassessed\n---\n# [AN-001] Fictional anomaly\n\n## Description\n\nFictional.\n",
    )
    .expect("anomaly");
    fs::write(
        anomalies.join("AN-002-fixture.md"),
        "---\nid: AN-002\ntype: Anomaly\n---\n",
    )
    .expect("unreadable anomaly");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "anomalies"]);

    let refusal = release_with(&fixture, quoin_releases::WITHOUT_COMMANDS, &[]);
    refused(&refusal, "release_quoin_command_missing");
    assert_eq!(local_tags(&repo), "");

    let accept_listed = ["--accept-anomaly", "AN-001"];
    refused(
        &release_with(&fixture, quoin_releases::WITH_COMMANDS, &accept_listed),
        "anomaly_not_accepted",
    );
    let accept_both = [
        "--accept-anomaly",
        "AN-001",
        "--accept-anomaly",
        "spec/anomalies/AN-002-fixture.md",
    ];
    let accepted = release_as_the_refusal_says(
        &fixture,
        &refusal,
        quoin_releases::WITHOUT_COMMANDS,
        &std::env::var_os("PATH").expect("PATH"),
        &accept_both,
    );
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(json(&accepted)["status"], "released");
}

#[trace("FR-094-AC-7")]
#[test]
fn release_names_the_release_from_the_option_or_the_last_segment_of_the_origin_url() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    // No name and no origin.
    refused(
        &cli(
            &repo,
            &["release", TAG, "--skill-root", &skill_root(), "--no-push"],
        ),
        "release_name_unknown",
    );
    let folder = repo
        .file_name()
        .and_then(|name| name.to_str())
        .expect("name");
    assert_ne!(folder, "origin");
    let forms = [
        ("/srv/mirrors/origin.git", folder),
        ("https://example.invalid/org/alpha.git", "alpha"),
        ("git@example.invalid:org/beta.git", "beta"),
        ("example.invalid:gamma.git", "gamma"),
        ("https://example.invalid/org/delta/", "delta"),
        ("file:///srv/epsilon.git", "epsilon"),
    ];
    for (index, (url, expected)) in forms.into_iter().enumerate() {
        git(&repo, &["remote", "add", "origin", url]);
        let tag = format!("v1.0.{index}");
        let skill = skill_root();
        let quoin = fake_quoin(&fixture, &format!("url{index}"), EMPTY_REPORT, 0);
        let output = cli(
            &repo,
            &[
                "release",
                &tag,
                "--skill-root",
                &skill,
                "--quoin",
                &quoin,
                "--no-push",
            ],
        );
        assert!(output.status.success(), "{url}: {output:?}");
        let record = git(&repo, &["show", &format!("{tag}:release/{tag}.md")]);
        assert!(
            record.contains(&format!("\nname: \"{expected}\"\n")),
            "{url}: {record}"
        );
        assert!(
            git(&repo, &["cat-file", "-p", &tag]).contains(&format!("Release {expected}\n")),
            "{url}"
        );
        git(&repo, &["remote", "remove", "origin"]);
    }
    // `--name` wins over the origin.
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/org/zeta.git",
        ],
    );
    let output = release(&fixture, &["--no-push", "--name", "Chosen name"]);
    assert!(output.status.success(), "{output:?}");
    let record = git(&repo, &["show", &format!("{TAG}:release/{TAG}.md")]);
    assert!(record.contains("\nname: \"Chosen name\"\n"), "{record}");
}

#[trace("FR-094-AC-6", "FR-048-AC-8")]
#[test]
fn a_rerun_of_the_same_tag_with_another_name_is_refused_by_the_run_binding() {
    let fixture = fixture(true);
    setup(&fixture);
    let quoin = fake_quoin(&fixture, "binding", QUOIN_REPORT, 1);
    // The first run stops at the decision, leaving its run behind.
    refused(
        &release(&fixture, &["--no-push", "--quoin", &quoin]),
        "anomaly_not_accepted",
    );
    refused(
        &release(
            &fixture,
            &["--no-push", "--quoin", &quoin, "--name", "Other"],
        ),
        "workflow_binding_invalid",
    );
    assert_eq!(local_tags(&fixture.repo()), "");
}

#[trace("FR-094-AC-8")]
#[test]
fn release_works_in_a_repository_whose_head_is_its_only_commit() {
    let root = tempfile::tempdir().expect("tempdir");
    let fixture = Fixture { root };
    keygen(fixture.root.path(), "key");
    let repo = fixture.repo();
    fs::create_dir(&repo).expect("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Owner"]);
    git(&repo, &["config", "user.email", OWNER]);
    fs::write(repo.join("a.md"), "item\n").expect("item");
    let key = fixture.key().display().to_string();
    let setup = cli(&repo, &["release-setup", "--reuse", "--key", &key]);
    assert!(setup.status.success(), "{setup:?}");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "only commit"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]), "1");

    let output = release(&fixture, &["--no-push"]);
    assert!(output.status.success(), "{output:?}");
    let result = json(&output);
    assert_eq!(result["status"], "released");
    assert_eq!(result["baseline_commit"], head);
    let release_commit = git(&repo, &["rev-parse", &format!("{TAG}^{{commit}}")]);
    assert_eq!(
        git(
            &repo,
            &["rev-list", "--parents", "-n", "1", &release_commit]
        ),
        format!("{release_commit} {head}")
    );
}

#[test]
#[trace("FR-048-AC-15")]
fn release_refuses_a_snapshot_over_the_input_bound_as_an_unreadable_input() {
    let fixture = fixture(true);
    setup(&fixture);
    let big = fixture.path("big-snapshot.json");
    fs::write(&big, vec![b' '; 8 * 1024 * 1024 + 1]).expect("snapshot");
    let refusal = release(
        &fixture,
        &["--no-push", "--snapshot", &big.display().to_string()],
    );
    refused(&refusal, "release_input_unreadable");
    let message = json(&refusal)["message"]
        .as_str()
        .expect("message")
        .to_owned();
    assert!(message.contains("big-snapshot.json"), "{message}");
    let small = fixture.path("small-snapshot.json");
    fs::write(&small, vec![b' '; 2 * 1024 * 1024]).expect("snapshot");
    let accepted = release(
        &fixture,
        &["--no-push", "--snapshot", &small.display().to_string()],
    );
    assert_eq!(accepted.status.code(), Some(0), "{accepted:?}");
    assert_eq!(local_tags(&fixture.repo()).lines().count(), 1);
}

/// `setup`, then the companion key `name` of `key_type` listed for the owner
/// and committed.
fn setup_companion(fixture: &Fixture, name: &str, key_type: &str) -> String {
    setup(fixture);
    second::generate(fixture.root.path(), name, key_type);
    let path = fixture
        .repo()
        .join(".engineering-assurance/allowed_signers");
    let mut signers = fs::read_to_string(&path).expect("signers");
    signers.push_str(&second::signer_line(OWNER, fixture.root.path(), name));
    fs::write(path, signers).expect("signers");
    git(&fixture.repo(), &["add", ".engineering-assurance"]);
    git(
        &fixture.repo(),
        &["commit", "-q", "-m", "trust the companion key"],
    );
    fixture.path(name).display().to_string()
}

fn tag_object(repo: &Path) -> String {
    git(repo, &["cat-file", "tag", TAG])
}

#[trace("FR-098-AC-8", "FR-094-AC-1")]
#[test]
fn release_adds_a_second_signature_or_leaves_no_tag() {
    let fixture = fixture(true);
    let companion = setup_companion(&fixture, "companion", "ed25519");
    let repo = fixture.repo();
    keygen(fixture.root.path(), "unlisted");
    for key in [
        fixture.path("unlisted").display().to_string(),
        fixture.path("missing").display().to_string(),
        fixture.key().display().to_string(),
        "companion".to_owned(),
    ] {
        let output = release(&fixture, &["--no-push", "--second-signature-key", &key]);
        refused(&output, "release_second_signature_failed");
        let message = json(&output)["message"].to_string();
        assert!(!message.contains(&key), "{message}");
        assert_eq!(local_tags(&repo), "", "{key}");
    }
    let output = release(
        &fixture,
        &["--no-push", "--second-signature-key", &companion],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["status"], "released");
    let object = tag_object(&repo);
    let (message, _) = object
        .split_once("-----BEGIN SSH SIGNATURE-----")
        .expect("signed");
    let last = message.lines().last().expect("message");
    assert!(last.starts_with("Second-Signature: "), "{last}");
}

/// The inherited `PATH` with `directory` first.
fn prefixed_path(directory: PathBuf) -> OsString {
    let inherited = std::env::var_os("PATH").expect("PATH");
    std::env::join_paths(std::iter::once(directory).chain(std::env::split_paths(&inherited)))
        .expect("PATH")
}

/// The shell blocks of the release guide that sign a release tag again.
fn signing_again_blocks() -> Vec<&'static str> {
    let guide = include_str!("../docs/how-to-release.md");
    let (_, section) = guide
        .split_once("\n## Issue a release while its key is valid\n")
        .expect("section");
    let section = section.split("\n## ").next().expect("section text");
    section
        .split("```sh\n")
        .skip(1)
        .map(|rest| rest.split_once("```").expect("closed block").0)
        .collect()
}

/// Runs the guide's blocks in one shell, for the tag [`TAG`] and with the keys
/// that the guide names in the home of `fixture`, and returns the verdict.
fn sign_again(fixture: &Fixture, blocks: &[&str]) -> Value {
    let script = blocks.concat().replace("v1.0.0", TAG);
    let bin = fixture.path("bin");
    fs::create_dir(&bin).expect("program directory");
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_engineering-assurance"),
        bin.join("engineering-assurance"),
    )
    .expect("program");
    let output = Command::new("bash")
        .args(["-euo", "pipefail", "-c", &script])
        .current_dir(fixture.repo())
        .env("HOME", fixture.root.path())
        .env("PATH", prefixed_path(bin))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("SSH_AUTH_SOCK")
        .output()
        .expect("bash starts");
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    let verdict = text.lines().find(|line| line.starts_with('{'));
    serde_json::from_str(verdict.expect("a verdict")).expect("verdict JSON")
}

/// The verdict on [`TAG`] for a caller that issues on the result.
fn verdict_for_issuance(repo: &Path) -> Value {
    let request = json!({
        "protocol": "engineering-assurance.release-verify-request/v1",
        "repository": repo, "tag": TAG, "record_path": format!("release/{TAG}.md"),
        "allowed_signers": repo.join(".engineering-assurance/allowed_signers"),
        "require_current_signer": true,
    });
    json(&cli(
        repo,
        &["release-verify", "--request", &request.to_string()],
    ))
}

#[trace("FR-094-AC-14")]
#[test]
fn the_guide_signs_a_release_again_after_its_key_expired() {
    for dual in [false, true] {
        let fixture = fixture(true);
        let repo = fixture.repo();
        fs::create_dir(fixture.path(".ssh")).expect("key directory");
        for name in ["release-next", "release-companion"] {
            second::generate(&fixture.path(".ssh"), name, "ed25519");
        }
        let remote = fixture.path("remote.git").display().to_string();
        run(
            "git",
            fixture.root.path(),
            &["init", "-q", "--bare", &remote],
        );
        git(&repo, &["remote", "add", "origin", &remote]);
        setup(&fixture);
        let signers = repo.join(".engineering-assurance/allowed_signers");
        let entry = |limit: &str| {
            let own = second::limited_line(OWNER, fixture.root.path(), "key", limit);
            let keys = fixture.path(".ssh");
            let next = second::signer_line(OWNER, &keys, "release-next");
            let companion = second::signer_line(OWNER, &keys, "release-companion");
            format!("{own}{next}{companion}")
        };
        fs::write(&signers, entry("")).expect("signers");
        git(
            &repo,
            &["commit", "-q", "-a", "-m", "list the keys of the owner"],
        );

        let companion = fixture.path(".ssh/release-companion").display().to_string();
        let extra = ["--second-signature-key", companion.as_str()];
        let extra = if dual { extra.as_slice() } else { &[] };
        let output = release_invocation(&fixture, &repo, extra)
            .env("GIT_COMMITTER_DATE", "2019-06-01T12:00:00Z")
            .output()
            .expect("release starts");
        assert!(output.status.success(), "{output:?}");
        let commit = git(&repo, &["rev-parse", &format!("{TAG}^{{commit}}")]);
        let first = tag_object(&repo);
        assert_eq!(first.contains("\nSecond-Signature: "), dual, "{first}");

        fs::write(&signers, entry("valid-before=\"20200101Z\"")).expect("signers");
        let expired = verdict_for_issuance(&repo);
        // With a second signature, the command dates the tag itself: now.
        let reason = if dual {
            "untrusted_signer"
        } else {
            "signer_not_current"
        };
        assert_eq!(expired["reasons"], json!([reason]), "{expired}");

        let blocks: Vec<&str> = signing_again_blocks()
            .into_iter()
            .filter(|block| dual || !block.contains("Second-Signature: %s"))
            .collect();
        let signed = sign_again(&fixture, &blocks);
        assert_eq!(signed["status"], "released", "{signed}");
        assert_eq!(verdict_for_issuance(&repo)["status"], "released");
        let evidence = &signed["approval"]["signature"]["grading"]["second_signature"];
        assert_eq!(
            evidence,
            if dual { "verified" } else { "absent" },
            "{signed}"
        );
        assert_eq!(
            git(&repo, &["rev-parse", &format!("{TAG}^{{commit}}")]),
            commit
        );
        let message = |object: &str| {
            let (_, rest) = object.split_once("\n\n").expect("message");
            let end = rest.find("Second-Signature: ").or(rest.find("-----BEGIN "));
            rest[..end.expect("signature")].to_owned()
        };
        assert_eq!(message(&tag_object(&repo)), message(&first));
        let tag = format!("refs/tags/{TAG}");
        assert_eq!(
            run("git", &fixture.path("remote.git"), &["rev-parse", &tag]),
            git(&repo, &["rev-parse", &tag])
        );
    }
}

#[trace("FR-037-AC-27", "FR-098-AC-8")]
#[test]
fn release_names_the_temporary_folder_when_it_cannot_hold_the_signer_list() {
    let fixture = fixture(true);
    let companion = setup_companion(&fixture, "companion", "ed25519");
    let repo = fixture.repo();
    let scratch = tempfile::tempdir().expect("scratch");
    for folder in temporary_folder::unusable(scratch.path()) {
        let mut command = release_invocation(
            &fixture,
            &repo,
            &["--no-push", "--second-signature-key", &companion],
        );
        temporary_folder::set(&mut command, &folder);
        let output = command.output().expect("release starts");
        refused(&output, "release_temporary_folder_unwritable");
        let message = json(&output)["message"].to_string();
        assert!(message.contains("temporary folder"), "{message}");
        assert_eq!(local_tags(&repo), "");
    }
}

/// The `ssh-keygen` on `PATH` must implement the composite key type.
#[trace("FR-097-AC-8", "FR-097-AC-21", "FR-098-AC-1")]
#[test]
#[ignore = "needs an ssh-keygen with mldsa44-ed25519 first on PATH; run with --include-ignored"]
fn a_release_rule_requiring_post_quantum_is_met_by_an_enrolled_companion() {
    let fixture = fixture(true);
    let companion = setup_companion(&fixture, "companion", second::COMPOSITE_KEY_TYPE);
    let repo = fixture.repo();
    let directory = repo.join(".engineering-assurance");
    let rule = |require: bool| {
        serde_json::json!({
            "accepted_key_types": ["ed25519", "mldsa44_ed25519"],
            "minimum_tier": "classical_256",
            "require_post_quantum": require,
        })
    };
    let policy = serde_json::json!({
        "protocol": "engineering-assurance.verifier-policy/v1",
        "default_rule": rule(false),
        "kind_rules": [{"kind": "release", "rule": rule(true)}],
    });
    fs::write(
        directory.join("allowed_signers.verifier-policy.json"),
        policy.to_string(),
    )
    .expect("policy");
    let fingerprint = |name: &str| {
        let listed = run(
            "ssh-keygen",
            fixture.root.path(),
            &["-l", "-f", &format!("{name}.pub")],
        );
        listed
            .split_whitespace()
            .nth(1)
            .expect("fingerprint")
            .to_owned()
    };
    let signers = fs::read(directory.join("allowed_signers")).expect("signers");
    let entry = |name: &str, role: &str, key_type: &str| {
        serde_json::json!({
            "principal": OWNER,
            "role": role,
            "key_type": key_type,
            "key_fingerprint": fingerprint(name),
            "authenticator_class": "software",
        })
    };
    let enrollment = serde_json::json!({
        "protocol": "engineering-assurance.authenticator-enrollment/v2",
        "allowed_signers_sha256":
            format!("sha256:{}", sigstore_verify::crypto::sha256(&signers).to_hex()),
        "entries": [
            entry("key", "primary", "ed25519"),
            entry("companion", "companion", "mldsa44_ed25519"),
        ],
    });
    fs::write(
        directory.join("allowed_signers.enrollment.json"),
        enrollment.to_string(),
    )
    .expect("enrollment");
    git(&repo, &["add", ".engineering-assurance"]);
    git(&repo, &["commit", "-q", "-m", "require post-quantum"]);

    refused(&release(&fixture, &["--no-push"]), "release_not_verified");
    assert_eq!(local_tags(&repo), "");
    let output = release(
        &fixture,
        &["--no-push", "--second-signature-key", &companion],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["status"], "released");
}

/// The presentation that the decision run of `TAG` retains.
fn retained_presentation(repo: &Path) -> Value {
    let head = git(repo, &["rev-parse", "HEAD"]);
    let status = Command::new("ix-flow")
        .args(["status", &format!("release-{TAG}-{}", &head[..12])])
        .arg("--state-dir")
        .arg(repo.join(".git/engineering-assurance/release"))
        .arg("--json")
        .output()
        .expect("ix-flow starts");
    json(&status)["data"]["items"]["release_presentation"][0].clone()
}

#[trace("FR-094-AC-13")]
#[test]
fn a_repeated_release_decides_on_the_reports_as_they_are_now() {
    let evidence = |status: &str| {
        format!(
            r#"{{"requirements":[{{"criteria":[{{"id":"FR-1-AC-1","evidence_status":"{status}"}}]}}]}}"#
        )
    };
    let soup = |version: &str| format!(r#"{{"rows":[{{"purl":"pkg:cargo/widget@{version}"}}]}}"#);
    let one = r#"{"anomalies":[{"id":"AN-1","status":"open"}]}"#;
    let two = r#"{"anomalies":[{"id":"AN-1","status":"open"},{"id":"AN-2","status":"open"}]}"#;

    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let paths = ["evidence.json", "soup.json", "snapshot.json"]
        .map(|name| fixture.path(name).display().to_string());
    let write = |evidence_text: &str, soup_text: &str, snapshot_text: &str| {
        for (path, text) in paths.iter().zip([evidence_text, soup_text, snapshot_text]) {
            fs::write(path, text).expect("input");
        }
    };
    let run = |quoin: &str, accepted: &[&str]| {
        let mut arguments = vec!["--no-push", "--quoin", quoin];
        for (option, path) in ["--evidence-status", "--soup-report", "--snapshot"]
            .iter()
            .zip(&paths)
        {
            arguments.extend([*option, path]);
        }
        for id in accepted {
            arguments.extend(["--accept-anomaly", *id]);
        }
        release(&fixture, &arguments)
    };
    let first_quoin = fake_quoin(&fixture, "one", one, 0);
    let second_quoin = fake_quoin(&fixture, "two", two, 0);

    write(&evidence("bound"), &soup("1.0.0"), "first snapshot");
    refused(&run(&first_quoin, &[]), "anomaly_not_accepted");
    let first = retained_presentation(&repo);

    // Each file alone, and then the anomaly report.
    for (evidence_text, soup_text, snapshot_text, option) in [
        (
            evidence("stale"),
            soup("1.0.0"),
            "first snapshot",
            "evidence_status",
        ),
        (
            evidence("stale"),
            soup("2.0.0"),
            "first snapshot",
            "soup_report",
        ),
        (
            evidence("stale"),
            soup("2.0.0"),
            "second snapshot",
            "snapshot_file",
        ),
    ] {
        write(&evidence_text, &soup_text, snapshot_text);
        let retry = run(&first_quoin, &[]);
        refused(&retry, "anomaly_not_accepted");
        let shown = String::from_utf8_lossy(&retry.stderr).into_owned();
        assert!(
            shown.contains(&format!("showed: {option}\n")),
            "{option}: {shown}"
        );
    }
    let retry = run(&second_quoin, &["AN-1"]);
    refused(&retry, "anomaly_not_accepted");
    assert!(
        json(&retry)["message"]
            .as_str()
            .expect("message")
            .contains("AN-2"),
        "{retry:?}"
    );
    assert_eq!(local_tags(&repo), "");

    let accepted = run(&second_quoin, &["AN-1", "AN-2"]);
    assert!(accepted.status.success(), "{accepted:?}");
    let last = retained_presentation(&repo);
    assert_eq!(
        last["evidence_status"]["criteria"][0]["evidence_status"],
        "stale"
    );
    assert_eq!(
        last["soup"]["report"]["document"]["rows"][0]["purl"],
        "pkg:cargo/widget@2.0.0"
    );
    assert_eq!(last["snapshot"]["file"]["text"], "second snapshot");
    assert_eq!(last["anomalies"]["items"][1]["id"], "AN-2");
    assert_eq!(last["release_id"], first["release_id"]);
    let record = git(&repo, &["show", &format!("{TAG}:release/{TAG}.md")]);
    assert!(
        record.contains("accepted_anomalies:\n  - \"AN-1\"\n  - \"AN-2\"\n---"),
        "{record}"
    );
    let release_id = last["release_id"].as_str().expect("release_id");
    assert!(record.contains(&format!("id: {release_id}\n")), "{record}");
}

#[trace("FR-094-AC-13")]
#[test]
fn a_first_release_with_the_same_reports_is_refused_for_the_same_anomaly() {
    let fixture = fixture(true);
    setup(&fixture);
    let quoin = fake_quoin(
        &fixture,
        "two",
        r#"{"anomalies":[{"id":"AN-1","status":"open"},{"id":"AN-2","status":"open"}]}"#,
        0,
    );
    let refusal = release(
        &fixture,
        &["--no-push", "--quoin", &quoin, "--accept-anomaly", "AN-1"],
    );
    refused(&refusal, "anomaly_not_accepted");
    let shown = String::from_utf8_lossy(&refusal.stderr);
    assert!(!shown.contains("earlier try"), "{shown}");
}

#[trace("FR-094-AC-15")]
#[test]
fn release_refuses_an_sbom_that_is_not_a_cyclonedx_document_before_signing() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let source = fixture.path("input.json");
    for content in [
        "not json",
        "[]",
        "{}",
        r#"{"components":5}"#,
        r#"{"bomFormat":"SPDX","specVersion":"1.6","version":1}"#,
        r#"{"bomFormat":"CycloneDX","version":1}"#,
        r#"{"bomFormat":"CycloneDX","specVersion":"1.6","version":1,"components":5}"#,
    ] {
        fs::write(&source, content).expect("SBOM input");
        let output = release(
            &fixture,
            &[
                "--no-push",
                "--sbom",
                source.to_str().expect("source path"),
                "--sbom-path",
                SBOM_PATH,
            ],
        );
        refused(&output, "release_sbom_invalid");
    }
    assert_eq!(local_tags(&repo), "");
    assert!(!repo.join(".git/engineering-assurance/release").exists());
}
