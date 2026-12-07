// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Contract tests for the pure grading of signature sets (FR-097).

use engineering_assurance::signature_grade::{
    ApprovalKind, EvaluationInstant, GradeInput, GradeOutcome, Graded, InstantSource,
    PolicyDocument, PolicyRefusal, Primary, SecondEvidence, SignatureGrade, SshRecord,
    VerifierPolicy, grade_signatures,
};
use engineering_assurance::signature_verify::{
    AUTHENTICATOR_ENROLLMENT_PROTOCOL, AuthenticatorClass, AuthenticatorEnrollment,
    AuthenticatorEnrollmentEntry, EvidencedGesture, KeyRole, KeyType, Mapping, Reason,
    SignatureKind, Signer, SignerSource, Status, TargetKind, Verdict,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

const SIGNER: &str = "signer@example.invalid";
const OTHER: &str = "other@example.invalid";
/// 2030-01-01T00:00:00Z, the cut-over of the fixtures.
const CUT_OVER: u64 = 1_893_456_000;
const CUT_OVER_TEXT: &str = "2030-01-01T00:00:00Z";
const EVERY: [&str; 6] = [
    "ecdsa",
    "ed25519",
    "ecdsa_sk",
    "ed25519_sk",
    "ecdsa384_sk",
    "mldsa44_ed25519",
];

fn fingerprint(letter: char) -> String {
    format!("SHA256:{}A", letter.to_string().repeat(42))
}

fn record(key_type: KeyType, letter: char) -> SshRecord {
    SshRecord {
        key_type,
        fingerprint: fingerprint(letter),
    }
}

fn entry(
    principal: &str,
    role: KeyRole,
    key_type: KeyType,
    letter: char,
) -> AuthenticatorEnrollmentEntry {
    AuthenticatorEnrollmentEntry {
        principal: principal.to_owned(),
        role,
        key_type,
        key_fingerprint: fingerprint(letter),
        authenticator_class: AuthenticatorClass::Software,
    }
}

fn enrollment(entries: Vec<AuthenticatorEnrollmentEntry>) -> AuthenticatorEnrollment {
    AuthenticatorEnrollment {
        protocol: AUTHENTICATOR_ENROLLMENT_PROTOCOL.to_owned(),
        allowed_signers_sha256: format!("sha256:{}", "0".repeat(64)),
        entries,
    }
}

fn rule(accepted: &[&str], minimum: &str, require_post_quantum: bool) -> Value {
    json!({
        "accepted_key_types": accepted,
        "minimum_tier": minimum,
        "require_post_quantum": require_post_quantum,
    })
}

fn document(default_rule: Value) -> Value {
    let mut document = json!({"protocol": "engineering-assurance.verifier-policy/v1"});
    document["default_rule"] = default_rule;
    document
}

/// Decodes and checks policy text, as the adapter does with captured bytes.
fn read_policy(text: &str) -> Result<VerifierPolicy, Option<PolicyRefusal>> {
    let document: PolicyDocument = serde_json::from_str(text).map_err(|_| None)?;
    VerifierPolicy::try_from_document(document, "sha256:policy".to_owned()).map_err(Some)
}

fn policy(value: &Value) -> VerifierPolicy {
    read_policy(&value.to_string()).expect("policy")
}

fn at(seconds: u64) -> EvaluationInstant {
    EvaluationInstant {
        seconds,
        source: InstantSource::HostClock,
    }
}

fn tag(primary: SshRecord) -> GradeInput<'static> {
    GradeInput {
        target: TargetKind::Tag,
        principal: SIGNER,
        primary: Primary::Ssh(Some(primary)),
        second: SecondEvidence::Absent,
        enrollment: None,
    }
}

fn gitsign() -> GradeInput<'static> {
    GradeInput {
        target: TargetKind::Tag,
        principal: SIGNER,
        primary: Primary::Gitsign,
        second: SecondEvidence::Absent,
        enrollment: None,
    }
}

fn grade(input: &GradeInput<'_>, policy: &VerifierPolicy) -> Graded {
    grade_signatures(input, policy, None, at(CUT_OVER))
}

fn grading(graded: &Graded) -> Value {
    serde_json::to_value(&graded.grading).expect("grading")
}

const fn refused(grade: SignatureGrade) -> GradeOutcome {
    GradeOutcome::Grade(grade)
}

