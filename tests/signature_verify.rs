// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Contract tests for the pure signature-verification classifier (FR-036).

use engineering_assurance::signature_verify::{
    CommitObservation, GitGrade, GitsignIdentity, GitsignTrust, IdentityRegistry,
    MAX_ENTRY_READ_RUNS, MAX_REGISTRY_ENTRIES, MAX_REVISION_BYTES, Mapping, Mismatch, Presence,
    PrincipalLookup, Probe, Reason, RegistryEntry, Run, SignatureFormat, SignatureKind,
    SignerSource, SshCheck, Status, TagObservation, TargetKind, TrustSourceAddress, TrustedKeys,
    Verdict, classify_commit, classify_gitsign, classify_tag, commit_signature_format,
    config_sets_gitsign_key, is_plain_revision, object_message, read_trusted_keys,
    signed_off_meaning, split_tag_object,
};
use ix_trace_rs::trace;

/// The answer of a tool that reads every trusted entry.
fn every_read() -> TrustedKeys {
    TrustedKeys::EveryEntryRead
}

fn commit(grade: char, verify_accepted: bool, fingerprint: Option<&str>) -> CommitObservation {
    CommitObservation {
        format: Some(SignatureFormat::Ssh),
        git: Some(GitGrade {
            verify_accepted,
            grade,
            fingerprint: fingerprint.map(str::to_owned),
            principal: Some("p".to_owned()),
        }),
    }
}

#[test]
#[trace("FR-036-AC-9", "FR-036-CON-1")]
fn tc_248_commit_grades_map_to_statuses_and_reasons() {
    let valid = classify_commit(&commit('G', true, Some("SHA256:key")), every_read);
    assert_eq!(valid.status, Status::SignedValid);
    assert_eq!(valid.kind, TargetKind::Commit);
    assert_eq!(valid.key_fingerprint.as_deref(), Some("SHA256:key"));
    assert_eq!(valid.reason, None);

    let untrusted = classify_commit(&commit('U', false, Some("SHA256:other")), every_read);
    assert_eq!(untrusted.status, Status::SignedUntrusted);
    assert_eq!(untrusted.key_fingerprint.as_deref(), Some("SHA256:other"));
    let bad = classify_commit(&commit('B', false, None), every_read);
    assert_eq!(bad.status, Status::SignedBad);
    assert_eq!(bad.key_fingerprint, None);
    let unsigned = classify_commit(&commit('N', false, None), every_read);
    assert_eq!(unsigned.status, Status::Unsigned);
    assert_eq!(unsigned.reason, None);

    let unchecked = classify_commit(&commit('E', false, None), every_read);
    assert_eq!(unchecked.status, Status::Unverifiable);
    assert_eq!(unchecked.reason, Some(Reason::SignatureUnchecked));
    for code in ['X', 'Y', 'R', 'Z', '?'] {
        let verdict = classify_commit(&commit(code, true, Some("SHA256:key")), every_read);
        assert_eq!(verdict.status, Status::Unverifiable, "grade {code}");
        assert_eq!(verdict.reason, Some(Reason::UnrecognizedOutput));
        assert_eq!(verdict.key_fingerprint, None);
    }

    // A good grade git's own verification did not accept is never valid.
    let disagreement = classify_commit(&commit('G', false, Some("SHA256:key")), every_read);
    assert_eq!(disagreement.status, Status::Unverifiable);
    assert_eq!(disagreement.reason, Some(Reason::UnrecognizedOutput));
    // Without a grade there is nothing to classify.
    let ungraded = classify_commit(
        &CommitObservation {
            format: Some(SignatureFormat::Ssh),
            git: None,
        },
        every_read,
    );
    assert_eq!(ungraded.reason, Some(Reason::UnrecognizedOutput));

    // A non-SSH header is unsupported, whatever grade accompanies it.
    for grade in ['G', 'B', 'N'] {
        let other = classify_commit(
            &CommitObservation {
                format: Some(SignatureFormat::Other),
                git: Some(GitGrade {
                    verify_accepted: true,
                    grade,
                    fingerprint: None,
                    principal: None,
                }),
            },
            every_read,
        );
        assert_eq!(other.status, Status::Unverifiable);
        assert_eq!(other.reason, Some(Reason::UnsupportedSignatureFormat));
    }
}

fn signed(
    verify_accepted: bool,
    check: Option<SshCheck>,
    format: SignatureFormat,
) -> TagObservation {
    TagObservation::Signature {
        format,
        verify_accepted,
        check,
        principal: if verify_accepted {
            PrincipalLookup::Found("p".to_owned())
        } else {
            PrincipalLookup::NotRun
        },
    }
}

