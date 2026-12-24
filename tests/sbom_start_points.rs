// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! NFR-006: who writes an SBOM and who starts Syft, held to a short decided list.
//!
//! Read: every `.rs` file under the source directories of the crates, their
//! `build.rs`, and every file under `.github/workflows` and `.github/actions`
//! that is YAML. Test tooling (`tests/`, `scripts/`, the `Makefile`) is not read,
//! and Rust items under `#[cfg(test)]` or `#[test]` are skipped.
//!
//! An SBOM or agent BOM writer is:
//! - Rust that calls a BOM serialiser (`output_as_*`), builds a `bom_format` or
//!   `spdx_version` field, writes a `bomFormat` or `spdxVersion` member in a
//!   macro, an `insert` call or a text literal, or runs another SBOM tool;
//! - a workflow step that runs another SBOM tool, uses an SBOM or scanner
//!   action, or asks an image build for an SBOM.
//!
//! Rust that names a BOM document crate is listed apart, as a reader or check.
//!
//! A Syft start is:
//! - in a workflow, a `run` script that has Syft as the program of a command:
//!   named directly (`syft`, `.../syft.exe`), through a variable that holds its
//!   path or is named for it, or as the target of a launcher such as
//!   `Start-Process`, `bash -c` or `docker run`; or a step or job that `uses` an
//!   action or image with `syft` in its name. Downloading, verifying and
//!   installing Syft are not starts;
//! - in Rust, `Command::new` with an argument that names Syft, or a
//!   `cyclonedx-json` output argument, which only a Syft command line carries.
//!
//! This reads source text. It does not follow a program path that arrives at run
//! time, such as the executable of an FR-019 request, or a variable set in one
//! workflow step and run in another under a name without `syft` in it.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use ix_trace_rs::trace;
use serde_json::Value;
use syn::visit::Visit;

/// Every writer of an SBOM or BOM document in production code and workflows.
/// The one entry is the agent BOM of FR-073, which NFR-006 names as another kind
/// of document. Software SBOMs have no writer here: Syft makes them.
const DOCUMENT_WRITERS: &[&str] = &["src/change_record/bom.rs"];

/// Production code that names a BOM document crate, to read a document or check it:
/// the agent BOM validation, and the release SBOM check of FR-067 and FR-094.
const DOCUMENT_CHECKS: &[&str] = &["src/change_record/bom.rs", "src/release_input_host.rs"];

/// Every place that starts Syft, one entry for each start. The one entry is the
/// Windows x86-64 adapter that FR-019 defines. The FR-019 executor names no
/// producer: it runs the executable that its request names.
const SYFT_STARTS: &[&str] = &[
    ".github/workflows/release-attestation.yml: job windows-sbom, \
     step Resolve and install pinned Windows Syft",
];

/// Source directories and build scripts of the crates in this repository.
const SOURCE_ROOTS: &[&str] = &[
    "src",
    "client-evidence-service/src",
    "production-controls-service/src",
    "campaign/generated/rust/src",
];
const BUILD_SCRIPTS: &[&str] = &[
    "build.rs",
    "client-evidence-service/build.rs",
    "production-controls-service/build.rs",
    "campaign/generated/rust/build.rs",
];

const BOM_CRATES: &[&str] = &["cyclonedx_bom", "cyclonedx", "serde_cyclonedx", "spdx_rs"];
const OTHER_SBOM_TOOLS: &[&str] = &[
    "cdxgen",
    "trivy",
    "sbom-tool",
    "tern",
    "spdx-sbom-generator",
    "cyclonedx",
    "cyclonedx-py",
    "cyclonedx-npm",
    "cyclonedx-gomod",
    "cargo-cyclonedx",
    "cargo-sbom",
];

#[derive(Debug, Default)]
struct Found {
    writers: BTreeSet<String>,
    checks: BTreeSet<String>,
    starts: Vec<String>,
    osv_starts: Vec<String>,
    component_readers: BTreeSet<String>,
    verdict_scrapers: BTreeSet<String>,
}

/// The last path component of a word, without quotes, in lower case.
fn program_name(word: &str) -> String {
    let bare = word.trim_matches(['"', '\'']);
    let last = bare.rsplit(['/', '\\']).next().unwrap_or(bare);
    last.to_ascii_lowercase()
}

