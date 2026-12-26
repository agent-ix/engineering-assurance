// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! In-process check of an OpenSSH signature and of the allowed-signers entry
//! that authorizes its key, for `offline-verify` (FR-114).
//!
//! `ssh-key` only reads the SSH formats. `sigstore-verify` makes every signature
//! decision (NFR-010). A signature or entry this module cannot read is reported
//! as such and never as a decision: the caller turns it into an unverified
//! result.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use der::{
    Encode, Tag,
    asn1::{AnyRef, BitStringRef, ObjectIdentifier},
};
use ix_signet::{keys::KeyType, openssh::Flags};
use ix_trace_rs::implements;
use sigstore_types::{DerPublicKey, SignatureBytes};
use sigstore_verify::crypto::{SigningScheme, VerificationKey, sha256};
use ssh_key::public::{EcdsaPublicKey, KeyData};

const ED25519: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");
const EC_PUBLIC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");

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
    /// The key in SSH wire form, as a revocation list names it.
    pub(crate) blob: Vec<u8>,
}

/// An allowed-signers entry names the signing key in a form this module does
/// not decide, such as a pattern principal, a repeated or unknown option, or a
/// line `ssh-keygen` does not read.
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
    if !signature.reserved().is_empty() {
        return None;
    }
    let line = ssh_key::PublicKey::from(key.clone()).to_openssh().ok()?;
    let mut fields = line.split_ascii_whitespace().map(str::to_owned);
    let public_key = (fields.next()?, fields.next()?);
    let signed = ssh_key::SshSig::signed_data(namespace, signature.hash_alg(), payload).ok()?;
    let bytes = signature.signature_bytes();
    let (key_type, verified, flags) = match key {
        KeyData::Ed25519(key) => (
            KeyType::Ed25519,
            verifies(&ed25519(&key.0)?, &signed, Some(bytes.to_vec())),
            None,
        ),
        KeyData::Ecdsa(key) => (
            KeyType::Ecdsa,
            verifies(&ecdsa(key)?, &signed, ecdsa_der(bytes)),
            None,
        ),
        KeyData::SkEd25519(key) => {
            let (bytes, message, flags) = fido_message(key.application(), bytes, &signed)?;
            let key = ed25519(&key.public_key().0)?;
            (
                KeyType::Ed25519Sk,
                verifies(&key, &message, Some(bytes.to_vec())),
                Some(flags),
            )
        }
        KeyData::SkEcdsaSha2NistP256(key) => {
            let (bytes, message, flags) = fido_message(key.application(), bytes, &signed)?;
            let key = ecdsa(&EcdsaPublicKey::NistP256(*key.ec_point()))?;
            (
                KeyType::EcdsaSk,
                verifies(&key, &message, ecdsa_der(bytes)),
                Some(flags),
            )
        }
        _ => return None,
    };
    let blob = ssh_key::PublicKey::from(key.clone()).to_bytes().ok()?;
    declares_its_lengths(armored, &blob, flags.is_some())?;
    let valid = verified
        && signature.namespace() == namespace
        && signature.signature().algorithm() == key.algorithm();
    Some(CheckedSignature {
        blob,
        valid,
        key_type,
        fingerprint: key.fingerprint(ssh_key::HashAlg::Sha256).to_string(),
        flags: Flags {
            raw: flags.filter(|_| valid),
        },
        public_key,
    })
}

/// `Some` when every declared length of the envelope is the length of what it
/// holds, as OpenSSH requires and the decoder does not: nothing follows the
/// signature, the key is exactly `blob`, and only the flags and counter of a
/// FIDO key follow the signature bytes.
fn declares_its_lengths(armored: &[u8], blob: &[u8], fido: bool) -> Option<()> {
    let body: Vec<u8> = armored
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.starts_with(b"-----"))
        .flatten()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    let envelope = STANDARD.decode(body).ok()?;
    // Six bytes of magic and four of the version come first.
    let (public_key, rest) = ssh_string(envelope.get(10..)?)?;
    let (_namespace, rest) = ssh_string(rest)?;
    let (_reserved, rest) = ssh_string(rest)?;
    let (_hash, rest) = ssh_string(rest)?;
    let (signature, after) = ssh_string(rest)?;
    let (_algorithm, signature) = ssh_string(signature)?;
    let (_bytes, trailer) = ssh_string(signature)?;
    let expected = if fido { FIDO_TRAILER_BYTES } else { 0 };
    (public_key == blob && after.is_empty() && trailer.len() == expected).then_some(())
}

fn verifies(key: &VerificationKey, message: &[u8], signature: Option<Vec<u8>>) -> bool {
    signature.is_some_and(|signature| key.verify(message, &SignatureBytes::new(signature)).is_ok())
}

fn ed25519(key: &[u8]) -> Option<VerificationKey> {
    verification_key(&ED25519.to_der().ok()?, key, SigningScheme::Ed25519)
}

