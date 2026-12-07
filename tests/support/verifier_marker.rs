// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A `git` on `PATH` that records that a signature verifier was started.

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