#[test]
#[trace("FR-097-AC-1")]
fn the_built_in_policy_accepts_a_classical_signature_and_names_its_source() {
    for (key_type, name, tier) in [
        (KeyType::Ed25519, "ed25519", "classical_256"),
        (KeyType::Ed25519Sk, "ed25519_sk", "classical_256"),
        (KeyType::Ecdsa384Sk, "ecdsa384_sk", "classical_384"),
    ] {
        let graded = grade(&tag(record(key_type, 'a')), &VerifierPolicy::built_in());
        assert_eq!(graded.outcome, GradeOutcome::SignedValid);
        assert_eq!(
            grading(&graded),
            json!({
                "rule": "built_in_default",
                "policy_source": "built_in",
                "evaluated_at": CUT_OVER_TEXT,
                "evaluated_at_source": "host_clock",
                "post_quantum_deferred": false,
                "tier": tier,
                "second_signature": "absent",
                "signatures": [{
                    "role": "primary",
                    "signature_kind": "ssh",
                    "valid": true,
                    "key_type": name,
                    "key_fingerprint": fingerprint('a'),
                    "tier": tier,
                    "type_accepted": true,
                }],
            })
        );
    }
    let configured = policy(&document(rule(&["ed25519"], "classical_256", false)));
    let graded = grade(&tag(record(KeyType::Ed25519, 'a')), &configured);
    assert_eq!(graded.outcome, GradeOutcome::SignedValid);
    assert_eq!(
        graded.grading.policy_sha256.as_deref(),
        Some("sha256:policy")
    );
    assert_eq!(grading(&graded)["policy_source"], "file");
    assert_eq!(grading(&graded)["rule"], "configured_default");
}

#[test]
#[trace("FR-097-AC-19")]
fn an_rsa_or_dsa_signature_is_weak_with_no_policy_file() {
    for key_type in [KeyType::Rsa, KeyType::Dsa] {
        let graded = grade(&tag(record(key_type, 'a')), &VerifierPolicy::built_in());
        assert_eq!(graded.outcome, refused(SignatureGrade::WeakAlgorithm));
        assert_eq!(graded.grading.signatures[0].type_accepted, Some(false));
    }
}

#[test]
#[trace("FR-097-AC-2")]
fn every_broken_policy_document_is_refused() {
    let good = rule(&["ed25519"], "classical_256", false);
    let dual = rule(&["ed25519", "mldsa44_ed25519"], "classical_256", true);
    let with = |member: &str, value: Value| {
        let mut changed = document(good.clone());
        changed[member] = value;
        changed.to_string()
    };
    let with_default = |value: Value| document(value).to_string();
    let kind_rule = json!({"kind": "release", "rule": good});
    let good_text = document(good.clone()).to_string();
    let dual_text = document(dual.clone()).to_string();
    let decoding_refusals = [
        "[]".to_owned(),
        "{".to_owned(),
        // The array forms a derived struct would otherwise read.
        json!(["engineering-assurance.verifier-policy/v1", good]).to_string(),
        with_default(json!([["ed25519"], "classical_256", false])),
        with("kind_rules", json!([["release", good]])),
        with(
            "kind_rules",
            json!([{"kind": "release", "rule": [["ed25519"], "classical_256", false]}]),
        ),
        with("extra", json!(true)),
        good_text.replacen('{', "{\"protocol\":\"x\",", 1),
        good_text.replace(
            "\"minimum_tier\"",
            "\"minimum_tier\":\"classical_256\",\"minimum_tier\"",
        ),
        with_default(rule(&[], "classical_256", false)),
        with_default(rule(&["ed25519", "ed25519"], "classical_256", false)),
        with_default(rule(&["rsa", "ed25519"], "classical_256", false)),
        with_default(rule(&["dsa", "ed25519"], "classical_256", false)),
        with_default(rule(&["ed25519"], "post_quantum_dual", false)),
        with_default(rule(&["mldsa44_ed25519"], "post_quantum_dual", false)),
        with_default(rule(&["ed25519"], "classical_384", false)),
        with_default(rule(&["ed25519"], "classical_256", true)),
        with("kind_rules", json!([{"kind": "unknown", "rule": good}])),
        with("kind_rules", json!(null)),
        with("cut_over", json!(null)),
        with("cut_over", json!(CUT_OVER)),
    ];
    for text in decoding_refusals {
        assert_eq!(read_policy(&text), Err(None), "{text}");
    }
    let mut wrong_protocol = document(good.clone());
    wrong_protocol["protocol"] = json!("engineering-assurance.verifier-policy/v2");
    let mut unverifiable_kind = document(good.clone());
    unverifiable_kind["kind_rules"] = json!([{
        "kind": "release",
        "rule": rule(&["ed25519", "mldsa87_p384"], "classical_256", false),
    }]);
    let mut malformed_cut_over: Value = serde_json::from_str(&dual_text).expect("dual");
    malformed_cut_over["cut_over"] = json!("2030-01-01T00:00:00+00:00");
    for (value, expected) in [
        (wrong_protocol, PolicyRefusal::Protocol),
        (
            document(rule(&["mldsa87_p384"], "classical_256", false)),
            PolicyRefusal::UnverifiableKeyType,
        ),
        (unverifiable_kind, PolicyRefusal::UnverifiableKeyType),
        (
            serde_json::from_str(&with("kind_rules", json!([kind_rule, kind_rule]))).expect("json"),
            PolicyRefusal::RepeatedKind,
        ),
        (malformed_cut_over, PolicyRefusal::CutOver),
        (
            serde_json::from_str(&with("cut_over", json!(CUT_OVER_TEXT))).expect("json"),
            PolicyRefusal::CutOverWithoutPostQuantum,
        ),
    ] {
        assert_eq!(
            read_policy(&value.to_string()),
            Err(Some(expected)),
            "{value}"
        );
    }
    // A cut-over is accepted when any rule requires post-quantum.
    let mut kind_only = document(good.clone());
    kind_only["kind_rules"] = json!([{"kind": "release", "rule": dual}]);
    kind_only["cut_over"] = json!(CUT_OVER_TEXT);
    policy(&kind_only);
}

