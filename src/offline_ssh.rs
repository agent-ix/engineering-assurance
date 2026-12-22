// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! In-process check of an OpenSSH signature and of the allowed-signers entry
//! that authorizes its key, for `offline-verify` (FR-114).
//!
//! A signature or entry this module cannot read is reported as such and never
//! as a decision: the caller turns it into an unverified result.

use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1, ECDSA_P384_SHA384_ASN1, ECDSA_P521_SHA512_ASN1, ED25519,
    UnparsedPublicKey, VerificationAlgorithm,
};
use ix_signet::{keys::KeyType, openssh::Flags};
use ix_trace_rs::implements;
use sha2::{Digest, Sha256};
use ssh_key::public::{EcdsaPublicKey, KeyData};

/// Bytes a FIDO signature carries after the signature itself: one flags byte
/// and a 32-bit counter.
const FIDO_TRAILER_BYTES: usize = 5;

/// A signature whose key this module can check.
pub(crate) struct CheckedSignature {
    /// Whether the signature covers the payload in the expected namespace.
    pub(crate) valid: bool,
    pub(crate) key_type: KeyType,
    /// Canonical SHA256 fingerprint of the signing key.
    pub(crate) fingerprint: String,
    /// The flags a FIDO key signed; unknown for any other key.
    pub(crate) flags: Flags,
    /// Key type name and base64 key, as an allowed-signers line writes them.
    public_key: (String, String),
}

/// An allowed-signers entry for the signing key uses a form this module does
/// not decide: a quoted, pattern or negated principal, or an unknown option.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UnsupportedEntry;

/// Checks an armored OpenSSH signature over `payload`. `None` when the
/// envelope or the key type cannot be read here, so nothing was checked.
#[implements("FR-114-AC-3")]
pub(crate) fn check_signature(
    armored: &[u8],
    namespace: &str,
    payload: &[u8],
) -> Option<CheckedSignature> {
    let signature = ssh_key::SshSig::from_pem(armored).ok()?;
    let key = signature.public_key();
    let key_type = match key {
        KeyData::Ed25519(_) => KeyType::Ed25519,
        KeyData::Ecdsa(_) => KeyType::Ecdsa,
        KeyData::SkEd25519(_) => KeyType::Ed25519Sk,
        KeyData::SkEcdsaSha2NistP256(_) => KeyType::EcdsaSk,
        _ => return None,
    };
    if !signature.reserved().is_empty() {
        return None;
    }
    let line = ssh_key::PublicKey::from(key.clone()).to_openssh().ok()?;
    let mut fields = line.split_ascii_whitespace().map(str::to_owned);
    let public_key = (fields.next()?, fields.next()?);
    let signed = ssh_key::SshSig::signed_data(namespace, signature.hash_alg(), payload).ok()?;
    let bytes = signature.signature_bytes();
    let (verified, flags) = match key {
        KeyData::Ed25519(key) => (verifies(&ED25519, &key.0, &signed, Some(bytes)), None),
        KeyData::Ecdsa(key) => {
            let algorithm: &dyn VerificationAlgorithm = match key {
                EcdsaPublicKey::NistP256(_) => &ECDSA_P256_SHA256_ASN1,
                EcdsaPublicKey::NistP384(_) => &ECDSA_P384_SHA384_ASN1,
                EcdsaPublicKey::NistP521(_) => &ECDSA_P521_SHA512_ASN1,
            };
            let der = ecdsa_der(bytes);
            (
                verifies(algorithm, key.as_sec1_bytes(), &signed, der.as_deref()),
                None,
            )
        }
        KeyData::SkEd25519(key) => {
            let (bytes, message, flags) = fido_message(key.application(), bytes, &signed)?;
            (
                verifies(&ED25519, &key.public_key().0, &message, Some(bytes)),
                Some(flags),
            )
        }
        KeyData::SkEcdsaSha2NistP256(key) => {
            let (bytes, message, flags) = fido_message(key.application(), bytes, &signed)?;
            let der = ecdsa_der(bytes);
            (
                verifies(
                    &ECDSA_P256_SHA256_ASN1,
                    key.ec_point().as_bytes(),
                    &message,
                    der.as_deref(),
                ),
                Some(flags),
            )
        }
        _ => return None,
    };
    let valid = verified
        && signature.namespace() == namespace
        && signature.signature().algorithm() == key.algorithm();
    Some(CheckedSignature {
        valid,
        key_type,
        fingerprint: key.fingerprint(ssh_key::HashAlg::Sha256).to_string(),
        flags: Flags {
            raw: flags.filter(|_| valid),
        },
        public_key,
    })
}

fn verifies(
    algorithm: &'static dyn VerificationAlgorithm,
    key: &[u8],
    message: &[u8],
    signature: Option<&[u8]>,
) -> bool {
    signature.is_some_and(|signature| {
        UnparsedPublicKey::new(algorithm, key)
            .verify(message, signature)
            .is_ok()
    })
}

