// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

use std::{env, fs, os::unix::fs::symlink, process::Command};

use ix_signet::{
    Error, ErrorCode, ErrorLayer,
    authenticator::AuthenticatorClass,
    keys::{KeyRole, KeyType, SignerMode},
    statement::NAMESPACES,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

use super::*;
use crate::signature_verify_host::resolve_program;

const PRINCIPAL: &str = "fixture@example.test";
const REFERENCE: &str = "refs/tags/guided-device-touch";
const MEANING: &str = "Überprüfung";
const TOOL_DIR: &str = "EA_GUIDED_TEST_TOOL_DIR";

fn git(repository: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("git");
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).expect("Git answer")
}

fn fixture_tool(directory: &Path) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/guided_verifier.rs");
    let selected = directory.join("selected-keygen");
    let compiler = resolve_program("rustc").expect("fixture compiler").0;
    let output = Command::new(compiler)
        .args(["--edition", "2024"])
        .arg(source)
        .arg("-o")
        .arg(&selected)
        .output()
        .expect("build fixture verifier");
    assert!(output.status.success(), "{output:?}");
    selected
}

fn receiver(dual: bool) -> PublicEnrollment {
    let public = |role, mode, key_type: KeyType, declared_class, letter: &str, blob| PublicKey {
        role,
        mode,
        key_type,
        declared_class,
        fingerprint: format!("SHA256:{}", letter.repeat(43)),
        allowed_signers_line: format!(
            "{PRINCIPAL} namespaces=\"{}\" {} {blob}",
            NAMESPACES.join(","),
            key_type.public_names()[0]
        ),
    };
    let mut keys = Vec::new();
    if dual {
        keys.push(public(
            KeyRole::Companion,
            SignerMode::Software,
            KeyType::COMPANION,
            AuthenticatorClass::Software,
            "E",
            "BBBB",
        ));
    }
    keys.push(public(
        KeyRole::Primary,
        SignerMode::YubikeyTouch,
        KeyType::Ed25519Sk,
        AuthenticatorClass::YubikeyFido2,
        "A",
        "AAAA",
    ));
    PublicEnrollment::new(PRINCIPAL, keys).expect("typed public fixture")
}

/// Synthetic Signet response with the carrier spelling from its public contract.
fn signed(payload: &str, carrier: &str, body: &str, dual: bool) -> SignedGitApproval {
    SignedGitApproval {
        tag: format!(
            "{payload}{carrier}-----BEGIN SSH SIGNATURE-----\n{body}\n-----END SSH SIGNATURE-----\n"
        )
        .into_bytes(),
        receiver: receiver(dual),
    }
}

#[test]
#[trace("FR-042-AC-14", "FR-042-AC-15", "FR-042-AC-16")]
fn guided_single_and_dual_verify_without_path_tool_or_repo_hook() {
    let Some(directory) = env::var_os(TOOL_DIR).map(PathBuf::from) else {
        let directory = tempfile::tempdir().expect("tool directory");
        let selected = fixture_tool(directory.path());
        fs::copy(selected, directory.path().join("ssh-keygen")).expect("PATH stand-in");
        let path = env::var_os("PATH").expect("PATH");
        let search = env::join_paths(
            std::iter::once(directory.path().to_path_buf()).chain(env::split_paths(&path)),
        )
        .expect("test PATH");
        let child = Command::new(env::current_exe().expect("test executable"))
            .args(["--exact", "approval_guided_host::tests::guided_single_and_dual_verify_without_path_tool_or_repo_hook", "--nocapture"])
            .env(TOOL_DIR, directory.path())
            .env("PATH", search)
            .output()
            .expect("isolated verifier selection test");
        assert!(child.status.success(), "{child:?}");
        let log =
            fs::read_to_string(directory.path().join("selected.calls")).expect("selected tool ran");
        assert!(
            log.contains("find-principals") && log.contains("verify\") git"),
            "{log}"
        );
        assert!(log.contains(SECOND_SIGNATURE_NAMESPACE), "{log}");
        assert!(!directory.path().join("unexpected-path-tool").exists());
        return;
    };
    let selected = directory.join("selected-keygen");
    let tool = OpenSsh::new(&selected).expect("selected fixture");
    for (dual, carrier) in [(false, ""), (true, "Second-Signature: BBBB\n")] {
        let fixture = Fixture::new().expect("repository fixture");
        let mut request = fixture.request(MEANING).expect("valid request");
        let hooks = request.repository.join("hooks");
        fs::create_dir(&hooks).expect("hook directory");
        symlink(&selected, hooks.join("reference-transaction")).expect("hook executable");
        git(&request.repository, &["config", "core.hooksPath", "hooks"]);
        git(
            &request.repository,
            &["update-ref", "refs/tags/hook-probe", "HEAD"],
        );
        let hook_marker = request.repository.join(".git/hook-ran");
        fs::remove_file(&hook_marker).expect("the configured hook runs for ordinary Git");
        let mut expected = Vec::new();
        let created = guide(&request, &tool, |payload| {
            assert!(payload.contains(MEANING));
            let approval = signed(payload, carrier, "AAAA", dual);
            expected.clone_from(&approval.tag);
            Ok(Some(approval))
        })
        .expect("guided tag");
        assert_eq!(
            git(&request.repository, &["rev-parse", "--verify", REFERENCE]).trim(),
            created.object,
        );
        assert!(!hook_marker.exists());
        assert_eq!(
            git(&request.repository, &["cat-file", "tag", &created.object]).as_bytes(),
            expected,
        );
        let verdict = live_verdict(&request, &created, &tool).expect("ordinary approval verifier");
        assert_eq!(verdict.exit, ExitCode::SUCCESS);
        let result: Value = serde_json::from_slice(&verdict.line).expect("approval result");
        assert_eq!(result["tag_object_id"], created.object);
        assert_eq!(result["approver"], PRINCIPAL);
        assert_eq!(result["status"], "approved");
        assert_eq!(result["gesture"], json!({"declared": "device_touch"}));
        assert_eq!(
            result["signature"]["gesture"],
            json!({"evidenced": "device_touch"})
        );

        request.record_id = "another-record".into();
        let verdict = live_verdict(&request, &created, &tool).expect("completed failed check");
        assert_eq!(verdict.exit, ExitCode::from(2));
        let result: Value = serde_json::from_slice(&verdict.line).expect("failed public verdict");
        assert_eq!(
            result["protocol"],
            "engineering-assurance.approval-verify-result/v1"
        );
        assert_eq!(result["tag_object_id"], created.object);
        assert_eq!(result["status"], "wrong_record");
    }
}

