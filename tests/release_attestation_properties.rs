// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Generated properties of the release attestation set (FR-066, FR-068) over
//! statements that a fictional Sigstore instance really signs.

use std::sync::LazyLock;

use base64::{Engine, engine::general_purpose::STANDARD};
use engineering_assurance::{
    attestation_signing::{
        STATEMENT_V1_TYPE, SigstoreBundleVerifier, SourceWorkflowPolicy, TransparencyRequirement,
        WorkflowIdentityPolicy,
    },
    attestation_verify::{
        ApprovalSource, ArtifactSubject, CYCLONEDX_PREDICATE, ExpectedRelease,
        PROVENANCE_PREDICATE, ReleaseInputs, ReleaseVerdicts, SignedStatement,
        TEST_RESULT_PREDICATE, VERIFICATION_SUMMARY_PREDICATE, canonical_digest,
        verify_release_attestation_set,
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
const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const POLICY: &str = "fictional-policy";
const VERIFIER: &str = "fictional-verifier";
const RELEASER: Workflow = Workflow {
    repository: "fictional/tooling",
    path: ".github/workflows/release.yml",
    reference: "refs/tags/v1",
    source_repository: PROJECT,
    source_path: ".github/workflows/publish.yml",
    source_reference: "refs/tags/v1.2.3",
};

/// Provenance, SBOM, test result and summary, each with its bundle.
type Documents = [(Vec<u8>, Value); 4];

struct Signers {
    instance: Instance,
    verifier: SigstoreBundleVerifier,
}

static SIGNERS: LazyLock<Signers> = LazyLock::new(|| {
    let instance = Instance::new();
    let root = TrustedRoot::from_json(&instance.trusted_root()).expect("trusted root");
    Signers {
        verifier: SigstoreBundleVerifier::new(&root).expect("verifier"),
        instance,
    }
});
static RELEASE: LazyLock<Documents> = LazyLock::new(|| release(|_, _| {}));

fn artifacts() -> Vec<ArtifactSubject> {
    ["a.tar.gz", "b.tar.gz", "c.tar.gz"]
        .map(|name| ArtifactSubject {
            name: name.to_owned(),
            sha256: sha256(name.as_bytes()),
        })
        .into()
}

fn digest(payload: &[u8]) -> Option<String> {
    canonical_digest(payload, |bytes| Ok(sha256(bytes))).ok()
}

fn signed(subject: &[Value], predicate_type: &str, predicate: &Value) -> (Vec<u8>, Value) {
    let payload = json!({
        "_type": STATEMENT_V1_TYPE,
        "subject": subject,
        "predicateType": predicate_type,
        "predicate": predicate,
    })
    .to_string()
    .into_bytes();
    let bundle = SIGNERS.instance.bundle(&RELEASER, COMMIT, &payload);
    (payload, serde_json::from_str(&bundle).expect("bundle"))
}

/// A signed release whose summary lists its subjects and inputs as `arrange`
/// leaves them.
fn release(arrange: impl Fn(&mut Vec<Value>, &mut Vec<Value>)) -> Documents {
    let mut subjects: Vec<Value> = artifacts()
        .iter()
        .map(|artifact| json!({ "name": artifact.name, "digest": { "sha256": artifact.sha256 } }))
        .collect();
    let [provenance, sbom, tests] = [
        (PROVENANCE_PREDICATE, json!({ "fictional": true })),
        (CYCLONEDX_PREDICATE, json!({ "bomFormat": "CycloneDX" })),
        (
            TEST_RESULT_PREDICATE,
            json!({ "result": "PASSED", "passedTests": ["fictional"] }),
        ),
    ]
    .map(|(predicate_type, predicate)| signed(&subjects, predicate_type, &predicate));
    let mut inputs: Vec<Value> = [
        (PROVENANCE_PREDICATE, &provenance),
        (CYCLONEDX_PREDICATE, &sbom),
        (TEST_RESULT_PREDICATE, &tests),
    ]
    .into_iter()
    .map(|(name, (payload, _))| json!({ "uri": name, "digest": { "sha256": digest(payload) } }))
    .collect();
    subjects.push(json!({ "name": "git-commit", "digest": { "gitCommit": COMMIT } }));
    arrange(&mut subjects, &mut inputs);
    let summary = signed(
        &subjects,
        VERIFICATION_SUMMARY_PREDICATE,
        &json!({
            "verifier": { "id": VERIFIER },
            "timeVerified": "2026-01-01T00:00:00Z",
            "resourceUri": "https://github.com/fictional/project/tree/v1.2.3",
            "policy": { "uri": POLICY },
            "inputAttestations": inputs,
            "verificationResult": "PASSED",
            "verifiedLevels": [],
            "approvalSource": "per_pr_statements"
        }),
    );
    [provenance, sbom, tests, summary]
}

fn verifies(documents: &Documents) -> bool {
    let expected = ExpectedRelease {
        repository: PROJECT.to_owned(),
        tag: "v1.2.3".to_owned(),
        commit: COMMIT.to_owned(),
        policy_uri: POLICY.to_owned(),
        verifier_id: VERIFIER.to_owned(),
        artifacts: artifacts(),
        input_digests: [0, 1, 2].map(|input| digest(&documents[input].0).unwrap_or_default()),
        approval_source: ApprovalSource::PerPrStatements,
    };
    let bundles = [0, 1, 2, 3].map(|document| documents[document].1.to_string());
    let [provenance, sbom, test_result, summary] =
        [0, 1, 2, 3].map(|document: usize| SignedStatement {
            payload: &documents[document].0,
            bundle_json: &bundles[document],
        });
    let signer = WorkflowIdentityPolicy {
        repository: RELEASER.repository.to_owned(),
        workflow_path: RELEASER.path.to_owned(),
        references: [RELEASER.reference.to_owned()].into(),
        reference_prefixes: [].into(),
        issuer: ISSUER.to_owned(),
        transparency: TransparencyRequirement::TimestampOnly,
    };
    let source = SourceWorkflowPolicy {
        repository: PROJECT.to_owned(),
        workflow_path: RELEASER.source_path.to_owned(),
        event: "push".to_owned(),
        source_ref: Some(RELEASER.source_reference.to_owned()),
        source_ref_prefix: None,
    };
    verify_release_attestation_set(
        &SIGNERS.verifier,
        &signer,
        &source,
        &expected,
        ReleaseVerdicts {
            release_verified: true,
            roles_satisfied: true,
            approval_source: ApprovalSource::PerPrStatements,
        },
        ReleaseInputs {
            provenance,
            sbom,
            test_result,
        },
        summary,
    )
    .inspect_err(|error| eprintln!("release attestation: {error:?}"))
    .is_ok()
}

/// Where a changed bit goes.
#[derive(Clone, Copy, Debug)]
enum Place {
    File,
    Bundle,
    Both,
    Signature,
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// One changed bit in the statement file, in the statement its bundle
    /// carries, in both, or in the signature of any of the four documents, and
    /// the release does not verify.
    #[test]
    #[trace("FR-066-AC-1", "FR-068-AC-4")]
    fn no_changed_bit_of_a_release_attestation_is_accepted(
        document in 0_usize..4,
        place in prop::sample::select(
            &[Place::File, Place::Bundle, Place::Both, Place::Signature][..]
        ),
        at in any::<Index>(),
        bit in 0_u8..8,
    ) {
        prop_assert!(verifies(&RELEASE));
        let mut documents = RELEASE.clone();
        let (payload, bundle) = &mut documents[document];
        let envelope = &mut bundle["dsseEnvelope"];
        let change = |bytes: &mut Vec<u8>| {
            let at = at.index(bytes.len());
            bytes[at] ^= 1 << bit;
        };
        if matches!(place, Place::Signature) {
            let signature = &mut envelope["signatures"][0]["sig"];
            let mut bytes = STANDARD.decode(signature.as_str().expect("text")).expect("base64");
            change(&mut bytes);
            *signature = json!(STANDARD.encode(bytes));
        } else {
            let mut changed = payload.clone();
            change(&mut changed);
            if matches!(place, Place::Bundle | Place::Both) {
                envelope["payload"] = json!(STANDARD.encode(&changed));
            }
            if matches!(place, Place::File | Place::Both) {
                *payload = changed;
            }
        }
        prop_assert!(!verifies(&documents));
    }

    /// The order of the subjects and of the input attestations of a summary
    /// says nothing; a repeated, exchanged or missing one is refused.
    #[test]
    #[trace("FR-068-AC-4", "FR-068-AC-5")]
    fn a_summary_lists_each_subject_and_input_once_in_any_order(
        subjects in Just([0_usize, 1, 2, 3]).prop_shuffle(),
        inputs in Just([0_usize, 1, 2]).prop_shuffle(),
        in_inputs: bool,
        repeated in proptest::option::of((any::<Index>(), any::<Index>(), any::<bool>())),
    ) {
        let documents = release(|listed_subjects, listed_inputs| {
            *listed_subjects = subjects.map(|index| listed_subjects[index].clone()).into();
            *listed_inputs = inputs.map(|index| listed_inputs[index].clone()).into();
            let list = if in_inputs { listed_inputs } else { listed_subjects };
            if let Some((from, to, added)) = repeated {
                let (from, to) = (from.index(list.len()), to.index(list.len()));
                if added {
                    list.push(list[from].clone());
                } else if from == to {
                    list.remove(from);
                } else {
                    list[to] = list[from].clone();
                }
            }
        });
        prop_assert_eq!(verifies(&documents), repeated.is_none());
    }
}
