//! Runs the command blocks of the first-release guide, and of the README
//! install steps it links, as the reader of the guide would. The commands are
//! read from the two files at run time. This program holds only what the guide
//! leaves to the reader: the example repository, its commits and the values of
//! the placeholders. A block that no step takes fails the run.

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

const GUIDE: &str = "docs/first-signed-release.md";
const OWNER: &str = "owner@example.test";

struct Block {
    section: String,
    lang: String,
    body: String,
    taken: bool,
}

/// The fenced blocks of a Markdown file, each with its `##`/`###` headings.
fn blocks(text: &str) -> Vec<Block> {
    let (mut found, mut h2, mut h3) = (Vec::new(), String::new(), String::new());
    let mut open: Option<(usize, Block)> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some((indent, block)) = open.as_mut() {
            if trimmed.starts_with("```") {
                found.extend(open.take().map(|(_, block)| block));
            } else {
                block.body.push_str(line.get(*indent..).unwrap_or(""));
                block.body.push('\n');
            }
        } else if let Some(lang) = trimmed.strip_prefix("```") {
            open = Some((
                line.len() - trimmed.len(),
                Block {
                    section: format!("{h2} / {h3}"),
                    lang: lang.trim().to_owned(),
                    body: String::new(),
                    taken: false,
                },
            ));
        } else if let Some(title) = line.strip_prefix("## ") {
            (h2, h3) = (title.to_owned(), String::new());
        } else if let Some(title) = line.strip_prefix("### ") {
            title.clone_into(&mut h3);
        }
    }
    found
}

/// The one block of `lang` that holds `needle` and no earlier step took.
fn take(found: &mut [Block], lang: &str, needle: &str) -> Result<String, String> {
    let mut hits = found
        .iter_mut()
        .filter(|b| !b.taken && b.lang == lang && b.body.contains(needle));
    match (hits.next(), hits.next()) {
        (Some(block), None) => {
            block.taken = true;
            Ok(block.body.clone())
        }
        (None, _) => Err(format!("no `{lang}` block holds `{needle}`")),
        _ => Err(format!("more than one `{lang}` block holds `{needle}`")),
    }
}

/// The inline code span of the text that starts with `start`, unwrapped.
fn inline(text: &str, start: &str) -> Result<String, String> {
    text.split("```")
        .step_by(2)
        .flat_map(|prose| prose.split('`').skip(1).step_by(2))
        .find(|span| span.starts_with(start))
        .map(|span| span.split_whitespace().collect::<Vec<_>>().join(" "))
        .ok_or_else(|| format!("the guide no longer names `{start}`"))
}

/// Replaces a placeholder that must be there.
fn fill(text: &str, placeholder: &str, value: &str) -> Result<String, String> {
    if !text.contains(placeholder) {
        return Err(format!("the guide no longer says `{placeholder}`"));
    }
    Ok(text.replace(placeholder, value))
}

struct Shell {
    home: PathBuf,
    cwd: PathBuf,
}

impl Shell {
    /// Runs one block in one reader's session: variables carry over.
    fn run(&self, label: &str, script: &str) -> Result<(), String> {
        println!("\n=== {label}\n{}", script.trim_end());
        let started = Instant::now();
        let env = self.home.join(".session-env");
        let full = format!(
            "set -eo pipefail\n[ ! -f '{env}' ] || . '{env}'\nset -a\n{script}\nexport -p > '{env}'\n",
            env = env.display()
        );
        let mut child = Command::new("bash")
            .args(["-c", &full])
            .current_dir(&self.cwd)
            // `ssh-keygen` reads its passphrase from here: a throwaway key, none.
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{label}: {e}"))?;
        if let Some(mut input) = child.stdin.take() {
            // A block that reads nothing may close the pipe first.
            let _ = input.write_all(b"\n\n");
        }
        let status = child.wait().map_err(|e| format!("{label}: {e}"))?;
        println!("--- {label}: {status}, {} s", started.elapsed().as_secs());
        if status.success() {
            Ok(())
        } else {
            Err(format!("{label}: {status}"))
        }
    }

    fn write(&self, path: &Path, body: &str) -> Result<(), String> {
        let path = self.cwd.join(path);
        println!("\n=== write {}\n{}", path.display(), body.trim_end());
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&path, body))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn commit(&self, message: &str) -> Result<(), String> {
        self.run(
            "owner: review and commit",
            &format!("git add -A && git commit -qm '{message}' && git log --oneline -1"),
        )
    }
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Fails while the evidence audit still asks for a mock inspection.
fn mocks_inspected(audit: &Path) -> Result<(), String> {
    if read(audit)?.contains("no current mock inspection") {
        return Err(format!(
            "{}: still reports no current mock inspection",
            audit.display()
        ));
    }
    Ok(())
}

