// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The first-release guide, followed as written: the shell blocks of the text
//! that call `engineering-assurance` run in an empty home against the built
//! program, up to a signed and verified release (FR-108). git, `ssh-keygen`,
//! `ix-flow` and `jq` are real; Quoin and the snapshot are stand-ins, the
//! signing key is a software key where the guide uses a security key, and
//! nothing is installed.
#![cfg(all(feature = "full", unix))]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use ix_trace_rs::trace;
use serde_json::Value;

const GUIDE: &str = include_str!("../docs/first-signed-release.md");

/// The commands the guide gives, in the order it gives them.
const STEPS: [&str; 6] = [
    "onboard-report",
    "release-setup",
    "release-history",
    "release v1.0.0",
    "release-verify",
    "release-verify",
];

/// The shell blocks of `guide` that start the program.
fn program_blocks(guide: &str) -> Vec<String> {
    let mut blocks = shell_blocks(guide);
    blocks.retain(|block| {
        block
            .lines()
            .any(|line| line.starts_with("engineering-assurance "))
    });
    blocks
}

/// The shell blocks of the second-computer section.
fn second_computer_blocks(guide: &str) -> Vec<String> {
    let (_, section) = guide
        .split_once("## 5. Verify on a second computer")
        .expect("second-computer section");
    let (section, _) = section.split_once("\n## ").expect("next section");
    shell_blocks(section)
}

fn shell_blocks(guide: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut open: Option<String> = None;
    for line in guide.lines() {
        match (&mut open, line) {
            (None, "```sh" | "```bash") => open = Some(String::new()),
            (Some(_), "```") => blocks.extend(open.take()),
            (Some(block), _) => {
                block.push_str(line);
                block.push('\n');
            }
            (None, _) => {}
        }
    }
    blocks
}

struct Walk {
    root: tempfile::TempDir,
}

impl Walk {
    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// Runs `script` with `bash -eu` in the repository, in the empty home,
    /// with the built program first on the path.
    fn shell(&self, script: &str) -> Output {
        self.shell_in("home", "repository", script)
    }

    fn shell_in(&self, home: &str, directory: &str, script: &str) -> Output {
        let program = Path::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        let inherited = std::env::var_os("PATH").expect("PATH");
        let path = std::env::join_paths(
            std::iter::once(program.parent().expect("program directory").to_path_buf())
                .chain(std::env::split_paths(&inherited)),
        )
        .expect("PATH");
        Command::new("bash")
            .args(["-eu", "-c", script])
            .current_dir(self.path(directory))
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.path(home))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // An empty passphrase for the key `release-setup` makes.
            .env("SSH_ASKPASS", "/bin/true")
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("QUOIN_0_46", self.path("quoin"))
            .env("SNAPSHOT", self.path("snapshot.json"))
            .stdin(Stdio::null())
            .output()
            .expect("bash starts")
    }

    fn must(&self, script: &str) -> Output {
        let output = self.shell(script);
        assert!(output.status.success(), "{script}\n{output:?}");
        output
    }
}

#[test]
#[trace("FR-108-AC-15", "FR-108-AC-18", "FR-093-AC-5")]
fn the_commands_of_the_guide_reach_a_verified_signed_release_in_an_empty_home() {
    let blocks = program_blocks(GUIDE);
    let started: Vec<&str> = blocks
        .iter()
        .flat_map(|block| block.lines())
        .filter_map(|line| line.strip_prefix("engineering-assurance "))
        .collect();
    assert_eq!(started.len(), STEPS.len(), "{started:?}");
    for (command, step) in started.iter().zip(STEPS) {
        assert!(command.starts_with(step), "{command}: expected {step}");
    }

    let walk = Walk {
        root: tempfile::tempdir().expect("directory"),
    };
    for directory in ["repository", "home/release-state"] {
        fs::create_dir_all(walk.path(directory)).expect("directory");
    }
    fs::write(walk.path("quoin"), "#!/bin/sh\necho '{\"anomalies\":[]}'\n").expect("stand-in");
    fs::set_permissions(walk.path("quoin"), fs::Permissions::from_mode(0o755)).expect("mode");
    fs::write(walk.path("snapshot.json"), "{}\n").expect("snapshot");
    // The module where the README's `quoin module install` puts it.
    let modules = walk.path("home/.ix/filament/modules");
    fs::create_dir_all(&modules).expect("modules");
    std::os::unix::fs::symlink(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("engineering_assurance"),
        modules.join("engineering-assurance"),
    )
    .expect("module");
    walk.must(
        "git init -q --bare ../service.git && git init -q -b main && \
         git config user.name Owner && git config user.email owner@example.invalid && \
         git remote add origin ../service.git && \
         echo item > item.md && git add item.md && git commit -q -m baseline",
    );

    let checkout = concat!(env!("CARGO_MANIFEST_DIR"), "/engineering_assurance");
    walk.must(&blocks[0].replace(
        "/path/to/engineering-assurance/engineering_assurance",
        checkout,
    ));
    // The guide makes a key on a security key, which a test does not have.
    walk.must(&blocks[1].replace("release-setup", "release-setup --key-type ed25519"));
    let ssh = fs::metadata(walk.path("home/.ssh")).expect("key directory");
    assert_eq!(ssh.permissions().mode() & 0o777, 0o700);
    walk.must("git add .engineering-assurance && git commit -q -m 'trust the release key'");
    walk.must(&blocks[2]);
    walk.must(&blocks[3]);
    walk.must(&blocks[4]);

    let verified = fs::read(walk.path("home/release-state/release-verify.json")).expect("result");
    let verified: Value = serde_json::from_slice(&verified).expect("JSON");
    assert_eq!(verified["status"], "released", "{verified}");

    // A second computer: an empty home, the pushed repository and the signer's
    // public key, delivered outside it.
    let second = second_computer_blocks(GUIDE);
    assert_eq!(second.len(), 3, "{second:?}");
    walk.must("ssh-keygen -q -t ed25519 -N '' -f ../other");
    for (home, key, status) in [
        ("second", "home/.ssh/release.pub", "released"),
        ("stranger", "other.pub", "not_released"),
    ] {
        fs::create_dir_all(walk.path(home).join("release-trust")).expect("directory");
        fs::copy(
            walk.path(key),
            walk.path(home).join("release-trust/release.pub"),
        )
        .expect("delivered public key");
        for block in &second {
            let script = block
                .replace(
                    "<URL of the repository, or the path of release.bundle>",
                    &walk.path("service.git").display().to_string(),
                )
                .replace("<email address of the signer>", "owner@example.invalid");
            let output = walk.shell_in(home, home, &script);
            assert!(output.status.success(), "{script}\n{output:?}");
        }
        let result = walk.path(home).join("release-state/release-verify.json");
        let result: Value =
            serde_json::from_slice(&fs::read(result).expect("result")).expect("JSON");
        assert_eq!(result["status"], status, "{result}");
    }

    // A command the program does not have stops the walk.
    let changed = blocks[1].replace("release-setup", "release-set-up");
    assert!(!walk.shell(&changed).status.success());
}
