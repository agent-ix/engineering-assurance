// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Tags that carry a real second signature (FR-098), written by hand so that a
//! test can change any byte between the two signatures. Keys are fictional
//! software keys generated in the test; no agent or askpass program is reached.

#![allow(dead_code, reason = "each test binary uses its own part")]

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use engineering_assurance::second_signature::{
    SECOND_SIGNATURE_NAMESPACE, append_carrier, carrier_value, tag_payload,
};

/// The composite post-quantum key type, which OpenSSH 10.4 added.
pub const COMPOSITE_KEY_TYPE: &str = "mldsa44-ed25519";

/// Runs `program` with no agent, no askpass and no user git configuration.
fn run(program: &str, directory: &Path, arguments: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("SSH_AUTH_SOCK")
        .env_remove("SSH_ASKPASS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input)
        .expect("input");
    let output = child.wait_with_output().expect("output");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    output.stdout
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).expect("utf-8")
}

/// Generates the key `directory/name` of `key_type` with no passphrase. For the
/// composite type the `ssh-keygen` on `PATH` must implement it.
pub fn generate(directory: &Path, name: &str, key_type: &str) {
    run(
        "ssh-keygen",
        directory,
        &["-q", "-t", key_type, "-N", "", "-C", name, "-f", name],
        b"",
    );
}

/// The allowed-signers line a signer tool publishes: the principal, the
/// namespaces the key may sign in, then the key type and key, with no comment.
pub fn signer_line(principal: &str, directory: &Path, name: &str) -> String {
    let public = fs::read_to_string(directory.join(format!("{name}.pub"))).expect("public key");
    let mut fields = public.split_whitespace();
    let (key_type, key) = fields.next().zip(fields.next()).expect("type and key");
    format!("{principal} namespaces=\"git,{SECOND_SIGNATURE_NAMESPACE}\" {key_type} {key}\n")
}

/// An armored signature of `payload` by the key file `key` in `namespace`.
fn sign(key: &Path, namespace: &str, payload: &str) -> String {
    let directory = tempfile::tempdir().expect("signing directory");
    text(run(
        "ssh-keygen",
        directory.path(),
        &[
            "-Y",
            "sign",
            "-n",
            namespace,
            "-f",
            key.to_str().expect("utf-8"),
        ],
        payload.as_bytes(),
    ))
}

/// The carrier value of a second signature of `signed` by `key`.
pub fn second_value(key: &Path, signed: &str) -> String {
    carrier_value(&sign(key, SECOND_SIGNATURE_NAMESPACE, signed)).expect("carrier value")
}

/// The payload git would write for a tag `name` of `revision` made now by a
/// fictional tagger, with `message` (which ends in LF) as it stands.
pub fn payload(repository: &Path, name: &str, revision: &str, message: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    payload_at(repository, name, revision, message, now)
}

/// As [`payload`], with the tagger date `seconds`.
fn payload_at(
    repository: &Path,
    name: &str,
    revision: &str,
    message: &str,
    seconds: u64,
) -> String {
    let target = text(run("git", repository, &["rev-parse", revision], b""));
    let tagger = format!("Fixture <tagger@example.invalid> {seconds} +0000");
    tag_payload(target.trim(), "commit", name, &tagger, message).expect("payload")
}

/// `payload` with the carrier of `value` as its last line.
pub fn carried(payload: &str, value: &str) -> String {
    append_carrier(payload, value).expect("carrier")
}

/// Signs `payload` as git signs a tag, with `key`, and points
/// `refs/tags/<name>` at the object.
pub fn write_tag(repository: &Path, name: &str, key: &Path, payload: &str) {
    let object = format!("{payload}{}", sign(key, "git", payload));
    let id = text(run(
        "git",
        repository,
        &["hash-object", "-t", "tag", "-w", "--stdin"],
        object.as_bytes(),
    ));
    run(
        "git",
        repository,
        &["update-ref", &format!("refs/tags/{name}"), id.trim()],
        b"",
    );
}

/// A tag of `HEAD` signed by `tag_key` whose carrier is `second_key`'s
/// signature of the rest of the payload.
pub fn dual_tag(repository: &Path, name: &str, tag_key: &Path, second_key: &Path, message: &str) {
    let signed = payload(repository, name, "HEAD", message);
    let value = second_value(second_key, &signed);
    write_tag(repository, name, tag_key, &carried(&signed, &value));
}

/// A tag `name` of `revision` with the tagger date `seconds`, signed by the
/// first key, whose carrier is the second key's signature.
pub fn dual_tag_at(
    repository: &Path,
    (name, revision): (&str, &str),
    (tag_key, second_key): (&Path, &Path),
    message: &str,
    seconds: u64,
) {
    let signed = payload_at(repository, name, revision, message, seconds);
    let value = second_value(second_key, &signed);
    write_tag(repository, name, tag_key, &carried(&signed, &value));
}

/// As [`signer_line`], with the option `limit` when it is not empty.
pub fn limited_line(principal: &str, directory: &Path, name: &str, limit: &str) -> String {
    let line = signer_line(principal, directory, name);
    if limit.is_empty() {
        return line;
    }
    line.replacen(" namespaces=", &format!(" {limit},namespaces="), 1)
}