fn is_syft_program(word: &str) -> bool {
    matches!(program_name(word).as_str(), "syft" | "syft.exe")
}

fn is_other_sbom_tool(word: &str) -> bool {
    let name = program_name(word);
    OTHER_SBOM_TOOLS.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

/// Splits on white space and keeps a quoted text as part of one word.
fn words(segment: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for character in segment.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character.is_whitespace() => {
                if !word.is_empty() {
                    found.push(std::mem::take(&mut word));
                }
                continue;
            }
            _ => {}
        }
        word.push(character);
    }
    if !word.is_empty() {
        found.push(word);
    }
    found
}

/// The simple commands of a script: continued lines joined, comment lines
/// dropped, then split at the points where a new command can begin.
fn segments(script: &str, powershell: bool) -> Vec<Vec<String>> {
    let continuation = if powershell { "`\n" } else { "\\\n" };
    let joined = script.replace("\r\n", "\n").replace(continuation, " ");
    let mut found = Vec::new();
    for line in joined.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let mut line = line.to_owned();
        // `${name}` is a variable, not the start of a block.
        while let Some(open) = line.find("${") {
            let Some(close) = line[open..].find('}') else {
                break;
            };
            line.remove(open + close);
            line.remove(open + 1);
        }
        for separator in ["$(", "&&", "||", ";", "|", "(", ")", "{", "}"] {
            line = line.replace(separator, "\n");
        }
        found.extend(line.lines().map(words).filter(|words| !words.is_empty()));
    }
    found
}

/// The variable name of `$name`, `"$name"` or `$env:name`.
fn variable(word: &str) -> Option<String> {
    let name = word.trim_matches(['"', '\'']).strip_prefix('$')?;
    let name = name.strip_prefix("env:").unwrap_or(name);
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then(|| name.to_ascii_lowercase())
}

fn holds_syft(value: &str, holders: &BTreeSet<String>) -> bool {
    is_syft_program(value)
        || variable(value).is_some_and(|name| name.contains("syft") || holders.contains(&name))
}