#[test]
#[trace("FR-097-AC-4", "FR-097-AC-17")]
fn a_kind_rule_replaces_the_default_rule_whole() {
    let mut value = document(rule(&EVERY, "classical_256", false));
    value["kind_rules"] = json!([
        {"kind": "release", "rule": rule(&EVERY, "classical_256", true)},
        {"kind": "risk_rating", "rule": rule(&["ecdsa"], "classical_256", false)},
    ]);
    let policy = policy(&value);
    let input = tag(record(KeyType::Ed25519, 'a'));
    for (kind, name, expected) in [
        (None, "configured_default", GradeOutcome::SignedValid),
        (
            Some(ApprovalKind::ChangeApproval),
            "configured_default",
            GradeOutcome::SignedValid,
        ),
        (
            Some(ApprovalKind::ProofCheckpoint),
            "configured_default",
            GradeOutcome::SignedValid,
        ),
        (
            Some(ApprovalKind::Release),
            "release",
            refused(SignatureGrade::PostQuantumMissing),
        ),
        (
            Some(ApprovalKind::RiskRating),
            "risk_rating",
            refused(SignatureGrade::WeakAlgorithm),
        ),
    ] {
        let graded = grade_signatures(&input, &policy, kind, at(CUT_OVER));
        assert_eq!(graded.outcome, expected, "{kind:?}");
        assert_eq!(grading(&graded)["rule"], name);
        assert_eq!(graded.grading.kind, kind);
    }
}

#[test]
#[trace("FR-097-AC-5")]
fn the_enrolled_key_type_must_be_the_observed_one() {
    let matching = enrollment(vec![entry(SIGNER, KeyRole::Primary, KeyType::Ed25519, 'a')]);
    let other = enrollment(vec![entry(SIGNER, KeyRole::Primary, KeyType::Ecdsa, 'a')]);
    let mut input = tag(record(KeyType::Ed25519, 'a'));
    input.enrollment = Some(&matching);
    assert_eq!(
        grade(&input, &VerifierPolicy::built_in()).outcome,
        GradeOutcome::SignedValid
    );
    input.enrollment = Some(&other);
    let graded = grade(&input, &VerifierPolicy::built_in());
    assert_eq!(graded.outcome, refused(SignatureGrade::KeyTypeMismatch));
    assert_eq!(grading(&graded)["signatures"][0]["key_type"], "ed25519");
    assert_eq!(
        grading(&graded)["signatures"][0]["enrolled_key_type"],
        "ecdsa"
    );
}