#[test]
#[trace("FR-036-AC-9", "FR-036-CON-1")]
fn tc_249_tag_outcomes_map_in_grading_order() {
    let ssh = SignatureFormat::Ssh;
    let valid = classify_tag(&signed(true, None, ssh), every_read);
    assert_eq!(valid.status, Status::SignedValid);
    assert_eq!(valid.kind, TargetKind::Tag);
    assert_eq!(valid.key_fingerprint, None);

    let untrusted = classify_tag(&signed(false, Some(SshCheck::Accepted), ssh), every_read);
    assert_eq!(untrusted.status, Status::SignedUntrusted);
    let bad = classify_tag(&signed(false, Some(SshCheck::Rejected), ssh), every_read);
    assert_eq!(bad.status, Status::SignedBad);
    let missing = classify_tag(&signed(false, Some(SshCheck::NotStarted), ssh), every_read);
    assert_eq!(missing.status, Status::Unverifiable);
    assert_eq!(missing.reason, Some(Reason::SshKeygenNotStarted));
    let unchecked = classify_tag(&signed(false, None, ssh), every_read);
    assert_eq!(unchecked.reason, Some(Reason::UnrecognizedOutput));

    let unsigned = classify_tag(&TagObservation::NoSignature, every_read);
    assert_eq!(unsigned.status, Status::Unsigned);
    assert_eq!(unsigned.reason, None);
    let other = classify_tag(
        &signed(false, Some(SshCheck::Rejected), SignatureFormat::Other),
        every_read,
    );
    assert_eq!(other.status, Status::Unverifiable);
    assert_eq!(other.reason, Some(Reason::UnsupportedSignatureFormat));
    let lightweight = classify_tag(&TagObservation::Lightweight, every_read);
    assert_eq!(lightweight.status, Status::Unsigned);
    assert_eq!(lightweight.reason, Some(Reason::LightweightTag));
}

#[test]
#[trace("FR-036-AC-9", "FR-036-CON-1")]
fn tc_249_a_tag_object_splits_at_the_signature_header_line() {
    let object = b"object 1\ntype commit\ntag t\n\nmessage\n-----BEGIN SSH SIGNATURE-----\nAAAA\n-----END SSH SIGNATURE-----\n";
    let split = split_tag_object(object).expect("a signature block");
    assert_eq!(split.format, SignatureFormat::Ssh);
    assert_eq!(split.payload, b"object 1\ntype commit\ntag t\n\nmessage\n");
    assert_eq!(
        split.signature,
        b"-----BEGIN SSH SIGNATURE-----\nAAAA\n-----END SSH SIGNATURE-----\n"
    );
    assert_eq!([split.payload, split.signature].concat(), object);

    let pgp = b"tag t\n\nm\n-----BEGIN PGP SIGNATURE-----\nAA\n-----END PGP SIGNATURE-----\n";
    assert_eq!(
        split_tag_object(pgp).expect("block").format,
        SignatureFormat::Other
    );
    let x509 = b"tag t\n\nm\n-----BEGIN SIGNED MESSAGE-----\nAA\n";
    assert_eq!(
        split_tag_object(x509).expect("block").format,
        SignatureFormat::Cms
    );
    assert_eq!(split_tag_object(b"tag t\n\nplain message\n"), None);
    // Git matches a header by prefix, so a longer line still starts the block.
    let prefixed =
        split_tag_object(b"tag t\n\nm\n-----BEGIN PGP SIGNATURE----- \nAA\n").expect("block");
    assert_eq!(prefixed.format, SignatureFormat::Other);
    assert_eq!(prefixed.payload, b"tag t\n\nm\n");
    // Message text that looks like a header does not start the signature.
    let quoted = b"tag t\n\n-----BEGIN PGP SIGNATURE-----\nq\n-----BEGIN SSH SIGNATURE-----\nAA\n";
    let split = split_tag_object(quoted).expect("block");
    assert_eq!(split.format, SignatureFormat::Ssh);
    assert!(split.payload.ends_with(b"q\n"));
}

#[test]
#[trace("FR-036-AC-9", "FR-036-CON-1")]
fn tc_248_commit_signature_header_names_its_format() {
    let ssh = b"tree 1\nauthor a\ngpgsig -----BEGIN SSH SIGNATURE-----\n AAAA\n -----END SSH SIGNATURE-----\n\nbody\n";
    assert_eq!(commit_signature_format(ssh), Some(SignatureFormat::Ssh));
    let pgp = b"tree 1\ngpgsig -----BEGIN PGP SIGNATURE-----\n AA\n\nbody\n";
    assert_eq!(commit_signature_format(pgp), Some(SignatureFormat::Other));
    let x509 = b"tree 1\ngpgsig -----BEGIN SIGNED MESSAGE-----\n AA\n\nbody\n";
    assert_eq!(commit_signature_format(x509), Some(SignatureFormat::Cms));
    let sha256 = b"tree 1\ngpgsig-sha256 -----BEGIN SSH SIGNATURE-----\n AA\n\nbody\n";
    assert_eq!(commit_signature_format(sha256), Some(SignatureFormat::Ssh));
    assert_eq!(commit_signature_format(b"tree 1\nauthor a\n\nbody\n"), None);
    // Any non-SSH signature header makes the commit unsupported, in either order.
    let mixed = b"tree 1\ngpgsig-sha256 -----BEGIN SSH SIGNATURE-----\n AA\ngpgsig -----BEGIN PGP SIGNATURE-----\n AA\n\nbody\n";
    assert_eq!(commit_signature_format(mixed), Some(SignatureFormat::Other));
    let reversed = b"tree 1\ngpgsig -----BEGIN PGP SIGNATURE-----\n AA\ngpgsig-sha256 -----BEGIN SSH SIGNATURE-----\n AA\n\nbody\n";
    assert_eq!(
        commit_signature_format(reversed),
        Some(SignatureFormat::Other)
    );
    // A header-looking line in the message is not a header.
    let message = b"tree 1\n\ngpgsig -----BEGIN SSH SIGNATURE-----\n";
    assert_eq!(commit_signature_format(message), None);
}

