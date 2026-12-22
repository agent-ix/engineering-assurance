// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A `gitsign` stand-in that reads the header fields of a tag object, writes
//! them again in the standard form and checks the signature of that text. The
//! `signed-payload` file beside the executable stands for the signature. Each
//! line is trimmed, the last value of a field is used, and an object id is cut
//! to 20 bytes.

use std::{env, fs, process::Command, process::ExitCode};

const SIGNATURE: &str = "-----BEGIN SIGNED MESSAGE-----";

fn main() -> ExitCode {
    let exe = env::current_exe().expect("stand-in executable");
    let signed = fs::read_to_string(exe.with_file_name("signed-payload")).expect("signed payload");
    let output = Command::new("git")
        .args(["cat-file", "tag", "refs/tags/verified"])
        .output()
        .expect("read the tag");
    let object = String::from_utf8(output.stdout).expect("UTF-8 tag");
    if encoded_again(&object) == signed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn encoded_again(object: &str) -> String {
    let [mut target, mut kind, mut tag, mut tagger] = [""; 4];
    let mut rest = object;
    while let Some((line, after)) = rest.split_once('\n') {
        rest = after;
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        let (field, value) = line.split_once(' ').unwrap_or((line, ""));
        match field {
            "object" => target = value.get(..40).unwrap_or(value),
            "type" => kind = value,
            "tag" => tag = value,
            "tagger" => tagger = value,
            _ => {}
        }
    }
    let message = rest.rfind(SIGNATURE).map_or(rest, |at| &rest[..at]);
    format!("object {target}\ntype {kind}\ntag {tag}\ntagger {tagger}\n\n{message}")
}