#[test]
#[trace("FR-097-AC-6")]
fn an_enrolled_key_must_sign_for_its_principal_in_its_role() {
    let keys = enrollment(vec![
        entry(SIGNER, KeyRole::Primary, KeyType::Ed25519, 'a'),
        entry(SIGNER, KeyRole::Companion, KeyType::Mldsa44Ed25519, 'b'),
        entry(OTHER, KeyRole::Primary, KeyType::Ed25519, 'c'),
    ]);
    let primary = record(KeyType::Ed25519, 'a');
    let companion = record(KeyType::Mldsa44Ed25519, 'b');
    for (signing, second) in [
        // A companion key signs the tag.
        (companion.clone(), None),
        // Another principal's key signs.
        (record(KeyType::Ed25519, 'c'), None),
        // The primary key of the principal signs second, over another key.
        (record(KeyType::Ed25519, 'd'), Some(primary.clone())),
        // A listed key that is not the enrolled companion signs second.
        (primary.clone(), Some(record(KeyType::Mldsa44Ed25519, 'e'))),
    ] {
        let mut input = tag(signing);
        input.enrollment = Some(&keys);
        input.second = second.map_or(SecondEvidence::Absent, SecondEvidence::Verified);
        let graded = grade(&input, &VerifierPolicy::built_in());
        assert_eq!(
            graded.outcome,
            refused(SignatureGrade::RoleMismatch),
            "{input:?}"
        );
    }
    let mut input = tag(primary);
    input.enrollment = Some(&keys);
    input.second = SecondEvidence::Verified(companion);
    let graded = grade(&input, &VerifierPolicy::built_in());
    assert_eq!(graded.outcome, GradeOutcome::SignedValid);
    assert_eq!(
        grading(&graded)["signatures"][1]["enrolled_companion_fingerprint"],
        fingerprint('b')
    );
    assert_eq!(grading(&graded)["signatures"][1]["role"], "second");
}

#[test]
#[trace("FR-097-AC-7")]
fn a_key_type_the_rule_omits_is_weak_algorithm() {
    let policy = policy(&document(rule(&["ed25519"], "classical_256", false)));
    let graded = grade(&tag(record(KeyType::Ecdsa, 'a')), &policy);
    assert_eq!(graded.outcome, refused(SignatureGrade::WeakAlgorithm));
    assert_eq!(graded.grading.signatures[0].type_accepted, Some(false));
}

#[test]
#[trace("FR-097-AC-8")]
fn a_second_post_quantum_signature_raises_the_set_tier() {
    let policy = policy(&document(rule(&EVERY, "classical_384", false)));
    for key_type in [KeyType::Ed25519, KeyType::Ed25519Sk] {
        let mut input = tag(record(key_type, 'a'));
        assert_eq!(
            grade(&input, &policy).outcome,
            refused(SignatureGrade::BelowPolicy)
        );
        input.second = SecondEvidence::Verified(record(KeyType::Mldsa44Ed25519, 'b'));
        let companion = enrollment(vec![entry(
            SIGNER,
            KeyRole::Companion,
            KeyType::Mldsa44Ed25519,
            'b',
        )]);
        input.enrollment = Some(&companion);
        let graded = grade(&input, &policy);
        assert_eq!(graded.outcome, GradeOutcome::SignedValid);
        assert_eq!(grading(&graded)["tier"], "post_quantum_dual");
        assert_eq!(grading(&graded)["second_signature"], "verified");
    }
}

#[test]
#[trace("FR-097-AC-9")]
fn a_cut_over_defers_the_post_quantum_requirement_until_its_instant() {
    let mut value = document(rule(&EVERY, "classical_256", true));
    let without = policy(&value);
    value["cut_over"] = json!(CUT_OVER_TEXT);
    let with = policy(&value);
    let input = tag(record(KeyType::Ed25519, 'a'));
    let before = grade_signatures(&input, &with, None, at(CUT_OVER - 1));
    assert_eq!(before.outcome, GradeOutcome::SignedValid);
    assert!(before.grading.post_quantum_deferred);
    assert_eq!(
        grading(&before)["status_after_cut_over"],
        "post_quantum_missing"
    );
    for (policy, instant) in [
        (&with, CUT_OVER),
        (&with, CUT_OVER + 1),
        (&without, CUT_OVER - 1),
    ] {
        let graded = grade_signatures(&input, policy, None, at(instant));
        assert_eq!(
            graded.outcome,
            refused(SignatureGrade::PostQuantumMissing),
            "{instant}"
        );
        assert!(!graded.grading.post_quantum_deferred);
        assert!(graded.grading.status_after_cut_over.is_none());
    }
}