/// `None` for a curve `sigstore-verify` has no scheme for.
fn ecdsa(key: &EcdsaPublicKey) -> Option<VerificationKey> {
    let (curve, scheme) = match key {
        EcdsaPublicKey::NistP256(_) => (P256, SigningScheme::EcdsaP256Sha256),
        EcdsaPublicKey::NistP384(_) => (P384, SigningScheme::EcdsaP384Sha384),
        EcdsaPublicKey::NistP521(_) => return None,
    };
    let algorithm = [EC_PUBLIC_KEY.to_der().ok()?, curve.to_der().ok()?].concat();
    verification_key(&algorithm, key.as_sec1_bytes(), scheme)
}

/// The key as the X.509 public key information `sigstore-verify` takes.
fn verification_key(
    algorithm: &[u8],
    key: &[u8],
    scheme: SigningScheme,
) -> Option<VerificationKey> {
    let key = BitStringRef::from_bytes(key).ok()?.to_der().ok()?;
    let information = [der_value(Tag::Sequence, algorithm)?, key].concat();
    let information = DerPublicKey::new(der_value(Tag::Sequence, &information)?);
    VerificationKey::from_spki_with_scheme(&information, scheme).ok()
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
    let message = [
        sha256(application.as_bytes()).as_bytes(),
        trailer,
        sha256(signed).as_bytes(),
    ]
    .concat();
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
    let content = [der_value(Tag::Integer, r)?, der_value(Tag::Integer, s)?].concat();
    der_value(Tag::Sequence, &content)
}

fn ssh_string(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    rest.split_at_checked(usize::try_from(u32::from_be_bytes(*length)).ok()?)
}

fn der_value(tag: Tag, content: &[u8]) -> Option<Vec<u8>> {
    AnyRef::new(tag, content).ok()?.to_der().ok()
}

impl CheckedSignature {
    /// The first principal the allowed-signers text authorizes this key for, in
    /// `namespace` at `unix_seconds`; when `required` is given, that principal.
    ///
    /// Every line that names the key counts, whatever its options permit:
    /// `ssh-keygen` finds the principal of a key without them, so lines with
    /// different principals do not say who signed.
    #[implements("FR-114-AC-3", "FR-037-CON-1")]
    pub(crate) fn principal(
        &self,
        allowed_signers: &str,
        namespace: &str,
        unix_seconds: i64,
        required: Option<&str>,
    ) -> Result<Option<String>, UnsupportedEntry> {
        let mut authorized = None;
        let mut named = None;
        for line in allowed_signers.split('\n') {
            let line = line.trim_matches([' ', '\t', '\r']);
            if line.starts_with('#') || !line.contains(&self.public_key.1) {
                continue;
            }
            let (principals, options) = self.entry(line).ok_or(UnsupportedEntry)?;
            let permitted = options.map_or(Some(true), |options| {
                options_permit(options, namespace, unix_seconds)
            });
            let permitted = permitted.ok_or(UnsupportedEntry)?;
            if *named.get_or_insert(principals) != principals {
                return Err(UnsupportedEntry);
            }
            if permitted {
                authorized = Some(principals);
            }
        }
        let principal = authorized.and_then(|principals| {
            principals
                .split(',')
                .find(|principal| required.is_none_or(|required| required == *principal))
        });
        Ok(principal.map(str::to_owned))
    }

    /// The principals and the one option field of an entry for this key:
    /// `principals [options] key-type key [comment]`.
    fn entry<'a>(&self, line: &'a str) -> Option<(&'a str, Option<&'a str>)> {
        if line.chars().any(|c| c.is_control() && c != '\t') {
            return None;
        }
        let fields: Vec<&str> = line
            .split([' ', '\t'])
            .filter(|field| !field.is_empty())
            .collect();
        let is_key = |name: &str, key: &str| name == self.public_key.0 && key == self.public_key.1;
        let (principals, options) = match fields.as_slice() {
            [principals, name, key, ..] if is_key(name, key) => (*principals, None),
            [principals, options, name, key, ..] if is_key(name, key) => {
                (*principals, Some(*options))
            }
            _ => return None,
        };
        let plain = !principals.contains(['"', '*', '?', '!'])
            && principals.split(',').all(|principal| !principal.is_empty());
        plain.then_some((principals, options))
    }
}

/// Whether the options of an entry permit `namespace` at `unix_seconds`;
/// `None` for options this module does not decide or `ssh-keygen` refuses.
fn options_permit(options: &str, namespace: &str, unix_seconds: i64) -> Option<bool> {
    let mut names = Vec::new();
    let mut in_namespace = true;
    let (mut after, mut before) = (None, None);
    for option in split_options(options) {
        let (name, value) = option.split_once('=')?;
        let value = value.strip_prefix('"')?.strip_suffix('"')?;
        if value.contains(['"', '\\']) || names.contains(&name) {
            return None;
        }
        names.push(name);
        match name {
            "namespaces" if !value.contains(['*', '?', '!']) => {
                in_namespace = value.split(',').any(|allowed| allowed == namespace);
            }
            "valid-after" => after = Some(signer_time(value)?),
            "valid-before" => before = Some(signer_time(value)?),
            _ => return None,
        }
    }
    if after
        .zip(before)
        .is_some_and(|(after, before)| before <= after)
    {
        return None;
    }
    Some(in_namespace && window_holds(after, before, unix_seconds))
}