/// A command: its program word, its arguments, and whether the program is one
/// that runs. PowerShell runs a bare word, or any word after `&` or `.`; a
/// quoted text or a variable alone is only a value there.
fn command(words: &[String], powershell: bool) -> Option<(&str, &[String])> {
    let mut at = 0;
    let mut operator = false;
    while let Some(word) = words.get(at) {
        if powershell && words.get(at + 1).is_some_and(|next| next == "=") {
            at += 2;
        } else if powershell && (word == "&" || word == ".") {
            operator = true;
            at += 1;
        } else if (!powershell && is_assignment(word))
            || matches!(
                word.as_str(),
                "if" | "then"
                    | "elif"
                    | "else"
                    | "do"
                    | "while"
                    | "until"
                    | "!"
                    | "exec"
                    | "time"
                    | "command"
                    | "sudo"
                    | "nohup"
                    | "env"
                    | "xargs"
                    | "eval"
                    | "timeout"
            )
            || word.starts_with('-')
            || word.starts_with(|c: char| c.is_ascii_digit())
        {
            at += 1;
        } else {
            let runs = !powershell || operator || !word.starts_with(['$', '"', '\'']);
            return runs.then(|| (word.as_str(), &words[at + 1..]));
        }
    }
    None
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Variables that the script sets to a Syft path.
fn syft_holders(segments: &[Vec<String>], mut holders: BTreeSet<String>) -> BTreeSet<String> {
    for words in segments {
        for (at, word) in words.iter().enumerate() {
            let (name, value) = if words.get(at + 1).is_some_and(|next| next == "=") {
                (variable(word), words.last())
            } else if is_assignment(word) {
                let (name, value) = word.split_once('=').unwrap_or_default();
                let value = value.to_owned();
                if holds_syft(&value, &holders) {
                    holders.insert(name.to_ascii_lowercase());
                }
                continue;
            } else {
                continue;
            };
            if let (Some(name), Some(value)) = (name, value)
                && holds_syft(value, &holders)
            {
                holders.insert(name);
            }
        }
    }
    holders
}

fn launches_syft(program: &str, arguments: &[String], holders: &BTreeSet<String>) -> bool {
    let mentions = |word: &String| word.to_ascii_lowercase().contains("syft");
    match program_name(program).as_str() {
        "start-process" | "saps" | "start" => {
            let target = arguments
                .iter()
                .position(|word| word.eq_ignore_ascii_case("-FilePath"))
                .and_then(|at| arguments.get(at + 1))
                .or_else(|| arguments.iter().find(|word| !word.starts_with('-')));
            target.is_some_and(|word| holds_syft(word, holders))
        }
        "docker" | "podman" => {
            arguments.iter().any(|word| word == "run") && arguments.iter().any(mentions)
        }
        "bash" | "sh" | "pwsh" => {
            arguments.iter().any(|word| word == "-c") && arguments.iter().any(mentions)
        }
        "invoke-expression" | "iex" | "invoke-command" => arguments.iter().any(mentions),
        _ => false,
    }
}

fn asks_another_tool_for_an_sbom(program: &str, arguments: &[String]) -> bool {
    let first = arguments.first().map(String::as_str);
    is_other_sbom_tool(program)
        || match program_name(program).as_str() {
            "cargo" => matches!(first, Some("cyclonedx" | "sbom")),
            "npm" | "pnpm" => first == Some("sbom"),
            "docker" | "podman" => {
                matches!(first, Some("sbom" | "scout"))
                    || arguments.iter().any(|word| word.starts_with("--sbom"))
            }
            "gh" => arguments
                .iter()
                .any(|word| word.contains("dependency-graph/sbom")),
            _ => false,
        }
}

fn scan_script(
    file: &str,
    place: &str,
    script: &str,
    powershell: bool,
    holders: BTreeSet<String>,
    found: &mut Found,
) {
    let segments = segments(script, powershell);
    let holders = syft_holders(&segments, holders);
    for words in &segments {
        let Some((program, arguments)) = command(words, powershell) else {
            continue;
        };
        let through_variable =
            variable(program).is_some_and(|name| name.contains("syft") || holders.contains(&name));
        if is_syft_program(program)
            || through_variable
            || launches_syft(program, arguments, &holders)
        {
            found.starts.push(format!("{file}: {place}"));
        }
        if matches!(
            program_name(program).as_str(),
            "osv-scanner" | "osv-scanner.exe"
        ) {
            found.osv_starts.push(format!("{file}: {place}"));
        }
        if asks_another_tool_for_an_sbom(program, arguments) {
            found.writers.insert(format!("{file}: {place}"));
        }
    }
}

fn scan_action(file: &str, place: &str, node: &Value, found: &mut Found) {
    let Some(reference) = node["uses"].as_str() else {
        return;
    };
    let action = reference
        .split('@')
        .next()
        .unwrap_or(reference)
        .to_ascii_lowercase();
    if action.contains("osv-scanner") {
        found.osv_starts.push(format!("{file}: {place}"));
    }
    if action.contains("syft") || action.contains("sbom-action") || action.contains("scan-action") {
        found.starts.push(format!("{file}: {place}"));
    }
    let asks_for_sbom = matches!(&node["with"]["sbom"], Value::Bool(true))
        || node["with"]["sbom"].as_str() == Some("true");
    if asks_for_sbom
        || ["cyclonedx", "cdxgen", "trivy", "sbom-tool", "spdx"]
            .iter()
            .any(|tool| action.contains(tool))
    {
        found.writers.insert(format!("{file}: {place}"));
    }
}

/// Scans one workflow or composite action and returns its number of scripts.
fn scan_workflow(file: &str, text: &str, found: &mut Found) -> usize {
    let document: Value = yaml_serde::from_str(text)
        .unwrap_or_else(|error| panic!("{file} must parse as YAML: {error}"));
    let mut jobs: Vec<(String, &Value)> = document["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, job)| (format!("job {name}"), job))
        .collect();
    if document["runs"].is_object() {
        jobs.push(("composite action".to_owned(), &document["runs"]));
    }
    let mut scripts = 0;
    for (job_name, job) in jobs {
        scan_action(file, &job_name, job, found);
        let windows = job["runs-on"].to_string().contains("windows");
        for (at, step) in job["steps"].as_array().into_iter().flatten().enumerate() {
            let step_name = step["name"]
                .as_str()
                .map_or_else(|| format!("number {}", at + 1), str::to_owned);
            let place = format!("{job_name}, step {step_name}");
            scan_action(file, &place, step, found);
            let Some(script) = step["run"].as_str() else {
                continue;
            };
            let shell = step["shell"]
                .as_str()
                .or_else(|| job["defaults"]["run"]["shell"].as_str())
                .or_else(|| document["defaults"]["run"]["shell"].as_str());
            let powershell = shell.map_or(windows, |shell| {
                shell.starts_with("pwsh") || shell.starts_with("powershell")
            });
            let holders = [&document["env"], &job["env"], &step["env"]]
                .iter()
                .filter_map(|env| env.as_object())
                .flatten()
                .filter(|(_, value)| value.as_str().is_some_and(is_syft_program))
                .map(|(name, _)| name.to_ascii_lowercase())
                .collect();
            scan_script(file, &place, script, powershell, holders, found);
            scripts += 1;
        }
    }
    scripts
}

fn is_test_only(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        if attribute.path().is_ident("test") {
            return true;
        }
        attribute.path().is_ident("cfg")
            && attribute.meta.require_list().is_ok_and(|list| {
                let condition = list.tokens.to_string();
                condition == "test" || condition.starts_with("all (test ,")
            })
    })
}

