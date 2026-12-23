// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The list of the tests that `selftest` ships (FR-118).

use std::{fs, path::Path, process::Command};

use ix_trace_rs::trace;

#[path = "../build_selftest.rs"]
mod build_selftest;

use build_selftest::{ListedTest, listed_tests};

const PROGRAM: &str = env!("CARGO_BIN_EXE_engineering-assurance");

fn shipped() -> Vec<ListedTest> {
    listed_tests(include_str!("../selftest-tests.txt"), |target| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/{target}.rs"));
        fs::read_to_string(path).map_err(|error| error.to_string())
    })
    .expect("the list names tests that exist")
}

fn ids(tests: &[ListedTest]) -> Vec<&str> {
    tests.iter().map(|test| test.id.as_str()).collect()
}

#[test]
#[trace("FR-118-AC-1")]
fn the_list_has_the_order_of_the_file() {
    let output = Command::new(PROGRAM)
        .args(["selftest", "--list"])
        .output()
        .expect("list");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).expect("utf-8"),
        format!("{}\n", ids(&shipped()).join("\n"))
    );
}

#[test]
#[trace("FR-118-AC-2")]
fn the_list_reader_refuses_an_entry_that_is_not_one_traced_test_that_runs() {
    const SOURCE: &str = "use x;\n\n\
        #[test]\n#[trace(\n    \"FR-1-AC-1\",\n    \"FR-1-CON-2\"\n)]\nfn good() {\n}\n\n\
        #[test]\nfn untraced() {\n}\n\n\
        #[test]\n#[ignore = \"slow\"]\n#[trace(\"FR-1-AC-1\")]\nfn ignored() {\n}\n\n\
        #[test]\n#[trace(\"TC-1\")]\nfn no_criterion() {\n}\n\n\
        #[trace(\"FR-1-AC-1\")]\nfn helper() {\n}\n";
    let read = |list: &str| {
        listed_tests(list, |target| {
            (target == "suite")
                .then(|| SOURCE.to_owned())
                .ok_or_else(|| format!("no target {target}"))
        })
    };
    assert_eq!(
        read("# comment\n\nsuite good git ssh-keygen\n"),
        Ok(vec![ListedTest {
            target: "suite".to_owned(),
            id: "good".to_owned(),
            criteria: vec!["FR-1-AC-1".to_owned(), "FR-1-CON-2".to_owned()],
            programs: vec!["git".to_owned(), "ssh-keygen".to_owned()],
        }])
    );
    for (list, named) in [
        ("suite absent", "absent"),
        ("suite helper", "helper"),
        ("suite untraced", "untraced"),
        ("suite ignored", "ignored"),
        ("suite no_criterion", "TC-1"),
        ("suite good\nsuite good git", "good is listed twice"),
        ("other good", "other"),
        ("suite", "\"suite\""),
        ("# only a comment\n", "no entry"),
    ] {
        let error = read(list).expect_err(list);
        assert!(error.contains(named), "{list}: {error}");
    }
}

/// The tests of each verification command that expect an accepted and a refused
/// result.
const VERIFICATIONS: [(&str, &str, &[&str]); 3] = [
    (
        "signature-verify",
        "tc_250_valid_commit_and_tag_are_signed_valid",
        &[
            "tc_251_unsigned_commit_and_tag_are_unsigned",
            "tc_252_unlisted_key_is_untrusted_and_altered_objects_are_bad",
        ],
    ),
    (
        "approval-verify",
        "tc_316_a_bound_signed_tag_with_a_meaning_is_approved",
        &[
            "tc_318_a_digest_differing_by_one_character_is_the_wrong_record",
            "tc_320_a_good_signature_by_an_unlisted_key_is_an_untrusted_signer",
        ],
    ),
    (
        "release-verify",
        "tc_380_a_signed_release_of_the_parent_commit_is_released",
        &[
            "tc_382_a_mapped_signer_who_is_not_the_decision_owner_does_not_release",
            "tc_385_a_tag_edited_after_signing_is_signed_bad",
        ],
    ),
];

#[test]
#[trace("FR-118-AC-3")]
fn each_verification_command_ships_an_accepted_and_a_refused_case() {
    let tests = shipped();
    let shipped = ids(&tests);
    let missing = VERIFICATIONS
        .iter()
        .flat_map(|(command, accepted, refused)| {
            std::iter::once(accepted)
                .chain(refused.iter())
                .map(move |test| (command, test))
        })
        .filter(|(_, test)| !shipped.contains(*test))
        .collect::<Vec<_>>();
    assert!(missing.is_empty(), "not shipped: {missing:?}");
}
