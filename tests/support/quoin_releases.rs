// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The published Quoin releases the real-tool tests run. `make quoin-releases`
//! installs them, and `EA_TEST_QUOIN_RELEASES` names their directory. A test
//! fails, never skips, when a release is absent.

use std::{path::PathBuf, process::Command};

/// The last release with `anomaly report`, `dossier assurance-report` and `events`.
pub const WITH_COMMANDS: &str = "0.46.0";
/// A later release, without them.
pub const WITHOUT_COMMANDS: &str = "0.51.0";

/// The `quoin` that npm installed for `version`, checked to report it.
pub fn quoin(version: &str) -> PathBuf {
    let releases = PathBuf::from(
        std::env::var_os("EA_TEST_QUOIN_RELEASES").expect("EA_TEST_QUOIN_RELEASES must be set"),
    );
    assert!(
        releases.is_absolute(),
        "EA_TEST_QUOIN_RELEASES must be an absolute path"
    );
    let quoin = releases.join(version).join("node_modules/.bin/quoin");
    let output = Command::new(&quoin)
        .arg("--version")
        .output()
        .unwrap_or_else(|error| panic!("{} must start: {error}", quoin.display()));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        version,
        "{output:?}"
    );
    quoin
}
