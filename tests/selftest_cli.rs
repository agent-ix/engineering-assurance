// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! `selftest` with small scripts as runner files (FR-118): the choice of the
//! runners, the refusals, the statuses and the run record.
//!
//! The scripts stand in for the shipped test executables, which
//! `approval_verify_command` runs through the command itself.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs, io,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "../build_selftest.rs"]
mod build_selftest;
#[path = "../examples/package_selftest_runner/needs.rs"]
mod needs;
#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use build_selftest::{ListedTest, listed_tests};
use needs::Needs;

const PROGRAM: &str = env!("CARGO_BIN_EXE_engineering-assurance");
const VERSION: &str = env!("CARGO_PKG_VERSION");
const TARGET: &str = "x86_64-unknown-linux-gnu";

/// A script case: a shipped test and what its runner does for it.
type Behaviour<'a> = (&'a str, &'a str);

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

fn write_executable(path: &Path, text: &str) {
    fs::write(path, text).expect("script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("mode");
}

/// A customer's machine: a cache folder, a working folder outside any
/// repository, and `git` and `ssh-keygen` that record that they were started.
struct Machine {
    root: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        let machine = Self {
            root: tempfile::tempdir().expect("folder"),
        };
        for folder in ["cache", "work", "tools", "home"] {
            fs::create_dir(machine.at(folder)).expect("folder");
        }
        for tool in ["git", "ssh-keygen"] {
            write_executable(
                &machine.at("tools").join(tool),
                &format!(
                    "#!/bin/sh\n: > '{}'\necho '{tool} version 9.9-fixture'\n",
                    machine.at("tool-started").display()
                ),
            );
        }
        machine
    }

    fn at(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn runners(&self) -> PathBuf {
        self.at("cache/engineering-assurance/selftest")
            .join(format!("v{VERSION}"))
            .join(TARGET)
    }

    /// Installs one script per shipped target. It passes every test, except
    /// where `behaviours` gives other shell commands for one.
    fn install(&self, behaviours: &[Behaviour]) {
        let tests = shipped();
        fs::create_dir_all(self.runners()).expect("runner folder");
        let mut script = format!(
            "#!/bin/sh\nif [ \"$1\" = --list ]; then\n  printf '%s: test\\n' {}\n  exit 0\nfi\n\
             echo \"$2\" >> '{}'\ncase \"$2\" in\n",
            ids(&tests).join(" "),
            self.at("tests-started").display()
        );
        for (test, commands) in behaviours {
            writeln!(script, "{test}) {commands} ;;").expect("script");
        }
        script.push_str("*) echo \"test $2 ... ok\" ;;\nesac\n");
        for target in tests
            .iter()
            .map(|test| &test.target)
            .collect::<BTreeSet<_>>()
        {
            write_executable(&self.runners().join(target), &script);
        }
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .arg("selftest")
            .args(arguments)
            .current_dir(self.at("work"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.at("tools").display()),
            )
            .env("HOME", self.at("home"))
            .env_remove("XDG_CACHE_HOME")
            .env("EA_SELFTEST_CACHE_DIR", self.at("cache"));
        command
    }

    /// `selftest --run` with these further arguments and a record in a file.
    fn run(&self, arguments: &[&str]) -> (Output, Value) {
        let record = self.at("record.json");
        let output = self
            .command(&["--run", "--out"])
            .arg(&record)
            .args(arguments)
            .output()
            .expect("the program starts");
        let bytes = fs::read(&record).unwrap_or_else(|error| panic!("{error}: {output:?}"));
        (output, serde_json::from_slice(&bytes).expect("record"))
    }

    /// The tests that a runner started, in order.
    fn started(&self) -> Vec<String> {
        fs::read_to_string(self.at("tests-started"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The run is refused with `code`, starts no test and leaves no record.
    #[track_caller]
    fn assert_refused(&self, command: &mut Command, code: &str) -> String {
        let record = self.at("record.json");
        let output = command.output().expect("the program starts");
        temporary_folder::assert_machine_error(&output, code);
        assert_eq!(self.started(), Vec::<String>::new());
        assert!(!record.exists(), "a refused run left a record");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["capability"], "selftest");
        error["message"].as_str().expect("message").to_owned()
    }

    fn run_command(&self) -> Command {
        let mut command = self.command(&["--run", "--out"]);
        command.arg(self.at("record.json"));
        command
    }
}

fn result<'a>(record: &'a Value, id: &str) -> &'a Value {
    record["results"]
        .as_array()
        .expect("results")
        .iter()
        .find(|result| result["id"] == id)
        .unwrap_or_else(|| panic!("no result of {id}: {record}"))
}

/// One way of making an installed runner unusable.
type Change = fn(&Path);

#[test]
#[trace("FR-118-AC-1")]
fn the_list_needs_no_runner_and_has_the_order_of_the_file() {
    let machine = Machine::new();
    let output = machine.command(&["--list"]).output().expect("list");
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

#[test]
#[trace("FR-118-AC-4", "FR-118-AC-13", "FR-118-AC-14", "FR-118-AC-15")]
fn a_full_run_records_each_test_and_exactly_the_specified_members() {
    let machine = Machine::new();
    machine.install(&[]);
    let (output, record) = machine.run(&[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");

    let members = record.as_object().expect("record").keys();
    assert_eq!(
        members.map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "schemaVersion",
            "tool",
            "toolVersion",
            "os",
            "architecture",
            "suite",
            "timestamp",
            "results",
            "expectedTests",
            "retainedLocation",
            "validationInputs",
            "anomalySet",
        ])
    );
    let version = Command::new(PROGRAM).arg("--version").output();
    let version = String::from_utf8(version.expect("version").stdout).expect("utf-8");
    assert_eq!(record["schemaVersion"], 1);
    assert_eq!(record["tool"], "engineering-assurance");
    assert_eq!(record["toolVersion"], version.trim_end());
    assert_eq!(record["os"], "linux");
    assert_eq!(record["architecture"], "x86_64");
    assert_eq!(record["suite"], "SELFTEST");
    assert_eq!(record["retainedLocation"], "record.json");

    let tests = shipped();
    assert_eq!(record["expectedTests"], json!(ids(&tests)));
    let expected = tests
        .iter()
        .map(|test| {
            json!({
                "id": test.id,
                "status": "pass",
                "criteria": test.criteria,
                "detail": "",
                "stderr": "",
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(record["results"], json!(expected));

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (set, folder) in [
        (&record["validationInputs"], "spec/validation"),
        (&record["anomalySet"], "spec/anomalies"),
    ] {
        assert_eq!(set["provided"], true, "{folder}");
        let stated = set["documents"]
            .as_array()
            .expect("documents")
            .iter()
            .map(|document| {
                let path = document["path"].as_str().expect("path");
                let raw = fs::read_to_string(root.join(folder).join(path)).expect("document");
                assert_eq!(document["raw"], raw, "{path}");
                path.to_owned()
            })
            .collect::<BTreeSet<_>>();
        let present = fs::read_dir(root.join(folder))
            .expect("folder")
            .map(|entry| entry.expect("entry").file_name().into_string())
            .collect::<Result<BTreeSet<_>, _>>()
            .expect("utf-8 names");
        assert_eq!(stated, present, "{folder}");
    }
    assert_eq!(
        record["anomalySet"]["producerVersion"],
        record["toolVersion"]
    );
}

#[test]
#[trace("FR-118-AC-5")]
fn only_a_clean_exit_with_exactly_this_test_reported_ok_is_a_pass() {
    let tests = shipped();
    let id = tests
        .iter()
        .find(|test| test.programs == ["git", "ssh-keygen"])
        .map(|test| test.id.as_str())
        .expect("a test that needs both programs");
    for (commands, status, detail) in [
        (
            "echo \"test $2 ... FAILED\"; echo 'assertion: left right'; exit 101",
            "fail",
            "assertion: left right",
        ),
        ("kill -9 $$", "error", "signal"),
        ("exit 0", "error", "did not report"),
        ("echo \"test $2 ... ignored\"", "error", "did not report"),
        ("echo 'test another ... ok'", "error", "did not report"),
        (
            "echo \"test $2 ... ok\"; echo 'test another ... ok'",
            "error",
            "did not report",
        ),
        ("echo \"test $2 ... ok\"; exit 3", "error", "exit status: 3"),
        (
            "echo \"test $2 ... ok\"; head -c 9000000 /dev/zero",
            "error",
            "more than 8388608 bytes",
        ),
    ] {
        let machine = Machine::new();
        machine.install(&[(id, commands)]);
        let (output, record) = machine.run(&[]);
        assert_eq!(output.status.code(), Some(1), "{commands}: {output:?}");
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(message.contains(id), "{message}");
        let failed = result(&record, id);
        assert_eq!(failed["status"], status, "{commands}: {failed}");
        let text = failed["detail"].as_str().expect("detail");
        assert!(text.contains(detail), "{commands}: {text}");
        if status == "fail" {
            for program in ["git: ", "ssh-keygen: "] {
                assert!(text.contains(program), "{text}");
            }
            assert!(text.contains("git version 9.9-fixture"), "{text}");
        }
        assert_eq!(machine.started().len(), tests.len(), "the other tests ran");
        for other in ids(&tests).into_iter().filter(|other| *other != id) {
            assert_eq!(result(&record, other)["status"], "pass");
        }
    }
}

#[test]
#[trace("FR-118-AC-6", "FR-118-AC-14")]
fn selected_tests_run_once_in_list_order_and_an_unknown_one_stops_the_run() {
    let machine = Machine::new();
    machine.install(&[]);
    let tests = shipped();
    let all = ids(&tests);
    let (first, last) = (all[0], all[all.len() - 1]);
    let (output, record) = machine.run(&["--case", last, "--case", first, "--case", last]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(machine.started(), [first, last]);
    let results = record["results"].as_array().expect("results");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["id"], first);
    assert_eq!(results[1]["id"], last);
    assert_eq!(record["expectedTests"], json!(all));

    let machine = Machine::new();
    machine.install(&[]);
    let mut command = machine.run_command();
    command.args(["--case", first, "--case", "no_such_test"]);
    let message = machine.assert_refused(&mut command, "selftest_case_unknown");
    assert!(message.contains("no_such_test"), "{message}");
}

#[test]
#[trace("FR-118-AC-8")]
fn a_test_without_its_program_is_not_executed_and_the_others_run() {
    for absent in ["git", "ssh-keygen"] {
        let machine = Machine::new();
        machine.install(&[]);
        fs::remove_file(machine.at("tools").join(absent)).expect("remove the program");
        let output = machine
            .run_command()
            .env("PATH", machine.at("tools"))
            .output()
            .expect("the program starts");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let bytes = fs::read(machine.at("record.json")).expect("record");
        let record: Value = serde_json::from_slice(&bytes).expect("record");
        let mut skipped = 0;
        for test in shipped() {
            let stated = result(&record, &test.id);
            // The folder holds only `git` and `ssh-keygen`, so a fault check
            // also lacks the file tools it names.
            let missing = test
                .programs
                .iter()
                .filter(|program| !machine.at("tools").join(program).exists())
                .collect::<Vec<_>>();
            if missing.is_empty() {
                assert_eq!(stated["status"], "pass", "{stated}");
            } else {
                skipped += usize::from(missing.iter().any(|program| *program == absent));
                assert_eq!(stated["status"], "not-executed", "{stated}");
                let detail = stated["detail"].as_str().expect("detail");
                for program in missing {
                    assert!(detail.contains(program.as_str()), "{detail}");
                }
                assert!(!machine.started().contains(&test.id));
            }
        }
        assert!(skipped > 0, "no shipped test needs {absent}");
    }
}

#[test]
#[trace("FR-118-AC-9", "FR-118-AC-10")]
fn a_missing_runner_is_named_and_not_downloaded() {
    let machine = Machine::new();
    machine.install(&[]);
    // Runners for another version and for another target are not used.
    let installed = machine.runners();
    let version = installed.parent().expect("version folder");
    let cache = version.parent().expect("cache folder");
    fs::rename(&installed, version.join("aarch64-unknown-linux-gnu")).expect("other target");
    fs::create_dir_all(cache.join("v0.0.1")).expect("other version");
    std::os::unix::fs::symlink(
        version.join("aarch64-unknown-linux-gnu"),
        cache.join("v0.0.1").join(TARGET),
    )
    .expect("other version");

    let proxy = TcpListener::bind("127.0.0.1:0").expect("proxy");
    proxy.set_nonblocking(true).expect("nonblocking");
    let address = proxy.local_addr().expect("address").to_string();
    let mut command = machine.run_command();
    for variable in ["http_proxy", "https_proxy", "HTTPS_PROXY", "ALL_PROXY"] {
        command.env(variable, &address);
    }
    let message = machine.assert_refused(&mut command, "selftest_runner_missing");
    let asset = format!("engineering-assurance-selftest-runner-v{VERSION}-{TARGET}.tar.gz");
    assert!(message.contains(&asset), "{message}");
    let folder = installed.display().to_string();
    assert!(message.contains(&folder), "{message}");
    let connection = proxy.accept().expect_err("no connection was made");
    assert_eq!(connection.kind(), io::ErrorKind::WouldBlock);
}

#[test]
#[trace("FR-118-AC-10")]
fn an_unusable_runner_is_refused_before_a_test_starts() {
    let target = shipped()[0].target.clone();
    let changes: [(&str, Change); 5] = [
        ("not executable", |runner| {
            fs::set_permissions(runner, fs::Permissions::from_mode(0o644)).expect("mode");
        }),
        ("a link", |runner| {
            let moved = runner.with_extension("moved");
            fs::rename(runner, &moved).expect("move");
            std::os::unix::fs::symlink(moved, runner).expect("link");
        }),
        ("a folder", |runner| {
            fs::remove_file(runner).expect("remove");
            fs::create_dir(runner).expect("folder");
        }),
        ("cannot list", |runner| {
            write_executable(runner, "#!/bin/sh\nexit 4\n");
        }),
        ("lacks a test", |runner| {
            write_executable(runner, "#!/bin/sh\necho 'another: test'\n");
        }),
    ];
    for (case, change) in changes {
        let machine = Machine::new();
        machine.install(&[]);
        change(&machine.runners().join(&target));
        let message =
            machine.assert_refused(&mut machine.run_command(), "selftest_runner_unusable");
        assert!(message.contains(&target), "{case}: {message}");
    }
}

#[test]
#[trace("FR-118-AC-12", "FR-118-AC-13")]
fn without_a_file_the_record_goes_to_the_nearest_evidence_folder_and_to_the_output() {
    let machine = Machine::new();
    machine.install(&[]);
    machine.assert_refused(
        &mut machine.command(&["--run"]),
        "selftest_destination_missing",
    );
    let work = machine.at("work");
    for folder in ["..", work.to_str().expect("path"), "results/", "results/."] {
        machine.assert_refused(
            &mut machine.command(&["--run", "--out", folder]),
            "selftest_destination_missing",
        );
    }
    assert!(!work.join("results").exists());

    let inner = machine.at("work/project");
    fs::create_dir_all(machine.at("work/spec/evidence")).expect("outer evidence");
    fs::create_dir_all(inner.join("spec/evidence")).expect("inner evidence");
    fs::create_dir_all(inner.join("src/deep")).expect("folder");
    let output = machine
        .command(&["--run"])
        .current_dir(inner.join("src/deep"))
        .output()
        .expect("the program starts");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let record: Value = serde_json::from_slice(&output.stdout).expect("record");
    let location = record["retainedLocation"].as_str().expect("location");
    assert!(
        location.starts_with("spec/evidence/runs/SELFTEST/"),
        "{location}"
    );
    assert_eq!(
        fs::read(inner.join(location)).expect("retained record"),
        output.stdout
    );
    assert!(!machine.at("work/spec/evidence/runs").exists());
    assert!(
        !machine.at("tool-started").exists(),
        "the command itself started Git or ssh-keygen"
    );
}

#[test]
#[trace("FR-118-AC-16")]
fn standard_error_is_recorded_and_decides_nothing() {
    let machine = Machine::new();
    let tests = shipped();
    let (first, second) = (tests[0].id.as_str(), tests[1].id.as_str());
    machine.install(&[
        (first, "printf 'a warning' >&2; echo \"test $2 ... ok\""),
        (
            second,
            "printf 'bad \\377 byte' >&2; echo \"test $2 ... ok\"",
        ),
    ]);
    let (output, record) = machine.run(&["--case", first, "--case", second]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(result(&record, first)["status"], "pass");
    assert_eq!(result(&record, first)["stderr"], "a warning");
    assert_eq!(result(&record, second)["status"], "pass");
    assert_eq!(result(&record, second)["stderr"], "bad \u{fffd} byte");
}

#[test]
#[trace("FR-118-AC-17")]
fn an_unwritable_record_is_an_error_and_is_not_printed() {
    let machine = Machine::new();
    machine.install(&[]);
    let file = machine.at("a-file");
    fs::write(&file, "").expect("file");
    let output = machine
        .command(&["--run", "--out"])
        .arg(file.join("record.json"))
        .output()
        .expect("the program starts");
    temporary_folder::assert_machine_error(&output, "selftest_record_unwritable");
    let printed: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    assert!(printed.get("results").is_none(), "{printed}");
}

#[test]
#[trace("FR-118-AC-19")]
fn a_test_sees_only_the_four_variables_it_needs() {
    let machine = Machine::new();
    let id = shipped()[0].id.clone();
    // The first environment of the script, before the shell adds its own names.
    machine.install(&[(
        &id,
        "tr '\\0' '\\n' < /proc/$$/environ >&2; ls -A \"$HOME\" >&2; echo \"test $2 ... ok\"",
    )]);
    let temporary = machine.at("temporary");
    fs::create_dir(&temporary).expect("folder");
    let output = machine
        .run_command()
        .args(["--case", &id])
        .env(
            "PATH",
            format!("relative:{}::/usr/bin:/bin", machine.at("tools").display()),
        )
        .env("TMPDIR", &temporary)
        .env("GIT_DIR", "/nowhere")
        .env("GIT_CONFIG_COUNT", "1")
        .env("EA_PORTABLE_RELEASE_PHASE", "verify")
        .env("LD_LIBRARY_PATH", "/nowhere")
        .output()
        .expect("the program starts");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let bytes = fs::read(machine.at("record.json")).expect("record");
    let record: Value = serde_json::from_slice(&bytes).expect("record");
    let seen = result(&record, &id)["stderr"].as_str().expect("stderr");
    let variables = seen
        .lines()
        .map(|line| line.split_once('=').expect("HOME is empty"))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        variables.keys().copied().collect::<Vec<_>>(),
        ["EA_SELFTEST_BINARY", "HOME", "PATH", "TMPDIR"]
    );
    let program = fs::canonicalize(PROGRAM).expect("program");
    assert_eq!(Path::new(variables["EA_SELFTEST_BINARY"]), program);
    assert_eq!(
        variables["PATH"],
        format!("{}:/usr/bin:/bin", machine.at("tools").display())
    );
    assert!(Path::new(variables["TMPDIR"]).starts_with(&temporary));
    assert_eq!(
        fs::read_dir(&temporary).expect("folder").count(),
        0,
        "the folder of a test is removed"
    );
}

#[test]
#[trace("FR-118-AC-20")]
fn a_run_without_a_cache_or_temporary_folder_is_refused() {
    let machine = Machine::new();
    machine.install(&[]);
    let mut command = machine.run_command();
    command
        .env_remove("HOME")
        .env_remove("EA_SELFTEST_CACHE_DIR")
        .env("XDG_CACHE_HOME", "");
    machine.assert_refused(&mut command, "selftest_cache_unknown");

    for folder in temporary_folder::unusable(machine.root.path()) {
        let mut command = machine.run_command();
        temporary_folder::set(&mut command, &folder);
        let message = machine.assert_refused(&mut command, "selftest_temporary_folder_unwritable");
        let named = folder.display().to_string();
        assert!(message.contains(&named), "{message}");
    }
}

/// What `readelf --dynamic --version-info` prints for a file with these needs.
/// A library without versions has a `NEEDED` entry and no version entry.
fn version_needs(libraries: &[(&str, &[&str])]) -> Needs {
    let mut text = String::from("Dynamic section at offset 0x1000 contains 3 entries:\n");
    for (library, _) in libraries {
        writeln!(
            text,
            " 0x0000000000000001 (NEEDED)             Shared library: [{library}]"
        )
        .expect("text");
    }
    text.push_str(
        "\nVersion symbols section '.gnu.version' contains 2 entries:\n  000:   0 (*local*)   2 (GLIBC_9.9)\n\n\
         Version needs section '.gnu.version_r' contains 1 entry:\n",
    );
    for (library, versions) in libraries
        .iter()
        .filter(|(_, versions)| !versions.is_empty())
    {
        writeln!(
            text,
            "  000000: Version: 1  File: {library}  Cnt: {}",
            versions.len()
        )
        .expect("text");
        for version in *versions {
            writeln!(text, "  0x0010:   Name: {version}  Flags: none  Version: 5").expect("text");
        }
    }
    Needs::read(&text)
}

#[test]
#[trace("FR-118-AC-21")]
fn a_runner_that_needs_a_newer_system_than_the_program_is_refused() {
    let program = version_needs(&[
        ("libc.so.6", &["GLIBC_2.2.5", "GLIBC_2.39"]),
        ("libgcc_s.so.1", &["GCC_3.0", "GCC_4.2.0"]),
    ]);
    for accepted in [
        version_needs(&[]),
        version_needs(&[("libc.so.6", &["GLIBC_2.34", "GLIBC_2.39"])]),
        version_needs(&[
            ("libc.so.6", &["GLIBC_2.9"]),
            ("libgcc_s.so.1", &["GCC_3.3"]),
        ]),
    ] {
        assert_eq!(accepted.beyond(&program), Vec::<String>::new());
    }
    for (refused, named) in [
        (
            version_needs(&[("libfictional.so.1", &[])]),
            ["libfictional.so.1", "the program"],
        ),
        (
            version_needs(&[("libc.so.6", &["GLIBC_2.34", "GLIBC_2.43"])]),
            ["GLIBC_2.43", "GLIBC_2.39"],
        ),
        (
            version_needs(&[("libgcc_s.so.1", &["GCC_4.3.0"])]),
            ["GCC_4.3.0", "GCC_4.2.0"],
        ),
        (
            version_needs(&[("libz.so.1", &["ZLIB_1.2"])]),
            ["libz.so.1", "the program"],
        ),
        (
            version_needs(&[("libc.so.6", &["GLIBC_ABI_DT_RELR"])]),
            ["GLIBC_ABI_DT_RELR", "the program"],
        ),
    ] {
        let found = refused.beyond(&program).join("\n");
        for name in named {
            assert!(found.contains(name), "{name}: {found}");
        }
    }
}

/// The row of the kit's function table that states `function`'s result.
fn row(function: &str, result: &str) -> String {
    format!("| {function} | {result} |")
}

const FUNCTIONS: [&str; 4] = [
    "Signature verification",
    "Approval verification",
    "Release verification",
    "Self-test",
];

#[test]
#[trace("FR-122-AC-1")]
fn a_run_with_every_test_passing_writes_a_kit_with_each_function_passed() {
    let machine = Machine::new();
    machine.install(&[]);
    let path = machine.at("kit.md");
    let (output, record) = machine.run(&["--kit", path.to_str().expect("utf-8")]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let kit = fs::read_to_string(&path).expect("kit");
    assert!(
        kit.starts_with(&format!(
            "# Engineering Assurance {VERSION} tool evidence kit"
        )),
        "{kit}"
    );
    for function in FUNCTIONS {
        assert!(kit.contains(&row(function, "pass")), "{function}: {kit}");
    }
    for test in ids(&shipped()) {
        assert!(kit.contains(test), "{test} is absent");
    }
    assert!(kit.contains(record["timestamp"].as_str().expect("timestamp")));
    assert!(kit.contains("record.json"));
    assert_eq!(
        ix_cli_kit::evidence_kit::wording_findings(&kit),
        Vec::<String>::new()
    );
}

#[test]
#[trace("FR-122-AC-2")]
fn a_failed_test_marks_only_its_function_as_failed() {
    let machine = Machine::new();
    let test = "tc_251_unsigned_commit_and_tag_are_unsigned";
    let failed = format!("echo 'test {test} ... FAILED'; exit 101");
    machine.install(&[(test, failed.as_str())]);
    let path = machine.at("kit.md");
    let (output, _) = machine.run(&["--kit", path.to_str().expect("utf-8")]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let kit = fs::read_to_string(&path).expect("kit");
    for function in FUNCTIONS {
        let result = if function == "Signature verification" {
            "fail"
        } else {
            "pass"
        };
        assert!(kit.contains(&row(function, result)), "{function}: {kit}");
    }
}

#[test]
#[trace("FR-122-AC-3")]
fn a_kit_path_that_is_taken_refuses_the_run_and_keeps_the_file() {
    let machine = Machine::new();
    machine.install(&[]);
    let kept = machine.at("kit.md");
    fs::write(&kept, "kept").expect("file");
    for path in [kept.clone(), machine.at("record.json")] {
        let mut command = machine.run_command();
        command.arg("--kit").arg(&path);
        machine.assert_refused(&mut command, "selftest_kit_exists");
    }
    assert_eq!(fs::read_to_string(&kept).expect("file"), "kept");
}

#[test]
#[trace("FR-122-AC-4")]
fn a_kit_that_cannot_be_written_is_refused_and_the_record_stays() {
    let machine = Machine::new();
    machine.install(&[]);
    fs::write(machine.at("file"), "").expect("file");
    let mut command = machine.run_command();
    command.arg("--kit").arg(machine.at("file/kit.md"));
    let output = command.output().expect("the program starts");
    temporary_folder::assert_machine_error(&output, "selftest_kit_unwritable");
    assert!(machine.at("record.json").is_file());
}