/// Splits a FIDO signature from its trailer and builds the message the
/// authenticator signed.
fn fido_message<'a>(
    application: &str,
    bytes: &'a [u8],
    signed: &[u8],
) -> Option<(&'a [u8], Vec<u8>, u8)> {
    let (signature, trailer) =
        bytes.split_at_checked(bytes.len().checked_sub(FIDO_TRAILER_BYTES)?)?;
    let flags = *trailer.first()?;
    let mut message = Sha256::digest(application.as_bytes()).to_vec();
    message.extend_from_slice(trailer);
    message.extend_from_slice(&Sha256::digest(signed));
    Some((signature, message, flags))
}

/// The DER form of an SSH ECDSA signature, whose `r` and `s` are SSH
/// multi-precision integers: the same minimal big-endian content as DER.
fn ecdsa_der(bytes: &[u8]) -> Option<Vec<u8>> {
    let (r, rest) = ssh_string(bytes)?;
    let (s, rest) = ssh_string(rest)?;
    if !rest.is_empty() {
        return None;
    }
    let content = [der_value(0x02, r)?, der_value(0x02, s)?].concat();
    der_value(0x30, &content)
}

fn ssh_string(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    rest.split_at_checked(usize::try_from(u32::from_be_bytes(*length)).ok()?)
}

fn der_value(tag: u8, content: &[u8]) -> Option<Vec<u8>> {
    let length = u8::try_from(content.len()).ok()?;
    let mut value = vec![tag];
    if length > 127 {
        value.push(0x81);
    }
    value.push(length);
    value.extend_from_slice(content);
    Some(value)
}

impl CheckedSignature {
    /// The first principal the allowed-signers text authorizes this key for, in
    /// `namespace` at `unix_seconds`; when `required` is given, that principal.
    #[implements("FR-114-AC-3", "FR-037-CON-1")]
    pub(crate) fn principal(
        &self,
        allowed_signers: &str,
        namespace: &str,
        unix_seconds: i64,
        required: Option<&str>,
    ) -> Result<Option<String>, UnsupportedEntry> {
        for line in allowed_signers.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split_ascii_whitespace().collect();
            // The first field names principals, so a key is never read there.
            let Some(key) = (1..fields.len().saturating_sub(1)).find(|index| {
                fields[*index] == self.public_key.0 && fields[index + 1] == self.public_key.1
            }) else {
                continue;
            };
            let principals = fields[0];
            if principals.contains(['"', '*', '?', '!']) {
                return Err(UnsupportedEntry);
            }
            if !options_permit(&fields[1..key], namespace, unix_seconds)? {
                continue;
            }
            let found = principals
                .split(',')
                .filter(|principal| !principal.is_empty())
                .find(|principal| required.is_none_or(|required| required == *principal));
            if let Some(principal) = found {
                return Ok(Some(principal.to_owned()));
            }
        }
        Ok(None)
    }
}

/// Whether the options of an entry permit `namespace` at `unix_seconds`.
fn options_permit(
    fields: &[&str],
    namespace: &str,
    unix_seconds: i64,
) -> Result<bool, UnsupportedEntry> {
    let mut permitted = true;
    for option in fields.iter().flat_map(|field| split_options(field)) {
        let (name, value) = option.split_once('=').ok_or(UnsupportedEntry)?;
        let value = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .filter(|value| !value.contains('"'))
            .ok_or(UnsupportedEntry)?;
        permitted &= match name {
            "namespaces" if value.contains(['*', '?', '!']) => return Err(UnsupportedEntry),
            "namespaces" => value.split(',').any(|allowed| allowed == namespace),
            "valid-after" => unix_seconds >= signer_time(value).ok_or(UnsupportedEntry)?,
            "valid-before" => unix_seconds <= signer_time(value).ok_or(UnsupportedEntry)?,
            _ => return Err(UnsupportedEntry),
        };
    }
    Ok(permitted)
}

/// Splits an option list at the commas outside quotes.
fn split_options(field: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    field.split(move |character| {
        quoted ^= character == '"';
        character == ',' && !quoted
    })
}

/// An allowed-signers time, `YYYYMMDD[HHMM[SS]][Z]`, read as UTC. A date names
/// its first second.
fn signer_time(value: &str) -> Option<i64> {
    let digits = value.strip_suffix('Z').unwrap_or(value);
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) || !matches!(digits.len(), 8 | 12 | 14) {
        return None;
    }
    let number = |start: usize| {
        digits
            .get(start..start + 2)
            .map_or(Some(0), |part| part.parse::<u8>().ok())
    };
    let year = digits.get(..4)?.parse::<i32>().ok()?;
    let month = time::Month::try_from(number(4)?).ok()?;
    let date = time::Date::from_calendar_date(year, month, number(6)?).ok()?;
    let time = time::Time::from_hms(number(8)?, number(10)?, number(12)?).ok()?;
    Some(
        time::PrimitiveDateTime::new(date, time)
            .assume_utc()
            .unix_timestamp(),
    )
}

#[cfg(test)]
#[path = "../tests/support/offline_ssh_key.rs"]
#[allow(
    dead_code,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a fixture shared with the integration tests"
)]
mod ssh_key_fixture;

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "in a test, a panic IS the failure report; the production lints stand"
)]
mod tests {
    use super::{CheckedSignature, UnsupportedEntry, check_signature, signer_time};
    use aws_lc_rs::signature::{
        ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING,
        ECDSA_P521_SHA512_FIXED_SIGNING,
    };
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ix_signet::{keys::KeyType, openssh::EvidencedGesture};
    use ix_trace_rs::trace;

