// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A `git` on `PATH` that records that a signature verifier was started, and the
//! verifier policy fixtures the same test targets share.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// Writes the recording `git` under `root` and returns the `PATH` that selects
/// it and the file that exists once it has started a verification.
pub fn verifier_marker(root: &Path) -> (PathBuf, PathBuf) {
    let bin = root.join("verifier-marker-bin");
    fs::create_dir(&bin).expect("bin");
    let marker = root.join("verifier-started");
    fs::write(
        bin.join("git"),
        format!(
            "#!/bin/sh\ncase \"$*\" in *verify-commit*|*verify-tag*) /usr/bin/touch '{}' ;; esac\nexec /usr/bin/git \"$@\"\n",
            marker.display()
        ),
    )
    .expect("git shim");
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    (
        PathBuf::from(format!("{}:/usr/bin:/bin", bin.display())),
        marker,
    )
}

/// The policy files every command refuses: not the closed format, then not a
/// regular file.
pub fn broken_policies(allowed_signers: &Path, mut refused: impl FnMut()) {
    let mut path = allowed_signers.as_os_str().to_owned();
    path.push(".verifier-policy.json");
    let path = PathBuf::from(path);
    fs::write(&path, b"{}").expect("policy");
    refused();
    fs::remove_file(&path).expect("remove");
    fs::create_dir(&path).expect("directory");
    refused();
    fs::remove_dir(&path).expect("remove");
}

/// Writes, beside `allowed_signers`, a policy whose rule for `kind` demands a
/// tier no `ed25519` signature reaches, and whose default rule accepts it.
pub fn strict_kind_policy(allowed_signers: &Path, kind: &str) {
    strict_kinds_policy(allowed_signers, &[kind]);
}

/// [`strict_kind_policy`] giving each of `kinds` that same demanding rule.
pub fn strict_kinds_policy(allowed_signers: &Path, kinds: &[&str]) {
    let mut path = allowed_signers.as_os_str().to_owned();
    path.push(".verifier-policy.json");
    let rule = |minimum: &str| {
        format!(
            r#"{{"accepted_key_types":["ed25519","ecdsa384_sk"],"minimum_tier":"{minimum}","require_post_quantum":false}}"#
        )
    };
    let kind_rules: Vec<String> = kinds
        .iter()
        .map(|kind| format!(r#"{{"kind":"{kind}","rule":{}}}"#, rule("classical_384")))
        .collect();
    fs::write(
        PathBuf::from(path),
        format!(
            r#"{{"protocol":"engineering-assurance.verifier-policy/v1","default_rule":{},"kind_rules":[{}]}}"#,
            rule("classical_256"),
            kind_rules.join(","),
        ),
    )
    .expect("policy");
}
