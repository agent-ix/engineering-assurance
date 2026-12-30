// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Pure content-rights classification over caller-supplied paths and bytes.
//!
//! This module owns no repository enumeration, filesystem access, environment
//! access, child program, network, clock, package, or publication behavior.

use std::{fmt, sync::LazyLock};

use crate::identifiers::{
    CYCLONEDX_PREDICATE, GITHUB_ACTIONS_ISSUER, GITHUB_ORIGIN, PROVENANCE_PREDICATE,
    STATEMENT_V1_TYPE, TEST_RESULT_PREDICATE, VERIFICATION_SUMMARY_PREDICATE,
};
use ix_trace_rs::implements;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use unicode_casefold::UnicodeCaseFold;

const MAX_TEXT_BYTES: usize = 512_000;

const TEXT_SUFFIXES: &[&str] = &[
    "", ".cfg", ".css", ".html", ".js", ".json", ".lock", ".md", ".mod", ".mjs", ".py", ".rs",
    ".sh", ".toml", ".ts", ".tsp", ".txt", ".yaml", ".yml",
];

const FORBIDDEN_SUFFIXES: &[&str] = &[
    ".doc", ".docx", ".epub", ".gif", ".jpg", ".jpeg", ".ods", ".odt", ".pdf", ".png", ".ppt",
    ".pptx", ".xls", ".xlsx", ".zip",
];

/// Schema files the module exports through its semantic contract; each names
/// its own `$id` and the 2020-12 draft URL, which the URL allowlist admits.
///
/// This repeats the `data_schema` files of `engineering_assurance/manifest.yaml`
/// on purpose (this library reads no manifest); `tests/semantic_exports.rs`
/// asserts the two lists agree, so a drift fails a test instead of the scan.
const SEMANTIC_EXPORT_SCHEMAS: &[&str] = &[
    "campaign-enum.schema.json",
    "campaign-value.schema.json",
    "assurance-profile-frontmatter.schema.json",
    "measurement-plan-frontmatter.schema.json",
    "architecture-description-frontmatter.schema.json",
    "component-assurance-contract-frontmatter.schema.json",
    "assurance-argument-frontmatter.schema.json",
    "release-frontmatter.schema.json",
];

const PRIVATE_CONTROL_SCHEMAS: &[&str] = &[
    "control-period-request-v2.schema.json",
    "control-period-selection-v1.schema.json",
    "control-period-report-v2.schema.json",
    "access-review-verification-projection-v1.schema.json",
];
const ASSURANCE_TYPESPEC_SOURCE: &str = "engineering_assurance/typespec/main.tsp";

const SEMANTIC_POLICY_FILES: &[&str] = &[
    "AGENTS.md",
    "CONTENT_RIGHTS.md",
    "content-rights.yaml",
    "src/content_rights.rs",
    "tests/content_rights_parity.rs",
];

const FR_017_SPEC: &str =
    include_str!("../spec/functional/FR-017-rust-evaluation-and-qualification.md");
const TEST_TOOL_DOWNLOAD_REGISTRY_PATH: &str = "spec/test-tool-downloads.json";
const TEST_TOOL_DOWNLOAD_REGISTRY_JSON: &str = include_str!("../spec/test-tool-downloads.json");
const RELEASE_TOOL_DOWNLOAD_REGISTRY_PATH: &str = "spec/release-tool-downloads.json";
const RELEASE_TOOL_DOWNLOAD_REGISTRY_JSON: &str =
    include_str!("../spec/release-tool-downloads.json");
const TEST_TOOL_DOWNLOAD_REGISTRY_PROTOCOL: &str =
    "engineering-assurance.test-tool-download-registry/v1";
const APPROVED_SYFT_ID: &str = "syft-linux-amd64";
const APPROVED_SYFT_REPOSITORY: &str = "anchore/syft";
const APPROVED_SYFT_VERSION: &str = "1.58.0";
const APPROVED_SYFT_URL: &str = concat!(
    "https:",
    "//github.com/anchore/syft/releases/download/v1.58.0/syft_1.58.0_linux_amd64.tar.gz"
);
const APPROVED_SYFT_SHA256: &str =
    "8bf6b1b9f1cd0b9eaca595f8f4b45f5d2815850a5b0f78d31fac0023772d24e8";
const APPROVED_SYFT_LICENSE: &str = "Apache-2.0";
const APPROVED_SYFT_RIGHTS_OWNER: &str = "Anchore";
const APPROVED_SYFT_PURPOSE: &str =
    "Run the Syft producer conformance tests for FR-038 and FR-039.";