    use super::ssh_key_fixture::{TestKey, string};

    fn checked(key: &TestKey) -> CheckedSignature {
        check_signature(key.sign("git", b"payload").as_bytes(), "git", b"payload")
            .expect("supported key")
    }

    #[test]
    #[trace("FR-114-AC-3")]
    fn every_supported_key_type_verifies_only_its_own_payload_and_namespace() {
        let keys = [
            (TestKey::ed25519(1), KeyType::Ed25519),
            (
                TestKey::ecdsa(&ECDSA_P256_SHA256_FIXED_SIGNING, "nistp256"),
                KeyType::Ecdsa,
            ),
            (
                TestKey::ecdsa(&ECDSA_P384_SHA384_FIXED_SIGNING, "nistp384"),
                KeyType::Ecdsa,
            ),
            (
                TestKey::ecdsa(&ECDSA_P521_SHA512_FIXED_SIGNING, "nistp521"),
                KeyType::Ecdsa,
            ),
            (TestKey::ed25519(2).fido(1), KeyType::Ed25519Sk),
            (
                TestKey::ecdsa(&ECDSA_P256_SHA256_FIXED_SIGNING, "nistp256").fido(5),
                KeyType::EcdsaSk,
            ),
        ];
        for (key, key_type) in keys {
            let signature = key.sign("git", b"payload");
            let check = |namespace, payload| {
                check_signature(signature.as_bytes(), namespace, payload).expect("supported key")
            };
            let accepted = check("git", b"payload");
            assert!(accepted.valid, "{key_type:?}");
            assert_eq!(accepted.key_type, key_type);
            assert_eq!(accepted.flags.raw, key.flags);
            assert!(!check("git", b"altered").valid, "{key_type:?}");
            assert!(!check("file", b"payload").valid, "{key_type:?}");
        }
        assert_eq!(
            checked(&TestKey::ed25519(2).fido(5))
                .flags
                .evidenced_gesture(),
            EvidencedGesture::DeviceTouchAndPin
        );
    }

    #[test]
    #[trace("FR-114-AC-3")]
    fn a_signature_with_an_unsupported_key_is_not_checked() {
        let key = [string(b"ssh-rsa"), string(&[1, 0, 1]), string(&[5; 256])].concat();
        let envelope = [
            b"SSHSIG".to_vec(),
            1_u32.to_be_bytes().to_vec(),
            string(&key),
            string(b"git"),
            string(b""),
            string(b"sha512"),
            string(&[string(b"rsa-sha2-512"), string(&[9; 256])].concat()),
        ]
        .concat();
        let armored = engineering_assurance::second_signature::armor(&STANDARD.encode(envelope));
        assert!(check_signature(armored.as_bytes(), "git", b"payload").is_none());
        assert!(check_signature(b"not a signature", "git", b"payload").is_none());
    }

    #[test]
    #[trace("FR-114-AC-2", "FR-114-AC-3")]
    fn an_allowed_signers_entry_applies_its_namespace_and_validity_window() {
        let key = TestKey::ed25519(1);
        let signature = checked(&key);
        let public = key.public_line();
        let other = TestKey::ed25519(9).public_line();
        let noon = signer_time("20260102120000Z").expect("fixture time");
        let find = |allowed: &str, time| signature.principal(allowed, "git", time, None);

        let alice = Ok(Some("alice@example.test".to_owned()));
        assert_eq!(
            find(&format!("alice@example.test,bob {public} note"), noon),
            alice
        );
        assert_eq!(
            find(
                &format!(
                    "alice@example.test namespaces=\"file,git\",valid-after=\"20260102\" {public}"
                ),
                noon
            ),
            alice
        );
        for rejected in [
            format!("alice@example.test {other}"),
            format!("alice@example.test namespaces=\"file\" {public}"),
            format!("alice@example.test valid-before=\"20260102\" {public}"),
            format!("alice@example.test valid-before=\"202601021159\" {public}"),
            format!("alice@example.test valid-after=\"20260103\" {public}"),
            format!("# alice@example.test {public}"),
            public.clone(),
        ] {
            assert_eq!(find(&rejected, noon), Ok(None), "{rejected}");
        }
        for ambiguous in [
            format!("*@example.test {public}"),
            format!("!alice@example.test,*@example.test {public}"),
            format!("alice@example.test cert-authority {public}"),
            format!("alice@example.test namespaces=\"g*\" {public}"),
            format!("alice@example.test valid-before=\"soon\" {public}"),
            format!("alice@example.test {other} {public}"),
        ] {
            assert_eq!(find(&ambiguous, noon), Err(UnsupportedEntry), "{ambiguous}");
        }
        let allowed = format!("alice@example.test {public}");
        assert_eq!(
            signature.principal(&allowed, "git", noon, Some("bob@example.test")),
            Ok(None)
        );
    }
}