#[test]
#[trace("FR-036-AC-7")]
fn tc_256_plain_revisions_are_the_only_accepted_ones() {
    assert!(is_plain_revision("HEAD~1"));
    assert!(is_plain_revision(&"a".repeat(MAX_REVISION_BYTES)));
    assert!(!is_plain_revision(&"a".repeat(MAX_REVISION_BYTES + 1)));
    for bad in [
        "",
        "-x",
        "--output=x",
        "a b",
        "a\tb",
        "a\nb",
        "a\u{7}b",
        "a\u{a0}b",
    ] {
        assert!(!is_plain_revision(bad), "{bad:?}");
    }
}

#[test]
#[trace("FR-037-AC-1", "FR-037-AC-2", "FR-037-CON-1")]
fn tc_273_only_an_accepted_key_with_a_principal_is_mapped() {
    let mapped = classify_commit(&commit('G', true, Some("SHA256:key")), every_read);
    let signer = mapped.signer.expect("signer");
    assert_eq!(signer.mapping, Mapping::Mapped);
    assert_eq!(signer.principal.as_deref(), Some("p"));

    let untrusted = classify_commit(&commit('U', false, Some("SHA256:key")), every_read);
    assert_eq!(untrusted.signer.expect("signer").mapping, Mapping::Unmapped);
    // A good grade without a principal is not mapped as anything.
    let nameless = classify_commit(
        &CommitObservation {
            format: Some(SignatureFormat::Ssh),
            git: Some(GitGrade {
                verify_accepted: true,
                grade: 'G',
                fingerprint: None,
                principal: None,
            }),
        },
        every_read,
    );
    assert_eq!(nameless.status, Status::Unverifiable);
    assert_eq!(nameless.signer, None);
    for (grade, accepted) in [('B', false), ('N', false), ('E', false)] {
        assert_eq!(
            classify_commit(&commit(grade, accepted, None), every_read).signer,
            None
        );
    }

    let ssh = SignatureFormat::Ssh;
    let tag = classify_tag(&signed(true, None, ssh), every_read);
    assert_eq!(tag.signer.expect("signer").mapping, Mapping::Mapped);
    let untrusted_tag = classify_tag(&signed(false, Some(SshCheck::Accepted), ssh), every_read);
    assert_eq!(
        untrusted_tag.signer.expect("signer").mapping,
        Mapping::Unmapped
    );
    let no_lookup = classify_tag(
        &TagObservation::Signature {
            format: ssh,
            verify_accepted: true,
            check: None,
            principal: PrincipalLookup::Rejected,
        },
        every_read,
    );
    assert_eq!(no_lookup.status, Status::Unverifiable);
    assert_eq!(no_lookup.signer, None);
}

#[test]
#[trace("FR-037-AC-5", "FR-037-AC-6", "FR-037-CON-2")]
fn tc_274_trailer_output_yields_present_values_in_order_or_missing() {
    let one = signed_off_meaning("Signed-off-meaning: reviewed\n");
    assert_eq!(one.presence, Presence::Present);
    assert_eq!(one.values, ["reviewed"]);
    let two = signed_off_meaning(
        "Signed-off-by: A\nsigned-off-meaning: first\nSigned-off-meaning:   second  \n",
    );
    assert_eq!(two.values, ["first", "second"]);
    let empty = signed_off_meaning("Signed-off-meaning:\n");
    assert_eq!(empty.presence, Presence::Present);
    assert_eq!(empty.values, [""]);
    for text in ["", "Signed-off-by: A\n", "Signed-off-meaning-x: v\n"] {
        let missing = signed_off_meaning(text);
        assert_eq!(missing.presence, Presence::Missing, "{text:?}");
        assert_eq!(missing.values, [] as [std::string::String; 0]);
    }
}

#[test]
#[trace("FR-037-AC-8")]
fn tc_275_a_message_is_everything_after_the_header_block() {
    assert_eq!(
        object_message(b"tree x\nauthor a\n\nsubject\n\nbody\n"),
        b"subject\n\nbody\n"
    );
    assert_eq!(
        object_message(b"tree x\ngpgsig -----BEGIN\n  sig\n \n -----END\n\nmsg\n"),
        b"msg\n"
    );
    assert_eq!(object_message(b"tree x\n"), b"");
}

const ISSUER: &str = "https://issuer.example.test";
const OTHER_ISSUER: &str = "https://other.example.test";

fn identity() -> GitsignIdentity {
    GitsignIdentity::new("alice@example.test".to_owned(), ISSUER.to_owned())
        .expect("valid identity")
}

fn entry(identity: &str, issuer: &str, principal: &str) -> RegistryEntry {
    RegistryEntry::new(identity.to_owned(), issuer.to_owned(), principal.to_owned())
        .expect("valid entry")
}

/// A trust whose registry names Alice for the fixture identity and issuer.
fn trust() -> GitsignTrust {
    let registry = IdentityRegistry::new(vec![
        entry("bob@example.test", ISSUER, "Bob Example"),
        entry("alice@example.test", ISSUER, "Alice Example"),
    ])
    .expect("valid registry");
    GitsignTrust::new(identity(), registry)
}

