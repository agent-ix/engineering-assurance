// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Generated properties of the receipt reader (FR-078) over groups that a
//! fictional Sigstore instance really signs: which group of a note decides, and
//! that no changed byte is taken.

use std::sync::LazyLock;

use base64::{Engine, engine::general_purpose::STANDARD};
use engineering_assurance::{
    approval_gate::{RolePolicy, parse_policy},
    attestation_signing::{
        SigstoreBundleVerifier, SourceWorkflowPolicy, TransparencyRequirement,
        WorkflowIdentityPolicy, git_object_sha256,
    },
    attestation_verify::{TEST_RESULT_PREDICATE, VERIFICATION_SUMMARY_PREDICATE, canonical_digest},
    change_record::PREDICATE_TYPE as CHANGE_RECORD_PREDICATE,
    receipt::{
        ExpectedReceiptSubject, ReceiptBundleSet, ReceiptStatus, ReceiptVerificationContext,
        verify_receipt_groups,
    },
    record_sink::sink::{
        ApprovalStatementLookup, ApprovalStatementPublishOutcome, ApprovalStatementReadError,
        ApprovalStatementReader, RetainedApprovalStatement,
    },
};
use ix_trace_rs::trace;
use proptest::{prelude::*, sample::Index};
use serde_json::{Value, json};
use sigstore_verify::trust_root::TrustedRoot;

#[path = "support/offline_fixture.rs"]
#[allow(dead_code, reason = "each test binary uses its own part")]
mod offline_fixture;

use offline_fixture::{ISSUER, Instance, Workflow, sha256};

const PROJECT: &str = "fictional/project";
const PULL_REQUEST: &str = "fictional/project#1";
const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TREE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const APPROVAL_PREDICATE: &str = "https://schemas.agent-ix.ai/attestation/approval/v1";
const WRITER: Workflow = Workflow {
    repository: "fictional/tooling",
    path: ".github/workflows/receipt.yml",
    reference: "refs/tags/v1",
    source_repository: PROJECT,
    source_path: ".github/workflows/main.yml",
    source_reference: "refs/heads/main",
};

/// Which bundle of a group no longer verifies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Damage {
    None,
    ChangeRecord,
    TestResult,
    Summary,
}

/// A receipt of the one fixture commit, made in the second `second`.
#[derive(Clone, Copy, Debug)]
struct Group {
    second: u8,
    passed: bool,
    damage: Damage,
}

struct Receipts {
    instance: Instance,
    verifier: SigstoreBundleVerifier,
    approval: RetainedApprovalStatement,
    policy: RolePolicy,
}

struct Retained<'a>(&'a RetainedApprovalStatement);

impl ApprovalStatementReader for Retained<'_> {
    fn lookup_approval_statements(
        &self,
        _destination: &str,
        _lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, ApprovalStatementReadError> {
        Ok(vec![self.0.clone()])
    }
}

static RECEIPTS: LazyLock<Receipts> = LazyLock::new(Receipts::new);

fn commit_sha256() -> String {
    git_object_sha256(b"fictional commit object")
}

fn statement(subject: &Value, predicate_type: &str, predicate: &Value) -> Vec<u8> {
    json!({
        "_type": "https://in-toto.io/Statement/v1",
        "subject": subject,
        "predicateType": predicate_type,
        "predicate": predicate,
    })
    .to_string()
    .into_bytes()
}

fn digest(payload: &[u8]) -> String {
    let digest = canonical_digest(payload, |bytes| Ok(sha256(bytes)));
    format!("sha256:{}", digest.expect("canonical statement"))
}

