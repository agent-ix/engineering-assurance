// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The files of a release, under their release names, with their checksums.

use std::{fmt::Write as _, fs, path::Path};

use sha2::{Digest, Sha256};

/// The platform of a build and what its release names end with.
const PLATFORMS: [(&str, &str, &str); 5] = [
    ("ubuntu-24.04", "", ""),
    ("ubuntu-24.04-arm", "-linux-arm64", ""),
    ("macos-15", "-macos-arm64", ""),
    ("macos-15-intel", "-macos-x86_64", ""),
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

/// The names of the self-test files of this release: the runner archive, the
/// run record and the evidence kit (FR-122-AC-6).
pub fn selftest_files() -> [String; 3] {
    let stem = |kind: &str| {
        format!(
            "engineering-assurance-{kind}-v{}-x86_64-unknown-linux-gnu",
            env!("CARGO_PKG_VERSION")
        )
    };
    [
        format!("{}.tar.gz", stem("selftest-runner")),
        format!("{}.json", stem("selftest-record")),
        format!("{}.md", stem("evidence-kit")),
    ]
}

/// Copies every program from `artifacts/<artifact>-<platform>/`, and every
/// self-test file from `artifacts/selftest-kit/`, to `output` under its release
/// name and writes `SHA256SUMS`.
///
/// Reads all files before it writes, so a missing one leaves no output.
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
    for name in selftest_files() {
        let source = format!("selftest-kit/{name}");
        let bytes =
            fs::read(artifacts.join(&source)).map_err(|error| format!("{source}: {error}"))?;
        assets.push((name, bytes));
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