/// Runs the classifier against a script of outcomes by probe; returns the
/// verdict and the probes asked for, in order. The classifier takes no message
/// text, so replacing the text of a captured outcome cannot change a verdict.
fn gitsign(
    trust: Option<&GitsignTrust>,
    repository_sets_key: bool,
    outcomes: &[(Probe, Run)],
) -> (engineering_assurance::signature_verify::Verdict, Vec<Probe>) {
    let mut asked = Vec::new();
    let verdict = classify_gitsign(TargetKind::Commit, trust, repository_sets_key, |probe| {
        asked.push(probe);
        outcomes
            .iter()
            .find(|(p, _)| *p == probe)
            .map_or(Run::Exit(99), |(_, run)| *run)
    });
    (verdict, asked)
}

#[test]
#[trace("FR-040-AC-10", "FR-040-CON-1")]
fn tc_293_gitsign_outcomes_map_to_statuses_mismatches_and_reasons() {
    let id = trust();
    let (valid, asked) = gitsign(Some(&id), false, &[(Probe::Exact, Run::Exit(0))]);
    assert_eq!(valid.status, Status::SignedValid);
    assert_eq!(valid.signature_kind, Some(SignatureKind::Gitsign));
    assert_eq!(asked, [Probe::Exact]);
    let signer = valid.signer.expect("signer");
    assert_eq!(signer.source, SignerSource::GitsignRegistry);
    assert_eq!(signer.mapping, Mapping::Mapped);
    assert_eq!(signer.principal.as_deref(), Some("Alice Example"));
    assert_eq!(
        valid.certificate.expect("certificate").identity,
        "alice@example.test"
    );

    let wild = (Probe::AnyIdentityAnyIssuer, Run::Exit(0));
    let cases = [
        (Run::Exit(0), Run::Exit(1), Mismatch::Issuer, 3),
        (Run::Exit(1), Run::Exit(0), Mismatch::Identity, 4),
        (Run::Exit(1), Run::Exit(1), Mismatch::IdentityAndIssuer, 4),
    ];
    for (issuer, identity_probe, mismatch, count) in cases {
        let (verdict, asked) = gitsign(
            Some(&id),
            false,
            &[
                (Probe::Exact, Run::Exit(1)),
                wild,
                (Probe::ExactIdentityAnyIssuer, issuer),
                (Probe::AnyIdentityExactIssuer, identity_probe),
            ],
        );
        assert_eq!(verdict.status, Status::SignedUntrusted);
        assert_eq!(verdict.mismatch, Some(mismatch));
        assert_eq!(verdict.certificate, None);
        assert_eq!(verdict.signer.expect("signer").mapping, Mapping::Unmapped);
        assert_eq!(asked.len(), count);
    }

    let unverifiable = |outcomes: &[(Probe, Run)], reason| {
        let (verdict, _) = gitsign(Some(&id), false, outcomes);
        assert_eq!(verdict.status, Status::Unverifiable, "{outcomes:?}");
        assert_eq!(verdict.reason, Some(reason), "{outcomes:?}");
        assert_eq!(verdict.signer, None);
    };
    let failed = Reason::GitsignVerificationFailed;
    unverifiable(
        &[
            (Probe::Exact, Run::Exit(1)),
            (Probe::AnyIdentityAnyIssuer, Run::Exit(1)),
        ],
        failed,
    );
    unverifiable(&[(Probe::Exact, Run::Exit(2))], failed);
    unverifiable(&[(Probe::Exact, Run::Signaled)], failed);
    unverifiable(
        &[(Probe::Exact, Run::SnapshotChanged)],
        Reason::SnapshotRefChanged,
    );
    unverifiable(
        &[
            (Probe::Exact, Run::Exit(1)),
            (Probe::AnyIdentityAnyIssuer, Run::SnapshotChanged),
        ],
        Reason::SnapshotRefChanged,
    );
    unverifiable(
        &[
            (Probe::Exact, Run::Exit(1)),
            (Probe::AnyIdentityAnyIssuer, Run::Exit(2)),
        ],
        failed,
    );
    unverifiable(
        &[(Probe::Exact, Run::NotStarted)],
        Reason::GitsignNotStarted,
    );
    unverifiable(&[(Probe::Exact, Run::TimedOut)], Reason::Timeout);
    unverifiable(&[(Probe::Exact, Run::CutShort)], Reason::OutputExceeded);
    unverifiable(
        &[(Probe::Exact, Run::Unobserved)],
        Reason::UnrecognizedOutput,
    );
    unverifiable(
        &[
            (Probe::Exact, Run::Exit(1)),
            wild,
            (Probe::ExactIdentityAnyIssuer, Run::Exit(1)),
            (Probe::AnyIdentityExactIssuer, Run::TimedOut),
        ],
        Reason::Timeout,
    );

    // No identity or a repository `gitsign.*` key: nothing is run, never valid.
    let (missing, asked) = gitsign(None, false, &[(Probe::Exact, Run::Exit(0))]);
    assert_eq!(missing.reason, Some(Reason::GitsignIdentityMissing));
    assert_eq!(asked, [] as [Probe; 0]);
    let (configured, asked) = gitsign(Some(&id), true, &[(Probe::Exact, Run::Exit(0))]);
    assert_eq!(configured.status, Status::Unverifiable);
    assert_eq!(configured.reason, Some(Reason::GitsignRepositoryConfig));
    assert_eq!(asked, [] as [Probe; 0]);
}

