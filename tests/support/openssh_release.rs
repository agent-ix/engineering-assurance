// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The steps by which a workflow authenticates the OpenSSH release it builds.

/// Panics unless `script` trusts only the pinned release key and checks the
/// archive against it before unpacking it.
pub fn assert_openssh_release_is_authenticated(script: &str) {
    let mut script = script;
    for required in [
        "export GNUPGHOME=\"$openssh_root/gnupg\"",
        "gpg --no-options --batch --import RELEASE_KEY.asc",
        "gpg --no-options --batch --export '7168B983815A5EEF59A4ADFD2A3F414E736060BA!' > \"$openssh_root/pinned-release.gpg\"",
        "test -s \"$openssh_root/pinned-release.gpg\"",
        "gpgv --keyring \"$openssh_root/pinned-release.gpg\" openssh-10.6p2.tar.gz.asc openssh-10.6p2.tar.gz",
        "tar -xzf openssh-10.6p2.tar.gz",
        "OpenSSH_10.6p2",
        "$GITHUB_PATH",
    ] {
        let (_, remainder) = script
            .split_once(required)
            .unwrap_or_else(|| panic!("OpenSSH install script omits or misorders {required}"));
        script = remainder;
    }
}
