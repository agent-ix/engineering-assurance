// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Contract round trips and refusal behavior for FR-096.

use engineering_assurance::release_assurance_contracts::{
    AttemptKind, CheckState, ContentReference, ContractErrorCode, DECISION_PROTOCOL, DecisionKind,
    DecisionOutcome, EVIDENCE_SET_PROTOCOL, EvidenceItem, EvidenceSetManifest, HumanDecision,
    PACKAGE_CUSTODY_PROTOCOL, PACKAGE_DERIVATIVE_PROTOCOL, PACKAGE_MANIFEST_PROTOCOL,
    PackageCustodyPlan, PackageDerivativeLineage, PackageManifest, PackageMember,
    PackageMemberKind, ProducerIdentity, PublicationInventoryEntry, PublicationVisibility,
    SOFTWARE_SUBJECT_PROTOCOL, Sha256Digest, SoftwareSubject, SubjectReference,
    VERIFICATION_ATTEMPT_PROTOCOL, VERIFICATION_RECEIPT_PROTOCOL, VerificationAttempt,
    VerificationCheck, VerificationCheckCode, VerificationOutcome, VerificationReceipt,
    canonical_evidence_set_digest, decode_evidence_set, decode_human_decision,
    decode_package_custody_plan, decode_package_derivative, decode_verification_receipt,
    validate_decision_for_evidence_set, validate_evidence_set, validate_package_custody_plan,
    validate_package_derivative, validate_package_manifest, validate_verification_attempt,
    validate_verification_receipt, verification_exit_code,
};
use ix_trace_rs::trace;

const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn digest() -> Sha256Digest {
    Sha256Digest::parse(DIGEST.to_owned()).expect("fixture digest is valid")
}

fn subject() -> SoftwareSubject {
    SoftwareSubject {
        protocol: SOFTWARE_SUBJECT_PROTOCOL.to_owned(),
        schema_version: 1,
        subject_id: "quoin-wheel".to_owned(),
        name: "quoin".to_owned(),
        version: "0.40.1".to_owned(),
        source_revision: Some("a".repeat(40)),
        artifact_name: "quoin-0.40.1.whl".to_owned(),
        digest: digest(),
    }
}

fn evidence_set() -> EvidenceSetManifest {
    EvidenceSetManifest {
        protocol: EVIDENCE_SET_PROTOCOL.to_owned(),
        version: 1,
        evidence_set_id: "es-001".to_owned(),
        subjects: vec![subject()],
        intended_use: Some(ContentReference {
            id: "use-001".to_owned(),
            path: "evidence/intended-use.json".to_owned(),
            digest: digest(),
        }),
        scope: "release verification".to_owned(),
        required_population: vec!["rust-tests".to_owned()],
        evidence: vec![EvidenceItem {
            evidence_id: "test-run-001".to_owned(),
            location: "evidence/testing/rust-tests.json".to_owned(),
            digest: digest(),
            producer_id: "cargo-test".to_owned(),
            subjects: vec![SubjectReference {
                subject_id: "quoin-wheel".to_owned(),
                digest: digest(),
            }],
        }],
        producers: vec![ProducerIdentity {
            producer_id: "cargo-test".to_owned(),
            name: "cargo test".to_owned(),
            version: "1.90.0".to_owned(),
            invocation_id: "run-001-attempt-1".to_owned(),
        }],
        policies: vec![],
        created_at: "2026-12-06T12:00:00Z".to_owned(),
    }
}

fn initial_attempt(package_id: &str) -> VerificationAttempt {
    VerificationAttempt {
        protocol: VERIFICATION_ATTEMPT_PROTOCOL.to_owned(),
        version: 1,
        attempt_id: format!("{package_id}-attempt-001"),
        package_id: package_id.to_owned(),
        kind: AttemptKind::Initial,
        predecessor: None,
        reason: None,
        actor: "release-owner".to_owned(),
        occurred_at: "2026-12-06T12:30:00Z".to_owned(),
        predecessor_receipt: None,
    }
}