const APPROVED_SYFT_CONSUMER_PATH: &str = "scripts/install-test-syft.sh";
const APPROVED_OPENSSH_RELEASE_URLS: [&str; 3] = [
    concat!(
        "https:",
        "//cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-10.6p2.tar.gz"
    ),
    concat!(
        "https:",
        "//cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-10.6p2.tar.gz.asc"
    ),
    concat!(
        "https:",
        "//cdn.openbsd.org/pub/OpenBSD/OpenSSH/RELEASE_KEY.asc"
    ),
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestToolDownloadRegistry {
    protocol: String,
    entries: Vec<TestToolDownloadEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestToolDownloadEntry {
    id: String,
    source_repository: String,
    version: String,
    source_url: String,
    artifact_sha256: String,
    license: String,
    rights_owner: String,
    purpose: String,
    consumer_paths: Vec<String>,
}

static TEST_TOOL_DOWNLOAD_REGISTRY: LazyLock<Result<TestToolDownloadRegistry, ContentRightsError>> =
    LazyLock::new(|| parse_test_tool_download_registry(TEST_TOOL_DOWNLOAD_REGISTRY_JSON.as_bytes()));

#[derive(Debug)]
struct OfficialClauseSourceRule {
    wheel_member: Option<String>,
    npm_member: String,
    url: String,
}

static OFFICIAL_CLAUSE_SOURCE_RULES: LazyLock<Option<Vec<OfficialClauseSourceRule>>> =
    LazyLock::new(|| parse_official_clause_source_rules(FR_017_SPEC));

/// Whether a candidate tree entry is a regular file or symbolic link.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContentEntryKind {
    /// A regular file whose bytes can be classified.
    File,
    /// A symbolic link, which is rejected without following it.
    SymbolicLink,
}

/// Closed content-rights finding taxonomy.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContentRightsCategory {
    /// The caller supplied an unsafe or non-normalized relative path.
    PathInvalid,
    /// A candidate tree entry is a symbolic link.
    SymbolicLink,
    /// A suffix is explicitly forbidden by the publication policy.
    ForbiddenFileType,
    /// A suffix has no reviewed text or forbidden disposition.
    UnreviewedFileType,
    /// A non-license text file exceeds the fixed byte ceiling.
    OversizedTextFile,
    /// A candidate contains a NUL byte.
    BinaryControlPayload,
    /// A candidate is not valid UTF-8.
    NonUtf8Content,
    /// A candidate contains a Git LFS pointer rather than owned bytes.
    GitLfsPointer,
    /// A line exposes a Unix workstation location.
    UnixWorkstationLocation,
    /// A line exposes a root-user workstation location.
    RootWorkstationLocation,
    /// A line exposes a Windows workstation location.
    WindowsWorkstationLocation,
    /// A line exposes a tilde-relative workstation location.
    TildeWorkstationLocation,
    /// A line names an external publication identifier.
    ExternalPublicationIdentifier,
    /// A line appears to contain an external rule inventory.
    ExternalRuleInventory,
    /// A line appears to contain an applicability matrix.
    ApplicabilityMatrix,
    /// A line appears to contain an external crosswalk.
    ExternalCrosswalk,
    /// A line appears to contain legal-review material.
    LegalReviewMaterial,
    /// A line contains an external URL not admitted at that path.
    UnapprovedExternalUrl,
    /// A line contains a long encoded payload.
    EncodedPayload,
    /// A line contains a caller-supplied protected token.
    ProtectedLocalToken,
}

impl ContentRightsCategory {
    /// Return the retained human-readable category spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PathInvalid => "invalid path",
            Self::SymbolicLink => "symbolic link",
            Self::ForbiddenFileType => "forbidden file type",
            Self::UnreviewedFileType => "unreviewed file type",
            Self::OversizedTextFile => "oversized text file",
            Self::BinaryControlPayload => "binary control payload",
            Self::NonUtf8Content => "non-UTF-8 content",
            Self::GitLfsPointer => "Git LFS pointer",
            Self::UnixWorkstationLocation => "unix workstation location",
            Self::RootWorkstationLocation => "root workstation location",
            Self::WindowsWorkstationLocation => "windows workstation location",
            Self::TildeWorkstationLocation => "tilde workstation location",
            Self::ExternalPublicationIdentifier => "external publication identifier",
            Self::ExternalRuleInventory => "external rule inventory",
            Self::ApplicabilityMatrix => "applicability matrix",
            Self::ExternalCrosswalk => "external crosswalk",
            Self::LegalReviewMaterial => "legal review material",
            Self::UnapprovedExternalUrl => "unapproved external URL",
            Self::EncodedPayload => "encoded payload",
            Self::ProtectedLocalToken => "protected local token",
        }
    }
}

impl fmt::Display for ContentRightsCategory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One content-rights finding that never carries the rejected source bytes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContentRightsFinding {
    /// Normalized repository-relative path, absent when the supplied path is unsafe.
    pub path: Option<String>,
    /// One-based logical line number, or zero for a whole-file finding.
    pub line: usize,
    /// Closed reason the candidate cannot enter the publishable boundary.
    pub category: ContentRightsCategory,
}

/// Typed failure from the pure content-rights boundary.
#[derive(Debug, Error)]
pub enum ContentRightsError {
    /// One repository-owned regular expression failed to compile.
    #[error("content-rights policy pattern is invalid")]
    InvalidPolicyPattern,
    /// The repository-owned pinned test-tool registry is malformed.
    #[error("test-tool download registry is invalid")]
    InvalidTestToolDownloadRegistry,
    /// A closed content-rights result could not be serialized.
    #[error("content-rights result serialization failed: {0}")]
    Serialization(serde_json::Error),
}

impl ContentRightsError {
    /// Return the stable machine category for this library failure.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidPolicyPattern => "content_rights_policy_invalid",
            Self::InvalidTestToolDownloadRegistry => "test_tool_download_registry_invalid",
            Self::Serialization(_) => "content_rights_result_serialization_failed",
        }
    }
}

/// Protocol discriminator for a complete selected-tree result.
pub const CONTENT_RIGHTS_TREE_PROTOCOL: &str =
    "engineering-assurance.content-rights-tree-result/v1";

/// Closed selected-tree content-rights outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContentRightsTreeOutcome {
    /// No selected entry produced a finding.
    Accepted,
    /// At least one selected entry produced a finding.
    Withheld,
}

/// Deterministic result for one complete selected repository tree.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContentRightsTreeResult {
    protocol: &'static str,
    outcome: ContentRightsTreeOutcome,
    inspected_entries: usize,
    findings: Vec<ContentRightsFinding>,
}

impl ContentRightsTreeResult {
    /// Construct a result and canonicalize its finding population.
    #[must_use]
    pub fn new(inspected_entries: usize, mut findings: Vec<ContentRightsFinding>) -> Self {
        sort_findings(&mut findings);
        let outcome = if findings.is_empty() {
            ContentRightsTreeOutcome::Accepted
        } else {
            ContentRightsTreeOutcome::Withheld
        };
        Self {
            protocol: CONTENT_RIGHTS_TREE_PROTOCOL,
            outcome,
            inspected_entries,
            findings,
        }
    }

