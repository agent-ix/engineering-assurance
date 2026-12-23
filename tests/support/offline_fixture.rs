// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Fictional evidence made in the test process: a Sigstore instance with its
//! certificate, timestamp and log keys, and Git repositories. No program runs
//! and no signature material is committed.

use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use engineering_assurance::attestation_verify::verifier_id;
use git2::{FileMode, ObjectType, Oid, build::TreeUpdateBuilder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sigstore_verify::crypto::KeyPair;

pub const ISSUER: &str = "https://issuer.example";
pub const RUN: &str = "https://runs.example/1/attempts/1";
/// The instant every fixture signature is made at, 2026-01-01T00:00:00Z.
const SIGNED_AT: i64 = 1_767_225_600;
const SIGNED_AT_DER: &[u8] = b"20260101000000Z";

const CONTENT_TYPE: &str = "1.2.840.113549.1.9.3";
const MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
const SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
const DATA: &str = "1.2.840.113549.1.7.1";
const TIMESTAMP_INFO: &str = "1.2.840.113549.1.9.16.1.4";
const CODE_SIGNING: &str = "1.3.6.1.5.5.7.3.3";
const TIME_STAMPING: &str = "1.3.6.1.5.5.7.3.8";
const LOG_ENTRY: &str = "1.3.6.1.4.1.57264.3.1";
const DSSE_TYPE: &str = "application/vnd.in-toto+json";

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// One DER value.
fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len().to_be_bytes();
    let length = &length[length.iter().take_while(|byte| **byte == 0).count()..];
    let mut value = vec![tag];
    if content.len() > 127 {
        value.push(0x80 | u8::try_from(length.len()).expect("short length"));
    }
    if content.is_empty() {
        value.push(0);
    }
    [&value[..], length, content].concat()
}

