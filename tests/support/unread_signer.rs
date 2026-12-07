// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A trusted allowed-signers entry no `ssh-keygen` reads (FR-036), standing in
//! for a key type the selected tool does not implement.

use std::{fs, path::Path};

/// A fictional principal with a key of a fictional type.
pub const UNREAD_ENTRY: &str =
    "ghost@example.invalid ssh-fictional@example.invalid AAAAC2ZpY3Rpb25hbA==\n";

/// Appends [`UNREAD_ENTRY`] to the allowed-signers file.
pub fn add_unread_entry(allowed_signers: &Path) {
    let mut entries = fs::read_to_string(allowed_signers).expect("allowed signers");
    entries.push_str(UNREAD_ENTRY);
    fs::write(allowed_signers, entries).expect("allowed signers with an unread entry");
}