#[test]
#[trace("FR-096-AC-1")]
#[allow(clippy::too_many_lines, reason = "one linked set of contract values")]
fn tc_001_closed_versioned_contracts_round_trip() {
    let set = evidence_set();
    let decision = HumanDecision {
        protocol: DECISION_PROTOCOL.to_owned(),
        version: 1,
        decision_id: "decision-001".to_owned(),
        evidence_set_digest: canonical_evidence_set_digest(&set)
            .expect("fixture evidence-set digest is valid"),
        subjects: set.subjects.clone(),
        kind: DecisionKind::SupplierReleaseAuthorization,
        outcome: DecisionOutcome::Accept,
        authority: "release-manager".to_owned(),
        meaning: "Authorize release of the named artifact".to_owned(),
        signer_identity: "person:example".to_owned(),
        signature: ContentReference {
            id: "sig-001".to_owned(),
            path: "attestations/decision.sigstore.json".to_owned(),
            digest: digest(),
        },
        decided_at: "2026-12-06T13:00:00Z".to_owned(),
    };
    let package = PackageManifest {
        protocol: PACKAGE_MANIFEST_PROTOCOL.to_owned(),
        version: 1,
        package_id: "pkg-001".to_owned(),
        evidence_set_digest: canonical_evidence_set_digest(&set)
            .expect("fixture evidence-set digest is valid"),
        members: vec![PackageMember {
            path: "index.html".to_owned(),
            kind: PackageMemberKind::HtmlReport,
            byte_length: 20,
            digest: digest(),
        }],
        detached_signature_path: "manifest.sig".to_owned(),
        manifest_path: "manifest.json".to_owned(),
        attempt: initial_attempt("pkg-001"),
    };
    let receipt = VerificationReceipt {
        protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
        version: 1,
        package_id: "pkg-001".to_owned(),
        manifest_digest: digest(),
        historical: None,
        current: VerificationOutcome::Satisfied,
        checks: vec![VerificationCheck {
            check_id: "check-001".to_owned(),
            code: VerificationCheckCode::PackageIntegrityVerified,
            state: CheckState::Satisfied,
            message: "All listed bytes match".to_owned(),
            paths: vec!["index.html".to_owned()],
        }],
        required_check_ids: vec!["check-001".to_owned()],
        verified_at: "2026-12-06T14:00:00Z".to_owned(),
    };

    for value in [
        serde_json::to_value(subject()).expect("subject serializes"),
        serde_json::to_value(&set).expect("evidence set serializes"),
        serde_json::to_value(&decision).expect("decision serializes"),
        serde_json::to_value(&package).expect("package serializes"),
        serde_json::to_value(&package.attempt).expect("attempt serializes"),
        serde_json::to_value(&receipt).expect("receipt serializes"),
    ] {
        assert!(!value.is_null());
    }
    assert_eq!(
        serde_json::from_value::<SoftwareSubject>(
            serde_json::to_value(subject()).expect("subject serializes")
        )
        .expect("subject round trips"),
        subject()
    );
    assert_eq!(
        serde_json::from_value::<EvidenceSetManifest>(
            serde_json::to_value(&set).expect("evidence set serializes")
        )
        .expect("evidence set round trips"),
        set
    );
    assert_eq!(
        serde_json::from_value::<HumanDecision>(
            serde_json::to_value(&decision).expect("decision serializes")
        )
        .expect("decision round trips"),
        decision
    );
    assert_eq!(
        serde_json::from_value::<PackageManifest>(
            serde_json::to_value(&package).expect("package serializes")
        )
        .expect("package round trips"),
        package
    );
    assert_eq!(
        serde_json::from_value::<VerificationAttempt>(
            serde_json::to_value(&package.attempt).expect("attempt serializes")
        )
        .expect("attempt round trips"),
        package.attempt
    );
    assert_eq!(
        serde_json::from_value::<VerificationReceipt>(
            serde_json::to_value(&receipt).expect("receipt serializes")
        )
        .expect("receipt round trips"),
        receipt
    );
    assert!(validate_verification_receipt(&receipt).is_ok());
}

