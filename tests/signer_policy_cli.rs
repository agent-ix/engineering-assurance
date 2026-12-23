// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Managed signer policy through the Git and review-gate boundaries.
#![cfg(all(feature = "full", unix))]

#[path = "support/key_validity.rs"]
mod key_validity;
#[path = "support/second_signature.rs"]
mod second;
#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    ffi::OsString,
    fmt::Write as _,
    fs,
    path::PathBuf,
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

use ix_trace_rs::trace;
use key_validity::{UTC_SUFFIXES, ZONES, git_judges_at_claimed_date, hours_from_now, keygen_path};
use serde_json::{Value, json};

const BASE: &str = "refs/remotes/origin/main";
const SIGNERS: &str = ".engineering-assurance/allowed_signers";
const ENROLLMENT: &str = ".engineering-assurance/allowed_signers.enrollment.json";
const ROLES: &str = ".engineering-assurance/approval-policy.json";

struct Repository {
    root: tempfile::TempDir,
    path: PathBuf,
}

impl Repository {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("fixture storage");
        let path = root.path().join("repository with spaces");
        fs::create_dir_all(path.join(".engineering-assurance")).expect("policy directory");
        let repository = Self { root, path };
        repository.git(&["init", "-q", "-b", "main"]);
        repository.git(&["config", "user.name", "Fixture"]);
        repository.git(&["config", "user.email", "fixture@example.invalid"]);
        for key in ["first", "second", "third"] {
            let output = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(repository.key(key))
                .output()
                .expect("ssh-keygen launches");
            assert!(output.status.success(), "{output:?}");
        }
        repository.signers(&["first"]);
        repository.write(ROLES, &roles("security").to_string());
        let base = repository.commit("initial policy");
        repository.git(&["update-ref", BASE, &base]);
        repository
    }

    fn key(&self, key: &str) -> PathBuf {
        self.root.path().join(key)
    }

    fn git(&self, args: &[&str]) -> String {
        self.git_at(None, args)
    }

    /// Runs git, with the committer and tagger date fixed when one is given.
    fn git_at(&self, date: Option<&str>, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .envs(date.map(|date| ("GIT_COMMITTER_DATE", date)))
            .current_dir(&self.path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .expect("git launches");
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout)
            .expect("git output")
            .trim_end()
            .to_owned()
    }

    fn write(&self, path: &str, bytes: &str) {
        fs::write(self.path.join(path), bytes).expect("write fixture");
    }

    fn signers(&self, keys: &[&str]) {
        self.signers_with(&keys.iter().map(|key| (*key, "")).collect::<Vec<_>>());
    }

    /// Writes the signer list, each key with the options of its entry.
    fn signers_with(&self, entries: &[(&str, &str)]) {
        let mut allowed = String::new();
        for (key, options) in entries {
            let public = fs::read_to_string(self.key(key).with_extension("pub"))
                .expect("fixture public key");
            writeln!(
                allowed,
                "{key}@example.invalid {options} {}",
                public.trim_end()
            )
            .expect("write to a String");
        }
        self.write(SIGNERS, &allowed);
    }

    fn commit(&self, subject: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", subject]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn proposal(&self, base: &str, keys: &[&str]) -> String {
        self.git(&["switch", "-q", "-C", "proposal", base]);
        self.signers(keys);
        self.commit("propose policy")
    }

    fn preview(&self, base: &str, head: &str, tree_from: &str) -> String {
        self.git(&[
            "commit-tree",
            &format!("{tree_from}^{{tree}}"),
            "-p",
            base,
            "-p",
            head,
            "-m",
            "preview",
        ])
    }

    fn squash(&self, base: &str, head: &str) -> String {
        self.git(&["switch", "-q", "main"]);
        assert_eq!(self.git(&["rev-parse", "HEAD"]), base);
        self.git(&["merge", "--squash", head]);
        let merged = self.commit("merge signer policy");
        self.git(&["update-ref", BASE, &merged, base]);
        merged
    }

    fn tag(&self, base: &str, head: &str, target: &str, digest: &str, signed_by: Option<&str>) {
        let record_id = format!("signer-policy:{base}:{head}");
        self.tag_with_record_id(base, head, target, &record_id, digest, signed_by);
    }

    fn tag_with_record_id(
        &self,
        base: &str,
        head: &str,
        target: &str,
        record_id: &str,
        digest: &str,
        signed_by: Option<&str>,
    ) {
        self.tag_at(None, base, head, target, record_id, digest, signed_by);
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "each argument is one thing a tag can bind wrongly"
    )]
    fn tag_at(
        &self,
        date: Option<&str>,
        base: &str,
        head: &str,
        target: &str,
        record_id: &str,
        digest: &str,
        signed_by: Option<&str>,
    ) {
        let tag = format!("ea-signer-policy/{base}/{head}");
        let message = format!(
            "Approve signer update\n\nApproved-Record-Id: {record_id}\n\
             Approved-Record-Digest: {digest}\nSigned-off-meaning: authorize the policy change"
        );
        if let Some(key) = signed_by {
            self.git_at(
                date,
                &[
                    "-c",
                    "gpg.format=ssh",
                    "-c",
                    &format!("user.signingkey={}", self.key(key).display()),
                    "tag",
                    "-f",
                    "-s",
                    "-m",
                    &message,
                    &tag,
                    target,
                ],
            );
        } else {
            self.git(&["tag", "-f", "-a", "-m", &message, &tag, target]);
        }
    }

    fn digest(&self, head: &str, enrolled: bool) -> String {
        let blob = |path| self.git(&["rev-parse", &format!("{head}:{path}")]);
        let enrollment = if enrolled {
            blob(ENROLLMENT)
        } else {
            "absent".to_owned()
        };
        format!("git-blobs:{}:{enrollment}:absent", blob(SIGNERS))
    }

    fn gate(&self, head: &str, preview: &str, review: Option<(&str, &str)>) -> Output {
        self.gate_command(head, preview, review)
            .output()
            .expect("review-gate launches")
    }

    fn gate_command(&self, head: &str, preview: &str, review: Option<(&str, &str)>) -> Command {
        let reviews = review.into_iter().map(|(commit, role)| json!({
            "review_id": 101, "account": {"source": "github", "id": "42"},
            "account_type": "human", "state": "APPROVED",
            "submitted_body": format!("Signed-off-meaning: independently reviewed\nRole: {role}"),
            "body_edited": false, "submitted_at": "2026-11-14T03:00:00Z", "commit": commit,
            "pull_request": "fictional/repository#1"
        })).collect::<Vec<_>>();
        let request = json!({
            "protocol": "engineering-assurance.review-gate-request/v1",
            "current_head": head,
            "policy": roles("candidate"),
            "reviews": reviews,
            "account_types": [{"account": {"source":"github","id":"42"}, "account_type":"human"}]
        });
        let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        command
            .args([
                "review-gate",
                "--request",
                &request.to_string(),
                "--managed-signers-repository",
            ])
            .arg(&self.path)
            .args(["--protected-ref", BASE, "--merge-preview", preview]);
        command
    }
}

