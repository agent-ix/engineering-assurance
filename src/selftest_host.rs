// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Runs shipped tests of the normal suite against this program (FR-118).

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command};
use engineering_assurance::producer_execution::__private::{
    EndedProcess, ProcessLimits, adopt_descendants, run_to_end,
};
use ix_cli_kit::evidence_kit::{
    self, AnomalySet, CaseResult, DocumentSource, RunRecord, Status, Tool, ValidationInputs,
    parse_functions,
};
use ix_trace_rs::implements;
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::verifier_tools::{absolute_search_path, find_executable};

/// Name of the command.
pub(crate) const CAPABILITY: &str = "selftest";

const VERSION: &str = engineering_assurance::PACKAGE_VERSION;
const TARGET: &str = env!("EA_TARGET");
/// The targets for which a release has runner files.
const RUNNER_TARGETS: [&str; 1] = ["x86_64-unknown-linux-gnu"];
const TEST_LIMIT: Duration = Duration::from_secs(60);
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
const EVIDENCE: &str = "spec/evidence";
/// The claimed functions of the tool evidence kit and their tests.
const FUNCTIONS: &str = include_str!("../selftest-kit.json");

struct ShippedTest {
    target: &'static str,
    id: &'static str,
    criteria: &'static [&'static str],
    programs: &'static [&'static str],
}

include!(concat!(env!("OUT_DIR"), "/selftest_embedded.rs"));

#[derive(Debug, Error)]
enum SelftestError {
    #[error(
        "unsupported-platform: the self-test runs only on Linux with the target {}; this program is built for {target}",
        RUNNER_TARGETS.join(", ")
    )]
    UnsupportedPlatform { target: String },
    #[error("the self-test has no test {0:?}; `selftest --list` names the tests")]
    CaseUnknown(String),
    #[error(
        "the run record has no destination: name a file with --out, or run in a repository that has {}/",
        EVIDENCE
    )]
    DestinationMissing,
    #[error("no cache folder is known: set EA_SELFTEST_CACHE_DIR, XDG_CACHE_HOME or HOME")]
    CacheUnknown,
    #[error("cannot write in the temporary folder {}: {detail}; set TMPDIR", .folder.display())]
    TemporaryFolder { folder: PathBuf, detail: String },
    #[error("cannot find and end the processes that a test starts: {0}")]
    CleanupUnavailable(String),
    #[error("cannot read the version of this program: {0}")]
    VersionUnreadable(String),
    #[error(
        "the self-test runner is not installed: extract {asset} of release v{} into {}; `selftest` makes no network request and started no test",
        VERSION,
        .folder.display()
    )]
    RunnerMissing { asset: String, folder: PathBuf },
    #[error("the self-test runner {} cannot be used: {detail}", .runner.display())]
    RunnerUnusable { runner: PathBuf, detail: String },
    #[error("cannot write the run record {}: {detail}", .path.display())]
    RecordUnwritable { path: PathBuf, detail: String },
    #[error(
        "--kit {} exists or names the record file; name a new file",
        .0.display()
    )]
    KitExists(PathBuf),
    #[error("cannot write the kit {}: {detail}", .path.display())]
    KitUnwritable { path: PathBuf, detail: String },
}

impl SelftestError {
    const fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedPlatform { .. } => "selftest_unsupported_platform",
            Self::CaseUnknown(_) => "selftest_case_unknown",
            Self::DestinationMissing => "selftest_destination_missing",
            Self::CacheUnknown => "selftest_cache_unknown",
            Self::TemporaryFolder { .. } => "selftest_temporary_folder_unwritable",
            Self::CleanupUnavailable(_) => "selftest_process_cleanup_unavailable",
            Self::VersionUnreadable(_) => "selftest_version_unreadable",
            Self::RunnerMissing { .. } => "selftest_runner_missing",
            Self::RunnerUnusable { .. } => "selftest_runner_unusable",
            Self::RecordUnwritable { .. } => "selftest_record_unwritable",
            Self::KitExists(_) => "selftest_kit_exists",
            Self::KitUnwritable { .. } => "selftest_kit_unwritable",
        }
    }
}