#[test]
#[trace("FR-097-AC-10")]
fn a_cut_over_defers_nothing_but_post_quantum() {
    let mut value = document(rule(&["ed25519", "mldsa44_ed25519"], "classical_384", true));
    value["cut_over"] = json!(CUT_OVER_TEXT);
    let policy = policy(&value);
    for instant in [CUT_OVER - 1, CUT_OVER] {
        for (key_type, expected) in [
            (KeyType::Ecdsa, SignatureGrade::WeakAlgorithm),
            (KeyType::Ed25519, SignatureGrade::BelowPolicy),
        ] {
            let graded = grade_signatures(&tag(record(key_type, 'a')), &policy, None, at(instant));
            assert_eq!(graded.outcome, refused(expected), "{key_type:?} {instant}");
        }
    }
}

#[test]
#[trace("FR-097-AC-11")]
fn the_same_inputs_give_the_same_result() {
    let mut value = document(rule(&EVERY, "classical_256", true));
    value["cut_over"] = json!(CUT_OVER_TEXT);
    let policy = policy(&value);
    let input = tag(record(KeyType::Ed25519, 'a'));
    let first = grade_signatures(&input, &policy, None, at(CUT_OVER - 1));
    assert_eq!(
        first,
        grade_signatures(&input, &policy, None, at(CUT_OVER - 1))
    );
}

#[test]
#[trace("FR-097-AC-12")]
fn a_gitsign_signature_is_classical_256_and_has_no_key_type() {
    let graded = grade(&gitsign(), &VerifierPolicy::built_in());
    assert_eq!(graded.outcome, GradeOutcome::SignedValid);
    assert_eq!(
        grading(&graded)["signatures"],
        json!([{
            "role": "primary",
            "signature_kind": "gitsign",
            "valid": true,
            "tier": "classical_256",
        }])
    );
    let higher = policy(&document(rule(&EVERY, "classical_384", false)));
    assert_eq!(
        grade(&gitsign(), &higher).outcome,
        refused(SignatureGrade::BelowPolicy)
    );
    let only_composite = policy(&document(rule(
        &["mldsa44_ed25519"],
        "classical_256",
        false,
    )));
    assert_eq!(
        grade(&gitsign(), &only_composite).outcome,
        GradeOutcome::SignedValid
    );
}

#[test]
#[trace("FR-097-AC-14")]
fn an_unobserved_ssh_key_type_is_unverifiable() {
    for second in [
        SecondEvidence::Absent,
        SecondEvidence::Unchecked(Reason::UnsupportedKeyType),
    ] {
        let mut input = tag(record(KeyType::Ed25519, 'a'));
        input.primary = Primary::Ssh(None);
        let reported = if second == SecondEvidence::Absent {
            "absent"
        } else {
            "unverifiable"
        };
        input.second = second;
        let graded = grade(&input, &VerifierPolicy::built_in());
        assert_eq!(
            graded.outcome,
            GradeOutcome::Unverifiable(Reason::KeyTypeUnobserved)
        );
        assert!(graded.grading.tier.is_none());
        assert_eq!(grading(&graded)["second_signature"], reported);
    }
}

#[test]
#[trace("FR-098-AC-7")]
fn an_undecided_second_signature_leaves_a_tag_unverifiable_and_a_commit_alone() {
    let mut input = tag(record(KeyType::Ed25519, 'a'));
    input.second = SecondEvidence::Unchecked(Reason::UnsupportedKeyType);
    let graded = grade(&input, &VerifierPolicy::built_in());
    assert_eq!(
        graded.outcome,
        GradeOutcome::Unverifiable(Reason::UnsupportedKeyType)
    );
    assert_eq!(grading(&graded)["second_signature"], "unverifiable");
    // A commit is graded on its own signature alone.
    input.target = TargetKind::Commit;
    let graded = grade(&input, &VerifierPolicy::built_in());
    assert_eq!(graded.outcome, GradeOutcome::SignedValid);
    assert_eq!(grading(&graded)["second_signature"], "absent");
}