#[test]
#[trace("FR-040-AC-25", "FR-040-CON-3")]
fn tc_1041_an_accepted_identity_no_registry_entry_names_is_valid_and_unmapped() {
    let stranger = GitsignTrust::new(
        identity(),
        IdentityRegistry::new(vec![entry("bob@example.test", ISSUER, "Bob Example")])
            .expect("valid registry"),
    );
    let (unmapped, _) = gitsign(Some(&stranger), false, &[(Probe::Exact, Run::Exit(0))]);
    assert_eq!(unmapped.status, Status::SignedValid);
    let signer = unmapped.signer.expect("signer");
    assert_eq!(signer.source, SignerSource::GitsignRegistry);
    assert_eq!(signer.mapping, Mapping::Unmapped);
    assert_eq!(signer.principal, None);
}

#[test]
#[trace("FR-040-AC-9")]
fn tc_294_cms_headers_are_detected_and_mixed_formats_are_unsupported() {
    let cms = "-----BEGIN SIGNED MESSAGE-----";
    let ssh = "-----BEGIN SSH SIGNATURE-----";
    let object = |headers: &[(&str, &str)]| {
        let mut text = String::from("tree t\nauthor a\n");
        for (name, value) in headers {
            text.extend([name, " ", value, "\n AAAA\n"]);
        }
        text.push_str("\nmessage\n");
        text.into_bytes()
    };
    let format = |headers: &[(&str, &str)]| commit_signature_format(&object(headers));
    assert_eq!(format(&[("gpgsig", cms)]), Some(SignatureFormat::Cms));
    assert_eq!(
        format(&[("gpgsig", "-----BEGIN SIGNED MESSAGE----- trailing")]),
        Some(SignatureFormat::Cms)
    );
    assert_eq!(
        format(&[("gpgsig", cms), ("gpgsig-sha256", cms)]),
        Some(SignatureFormat::Cms)
    );
    assert_eq!(
        format(&[("gpgsig", cms), ("gpgsig-sha256", ssh)]),
        Some(SignatureFormat::Other)
    );
    assert_eq!(
        format(&[("gpgsig", ssh), ("gpgsig-sha256", cms)]),
        Some(SignatureFormat::Other)
    );
    assert_eq!(format(&[("gpgsig", ssh)]), Some(SignatureFormat::Ssh));
    let tag = format!("object o\n\nmsg\n{cms}\nAAAA\n");
    let split = split_tag_object(tag.as_bytes()).expect("signature");
    assert_eq!(split.format, SignatureFormat::Cms);
}

#[test]
#[trace("FR-040-AC-11")]
fn tc_296_gitsign_identity_values_are_bounded() {
    let make =
        |identity: &str, issuer: &str| GitsignIdentity::new(identity.to_owned(), issuer.to_owned());
    assert!(make("a", "issuer").is_some());
    assert!(make(&"x".repeat(256), "i").is_some());
    for (identity, issuer) in [
        ("", "i"),
        ("a", ""),
        ("-a", "i"),
        ("a", "-i"),
        ("a\n", "i"),
        ("a", "i\u{7}"),
    ] {
        assert!(make(identity, issuer).is_none(), "{identity:?}");
    }
    assert!(make(&"x".repeat(257), "i").is_none());
    assert!(make("a", &"x".repeat(257)).is_none());
}

#[test]
#[trace("FR-040-AC-25", "FR-040-CON-3")]
fn tc_1041_the_registry_maps_only_by_exact_identity_and_issuer() {
    let registry = IdentityRegistry::new(vec![
        entry("bob@example.test", ISSUER, "Bob Example"),
        entry("alice@example.test", ISSUER, "Alice Example"),
    ])
    .expect("valid registry");
    assert_eq!(
        registry.principal("alice@example.test", ISSUER),
        Some("Alice Example")
    );
    for (identity, issuer) in [
        ("ALICE@example.test", ISSUER),
        ("alice@example", ISSUER),
        ("alice@example.test.evil", ISSUER),
        ("alice@.*", ISSUER),
        (".*", ".*"),
        ("alice@example.test", OTHER_ISSUER),
        ("alice@example.test", ""),
        ("bob@example.test", OTHER_ISSUER),
    ] {
        assert_eq!(registry.principal(identity, issuer), None, "{identity}");
    }
}

#[test]
#[trace("FR-040-AC-27")]
fn tc_1043_registry_entries_and_size_are_bounded_and_duplicates_refused() {
    let make = |identity: &str, issuer: &str, principal: &str| {
        RegistryEntry::new(identity.to_owned(), issuer.to_owned(), principal.to_owned())
    };
    assert!(make("a", "i", "p").is_some());
    assert!(make(&"x".repeat(256), "i", &"p".repeat(256)).is_some());
    // A principal may begin with `-`: it is never an argument.
    assert!(make("a", "i", "-p").is_some());
    for (identity, issuer, principal) in [
        ("", "i", "p"),
        ("a", "", "p"),
        ("a", "i", ""),
        ("-a", "i", "p"),
        ("a", "-i", "p"),
        ("a\n", "i", "p"),
        ("a", "i\u{7}", "p"),
        ("a", "i", "p\u{7}"),
    ] {
        assert!(make(identity, issuer, principal).is_none(), "{identity:?}");
    }
    assert!(make("a", "i", &"p".repeat(257)).is_none());

    let numbered = |count: usize| -> Vec<RegistryEntry> {
        (0..count)
            .map(|n| entry(&format!("user{n}@example.test"), ISSUER, "P"))
            .collect()
    };
    assert!(IdentityRegistry::new(numbered(MAX_REGISTRY_ENTRIES)).is_some());
    assert!(IdentityRegistry::new(numbered(MAX_REGISTRY_ENTRIES + 1)).is_none());
    // The same identity and issuer twice is invalid, whatever the principals.
    for second in ["Alice", "Someone Else"] {
        let duplicate = vec![
            entry("a", "i", "Alice"),
            entry("b", "i", "Bob"),
            entry("a", "i", second),
        ];
        assert!(IdentityRegistry::new(duplicate).is_none(), "{second}");
    }
    // The same identity under two issuers is two entries.
    assert!(IdentityRegistry::new(vec![entry("a", "i", "P"), entry("a", "j", "P")]).is_some());
}