/// The definition of `selftest`.
pub(crate) fn command() -> Command {
    Command::new(CAPABILITY)
        .about("List or run the shipped tests against this installed program")
        .arg(
            Arg::new("list")
                .long("list")
                .action(ArgAction::SetTrue)
                .help("Print the test ids"),
        )
        .arg(
            Arg::new("run")
                .long("run")
                .action(ArgAction::SetTrue)
                .help("Run the tests with the installed runner files and retain a run record"),
        )
        .group(ArgGroup::new("mode").args(["list", "run"]).required(true))
        .arg(
            Arg::new("case")
                .long("case")
                .value_name("ID")
                .action(ArgAction::Append)
                .conflicts_with("list")
                .help("Run only this test; may be repeated"),
        )
        .arg(
            Arg::new("out")
                .long("out")
                .value_name("PATH")
                .value_parser(clap::value_parser!(PathBuf))
                .conflicts_with("list")
                .help("Write the run record to this file and not to standard output"),
        )
        .arg(
            Arg::new("kit")
                .long("kit")
                .value_name("PATH")
                .value_parser(clap::value_parser!(PathBuf))
                .conflicts_with("list")
                .help("Also write the tool evidence kit to this new file"),
        )
}

/// Runs `selftest` and prints its result.
#[implements("FR-118-AC-1", "FR-118-AC-5", "FR-118-AC-12", "FR-118-AC-17")]
pub(crate) fn run(arguments: &ArgMatches) -> ExitCode {
    let (bytes, not_passed) = if arguments.get_flag("list") {
        let mut listing = expected_tests().join("\n");
        listing.push('\n');
        (Some(listing.into_bytes()), Vec::new())
    } else {
        match run_tests(arguments) {
            Ok(completed) => (completed.output, completed.not_passed),
            Err(error) => return crate::emit_error(CAPABILITY, error.code(), &error.to_string()),
        }
    };
    if let Some(bytes) = bytes
        && let Err(error) = ix_cli_kit::streams::write_primary_stdout(&bytes)
    {
        eprintln!("failed to write the self-test output: {error}");
        return ExitCode::from(2);
    }
    if not_passed.is_empty() {
        return ExitCode::SUCCESS;
    }
    eprintln!("not passed: {}", not_passed.join(", "));
    ExitCode::from(1)
}

struct Completed {
    /// The record, when it goes to standard output.
    output: Option<Vec<u8>>,
    not_passed: Vec<String>,
}

fn run_tests(arguments: &ArgMatches) -> Result<Completed, SelftestError> {
    supported_platform(std::env::consts::OS, TARGET)?;
    let requested = arguments
        .get_many::<String>("case")
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let selected = select(SHIPPED_TESTS, &requested)?;
    let destination = Destination::choose(arguments.get_one::<PathBuf>("out"))?;
    let kit = arguments.get_one::<PathBuf>("kit");
    if let Some(kit) = kit {
        require_new_kit(kit, arguments.get_one::<PathBuf>("out"))?;
    }
    let runners = runner_folder()?;
    probe_temporary_folder()?;
    adopt_descendants().map_err(|error| SelftestError::CleanupUnavailable(error.to_string()))?;

    let program = std::env::current_exe()
        .map_err(|error| SelftestError::VersionUnreadable(error.to_string()))?;
    let session = Session {
        runners,
        program,
        search: absolute_search_path(&std::env::var_os("PATH").unwrap_or_default()),
        limit: TEST_LIMIT,
    };
    let tool_version = session.version()?;
    session.require_runners(&selected)?;
    let results = session.run_all(&selected);

    let timestamp = OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .expect("the current time has an RFC 3339 form");
    let (path, retained_location) = destination.locate(&timestamp);
    let unwritable = |detail: String| SelftestError::RecordUnwritable {
        path: path.clone(),
        detail,
    };
    let record = run_record(&tool_version, &timestamp, results, &retained_location);
    let mut bytes = ix_cli_kit::json::encode(&record, true)
        .map_err(|error| unwritable(error.to_string()))?
        .into_bytes();
    bytes.push(b'\n');
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&path, &bytes))
        .map_err(|error| unwritable(error.to_string()))?;
    if let Some(kit) = kit {
        write_kit(kit, &record)?;
    }
    Ok(Completed {
        output: matches!(destination, Destination::Store(_)).then_some(bytes),
        not_passed: record
            .results
            .iter()
            .filter(|result| result.status != Status::Pass)
            .map(|result| result.id.clone())
            .collect(),
    })
}