#[test]
#[trace("FR-097-AC-21")]
fn only_an_enrolled_companion_gives_post_quantum_credit_under_a_post_quantum_rule() {
    let companion = enrollment(vec![
        entry(SIGNER, KeyRole::Primary, KeyType::Ed25519, 'a'),
        entry(SIGNER, KeyRole::Companion, KeyType::Mldsa44Ed25519, 'b'),
    ]);
    let primary_only = enrollment(vec![entry(SIGNER, KeyRole::Primary, KeyType::Ed25519, 'a')]);
    let mut dual = tag(record(KeyType::Ed25519, 'a'));
    dual.second = SecondEvidence::Verified(record(KeyType::Mldsa44Ed25519, 'b'));
    let required = |minimum| policy(&document(rule(&EVERY, minimum, true)));
    for enrolled in [None, Some(&primary_only)] {
        let mut input = dual.clone();
        input.enrollment = enrolled;
        for (minimum, status) in [
            ("classical_256", SignatureGrade::PostQuantumMissing),
            ("classical_384", SignatureGrade::BelowPolicy),
        ] {
            let graded = grade(&input, &required(minimum));
            assert_eq!(graded.outcome, refused(status), "{minimum}");
            assert_eq!(grading(&graded)["tier"], "classical_256");
            assert_eq!(grading(&graded)["second_signature"], "verified");
        }
        let mut deferred = document(rule(&EVERY, "classical_256", true));
        deferred["cut_over"] = json!(CUT_OVER_TEXT);
        let graded = grade_signatures(&input, &policy(&deferred), None, at(CUT_OVER - 1));
        assert_eq!(graded.outcome, GradeOutcome::SignedValid);
        assert_eq!(
            grading(&graded)["status_after_cut_over"],
            "post_quantum_missing"
        );
    }
    // Without a post-quantum requirement an unenrolled stronger key, classical
    // or post-quantum, still raises nothing.
    let open = |minimum| policy(&document(rule(&EVERY, minimum, false)));
    for stronger in [KeyType::Ecdsa384Sk, KeyType::Mldsa44Ed25519] {
        for enrolled in [None, Some(&primary_only)] {
            let mut input = tag(record(KeyType::Ed25519, 'a'));
            input.second = SecondEvidence::Verified(record(stronger, 'b'));
            input.enrollment = enrolled;
            let graded = grade(&input, &open("classical_384"));
            assert_eq!(graded.outcome, refused(SignatureGrade::BelowPolicy));
            assert_eq!(grading(&graded)["tier"], "classical_256");
            assert_eq!(grading(&graded)["second_signature"], "verified");
            let graded = grade(&input, &open("classical_256"));
            assert_eq!(graded.outcome, GradeOutcome::SignedValid);
            assert_eq!(grading(&graded)["tier"], "classical_256");
            let narrow = policy(&document(rule(&["ed25519"], "classical_256", false)));
            assert_eq!(
                grade(&input, &narrow).outcome,
                refused(SignatureGrade::WeakAlgorithm)
            );
        }
    }
    let mut enrolled = dual.clone();
    enrolled.enrollment = Some(&companion);
    let graded = grade(&enrolled, &open("classical_384"));
    assert_eq!(graded.outcome, GradeOutcome::SignedValid);
    assert_eq!(grading(&graded)["tier"], "post_quantum_dual");
    dual.enrollment = Some(&companion);
    for minimum in ["classical_256", "classical_384"] {
        let graded = grade(&dual, &required(minimum));
        assert_eq!(graded.outcome, GradeOutcome::SignedValid, "{minimum}");
        assert_eq!(grading(&graded)["tier"], "post_quantum_dual");
    }
}

#[test]
#[trace("FR-097-CON-1")]
fn each_second_signature_failure_and_a_missing_companion_are_refused() {
    let keys = enrollment(vec![
        entry(SIGNER, KeyRole::Primary, KeyType::Ed25519, 'a'),
        entry(SIGNER, KeyRole::Companion, KeyType::Mldsa44Ed25519, 'b'),
    ]);
    let policy = VerifierPolicy::built_in();
    for (second, reported, entries) in [
        (SecondEvidence::Malformed, "bad", 1),
        (SecondEvidence::Rejected, "bad", 2),
        (
            SecondEvidence::Verified(record(KeyType::Ed25519, 'a')),
            "bad",
            2,
        ),
    ] {
        let mut input = tag(record(KeyType::Ed25519, 'a'));
        input.second = second;
        let graded = grade(&input, &policy);
        assert_eq!(graded.outcome, refused(SignatureGrade::SecondSignatureBad));
        assert_eq!(grading(&graded)["second_signature"], reported);
        assert_eq!(graded.grading.signatures.len(), entries);
    }
    let mut input = tag(record(KeyType::Ed25519, 'a'));
    input.enrollment = Some(&keys);
    assert_eq!(
        grade(&input, &policy).outcome,
        refused(SignatureGrade::SecondSignatureMissing)
    );
    input.target = TargetKind::Commit;
    assert_eq!(grade(&input, &policy).outcome, GradeOutcome::SignedValid);
    let mut registry = gitsign();
    registry.enrollment = Some(&keys);
    assert_eq!(
        grade(&registry, &policy).outcome,
        refused(SignatureGrade::SecondSignatureMissing)
    );
}

