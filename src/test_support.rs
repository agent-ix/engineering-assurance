// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Stand-ins shared by the binary's host-adapter unit tests.

use std::{
    fmt::Write as _,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use serde_json::Value;

/// A `gh` that answers `api <endpoint> [...]` from fixed responses and fails
/// for any other call.
pub(crate) fn fake_gh(directory: &Path, responses: &[(&str, Value)]) -> PathBuf {
    let mut script = String::from("#!/bin/sh\n[ \"$1\" = api ] || exit 2\ncase \"$2\" in\n");
    for (index, (endpoint, response)) in responses.iter().enumerate() {
        let path = directory.join(format!("gh-response-{index}.json"));
        fs::write(&path, response.to_string()).expect("fixture response");
        writeln!(script, "'{endpoint}') cat '{}' ;;", path.display()).expect("script line");
    }
    script.push_str("*) exit 1 ;;\nesac\n");
    let executable = directory.join("fake-gh");
    let staged = directory.join("fake-gh.staged");
    fs::write(&staged, script).expect("fake gh");
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).expect("executable");
    fs::rename(&staged, &executable).expect("install fake gh");
    executable
}