#[implements("FR-118-AC-11")]
fn supported_platform(os: &str, target: &str) -> Result<(), SelftestError> {
    if os == "linux" && RUNNER_TARGETS.contains(&target) {
        return Ok(());
    }
    Err(SelftestError::UnsupportedPlatform {
        target: target.to_owned(),
    })
}

fn expected_tests() -> Vec<&'static str> {
    SHIPPED_TESTS.iter().map(|test| test.id).collect()
}

/// The requested tests in list order, or all when none is requested.
#[implements("FR-118-AC-6")]
fn select<'a>(
    tests: &'a [ShippedTest],
    requested: &[&str],
) -> Result<Vec<&'a ShippedTest>, SelftestError> {
    if let Some(unknown) = requested
        .iter()
        .find(|id| tests.iter().all(|test| test.id != **id))
    {
        return Err(SelftestError::CaseUnknown((*unknown).to_owned()));
    }
    Ok(tests
        .iter()
        .filter(|test| requested.is_empty() || requested.contains(&test.id))
        .collect())
}

/// Where the run record goes.
enum Destination {
    /// The evidence folder of the repository, the nearest one above the caller.
    Store(PathBuf),
    /// The file that `--out` names, with its name as text.
    File(PathBuf, String),
}

impl Destination {
    fn choose(out: Option<&PathBuf>) -> Result<Self, SelftestError> {
        if let Some(path) = out {
            // `file_name` reads `results/` as the file `results`.
            let text = path.as_os_str().as_encoded_bytes();
            let folder = text.ends_with(b"/") || text.ends_with(b"/.") || path.is_dir();
            return path
                .file_name()
                .filter(|_| !folder)
                .and_then(OsStr::to_str)
                .map(|name| Self::File(path.clone(), name.to_owned()))
                .ok_or(SelftestError::DestinationMissing);
        }
        std::env::current_dir()
            .ok()
            .and_then(|start| {
                start
                    .ancestors()
                    .map(|folder| folder.join(EVIDENCE))
                    .find(|folder| folder.is_dir())
            })
            .map(Self::Store)
            .ok_or(SelftestError::DestinationMissing)
    }

    /// The path to write, and the location the record states. A record can be
    /// given to others, so it never states a folder of this machine.
    #[implements("FR-118-AC-13")]
    fn locate(&self, timestamp: &str) -> (PathBuf, String) {
        match self {
            Self::File(path, name) => (path.clone(), name.clone()),
            Self::Store(evidence) => {
                let name = timestamp
                    .chars()
                    .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
                    .collect::<String>();
                let below = format!("runs/SELFTEST/{name}.json");
                (evidence.join(&below), format!("{EVIDENCE}/{below}"))
            }
        }
    }
}

#[implements("FR-122-AC-3")]
fn require_new_kit(kit: &Path, out: Option<&PathBuf>) -> Result<(), SelftestError> {
    let absolute = |path: &Path| std::path::absolute(path).ok();
    // A link that leads nowhere is also something that is there.
    if fs::symlink_metadata(kit).is_ok() || out.is_some_and(|out| absolute(out) == absolute(kit)) {
        return Err(SelftestError::KitExists(kit.to_owned()));
    }
    Ok(())
}