/// Every input shape the grade machine distinguishes.
fn every_input(enrollments: &[Option<AuthenticatorEnrollment>]) -> Vec<GradeInput<'_>> {
    let primaries = [
        Primary::Gitsign,
        Primary::Ssh(None),
        Primary::Ssh(Some(record(KeyType::Rsa, 'a'))),
        Primary::Ssh(Some(record(KeyType::Ecdsa, 'a'))),
        Primary::Ssh(Some(record(KeyType::Ed25519, 'a'))),
        Primary::Ssh(Some(record(KeyType::Ecdsa384Sk, 'a'))),
        Primary::Ssh(Some(record(KeyType::Mldsa44Ed25519, 'a'))),
    ];
    let seconds = [
        SecondEvidence::Absent,
        SecondEvidence::Malformed,
        SecondEvidence::Unchecked(Reason::Timeout),
        SecondEvidence::Rejected,
        SecondEvidence::Verified(record(KeyType::Mldsa44Ed25519, 'a')),
        SecondEvidence::Verified(record(KeyType::Mldsa44Ed25519, 'b')),
        SecondEvidence::Verified(record(KeyType::Ed25519, 'c')),
    ];
    let mut inputs = Vec::new();
    for primary in &primaries {
        for second in &seconds {
            for enrollment in enrollments {
                for target in [TargetKind::Tag, TargetKind::Commit] {
                    inputs.push(GradeInput {
                        target,
                        principal: SIGNER,
                        primary: primary.clone(),
                        second: second.clone(),
                        enrollment: enrollment.as_ref(),
                    });
                }
            }
        }
    }
    inputs
}

#[test]
#[trace("FR-097-CON-1", "FR-097-CON-2", "FR-097-AC-10")]
fn over_every_input_a_cut_over_accepts_nothing_the_other_checks_refuse() {
    let enrollments = [
        None,
        Some(enrollment(vec![entry(
            SIGNER,
            KeyRole::Primary,
            KeyType::Ed25519,
            'a',
        )])),
        Some(enrollment(vec![
            entry(SIGNER, KeyRole::Primary, KeyType::Ed25519, 'a'),
            entry(SIGNER, KeyRole::Companion, KeyType::Mldsa44Ed25519, 'b'),
        ])),
        Some(enrollment(vec![entry(
            OTHER,
            KeyRole::Primary,
            KeyType::Ed25519,
            'a',
        )])),
    ];
    let mut accepted = 0_usize;
    for (list, minimum) in [
        (&EVERY[..], "classical_256"),
        (&EVERY[..], "classical_384"),
        (&["ed25519", "mldsa44_ed25519"][..], "classical_256"),
    ] {
        let mut value = document(rule(list, minimum, true));
        let strict = policy(&value);
        value["cut_over"] = json!(CUT_OVER_TEXT);
        let deferred = policy(&value);
        let relaxed = policy(&document(rule(list, minimum, false)));
        for input in every_input(&enrollments) {
            let without = grade_signatures(&input, &relaxed, None, at(CUT_OVER - 1)).outcome;
            for instant in [CUT_OVER - 1, CUT_OVER] {
                let with = grade_signatures(&input, &deferred, None, at(instant));
                if with.outcome == GradeOutcome::SignedValid {
                    accepted += 1;
                    assert_eq!(without, GradeOutcome::SignedValid, "{input:?} {instant}");
                    assert!(input.primary != Primary::Ssh(None), "{input:?}");
                    if input.target == TargetKind::Tag {
                        assert!(
                            matches!(
                                input.second,
                                SecondEvidence::Absent | SecondEvidence::Verified(_)
                            ),
                            "{input:?}"
                        );
                    }
                }
                if instant == CUT_OVER {
                    assert_eq!(
                        with.outcome,
                        grade_signatures(&input, &strict, None, at(instant)).outcome,
                        "{input:?}"
                    );
                }
            }
        }
    }
    assert!(accepted > 0);
}

#[test]
#[trace("FR-097-AC-9")]
fn the_deferred_report_keeps_a_status_an_earlier_step_decided() {
    let mut value = document(rule(&EVERY, "classical_256", true));
    value["cut_over"] = json!(CUT_OVER_TEXT);
    let policy = policy(&value);
    let mut input = tag(record(KeyType::Ed25519, 'a'));
    input.second = SecondEvidence::Malformed;
    let graded = grade_signatures(&input, &policy, None, at(CUT_OVER - 1));
    assert!(graded.grading.post_quantum_deferred);
    assert_eq!(
        grading(&graded)["status_after_cut_over"],
        "second_signature_bad"
    );
}