fn sequence(parts: &[Vec<u8>]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

/// A SET OF, whose DER members are in byte order.
fn set(mut members: Vec<Vec<u8>>) -> Vec<u8> {
    members.sort();
    der(0x31, &members.concat())
}

fn integer(value: u8) -> Vec<u8> {
    der(0x02, &[value])
}

fn octets(bytes: &[u8]) -> Vec<u8> {
    der(0x04, bytes)
}

fn text(value: &str) -> Vec<u8> {
    der(0x0c, value.as_bytes())
}

fn oid(value: &str) -> Vec<u8> {
    let identifier = der::asn1::ObjectIdentifier::new(value).expect("fixture identifier");
    der(0x06, identifier.as_bytes())
}

fn ecdsa_sha256() -> Vec<u8> {
    sequence(&[oid("1.2.840.10045.4.3.2")])
}

fn sha256_algorithm() -> Vec<u8> {
    sequence(&[oid("2.16.840.1.101.3.4.2.1")])
}

fn name(common_name: &str) -> Vec<u8> {
    sequence(&[set(vec![sequence(&[oid("2.5.4.3"), text(common_name)])])])
}

fn extension(identifier: &str, critical: bool, value: &[u8]) -> Vec<u8> {
    let critical = if critical {
        der(0x01, &[0xff])
    } else {
        Vec::new()
    };
    sequence(&[oid(identifier), critical, octets(value)])
}

fn extended_usage(usage: &str) -> Vec<u8> {
    extension("2.5.29.37", true, &sequence(&[oid(usage)]))
}

/// A claim of a workflow certificate.
fn claim(number: u8, value: &str) -> Vec<u8> {
    extension(
        &format!("1.3.6.1.4.1.57264.1.{number}"),
        false,
        &text(value),
    )
}

/// A P-256 key of the instance.
struct Key(KeyPair);

impl Key {
    fn new() -> Self {
        Self(KeyPair::generate_ecdsa_p256().expect("fixture key"))
    }

    fn public(&self) -> Vec<u8> {
        let key = self.0.public_key_der().expect("fixture public key");
        key.as_bytes().to_vec()
    }

    fn id(&self) -> [u8; 32] {
        Sha256::digest(self.public()).into()
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        let signature = self.0.sign(message).expect("fixture signature");
        signature.as_bytes().to_vec()
    }
}

/// The to-be-signed part of a certificate for `key`, valid from 2020 to 2049.
fn certificate_body(issuer: &str, subject: &str, key: &Key, extensions: &[Vec<u8>]) -> Vec<u8> {
    sequence(&[
        der(0xa0, &integer(2)),
        integer(1),
        ecdsa_sha256(),
        name(issuer),
        sequence(&[der(0x17, b"200101000000Z"), der(0x17, b"491231235959Z")]),
        name(subject),
        key.public(),
        der(0xa3, &sequence(extensions)),
    ])
}

fn certificate(body: Vec<u8>, issuer: &Key) -> Vec<u8> {
    let signature = [vec![0], issuer.sign(&body)].concat();
    sequence(&[body, ecdsa_sha256(), der(0x03, &signature)])
}

/// A certificate authority: its key and self-signed certificate.
struct Issuer {
    name: &'static str,
    key: Key,
    certificate: Vec<u8>,
}

impl Issuer {
    fn new(name: &'static str) -> Self {
        let key = Key::new();
        let extensions = [
            extension("2.5.29.19", true, &sequence(&[der(0x01, &[0xff])])),
            extension("2.5.29.15", true, &der(0x03, &[1, 6])),
        ];
        let certificate = certificate(certificate_body(name, name, &key, &extensions), &key);
        Self {
            name,
            key,
            certificate,
        }
    }

    fn issue(&self, subject: &str, key: &Key, extensions: &[Vec<u8>]) -> Vec<u8> {
        certificate(
            certificate_body(self.name, subject, key, extensions),
            &self.key,
        )
    }
}

/// The signer info of a CMS signature over `content`, by the certificate that
/// `issuer` issued for `key`.
fn signer_info(
    issuer: &str,
    key: &Key,
    content_type: &str,
    content: &[u8],
    unsigned: impl FnOnce(&[u8], &[u8]) -> Vec<u8>,
) -> Vec<u8> {
    let attributes = set(vec![
        sequence(&[oid(CONTENT_TYPE), set(vec![oid(content_type)])]),
        sequence(&[
            oid(MESSAGE_DIGEST),
            set(vec![octets(&Sha256::digest(content))]),
        ]),
    ]);
    let signature = key.sign(&attributes);
    let unsigned = unsigned(&attributes, &signature);
    let mut implicit = attributes;
    implicit[0] = 0xa0;
    sequence(&[
        integer(1),
        sequence(&[name(issuer), integer(1)]),
        sha256_algorithm(),
        implicit,
        ecdsa_sha256(),
        octets(&signature),
        unsigned,
    ])
}

/// A protobuf field that holds bytes.
fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
    [
        vec![(number << 3) | 2],
        varint(bytes.len() as u64),
        bytes.to_vec(),
    ]
    .concat()
}

fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value > 0x7f {
        bytes.push(value.to_le_bytes()[0] | 0x80);
        value >>= 7;
    }
    bytes.push(value.to_le_bytes()[0]);
    bytes
}

/// A workflow that signs, and the run its certificate claims.
#[derive(Clone)]
pub struct Workflow {
    pub repository: &'static str,
    pub path: &'static str,
    pub reference: &'static str,
    pub source_repository: &'static str,
    pub source_path: &'static str,
    pub source_reference: &'static str,
}

impl Workflow {
    /// The signer identity a receiver expects of this workflow.
    pub fn signer(&self) -> Value {
        json!({
            "repository": self.repository,
            "workflow_path": self.path,
            "references": [self.reference],
            "issuer": ISSUER,
            "transparency": "timestamp_only"
        })
    }
}

/// A fictional Sigstore instance.
pub struct Instance {
    authority: Issuer,
    clock: Issuer,
    timestamper: Key,
    timestamper_certificate: Vec<u8>,
    certificate_log: Key,
    log: Key,
}