/// Renders the kit of one run and writes it to a new file.
#[implements("FR-122-AC-1", "FR-122-AC-2", "FR-122-AC-4")]
fn write_kit(path: &Path, record: &RunRecord) -> Result<(), SelftestError> {
    let unwritable = |detail: String| SelftestError::KitUnwritable {
        path: path.to_owned(),
        detail,
    };
    let kit = render_kit(record).map_err(|error| unwritable(error.to_string()))?;
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::File::create_new(path))
        .and_then(|mut file| file.write_all(kit.as_bytes()))
        .map_err(|error| unwritable(error.to_string()))
}

fn render_kit(record: &RunRecord) -> Result<String, evidence_kit::KitError> {
    // The record states the whole `--version` line; the kit states the number.
    let mut record = record.clone();
    record.tool_version = record
        .tool_version
        .rsplit(' ')
        .next()
        .unwrap_or_default()
        .to_owned();
    let guide_url = format!(
        "https://github.com/agent-ix/engineering-assurance/blob/v{}/docs/how-to-run-the-self-tests.md",
        record.tool_version
    );
    let tool = Tool {
        name: "Engineering Assurance",
        program: engineering_assurance::PACKAGE_NAME,
        program_variable: "EA_SELFTEST_BINARY",
        guide_url: &guide_url,
        defect_note: "This release publishes no maintained list of known defects.",
        limits: &[
            "The tests run on Linux x86_64 only.",
            "The tests use the `git` and `ssh-keygen` of the caller's `PATH`, whose versions the record does not state for a passing test.",
        ],
    };
    let shipped = SHIPPED_TESTS
        .iter()
        .map(|test| evidence_kit::ShippedTest {
            target: test.target,
            id: test.id,
            criteria: test.criteria,
        })
        .collect::<Vec<_>>();
    let statements = CRITERION_STATEMENTS
        .iter()
        .map(|(id, statement)| ((*id).to_owned(), (*statement).to_owned()))
        .collect::<BTreeMap<_, _>>();
    evidence_kit::render(
        &tool,
        &record,
        &parse_functions(FUNCTIONS)?,
        &shipped,
        &statements,
    )
}