/// A signer change waiting for the approval of the key `first`.
struct Proposal {
    repo: Repository,
    base: String,
    head: String,
    preview: String,
}

impl Proposal {
    fn new(options: &str) -> Self {
        Self::listing("first", options)
    }

    /// The protected list holds one entry: `key` with `options`.
    fn listing(key: &str, options: &str) -> Self {
        let repo = Repository::new();
        repo.signers_with(&[(key, options)]);
        let base = repo.commit("limit the first signer");
        repo.git(&["update-ref", BASE, &base]);
        repo.git(&["switch", "-q", "-C", "proposal", &base]);
        repo.signers_with(&[(key, options), ("second", "")]);
        let head = repo.commit("add the second signer");
        let preview = repo.preview(&base, &head, &head);
        Self {
            repo,
            base,
            head,
            preview,
        }
    }

    /// The gate's answer to an approval by `first` whose tag claims `date`.
    fn approved_at(&self, date: Option<&str>) -> Output {
        self.approved_with("first", date)
    }

    /// As [`Self::approved_at`], signed with the key or certificate file `signer`.
    fn approved_with(&self, signer: &str, date: Option<&str>) -> Output {
        self.repo.tag_at(
            date,
            &self.base,
            &self.head,
            &self.head,
            &format!("signer-policy:{}:{}", self.base, self.head),
            &self.repo.digest(&self.head, false),
            Some(signer),
        );
        self.repo
            .gate(&self.head, &self.preview, Some((&self.head, "security")))
    }