    /// Return the fixed result protocol discriminator.
    #[must_use]
    pub const fn protocol(&self) -> &'static str {
        self.protocol
    }

    /// Return the closed accepted or withheld outcome.
    #[must_use]
    pub const fn outcome(&self) -> ContentRightsTreeOutcome {
        self.outcome
    }

    /// Return the number of regular files and symbolic links inspected.
    #[must_use]
    pub const fn inspected_entries(&self) -> usize {
        self.inspected_entries
    }

    /// Return the canonical finding population.
    #[must_use]
    pub fn findings(&self) -> &[ContentRightsFinding] {
        &self.findings
    }

    /// Encode one newline-terminated machine result.
    ///
    /// # Errors
    ///
    /// Returns a typed error if serialization unexpectedly fails.
    pub fn to_json_line(&self) -> Result<Vec<u8>, ContentRightsError> {
        let mut encoded = serde_json::to_vec(self).map_err(ContentRightsError::Serialization)?;
        encoded.push(b'\n');
        Ok(encoded)
    }
}

struct Patterns {
    unix_workstation: Regex,
    root_workstation: Regex,
    windows_workstation: Regex,
    external_identifier: Regex,
    semantic: Vec<(ContentRightsCategory, Regex)>,
    url: Regex,
    disguised_url: Regex,
}

struct PolicyContext<'a> {
    path: &'a str,
    folded_tokens: &'a [String],
    semantic_checks: bool,
    patterns: &'a Patterns,
    registry: &'a TestToolDownloadRegistry,
}

impl Patterns {
    fn compile() -> Result<Self, regex::Error> {
        Ok(Self {
            unix_workstation: Regex::new(r#"/(?:home|Users)/[^/\s"'`]+"#)?,
            root_workstation: Regex::new(concat!("/", r"root(?:/|\b)"))?,
            windows_workstation: Regex::new(
                r"(?i)\b[A-Z]:[\\/](?:Users|Documents and Settings)[\\/]",
            )?,
            external_identifier: Regex::new(
                r"(?i)\b(?:ISO(?:[ /_-]*IEC)?|IEC|IEEE|NIST|NPR|ECSS|DO)[ /_:-]*\d+[A-Za-z]?(?:[-.:/]\d+)*\b",
            )?,
            semantic: vec![
                (
                    ContentRightsCategory::ExternalRuleInventory,
                    Regex::new(r"(?i)\b(?:rule|clause) inventory\b")?,
                ),
                (
                    ContentRightsCategory::ApplicabilityMatrix,
                    Regex::new(r"(?i)\bapplicability (?:matrix|table)\b")?,
                ),
                (
                    ContentRightsCategory::ExternalCrosswalk,
                    Regex::new(r"(?i)\b(?:standard|clause) crosswalk\b")?,
                ),
                (
                    ContentRightsCategory::LegalReviewMaterial,
                    Regex::new(r"(?i)\b(?:counsel package|legal advice)\b")?,
                ),
            ],
            url: Regex::new(r#"(?i)https?://[^\s)\]>"']+"#)?,
            // A URL written so that `url` above cannot see it: a literal that is
            // only a scheme or only the rest of an address, a placeholder
            // standing for either, or an escape of a scheme letter or slash.
            disguised_url: Regex::new(concat!(
                "(?i)",
                r#"["']https?:/?["']"#,
                r"|https?:\{",
                r#"|["']https?://["']\s*,"#,
                r#"|["']://[A-Za-z0-9{$]"#,
                r#"|["'](?:t{0,2}ps?:)?//[A-Za-z0-9-]+\.[A-Za-z]"#,
                r"|\{[A-Za-z0-9_]*\}://",
                r"|\{[A-Za-z0-9_]*\}:?//[A-Za-z0-9-]+\.",
                r"|\$\{?[A-Za-z_]+\}?://",
                r"|\\(?:u\{?0{0,2}68\}?|x68)t",
                r"|h\\(?:u\{?0{0,2}74\}?|x74)",
                r"|\\(?:u\{?0{0,2}2[fF]\}?|x2[fF])\\(?:u\{?0{0,2}2[fF]\}?|x2[fF])",
            ))?,
        })
    }
}

/// URL prefix of the semantic-core bundle this package extends. The manifest
/// no longer declares a semantic-core version, so any version is accepted.
const SEMANTIC_CORE_PREFIX: &str = concat!("https:", "//schemas.agent-ix.org/semantic-core/");

/// The identifier URIs source and workflow files may carry, by exact value.
const IDENTIFIER_URLS: [&str; 15] = [
    GITHUB_ORIGIN,
    "https://github.com/",
    "http://github.com/",
    "https://registry.npmjs.org",
    GITHUB_ACTIONS_ISSUER,
    STATEMENT_V1_TYPE,
    TEST_RESULT_PREDICATE,
    PROVENANCE_PREDICATE,
    VERIFICATION_SUMMARY_PREDICATE,
    CYCLONEDX_PREDICATE,
    "https://json-schema.org/draft/2020-12/schema",
    "https://json-schema.org/draft/2019-09/schema",
    "http://json-schema.org/draft-04/schema#",
    "http://json-schema.org/draft-07/schema",
    "https://json-schema.org/draft-07/schema",
];

/// Sources that intentionally split URL syntax. The disguised-spelling rule
/// does not apply to these files; complete URLs still pass the normal allowlist.
const SPLIT_LITERAL_PATHS: &[&str] = &[
    "src/content_rights.rs",
    // GitLab/SLSA protocol endpoints are assembled with concat! fragments so
    // the rights scanner continues to flag direct external URL literals.
    "src/release_provenance.rs",
    "src/release_provenance_host.rs",
    "src/release_tool_registry.rs",
    "tests/content_rights_parity.rs",
    "tests/content_rights_tree_cli.rs",
];

/// The first-party repositories that are public. Source may link into these
/// and no other first-party repository.
const PUBLIC_REPOSITORY_URLS: [&str; 6] = [
    "https://github.com/agent-ix/agent-plugins",
    "https://github.com/agent-ix/engineering-assurance",
    "https://github.com/agent-ix/ix-cli-kit",
    "https://github.com/agent-ix/ix-trace-rs",
    "https://github.com/agent-ix/qa-corpus",
    "https://github.com/agent-ix/quoin",
];

fn has_extension(path: &str, extensions: &[&str]) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extensions.contains(&extension))
}

