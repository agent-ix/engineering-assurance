// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The programs of a release, under their release names, with their checksums.

use std::{fmt::Write as _, fs, path::Path};

use sha2::{Digest, Sha256};

/// The platform of a build and what its release names end with.
const PLATFORMS: [(&str, &str, &str); 3] = [
    ("ubuntu-24.04", "", ""),
    ("macos-15", "-macos-arm64", ""),
    ("windows-2025", "-windows-x86_64", ".exe"),
];

/// The workflow artifact of each program and the program's name.
const PROGRAMS: [(&str, &str); 2] = [
    ("offline-verifier", "engineering-assurance"),
    (
        "production-controls",
        "engineering-assurance-production-controls",
    ),
];

/// Copies every program from `artifacts/<artifact>-<platform>/` to `output`
/// under its release name and writes `SHA256SUMS`.
///
/// Reads all programs before it writes, so a missing one leaves no output.
pub fn package(artifacts: &Path, output: &Path) -> Result<(), String> {
    let mut assets = Vec::new();
    for (artifact, program) in PROGRAMS {
        for (platform, system, extension) in PLATFORMS {
            let source = format!("{artifact}-{platform}/{program}{extension}");
            let bytes =
                fs::read(artifacts.join(&source)).map_err(|error| format!("{source}: {error}"))?;
            assets.push((format!("{program}{system}{extension}"), bytes));
        }
    }
    fs::create_dir_all(output).map_err(|error| format!("{}: {error}", output.display()))?;
    let write = |name: &str, bytes: &[u8]| {
        fs::write(output.join(name), bytes).map_err(|error| format!("{name}: {error}"))
    };
    let mut sums = String::new();
    for (name, bytes) in assets {
        write(&name, &bytes)?;
        writeln!(sums, "{:x}  {name}", Sha256::digest(&bytes))
            .map_err(|error| format!("{name}: {error}"))?;
    }
    write("SHA256SUMS", sums.as_bytes())
}