#[test]
#[trace("FR-037-AC-20")]
fn tc_1038_a_trust_source_address_splits_at_the_first_colon_and_is_bounded() {
    let parsed = TrustSourceAddress::parse("main:spec/registry.json").expect("well formed");
    assert_eq!(
        (parsed.revision(), parsed.path()),
        ("main", "spec/registry.json")
    );
    // Only the first colon splits: the rest is the path.
    let parsed = TrustSourceAddress::parse("HEAD@{12:00}").expect("well formed");
    assert_eq!((parsed.revision(), parsed.path()), ("HEAD@{12", "00}"));
    let parsed = TrustSourceAddress::parse("a:b:c").expect("well formed");
    assert_eq!((parsed.revision(), parsed.path()), ("a", "b:c"));
    for address in [
        "",
        "main",
        ":path",
        "main:",
        "-main:path",
        "main:/path",
        "main:a/../b",
        "main:../b",
        "main:./b",
        "main:a//b",
        "main:a/",
        "ma\u{7}in:path",
        "main:pa\nth",
    ] {
        assert!(TrustSourceAddress::parse(address).is_none(), "{address:?}");
    }
    assert!(TrustSourceAddress::parse(&format!("{}:p", "r".repeat(256))).is_some());
    assert!(TrustSourceAddress::parse(&format!("{}:p", "r".repeat(257))).is_none());
    assert!(TrustSourceAddress::parse(&format!("r:{}", "p".repeat(1024))).is_some());
    assert!(TrustSourceAddress::parse(&format!("r:{}", "p".repeat(1025))).is_none());
}

#[test]
#[trace("FR-040-AC-17")]
fn tc_298_config_output_is_read_line_by_line_for_a_gitsign_key() {
    assert!(config_sets_gitsign_key(
        b"core.bare false\ngitsign.fulcioroot /x\n"
    ));
    assert!(config_sets_gitsign_key(b"GitSign.Rekor y\n"));
    assert!(config_sets_gitsign_key(b"gitsign.connectorid"));
    assert!(!config_sets_gitsign_key(b""));
    assert!(!config_sets_gitsign_key(
        b"core.bare false\nfoo.bar gitsign.x\n"
    ));
    assert!(!config_sets_gitsign_key(b"gitsignfoo.x 1\n gitsign.y\n"));
    // Unicode folds that gitsign's comparison would accept: long s, Kelvin sign.
    assert!(config_sets_gitsign_key(
        "git\u{17f}ign.fulcioRoot x".as_bytes()
    ));
    assert!(config_sets_gitsign_key(
        "foo.bar x\n\u{212a}.x y\n".as_bytes()
    ));
    assert!(config_sets_gitsign_key("gitsign\u{212a}.x y".as_bytes()));
    // A non-ASCII subsection or value is not a key section.
    assert!(!config_sets_gitsign_key(
        "branch.\u{e9}.remote origin\n".as_bytes()
    ));
    assert!(!config_sets_gitsign_key(
        "core.editor caf\u{e9}\n".as_bytes()
    ));
}

#[test]
#[trace("FR-095-AC-5")]
fn enrollment_success_record_lookup_preserves_independent_flags() {
    use engineering_assurance::signature_verify::{EvidencedGesture, SshVerificationObservation};
    let fingerprint = format!("SHA256:{}", "A".repeat(43));
    let record = format!("Good \"git\" signature for reviewer with ED25519 key {fingerprint}\n");
    let stderr = format!(
        "debug1: Valid (unverified) signature from key {fingerprint}\ndebug2: sig_verify: signature details: counter = 3, flags = 0x05\r\n"
    );
    let observed = SshVerificationObservation::from_successful_output(
        record.as_bytes(),
        stderr.as_bytes(),
        "reviewer",
    );
    assert_eq!(observed.fingerprint.as_deref(), Some(fingerprint.as_str()));
    assert_eq!(observed.gesture, EvidencedGesture::DeviceTouchAndPin);
    for stdout in [
        String::new(),
        format!("{record}{record}"),
        record.replace("ED25519", "unknown"),
        record.replace("reviewer", "intruder"),
        format!("{record}Good malformed\n"),
        record.replace(&fingerprint, &format!("{fingerprint}=")),
        format!("prefix {record}"),
        record.replace("reviewer", "reviewer with ED25519 key SHA256:injected"),
    ] {
        let observed = SshVerificationObservation::from_successful_output(
            stdout.as_bytes(),
            stderr.as_bytes(),
            "reviewer",
        );
        assert_eq!(observed.fingerprint, None, "{stdout}");
        assert_eq!(observed.gesture, EvidencedGesture::DeviceTouchAndPin);
    }
}