    /// The `approval-verify` status of the same tag under the same list.
    fn evidence_status(&self) -> Value {
        let request = json!({
            "protocol": "engineering-assurance.approval-verify-request/v1",
            "repository": self.repo.path,
            "tag": format!("ea-signer-policy/{}/{}", self.base, self.head),
            "record_id": format!("signer-policy:{}:{}", self.base, self.head),
            "record_digest": self.repo.digest(&self.head, false),
            "allowed_signers": format!("{}:{SIGNERS}", self.base),
        });
        let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["approval-verify", "--request", &request.to_string()])
            .output()
            .expect("approval-verify launches");
        status(&output)
    }
}

fn roles(role: &str) -> Value {
    json!({
        "protocol": "engineering-assurance.approval-policy/v1",
        "required_roles": [role],
        "individuals": {"reviewer": [{"source":"github","id":"42"}]},
        "roles": {(role): ["reviewer"]}
    })
}

fn status(output: &Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice::<Value>(&output.stdout).expect("result")["status"].clone()
}

fn assert_refused(output: &Output, code: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let result = serde_json::from_slice::<Value>(&output.stdout).expect("machine refusal");
    assert_eq!(result["code"], code, "{output:?}");
}

#[test]
#[trace("FR-109-AC-1")]
fn signed_and_reviewed_changes_add_rotate_and_remove_at_squash_merge() {
    let repo = Repository::new();
    let mut base = repo.git(&["rev-parse", BASE]);
    for (keys, authorizer) in [
        (["first", "second"].as_slice(), "first"),
        (["first", "third"].as_slice(), "second"),
        (["third"].as_slice(), "first"),
    ] {
        let head = repo.proposal(&base, keys);
        let preview = repo.preview(&base, &head, &head);
        let digest = repo.digest(&head, false);
        repo.tag(&base, &head, &head, &digest, Some(authorizer));
        assert_eq!(
            status(&repo.gate(&head, &preview, Some((&head, "security")))),
            "satisfied"
        );
        assert_eq!(repo.git(&["rev-parse", BASE]), base);
        let merged = repo.squash(&base, &head);
        assert_ne!(merged, head);
        assert_eq!(repo.digest(&merged, false), digest);
        base = merged;
    }
}

#[test]
#[trace("FR-109-AC-2")]
fn approvals_must_be_signed_by_a_previous_key_and_bind_the_exact_proposal() {
    let repo = Repository::new();
    let base = repo.git(&["rev-parse", BASE]);
    let head = repo.proposal(&base, &["first", "second"]);
    let preview = repo.preview(&base, &head, &head);
    let digest = repo.digest(&head, false);
    let wrong_digest = repo.digest(&base, false);
    let check = || {
        assert_refused(
            &repo.gate(&head, &preview, Some((&head, "security"))),
            "review_gate_signer_policy_approval_required",
        );
    };
    check();
    for (target, digest, signer) in [
        (&head, &digest, None),
        (&head, &digest, Some("second")),
        (&base, &digest, Some("first")),
        (&head, &wrong_digest, Some("first")),
    ] {
        repo.tag(&base, &head, target, digest, signer);
        check();
    }
    let wrong_record_id = format!("signer-policy:{base}:{base}");
    repo.tag_with_record_id(
        &base,
        &head,
        &head,
        &wrong_record_id,
        &digest,
        Some("first"),
    );
    check();
}

#[test]
#[trace("FR-109-AC-7")]
fn repeat_evaluation_of_the_same_preview_observes_new_approvals() {
    let repo = Repository::new();
    let base = repo.git(&["rev-parse", BASE]);
    let head = repo.proposal(&base, &["first", "second"]);
    let preview = repo.preview(&base, &head, &head);
    assert_eq!(status(&repo.gate(&head, &preview, None)), "unsatisfied");

    repo.tag(
        &base,
        &head,
        &head,
        &repo.digest(&head, false),
        Some("first"),
    );
    assert_eq!(status(&repo.gate(&head, &preview, None)), "unsatisfied");
    assert_eq!(
        status(&repo.gate(&head, &preview, Some((&head, "security")))),
        "satisfied"
    );
    assert_eq!(repo.git(&["rev-parse", BASE]), base);
}