#[test]
#[trace("FR-096-AC-2")]
fn tc_002_unknown_owned_fields_versions_and_bad_digests_are_rejected() {
    let mut value = serde_json::to_value(evidence_set()).expect("fixture serializes");
    value["unowned"] = serde_json::json!(true);
    assert_eq!(
        decode_evidence_set(&serde_json::to_vec(&value).expect("unknown field fixture serializes"))
            .expect_err("unknown owned fields are rejected")
            .code,
        ContractErrorCode::DeserializationInvalid
    );

    let mut unknown_version = evidence_set();
    unknown_version.version = 2;
    assert_eq!(
        decode_evidence_set(
            &serde_json::to_vec(&unknown_version).expect("unsupported version serializes")
        )
        .expect_err("unknown version is rejected by the public decoder")
        .code,
        ContractErrorCode::VersionUnsupported
    );

    let mut invalid_timestamp = evidence_set();
    invalid_timestamp.created_at = "not-a-time".to_owned();
    assert_eq!(
        validate_evidence_set(&invalid_timestamp)
            .expect_err("invalid evidence-set timestamp is rejected")
            .code,
        ContractErrorCode::TimestampInvalid
    );

    let mut malformed_digest =
        serde_json::to_value(evidence_set()).expect("evidence-set fixture serializes");
    malformed_digest["subjects"][0]["digest"] =
        serde_json::json!("0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF");
    let malformed_digest =
        serde_json::to_vec(&malformed_digest).expect("digest fixture serializes");
    assert_eq!(
        decode_evidence_set(&malformed_digest)
            .expect_err("malformed digest is rejected")
            .code,
        ContractErrorCode::DigestInvalid
    );
}

#[test]
#[trace("FR-096-AC-2", "FR-096-AC-3")]
fn tc_003_duplicate_joins_and_stale_decisions_are_rejected() {
    let mut set = evidence_set();
    set.subjects.push(subject());
    assert_eq!(
        validate_evidence_set(&set)
            .expect_err("duplicate subject is rejected")
            .code,
        ContractErrorCode::IdentityDuplicate
    );

    let mut conflicting = evidence_set();
    conflicting.subjects.push(SoftwareSubject {
        digest: Sha256Digest::parse("f".repeat(64)).expect("conflicting digest is valid"),
        ..subject()
    });
    assert_eq!(
        validate_evidence_set(&conflicting)
            .expect_err("conflicting subject identity is rejected")
            .code,
        ContractErrorCode::IdentityConflict
    );

    let machine_decision = serde_json::json!({
        "protocol": DECISION_PROTOCOL,
        "version": 1,
        "decisionId": "decision-machine",
        "evidenceSetDigest": DIGEST,
        "subjects": [subject()],
        "kind": "machine_assertion",
        "outcome": "accept",
        "authority": "automated",
        "meaning": "assertion only",
        "signerIdentity": "machine:test",
        "signature": {"id": "sig", "path": "sig.json", "digest": DIGEST},
        "decidedAt": "2026-12-06T13:00:00Z"
    });
    assert!(serde_json::from_value::<HumanDecision>(machine_decision).is_err());

    let set = evidence_set();
    let decision = HumanDecision {
        protocol: DECISION_PROTOCOL.to_owned(),
        version: 1,
        decision_id: "decision-001".to_owned(),
        evidence_set_digest: canonical_evidence_set_digest(&set)
            .expect("fixture evidence-set digest is valid"),
        subjects: set.subjects.clone(),
        kind: DecisionKind::Review,
        outcome: DecisionOutcome::Accept,
        authority: "reviewer".to_owned(),
        meaning: "Review complete".to_owned(),
        signer_identity: "person:reviewer".to_owned(),
        signature: ContentReference {
            id: "sig-001".to_owned(),
            path: "attestations/review.sigstore.json".to_owned(),
            digest: digest(),
        },
        decided_at: "2026-12-06T13:00:00Z".to_owned(),
    };
    let decision_bytes = serde_json::to_vec(&decision).expect("decision serializes");
    assert!(decode_human_decision(&decision_bytes, &set).is_ok());
    assert!(validate_decision_for_evidence_set(&decision, &set).is_ok());
    let mut changed_set = set.clone();
    changed_set.scope = "different exact scope".to_owned();
    assert_eq!(
        validate_decision_for_evidence_set(&decision, &changed_set)
            .expect_err("decision for an earlier set is stale")
            .code,
        ContractErrorCode::DecisionEvidenceSetMismatch
    );
    assert_eq!(
        decode_human_decision(&decision_bytes, &changed_set)
            .expect_err("public decoder rejects a stale decision")
            .code,
        ContractErrorCode::DecisionEvidenceSetMismatch
    );

    let mut unresolved = set;
    unresolved.evidence[0].producer_id = "unknown-producer".to_owned();
    assert_eq!(
        validate_evidence_set(&unresolved)
            .expect_err("unresolved producer is rejected")
            .code,
        ContractErrorCode::ReferenceUnresolved
    );

    let mut mixed_revision = evidence_set();
    mixed_revision.evidence[0].subjects[0].digest =
        Sha256Digest::parse("f".repeat(64)).expect("alternate revision digest is valid");
    assert_eq!(
        validate_evidence_set(&mixed_revision)
            .expect_err("evidence for a mixed subject revision is rejected")
            .code,
        ContractErrorCode::SubjectDigestMismatch
    );
}