#[test]
#[trace("FR-095-AC-3")]
fn enrollment_canonical_fingerprints_reject_nonzero_unused_bits() {
    use engineering_assurance::signature_verify::is_ssh_sha256_fingerprint;
    let stem = format!("SHA256:{}", "A".repeat(42));
    for last in "AEIMQUYcgkosw048".chars() {
        assert!(is_ssh_sha256_fingerprint(&format!("{stem}{last}")));
    }
    for invalid in [
        format!("{stem}B"),
        format!("{stem}="),
        format!("{stem}/"),
        "SHA256:short".into(),
        format!("sha256:{}", "A".repeat(43)),
        format!("{stem}A trailing"),
    ] {
        assert!(!is_ssh_sha256_fingerprint(&invalid), "{invalid}");
    }
}

#[test]
#[trace("FR-084-AC-2", "FR-084-AC-3", "FR-084-AC-4", "FR-095-AC-5")]
fn shared_observer_preserves_first_valid_flags_and_literal_principals() {
    use engineering_assurance::signature_verify::{EvidencedGesture, SshVerificationObservation};
    let principal = "reviewer équipe with spaces";
    let fingerprint = format!("SHA256:{}", "A".repeat(43));
    let record = format!("Good \"git\" signature for {principal} with ED25519 key {fingerprint}\n");
    let prefix = "debug2: sig_verify: signature details: counter = ";
    for (stderr, expected) in [
        (String::new(), EvidencedGesture::None),
        (format!("{prefix}3, flags = 0x00\n"), EvidencedGesture::None),
        (format!("{prefix}3, flags = 0x04\n"), EvidencedGesture::None),
        (
            format!("{prefix}3, flags = 0x21\r\n"),
            EvidencedGesture::DeviceTouch,
        ),
        (
            format!("{prefix}3, flags = 0x85\n"),
            EvidencedGesture::DeviceTouchAndPin,
        ),
        (
            format!("{prefix}x, flags = 0x05\n{prefix}3, flags = 0x01\n{prefix}4, flags = 0x05\n"),
            EvidencedGesture::DeviceTouch,
        ),
        (format!("{prefix}3, flags = 0xGG\n"), EvidencedGesture::None),
        (
            format!("{prefix}3, flags = 0x105\n"),
            EvidencedGesture::None,
        ),
        (
            format!("{prefix}3, flags = 0x05 trailing\n"),
            EvidencedGesture::None,
        ),
    ] {
        let observation = SshVerificationObservation::from_successful_output(
            record.as_bytes(),
            stderr.as_bytes(),
            principal,
        );
        assert_eq!(observation.gesture, expected, "{stderr:?}");
        assert_eq!(
            observation.fingerprint.as_deref(),
            Some(fingerprint.as_str())
        );
    }
}

#[test]
#[trace("FR-095-AC-5")]
fn shared_observer_recognizes_canonical_certificate_success_records() {
    use engineering_assurance::signature_verify::{EvidencedGesture, SshVerificationObservation};
    let fingerprint = format!("SHA256:{}", "A".repeat(43));
    for algorithm in [
        "RSA-CERT",
        "DSA-CERT",
        "ECDSA-CERT",
        "ED25519-CERT",
        "ED25519-SK-CERT",
        "ECDSA-SK-CERT",
    ] {
        let stdout =
            format!("Good \"git\" signature for reviewer with {algorithm} key {fingerprint}\n");
        let observed =
            SshVerificationObservation::from_successful_output(stdout.as_bytes(), b"", "reviewer");
        assert_eq!(
            observed.fingerprint.as_deref(),
            Some(fingerprint.as_str()),
            "{algorithm}"
        );
        assert_eq!(observed.gesture, EvidencedGesture::None);
    }
}

/// A failed commit check and a failed tag check, classified with `trusted_keys`.
fn failed_checks(trusted_keys: TrustedKeys) -> [Verdict; 2] {
    let tag = signed(false, Some(SshCheck::Rejected), SignatureFormat::Ssh);
    [
        classify_commit(&commit('B', false, Some("SHA256:key")), || trusted_keys),
        classify_tag(&tag, || trusted_keys),
    ]
}

#[test]
#[trace("FR-036-AC-17")]
fn a_failed_check_is_bad_only_when_every_trusted_entry_was_read() {
    for verdict in failed_checks(TrustedKeys::EveryEntryRead) {
        assert_eq!(verdict.status, Status::SignedBad);
        assert_eq!(verdict.reason, None);
        assert_eq!(verdict.signature_kind, Some(SignatureKind::Ssh));
    }
    for verdict in failed_checks(TrustedKeys::EntryUnread) {
        assert_eq!(verdict.status, Status::Unverifiable);
        assert_eq!(verdict.reason, Some(Reason::UnsupportedKeyType));
        assert_eq!(verdict.signature_kind, Some(SignatureKind::Ssh));
        assert_eq!(verdict.signer, None);
        assert_eq!(verdict.key_fingerprint, None);
    }
}