impl Instance {
    pub fn new() -> Self {
        let clock = Issuer::new("Fictional Clock");
        let timestamper = Key::new();
        let timestamper_certificate = clock.issue(
            "Fictional Timestamper",
            &timestamper,
            &[extended_usage(TIME_STAMPING)],
        );
        Self {
            authority: Issuer::new("Fictional Authority"),
            clock,
            timestamper,
            timestamper_certificate,
            certificate_log: Key::new(),
            log: Key::new(),
        }
    }

    /// The trusted root document of this instance.
    pub fn trusted_root(&self) -> String {
        let window = json!({ "start": "2020-01-01T00:00:00Z" });
        let authority = |certificates: &[&Vec<u8>]| {
            let certificates: Vec<Value> = certificates
                .iter()
                .map(|certificate| json!({ "rawBytes": STANDARD.encode(certificate) }))
                .collect();
            json!([{
                "subject": { "organization": "GitHub, Inc." },
                "uri": "fictional",
                "certChain": { "certificates": certificates },
                "validFor": window
            }])
        };
        let log = |key: &Key| {
            json!([{
                "baseUrl": "fictional",
                "hashAlgorithm": "SHA2_256",
                "publicKey": {
                    "rawBytes": STANDARD.encode(key.public()),
                    "keyDetails": "PKIX_ECDSA_P256_SHA_256",
                    "validFor": window
                },
                "logId": { "keyId": STANDARD.encode(key.id()) }
            }])
        };
        json!({
            "mediaType": "application/vnd.dev.sigstore.trustedroot+json;version=0.1",
            "tlogs": log(&self.log),
            "ctlogs": log(&self.certificate_log),
            "certificateAuthorities": authority(&[&self.authority.certificate]),
            "timestampAuthorities": authority(&[
                &self.timestamper_certificate,
                &self.clock.certificate
            ])
        })
        .to_string()
    }

    /// The bundle of a statement signed by `workflow` at source commit
    /// `source_commit`, with a signed timestamp and no log entry.
    pub fn bundle(&self, workflow: &Workflow, source_commit: &str, payload: &[u8]) -> String {
        self.bundle_of_run(workflow, source_commit, RUN, payload)
    }

    /// [`Self::bundle`] from the workflow run `run`.
    pub fn bundle_of_run(
        &self,
        workflow: &Workflow,
        source_commit: &str,
        run: &str,
        payload: &[u8],
    ) -> String {
        let source = verifier_id(
            workflow.source_repository,
            workflow.source_path,
            workflow.source_reference,
        );
        let identity = verifier_id(workflow.repository, workflow.path, workflow.reference);
        let key = Key::new();
        let certificate = self.authority.issue(
            "workflow",
            &key,
            &[
                extended_usage(CODE_SIGNING),
                extension(
                    "2.5.29.17",
                    true,
                    &sequence(&[der(0x86, identity.as_bytes())]),
                ),
                claim(8, ISSUER),
                claim(
                    12,
                    &source[..source.find("/.github/").expect("workflow path")],
                ),
                claim(13, source_commit),
                claim(14, workflow.source_reference),
                claim(18, &source),
                claim(20, "push"),
                claim(21, run),
                claim(22, "private"),
            ],
        );
        let signed = [
            format!("DSSEv1 {} {DSSE_TYPE} {} ", DSSE_TYPE.len(), payload.len()).as_bytes(),
            payload,
        ]
        .concat();
        let signature = key.sign(&signed);
        json!({
            "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
            "verificationMaterial": {
                "certificate": { "rawBytes": STANDARD.encode(certificate) },
                "tlogEntries": [],
                "timestampVerificationData": {
                    "rfc3161Timestamps": [
                        { "signedTimestamp": STANDARD.encode(self.timestamp(&signature)) }
                    ]
                }
            },
            "dsseEnvelope": {
                "payload": STANDARD.encode(payload),
                "payloadType": DSSE_TYPE,
                "signatures": [{ "sig": STANDARD.encode(signature) }]
            }
        })
        .to_string()
    }