/// True when `url` is `root` or continues it at a path, query or fragment
/// boundary.
fn is_at_or_below(url: &str, root: &str) -> bool {
    url.strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}

/// The host a URL addresses, without any user information or port.
fn url_host(url: &str) -> &str {
    let authority = url
        .split_once("://")
        .map_or("", |(_, rest)| rest)
        .split(['/', '?', '#', '\\'])
        .next()
        .unwrap_or_default();
    authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split([':', '{', ',', ';'])
        .next()
        .unwrap_or_default()
}

/// A URL on a name reserved for examples (RFC 2606), one naming a fictional
/// GitHub repository, or one into a public first-party repository.
fn is_fixture_url(url: &str) -> bool {
    let host = url_host(url);
    let reserved = [".invalid", ".test", ".example"]
        .iter()
        .any(|suffix| host.ends_with(suffix))
        || ["example.com", "example.org"].iter().any(|domain| {
            host.strip_suffix(domain)
                .is_some_and(|label| label.is_empty() || label.ends_with('.'))
        });
    reserved
        || url.starts_with("https://github.com/fictional/")
        || PUBLIC_REPOSITORY_URLS
            .iter()
            .any(|root| is_at_or_below(url, root))
}

static PATTERNS: LazyLock<Result<Patterns, regex::Error>> = LazyLock::new(Patterns::compile);

/// Classify one caller-supplied candidate without performing I/O.
///
/// Findings are sorted and deduplicated by path, line, and retained category
/// spelling. Rejected source text and protected token values are never returned.
///
/// # Errors
///
/// Returns [`ContentRightsError::InvalidPolicyPattern`] if a built-in policy
/// expression cannot initialize.
#[implements("FR-091-AC-2")]
pub fn inspect_content(
    path: &str,
    kind: ContentEntryKind,
    bytes: &[u8],
    protected_tokens: &[String],
) -> Result<Vec<ContentRightsFinding>, ContentRightsError> {
    let patterns = PATTERNS
        .as_ref()
        .map_err(|_| ContentRightsError::InvalidPolicyPattern)?;
    if !is_normalized_relative_path(path) {
        return Ok(vec![ContentRightsFinding {
            path: None,
            line: 0,
            category: ContentRightsCategory::PathInvalid,
        }]);
    }
    if let Some(category) = whole_file_finding(path, kind, bytes) {
        return Ok(vec![finding(path, 0, category)]);
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Ok(vec![finding(
            path,
            0,
            ContentRightsCategory::NonUtf8Content,
        )]);
    };
    let registry = TEST_TOOL_DOWNLOAD_REGISTRY
        .as_ref()
        .map_err(|_| ContentRightsError::InvalidTestToolDownloadRegistry)?;
    if path == TEST_TOOL_DOWNLOAD_REGISTRY_PATH
        && (bytes != TEST_TOOL_DOWNLOAD_REGISTRY_JSON.as_bytes()
            || validate_test_tool_download_registry(bytes).is_err())
    {
        return Ok(vec![finding(
            path,
            0,
            ContentRightsCategory::UnapprovedExternalUrl,
        )]);
    }
    if path == RELEASE_TOOL_DOWNLOAD_REGISTRY_PATH
        && (bytes != RELEASE_TOOL_DOWNLOAD_REGISTRY_JSON.as_bytes()
            || !release_tool_registry_is_valid(bytes))
    {
        return Ok(vec![finding(
            path,
            0,
            ContentRightsCategory::UnapprovedExternalUrl,
        )]);
    }
    let lfs_pointer = concat!(
        "version ",
        concat!("https:", "//git-lfs.github.com/spec/v1")
    );
    if text.starts_with(lfs_pointer) {
        return Ok(vec![finding(path, 1, ContentRightsCategory::GitLfsPointer)]);
    }

    let folded_tokens = protected_tokens
        .iter()
        .filter(|token| !token.trim().is_empty())
        .map(|token| token.case_fold().collect::<String>())
        .collect::<Vec<_>>();
    Ok(inspect_text_lines(
        path,
        text,
        &folded_tokens,
        patterns,
        registry,
    ))
}

/// Validate one candidate pinned test-tool registry against its closed shape.
///
/// # Errors
///
/// Returns [`ContentRightsError::InvalidTestToolDownloadRegistry`] when the
/// document is malformed, incomplete, duplicated, or contains an unpinned
/// source URL.
#[implements("FR-091-AC-1")]
pub fn validate_test_tool_download_registry(bytes: &[u8]) -> Result<(), ContentRightsError> {
    parse_test_tool_download_registry(bytes).map(|_| ())
}