#[test]
#[trace("FR-096-AC-4", "FR-096-AC-5")]
fn tc_004_package_cycle_exclusions_paths_and_amendment_history_are_checked() {
    let mut package = PackageManifest {
        protocol: PACKAGE_MANIFEST_PROTOCOL.to_owned(),
        version: 1,
        package_id: "pkg-001".to_owned(),
        evidence_set_digest: digest(),
        members: vec![PackageMember {
            path: "manifest.json".to_owned(),
            kind: PackageMemberKind::JsonReport,
            byte_length: 20,
            digest: digest(),
        }],
        detached_signature_path: "manifest.sig".to_owned(),
        manifest_path: "manifest.json".to_owned(),
        attempt: initial_attempt("pkg-001"),
    };
    assert!(validate_verification_attempt(&package.attempt).is_ok());
    assert_eq!(
        validate_package_manifest(&package)
            .expect_err("manifest cannot list itself")
            .code,
        ContractErrorCode::PackagePathConflict
    );

    package.members[0].path = "manifest.sig".to_owned();
    assert_eq!(
        validate_package_manifest(&package)
            .expect_err("detached signature cannot list itself")
            .code,
        ContractErrorCode::PackagePathConflict
    );

    package.members[0].path = "index.html".to_owned();
    package.attempt.kind = AttemptKind::Correction;
    package.attempt.predecessor = Some(ContentReference {
        id: "pkg-prior".to_owned(),
        path: "previous/manifest.json".to_owned(),
        digest: digest(),
    });
    assert_eq!(
        validate_package_manifest(&package)
            .expect_err("amendment requires reason and predecessor receipt")
            .code,
        ContractErrorCode::PackageHistoryIncomplete
    );
    assert_eq!(
        validate_verification_attempt(&package.attempt)
            .expect_err("amendment history requires a reason and predecessor receipt")
            .code,
        ContractErrorCode::PackageHistoryIncomplete
    );
    package.attempt.reason = Some("Corrected omitted attempt history".to_owned());
    package.attempt.predecessor_receipt = Some(ContentReference {
        id: "receipt-prior".to_owned(),
        path: "previous/verification-receipt.json".to_owned(),
        digest: digest(),
    });
    assert!(validate_package_manifest(&package).is_ok());

    for kind in [
        AttemptKind::Correction,
        AttemptKind::Invalidation,
        AttemptKind::Withdrawal,
        AttemptKind::Supersession,
    ] {
        let attempt = VerificationAttempt {
            kind,
            predecessor: package.attempt.predecessor.clone(),
            reason: Some("Lifecycle change retained".to_owned()),
            predecessor_receipt: package.attempt.predecessor_receipt.clone(),
            ..initial_attempt("pkg-002")
        };
        assert!(validate_verification_attempt(&attempt).is_ok());
    }
}