    /// An RFC 3161 response over `signature`.
    fn timestamp(&self, signature: &[u8]) -> Vec<u8> {
        let info = sequence(&[
            integer(1),
            oid("1.2.3.4.1"),
            sequence(&[sha256_algorithm(), octets(&Sha256::digest(signature))]),
            integer(1),
            der(0x18, SIGNED_AT_DER),
        ]);
        let signer = signer_info(
            self.clock.name,
            &self.timestamper,
            TIMESTAMP_INFO,
            &info,
            |_, _| Vec::new(),
        );
        let signed_data = sequence(&[
            integer(3),
            set(vec![sha256_algorithm()]),
            sequence(&[oid(TIMESTAMP_INFO), der(0xa0, &octets(&info))]),
            set(vec![signer]),
        ]);
        sequence(&[
            sequence(&[integer(0)]),
            sequence(&[oid(SIGNED_DATA), der(0xa0, &signed_data)]),
        ])
    }

    /// The tag object for `payload` with a gitsign signature by `email`, and
    /// with its log entry unless `logged` is false.
    pub fn gitsign(&self, email: &str, payload: &str, logged: bool) -> Vec<u8> {
        let key = Key::new();
        let mut extensions = vec![
            extended_usage(CODE_SIGNING),
            extension("2.5.29.17", true, &sequence(&[der(0x81, email.as_bytes())])),
            claim(8, ISSUER),
        ];
        let unlogged = certificate_body(self.authority.name, "person", &key, &extensions);
        extensions.push(self.certificate_timestamp(&unlogged));
        let certificate = self.authority.issue("person", &key, &extensions);
        let signer = signer_info(
            self.authority.name,
            &key,
            DATA,
            payload.as_bytes(),
            |attributes, signature| {
                if !logged {
                    return Vec::new();
                }
                let entry = self.log_entry(attributes, signature, &certificate);
                der(
                    0xa1,
                    &sequence(&[oid(LOG_ENTRY), set(vec![octets(&entry)])]),
                )
            },
        );
        let signed_data = sequence(&[
            integer(1),
            set(vec![sha256_algorithm()]),
            sequence(&[oid(DATA)]),
            der(0xa0, &certificate),
            set(vec![signer]),
        ]);
        let message = sequence(&[oid(SIGNED_DATA), der(0xa0, &signed_data)]);
        format!(
            "{payload}-----BEGIN SIGNED MESSAGE-----\n{}-----END SIGNED MESSAGE-----\n",
            wrapped(&message)
        )
        .into_bytes()
    }

    /// The signed certificate timestamp extension (RFC 6962) for the
    /// certificate whose body is `body` without it.
    fn certificate_timestamp(&self, body: &[u8]) -> Vec<u8> {
        let short = |bytes: &[u8]| {
            let length = u16::try_from(bytes.len()).expect("short value");
            [&length.to_be_bytes()[..], bytes].concat()
        };
        let time = u64::try_from(SIGNED_AT * 1000).expect("positive time");
        let time = time.to_be_bytes();
        let length = u32::try_from(body.len()).expect("short body").to_be_bytes();
        let signed = [
            &[0, 0][..],
            &time,
            &[0, 1],
            &self.authority.key.id(),
            &length[1..],
            body,
            &[0, 0],
        ]
        .concat();
        let signature = short(&self.certificate_log.sign(&signed));
        let timestamp = [
            &[0][..],
            &self.certificate_log.id(),
            &time,
            &[0, 0, 4, 3],
            &signature,
        ]
        .concat();
        let list = short(&short(&timestamp));
        extension("1.3.6.1.4.1.11129.2.4.2", false, &octets(&list))
    }