/// Fails if this computer has a `.ssh` directory, or one of the tools that
/// only the signing computer installs is on `path`.
fn holds_no_signing_key(home: &Path, path: &OsStr) -> Result<(), String> {
    let ssh = home.join(".ssh");
    if ssh.exists() {
        return Err(format!("{} exists", ssh.display()));
    }
    for tool in ["quire", "quoin", "ix-flow", "engineering-assurance"] {
        let found = std::env::split_paths(path)
            .map(|dir| dir.join(tool))
            .find(|file| {
                fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            });
        if let Some(file) = found {
            return Err(format!("{} is installed", file.display()));
        }
    }
    Ok(())
}

/// The README blocks of one install subsection, in order.
fn install(shell: &Shell, readme: &mut [Block], subsection: &str) -> Result<(), String> {
    for block in readme {
        if block.section.starts_with("Install / ") && block.section.contains(subsection) {
            block.taken = true;
            shell.run(&format!("README {}", block.section), &block.body)?;
        }
    }
    Ok(())
}

fn release(docs: &Path, handover: &Path, home: PathBuf) -> Result<(), String> {
    let text = read(&docs.join(GUIDE))?;
    let mut guide = blocks(&text);
    // Section 5 runs on the other computer.
    guide.retain(|b| !b.section.starts_with("5. "));
    let mut readme = blocks(&read(&docs.join("README.md"))?);
    let repo = home.join("adder");
    let origin = handover.join("origin.git");
    let mut shell = Shell {
        home: home.clone(),
        cwd: home,
    };

    shell.run(
        "owner: the existing repository",
        &format!(
            "git config --global user.name 'Release Owner'\n\
             git config --global user.email {OWNER}\n\
             git config --global init.defaultBranch main\n\
             git init -q --bare '{origin}'\n\
             cargo new -q --lib adder\n\
             cd adder\n\
             printf 'pub fn add(left: i32, right: i32) -> i32 {{\\n    left + right\\n}}\\n' > src/lib.rs\n\
             cargo generate-lockfile -q\n\
             git add -A && git commit -qm 'existing code'\n\
             git remote add origin '{origin}' && git push -q origin main",
            origin = origin.display()
        ),
    )?;

    for part in ["1. Install the toolchain", "2. Install the Quire module"] {
        install(&shell, &mut readme, part)?;
    }
    shell.run(
        "README verify your install",
        "quoin module list\nengineering-assurance --version\nquire --version\nquoin --version\n\"$QUOIN_0_46\" --version\nix-flow --version\ncargo nextest --version\nrustc --version\ngit --version\nssh -V",
    )?;

    shell.cwd.clone_from(&repo);
    // The inventory command needs no substitution: the module is where step 1 says.
    shell.run(
        "guide 1: inventory",
        &take(&mut guide, "sh", "onboard-report")?,
    )?;

    shell.write(
        Path::new("spec/functional/FR-001-add.md"),
        &take(&mut guide, "markdown", "type: FR")?,
    )?;
    shell.write(
        Path::new("src/lib.rs"),
        &take(&mut guide, "rust", "#[implements(")?,
    )?;
    // "take the line from the manifest; leave out `optional` there"
    let manifest = read(&docs.join("Cargo.toml"))?;
    let dependency = manifest
        .lines()
        .rfind(|l| l.starts_with("ix-trace-rs = "))
        .ok_or("the manifest has no ix-trace-rs line")?
        .replace(", optional = true", "");
    let cargo = read(&repo.join("Cargo.toml"))?;
    let cargo = fill(
        &cargo,
        "[dependencies]\n",
        &format!("[dependencies]\n{dependency}\n"),
    )?;
    shell.write(Path::new("Cargo.toml"), &cargo)?;
    let check = take(&mut guide, "sh", "quire matrix")?;
    shell.run(
        "guide 2: validate and matrix",
        &format!("{check}quire matrix > \"$HOME/matrix.txt\"\ngrep -E 'FR-001-AC-1.*tagged' \"$HOME/matrix.txt\""),
    )?;
    shell.commit("add the first requirement")?;

    shell.run(
        "guide 3: key directory",
        &take(&mut guide, "sh", "mkdir -p -m 700")?,
    )?;
    // The guide names these flags for a machine without a security key.
    let flags = inline(&text, "--key-type ed25519 --key")?;
    let setup = take(&mut guide, "sh", "release-setup")?;
    shell.run(
        "guide 3: release signer",
        &format!("{} {flags}", setup.trim_end()),
    )?;
    // "Check a software key before you trust it."
    shell.run(
        "guide 3: key passphrase",
        &take(&mut guide, "sh", "ssh-keygen -y -P")?,
    )?;
    shell.commit("trust the release signer")?;

    shell.write(
        Path::new("spec/soup/SOUP-001.md"),
        &take(&mut guide, "markdown", "soup_record")?,
    )?;
    shell.write(
        Path::new("spec/evidence/suites.md"),
        &take(&mut guide, "markdown", "SuiteRegistry")?,
    )?;
    shell.write(
        Path::new(".config/nextest.toml"),
        &take(&mut guide, "toml", "junit")?,
    )?;
    shell.commit("declare the components and the suite")?;

    let ci = inline(&text, "cargo nextest run")?;
    shell.run(
        "owner: the CI run",
        &format!("{ci}\ncat target/nextest/ci/junit.xml"),
    )?;
    shell.run(
        "guide 3: state directory",
        &take(&mut guide, "sh", "mkdir -p \"$HOME/release-state\"")?,
    )?;
    shell.write(
        &shell.home.join("release-state/test-results.json"),
        &take(&mut guide, "json", "\"entries\"")?,
    )?;
    let record = take(&mut guide, "sh", "quoin evidence record")?;
    let record = fill(
        &record,
        "'<end of the CI run, such as 2026-01-31T12:00:00Z>'",
        "\"$(date -u +%Y-%m-%dT%H:%M:%SZ)\"",
    )?;
    let record = fill(
        &record,
        "cargo-nextest 0.9.154",
        "$(cargo nextest --version | head -1 | cut -d' ' -f1,2)",
    )?;
    let audit = record
        .lines()
        .find(|line| line.starts_with("quoin evidence audit"))
        .ok_or("the record block no longer audits")?
        .to_owned();
    shell.run("guide 3: record the run", &record)?;
    // "If it reports a missing current mock inspection, run ... and repeat the audit."
    let inspect = inline(&text, "quoin evidence inspect-mocks")?;
    shell.run(
        "guide 3: inspect mocks when the audit asks",
        &format!(
            "if grep -q 'no current mock inspection' \"$HOME/release-state/evidence-audit.json\"; then\n{inspect}\n{audit}\nfi\ncat \"$HOME/release-state/evidence-audit.json\""
        ),
    )?;
    mocks_inspected(&shell.home.join("release-state/evidence-audit.json"))?;
    shell.commit("record the test run")?;
    shell.run(
        "owner: push the baseline",
        "git push -q origin main\ngit status --short",
    )?;

    shell.run(
        "guide 3: release history",
        &take(&mut guide, "sh", "release-history-request")?,
    )?;
    shell.run(
        "guide 3: clause binding",
        &take(&mut guide, "sh", "quire clauses evaluate")?,
    )?;
    let snapshot = take(&mut guide, "sh", "release snapshot")?;
    shell.run("guide 3: snapshot", &format!("{snapshot}cat \"$SNAPSHOT\""))?;

    shell.run(
        "guide 4: anomaly report",
        &take(&mut guide, "sh", "anomaly report")?,
    )?;
    let sign = take(&mut guide, "sh", "engineering-assurance release v1.0.0")?;
    shell.run("guide 4: release", &sign)?;
    shell.run(
        "guide 4: verify",
        &take(&mut guide, "sh", "{status, reasons")?,
    )?;

    shell.run(
        "hand over the public key",
        &format!(
            "cp \"$HOME/.ssh/release.pub\" '{}/release.pub'",
            handover.display()
        ),
    )?;

    let left: Vec<&str> = guide
        .iter()
        .filter(|b| !b.taken)
        .map(|b| b.section.as_str())
        .chain(
            readme
                .iter()
                .filter(|b| {
                    !b.taken
                && b.section.starts_with("Install / ")
                // Installing the agent skill needs a signed-in coding agent.
                && !b.section.contains("3. Install the agent skill")
                })
                .map(|b| b.section.as_str()),
        )
        .collect();
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!("blocks that no step took: {left:?}"))
    }
}