#[test]
#[trace("FR-109-AC-3")]
fn a_policy_tag_does_not_fill_roles_or_make_a_stale_review_current() {
    let repo = Repository::new();
    let base = repo.git(&["rev-parse", BASE]);
    let earlier = repo.proposal(&base, &["first", "second"]);
    repo.write(ROLES, &roles("candidate").to_string());
    let head = repo.commit("attempt to change review roles");
    let preview = repo.preview(&base, &head, &head);
    repo.tag(
        &base,
        &head,
        &head,
        &repo.digest(&head, false),
        Some("first"),
    );
    for review in [
        None,
        Some((earlier.as_str(), "security")),
        Some((head.as_str(), "candidate")),
    ] {
        assert_eq!(status(&repo.gate(&head, &preview, review)), "unsatisfied");
    }
    assert_eq!(
        status(&repo.gate(&head, &preview, Some((&head, "security")))),
        "satisfied"
    );
}

#[test]
#[trace("FR-109-AC-4")]
fn moving_the_protected_base_or_altering_the_preview_policy_refuses_the_change() {
    let repo = Repository::new();
    let base = repo.git(&["rev-parse", BASE]);
    let head = repo.proposal(&base, &["first", "second"]);
    let preview = repo.preview(&base, &head, &head);
    repo.tag(
        &base,
        &head,
        &head,
        &repo.digest(&head, false),
        Some("first"),
    );
    let changed = repo.preview(&base, &head, &base);
    let review = Some((head.as_str(), "security"));
    assert_refused(
        &repo.gate(&head, &changed, review),
        "review_gate_signer_policy_merge_mismatch",
    );

    repo.git(&["switch", "-q", "main"]);
    repo.signers(&["first", "third"]);
    let next_base = repo.commit("concurrent policy change");
    repo.git(&["update-ref", BASE, &next_base, &base]);
    assert_refused(
        &repo.gate(&head, &preview, review),
        "review_gate_signer_policy_stale_preview",
    );
    let refreshed_preview = repo.preview(&next_base, &head, &head);
    assert_refused(
        &repo.gate(&head, &refreshed_preview, review),
        "review_gate_signer_policy_base_changed",
    );
}

#[test]
#[trace("FR-109-AC-5")]
fn unchanged_policy_needs_no_signature_and_invalid_files_refuse_activation() {
    let repo = Repository::new();
    let base = repo.git(&["rev-parse", BASE]);
    let same = repo.proposal(&base, &["first"]);
    let preview = repo.preview(&base, &same, &same);
    assert_eq!(
        status(&repo.gate(&same, &preview, Some((&same, "security")))),
        "satisfied"
    );

    fs::remove_file(repo.path.join(SIGNERS)).expect("remove signers");
    let missing = repo.commit("remove the signer file");
    assert_refused(
        &repo.gate(
            &missing,
            &repo.preview(&base, &missing, &missing),
            Some((&missing, "security")),
        ),
        "review_gate_signer_policy_files_invalid",
    );
    std::os::unix::fs::symlink("other", repo.path.join(SIGNERS)).expect("symbolic link");
    let symlink = repo.commit("symbolic signer file");
    assert_refused(
        &repo.gate(
            &symlink,
            &repo.preview(&base, &symlink, &symlink),
            Some((&symlink, "security")),
        ),
        "review_gate_signer_policy_files_invalid",
    );
    fs::remove_file(repo.path.join(SIGNERS)).expect("remove link");
    repo.signers(&["first", "second"]);
    repo.write(
        ENROLLMENT,
        &json!({
            "protocol": "engineering-assurance.authenticator-enrollment/v2",
            "allowed_signers_sha256": format!("sha256:{}", "0".repeat(64)),
            "entries": [],
        })
        .to_string(),
    );
    let invalid = repo.commit("mismatched enrollment digest");
    repo.tag(
        &base,
        &invalid,
        &invalid,
        &repo.digest(&invalid, true),
        Some("first"),
    );
    assert_refused(
        &repo.gate(
            &invalid,
            &repo.preview(&base, &invalid, &invalid),
            Some((&invalid, "security")),
        ),
        "review_gate_signer_policy_files_invalid",
    );
}