#[test]
#[trace("FR-042-AC-14")]
fn guided_refusal_cancellation_and_bad_signed_objects_leave_no_tag() {
    let directory = tempfile::tempdir().expect("tool directory");
    let tool = OpenSsh::new(&fixture_tool(directory.path())).expect("selected fixture");
    let fixture = Fixture::new().expect("repository fixture");
    let request = fixture.request(MEANING).expect("valid request");
    assert!(matches!(
        guide(&request, &tool, |_| Ok(None)),
        Err(GuidedError::Cancelled)
    ));
    assert!(matches!(
        guide(&request, &tool, |_| Err(Error::new(
            ErrorCode::Policy,
            ErrorLayer::Policy,
            "receiver refusal"
        ))),
        Err(GuidedError::Signet(_))
    ));
    assert!(!directory.path().join("selected.calls").exists());
    for (from, to) in [
        ("type commit", "type blob"),
        ("tag guided-device-touch", "tag other"),
        ("tagger ", "tagger Other "),
        ("Approved-Record-Id:", "Changed-Record-Id:"),
        ("Signed-off-meaning:", "Altered-meaning:"),
        ("device_touch", "agent_confirm"),
    ] {
        assert!(matches!(
            guide(&request, &tool, |payload| Ok(Some(signed(
                &payload.replace(from, to),
                "",
                "AAAA",
                false
            )))),
            Err(GuidedError::Verification)
        ));
    }
    for (carrier, body, dual) in [
        ("Second-Signature: BBBB\n", "AAAA", false),
        ("", "AAAA", true),
        (
            "Second-Signature: BBBB\nSecond-Signature: BBBB\n",
            "AAAA",
            true,
        ),
        ("Second-Signature: CCCC\n", "AAAA", true),
        ("", "BBBB", false),
        ("", "CCCC", false),
        ("", "DDDD", false),
    ] {
        assert!(
            guide(&request, &tool, |payload| Ok(Some(signed(
                payload, carrier, body, dual
            ))))
            .is_err(),
            "{carrier:?} {body} {dual}"
        );
    }
    assert!(git(&request.repository, &["tag", "--list"]).is_empty());
}

#[test]
#[trace("FR-042-AC-15")]
fn guided_publication_preserves_refs_created_while_signet_is_open() {
    let directory = tempfile::tempdir().expect("tool directory");
    let tool = OpenSsh::new(&fixture_tool(directory.path())).expect("selected fixture");
    for symbolic in [false, true] {
        let fixture = Fixture::new().expect("repository fixture");
        let request = fixture.request(MEANING).expect("valid request");
        let absent = "refs/tags/absent";
        let head = git(&request.repository, &["rev-parse", "HEAD"]);
        let result = guide(&request, &tool, |payload| {
            if symbolic {
                git(&request.repository, &["symbolic-ref", REFERENCE, absent]);
            } else {
                git(&request.repository, &["update-ref", REFERENCE, "HEAD"]);
            }
            Ok(Some(signed(payload, "", "AAAA", false)))
        });
        assert!(matches!(result, Err(GuidedError::Publication)));
        if symbolic {
            assert_eq!(
                git(&request.repository, &["symbolic-ref", REFERENCE]).trim(),
                absent
            );
        } else {
            assert_eq!(git(&request.repository, &["rev-parse", REFERENCE]), head);
        }
        assert!(
            !request
                .repository
                .join(format!(".git/{REFERENCE}.lock"))
                .exists()
        );
        assert!(matches!(
            guide(&request, &tool, |_| panic!(
                "pre-existing ref must refuse before signing"
            )),
            Err(GuidedError::Approval(ApprovalTagError::TagExists))
        ));
    }
}