#[test]
#[trace("FR-036-AC-18")]
fn entry_reads_that_cannot_complete_never_make_a_check_bad() {
    for (run, guard, reason) in [
        (
            Run::NotStarted,
            TrustedKeys::KeygenNotStarted,
            Reason::SshKeygenNotStarted,
        ),
        (Run::TimedOut, TrustedKeys::LimitReached, Reason::Timeout),
        (
            Run::CutShort,
            TrustedKeys::OutputBoundPassed,
            Reason::OutputExceeded,
        ),
        (
            Run::Signaled,
            TrustedKeys::ReadUnobserved,
            Reason::UnrecognizedOutput,
        ),
        (
            Run::Unobserved,
            TrustedKeys::ReadUnobserved,
            Reason::UnrecognizedOutput,
        ),
    ] {
        assert_eq!(
            read_trusted_keys("alice type AAAAkey\n", |_| run),
            guard,
            "{run:?}"
        );
        for verdict in failed_checks(guard) {
            assert_eq!(verdict.status, Status::Unverifiable, "{run:?}");
            assert_eq!(verdict.reason, Some(reason), "{run:?}");
        }
    }

    let keys = |count: usize| {
        (0..count)
            .map(|n| format!("alice type AAAA{n}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let read_all = |allowed: &str| read_trusted_keys(allowed, |_| Run::Exit(0));
    assert_eq!(
        read_all(&keys(MAX_ENTRY_READ_RUNS)),
        TrustedKeys::EveryEntryRead
    );
    assert_eq!(
        read_all(&keys(MAX_ENTRY_READ_RUNS + 1)),
        TrustedKeys::LimitReached
    );
}

#[test]
#[trace("FR-036-AC-19")]
fn only_a_failed_check_asks_for_the_entry_reads() {
    let never = || -> TrustedKeys { panic!("the entry reads were requested") };
    let ssh = SignatureFormat::Ssh;
    for (grade, accepted) in [
        ('G', true),
        ('G', false),
        ('U', false),
        ('N', false),
        ('E', false),
        ('X', false),
        ('Y', false),
        ('R', false),
        ('?', false),
    ] {
        let verdict = classify_commit(&commit(grade, accepted, None), never);
        assert_ne!(verdict.status, Status::SignedBad, "{grade}");
    }
    for format in [SignatureFormat::Other, SignatureFormat::Cms] {
        let observation = CommitObservation {
            format: Some(format),
            git: None,
        };
        let tag = signed(false, Some(SshCheck::Rejected), format);
        for verdict in [
            classify_commit(&observation, never),
            classify_tag(&tag, never),
        ] {
            assert_eq!(verdict.status, Status::Unverifiable, "{format:?}");
        }
    }
    for observation in [
        TagObservation::Lightweight,
        TagObservation::NoSignature,
        signed(true, None, ssh),
        signed(false, Some(SshCheck::Accepted), ssh),
        signed(false, Some(SshCheck::NotStarted), ssh),
        signed(false, None, ssh),
    ] {
        let verdict = classify_tag(&observation, never);
        assert_ne!(verdict.status, Status::SignedBad, "{observation:?}");
    }
}

/// What `read_trusted_keys` asks to have read when only a key beginning
/// `AAAAread` is readable, and the answer.
fn recorded_reads(allowed_signers: &str) -> (Vec<String>, TrustedKeys) {
    let mut reads = Vec::new();
    let answer = read_trusted_keys(allowed_signers, |key| {
        reads.push(key.to_owned());
        Run::Exit(if key.contains(" AAAAread") { 0 } else { 255 })
    });
    (reads, answer)
}

#[test]
#[trace("FR-036-AC-21")]
fn each_distinct_candidate_key_is_read_until_an_entry_is_unread() {
    let (reads, answer) = recorded_reads(
        "# comment\n\n \t\r\n  # indented comment\n\"A B\"  opt\ttype AAAAread1 a note\r\n\
         bob type AAAAread1\n\"x AAAAprincipal\" type AAAAread2\n",
    );
    assert_eq!(answer, TrustedKeys::EveryEntryRead);
    assert_eq!(
        reads,
        [
            "type AAAAread1\n",
            "\"x AAAAprincipal\"\n",
            "type AAAAread2\n",
        ]
    );

    let (reads, answer) = recorded_reads("ghost type AAAAother\nalice type AAAAread1\n");
    assert_eq!(answer, TrustedKeys::EntryUnread);
    assert_eq!(reads, ["type AAAAother\n"]);

    for no_key in ["alice", "alice type not-a-key", "AAAAalone"] {
        let (reads, answer) = recorded_reads(no_key);
        assert_eq!(answer, TrustedKeys::EntryUnread, "{no_key}");
        assert!(reads.is_empty(), "{no_key}");
    }

    // The limit counts distinct keys, not entries.
    let many = (0..=MAX_ENTRY_READ_RUNS)
        .map(|n| format!("signer-{n} type AAAAread1"))
        .collect::<Vec<_>>()
        .join("\n");
    let (reads, answer) = recorded_reads(&many);
    assert_eq!(answer, TrustedKeys::EveryEntryRead);
    assert_eq!(reads.len(), 1);

    for no_entry in ["", "\n", "# only a comment\n"] {
        let (reads, answer) = recorded_reads(no_entry);
        assert_eq!(answer, TrustedKeys::EveryEntryRead, "{no_entry:?}");
        assert!(reads.is_empty(), "{no_entry:?}");
    }
}