/// The folder that holds the runner files of this version and target.
#[implements("FR-118-AC-10", "FR-118-AC-20")]
fn runner_folder() -> Result<PathBuf, SelftestError> {
    let set = |name: &str| std::env::var_os(name).filter(|value: &OsString| !value.is_empty());
    let cache = set("EA_SELFTEST_CACHE_DIR")
        .or_else(|| set("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| Path::new(&home).join(".cache")))
        .ok_or(SelftestError::CacheUnknown)?;
    // The runners start in another folder, so a relative cache must not stay so.
    let cache = std::path::absolute(&cache).unwrap_or(cache);
    Ok(cache
        .join("engineering-assurance/selftest")
        .join(format!("v{VERSION}"))
        .join(TARGET))
}

fn runner_asset() -> String {
    format!("engineering-assurance-selftest-runner-v{VERSION}-{TARGET}.tar.gz")
}

/// Refuses an unusable temporary folder now. Later it would fail each test, and
/// the record would blame the program.
#[implements("FR-118-AC-20")]
fn probe_temporary_folder() -> Result<(), SelftestError> {
    TestFolder::new()
        .and_then(|folder| fs::write(folder.root.path().join("probe"), b"probe"))
        .map_err(|error| SelftestError::TemporaryFolder {
            folder: std::env::temp_dir(),
            detail: error.to_string(),
        })
}

/// The folder of one test, removed after it.
struct TestFolder {
    root: tempfile::TempDir,
    home: PathBuf,
    temporary: PathBuf,
}

impl TestFolder {
    fn new() -> std::io::Result<Self> {
        let root = tempfile::Builder::new()
            .prefix("ea-selftest-")
            .tempdir_in(std::path::absolute(std::env::temp_dir())?)?;
        let home = root.path().join("home");
        let temporary = root.path().join("tmp");
        fs::create_dir(&home)?;
        fs::create_dir(&temporary)?;
        Ok(Self {
            root,
            home,
            temporary,
        })
    }
}

/// What one run of the tests uses.
struct Session {
    runners: PathBuf,
    program: PathBuf,
    /// The absolute folders of the caller's `PATH`.
    search: OsString,
    limit: Duration,
}

impl Session {
    /// Starts `executable` with the closed environment of a test.
    #[implements("FR-118-AC-19")]
    fn start(
        &self,
        executable: &Path,
        arguments: &[&str],
        folder: &TestFolder,
    ) -> Result<EndedProcess, String> {
        let arguments = arguments.iter().map(OsStr::new).collect::<Vec<_>>();
        let started = Instant::now();
        run_to_end(
            executable.as_os_str(),
            &arguments,
            &folder.temporary,
            &[
                (OsStr::new("HOME"), folder.home.as_os_str()),
                (OsStr::new("TMPDIR"), folder.temporary.as_os_str()),
                (OsStr::new("PATH"), self.search.as_os_str()),
                (OsStr::new("EA_SELFTEST_BINARY"), self.program.as_os_str()),
            ],
            ProcessLimits {
                timeout: self.limit,
                max_output_bytes: MAX_OUTPUT_BYTES,
            },
        )
        .map_err(|error| {
            // A process that outlives the cleanup is reported as such, and the
            // time limit is still the cause.
            if started.elapsed() >= self.limit {
                format!("{}; {error}", self.timeout())
            } else {
                error.to_string()
            }
        })
    }

    /// Starts `executable` for a line of information about it.
    fn inspect(&self, executable: &Path, arguments: &[&str]) -> Result<EndedProcess, String> {
        let folder = TestFolder::new().map_err(|error| error.to_string())?;
        let ended = self.start(executable, arguments, &folder)?;
        match (ended.status, ended.truncated) {
            (None, _) => Err(self.timeout()),
            (_, Some(stream)) => Err(format!("too much {stream}")),
            (Some(status), None) if status.success() => Ok(ended),
            (Some(status), None) => Err(format!(
                "{status}: {}",
                String::from_utf8_lossy(&ended.stderr).trim_end()
            )),
        }
    }

    fn timeout(&self) -> String {
        format!("timeout after {} seconds", self.limit.as_secs())
    }

    fn version(&self) -> Result<String, SelftestError> {
        let ended = self
            .inspect(&self.program, &["--version"])
            .map_err(SelftestError::VersionUnreadable)?;
        String::from_utf8(ended.stdout)
            .ok()
            .and_then(|text| text.strip_suffix('\n').map(str::to_owned))
            .filter(|line| !line.is_empty() && !line.contains('\n'))
            .ok_or_else(|| SelftestError::VersionUnreadable("it is not one line of text".into()))
    }

    /// Checks, before a test starts, that each runner is there and has its tests.
    #[implements("FR-118-AC-9", "FR-118-AC-10")]
    fn require_runners(&self, selected: &[&ShippedTest]) -> Result<(), SelftestError> {
        let targets = selected
            .iter()
            .map(|test| test.target)
            .collect::<BTreeSet<_>>();
        if targets
            .iter()
            .any(|target| fs::symlink_metadata(self.runners.join(target)).is_err())
        {
            return Err(SelftestError::RunnerMissing {
                asset: runner_asset(),
                folder: self.runners.clone(),
            });
        }
        for target in targets {
            let runner = self.runners.join(target);
            let unusable = |detail: String| SelftestError::RunnerUnusable {
                runner: runner.clone(),
                detail,
            };
            if !is_executable_file(&runner) {
                return Err(unusable("it is not a regular executable file".to_owned()));
            }
            let ended = self
                .inspect(&runner, &["--list", "--format", "terse"])
                .map_err(|error| unusable(format!("it cannot list its tests: {error}")))?;
            let listing = String::from_utf8_lossy(&ended.stdout);
            let held = listing
                .lines()
                .filter_map(|line| line.strip_suffix(": test"))
                .collect::<BTreeSet<_>>();
            if let Some(test) = selected
                .iter()
                .find(|test| test.target == target && !held.contains(test.id))
            {
                return Err(unusable(format!("it has no test {}", test.id)));
            }
        }
        Ok(())
    }

    fn run_all(&self, selected: &[&ShippedTest]) -> Vec<CaseResult> {
        selected
            .iter()
            .map(|test| {
                let (status, detail, stderr) = self.run_test(test);
                CaseResult {
                    id: test.id.to_owned(),
                    status,
                    criteria: test.criteria.iter().map(|id| (*id).to_owned()).collect(),
                    detail,
                    stderr: String::from_utf8_lossy(&stderr).into_owned(),
                }
            })
            .collect()
    }

    #[implements(
        "FR-118-AC-4",
        "FR-118-AC-5",
        "FR-118-AC-7",
        "FR-118-AC-8",
        "FR-118-AC-16"
    )]
    fn run_test(&self, test: &ShippedTest) -> (Status, String, Vec<u8>) {
        let absent = test
            .programs
            .iter()
            .copied()
            .filter(|program| find_executable(program, &self.search).is_none())
            .collect::<Vec<_>>();
        if !absent.is_empty() {
            let detail = format!("not in an absolute folder of PATH: {}", absent.join(", "));
            return (Status::NotExecuted, detail, Vec::new());
        }
        let ended = TestFolder::new()
            .map_err(|error| format!("cannot make the folder of the test: {error}"))
            .and_then(|folder| {
                self.start(
                    &self.runners.join(test.target),
                    &["--exact", test.id, "--test-threads=1"],
                    &folder,
                )
            });
        let ended = match ended {
            Ok(ended) => ended,
            Err(detail) => return (Status::Error, detail, Vec::new()),
        };
        let (status, mut detail) = self.judge(test.id, &ended);
        if status == Status::Fail {
            for program in test.programs {
                detail.push('\n');
                detail.push_str(&self.program_version(program));
            }
        }
        (status, detail, ended.stderr)
    }

    /// The status of an ended test, from its exit status and its own report.
    fn judge(&self, id: &str, ended: &EndedProcess) -> (Status, String) {
        let Some(exit) = ended.status else {
            return (Status::Error, self.timeout());
        };
        if let Some(stream) = ended.truncated {
            let detail = format!("the test wrote more than {MAX_OUTPUT_BYTES} bytes to {stream}");
            return (Status::Error, detail);
        }
        let report = String::from_utf8_lossy(&ended.stdout);
        let outcomes = report
            .lines()
            .filter_map(|line| line.strip_prefix("test ")?.split_once(" ... "))
            .collect::<Vec<_>>();
        if exit.success() && outcomes == [(id, "ok")] {
            return (Status::Pass, String::new());
        }
        // The report of a failed test repeats what the test printed, which may
        // look like further outcomes.
        let failed =
            exit.code().is_some_and(|code| code != 0) && outcomes.first() == Some(&(id, "FAILED"));
        if failed {
            return (Status::Fail, format!("{exit}\n{}", report.trim_end()));
        }
        let detail = format!(
            "the runner did not report one outcome of this test that agrees with its {exit}\n{}",
            report.trim_end()
        );
        (Status::Error, detail)
    }

    /// The version that a needed program states. `ssh-keygen` states none, so
    /// this asks the `ssh` in the same folder, which is of the same release.
    fn program_version(&self, program: &str) -> String {
        let Some(path) = find_executable(program, &self.search) else {
            return format!("{program}: no longer on PATH");
        };
        let (asked, argument) = if program == "ssh-keygen" {
            (path.with_file_name("ssh"), "-V")
        } else {
            (path.clone(), "--version")
        };
        let version = self
            .inspect(&asked, &[argument])
            .ok()
            .and_then(|ended| {
                [ended.stdout, ended.stderr]
                    .iter()
                    .map(|bytes| String::from_utf8_lossy(bytes).trim().to_owned())
                    .find(|text| !text.is_empty())
            })
            .unwrap_or_else(|| "version unknown".to_owned());
        format!("{program}: {} ({version})", path.display())
    }
}