impl Receipts {
    fn new() -> Self {
        let instance = Instance::new();
        let root = TrustedRoot::from_json(&instance.trusted_root()).expect("trusted root");
        let approval = statement(
            &json!([{
                "name": PROJECT,
                "digest": { "gitCommit": COMMIT, "sha256": commit_sha256() }
            }]),
            APPROVAL_PREDICATE,
            &json!({
                "source": "github",
                "approver": "github:123",
                "approver_name": "alice",
                "role": "engineer",
                "meaning": "approve",
                "signed_at": "2026-01-01T00:00:00Z",
                "head_commit": COMMIT,
                "pull_request": PULL_REQUEST,
                "merged_commit": COMMIT
            }),
        );
        let policy = json!({
            "protocol": "engineering-assurance.approval-policy/v1",
            "required_roles": ["engineer"],
            "individuals": { "alice": [{ "source": "github", "id": "123" }] },
            "roles": { "engineer": ["alice"] },
            "agents": []
        });
        Self {
            verifier: SigstoreBundleVerifier::new(&root).expect("verifier"),
            approval: RetainedApprovalStatement {
                signature_bundle: instance.bundle(&WRITER, COMMIT, &approval),
                statement_bytes: approval,
                publish_outcome: ApprovalStatementPublishOutcome::Published,
            },
            instance,
            policy: parse_policy(policy.to_string().as_bytes()).expect("role policy"),
        }
    }

    fn group(&self, group: Group) -> ReceiptBundleSet {
        let subject = json!([{
            "name": PROJECT,
            "digest": { "gitCommit": COMMIT, "gitTree": TREE, "sha256": commit_sha256() }
        }]);
        let result = if group.passed { "PASSED" } else { "FAILED" };
        let named = |wanted: bool| {
            if wanted {
                json!(["fictional"])
            } else {
                json!([])
            }
        };
        let test_result = statement(
            &subject,
            TEST_RESULT_PREDICATE,
            &json!({
                "result": result,
                "configuration": {},
                "passedTests": named(group.passed),
                "warnedTests": [],
                "failedTests": named(!group.passed)
            }),
        );
        let zero = format!("sha256:{}", "0".repeat(64));
        let change_record = statement(
            &subject,
            CHANGE_RECORD_PREDICATE,
            &json!({
                "record_id": format!("11111111-1111-4111-8111-1111111111{:02}", group.second),
                "status": if group.passed { "passed" } else { "failed" },
                "ticket": { "kind": "linear_issue", "id": "FIC-1" },
                "criteria": [],
                "spec_criteria": [],
                "reviews": [],
                "approvals": [{
                    "role": "engineer",
                    "verdict": "covered",
                    "statement_digest": digest(&self.approval.statement_bytes)
                }],
                "test_results": digest(&test_result),
                "agent_bom": zero,
                "private_form": zero,
                "failures": if group.passed { json!([]) } else { json!(["gate_failed"]) }
            }),
        );
        let summary = statement(
            &subject,
            VERIFICATION_SUMMARY_PREDICATE,
            &json!({
                "verifier": { "id": "fictional" },
                "timeVerified": format!("2026-01-01T00:00:{:02}Z", group.second),
                "resourceUri": "fictional",
                "policy": { "uri": "fictional" },
                "inputAttestations": [
                    { "uri": "change", "digest": { "sha256": digest(&change_record) } },
                    { "uri": "test", "digest": { "sha256": digest(&test_result) } }
                ],
                "verificationResult": result,
                "verifiedLevels": []
            }),
        );
        let bundle = |payload: &[u8], damaged: Damage| {
            let bundle = self.instance.bundle(&WRITER, COMMIT, payload);
            let mut bundle: Value = serde_json::from_str(&bundle).expect("bundle is JSON");
            if group.damage == damaged {
                change_byte(&mut bundle, SIGNATURE, 8, 1);
            }
            bundle
        };
        ReceiptBundleSet {
            change_record: bundle(&change_record, Damage::ChangeRecord),
            test_result: bundle(&test_result, Damage::TestResult),
            summary: bundle(&summary, Damage::Summary),
        }
    }

    fn verdict(&self, groups: &[ReceiptBundleSet]) -> Option<ReceiptStatus> {
        self.verdict_under(groups, &self.policy)
    }