#[test]
#[trace("FR-096-AC-5")]
fn a_withdrawal_or_supersession_without_its_history_is_refused() {
    let reference = |id: &str| ContentReference {
        id: id.to_owned(),
        path: format!("previous/{id}.json"),
        digest: digest(),
    };
    for kind in [AttemptKind::Withdrawal, AttemptKind::Supersession] {
        let linked = VerificationAttempt {
            kind,
            predecessor: Some(reference("pkg-001")),
            reason: Some("Replaced by a later release".to_owned()),
            predecessor_receipt: Some(reference("receipt-001")),
            ..initial_attempt("pkg-002")
        };
        assert!(validate_verification_attempt(&linked).is_ok(), "{kind:?}");
        for unlinked in [
            VerificationAttempt {
                predecessor: None,
                ..linked.clone()
            },
            VerificationAttempt {
                reason: None,
                ..linked.clone()
            },
            VerificationAttempt {
                predecessor_receipt: None,
                ..linked.clone()
            },
        ] {
            assert_eq!(
                validate_verification_attempt(&unlinked)
                    .expect_err("history is retained")
                    .code,
                ContractErrorCode::PackageHistoryIncomplete,
                "{unlinked:?}"
            );
        }
        for (unnamed, code) in [
            (
                VerificationAttempt {
                    actor: " ".to_owned(),
                    ..linked.clone()
                },
                ContractErrorCode::FieldEmpty,
            ),
            (
                VerificationAttempt {
                    occurred_at: "yesterday".to_owned(),
                    ..linked.clone()
                },
                ContractErrorCode::TimestampInvalid,
            ),
        ] {
            assert_eq!(
                validate_verification_attempt(&unnamed)
                    .expect_err("actor and time are retained")
                    .code,
                code
            );
        }
    }
}

#[test]
#[trace("FR-096-AC-6")]
fn tc_005_verification_outcomes_keep_exit_classes_distinct() {
    assert_eq!(verification_exit_code(VerificationOutcome::Satisfied), 0);
    assert_eq!(
        verification_exit_code(VerificationOutcome::NegativeOrIncomplete),
        1
    );
    assert_eq!(
        verification_exit_code(VerificationOutcome::InvalidOrUnavailable),
        2
    );

    let with_optional_unavailable_check = VerificationReceipt {
        protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
        version: 1,
        package_id: "pkg-001".to_owned(),
        manifest_digest: digest(),
        historical: None,
        current: VerificationOutcome::Satisfied,
        checks: vec![
            VerificationCheck {
                check_id: "required-integrity".to_owned(),
                code: VerificationCheckCode::PackageIntegrityVerified,
                state: CheckState::Satisfied,
                message: "Required integrity check passed".to_owned(),
                paths: vec![],
            },
            VerificationCheck {
                check_id: "optional-live-check".to_owned(),
                code: VerificationCheckCode::VerificationUnavailable,
                state: CheckState::Unavailable,
                message: "Optional live check was not repeated".to_owned(),
                paths: vec![],
            },
        ],
        required_check_ids: vec!["required-integrity".to_owned()],
        verified_at: "2026-12-06T14:00:00Z".to_owned(),
    };
    assert!(validate_verification_receipt(&with_optional_unavailable_check).is_ok());

    let mut inconsistent = VerificationReceipt {
        protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
        version: 1,
        package_id: "pkg-001".to_owned(),
        manifest_digest: digest(),
        historical: None,
        current: VerificationOutcome::Satisfied,
        checks: vec![VerificationCheck {
            check_id: "check-001".to_owned(),
            code: VerificationCheckCode::FactsFailed,
            state: CheckState::Failed,
            message: "A factual check failed".to_owned(),
            paths: vec![],
        }],
        required_check_ids: vec!["check-001".to_owned()],
        verified_at: "2026-12-06T14:00:00Z".to_owned(),
    };
    assert_eq!(
        validate_verification_receipt(&inconsistent)
            .expect_err("positive summary cannot hide a failed check")
            .code,
        ContractErrorCode::ReceiptOutcomeMismatch
    );
    assert_eq!(
        decode_verification_receipt(
            &serde_json::to_vec(&inconsistent).expect("inconsistent receipt serializes")
        )
        .expect_err("public decoder runs semantic receipt validation")
        .code,
        ContractErrorCode::ReceiptOutcomeMismatch
    );

    inconsistent.current = VerificationOutcome::NegativeOrIncomplete;
    inconsistent.checks.push(VerificationCheck {
        check_id: "check-002".to_owned(),
        code: VerificationCheckCode::VerificationUnavailable,
        state: CheckState::Unavailable,
        message: "A required verifier is unavailable".to_owned(),
        paths: vec![],
    });
    inconsistent.required_check_ids.push("check-002".to_owned());
    assert_eq!(
        validate_verification_receipt(&inconsistent)
            .expect_err("unavailable required checks take exit class 2 over negative results")
            .code,
        ContractErrorCode::ReceiptOutcomeMismatch
    );
    inconsistent.current = VerificationOutcome::InvalidOrUnavailable;
    assert!(validate_verification_receipt(&inconsistent).is_ok());

    inconsistent
        .required_check_ids
        .push("omitted-check".to_owned());
    assert_eq!(
        validate_verification_receipt(&inconsistent)
            .expect_err("receipt cannot omit a declared required check")
            .code,
        ContractErrorCode::ReferenceUnresolved
    );
}