fn parse_test_tool_download_registry(
    bytes: &[u8],
) -> Result<TestToolDownloadRegistry, ContentRightsError> {
    let registry: TestToolDownloadRegistry = serde_json::from_slice(bytes)
        .map_err(|_| ContentRightsError::InvalidTestToolDownloadRegistry)?;
    if registry.protocol != TEST_TOOL_DOWNLOAD_REGISTRY_PROTOCOL || registry.entries.len() != 1 {
        return Err(ContentRightsError::InvalidTestToolDownloadRegistry);
    }
    let entry = &registry.entries[0];
    if entry.id != APPROVED_SYFT_ID
        || entry.source_repository != APPROVED_SYFT_REPOSITORY
        || entry.version != APPROVED_SYFT_VERSION
        || entry.source_url != APPROVED_SYFT_URL
        || entry.artifact_sha256 != APPROVED_SYFT_SHA256
        || entry.license != APPROVED_SYFT_LICENSE
        || entry.rights_owner != APPROVED_SYFT_RIGHTS_OWNER
        || entry.purpose != APPROVED_SYFT_PURPOSE
        || entry.consumer_paths.len() != 1
        || entry.consumer_paths[0] != APPROVED_SYFT_CONSUMER_PATH
    {
        return Err(ContentRightsError::InvalidTestToolDownloadRegistry);
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut urls = std::collections::BTreeSet::new();
    for entry in &registry.entries {
        let repository_parts = entry.source_repository.split('/').collect::<Vec<_>>();
        let valid_repository = repository_parts.len() == 2
            && repository_parts.iter().all(|part| {
                !part.is_empty()
                    && part.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_')
                    })
            });
        let version_parts = entry.version.split('.').collect::<Vec<_>>();
        let valid_version = version_parts.len() == 3
            && version_parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
        let valid_license = !entry.license.is_empty()
            && entry
                .license
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-'));
        let valid_digest = entry.artifact_sha256.len() == 64
            && entry
                .artifact_sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        let scheme = "https:";
        let expected_prefix = format!(
            "{scheme}//github.com/{}/releases/download/v{}/",
            entry.source_repository, entry.version
        );
        let valid_url = entry
            .source_url
            .strip_prefix(&expected_prefix)
            .is_some_and(|asset| {
                !asset.is_empty()
                    && !asset.contains('/')
                    && !asset.contains(['?', '#', '\\', '\n', '\r'])
            });
        let valid_paths = !entry.consumer_paths.is_empty()
            && entry
                .consumer_paths
                .iter()
                .all(|path| is_normalized_relative_path(path));
        if entry.id.is_empty()
            || !entry
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            || !valid_repository
            || !valid_version
            || !valid_digest
            || !valid_url
            || !valid_license
            || entry.rights_owner.trim().is_empty()
            || entry.purpose.trim().is_empty()
            || !valid_paths
            || !ids.insert(entry.id.as_str())
            || !urls.insert(entry.source_url.as_str())
        {
            return Err(ContentRightsError::InvalidTestToolDownloadRegistry);
        }
        let mut unique_paths = std::collections::BTreeSet::new();
        if entry
            .consumer_paths
            .iter()
            .any(|path| !unique_paths.insert(path.as_str()))
        {
            return Err(ContentRightsError::InvalidTestToolDownloadRegistry);
        }
    }
    Ok(registry)
}