    fn verdict_under(
        &self,
        groups: &[ReceiptBundleSet],
        role_policy: &RolePolicy,
    ) -> Option<ReceiptStatus> {
        let subject = ExpectedReceiptSubject {
            repository: PROJECT.to_owned(),
            commit: COMMIT.to_owned(),
            commit_sha256: commit_sha256(),
            tree: TREE.to_owned(),
            merged_pull_request: PULL_REQUEST.to_owned(),
        };
        let signer = WorkflowIdentityPolicy {
            repository: WRITER.repository.to_owned(),
            workflow_path: WRITER.path.to_owned(),
            references: [WRITER.reference.to_owned()].into(),
            reference_prefixes: [].into(),
            issuer: ISSUER.to_owned(),
            transparency: TransparencyRequirement::TimestampOnly,
        };
        let source = SourceWorkflowPolicy {
            repository: PROJECT.to_owned(),
            workflow_path: WRITER.source_path.to_owned(),
            event: "push".to_owned(),
            source_ref: Some(WRITER.source_reference.to_owned()),
            source_ref_prefix: None,
        };
        Some(
            verify_receipt_groups(
                groups,
                &ReceiptVerificationContext {
                    subject: &subject,
                    receipt_signer: &signer,
                    receipt_source: &source,
                    approval_signer: &signer,
                    role_policy,
                    approval_reader: &Retained(&self.approval),
                    private_destination: "fictional/records",
                    verifier: &self.verifier,
                },
            )
            .status,
        )
    }

    /// The verdict of a note that holds these lines.
    fn verdict_of_note(&self, note: &[u8]) -> Option<ReceiptStatus> {
        self.verdict(&ReceiptBundleSet::parse_note_groups(note).ok()?)
    }
}

const PAYLOAD: &str = "/dsseEnvelope/payload";
const SIGNATURE: &str = "/dsseEnvelope/signatures/0/sig";

/// Changes one bit of the base64 member of a bundle at `pointer`.
fn change_byte(bundle: &mut Value, pointer: &str, at: usize, bit: u8) {
    let member = bundle.pointer_mut(pointer).expect("bundle member");
    let mut bytes = STANDARD
        .decode(member.as_str().expect("text"))
        .expect("base64");
    let at = at % bytes.len();
    bytes[at] ^= 1 << (bit % 8);
    *member = json!(STANDARD.encode(bytes));
}

fn lines(group: &ReceiptBundleSet) -> [String; 3] {
    [&group.change_record, &group.test_result, &group.summary].map(Value::to_string)
}

const fn own_status(group: Group) -> ReceiptStatus {
    match (group.damage, group.passed) {
        (Damage::None, true) => ReceiptStatus::Verified,
        (Damage::None, false) => ReceiptStatus::VerifiedFailed,
        _ => ReceiptStatus::SignatureInvalid,
    }
}

/// What FR-078-AC-7 and AC-9 say of these groups, whose only damage is to a
/// summary: the latest sound group is the receipt, a sound group beside a
/// damaged one is `unverified_group`, and without a sound one the note reports
/// the damage.
fn specified(groups: &[Group]) -> ReceiptStatus {
    let sound = groups.iter().filter(|group| group.damage == Damage::None);
    match sound.clone().max_by_key(|group| group.second) {
        None => ReceiptStatus::SignatureInvalid,
        Some(latest) if sound.count() == groups.len() => own_status(*latest),
        Some(_) => ReceiptStatus::UnverifiedGroup,
    }
}

fn groups(damages: &'static [Damage]) -> impl Strategy<Value = Vec<Group>> {
    let group = (any::<bool>(), prop::sample::select(damages));
    prop::collection::btree_map(0_u8..60, group, 1..4).prop_map(|groups| {
        groups
            .into_iter()
            .map(|(second, (passed, damage))| Group {
                second,
                passed,
                damage,
            })
            .collect()
    })
}