/// Whether `path` is a file itself, and not a link, that can be executed.
fn is_executable_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            metadata.is_file()
        }
    })
}

/// The run record. A reader refuses a member it does not know.
#[implements("FR-118-AC-13", "FR-118-AC-14")]
fn run_record(
    tool_version: &str,
    timestamp: &str,
    results: Vec<CaseResult>,
    retained_location: &str,
) -> RunRecord {
    RunRecord {
        schema_version: 1,
        tool: engineering_assurance::PACKAGE_NAME.to_owned(),
        tool_version: tool_version.to_owned(),
        os: std::env::consts::OS.to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        suite: "SELFTEST".to_owned(),
        timestamp: timestamp.to_owned(),
        results,
        expected_tests: expected_tests().into_iter().map(str::to_owned).collect(),
        retained_location: retained_location.to_owned(),
        validation_inputs: validation_inputs(VALIDATION_INPUTS),
        anomaly_set: anomaly_set(tool_version, ANOMALIES),
    }
}

#[implements("FR-118-AC-15")]
fn validation_inputs(embedded: Option<&[(&str, &str)]>) -> ValidationInputs {
    ValidationInputs {
        provided: embedded.is_some(),
        documents: documents(embedded),
    }
}

#[implements("FR-118-AC-15")]
fn anomaly_set(producer_version: &str, embedded: Option<&[(&str, &str)]>) -> AnomalySet {
    AnomalySet {
        provided: embedded.is_some(),
        producer_version: producer_version.to_owned(),
        documents: documents(embedded),
    }
}

