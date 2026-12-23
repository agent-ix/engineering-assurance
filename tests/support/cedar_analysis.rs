// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Question-set bundles and the two sets of tools the analysis tests run with.
//! Each test target uses a part of it.

#![allow(dead_code)]

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Value, json};
use tempfile::TempDir;

pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cedar_analysis");

/// Bytes of a policy or schema fixture. Cedar text is kept as `<name>.txt`,
/// because the content-rights policy admits no Cedar suffix.
pub fn fixture(path: &str) -> Vec<u8> {
    let stored = match Path::new(path).extension() {
        Some(suffix) if suffix == "json" => path.to_owned(),
        _ => format!("{path}.txt"),
    };
    fs::read(Path::new(FIXTURES).join(stored)).expect("fixture file")
}

/// The Cedar CLI and cvc5 of one run, with their stated releases.
pub struct Tools {
    pub cedar: PathBuf,
    pub cedar_version: String,
    pub cvc5: PathBuf,
    pub cvc5_version: String,
    /// Holds the stand-ins and their call log.
    directory: Option<TempDir>,
    /// Holds a copy of a tool with other permissions.
    copy: Option<TempDir>,
}

impl Tools {
    /// Stand-ins that replay what the real tools printed.
    pub fn replay() -> Self {
        let directory = tempfile::tempdir().expect("tool directory");
        let install = |name: &str| {
            let path = directory.path().join(name);
            fs::copy(env!("CARGO_BIN_EXE_cedar-replay-fixture"), &path).expect("stand-in");
            path
        };
        Self {
            cedar: install("cedar"),
            cedar_version: "4.14.1".to_owned(),
            cvc5: install("cvc5"),
            cvc5_version: "1.3.1".to_owned(),
            directory: Some(directory),
            copy: None,
        }
    }

    /// Stand-ins in which the version of one tool cannot be established while
    /// every later call would still be answered. Each comes with the name of
    /// that tool and the number of version checks that launch.
    pub fn without_established_version() -> Vec<(Self, &'static str, usize)> {
        let mut cases = Vec::new();
        for name in ["cedar", "cvc5"] {
            let banner = if name == "cedar" {
                "cedar-policy-cli 4.14.1\n"
            } else {
                "This is cvc5 version 1.3.1 [git]\n"
            };
            for fault in [
                json!({"exit": 1, "stdout": banner, "stderr": "broken"}),
                json!({"exit": 0, "stdout": "", "stderr": ""}),
                json!({"exit": 0, "stdout": format!("notice\n{banner}"), "stderr": ""}),
                json!({"exit": 0, "stdout": "cedar-policy-cli \n", "stderr": ""}),
            ] {
                let tools = Self::replay();
                let path = tools.cedar.with_file_name(format!("{name}-version.json"));
                fs::write(path, fault.to_string()).expect("version fault");
                cases.push((tools, name, 2));
            }
            cases.push((Self::replay().with_unreadable(name), name, 1));
        }
        cases
    }

    /// Stand-ins that give `answer` to the one call with the name `call`.
    pub fn with_fault(self, call: &str, answer: &Value) -> Self {
        let path = self.cedar.with_file_name("faults.json");
        fs::write(path, json!({ call: answer }).to_string()).expect("fault");
        self
    }

