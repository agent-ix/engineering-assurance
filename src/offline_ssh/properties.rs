// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Generated properties of the in-process SSH signature check (FR-114).

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "in a test, a panic IS the failure report; the production lints stand"
)]

use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING};
use base64::{Engine, engine::general_purpose::STANDARD};
use engineering_assurance::second_signature::{armor, carrier_value};
use ix_trace_rs::trace;
use proptest::{prelude::*, sample::Index};

use super::{check_signature, options_permit, signer_time, ssh_key_fixture::TestKey};

/// One key of every type `check_signature` decides.
fn key(which: usize, seed: u8) -> TestKey {
    match which {
        0 => TestKey::ed25519(seed),
        1 => TestKey::ed25519(seed).fido(seed),
        2 => TestKey::ecdsa(&ECDSA_P256_SHA256_FIXED_SIGNING, "nistp256"),
        3 => TestKey::ecdsa(&ECDSA_P384_SHA384_FIXED_SIGNING, "nistp384"),
        _ => TestKey::ecdsa(&ECDSA_P256_SHA256_FIXED_SIGNING, "nistp256").fido(seed),
    }
}

fn valid(envelope: &[u8], namespace: &str, payload: &[u8]) -> bool {
    check_signature(
        armor(&STANDARD.encode(envelope)).as_bytes(),
        namespace,
        payload,
    )
    .is_some_and(|checked| checked.valid)
}

/// An instant as an allowed-signers option writes it, with its Unix seconds
/// counted day by day from 1970.
fn instant() -> impl Strategy<Value = (String, i64)> {
    (1970_i64..2100, 1_i64..=12, 1_i64..=28, 0_i64..86_400).prop_map(
        |(year, month, day, second)| {
            let leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let lengths = [
                31,
                28 + i64::from(leap(year)),
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ];
            let earlier_years: i64 = (1970..year).map(|year| 365 + i64::from(leap(year))).sum();
            let earlier_months: i64 = (1..month)
                .map(|month| lengths[usize::try_from(month - 1).expect("month")])
                .sum();
            let days = earlier_years + earlier_months + day - 1;
            let (hour, minute) = (second / 3600, second / 60 % 60);
            let text = format!(
                "{year:04}{month:02}{day:02}{hour:02}{minute:02}{:02}Z",
                second % 60
            );
            (text, days * 86_400 + second)
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// One changed bit anywhere in the envelope or in the payload, one byte cut
    /// from the end or one added, and the signature is not valid.
    #[test]
    #[trace("FR-114-AC-3")]
    fn no_changed_envelope_or_payload_is_a_valid_signature(
        which in 0_usize..5,
        seed in 1_u8..255,
        payload in prop::collection::vec(any::<u8>(), 1..64),
        at in any::<Index>(),
        bit in 0_u8..8,
        extra: u8,
    ) {
        let signature = key(which, seed).sign("git", &payload);
        let envelope = STANDARD
            .decode(carrier_value(&signature).expect("armored"))
            .expect("base64");
        prop_assert!(valid(&envelope, "git", &payload));

        let mut changed = envelope.clone();
        changed[at.index(envelope.len())] ^= 1 << bit;
        // Version 0 is left out, as OpenSSH reads it.
        let version_zero = at.index(envelope.len()) == 9 && changed[9] == 0;
        prop_assert!(
            version_zero || !valid(&changed, "git", &payload),
            "byte {}",
            at.index(envelope.len())
        );
        prop_assert!(!valid(&envelope[..envelope.len() - 1], "git", &payload));
        prop_assert!(!valid(&[&envelope[..], &[extra]].concat(), "git", &payload));

        let mut other = payload.clone();
        other[at.index(payload.len())] ^= 1 << bit;
        prop_assert!(!valid(&envelope, "git", &other));
    }

    /// Every written instant is read as its Unix seconds, and an entry permits
    /// exactly the instants of its window, both ends included.
    #[test]
    #[trace("FR-114-AC-2", "FR-114-AC-3")]
    fn an_entry_permits_exactly_its_validity_window(
        one in instant(),
        other in instant(),
        offset in -2_i64..=2,
    ) {
        for (text, seconds) in [&one, &other] {
            prop_assert_eq!(signer_time(text), (*seconds > 0).then_some(*seconds));
        }
        prop_assume!(one.1 != other.1 && one.1 > 0 && other.1 > 0);
        let (after, before) = if one.1 < other.1 { (&one, &other) } else { (&other, &one) };
        let window = format!("valid-after=\"{}\",valid-before=\"{}\"", after.0, before.0);
        let middle = i64::midpoint(after.1, before.1);
        for at in [after.1 + offset, middle, before.1 + offset] {
            let inside = (after.1..=before.1).contains(&at);
            prop_assert_eq!(options_permit(&window, "git", at), Some(inside), "{} at {}", window, at);
            let named = format!("namespaces=\"file,git\",{window}");
            prop_assert_eq!(options_permit(&named, "git", at), Some(inside));
            prop_assert_eq!(options_permit(&named, "ssh", at), Some(false));
        }
        let empty = format!("valid-after=\"{}\",valid-before=\"{}\"", before.0, after.0);
        prop_assert_eq!(options_permit(&empty, "git", middle), None);
    }
}

/// Every byte of an envelope, set to some other values, is refused. A declared
/// length that says more than the envelope holds is one of them: `ssh-keygen`
/// calls that message incomplete. Version 0 is left out, as OpenSSH reads it.
#[test]
#[trace("FR-114-AC-3")]
fn no_replaced_envelope_byte_is_a_valid_signature() {
    let payload = b"fictional payload";
    let mut accepted = Vec::new();
    for which in 0..5 {
        let signature = key(which, 1).sign("git", payload);
        let envelope = STANDARD
            .decode(carrier_value(&signature).expect("armored"))
            .expect("base64");
        assert!(valid(&envelope, "git", payload));
        for at in 0..envelope.len() {
            for value in [0x00, 0x0a, 0x7f, envelope[at] ^ 1] {
                let version_zero = at == 9 && value == 0;
                if value == envelope[at] || version_zero {
                    continue;
                }
                let mut changed = envelope.clone();
                changed[at] = value;
                if valid(&changed, "git", payload) {
                    accepted.push((which, at, value));
                }
            }
        }
    }
    assert!(accepted.is_empty(), "(key, byte, value): {accepted:?}");
}