/// Whether `at` is inside the window of an entry, including both endpoints.
#[implements("FR-114-AC-2", "FR-114-AC-3")]
fn window_holds(after: Option<i64>, before: Option<i64>, at: i64) -> bool {
    after.is_none_or(|after| at >= after) && before.is_none_or(|before| at <= before)
}

/// Splits an option list at the commas outside quotes.
fn split_options(field: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    field.split(move |character| {
        quoted ^= character == '"';
        character == ',' && !quoted
    })
}

/// An allowed-signers time after 1970, `YYYYMMDD[HHMM[SS]][Z]`, read as UTC. A
/// date names its first second.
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
    let seconds = time::PrimitiveDateTime::new(date, time)
        .assume_utc()
        .unix_timestamp();
    (seconds > 0).then_some(seconds)
}

#[cfg(test)]
#[path = "offline_ssh/properties.rs"]
mod properties;

#[cfg(kani)]
#[path = "offline_ssh/proofs.rs"]
mod proofs;

#[cfg(test)]
#[path = "../tests/support/offline_ssh_key.rs"]
#[allow(
    dead_code,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a fixture shared with the integration tests"
)]
pub(crate) mod ssh_key_fixture;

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
        let p521 = TestKey::ecdsa(&ECDSA_P521_SHA512_FIXED_SIGNING, "nistp521");
        let p521 = p521.sign("git", b"payload");
        assert!(ssh_key::SshSig::from_pem(&p521).is_ok());
        assert!(check_signature(p521.as_bytes(), "git", b"payload").is_none());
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
        assert_eq!(
            find(
                &format!(
                    "alice@example.test namespaces=\"file\" {public}\n\
                     alice@example.test {public}\nbob {other}"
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
        ] {
            assert_eq!(find(&rejected, noon), Ok(None), "{rejected}");
        }
        let allowed = format!("alice@example.test {public}");
        assert_eq!(
            signature.principal(&allowed, "git", noon, Some("bob@example.test")),
            Ok(None)
        );
    }

    #[test]
    #[trace("FR-114-AC-3")]
    fn an_entry_that_is_ambiguous_or_that_ssh_keygen_refuses_never_authorizes() {
        let key = TestKey::ed25519(1);
        let signature = checked(&key);
        let public = key.public_line();
        let blob = public.split_once(' ').expect("key type and key").1;
        let other = TestKey::ed25519(9).public_line();
        for entry in [
            // Patterns, authorities and options that are not decided here.
            format!("*@example.test {public}"),
            format!("!alice@example.test,*@example.test {public}"),
            format!("\"alice\" {public}"),
            format!("alice cert-authority {public}"),
            format!("alice namespaces=\"g*\" {public}"),
            format!("alice no-touch-required {public}"),
            // Repeated options.
            format!("alice namespaces=\"git\",namespaces=\"git\" {public}"),
            format!("alice valid-after=\"20200101\",valid-after=\"20200101\" {public}"),
            format!("alice valid-before=\"20300101\",valid-before=\"20300101\" {public}"),
            // Options split over fields.
            format!("alice namespaces=\"git\" valid-after=\"20200101\" {public}"),
            format!("alice namespaces=\"git\", valid-after=\"20200101\" {public}"),
            // Option lists and values that do not parse.
            format!("alice namespaces=git {public}"),
            format!("alice namespaces=\"git {public}"),
            format!("alice namespaces=\"git\", {public}"),
            format!("alice namespaces=\"git\"valid-after=\"20200101\" {public}"),
            format!("alice valid-before=\"soon\" {public}"),
            format!("alice valid-after=\"19700101\" {public}"),
            format!("alice valid-after=\"20300101\",valid-before=\"20200101\" {public}"),
            // Lines for the key whose principals differ, in either order.
            format!("bob namespaces=\"file\" {public}\nalice {public}"),
            format!("alice {public}\nbob namespaces=\"file\" {public}"),
            format!("bob valid-before=\"20200101\" {public}\nalice {public}"),
            format!("alice {public}\nalice,bob {public}"),
            // Principal lists with an empty element.
            format!(",alice {public}"),
            format!("alice, {public}"),
            format!("alice,,bob {public}"),
            // Lines without a principal, or whose key is another one.
            public.clone(),
            format!("alice {other} {public}"),
            format!("alice {blob}"),
            format!("alice\u{c}{public}"),
            format!("alice {public}\u{0}"),
        ] {
            assert_eq!(
                signature.principal(&entry, "git", 1_767_312_000, None),
                Err(UnsupportedEntry),
                "{entry:?}"
            );
        }
    }
}