fn documents(embedded: Option<&[(&str, &str)]>) -> Vec<DocumentSource> {
    embedded
        .unwrap_or_default()
        .iter()
        .map(|(path, raw)| DocumentSource {
            path: (*path).to_owned(),
            raw: (*raw).to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use std::process::Command;

    use ix_trace_rs::trace;
    use serde_json::{Value, json};

    use super::*;

    #[cfg(target_os = "linux")]
    const fn test(id: &'static str) -> ShippedTest {
        ShippedTest {
            target: "scripted",
            id,
            criteria: &["FR-118-AC-7"],
            programs: &[],
        }
    }

    #[test]
    #[trace("FR-118-AC-11")]
    fn only_linux_with_a_released_target_can_run() {
        assert!(supported_platform("linux", "x86_64-unknown-linux-gnu").is_ok());
        for (os, target) in [
            ("macos", "aarch64-apple-darwin"),
            ("windows", "x86_64-pc-windows-msvc"),
            ("linux", "aarch64-unknown-linux-gnu"),
            ("linux", "x86_64-unknown-linux-musl"),
        ] {
            let error = supported_platform(os, target).expect_err(target);
            assert_eq!(error.code(), "selftest_unsupported_platform");
            let message = error.to_string();
            assert!(message.starts_with("unsupported-platform"), "{message}");
            assert!(message.contains(target), "{message}");
        }
    }

    #[test]
    #[trace("FR-118-AC-14")]
    fn a_record_without_results_still_names_every_shipped_test() {
        let record = run_record(
            "engineering-assurance 1.2.3",
            "now",
            Vec::new(),
            "record.json",
        );
        let record = serde_json::to_value(record).expect("record");
        assert_eq!(record["results"], json!([]));
        assert_eq!(record["expectedTests"], json!(expected_tests()));
        assert_ne!(expected_tests(), [] as [&str; 0]);
    }

    #[test]
    #[trace("FR-118-AC-15")]
    fn an_absent_set_differs_from_an_empty_one() {
        type Case<'a> = (Option<&'a [(&'a str, &'a str)]>, bool, Value);
        const VERSION: &str = "engineering-assurance 1.2.3";
        const DOCUMENTS: [(&str, &str); 1] = [("AN-009.md", "---\nid: AN-009\n---\n")];
        let documents = json!([{"path": "AN-009.md", "raw": "---\nid: AN-009\n---\n"}]);
        let cases: [Case; 3] = [
            (None, false, json!([])),
            (Some(&[]), true, json!([])),
            (Some(&DOCUMENTS), true, documents),
        ];
        for (embedded, provided, documents) in cases {
            assert_eq!(
                serde_json::to_value(anomaly_set(VERSION, embedded)).expect("set"),
                json!({"provided": provided, "producerVersion": VERSION, "documents": documents})
            );
            assert_eq!(
                serde_json::to_value(validation_inputs(embedded)).expect("inputs"),
                json!({"provided": provided, "documents": documents})
            );
        }
    }

    /// Reaping children changes the whole process, so the body runs in a second
    /// process of this test executable that holds no other test.
    #[cfg(target_os = "linux")]
    #[test]
    #[trace("FR-118-AC-7")]
    fn a_child_in_its_own_session_that_holds_the_output_ends_at_the_limit() {
        const ALONE: &str = "EA_TEST_SELFTEST_ALONE";
        if std::env::var_os(ALONE).is_some() {
            run_a_test_past_its_limit();
            return;
        }
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "selftest_host::tests::a_child_in_its_own_session_that_holds_the_output_ends_at_the_limit",
                "--test-threads=1",
            ])
            .env(ALONE, "1")
            .output()
            .expect("the test executable starts");
        let report = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{report}");
        assert!(report.contains("1 passed"), "{report}");
    }

    #[cfg(target_os = "linux")]
    fn run_a_test_past_its_limit() {
        use std::os::unix::fs::PermissionsExt;

        static TESTS: [ShippedTest; 2] = [test("slow"), test("next")];
        let folder = tempfile::tempdir().expect("folder");
        let pid = folder.path().join("child.pid");
        let runner = folder.path().join("scripted");
        // `setsid` puts the child in its own session and process group. It
        // inherits both output pipes and would hold them for five minutes.
        fs::write(
            &runner,
            format!(
                "#!/bin/sh\n\
                 if [ \"$2\" = next ]; then echo 'test next ... ok'; exit 0; fi\n\
                 echo 'before the limit' >&2\n\
                 setsid sh -c 'echo $$ > \"{}\"; exec sleep 300' &\n\
                 sleep 300\n",
                pid.display()
            ),
        )
        .expect("runner");
        fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).expect("mode");

        adopt_descendants().expect("this process can reap its descendants");
        let session = Session {
            runners: folder.path().to_owned(),
            program: runner.clone(),
            search: absolute_search_path(&std::env::var_os("PATH").expect("PATH")),
            limit: Duration::from_secs(3),
        };
        let started = Instant::now();
        let results = session.run_all(&TESTS.iter().collect::<Vec<_>>());
        let elapsed = started.elapsed();

        let child = fs::read_to_string(&pid).expect("the child ran in its own session");
        assert!(
            !Path::new("/proc").join(child.trim()).exists(),
            "the child {child} outlived the test"
        );
        assert!(elapsed < Duration::from_secs(30), "waited {elapsed:?}");
        assert_eq!(results[0].status, Status::Error);
        assert!(
            results[0].detail.contains("timeout"),
            "{}",
            results[0].detail
        );
        assert_eq!(results[0].stderr, "before the limit\n");
        assert_eq!(results[1].status, Status::Pass, "{}", results[1].detail);
    }
}