#[test]
#[trace("FR-100-AC-7")]
fn a_custody_plan_keeps_public_and_controlled_audiences_apart() {
    let entry = |path: &str, visibility: &str| serde_json::json!({ "path": path, "visibility": visibility, "derivativeOf": null });
    let decode = |inventory: serde_json::Value| {
        let plan = serde_json::json!({
            "protocol": PACKAGE_CUSTODY_PROTOCOL, "version": 1,
            "recordOwner": "release-assurance-team",
            "retentionPolicyReference": null, "accessPolicyReference": null,
            "archiveDestination": "matching release asset",
            "accessResponsibility": "release-access-owners",
            "retrievalResponsibility": "release-operations",
            "recoveryResponsibility": "archive-recovery",
            "publicationInventory": inventory,
            "historicalVerificationReferences": [{
                "id": "receipt-001", "path": "receipts/verify-001.json",
                "digest": digest().as_str()
            }]
        });
        decode_package_custody_plan(&serde_json::to_vec(&plan).expect("plan encodes"))
            .map_err(|error| error.code)
    };

    let plan = decode(serde_json::json!([
        entry("report/summary.md", "public"),
        entry("evidence/unit-tests.txt", "controlled")
    ]))
    .expect("both audiences are accepted");
    let audience = |path: &str| {
        plan.publication_inventory
            .iter()
            .find(|item| item.path == path)
            .map(|item| item.visibility)
    };
    assert_eq!(
        audience("report/summary.md"),
        Some(PublicationVisibility::Public)
    );
    assert_eq!(
        audience("evidence/unit-tests.txt"),
        Some(PublicationVisibility::Controlled)
    );
    // A member the inventory leaves out has no audience.
    assert_eq!(audience("evidence/set.json"), None);

    assert_eq!(
        decode(serde_json::json!([
            entry("report/summary.md", "controlled"),
            entry("report/summary.md", "public")
        ])),
        Err(ContractErrorCode::PackagePathConflict)
    );
    for inventory in [
        serde_json::json!([{ "path": "report/summary.md", "derivativeOf": null }]),
        serde_json::json!([entry("report/summary.md", "internal")]),
    ] {
        assert_eq!(
            decode(inventory),
            Err(ContractErrorCode::DeserializationInvalid)
        );
    }
}