/// The names and text literals of one expression.
#[derive(Default)]
struct Mentions(Vec<String>, Vec<String>);

impl<'ast> Visit<'ast> for Mentions {
    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        self.0.push(ident.to_string());
    }

    fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
        self.0.push(literal.value());
        self.1.push(literal.value());
    }
}

fn is_component_member(text: &str) -> bool {
    text == "components" || text.starts_with("/components")
}

/// Whether a text is, or holds as a word of a phrase, a verdict.
fn names_a_verdict(text: &str) -> bool {
    text.to_ascii_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .any(|word| {
            matches!(
                word,
                "pass" | "passed" | "fail" | "failed" | "success" | "verdict"
            )
        })
}

/// Whether an expression reads the output of a process, going by its names.
/// Output bound to another name is not followed; that is left to inspection.
fn reads_process_output(expression: &syn::Expr) -> bool {
    let mut mentions = Mentions::default();
    mentions.visit_expr(expression);
    mentions
        .0
        .iter()
        .any(|m| m.contains("stdout") || m.contains("stderr") || m == "output")
}

fn is_verdict_literal(expression: &syn::Expr) -> bool {
    let mut mentions = Mentions::default();
    mentions.visit_expr(expression);
    mentions.1.iter().any(|m| names_a_verdict(m))
}

/// The text literals of a `match` pattern.
fn is_verdict_pattern(pattern: &syn::Pat) -> bool {
    match pattern {
        syn::Pat::Lit(literal) => {
            matches!(&literal.lit, syn::Lit::Str(text) if names_a_verdict(&text.value()))
        }
        syn::Pat::Or(cases) => cases.cases.iter().any(is_verdict_pattern),
        syn::Pat::TupleStruct(tuple) => tuple.elems.iter().any(is_verdict_pattern),
        _ => false,
    }
}

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "one flag for each rule")]
struct RustScan {
    writes: bool,
    reads: bool,
    starts: usize,
    osv_starts: usize,
    component_reads: bool,
    verdict_scrapes: bool,
}

impl RustScan {
    fn name(&mut self, ident: &syn::Ident) {
        if BOM_CRATES.iter().any(|name| ident == name) {
            self.reads = true;
        }
    }
}

impl<'ast> Visit<'ast> for RustScan {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !is_test_only(&item.attrs) {
            syn::visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !is_test_only(&item.attrs) {
            syn::visit::visit_item_fn(self, item);
        }
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if !is_test_only(&item.attrs) {
            syn::visit::visit_item_impl(self, item);
        }
    }

    fn visit_use_path(&mut self, path: &'ast syn::UsePath) {
        self.name(&path.ident);
        syn::visit::visit_use_path(self, path);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.len() > 1 {
            self.name(&path.segments[0].ident);
        }
        syn::visit::visit_path(self, path);
    }

