// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! SSH signing keys held in the test process, for fixtures that must not start
//! `ssh-keygen`.

use aws_lc_rs::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, EcdsaSigningAlgorithm, Ed25519KeyPair, KeyPair},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use sha2::{Digest, Sha256};

const APPLICATION: &str = "ssh:";

enum Pair {
    Ed25519(Box<Ed25519KeyPair>),
    Ecdsa(Box<EcdsaKeyPair>, &'static str),
}

/// A signing key held in the test process, with its OpenSSH encodings.
pub struct TestKey {
    pair: Pair,
    /// Flags byte of a FIDO key.
    pub flags: Option<u8>,
}

/// An SSH string: a 32-bit length and the bytes.
pub fn string(bytes: &[u8]) -> Vec<u8> {
    let length = u32::try_from(bytes.len()).expect("fixture value is short");
    [&length.to_be_bytes(), bytes].concat()
}

/// An unsigned big-endian integer as an SSH multi-precision integer.
fn mpint(bytes: &[u8]) -> Vec<u8> {
    let start = bytes.iter().position(|byte| *byte != 0).expect("nonzero");
    let mut value = bytes[start..].to_vec();
    if value[0] & 0x80 != 0 {
        value.insert(0, 0);
    }
    string(&value)
}

impl TestKey {
    pub fn ed25519(seed: u8) -> Self {
        Self {
            pair: Pair::Ed25519(Box::new(
                Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).expect("fixture seed"),
            )),
            flags: None,
        }
    }

    pub fn fido(mut self, flags: u8) -> Self {
        self.flags = Some(flags);
        self
    }

    pub fn ecdsa(algorithm: &'static EcdsaSigningAlgorithm, curve: &'static str) -> Self {
        Self {
            pair: Pair::Ecdsa(
                Box::new(EcdsaKeyPair::generate(algorithm).expect("fixture key")),
                curve,
            ),
            flags: None,
        }
    }

    fn algorithm(&self) -> String {
        match (&self.pair, self.flags) {
            (Pair::Ed25519(_), None) => "ssh-ed25519".to_owned(),
            (Pair::Ed25519(_), Some(_)) => "sk-ssh-ed25519@openssh.com".to_owned(),
            (Pair::Ecdsa(_, curve), None) => format!("ecdsa-sha2-{curve}"),
            (Pair::Ecdsa(_, curve), Some(_)) => format!("sk-ecdsa-sha2-{curve}@openssh.com"),
        }
    }

    /// The canonical SHA-256 fingerprint.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.public_blob());
        format!("SHA256:{}", STANDARD_NO_PAD.encode(digest))
    }

    fn public_blob(&self) -> Vec<u8> {
        let mut blob = string(self.algorithm().as_bytes());
        match &self.pair {
            Pair::Ed25519(pair) => blob.extend(string(pair.public_key().as_ref())),
            Pair::Ecdsa(pair, curve) => {
                blob.extend(string(curve.as_bytes()));
                blob.extend(string(pair.public_key().as_ref()));
            }
        }
        if self.flags.is_some() {
            blob.extend(string(APPLICATION.as_bytes()));
        }
        blob
    }

    /// Key type and base64 key, as an allowed-signers line writes them.
    pub fn public_line(&self) -> String {
        format!(
            "{} {}",
            self.algorithm(),
            STANDARD.encode(self.public_blob())
        )
    }

    /// An armored OpenSSH signature over `payload`.
    pub fn sign(&self, namespace: &str, payload: &[u8]) -> String {
        let signed = ssh_key::SshSig::signed_data(namespace, ssh_key::HashAlg::Sha512, payload)
            .expect("signed data");
        let trailer = self.flags.map_or_else(Vec::new, |flags| {
            [&[flags][..], &7_u32.to_be_bytes()].concat()
        });
        let message = if self.flags.is_some() {
            [
                Sha256::digest(APPLICATION).as_slice(),
                &trailer,
                Sha256::digest(&signed).as_slice(),
            ]
            .concat()
        } else {
            signed
        };
        let raw = match &self.pair {
            Pair::Ed25519(pair) => pair.sign(&message).as_ref().to_vec(),
            Pair::Ecdsa(pair, _) => {
                let fixed = pair
                    .sign(&SystemRandom::new(), &message)
                    .expect("fixture signature");
                let (r, s) = fixed.as_ref().split_at(fixed.as_ref().len() / 2);
                [mpint(r), mpint(s)].concat()
            }
        };
        let signature = [string(self.algorithm().as_bytes()), string(&raw), trailer].concat();
        let envelope = [
            b"SSHSIG".to_vec(),
            1_u32.to_be_bytes().to_vec(),
            string(&self.public_blob()),
            string(namespace.as_bytes()),
            string(b""),
            string(b"sha512"),
            string(&signature),
        ]
        .concat();
        engineering_assurance::second_signature::armor(&STANDARD.encode(envelope))
    }
}