#[test]
#[trace("FR-097-AC-2", "FR-097-AC-9")]
fn only_a_real_utc_instant_is_a_cut_over() {
    let mut value = document(rule(&EVERY, "classical_256", true));
    for text in [
        "2030-02-30T00:00:00Z",
        "2029-02-29T00:00:00Z",
        "2030-13-01T00:00:00Z",
        "2030-00-01T00:00:00Z",
        "2030-01-00T00:00:00Z",
        "2030-01-01T24:00:00Z",
        "2030-01-01T00:60:00Z",
        "2030-01-01T00:00:60Z",
        "1969-12-31T23:59:59Z",
        "2030-01-01t00:00:00z",
        "2030-01-01 00:00:00Z",
        "2030-01-01T00:00:00.0Z",
        "2030-01-01",
        "+030-01-01T00:00:00Z",
        "",
    ] {
        value["cut_over"] = json!(text);
        assert_eq!(
            read_policy(&value.to_string()),
            Err(Some(PolicyRefusal::CutOver)),
            "{text}"
        );
    }
    // The instant itself is the first one at which the requirement applies.
    for (text, seconds) in [
        ("1970-01-02T00:00:00Z", 86_400),
        (CUT_OVER_TEXT, CUT_OVER),
        ("2028-02-29T23:59:59Z", 1_835_481_599),
        ("9999-12-31T23:59:59Z", 253_402_300_799),
    ] {
        value["cut_over"] = json!(text);
        let policy = policy(&value);
        let input = tag(record(KeyType::Ed25519, 'a'));
        let deferred = |instant| {
            grade_signatures(&input, &policy, None, at(instant))
                .grading
                .post_quantum_deferred
        };
        assert!(deferred(seconds - 1), "{text}");
        assert!(!deferred(seconds), "{text}");
    }
}

/// A `signed_valid` verdict with everything only an accepted signature carries.
fn accepted_verdict() -> Verdict {
    let mut verdict = Verdict::unverifiable(TargetKind::Tag, Reason::UnrecognizedOutput)
        .with_signature_kind(Some(SignatureKind::Ssh));
    verdict.status = Status::SignedValid;
    verdict.reason = None;
    verdict.signer = Some(Signer {
        source: SignerSource::AllowedSigners,
        mapping: Mapping::Mapped,
        principal: Some(SIGNER.to_owned()),
    });
    verdict.with_gesture(EvidencedGesture::DeviceTouch)
}

#[test]
#[trace("FR-097-AC-14", "FR-097-AC-16", "FR-095-AC-5")]
fn a_graded_verdict_keeps_only_what_its_status_allows() {
    let policy = VerifierPolicy::built_in();
    let graded = |input: &GradeInput<'_>| accepted_verdict().graded(grade(input, &policy));

    let valid = graded(&tag(record(KeyType::Ed25519, 'a')));
    assert_eq!(valid.status, Status::SignedValid);
    assert!(valid.signer.is_some() && valid.gesture.is_some() && valid.grading.is_some());

    let weak = graded(&tag(record(KeyType::Rsa, 'a')));
    assert_eq!(weak.status, Status::Graded(SignatureGrade::WeakAlgorithm));
    assert!(weak.signer.is_some() && weak.grading.is_some());
    assert!(weak.gesture.is_none() && weak.authenticator.is_none());
    assert_eq!(
        serde_json::to_value(&weak).expect("verdict")["status"],
        "weak_algorithm"
    );

    let mut unobserved = tag(record(KeyType::Ed25519, 'a'));
    unobserved.primary = Primary::Ssh(None);
    let unobserved = graded(&unobserved);
    assert_eq!(unobserved.status, Status::Unverifiable);
    assert_eq!(unobserved.reason, Some(Reason::KeyTypeUnobserved));
    assert!(unobserved.signer.is_none() && unobserved.authenticator.is_none());
    assert_eq!(
        serde_json::to_value(&unobserved).expect("verdict")["gesture"],
        json!({"evidenced": "device_touch"})
    );

    let mut carrier = tag(record(KeyType::Ed25519, 'a'));
    carrier.second = SecondEvidence::Unchecked(Reason::UnsupportedKeyType);
    let carrier = graded(&carrier);
    assert_eq!(carrier.status, Status::Unverifiable);
    assert!(carrier.signer.is_none() && carrier.gesture.is_none());
}
