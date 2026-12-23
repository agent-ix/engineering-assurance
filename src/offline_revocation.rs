// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! In-process reader of an SSH revoked-keys file, the file
//! `gpg.ssh.revocationFile` names, for `offline-verify` (FR-114).
//!
//! `ssh-keygen` accepts two forms: a list of public keys, one per line, and a
//! KRL (`PROTOCOL.krl` of OpenSSH). Both are read here as `ssh-keygen -Q`
//! reads them. Anything that cannot be read refuses the file: a key that might
//! be revoked is never taken as not revoked.

use std::{collections::HashSet, path::Path};

use ix_trace_rs::implements;
use sha1::{Digest, Sha1};
use sigstore_verify::crypto::sha256;

use crate::attestation_verify_host::read_bounded;
use crate::offline_verify_host::MAX_TRUST_BYTES;

const KRL_MAGIC: &[u8] = b"SSHKRL\n\0";
const KRL_FORMAT_VERSION: u32 = 1;

const SECTION_CERTIFICATES: u8 = 1;
const SECTION_EXPLICIT_KEY: u8 = 2;
const SECTION_FINGERPRINT_SHA1: u8 = 3;
const SECTION_FINGERPRINT_SHA256: u8 = 5;

const CERT_SERIAL_LIST: u8 = 0x20;
const CERT_SERIAL_RANGE: u8 = 0x21;
const CERT_SERIAL_BITMAP: u8 = 0x22;
const CERT_KEY_ID: u8 = 0x23;

const UNREADABLE: &str = "revoked_keys_unreadable";
const EMPTY: &str = "revoked_keys_empty";
const LIST_INVALID: &str = "revoked_keys_invalid";
const KRL_INVALID: &str = "revoked_keys_krl_invalid";

/// The keys a revoked-keys file names.
#[derive(Debug, Default)]
pub(crate) struct RevokedKeys {
    keys: HashSet<Vec<u8>>,
    sha1: HashSet<Vec<u8>>,
    sha256: HashSet<Vec<u8>>,
}

impl RevokedKeys {
    /// Reads the file at `path`, or says why it cannot be used.
    #[implements("FR-114-AC-24")]
    pub(crate) fn read(path: &Path) -> Result<Self, &'static str> {
        if !path.is_absolute() {
            return Err(UNREADABLE);
        }
        let bytes = read_bounded(path, MAX_TRUST_BYTES).map_err(|()| UNREADABLE)?;
        match bytes.strip_prefix(KRL_MAGIC) {
            Some(body) => match Self::krl(body).ok_or(KRL_INVALID)? {
                (_, 0) => Err(EMPTY),
                (revoked, _) => Ok(revoked),
            },
            None => Self::list(&bytes),
        }
    }

    /// Whether the key with this SSH wire form is revoked.
    #[implements("FR-114-AC-24")]
    pub(crate) fn contains(&self, blob: &[u8]) -> bool {
        self.keys.contains(blob)
            || self.sha256.contains(sha256(blob).as_bytes().as_slice())
            || self.sha1.contains(Sha1::digest(blob).as_slice())
    }

    /// A list of public keys, one per line; blank lines and `#` lines aside.
    fn list(bytes: &[u8]) -> Result<Self, &'static str> {
        let text = std::str::from_utf8(bytes).map_err(|_| LIST_INVALID)?;
        let mut revoked = Self::default();
        for line in text.lines() {
            let mut words = line
                .split([' ', '\t', '\r'])
                .filter(|word| !word.is_empty());
            let Some(key_type) = words.next() else {
                continue;
            };
            if key_type.starts_with('#') {
                continue;
            }
            let key = words.next().ok_or(LIST_INVALID)?;
            let key = ssh_key::PublicKey::from_openssh(&format!("{key_type} {key}"))
                .map_err(|_| LIST_INVALID)?;
            revoked
                .keys
                .insert(key.to_bytes().map_err(|_| LIST_INVALID)?);
        }
        if revoked.keys.is_empty() {
            return Err(EMPTY);
        }
        Ok(revoked)
    }

    /// A KRL after its magic, and how many sections it has. `None` for a version or section this reader does
    /// not know, a length that does not fit, or bytes left over.
    fn krl(body: &[u8]) -> Option<(Self, usize)> {
        let mut body = Reader(body);
        if body.u32()? != KRL_FORMAT_VERSION {
            return None;
        }
        // The list's version, when it was made, and its flags.
        for _ in 0..3 {
            body.u64()?;
        }
        // Reserved, and a comment.
        body.string()?;
        body.string()?;
        let mut revoked = Self::default();
        let mut sections = 0;
        while !body.is_empty() {
            sections += 1;
            let kind = body.byte()?;
            let mut section = Reader(body.string()?);
            match kind {
                SECTION_EXPLICIT_KEY => {
                    while !section.is_empty() {
                        revoked.keys.insert(section.string()?.to_vec());
                    }
                }
                SECTION_FINGERPRINT_SHA1 => section.digests(20, &mut revoked.sha1)?,
                SECTION_FINGERPRINT_SHA256 => section.digests(32, &mut revoked.sha256)?,
                // Revocations of certificates by serial or key id do not reach a
                // plain key, and no certificate signature is accepted here. The
                // section is still read whole.
                SECTION_CERTIFICATES => certificates(section)?,
                _ => return None,
            }
        }
        Some((revoked, sections))
    }
}

fn certificates(mut section: Reader<'_>) -> Option<()> {
    // The authority's key, empty for any authority, and a reserved string.
    section.string()?;
    section.string()?;
    while !section.is_empty() {
        let kind = section.byte()?;
        let mut data = Reader(section.string()?);
        match kind {
            CERT_SERIAL_LIST => {
                while !data.is_empty() {
                    data.u64()?;
                }
            }
            CERT_SERIAL_RANGE => {
                data.u64()?;
                data.u64()?;
            }
            CERT_SERIAL_BITMAP => {
                data.u64()?;
                data.string()?;
            }
            CERT_KEY_ID => {
                while !data.is_empty() {
                    data.string()?;
                }
            }
            _ => return None,
        }
        if !data.is_empty() {
            return None;
        }
    }
    Some(())
}

/// The fields of SSH wire data, each read only if all of it is there.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let length = usize::try_from(self.u32()?).ok()?;
        self.take(length)
    }

    /// A section of digests, each a string of `length` bytes.
    fn digests(&mut self, length: usize, into: &mut HashSet<Vec<u8>>) -> Option<()> {
        while !self.is_empty() {
            let digest = self.string()?;
            if digest.len() != length {
                return None;
            }
            into.insert(digest.to_vec());
        }
        Some(())
    }
}