/// Split a protected-token environment value with the retained logical-line
/// boundaries while preserving each nonblank token's exact spelling.
#[must_use]
pub fn split_protected_tokens(raw: &str) -> Vec<String> {
    LogicalLines::new(raw)
        .filter(|token| !token.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

#[implements("FR-017-AC-5")]
fn whole_file_finding(
    path: &str,
    kind: ContentEntryKind,
    bytes: &[u8],
) -> Option<ContentRightsCategory> {
    if kind == ContentEntryKind::SymbolicLink {
        return Some(ContentRightsCategory::SymbolicLink);
    }
    let suffix = suffix(path);
    if FORBIDDEN_SUFFIXES.contains(&suffix.as_str()) {
        return Some(ContentRightsCategory::ForbiddenFileType);
    }
    if !TEXT_SUFFIXES.contains(&suffix.as_str()) && path != ASSURANCE_TYPESPEC_SOURCE {
        return Some(ContentRightsCategory::UnreviewedFileType);
    }
    if bytes.len() > MAX_TEXT_BYTES && !is_license_path(path) {
        return Some(ContentRightsCategory::OversizedTextFile);
    }
    bytes
        .contains(&0)
        .then_some(ContentRightsCategory::BinaryControlPayload)
}

fn inspect_text_lines(
    path: &str,
    text: &str,
    folded_tokens: &[String],
    patterns: &Patterns,
    registry: &TestToolDownloadRegistry,
) -> Vec<ContentRightsFinding> {
    let context = PolicyContext {
        path,
        folded_tokens,
        semantic_checks: !SEMANTIC_POLICY_FILES.contains(&path),
        patterns,
        registry,
    };
    let mut findings = Vec::new();
    for (index, line) in LogicalLines::new(text).enumerate() {
        let line_number = index.saturating_add(1);
        append_location_findings(&mut findings, path, line_number, line, patterns);
        append_policy_findings(&mut findings, line_number, line, &context);
    }
    sort_findings(&mut findings);
    findings
}

fn sort_findings(findings: &mut Vec<ContentRightsFinding>) {
    findings.sort_by(|left, right| {
        (left.path.as_deref(), left.line, left.category.as_str()).cmp(&(
            right.path.as_deref(),
            right.line,
            right.category.as_str(),
        ))
    });
    findings.dedup();
}

fn append_location_findings(
    findings: &mut Vec<ContentRightsFinding>,
    path: &str,
    line_number: usize,
    line: &str,
    patterns: &Patterns,
) {
    for (category, found) in [
        (
            ContentRightsCategory::UnixWorkstationLocation,
            patterns.unix_workstation.is_match(line),
        ),
        (
            ContentRightsCategory::RootWorkstationLocation,
            patterns.root_workstation.is_match(line),
        ),
        (
            ContentRightsCategory::WindowsWorkstationLocation,
            patterns.windows_workstation.is_match(line),
        ),
        (
            ContentRightsCategory::TildeWorkstationLocation,
            contains_tilde_workstation_path(line),
        ),
    ] {
        if found {
            findings.push(finding(path, line_number, category));
        }
    }
}

fn append_policy_findings(
    findings: &mut Vec<ContentRightsFinding>,
    line_number: usize,
    line: &str,
    context: &PolicyContext<'_>,
) {
    let generated_duration_label = context.path == "campaign/generated/rust/src/support.rs"
        && line.trim() == concat!("\"an ISO ", "8601 duration\",");
    if context.patterns.external_identifier.is_match(line) && !generated_duration_label {
        findings.push(finding(
            context.path,
            line_number,
            ContentRightsCategory::ExternalPublicationIdentifier,
        ));
    }
    if context.semantic_checks {
        for (category, pattern) in &context.patterns.semantic {
            if pattern.is_match(line) {
                findings.push(finding(context.path, line_number, *category));
            }
        }
    }
    let urls_checked = !is_license_path(context.path);
    let disguised = !SPLIT_LITERAL_PATHS.contains(&context.path)
        && has_extension(context.path, &["rs", "yml", "yaml", "sh"])
        && context.patterns.disguised_url.is_match(line);
    if urls_checked
        && (disguised
            || context.patterns.url.find_iter(line).any(|matched| {
                !url_is_allowed(context.path, line, matched.as_str(), context.registry)
            }))
    {
        findings.push(finding(
            context.path,
            line_number,
            ContentRightsCategory::UnapprovedExternalUrl,
        ));
    }
    if contains_encoded_payload(line) {
        findings.push(finding(
            context.path,
            line_number,
            ContentRightsCategory::EncodedPayload,
        ));
    }
    if !context.folded_tokens.is_empty() {
        let folded_line = line.case_fold().collect::<String>();
        if context
            .folded_tokens
            .iter()
            .any(|token| folded_line.contains(token))
        {
            findings.push(finding(
                context.path,
                line_number,
                ContentRightsCategory::ProtectedLocalToken,
            ));
        }
    }
}

fn finding(path: &str, line: usize, category: ContentRightsCategory) -> ContentRightsFinding {
    ContentRightsFinding {
        path: Some(path.to_owned()),
        line,
        category,
    }
}

fn suffix(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(index) if index > 0 && index + 1 < name.len() => name[index..].to_ascii_lowercase(),
        Some(_) | None => String::new(),
    }
}

/// Reports whether `path` is a normalized repository-relative POSIX path:
/// non-empty, not absolute, without `.`, `..` or empty segments, a backslash,
/// a control character or a trailing slash, and not led by a drive prefix.
#[must_use]
pub fn is_normalized_relative_path(path: &str) -> bool {
    if path.is_empty()
        || path.starts_with('/')
        || path.ends_with('/')
        || path.contains('\\')
        || path.chars().any(char::is_control)
    {
        return false;
    }
    let mut components = path.split('/');
    let Some(first) = components.next() else {
        return false;
    };
    if is_drive_prefix(first) || !is_safe_component(first) {
        return false;
    }
    components.all(is_safe_component)
}

fn is_drive_prefix(component: &str) -> bool {
    let bytes = component.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_safe_component(component: &str) -> bool {
    !component.is_empty() && component != "." && component != ".."
}

fn contains_tilde_workstation_path(line: &str) -> bool {
    line.match_indices("~/").any(|(index, _)| {
        let boundary = index == 0
            || line[..index]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
        let after = index.saturating_add(2);
        boundary
            && line[after..]
                .chars()
                .next()
                .is_some_and(|character| !character.is_whitespace())
    })
}

#[implements("FR-017-AC-5")]
fn parse_official_clause_source_rules(
    specification: &str,
) -> Option<Vec<OfficialClauseSourceRule>> {
    const TABLE_HEADER: &str =
        "| Scheme | Host | URL path | Query | Wheel member path | npm member path |";

    let mut table_started = false;
    let mut rules = Vec::new();
    for line in specification.lines().map(str::trim) {
        if !table_started {
            table_started = line == TABLE_HEADER;
            continue;
        }
        if !line.starts_with('|') {
            break;
        }
        if line.contains("---") {
            continue;
        }

        let mut columns = line.split('|').collect::<Vec<_>>();
        if columns.first()?.trim().is_empty() && columns.last()?.trim().is_empty() {
            columns.remove(0);
            columns.pop();
        } else {
            return None;
        }
        if columns.len() != 6 {
            return None;
        }
        let columns = columns
            .into_iter()
            .map(|column| column.trim().trim_matches('`'))
            .collect::<Vec<_>>();
        if columns.iter().any(|column| column.is_empty()) {
            return None;
        }

        let scheme = columns[0];
        let host = columns[1];
        let url_path = columns[2];
        let query = if columns[3] == "none" {
            String::new()
        } else {
            format!("?{}", columns[3])
        };
        rules.push(OfficialClauseSourceRule {
            wheel_member: (columns[4] != "none").then(|| columns[4].to_owned()),
            npm_member: columns[5].to_owned(),
            url: format!("{scheme}://{host}{url_path}{query}"),
        });
    }

    (!rules.is_empty()).then_some(rules)
}

#[implements("FR-079-AC-1")]
#[implements("FR-079-AC-2")]
#[implements("FR-079-AC-3")]
#[implements("FR-079-AC-4")]
#[implements("FR-079-AC-6", "FR-079-AC-7")]
#[implements("FR-028-AC-4", "FR-028-AC-5", "FR-091-AC-2", "FR-095-AC-8")]
#[implements("FR-091-AC-4")]
#[implements("FR-017-AC-5", "FR-123-AC-5")]
#[allow(
    clippy::too_many_lines,
    reason = "the URL admission rule stays in one auditable pure predicate"
)]
fn url_is_allowed(path: &str, line: &str, url: &str, registry: &TestToolDownloadRegistry) -> bool {
    let source = has_extension(path, &["rs"])
        && (path.starts_with("src/")
            || path.starts_with("tests/")
            || matches!(
                path,
                "client-evidence-service/src/cloud_objects.rs"
                    | "client-evidence-service/src/destination.rs"
                    | "client-evidence-service/src/identity.rs"
                    | "client-evidence-service/src/private_store.rs"
                    | "client-evidence-service/src/view.rs"
            ))
        || path == "typespec/main.tsp";
    let workflow = path.starts_with(".github/workflows/") && has_extension(path, &["yml", "yaml"]);
    let schema_prefix = "http://json-schema.org/draft-07/schema#";
    let attestation_schema_prefix = "https://schemas.agent-ix.ai/attestation/";
    let cargo_registry = concat!("https:", "//github.com/rust-lang/crates.io-index");
    let discord_badge = concat!(
        "https:",
        "//img.shields.io/badge/Discord-Join%20us-5865F2?logo=discord&logoColor=white"
    );
    let discord_invite = concat!("https:", "//discord.gg/k8DVhuYBR2");
    // `agent_ix_bare` admits the org's own root URL exactly (the plugin
    // manifests' `author.url`); `agent_ix_org_prefix` admits anything under
    // it. Both are needed: requiring the trailing `/` on the bare form would
    // refuse the plugin manifests' own author URL, and dropping it from the
    // prefix form would let an org-prefix match admit a look-alike org such
    // as `agent-ix-evil`.
    let agent_ix_bare = concat!("https:", "//github.com/agent-ix");
    let agent_ix_org_prefix = concat!("https:", "//github.com/agent-ix/");
    let plugin_setup_url = "https://github.com/agent-ix/engineering-assurance/blob/main/setup.md";
    let marketplace_url = "https://github.com/agent-ix/agent-plugins";
    let approved_dependencies = [
        "https://github.com/agent-ix/ix-trace-rs",
        "https://github.com/agent-ix/ix-cli-kit",
        "https://github.com/agent-ix/ix-module",
        "https://github.com/agent-ix/signet",
    ];
    // `make module-package` installs the module release tool from here.
    let module_release_tool_url = "https://github.com/agent-ix/quire-cli";
    let project_metadata = path.ends_with("README.md")
        || path.ends_with(".claude-plugin/plugin.json")
        || path.ends_with(".codex-plugin/plugin.json")
        || path.ends_with(".github/plugin/plugin.json")
        || path.ends_with(".dist-info/METADATA")
        || matches!(path, "package.json" | "package/package.json");
    let plugin_help_doc = matches!(
        path,
        "setup.md" | "engineering_assurance/skills/assurance-onboarding/SKILL.md"
    );
    // A first-party Agent-IX crate consumed as a rev-pinned git dependency
    // names its own GitHub URL in the manifest and lockfile, same
    // as the registry index URL already carried in Cargo.lock/deny.toml. This
    // is an exact match on the approved dependency URLs, not an org
    // prefix: an org prefix would also admit unrelated, squattable look-alike
    // orgs such as `agent-ix-evil` or `agent-ix.attacker.invalid`. Cargo.lock
    // renders the same URL with a `?rev=...#...` suffix, so a suffix starting
    // with `?` or `#` right after the exact URL is also accepted; anything
    // else immediately after (e.g. a `-evil` suffix) is not.
    let is_approved_dependency_url = approved_dependencies.iter().any(|dependency| {
        url.strip_prefix(dependency)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('?') || rest.starts_with('#'))
    });
    let cargo_manifest = matches!(
        path,
        "Cargo.toml"
            | "Cargo.lock"
            | "deny.toml"
            | "client-evidence-service/Cargo.toml"
            | "client-evidence-service/Cargo.lock"
            | "production-controls-service/Cargo.toml"
            | "production-controls-service/Cargo.lock"
            | "fuzz/Cargo.toml"
            | "fuzz/Cargo.lock"
    );
    let campaign_schema = path.starts_with("campaign/generated/json-schema/")
        && std::path::Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        || path
            .strip_prefix("engineering_assurance/schemas/")
            .or_else(|| path.strip_prefix("schemas/"))
            .is_some_and(|file| SEMANTIC_EXPORT_SCHEMAS.contains(&file));
    let campaign_license = path == "campaign/generated/rust/LICENSE";
    let generated_schema_prefix = concat!(
        "https:",
        "//agent-ix.dev/schema/agent-ix/engineering-assurance-campaign/"
    );
    let authored_schema_prefix =
        "https://schemas.agent-ix.org/agent-ix/engineering-assurance-campaign/";
    let private_schema = path
        .strip_prefix("engineering_assurance/schemas/")
        .or_else(|| path.strip_prefix("schemas/"))
        .filter(|file| PRIVATE_CONTROL_SCHEMAS.contains(file));
    let authorized_private_schema_url = private_schema.is_some_and(|file| {
        url == "https://json-schema.org/draft/2020-12/schema"
            || url.strip_prefix(authored_schema_prefix) == Some(file)
    });
    let authorized_typespec_schema_url = path == ASSURANCE_TYPESPEC_SOURCE
        && url
            .strip_prefix(authored_schema_prefix)
            .is_some_and(|file| {
                file == "release-frontmatter.schema.json" || PRIVATE_CONTROL_SCHEMAS.contains(&file)
            });
    let release_record_schema_prefix =
        "https://schemas.agent-ix.org/agent-ix/engineering-assurance-release-records/";
    let module_path = path.strip_prefix("engineering_assurance/").unwrap_or(path);
    let release_record_schema =
        module_path.starts_with("schemas/release-records/") && has_extension(path, &["json"]);
    let offline_evidence_prefix = "https://schemas.agent-ix.org/agent-ix/offline-evidence/";
    let offline_evidence_schema =
        module_path.starts_with("schemas/offline-evidence/") && has_extension(path, &["json"]);
    let policy_analysis_prefix =
        "https://schemas.agent-ix.org/agent-ix/authorization-policy-analysis/";
    let policy_analysis_schema = module_path.starts_with("schemas/authorization-policy-analysis/")
        && has_extension(path, &["json"]);
    let campaign_schema_url = url.starts_with(generated_schema_prefix)
        || url.starts_with(authored_schema_prefix)
        || url.starts_with(SEMANTIC_CORE_PREFIX)
        || url == "https://json-schema.org/draft/2020-12/schema";
    let campaign_license_url = [
        concat!("https:", "//fsf.org/"),
        concat!("https:", "//www.gnu.org/licenses/"),
        concat!("https:", "//www.gnu.org/licenses/why-not-lgpl.html"),
    ]
    .contains(&url);
    let registered_test_tool_download = registry.entries.iter().any(|entry| {
        url == entry.source_url
            && (path == TEST_TOOL_DOWNLOAD_REGISTRY_PATH
                || entry.consumer_paths.iter().any(|consumer| consumer == path)
                    && line.contains(&entry.artifact_sha256))
    });
    let registered_release_tool_download = path == RELEASE_TOOL_DOWNLOAD_REGISTRY_PATH
        && line.contains("source_url")
        && release_tool_registry_is_valid(RELEASE_TOOL_DOWNLOAD_REGISTRY_JSON.as_bytes())
        && release_registry_contains_url(url);
    let pinned_openssh_release = matches!(
        path,
        ".github/workflows/release-attestation.yml" | ".github/workflows/real-tool-checks.yml"
    ) && APPROVED_OPENSSH_RELEASE_URLS.contains(&url);
    (source || workflow) && IDENTIFIER_URLS.contains(&url)
        || source && is_fixture_url(url)
        || source && url == "https://schemas.agent-ix.org/agent-ix/engineering-assurance-campaign/"
        || url.starts_with(schema_prefix)
        || url.starts_with(attestation_schema_prefix)
        || campaign_schema && campaign_schema_url
        || authorized_private_schema_url
        || authorized_typespec_schema_url
        || release_record_schema
            && (url.starts_with(release_record_schema_prefix)
                || url == "https://json-schema.org/draft/2020-12/schema")
        || offline_evidence_schema
            && (url.starts_with(offline_evidence_prefix)
                || url == "https://json-schema.org/draft/2020-12/schema")
        || matches!(
            path,
            "typespec/offline-evidence.tsp"
                | "src/content_rights.rs"
                | "tests/content_rights_parity.rs"
        ) && url.starts_with(offline_evidence_prefix)
        || policy_analysis_schema
            && (url.starts_with(policy_analysis_prefix)
                || url == "https://json-schema.org/draft/2020-12/schema")
        || matches!(
            path,
            "typespec/authorization-policy-analysis.tsp"
                | "src/content_rights.rs"
                | "tests/content_rights_parity.rs"
        ) && url.starts_with(policy_analysis_prefix)
        || path == "typespec/main.tsp"
            && (url.starts_with(release_record_schema_prefix)
                || url.starts_with(SEMANTIC_CORE_PREFIX))
        || matches!(
            path,
            "src/content_rights.rs" | "tests/content_rights_parity.rs"
        ) && url.starts_with(release_record_schema_prefix)
        || campaign_license && campaign_license_url
        || cargo_manifest && url == cargo_registry
        || (cargo_manifest
            || matches!(
                path,
                "src/content_rights.rs" | "tests/content_rights_parity.rs"
            ))
            && is_approved_dependency_url
        || matches!(
            path,
            "Makefile" | "src/content_rights.rs" | "tests/content_rights_parity.rs"
        ) && url == module_release_tool_url
        || project_metadata && (url == discord_badge || url == discord_invite)
        || project_metadata && (url == agent_ix_bare || url.starts_with(agent_ix_org_prefix))
        || registered_test_tool_download
        || registered_release_tool_download
        || pinned_openssh_release
        || OFFICIAL_CLAUSE_SOURCE_RULES.as_ref().is_some_and(|rules| {
            rules.iter().any(|rule| {
                (rule.wheel_member.as_deref() == Some(path) || path == rule.npm_member)
                    && url == rule.url
            })
        })
        || plugin_help_doc
            && (url == plugin_setup_url || url == marketplace_url || url == discord_invite)
}