    fn visit_field_value(&mut self, field: &'ast syn::FieldValue) {
        if let syn::Member::Named(name) = &field.member
            && (name == "bom_format" || name == "spdx_version")
        {
            self.writes = true;
        }
        syn::visit::visit_field_value(self, field);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        // The serialisers of the BOM document crates.
        if call.method.to_string().starts_with("output_as_") {
            self.writes = true;
        }
        if call.method == "insert" {
            let mut mentions = Mentions::default();
            if let Some(key) = call.args.first() {
                mentions.visit_expr(key);
            }
            if mentions
                .0
                .iter()
                .any(|m| m == "bomFormat" || m == "spdxVersion")
            {
                self.writes = true;
            }
        }
        let method = call.method.to_string();
        let mut arguments = Mentions::default();
        for argument in &call.args {
            arguments.visit_expr(argument);
        }
        // A member of a JSON document, read by name.
        if matches!(method.as_str(), "get" | "get_mut" | "pointer")
            && arguments.0.iter().any(|m| is_component_member(m))
        {
            self.component_reads = true;
        }
        // A verdict word looked for in a text.
        if matches!(
            method.as_str(),
            "contains"
                | "starts_with"
                | "ends_with"
                | "find"
                | "rfind"
                | "matches"
                | "strip_prefix"
        ) && arguments.1.iter().any(|m| names_a_verdict(m))
        {
            self.verdict_scrapes = true;
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    // Process output compared with a verdict.
    fn visit_expr_binary(&mut self, binary: &'ast syn::ExprBinary) {
        if matches!(binary.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_))
            && ((reads_process_output(&binary.left) && is_verdict_literal(&binary.right))
                || (reads_process_output(&binary.right) && is_verdict_literal(&binary.left)))
        {
            self.verdict_scrapes = true;
        }
        syn::visit::visit_expr_binary(self, binary);
    }

    fn visit_expr_match(&mut self, matched: &'ast syn::ExprMatch) {
        if reads_process_output(&matched.expr)
            && matched.arms.iter().any(|arm| is_verdict_pattern(&arm.pat))
        {
            self.verdict_scrapes = true;
        }
        syn::visit::visit_expr_match(self, matched);
    }

    fn visit_expr_index(&mut self, index: &'ast syn::ExprIndex) {
        let mut mentions = Mentions::default();
        mentions.visit_expr(&index.index);
        if mentions.0.iter().any(|m| is_component_member(m)) {
            self.component_reads = true;
        }
        syn::visit::visit_expr_index(self, index);
    }

    fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
        if let syn::Member::Named(name) = &field.member
            && name == "components"
        {
            self.component_reads = true;
        }
        syn::visit::visit_expr_field(self, field);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(function) = &*call.func {
            let mut segments = function.path.segments.iter().rev();
            if segments.next().is_some_and(|s| s.ident == "new")
                && segments.next().is_some_and(|s| s.ident == "Command")
            {
                let mut mentions = Mentions::default();
                for argument in &call.args {
                    mentions.visit_expr(argument);
                }
                if mentions
                    .0
                    .iter()
                    .any(|m| m.to_ascii_lowercase().contains("syft"))
                {
                    self.starts += 1;
                }
                if mentions
                    .0
                    .iter()
                    .any(|m| m.to_ascii_lowercase().contains("osv"))
                {
                    self.osv_starts += 1;
                }
                if mentions.0.iter().any(|m| is_other_sbom_tool(m)) {
                    self.writes = true;
                }
            }
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
        let text = literal.value();
        if text.contains("\"bomFormat\":") || text.contains("SPDXVersion:") {
            self.writes = true;
        }
        if text.contains("cyclonedx-json") {
            self.starts += 1;
        }
    }

    fn visit_macro(&mut self, invocation: &'ast syn::Macro) {
        let tokens = invocation.tokens.to_string();
        if tokens.contains("\"bomFormat\" :") || tokens.contains("\"spdxVersion\" :") {
            self.writes = true;
        }
        if tokens.contains("cyclonedx-json") {
            self.starts += 1;
        }
    }

    // A doc comment is an attribute holding text; it writes nothing.
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}
}

fn scan_rust(file: &str, text: &str, found: &mut Found) {
    let parsed =
        syn::parse_file(text).unwrap_or_else(|error| panic!("{file} must parse as Rust: {error}"));
    if is_test_only(&parsed.attrs) {
        return;
    }
    let mut scan = RustScan::default();
    scan.visit_file(&parsed);
    if scan.reads {
        found.checks.insert(file.to_owned());
    }
    if scan.writes {
        found.writers.insert(file.to_owned());
    }
    found
        .starts
        .extend(std::iter::repeat_n(file.to_owned(), scan.starts));
    found
        .osv_starts
        .extend(std::iter::repeat_n(file.to_owned(), scan.osv_starts));
    if scan.component_reads {
        found.component_readers.insert(file.to_owned());
    }
    if scan.verdict_scrapes {
        found.verdict_scrapers.insert(file.to_owned());
    }
}