    /// Replaces one tool by a copy that may be executed but not opened, and
    /// states another release for it.
    pub fn with_unreadable(mut self, name: &str) -> Self {
        let copy = tempfile::tempdir().expect("copy directory");
        let (tool, version) = if name == "cedar" {
            (&mut self.cedar, &mut self.cedar_version)
        } else {
            (&mut self.cvc5, &mut self.cvc5_version)
        };
        let path = copy.path().join(name);
        fs::copy(&*tool, &path).expect("tool copy");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o111)).expect("mode");
        assert!(fs::File::open(&path).is_err(), "the copy can be opened");
        *tool = path;
        "9.9.9".clone_into(version);
        self.copy = Some(copy);
        self
    }

    /// Replaces the Cedar stand-in by the one of the standard Cedar build.
    pub fn with_standard_cedar(mut self) -> Self {
        let path = self.cedar.with_file_name("cedar-standard");
        fs::rename(&self.cedar, &path).expect("standard stand-in");
        self.cedar = path;
        self
    }

    /// The tools that `make cedar-analysis-integration` names.
    #[cfg(feature = "real-tool-tests")]
    pub fn real() -> Self {
        let path = |name| PathBuf::from(std::env::var_os(name).expect(name));
        Self {
            cedar: path("EA_TEST_CEDAR"),
            cedar_version: "4.14.1".to_owned(),
            cvc5: path("EA_TEST_CVC5"),
            cvc5_version: "1.3.1".to_owned(),
            directory: None,
            copy: None,
        }
    }

    /// The recorded calls, each reduced to its subcommand and policy files.
    /// Real tools keep no record.
    pub fn calls(&self) -> Option<Vec<String>> {
        let log = self.directory.as_ref()?.path().join("calls");
        let text = fs::read_to_string(log).unwrap_or_default();
        let short = |line: &str| {
            let words: Vec<_> = line.split(' ').collect();
            match words.iter().position(|word| *word == "--counterexample") {
                Some(at) => words[at + 1..].join(" "),
                None => words[1..]
                    .iter()
                    .filter(|word| ["validate", "translate-schema", "--version"].contains(*word))
                    .copied()
                    .collect(),
            }
        };
        Some(text.lines().map(short).collect())
    }

    /// The private directory each recorded call was given.
    pub fn roots(&self) -> Vec<String> {
        let directory = self.directory.as_ref().expect("stand-ins");
        let log = fs::read_to_string(directory.path().join("roots")).expect("root log");
        log.lines().map(str::to_owned).collect()
    }

    /// Asserts the calls that follow the two version checks.
    pub fn assert_calls(&self, expected: &[&str]) {
        if let Some(calls) = self.calls() {
            assert_eq!(calls[..2], ["--version", "--version"], "{calls:?}");
            assert_eq!(calls[2..], *expected);
        }
    }
}

/// What one invocation left behind.
pub struct Outcome {
    pub code: Option<i32>,
    pub stderr: String,
    /// The typed error, when the command refused.
    pub error: Option<Value>,
    /// The result file's bytes, when it was written.
    pub result: Option<Vec<u8>>,
}

impl Outcome {
    /// Asserts a result in which no question was answered, because the version
    /// of the tool `name` was not established.
    pub fn assert_unavailable(&self, name: &str, questions: usize) {
        let named = format!("{name} is unavailable");
        assert!(self.stderr.contains(&named), "{}", self.stderr);
        let document = self.document();
        let found = document["questions"].as_array().expect("questions");
        assert_eq!(found.len(), questions, "{document}");
        for question in found {
            assert_eq!(question["verdict"], "unavailable", "{question}");
            assert_eq!(question["steps"].as_array().map(Vec::len), Some(1));
            let step = &question["steps"][0];
            assert_eq!(step["verdict"], "unavailable", "{step}");
            assert!(step.get("exit_code").is_none(), "{step}");
            assert_eq!(step["stdout_excerpt"], "", "{step}");
        }
    }

    /// The result document of a run that exited 0.
    pub fn document(&self) -> Value {
        assert_eq!(self.code, Some(0), "{:?} {}", self.error, self.stderr);
        let bytes = self.result.as_deref().expect("result file");
        serde_json::from_slice(bytes).expect("result JSON")
    }

    /// The one question of the result document.
    pub fn question(&self) -> Value {
        let document = self.document();
        let questions = document["questions"].as_array().expect("questions");
        assert_eq!(questions.len(), 1, "{document}");
        questions[0].clone()
    }

    /// The question about [`environment`], which every bundle lists. A
    /// comparison also answers for the other environments of the schema.
    pub fn listed_question(&self) -> Value {
        let document = self.document();
        let questions = document["questions"].as_array().expect("questions");
        let listed = questions
            .iter()
            .find(|question| question["request_env"] == environment());
        listed.expect("the listed environment").clone()
    }

    /// Asserts a refusal that left no result, and returns its message.
    pub fn refusal(&self, code: &str) -> String {
        assert_eq!(self.code, Some(2), "{}", self.stderr);
        let error = self.error.as_ref().expect("typed error");
        assert_eq!(error["code"], code, "{error}");
        assert!(self.result.is_none(), "a refusal wrote a result file");
        error["message"].as_str().expect("message").to_owned()
    }
}