#[test]
#[trace("FR-100-AC-1", "FR-100-AC-2")]
fn tc_006_custody_plan_requires_explicit_inventory_and_responsibilities() {
    let plan = PackageCustodyPlan {
        protocol: PACKAGE_CUSTODY_PROTOCOL.to_owned(),
        version: 1,
        record_owner: "release-assurance-team".to_owned(),
        retention_policy_reference: None,
        access_policy_reference: None,
        archive_destination: "https://archive.example.invalid/releases".to_owned(),
        access_responsibility: "release-access-owners".to_owned(),
        retrieval_responsibility: "release-operations".to_owned(),
        recovery_responsibility: "archive-recovery".to_owned(),
        publication_inventory: vec![PublicationInventoryEntry {
            path: "reports/summary.md".to_owned(),
            visibility: PublicationVisibility::Public,
            derivative_of: None,
        }],
        historical_verification_references: vec![ContentReference {
            id: "receipt-001".to_owned(),
            path: "receipts/verify-001.json".to_owned(),
            digest: digest(),
        }],
    };
    let encoded = serde_json::to_vec(&plan).expect("custody plan serializes");
    let decoded: PackageCustodyPlan =
        serde_json::from_slice(&encoded).expect("closed custody plan round-trips");
    assert_eq!(decoded, plan);
    assert_eq!(
        decode_package_custody_plan(&encoded).expect("custody plan validates"),
        decoded
    );

    let no_publication = PackageCustodyPlan {
        publication_inventory: vec![],
        ..decoded.clone()
    };
    assert!(validate_package_custody_plan(&no_publication).is_ok());

    assert_access_responsibility_contract(&decoded);

    let duplicate = PackageCustodyPlan {
        publication_inventory: vec![
            decoded.publication_inventory[0].clone(),
            decoded.publication_inventory[0].clone(),
        ],
        ..decoded.clone()
    };
    assert_eq!(
        validate_package_custody_plan(&duplicate)
            .expect_err("duplicate publication paths are refused")
            .code,
        ContractErrorCode::PackagePathConflict
    );

    for path in ["../private.json", "C:/private.json"] {
        let unsafe_path = PackageCustodyPlan {
            publication_inventory: vec![PublicationInventoryEntry {
                path: path.to_owned(),
                visibility: PublicationVisibility::Public,
                derivative_of: None,
            }],
            ..decoded.clone()
        };
        assert_eq!(
            validate_package_custody_plan(&unsafe_path)
                .expect_err("unsafe publication path is refused")
                .code,
            ContractErrorCode::PackagePathInvalid
        );
    }

    let no_history = PackageCustodyPlan {
        historical_verification_references: vec![],
        ..decoded
    };
    assert_eq!(
        validate_package_custody_plan(&no_history)
            .expect_err("historical verification references are retained")
            .code,
        ContractErrorCode::ReferenceUnresolved
    );

    let mut unknown_field = serde_json::to_value(&plan).expect("custody plan converts to json");
    unknown_field["unreviewed"] = serde_json::json!(true);
    assert_eq!(
        decode_package_custody_plan(&serde_json::to_vec(&unknown_field).expect("json encodes"))
            .expect_err("unknown custody fields are refused")
            .code,
        ContractErrorCode::DeserializationInvalid
    );

    let unsupported_version = PackageCustodyPlan { version: 2, ..plan };
    assert_eq!(
        validate_package_custody_plan(&unsupported_version)
            .expect_err("unknown custody protocol versions are refused")
            .code,
        ContractErrorCode::VersionUnsupported
    );
}

fn assert_access_responsibility_contract(plan: &PackageCustodyPlan) {
    let absent_access_policy = PackageCustodyPlan {
        access_policy_reference: None,
        ..plan.clone()
    };
    assert!(validate_package_custody_plan(&absent_access_policy).is_ok());
    for invalid in [
        PackageCustodyPlan {
            access_responsibility: "  ".to_owned(),
            ..plan.clone()
        },
        PackageCustodyPlan {
            access_policy_reference: Some("  ".to_owned()),
            ..plan.clone()
        },
    ] {
        assert_eq!(
            validate_package_custody_plan(&invalid)
                .expect_err("empty access responsibility or reference is refused")
                .code,
            ContractErrorCode::FieldEmpty
        );
    }
}