#[implements("FR-017-AC-5", "FR-111-AC-1")]
fn release_tool_registry_is_valid(bytes: &[u8]) -> bool {
    use std::fmt::Write as _;

    // This independently reviewed digest is the minimal-feature classifier's
    // source of truth; comparing a file to its own include would accept a
    // modified registry after rebuilding the scanner from that tree.
    let expected = "60e70463c83fa88cf5c4a918ba980670ca77fb86f2586523d275b96a72d39d5b";
    let mut actual = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(actual, "{byte:02x}");
    }
    actual == expected && bytes == RELEASE_TOOL_DOWNLOAD_REGISTRY_JSON.as_bytes()
}

fn release_registry_contains_url(url: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(RELEASE_TOOL_DOWNLOAD_REGISTRY_JSON)
        .ok()
        .and_then(|registry| registry.get("entries").cloned())
        .and_then(|entries| entries.as_array().cloned())
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry.get("source_url").and_then(serde_json::Value::as_str) == Some(url)
            })
        })
}

fn is_license_path(path: &str) -> bool {
    path.rsplit('/').next() == Some("LICENSE")
}

fn contains_encoded_payload(line: &str) -> bool {
    let mut run = 0usize;
    for byte in line.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/') {
            run = run.saturating_add(1);
            if run >= 240 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

struct LogicalLines<'a> {
    text: &'a str,
    cursor: usize,
}

impl<'a> LogicalLines<'a> {
    const fn new(text: &'a str) -> Self {
        Self { text, cursor: 0 }
    }
}

impl<'a> Iterator for LogicalLines<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cursor >= self.text.len() {
            return None;
        }
        let start = self.cursor;
        for (relative, character) in self.text[start..].char_indices() {
            if is_line_boundary(character) {
                let boundary = start.saturating_add(relative);
                let mut next = boundary.saturating_add(character.len_utf8());
                if character == '\r' && self.text.as_bytes().get(next) == Some(&b'\n') {
                    next = next.saturating_add(1);
                }
                self.cursor = next;
                return Some(&self.text[start..boundary]);
            }
        }
        self.cursor = self.text.len();
        Some(&self.text[start..])
    }
}

const fn is_line_boundary(character: char) -> bool {
    matches!(
        character,
        '\n' | '\r'
            | '\u{000b}'
            | '\u{000c}'
            | '\u{001c}'
            | '\u{001d}'
            | '\u{001e}'
            | '\u{0085}'
            | '\u{2028}'
            | '\u{2029}'
    )
}
