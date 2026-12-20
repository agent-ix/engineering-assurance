// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Test executable for EA's OpenSSH process boundaries. No signing operation is
//! implemented and the public-key fingerprints are fictional.

use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};

fn main() -> ExitCode {
    let mut args = env::args();
    let program = args.next().expect("invocation path");
    let path = Path::new(&program);
    match path.file_name().and_then(|name| name.to_str()) {
        Some("ssh-keygen") => {
            fs::write(path.with_file_name("unexpected-path-tool"), "ran").expect("PATH marker");
            return ExitCode::FAILURE;
        }
        Some("reference-transaction") => {
            fs::write(".git/hook-ran", "ran").expect("hook marker");
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let args: Vec<_> = args.collect();
    let has = |arg: &str| args.iter().any(|value| value == arg);
    let value = |flag: &str| {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str())
    };
    let op = value("-Y");
    let ns = value("-n").unwrap_or_default();
    writeln!(
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path.with_file_name("selected.calls"))
            .expect("log"),
        "{op:?} {ns}"
    )
    .expect("call");
    if let Some(kind) = value("-t") {
        if kind.ends_with("-sk") {
            eprintln!("Option \"signet-probe\" is unsupported for FIDO authenticator enrollment");
        } else {
            eprintln!("Saving key \"fixture\" failed: No such file or directory");
        }
        return ExitCode::FAILURE;
    }
    let Some(signature) = value("-s").and_then(|name| fs::read_to_string(name).ok()) else {
        return ExitCode::FAILURE;
    };
    if op == Some("find-principals") {
        println!("fixture@example.test");
        return ExitCode::SUCCESS;
    }
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes).expect("payload");
    let payload = String::from_utf8(bytes).expect("UTF-8 fixture tag");
    if !payload.contains("Signed-off-meaning: Überprüfung") {
        return ExitCode::FAILURE;
    }
    let (armored_body, kind, letter, flags, namespace) = match signature.lines().nth(1) {
        Some("AAAA") => ("AAAA", "ED25519-SK", "A", "01", "git"),
        Some("BBBB") => (
            "BBBB",
            "MLDSA44-ED25519",
            "E",
            "00",
            "engineering-assurance-second-signature",
        ),
        Some("CCCC") => ("CCCC", "ED25519-SK", "C", "01", "git"),
        Some("DDDD") => ("DDDD", "ED25519-SK", "A", "05", "git"),
        _ => return ExitCode::FAILURE,
    };
    if ns != namespace || (armored_body == "BBBB" && payload.contains("Second-Signature:")) {
        return ExitCode::FAILURE;
    }
    if has("-vv") {
        eprintln!("debug2: sig_verify: signature details: counter = 3, flags = 0x{flags}");
    }
    if op == Some("verify") {
        let principal = value("-I").expect("principal");
        if principal != "fixture@example.test" {
            return ExitCode::FAILURE;
        }
        println!(
            "Good \"{ns}\" signature for {principal} with {kind} key SHA256:{}",
            letter.repeat(43)
        );
    }
    ExitCode::SUCCESS
}