#[test]
#[trace("FR-037-AC-27", "FR-109-AC-5")]
fn an_unusable_temporary_folder_is_not_reported_as_invalid_policy_files() {
    let repo = Repository::new();
    let base = repo.git(&["rev-parse", BASE]);
    // A changed signer list is the case in which the gate copies the signers.
    let changed = repo.proposal(&base, &["first", "second"]);
    let preview = repo.preview(&base, &changed, &changed);
    let digest = repo.digest(&changed, false);
    repo.tag(&base, &changed, &changed, &digest, Some("first"));
    assert_eq!(
        status(&repo.gate(&changed, &preview, Some((&changed, "security")))),
        "satisfied"
    );
    let scratch = tempfile::tempdir().expect("scratch");
    for folder in temporary_folder::unusable(scratch.path()) {
        let mut command = repo.gate_command(&changed, &preview, Some((&changed, "security")));
        temporary_folder::set(&mut command, &folder);
        assert_refused(
            &command.output().expect("review-gate launches"),
            "review_gate_signer_policy_temporary_folder_unwritable",
        );
    }
}

#[test]
#[trace("FR-109-AC-10", "FR-109-AC-11")]
fn an_approval_dated_inside_the_window_of_a_key_that_is_not_valid_now_is_refused() {
    if !git_judges_at_claimed_date() {
        return;
    }
    for (options, date) in [
        ("valid-before=\"20200101Z\"", "2019-06-01T12:00:00Z"),
        ("valid-after=\"20900101Z\"", "2090-06-01T12:00:00Z"),
    ] {
        let proposal = Proposal::new(options);
        assert_refused(
            &proposal.approved_at(Some(date)),
            "review_gate_signer_policy_signer_not_current",
        );
        // The tag remains evidence of what was signed at the date it claims.
        assert_eq!(proposal.evidence_status(), "approved", "{options}");
    }
}

#[test]
#[trace("FR-109-AC-10")]
fn an_approval_dated_outside_the_window_of_its_key_is_refused() {
    for options in ["valid-before=\"20200101Z\"", "valid-after=\"20900101Z\""] {
        let proposal = Proposal::new(options);
        assert_refused(
            &proposal.approved_at(None),
            "review_gate_signer_policy_approval_required",
        );
        assert_eq!(proposal.evidence_status(), "untrusted_signer", "{options}");
    }
}

#[test]
#[trace("FR-109-AC-11")]
fn an_approval_by_a_key_that_is_valid_now_is_accepted_when_its_tag_is_days_old() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after 1970")
        .as_secs();
    let days_ago = format!("@{} +0000", now - 5 * 24 * 60 * 60);
    for options in ["valid-after=\"20200101Z\",valid-before=\"20900101Z\"", ""] {
        let proposal = Proposal::new(options);
        for date in [None, Some(days_ago.as_str())] {
            assert_eq!(
                status(&proposal.approved_at(date)),
                "satisfied",
                "{options} {date:?}"
            );
        }
    }
}

#[test]
#[trace("FR-109-AC-10", "FR-109-AC-11")]
fn an_approval_needs_a_certificate_that_is_valid_now() {
    if !git_judges_at_claimed_date() {
        return;
    }
    // `third` is the certificate authority that certifies the key `first`.
    let proposal = Proposal::listing("third", "cert-authority");
    let certified = |validity: &str| {
        let output = Command::new("ssh-keygen")
            .args(["-q", "-I", "first", "-n", "third@example.invalid", "-V"])
            .arg(validity)
            .arg("-s")
            .arg(proposal.repo.key("third"))
            .arg(proposal.repo.key("first").with_extension("pub"))
            .output()
            .expect("ssh-keygen launches");
        assert!(output.status.success(), "{output:?}");
        proposal.approved_with("first-cert.pub", Some("2019-06-01T12:00:00Z"))
    };
    assert_refused(
        &certified("20190101:20200101"),
        "review_gate_signer_policy_signer_not_current",
    );
    assert_eq!(proposal.evidence_status(), "approved");
    assert_eq!(status(&certified("20190101:20900101")), "satisfied");
}