    /// The entry of a one-entry log for a signature over `artifact`.
    fn log_entry(&self, artifact: &[u8], signature: &[u8], certificate: &[u8]) -> Vec<u8> {
        let certificate = format!(
            "-----BEGIN CERTIFICATE-----\n{}-----END CERTIFICATE-----\n",
            wrapped(certificate)
        );
        let body = json!({
            "apiVersion": "0.0.1",
            "kind": "hashedrekord",
            "spec": {
                "data": { "hash": { "algorithm": "sha256", "value": sha256(artifact) } },
                "signature": {
                    "content": STANDARD.encode(signature),
                    "publicKey": { "content": STANDARD.encode(certificate) }
                }
            }
        })
        .to_string();
        let root = Sha256::digest([&[0][..], body.as_bytes()].concat());
        let note = format!("log.example\n1\n{}\n", STANDARD.encode(root));
        let log_id = self.log.id();
        let note_signature = [&log_id[..4], &self.log.sign(note.as_bytes())].concat();
        let checkpoint = format!(
            "{note}\n\u{2014} log.example {}\n",
            STANDARD.encode(note_signature)
        );
        let hexadecimal = Sha256::digest(self.log.public());
        let promise = self.log.sign(
            format!(
                "{{\"body\":\"{}\",\"integratedTime\":{SIGNED_AT},\"logID\":\"{hexadecimal:x}\",\
                 \"logIndex\":0}}",
                STANDARD.encode(&body)
            )
            .as_bytes(),
        );
        let time = u64::try_from(SIGNED_AT).expect("positive time");
        [
            field(2, &field(1, &log_id)),
            field(3, &[field(1, b"hashedrekord"), field(2, b"0.0.1")].concat()),
            [vec![4 << 3], varint(time)].concat(),
            field(5, &field(1, &promise)),
            field(
                6,
                &[
                    field(2, &root),
                    vec![3 << 3, 1],
                    field(5, checkpoint.as_bytes()),
                ]
                .concat(),
            ),
            field(7, body.as_bytes()),
        ]
        .concat()
    }
}

/// Base64 in lines of 64 characters.
fn wrapped(bytes: &[u8]) -> String {
    let mut lines = String::new();
    for (position, character) in STANDARD.encode(bytes).chars().enumerate() {
        if position > 0 && position % 64 == 0 {
            lines.push('\n');
        }
        lines.push(character);
    }
    lines.push('\n');
    lines
}

/// A Git repository written without running Git.
pub struct Repository {
    pub path: PathBuf,
    repository: git2::Repository,
}