/// Every file below `directory`, or none when it does not exist.
fn files_below(directory: &Path) -> Vec<PathBuf> {
    if !directory.is_dir() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).expect("directory is readable") {
        let path = entry.expect("directory entry is readable").path();
        if path.is_dir() {
            found.extend(files_below(&path));
        } else {
            found.push(path);
        }
    }
    found
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .is_some_and(|found| extensions.iter().any(|wanted| found == *wanted))
}

#[trace(
    "NFR-006-M-1",
    "NFR-006-M-2",
    "NFR-006-M-3",
    "NFR-006-M-5",
    "NFR-004-M-3"
)]
#[test]
fn sbom_writers_and_syft_starts_are_the_decided_ones() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let relative = |path: &Path| {
        path.strip_prefix(root)
            .expect("path is in the repository")
            .to_string_lossy()
            .replace('\\', "/")
    };
    let read = |path: &Path| {
        fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("{} must be readable: {error}", path.display()))
    };
    let mut found = Found::default();

    let mut sources: Vec<PathBuf> = SOURCE_ROOTS
        .iter()
        .flat_map(|directory| files_below(&root.join(directory)))
        .filter(|path| has_extension(path, &["rs"]))
        .collect();
    sources.extend(
        BUILD_SCRIPTS
            .iter()
            .map(|script| root.join(script))
            .filter(|path| path.is_file()),
    );
    for path in &sources {
        scan_rust(&relative(path), &read(path), &mut found);
    }

    let workflows: Vec<PathBuf> = [".github/workflows", ".github/actions"]
        .iter()
        .flat_map(|directory| files_below(&root.join(directory)))
        .filter(|path| has_extension(path, &["yml", "yaml"]))
        .collect();
    let scripts: usize = workflows
        .iter()
        .map(|path| scan_workflow(&relative(path), &read(path), &mut found))
        .sum();

    // Floors far below today's counts: a moved directory must not pass unread.
    assert!(
        sources.len() >= 100,
        "read only {} Rust files",
        sources.len()
    );
    assert!(
        workflows.len() >= 5,
        "read only {} workflows",
        workflows.len()
    );
    assert!(scripts >= 20, "read only {scripts} workflow scripts");

    found.starts.sort();
    assert_eq!(
        found.writers.iter().map(String::as_str).collect::<Vec<_>>(),
        DOCUMENT_WRITERS,
        "NFR-006-M-1: the SBOM and BOM writers are not the decided ones"
    );
    assert_eq!(
        found.checks.iter().map(String::as_str).collect::<Vec<_>>(),
        DOCUMENT_CHECKS,
        "NFR-006-M-1: the SBOM and BOM readers and checks are not the decided ones"
    );
    assert_eq!(
        found.starts, SYFT_STARTS,
        "NFR-006-M-2: the Syft starts are not the decided ones"
    );
    assert_eq!(
        found.osv_starts,
        Vec::<String>::new(),
        "NFR-006-M-3: only the FR-019 executor starts OSV-Scanner, from its request"
    );
    assert_eq!(
        found.component_readers,
        BTreeSet::new(),
        "NFR-006-M-5: production code reads no SBOM component"
    );
    assert_eq!(
        found.verdict_scrapers,
        BTreeSet::new(),
        "NFR-004-M-3: no verdict is read from a text"
    );
}