/// The environment every recorded call uses.
pub fn environment() -> Value {
    json!({
        "principal_type": "ClinicApp::User",
        "action": "ClinicApp::Action::\"view\"",
        "resource_type": "ClinicApp::Document"
    })
}

/// A question set and the files it names, in a directory of their own.
pub struct Bundle {
    pub directory: TempDir,
    pub questions: Value,
}

impl Bundle {
    /// A set with no question about `policy` under `schema`.
    pub fn new(policy: &str, schema: &str) -> Self {
        let directory = tempfile::tempdir().expect("bundle directory");
        let staged = if schema.ends_with("json") {
            "inputs/schema.cedarschema.json"
        } else {
            "inputs/schema.cedarschema"
        };
        fs::create_dir_all(directory.path().join("inputs")).expect("inputs");
        fs::create_dir_all(directory.path().join("policies")).expect("policies");
        fs::write(
            directory.path().join("inputs/application.cedar"),
            fixture(&format!("policies/{policy}.cedar")),
        )
        .expect("application policy");
        fs::write(
            directory.path().join(staged),
            fixture(&format!("schemas/{schema}")),
        )
        .expect("schema");
        let questions = json!({
            "schema": "authorization-policy-analysis-question-set/v1",
            "status": "no_work",
            "policy_path": "inputs/application.cedar",
            "schema_path": staged,
            "source_policy_path": "authz/app.cedar",
            "source_schema_path": staged.replace("inputs", "authz"),
            "environments": [environment()],
            "change_impact_bindings": [],
            "questions": []
        });
        Self {
            directory,
            questions,
        }
    }

    fn push(&mut self, question: Value) {
        self.questions["status"] = json!("ready");
        let questions = self.questions["questions"].as_array_mut();
        questions.expect("questions").push(question);
    }

    /// Asks whether the application permits anything that `policy` describes.
    pub fn never_permits(mut self, id: &str, policy: &str) -> Self {
        let number = self.questions["questions"].as_array().map_or(0, Vec::len) + 1;
        let path = format!("policies/{number:06}.cedar");
        fs::write(
            self.directory.path().join(&path),
            fixture(&format!("policies/{policy}.cedar")),
        )
        .expect("question policy");
        self.push(json!({
            "id": id,
            "kind": "never_permits",
            "role_id": "ROLE-billing",
            "asset_id": "ASSET-document",
            "verb": "view",
            "request_env": environment(),
            "policies2_path": path,
            "traces": [format!("AC-{id}")]
        }));
        self
    }

    /// Asks whether the application permits anything in the environment.
    pub fn action_closed(mut self, id: &str) -> Self {
        self.push(json!({
            "id": id,
            "kind": "action_closed",
            "request_env": environment(),
            "traces": [format!("AC-{id}")]
        }));
        self
    }

    /// Changes one request environment field of every question and environment.
    pub fn in_environment(mut self, field: &str, value: &str) -> Self {
        self.questions["environments"][0][field] = json!(value);
        for question in self.questions["questions"]
            .as_array_mut()
            .expect("questions")
        {
            question["request_env"][field] = json!(value);
        }
        self
    }

    /// The command for this bundle, without mode options.
    pub fn command(&self, tools: &Tools) -> Command {
        let questions = self.directory.path().join("question-set.json");
        fs::write(&questions, self.questions.to_string()).expect("question set");
        let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        command
            .arg("cedar-analysis")
            .arg("--questions")
            .arg(questions)
            .arg("--result")
            .arg(self.result_path())
            .arg("--cedar")
            .arg(&tools.cedar)
            .args(["--cedar-version", &tools.cedar_version])
            .arg("--cvc5")
            .arg(&tools.cvc5)
            .args(["--cvc5-version", &tools.cvc5_version]);
        command
    }

    pub fn result_path(&self) -> PathBuf {
        self.directory.path().join("result.json")
    }

    /// Runs `command` and collects what it left.
    pub fn outcome(&self, command: &mut Command) -> Outcome {
        let output = command.output().expect("the Cargo-built CLI must start");
        Outcome {
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            error: serde_json::from_slice(&output.stdout).ok(),
            result: fs::read(self.result_path()).ok(),
        }
    }

    /// Runs the question set.
    pub fn run(&self, tools: &Tools) -> Outcome {
        self.outcome(&mut self.command(tools))
    }
}