/// The approver of the retained statement holds the role under the policy, or the
/// receipt of a passed change is not verified.
#[test]
#[trace("FR-078-AC-4")]
fn a_covered_role_is_held_by_its_approver() {
    let group = RECEIPTS.group(Group {
        second: 1,
        passed: true,
        damage: Damage::None,
    });
    let groups = std::slice::from_ref(&group);
    let under = |id: &str| {
        let policy = json!({
            "protocol": "engineering-assurance.approval-policy/v1",
            "required_roles": ["engineer"],
            "individuals": { "alice": [{ "source": "github", "id": id }] },
            "roles": { "engineer": ["alice"] },
            "agents": []
        });
        let policy = parse_policy(policy.to_string().as_bytes()).expect("role policy");
        RECEIPTS.verdict_under(groups, &policy)
    };
    assert_eq!(under("123"), Some(ReceiptStatus::Verified));
    assert_eq!(under("456"), Some(ReceiptStatus::ApprovalsMismatch));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// The latest sound group decides, and a summary that does not verify
    /// beside it is reported, whatever the order of the lines.
    #[test]
    #[trace("FR-078-AC-7", "FR-078-AC-9", "FR-078-AC-1")]
    fn the_latest_verified_group_decides_in_any_line_order(
        (groups, lines) in groups(&[Damage::None, Damage::None, Damage::Summary])
            .prop_flat_map(|groups| {
                let lines: Vec<String> = groups
                    .iter()
                    .flat_map(|group| lines(&RECEIPTS.group(*group)))
                    .collect();
                (Just(groups), Just(lines).prop_shuffle())
            })
    ) {
        let note = lines.join("\n") + "\n";
        prop_assert_eq!(
            RECEIPTS.verdict_of_note(note.as_bytes()),
            Some(specified(&groups)),
            "{:?}", groups
        );
    }

    /// A group that is in the note twice says nothing new.
    #[test]
    #[trace("FR-078-AC-7")]
    fn a_repeated_group_does_not_change_the_verdict(
        groups in groups(&[Damage::None, Damage::None, Damage::Summary]),
        repeated in any::<Index>(),
        at in any::<Index>(),
    ) {
        let mut bundles: Vec<_> = groups.iter().map(|group| RECEIPTS.group(*group)).collect();
        let once = RECEIPTS.verdict(&bundles);
        prop_assert_eq!(once, Some(specified(&groups)));
        let copy = bundles[repeated.index(bundles.len())].clone();
        bundles.insert(at.index(bundles.len() + 1), copy);
        prop_assert_eq!(RECEIPTS.verdict(&bundles), once);
        let note: Vec<String> = bundles.iter().flat_map(lines).collect();
        prop_assert_eq!(RECEIPTS.verdict_of_note(note.join("\n").as_bytes()), once);
    }

    /// One changed bit of a signed payload or of its signature, in any of the
    /// three statements, and the receipt is neither `verified` nor
    /// `verified_failed`.
    #[test]
    #[trace("FR-078-AC-3")]
    fn no_changed_bit_of_a_receipt_is_accepted(
        passed: bool,
        member in 0_usize..3,
        pointer in prop::sample::select(&[PAYLOAD, SIGNATURE][..]),
        at in any::<Index>(),
        bit in 0_u8..8,
    ) {
        let group = Group { second: 1, passed, damage: Damage::None };
        let mut bundles = RECEIPTS.group(group);
        prop_assert_eq!(RECEIPTS.verdict(std::slice::from_ref(&bundles)), Some(own_status(group)));
        let bundle = match member {
            0 => &mut bundles.change_record,
            1 => &mut bundles.test_result,
            _ => &mut bundles.summary,
        };
        change_byte(bundle, pointer, at.index(usize::MAX), bit);
        let verdict = RECEIPTS.verdict(std::slice::from_ref(&bundles));
        prop_assert!(
            !matches!(verdict, Some(ReceiptStatus::Verified | ReceiptStatus::VerifiedFailed)),
            "{:?}", verdict
        );
    }
}