/// The gate's answer to an approval of 2019 by the key `first`, whose second
/// signature is by the key `third` with the entry option `limit`.
fn approved_by_two_keys(limit: &str) -> Output {
    let repo = Repository::new();
    let principal = "first@example.invalid";
    let first = second::signer_line(principal, repo.root.path(), "first");
    let companion = second::limited_line(principal, repo.root.path(), "third", limit);
    let listed = format!("{first}{companion}");
    repo.write(SIGNERS, &listed);
    let base = repo.commit("list two keys of one person");
    repo.git(&["update-ref", BASE, &base]);
    repo.git(&["switch", "-q", "-C", "proposal", &base]);
    let added = second::signer_line("second@example.invalid", repo.root.path(), "second");
    repo.write(SIGNERS, &format!("{listed}{added}"));
    let head = repo.commit("add the second signer");
    let preview = repo.preview(&base, &head, &head);
    let message = format!(
        "Approve signer update\n\nApproved-Record-Id: signer-policy:{base}:{head}\n\
         Approved-Record-Digest: {}\nSigned-off-meaning: authorize the policy change\n",
        repo.digest(&head, false)
    );
    second::dual_tag_at(
        &repo.path,
        (&format!("ea-signer-policy/{base}/{head}"), &head),
        (&repo.key("first"), &repo.key("third")),
        &message,
        1_559_390_400,
    );
    repo.gate(&head, &preview, Some((&head, "security")))
}

#[test]
#[trace("FR-109-AC-13")]
fn an_approval_needs_a_second_key_that_is_valid_now() {
    assert_refused(
        &approved_by_two_keys("valid-before=\"20200101Z\""),
        "review_gate_signer_policy_signer_not_current",
    );
    for limit in ["valid-before=\"20900101Z\"", ""] {
        assert_eq!(status(&approved_by_two_keys(limit)), "satisfied", "{limit}");
    }
}

#[test]
#[trace("FR-109-AC-13")]
fn a_gate_check_that_ends_without_an_answer_says_nothing_about_the_key() {
    if !git_judges_at_claimed_date() {
        return;
    }
    let proposal = Proposal::new("");
    let satisfied = proposal.approved_at(Some("2019-06-01T12:00:00Z"));
    assert_eq!(status(&satisfied), "satisfied");
    let gate = |path: OsString| {
        let review = Some((proposal.head.as_str(), "security"));
        proposal
            .repo
            .gate_command(&proposal.head, &proposal.preview, review)
            .env("PATH", path)
            .output()
            .expect("review-gate launches")
    };
    let folder = proposal.repo.root.path();
    let whole = gate(keygen_path(&folder.join("whole"), None));
    assert_eq!(status(&whole), "satisfied");
    assert_refused(
        &gate(keygen_path(&folder.join("faulty"), Some("20190601120000"))),
        "review_gate_signer_policy_signer_check_incomplete",
    );
}

#[test]
#[trace("FR-109-AC-12")]
fn the_zone_of_the_runner_does_not_move_the_limit_of_an_approving_key() {
    for (hours, valid) in [(-1, false), (1, true)] {
        for suffix in UTC_SUFFIXES {
            let options = format!("valid-before=\"{}{suffix}\"", hours_from_now(hours));
            let proposal = Proposal::new(&options);
            proposal.approved_at(None);
            for zone in ZONES {
                let output = proposal
                    .repo
                    .gate_command(
                        &proposal.head,
                        &proposal.preview,
                        Some((&proposal.head, "security")),
                    )
                    .env("TZ", zone)
                    .output()
                    .expect("review-gate launches");
                if valid {
                    assert_eq!(status(&output), "satisfied", "{options} in {zone}");
                } else {
                    assert_refused(&output, "review_gate_signer_policy_approval_required");
                }
            }
        }
    }
}