impl Repository {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            repository: git2::Repository::init(path).expect("fixture repository"),
        }
    }

    /// Adds files on top of `parent` and returns the new commit.
    pub fn commit(&self, parent: Option<&str>, files: &[(&str, &[u8])]) -> String {
        let files: Vec<_> = files
            .iter()
            .map(|(path, bytes)| (*path, *bytes, FileMode::Blob))
            .collect();
        self.commit_edited(parent.as_slice(), &[], &files)
    }

    /// Commits the tree of the first parent without `removed` and then with
    /// `added`. The bytes of a submodule are the id of its commit.
    pub fn commit_edited(
        &self,
        parents: &[&str],
        removed: &[&str],
        added: &[(&str, &[u8], FileMode)],
    ) -> String {
        let git = &self.repository;
        let parents: Vec<_> = parents
            .iter()
            .map(|id| git.find_commit(id_of(id)).expect("fixture parent"))
            .collect();
        let base = parents.first().map_or_else(
            || {
                let empty = git.treebuilder(None).and_then(|builder| builder.write());
                git.find_tree(empty.expect("empty tree"))
                    .expect("empty tree")
            },
            |parent| parent.tree().expect("parent tree"),
        );
        let mut update = TreeUpdateBuilder::new();
        for path in removed {
            update.remove(*path);
        }
        let base = update.create_updated(git, &base).expect("fixture tree");
        let base = git.find_tree(base).expect("fixture tree");
        let mut update = TreeUpdateBuilder::new();
        for (path, bytes, mode) in added {
            let id = if *mode == FileMode::Commit {
                id_of(std::str::from_utf8(bytes).expect("commit id is text"))
            } else {
                git.blob(bytes).expect("fixture blob")
            };
            update.upsert(*path, id, *mode);
        }
        let tree = update.create_updated(git, &base).expect("fixture tree");
        let tree = git.find_tree(tree).expect("fixture tree");
        let author = author();
        let parents: Vec<_> = parents.iter().collect();
        git.commit(None, &author, &author, "fixture\n", &tree, &parents)
            .expect("fixture commit")
            .to_string()
    }

    pub fn tree_of(&self, commit: &str) -> String {
        let commit = self.repository.find_commit(id_of(commit));
        commit.expect("fixture commit").tree_id().to_string()
    }

    pub fn commit_bytes(&self, commit: &str) -> Vec<u8> {
        let database = self.repository.odb().expect("object database");
        let object = database.read(id_of(commit)).expect("fixture commit");
        object.data().to_vec()
    }

    /// Writes a tag object as it is and points the tag at it.
    pub fn tag(&self, name: &str, object: &[u8]) {
        let database = self.repository.odb().expect("object database");
        let id = database.write(ObjectType::Tag, object).expect("tag object");
        self.point(name, &id.to_string());
    }

    /// Points the tag `name` at the object that the tag `existing` names.
    pub fn alias(&self, name: &str, existing: &str) {
        let existing = format!("refs/tags/{existing}");
        let id = self.repository.refname_to_id(&existing);
        self.point(name, &id.expect("existing tag").to_string());
    }

    /// Replaces an object with another through a replace ref.
    pub fn replace(&self, id: &str, replacement: &str) {
        let name = format!("refs/replace/{id}");
        let replacement = id_of(replacement);
        self.repository
            .reference(&name, replacement, true, "fixture")
            .expect("fixture replacement");
    }

    /// Declares that the history ends at `commit`.
    pub fn make_shallow(&self, commit: &str) {
        std::fs::write(
            self.repository.path().join("shallow"),
            format!("{commit}\n"),
        )
        .expect("shallow file");
    }

    /// Points a tag at any object.
    pub fn point(&self, name: &str, id: &str) {
        self.repository
            .reference(&format!("refs/tags/{name}"), id_of(id), true, "fixture")
            .expect("fixture tag");
    }

    pub fn note(&self, notes_ref: &str, commit: &str, note: &[u8]) {
        let author = author();
        let note = std::str::from_utf8(note).expect("note is text");
        self.repository
            .note(&author, &author, Some(notes_ref), id_of(commit), note, true)
            .expect("fixture note");
    }

    /// Makes the note of `commit` the only one of `notes_ref`, stored at `path`.
    pub fn move_note(&self, notes_ref: &str, commit: &str, path: &str) {
        let git = &self.repository;
        let note = git.find_note(Some(notes_ref), id_of(commit));
        let note = note.expect("fixture note").id();
        let bytes = git.find_blob(note).expect("note content");
        let notes = self.commit(None, &[(path, bytes.content())]);
        git.reference(notes_ref, id_of(&notes), true, "fixture")
            .expect("notes ref");
    }
}

fn id_of(id: &str) -> Oid {
    Oid::from_str(id).expect("object id")
}

fn author() -> git2::Signature<'static> {
    git2::Signature::new(
        "Fixture",
        "fixture@example.invalid",
        &git2::Time::new(SIGNED_AT, 0),
    )
    .expect("fixture author")
}

/// The unsigned text of an approval tag on `commit`.
pub fn tag_payload(name: &str, commit: &str, record_id: &str, record_digest: &str) -> String {
    format!(
        "object {commit}\ntype commit\ntag {name}\n\
         tagger Fixture <fixture@example.invalid> {SIGNED_AT} +0000\n\n\
         Approve the record\n\nApproved-Record-Id: {record_id}\n\
         Approved-Record-Digest: {record_digest}\nSigned-off-meaning: reviewed\n"
    )
}

/// The object id Git gives a blob.
pub fn blob_id(bytes: &[u8]) -> String {
    Oid::hash_object(ObjectType::Blob, bytes)
        .expect("blob id")
        .to_string()
}