/// The scan must see each kind of start and writer, and pass over the text that
/// only names Syft or reads a document.
#[trace("NFR-006-M-1", "NFR-006-M-2")]
#[test]
fn the_scan_tells_a_start_from_a_mention() {
    let starts = |script: &str, powershell: bool| {
        let mut found = Found::default();
        scan_script("f", "p", script, powershell, BTreeSet::new(), &mut found);
        found.starts.len()
    };
    for script in [
        "syft scan dir:.",
        "\"$RUNNER_TEMP/syft/syft\" scan dir:.",
        "timeout 5 syft version",
        "sbom=\"$(syft dir:.)\"",
        "tool=\"$RUNNER_TEMP/bin/syft\"\n\"$tool\" scan dir:.",
        "\"${SYFT}\" scan dir:.",
        "docker run --rm anchore/syft dir:/src",
        "bash -c 'syft dir:.'",
    ] {
        assert_eq!(starts(script, false), 1, "bash start: {script}");
    }
    for script in [
        "& $syft scan dir:.",
        "$out = syft scan dir:.",
        "$tool = Join-Path $install \"syft.exe\"\n& $tool scan",
        "Start-Process -FilePath $syft -PassThru",
    ] {
        assert_eq!(starts(script, true), 1, "PowerShell start: {script}");
    }
    for script in [
        "gh release download \"$tag\" \\\n  --repo anchore/syft \\\n  --dir \"$RUNNER_TEMP/syft\"",
        "mkdir -p \"$RUNNER_TEMP/syft\"",
        "# syft scan dir:.",
    ] {
        assert_eq!(starts(script, false), 0, "bash mention: {script}");
    }
    for script in [
        "$syft = Join-Path $install \"syft.exe\"",
        "$syftHome = Join-Path $out \"home\"\n$env:HOME = $syftHome",
        "$request = @{ repository = \"anchore/syft\" } | ConvertTo-Json",
        "throw \"Windows Syft SBOM generation failed\"",
    ] {
        assert_eq!(starts(script, true), 0, "PowerShell mention: {script}");
    }

    let workflow = "jobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: anchore/sbom-action@v0\n      - run: cargo cyclonedx --format json\n";
    let mut found = Found::default();
    scan_workflow("w.yml", workflow, &mut found);
    assert_eq!(found.starts, ["w.yml: job a, step number 1"]);
    assert!(found.writers.contains("w.yml: job a, step number 2"));

    let seen = |text: &str| {
        let mut found = Found::default();
        scan_rust("f.rs", text, &mut found);
        (
            found.osv_starts.len(),
            found.component_readers.len(),
            found.verdict_scrapers.len(),
        )
    };
    assert_eq!(seen("fn f() { Command::new(\"osv-scanner\"); }"), (1, 0, 0));
    assert_eq!(
        seen("fn f(v: &Value) { v.get(\"components\"); }"),
        (0, 1, 0)
    );
    assert_eq!(seen("fn f(v: &Value) { &v[\"components\"]; }"), (0, 1, 0));
    assert_eq!(seen("fn f(b: &Bom) { &b.components; }"), (0, 1, 0));
    assert_eq!(seen("fn f(o: &str) { o.contains(\"PASSED\"); }"), (0, 0, 1));
    assert_eq!(seen("fn f(p: &Path) { p.components(); }"), (0, 0, 0));
    for scraped in [
        "fn f(o: &str) { o.contains(\"tests passed\"); }",
        "fn f(stdout: &str) { stdout.trim() == \"PASSED\"; }",
        "fn f(o: Output) { \"failed\" != text(o.stderr); }",
        "fn f(stdout: &str) { match stdout.trim() { \"PASSED\" => 0, _ => 1 }; }",
    ] {
        assert_eq!(seen(scraped), (0, 0, 1), "{scraped}");
    }
    // A verdict member of a parsed document is not process output.
    assert_eq!(seen("fn f(r: &R) { r.result == \"PASSED\"; }"), (0, 0, 0));

    let rust = |text: &str| {
        let mut found = Found::default();
        scan_rust("f.rs", text, &mut found);
        (found.writers.len(), found.checks.len(), found.starts.len())
    };
    assert_eq!(rust("fn f() { Command::new(\"/opt/syft\"); }"), (0, 0, 1));
    assert_eq!(rust("fn f() { Command::new(syft_path); }"), (0, 0, 1));
    assert_eq!(
        rust("fn f() { json!({\"bomFormat\": \"CycloneDX\"}); }"),
        (1, 0, 0)
    );
    assert_eq!(rust("use cyclonedx_bom::models::bom::Bom;"), (0, 1, 0));
    assert_eq!(
        rust("fn f(b: Doc, out: W) { b.output_as_json_v1_5(out); }"),
        (1, 0, 0)
    );
    assert_eq!(rust("fn f() { Command::new(\"cdxgen\"); }"), (1, 0, 0));
    assert_eq!(rust("fn f(v: &Value) { v.get(\"bomFormat\"); }"), (0, 0, 0));
    assert_eq!(
        rust("#[cfg(test)]\nmod tests { fn f() { Command::new(\"syft\"); } }"),
        (0, 0, 0)
    );
}