fn verify(docs: &Path, handover: &Path, home: PathBuf) -> Result<(), String> {
    let mut guide = blocks(&read(&docs.join(GUIDE))?);
    guide.retain(|b| b.section.starts_with("5. "));
    let mut readme = blocks(&read(&docs.join("README.md"))?);
    let shell = Shell {
        home: home.clone(),
        cwd: home,
    };

    println!("\n=== this computer holds no signing key");
    holds_no_signing_key(&shell.home, &std::env::var_os("PATH").unwrap_or_default())?;
    // Only the native CLI verifies.
    for block in readme
        .iter_mut()
        .filter(|b| b.body.contains("cargo install"))
    {
        shell.run("README install the native CLI", &block.body)?;
    }
    let clone = take(&mut guide, "sh", "git clone")?;
    let clone = fill(
        &clone,
        "<URL of the repository, or the path of release.bundle>",
        &handover.join("origin.git").display().to_string(),
    )?;
    shell.run("guide 5: clone", &clone)?;
    shell.run(
        "receive the public key from the signer",
        &format!(
            "mkdir -p \"$HOME/release-trust\"\ncp '{}/release.pub' \"$HOME/release-trust/release.pub\"",
            handover.display()
        ),
    )?;
    let list = take(&mut guide, "sh", "SIGNER=")?;
    let list = fill(&list, "<email address of the signer>", OWNER)?;
    shell.run("guide 5: signer list", &list)?;
    shell.run(
        "guide 5: verify",
        &take(&mut guide, "sh", "release-verify")?,
    )?;
    // The guide says what to expect; a reader reads it, this run checks it.
    shell.run(
        "guide 5: expected result",
        "jq -e '.status == \"released\" and .reasons == []' \"$HOME/release-state/release-verify.json\"",
    )?;
    match guide.iter().find(|b| !b.taken) {
        Some(block) => Err(format!("block that no step took: {}", block.body)),
        None => Ok(()),
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode, docs, handover] = args.as_slice() else {
        return Err("usage: walk release|verify <docs> <handover>".to_owned());
    };
    let home = PathBuf::from(std::env::var("HOME").map_err(|e| e.to_string())?);
    let (docs, handover) = (Path::new(docs), Path::new(handover));
    match mode.as_str() {
        "release" => release(docs, handover, home),
        "verify" => verify(docs, handover, home),
        other => Err(format!("unknown mode {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_keep_their_section_and_lose_the_list_indent() {
        let found =
            blocks("## A\n### B\n- x\n\n  ```sh\n  one\n    two\n  ```\n## C\n```\n## D\n```\n");
        assert_eq!(found[0].section, "A / B");
        assert_eq!(found[0].body, "one\n  two\n");
        assert_eq!(
            (found[1].section.as_str(), found[1].body.as_str()),
            ("C / ", "## D\n")
        );
    }

    #[test]
    fn a_step_needs_exactly_one_block_and_takes_it_once() {
        let mut found = blocks("```sh\na one\n```\n```sh\na two\n```\n");
        assert!(take(&mut found, "sh", "a ").is_err());
        assert!(take(&mut found, "sh", "one").is_ok());
        assert!(take(&mut found, "sh", "one").is_err());
    }

    #[test]
    fn an_inline_command_is_read_from_prose_not_from_blocks() {
        let text = "```sh\nrun x\n```\nThen `run\ny --all` once.\n";
        assert_eq!(inline(text, "run").as_deref(), Ok("run y --all"));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("walk-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch directory");
        dir
    }

    #[test]
    fn an_audit_without_a_mock_inspection_is_an_error() {
        let audit = scratch("audit").join("evidence-audit.json");
        assert!(mocks_inspected(&audit).is_err());
        fs::write(&audit, "{}").expect("write");
        assert!(mocks_inspected(&audit).is_ok());
        fs::write(&audit, r#"{"reason":"no current mock inspection"}"#).expect("write");
        assert!(mocks_inspected(&audit).is_err());
    }

    #[test]
    fn a_key_directory_or_a_signing_tool_is_an_error() {
        let home = scratch("home");
        let path = home.as_os_str();
        assert!(holds_no_signing_key(&home, path).is_ok());
        let tool = home.join("quoin");
        fs::write(&tool, "").expect("write");
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(holds_no_signing_key(&home, path).is_err());
        fs::remove_file(&tool).expect("remove");
        fs::create_dir(home.join(".ssh")).expect("mkdir");
        assert!(holds_no_signing_key(&home, path).is_err());
    }

    #[test]
    fn a_missing_placeholder_is_an_error() {
        assert!(fill("abc", "x", "y").is_err());
    }
}