#[test]
#[trace("FR-100-AC-3")]
fn tc_007_derivative_lineage_preserves_source_and_discloses_withheld_evidence() {
    let derivative = PackageDerivativeLineage {
        protocol: PACKAGE_DERIVATIVE_PROTOCOL.to_owned(),
        version: 1,
        derivative_id: "pkg-public-redacted-002".to_owned(),
        source: ContentReference {
            id: "pkg-controlled-001".to_owned(),
            path: "archive/pkg-controlled-001.tar".to_owned(),
            digest: digest(),
        },
        transformation: "redaction-profile-7".to_owned(),
        actor: "release-operations".to_owned(),
        occurred_at: "2026-12-06T14:00:00Z".to_owned(),
        withheld_required_evidence: vec!["private-supplier-report".to_owned()],
    };
    let encoded = serde_json::to_vec(&derivative).expect("derivative serializes");
    let decoded: PackageDerivativeLineage =
        serde_json::from_slice(&encoded).expect("closed derivative round-trips");
    assert_eq!(decoded, derivative);
    assert_eq!(
        decode_package_derivative(&encoded).expect("derivative validates"),
        decoded
    );

    let duplicate_withheld = PackageDerivativeLineage {
        withheld_required_evidence: vec![
            "private-supplier-report".to_owned(),
            "private-supplier-report".to_owned(),
        ],
        ..decoded
    };
    assert_eq!(
        validate_package_derivative(&duplicate_withheld)
            .expect_err("duplicate withheld identities are refused")
            .code,
        ContractErrorCode::IdentityDuplicate
    );

    let same_identity = PackageDerivativeLineage {
        derivative_id: "pkg-controlled-001".to_owned(),
        ..derivative
    };
    assert_eq!(
        validate_package_derivative(&same_identity)
            .expect_err("derivative has a distinct identity from its source")
            .code,
        ContractErrorCode::IdentityConflict
    );
}

#[test]
#[trace("FR-096-AC-8")]
fn receipt_validation_rejects_a_check_code_that_contradicts_its_state() {
    use VerificationCheckCode as Code;
    let receipt = |code, state, current| VerificationReceipt {
        protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
        version: 1,
        package_id: "pkg-001".to_owned(),
        manifest_digest: digest(),
        historical: None,
        current,
        checks: vec![VerificationCheck {
            check_id: "check-001".to_owned(),
            code,
            state,
            message: "Fixture check".to_owned(),
            paths: vec![],
        }],
        required_check_ids: vec!["check-001".to_owned()],
        verified_at: "2026-12-06T14:00:00Z".to_owned(),
    };
    let success = [
        (Code::PackageIntegrityVerified, "package_integrity_verified"),
        (Code::EvidenceComplete, "evidence_complete"),
        (Code::FactsPassed, "facts_passed"),
        (Code::SubjectVerified, "subject_verified"),
        (Code::TrustPolicyLoaded, "trust_policy_loaded"),
        (Code::TrustEstablished, "trust_established"),
    ];
    let other = [
        Code::EvidenceIncomplete,
        Code::FactsFailed,
        Code::PolicyRejected,
        Code::DecisionInvalid,
        Code::SubjectMismatch,
        Code::PackageIntegrityFailure,
        Code::TrustUntrusted,
        Code::VerificationUnavailable,
    ];
    for (code, wire) in success {
        assert_eq!(serde_json::to_value(code).expect("code serializes"), wire);
        let satisfied = receipt(code, CheckState::Satisfied, VerificationOutcome::Satisfied);
        assert!(validate_verification_receipt(&satisfied).is_ok(), "{wire}");
        let failed = receipt(
            code,
            CheckState::Failed,
            VerificationOutcome::NegativeOrIncomplete,
        );
        assert_eq!(
            validate_verification_receipt(&failed)
                .expect_err("a success code cannot report a failure")
                .code,
            ContractErrorCode::CheckCodeStateMismatch
        );
    }
    for code in other {
        let satisfied = receipt(code, CheckState::Satisfied, VerificationOutcome::Satisfied);
        let bytes = serde_json::to_vec(&satisfied).expect("receipt serializes");
        assert_eq!(
            decode_verification_receipt(&bytes)
                .expect_err("a negative code cannot report success")
                .code,
            ContractErrorCode::CheckCodeStateMismatch,
            "{code:?}"
        );
    }
}
