// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Additive-migration parity and adverse coverage for content-rights policy.

use engineering_assurance::content_rights::{
    ContentEntryKind, ContentRightsCategory, ContentRightsFinding, inspect_content,
    validate_test_tool_download_registry,
};
use ix_trace_rs::trace;

fn findings(path: &str, bytes: &[u8], tokens: &[String]) -> Vec<ContentRightsFinding> {
    inspect_content(path, ContentEntryKind::File, bytes, tokens)
        .expect("repository-owned policy patterns must compile")
}

const FR_017_SPEC: &str =
    include_str!("../spec/functional/FR-017-rust-evaluation-and-qualification.md");
const TEST_TOOL_REGISTRY: &str = include_str!("../spec/test-tool-downloads.json");
const RELEASE_TOOL_REGISTRY: &str = include_str!("../spec/release-tool-downloads.json");
const SYFT_INSTALLER: &str = include_str!("../scripts/install-test-syft.sh");
const TEST_TOOL_GUIDE: &str = include_str!("../docs/installing-pinned-test-tools.md");

#[derive(Debug)]
struct ClauseSourceRow {
    scheme: String,
    host: String,
    url_path: String,
    query: Option<String>,
    wheel_member: Option<String>,
    npm_member: String,
}

impl ClauseSourceRow {
    fn member_paths(&self) -> impl Iterator<Item = &str> {
        self.wheel_member
            .as_deref()
            .into_iter()
            .chain(std::iter::once(self.npm_member.as_str()))
    }
}

fn clause_source_rows_from_spec() -> Vec<ClauseSourceRow> {
    const TABLE_HEADER: &str =
        "| Scheme | Host | URL path | Query | Wheel member path | npm member path |";

    let mut in_table = false;
    let mut rows = Vec::new();
    for line in FR_017_SPEC.lines().map(str::trim) {
        if !in_table {
            in_table = line == TABLE_HEADER;
            continue;
        }
        if !line.starts_with('|') {
            break;
        }
        if line.contains("---") {
            continue;
        }

        let cells = markdown_table_cells(line).expect("FR-017 clause-source row must be valid");
        assert_eq!(cells.len(), 6, "FR-017 clause-source row column count");
        rows.push(ClauseSourceRow {
            scheme: cells[0].to_owned(),
            host: cells[1].to_owned(),
            url_path: cells[2].to_owned(),
            query: (cells[3] != "none").then(|| cells[3].to_owned()),
            wheel_member: (cells[4] != "none").then(|| cells[4].to_owned()),
            npm_member: cells[5].to_owned(),
        });
    }
    assert!(
        !rows.is_empty(),
        "FR-017 clause-source table must have rows"
    );
    rows
}

fn markdown_table_cells(line: &str) -> Option<Vec<&str>> {
    let mut cells = line.split('|').collect::<Vec<_>>();
    if cells.first()?.trim().is_empty() && cells.last()?.trim().is_empty() {
        cells.remove(0);
        cells.pop();
    } else {
        return None;
    }
    Some(
        cells
            .into_iter()
            .map(|cell| cell.trim().trim_matches(char::from(96)))
            .collect(),
    )
}

fn clause_source_url(row: &ClauseSourceRow) -> String {
    let query = row
        .query
        .as_deref()
        .map_or_default(|query| format!("?{query}"));
    format!("{}://{}{}{}", row.scheme, row.host, row.url_path, query)
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn retained_text_finding_and_exception_correspondence_is_fixed() {
    let private_unix = format!("/{}/person/private/file.txt", "home");
    let private_root = format!("/{}/private/file.txt", "root");
    let private_windows = format!("C:{}Users{}person{}private.txt", '\\', '\\', '\\');
    let private_tilde = format!("{}private/file.txt", "~/");
    let identifier = ["IS", "O 1234"].concat();
    let external_url = ["https://example.invalid/source"].concat();
    let protected = "Straße".to_owned();
    let ordinary = [
        private_unix,
        private_root,
        private_windows,
        private_tilde,
        identifier,
        "clause inventory".to_owned(),
        "applicability matrix".to_owned(),
        "standard crosswalk".to_owned(),
        "legal advice".to_owned(),
        external_url,
        "A".repeat(240),
        "STRASSE".to_owned(),
    ]
    .join("\n");
    let tokens = vec![protected];
    let observed = findings("candidate.md", ordinary.as_bytes(), &tokens)
        .into_iter()
        .map(|finding| (finding.line, finding.category))
        .collect::<Vec<_>>();
    assert_eq!(
        observed,
        vec![
            (1, ContentRightsCategory::UnixWorkstationLocation),
            (2, ContentRightsCategory::RootWorkstationLocation),
            (3, ContentRightsCategory::WindowsWorkstationLocation),
            (4, ContentRightsCategory::TildeWorkstationLocation),
            (5, ContentRightsCategory::ExternalPublicationIdentifier),
            (6, ContentRightsCategory::ExternalRuleInventory),
            (7, ContentRightsCategory::ApplicabilityMatrix),
            (8, ContentRightsCategory::ExternalCrosswalk),
            (9, ContentRightsCategory::LegalReviewMaterial),
            (10, ContentRightsCategory::UnapprovedExternalUrl),
            (11, ContentRightsCategory::EncodedPayload),
            (12, ContentRightsCategory::ProtectedLocalToken),
        ]
    );
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn retained_path_exceptions_are_exact() {
    let tokens: Vec<String> = Vec::new();
    let registry_url = [concat!("https:", "//github.com/rust-lang/crates.io-index")].concat();
    let git_dependency_url = ["https://github.com/agent-ix/ix-trace-rs"].concat();
    let schema_url = ["http://json-schema.org/draft-07/schema#"].concat();
    let license_url = ["https://example.invalid/license"].concat();
    for (path, text) in [
        ("Cargo.lock", registry_url.as_str()),
        ("deny.toml", registry_url.as_str()),
        ("Cargo.toml", git_dependency_url.as_str()),
        ("Cargo.lock", git_dependency_url.as_str()),
        ("deny.toml", git_dependency_url.as_str()),
        ("candidate.json", schema_url.as_str()),
        ("LICENSE", license_url.as_str()),
        ("package/LICENSE", license_url.as_str()),
        (
            "engineering_assurance-0.8.2.dist-info/licenses/LICENSE",
            license_url.as_str(),
        ),
        ("src/content_rights.rs", "clause inventory"),
        ("tests/content_rights_parity.rs", "legal advice"),
        ("AGENTS.md", "applicability matrix"),
        ("CONTENT_RIGHTS.md", "standard crosswalk"),
        ("content-rights.yaml", "clause inventory"),
    ] {
        assert!(
            findings(path, text.as_bytes(), &tokens).is_empty(),
            "{path}"
        );
    }
    // The git-dependency URL is approved only in the manifest/lock/policy
    // files it can legitimately name, not in arbitrary content.
    assert!(
        !findings("candidate.md", git_dependency_url.as_bytes(), &tokens).is_empty(),
        "an unqualified file must not inherit the manifest's git-dependency exemption"
    );
    // The manifest allowance is scoped to the exact listed file names, not
    // any path that happens to end with one of them. A `path.ends_with(...)`
    // regression would wrongly exempt these.
    for path in ["vendor/x/Cargo.toml", "crates/sub/Cargo.toml"] {
        assert!(
            !findings(path, git_dependency_url.as_bytes(), &tokens).is_empty(),
            "{path} must not inherit the manifest exemption by suffix match"
        );
    }
    // The manifest allowance is an exact match on the single approved
    // dependency URL, not an org-wide prefix. A look-alike, squattable org
    // (e.g. `agent-ix-evil`) must still be refused in Cargo.toml.
    let look_alike_org_url = [concat!("https:", "//github.com/agent-ix-evil/x")].concat();
    assert!(
        !findings("Cargo.toml", look_alike_org_url.as_bytes(), &tokens).is_empty(),
        "a look-alike agent-ix org URL must not be admitted by the manifest exemption"
    );
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn unapproved_url_findings_keep_line_numbers() {
    let tokens: Vec<String> = Vec::new();
    let external_url = ["https://example.invalid/source"].concat();
    assert_eq!(
        findings(
            "candidate.md",
            format!("{external_url}\n{external_url}").as_bytes(),
            &tokens,
        )
        .into_iter()
        .map(|finding| (finding.line, finding.category))
        .collect::<Vec<_>>(),
        vec![
            (1, ContentRightsCategory::UnapprovedExternalUrl),
            (2, ContentRightsCategory::UnapprovedExternalUrl),
        ]
    );
}

#[test]
#[trace("FR-091-AC-1")]
fn pinned_test_tool_registry_is_closed_and_versioned_to_its_release_asset() {
    let original = serde_json::from_str::<serde_json::Value>(TEST_TOOL_REGISTRY)
        .expect("test tool registry JSON");
    validate_test_tool_download_registry(TEST_TOOL_REGISTRY.as_bytes())
        .expect("reviewed Syft pin must validate");

    let mut missing = original.clone();
    missing["entries"][0]
        .as_object_mut()
        .expect("entry object")
        .remove("rights_owner");
    assert!(
        validate_test_tool_download_registry(
            &serde_json::to_vec(&missing).expect("missing-field mutant")
        )
        .is_err()
    );

    let mut unknown = original.clone();
    unknown["entries"][0]["unreviewed"] = serde_json::json!(true);
    assert!(
        validate_test_tool_download_registry(
            &serde_json::to_vec(&unknown).expect("unknown-field mutant")
        )
        .is_err()
    );

    let mut duplicate = original.clone();
    let entry = duplicate["entries"][0].clone();
    duplicate["entries"]
        .as_array_mut()
        .expect("registry entries")
        .push(entry);
    assert!(
        validate_test_tool_download_registry(
            &serde_json::to_vec(&duplicate).expect("duplicate-entry mutant")
        )
        .is_err()
    );

    let unregistered_url = [concat!(
        "https:",
        "//github.com/anchore/syft/releases/download/v1.58.1/syft_1.58.1_linux_amd64.tar.gz"
    )]
    .concat();
    let mut malformed_version = original.clone();
    malformed_version["entries"][0]["version"] = serde_json::json!("latest");
    assert!(
        validate_test_tool_download_registry(
            &serde_json::to_vec(&malformed_version).expect("malformed-version mutant")
        )
        .is_err()
    );
    let mut changed_version = original.clone();
    changed_version["entries"][0]["version"] = serde_json::json!("1.58.1");
    changed_version["entries"][0]["source_url"] = serde_json::json!(unregistered_url);
    assert!(
        validate_test_tool_download_registry(
            &serde_json::to_vec(&changed_version).expect("version and URL mutant")
        )
        .is_err()
    );

    let mut changed_repository = original.clone();
    changed_repository["entries"][0]["source_repository"] = serde_json::json!("other/syft");
    let changed_repository_url = [concat!(
        "https:",
        "//github.com/other/syft/releases/download/v1.58.0/syft_1.58.0_linux_amd64.tar.gz"
    )]
    .concat();
    changed_repository["entries"][0]["source_url"] = serde_json::json!(changed_repository_url);
    assert!(
        validate_test_tool_download_registry(
            &serde_json::to_vec(&changed_repository).expect("repository and URL mutant")
        )
        .is_err()
    );

    assert_unreviewed_registry_mutations_are_rejected(&original);
}

#[test]
#[trace("FR-017-AC-5", "FR-111-AC-1")]
fn release_tool_registry_is_closed_to_the_reviewed_platform_assets() {
    assert_eq!(
        findings(
            "spec/release-tool-downloads.json",
            RELEASE_TOOL_REGISTRY.as_bytes(),
            &[]
        ),
        Vec::new()
    );
    let changed = RELEASE_TOOL_REGISTRY.replace("syft_1.58.0_windows_amd64.zip", "changed.zip");
    assert_ne!(
        findings("spec/release-tool-downloads.json", changed.as_bytes(), &[]),
        Vec::new()
    );
    assert!(
        !findings(
            "spec/release-tool-downloads.json",
            concat!("source_url: https:", "//example.invalid/unreviewed.zip").as_bytes(),
            &[]
        )
        .is_empty(),
        "a source_url-shaped row does not authorize a URL outside the pinned registry"
    );
}

fn assert_unreviewed_registry_mutations_are_rejected(original: &serde_json::Value) {
    for (member, value) in [
        (
            "source_url",
            serde_json::json!([
                concat!("https:", "//github.com/anchore/syft/releases/download/v1.58.0/syft_1.58.0_linux_arm64.tar.gz")
            ].concat()),
        ),
        ("artifact_sha256", serde_json::json!("0".repeat(64))),
        ("license", serde_json::json!("MIT")),
        ("rights_owner", serde_json::json!("Another supplier")),
        (
            "purpose",
            serde_json::json!("An unreviewed purpose for another producer."),
        ),
        (
            "consumer_paths",
            serde_json::json!(["scripts/another-installer.sh"]),
        ),
        ("id", serde_json::json!("syft-linux-arm64")),
    ] {
        let mut changed = original.clone();
        changed["entries"][0][member] = value;
        assert!(
            validate_test_tool_download_registry(
                &serde_json::to_vec(&changed).expect("pin mutant")
            )
            .is_err()
        );
    }
}

#[test]
#[trace("FR-091-AC-2")]
fn registered_download_urls_require_the_exact_path_version_and_digest() {
    let registry = serde_json::from_str::<serde_json::Value>(TEST_TOOL_REGISTRY)
        .expect("test tool registry JSON");
    let entry = &registry["entries"][0];
    let url = entry["source_url"].as_str().expect("source URL");
    let digest = entry["artifact_sha256"].as_str().expect("artifact digest");
    let pin_line = format!("download {url} sha256:{digest}");
    assert!(
        findings("scripts/install-test-syft.sh", pin_line.as_bytes(), &[]).is_empty(),
        "the exact registered URL and digest are admitted at the consumer path"
    );

    let changed_digest = format!("download {url} sha256:{}", "0".repeat(64));
    assert!(
        findings(
            "scripts/install-test-syft.sh",
            changed_digest.as_bytes(),
            &[]
        )
        .iter()
        .any(|finding| finding.category == ContentRightsCategory::UnapprovedExternalUrl),
        "a changed checksum is not admitted"
    );
    let changed_version = url.replace("1.58.0", "1.58.1");
    let changed_release = format!("download {changed_version} sha256:{digest}");
    assert!(
        findings(
            "scripts/install-test-syft.sh",
            changed_release.as_bytes(),
            &[]
        )
        .iter()
        .any(|finding| finding.category == ContentRightsCategory::UnapprovedExternalUrl),
        "an unregistered version is not admitted"
    );
    assert!(
        findings("tests/unlisted-installer.sh", pin_line.as_bytes(), &[])
            .iter()
            .any(|finding| finding.category == ContentRightsCategory::UnapprovedExternalUrl),
        "a registered URL is not admitted at an unlisted path"
    );
    assert!(
        findings(
            "spec/test-tool-downloads.json",
            TEST_TOOL_REGISTRY.as_bytes(),
            &[]
        )
        .is_empty(),
        "the exact validated registry may name its source URL"
    );
    let changed_registry = TEST_TOOL_REGISTRY.replace(digest, &"0".repeat(64));
    assert!(
        findings(
            "spec/test-tool-downloads.json",
            changed_registry.as_bytes(),
            &[]
        )
        .iter()
        .any(|finding| finding.category == ContentRightsCategory::UnapprovedExternalUrl),
        "the checked source registry rejects an altered digest"
    );
}

#[test]
#[trace("FR-091-AC-4")]
fn openssh_release_material_is_allowed_only_at_the_pinned_workflows() {
    let urls = [
        [
            "https:",
            "//cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-10.6p2.tar.gz",
        ]
        .concat(),
        [
            "https:",
            "//cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-10.6p2.tar.gz.asc",
        ]
        .concat(),
        [
            "https:",
            "//cdn.openbsd.org/pub/OpenBSD/OpenSSH/RELEASE_KEY.asc",
        ]
        .concat(),
    ];
    for url in &urls {
        for workflow in [
            ".github/workflows/release-attestation.yml",
            ".github/workflows/real-tool-checks.yml",
        ] {
            assert!(
                findings(workflow, url.as_bytes(), &[]).is_empty(),
                "the exact OpenSSH release material is allowed in {workflow}: {url}"
            );
        }
        assert!(
            findings("tests/unlisted-installer.sh", url.as_bytes(), &[])
                .iter()
                .any(|finding| finding.category == ContentRightsCategory::UnapprovedExternalUrl),
            "OpenSSH release material is denied at other paths: {url}"
        );
    }
    let changed_version = urls[0].replace("10.6p2", "10.6p3");
    assert!(
        findings(
            ".github/workflows/release-attestation.yml",
            changed_version.as_bytes(),
            &[]
        )
        .iter()
        .any(|finding| finding.category == ContentRightsCategory::UnapprovedExternalUrl),
        "a different OpenSSH release is not approved"
    );
}

#[test]
#[trace("FR-091-AC-3")]
fn syft_installer_reads_the_registry_and_checks_the_archive_before_installing() {
    let version_read = SYFT_INSTALLER.find("entry version");
    let url_read = SYFT_INSTALLER.find("entry source_url");
    let digest_read = SYFT_INSTALLER.find("entry artifact_sha256");
    let download = SYFT_INSTALLER.find("curl --fail");
    let checksum = SYFT_INSTALLER.find("sha256sum --check");
    let extraction = SYFT_INSTALLER.find("tar -xzf");
    let install = SYFT_INSTALLER.find("install -m 0755");
    assert!(version_read.is_some() && url_read.is_some() && digest_read.is_some());
    assert!(download.is_some() && checksum.is_some() && extraction.is_some() && install.is_some());
    assert!(
        checksum < extraction,
        "digest verification precedes archive extraction"
    );
    assert!(
        extraction < install,
        "only the verified Syft binary is installed"
    );
    assert!(TEST_TOOL_GUIDE.contains("scripts/install-test-syft.sh"));
    assert!(TEST_TOOL_GUIDE.contains("EA_TEST_SYFT"));
}

#[test]
#[trace("FR-079-AC-1")]
fn attestation_predicate_uris_are_allowed_in_markdown_and_rust() {
    let tokens: Vec<String> = Vec::new();
    let approval = ["https://schemas.agent-ix.ai/attestation/approval/v1"].concat();
    let change_record = ["https://schemas.agent-ix.ai/attestation/change-record/v1"].concat();

    for path in ["approval.md", "src/predicate.rs"] {
        let text = format!("{approval}\n{change_record}\n");
        assert!(
            findings(path, text.as_bytes(), &tokens).is_empty(),
            "the organization predicate URIs must be allowed in {path}"
        );
    }
}

#[test]
#[trace("FR-079-AC-2")]
fn attestation_schema_allowlist_rejects_lookalike_hosts() {
    let tokens: Vec<String> = Vec::new();
    let subdomain =
        ["https://schemas.agent-ix.ai.attacker.invalid/attestation/approval/v1"].concat();
    let credential =
        ["https://schemas.agent-ix.ai@attacker.invalid/attestation/approval/v1"].concat();

    for url in [subdomain, credential] {
        let observed = findings("candidate.md", url.as_bytes(), &tokens);
        assert_eq!(observed.len(), 1, "lookalike URL must be refused: {url}");
        assert_eq!(
            observed[0].category,
            ContentRightsCategory::UnapprovedExternalUrl,
            "lookalike URL must be refused by the external URL rule: {url}"
        );
    }
}

#[test]
#[trace("FR-079-AC-3")]
fn attestation_schema_allowlist_requires_https_and_attestation_path() {
    let tokens: Vec<String> = Vec::new();
    let other_path = [concat!("https:", "//schemas.agent-ix.ai/other/approval/v1")].concat();
    let insecure = [concat!(
        "http:",
        "//schemas.agent-ix.ai/attestation/approval/v1"
    )]
    .concat();

    for url in [other_path, insecure] {
        let observed = findings("candidate.md", url.as_bytes(), &tokens);
        assert_eq!(observed.len(), 1, "URL must be refused: {url}");
        assert_eq!(
            observed[0].category,
            ContentRightsCategory::UnapprovedExternalUrl
        );
    }
}

#[test]
#[trace("FR-017-AC-3")]
fn release_record_typespec_and_emitted_schemas_have_exact_url_scope() {
    let tokens: Vec<String> = Vec::new();
    let source = include_str!("../typespec/main.tsp");
    assert_eq!(
        findings("typespec/main.tsp", source.as_bytes(), &tokens),
        Vec::new()
    );
    let schema_base =
        "https://schemas.agent-ix.org/agent-ix/engineering-assurance-release-records/";
    assert_eq!(
        findings("src/content_rights.rs", schema_base.as_bytes(), &tokens),
        Vec::new()
    );
    assert_eq!(
        findings(
            "tests/content_rights_parity.rs",
            schema_base.as_bytes(),
            &tokens
        ),
        Vec::new()
    );
    let schema =
        include_str!("../engineering_assurance/schemas/release-records/ProviderRunPolicy.json");
    let lookalike = schema.replace(
        "https://schemas.agent-ix.org/agent-ix/engineering-assurance-release-records/",
        "https://schemas.agent-ix.org.evil.invalid/agent-ix/engineering-assurance-release-records/",
    );
    for path in [
        "engineering_assurance/schemas/release-records/ProviderRunPolicy.json",
        "schemas/release-records/ProviderRunPolicy.json",
    ] {
        assert!(
            findings(path, schema.as_bytes(), &tokens).is_empty(),
            "{path}"
        );
        assert!(
            !findings(path, lookalike.as_bytes(), &tokens).is_empty(),
            "{path}"
        );
    }
    assert_ne!(
        findings(
            "candidate.tsp",
            "https://schemas.agent-ix.org/agent-ix/engineering-assurance-release-records/"
                .as_bytes(),
            &tokens
        ),
        Vec::new()
    );
}

#[test]
#[trace("FR-017-AC-3")]
fn command_typespec_and_emitted_schemas_have_exact_url_scope() {
    let tokens: Vec<String> = Vec::new();
    for (group, schema_base, source, name, schema, module) in [
        (
            "offline-evidence",
            "https://schemas.agent-ix.org/agent-ix/offline-evidence/",
            include_str!("../typespec/offline-evidence.tsp"),
            "EvidenceRequest",
            include_str!("../engineering_assurance/schemas/offline-evidence/EvidenceRequest.json"),
            "src/offline_verify.rs",
        ),
        (
            "authorization-policy-analysis",
            "https://schemas.agent-ix.org/agent-ix/authorization-policy-analysis/",
            include_str!("../typespec/authorization-policy-analysis.tsp"),
            "PolicyQuestion",
            include_str!(
                "../engineering_assurance/schemas/authorization-policy-analysis/PolicyQuestion.json"
            ),
            "src/policy_analysis.rs",
        ),
    ] {
        let typespec = format!("typespec/{group}.tsp");
        assert_eq!(findings(&typespec, source.as_bytes(), &tokens).len(), 0);

        let lookalike = schema.replace(
            schema_base,
            &schema_base.replace("agent-ix.org", "agent-ix.org.evil.invalid"),
        );
        for path in [
            format!("engineering_assurance/schemas/{group}/{name}.json"),
            format!("schemas/{group}/{name}.json"),
        ] {
            assert!(
                findings(&path, schema.as_bytes(), &tokens).is_empty(),
                "{path}"
            );
            assert!(
                !findings(&path, lookalike.as_bytes(), &tokens).is_empty(),
                "{path}"
            );
        }
        for elsewhere in ["candidate.tsp", "typespec/main.tsp", module] {
            assert!(
                !findings(elsewhere, schema_base.as_bytes(), &tokens).is_empty(),
                "{elsewhere}"
            );
        }
    }
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn removed_onboarding_script_path_has_no_url_exemption() {
    // The retired JavaScript path must no longer have a special exemption.
    let tokens: Vec<String> = Vec::new();
    let onboarding_report_path =
        "engineering_assurance/skills/assurance-onboarding/scripts/onboard.js";
    let sibling_repo_url = ["https://github.com/agent-ix/qa-corpus/tree/main"].concat();
    assert!(
        !findings(onboarding_report_path, sibling_repo_url.as_bytes(), &tokens).is_empty(),
        "the retired script path must not retain a URL exemption"
    );
    assert!(
        !findings("candidate.md", sibling_repo_url.as_bytes(), &tokens).is_empty(),
        "an unqualified file must not inherit the onboarding report's exemption"
    );
    assert!(
        !findings("other/onboard.js", sibling_repo_url.as_bytes(), &tokens).is_empty(),
        "a same-named file elsewhere must not inherit the exemption by suffix match"
    );
    // A look-alike, squattable org must also be refused.
    let onboarding_look_alike_url = [concat!("https:", "//github.com/agent-ix-evil/x")].concat();
    assert!(
        !findings(
            onboarding_report_path,
            onboarding_look_alike_url.as_bytes(),
            &tokens
        )
        .is_empty(),
        "a look-alike agent-ix org URL must be refused"
    );
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn project_metadata_agent_ix_exemption_refuses_look_alike_orgs() {
    // No prior test exercised this branch at all. The bare org URL (the
    // plugin manifests' own `author.url`) and any URL under it must both be
    // admitted in project-metadata files, but a look-alike org must still be
    // refused — the same property the onboarding-report exemption already
    // had, that this one lacked.
    let tokens: Vec<String> = Vec::new();
    let bare_org_url = [concat!("https:", "//github.com/agent-ix")].concat();
    let org_prefixed_url = ["https://github.com/agent-ix/quoin"].concat();
    let look_alike_org_url = [concat!("https:", "//github.com/agent-ix-evil/x")].concat();
    for path in [
        "README.md",
        ".claude-plugin/plugin.json",
        "package.json",
        "package/package.json",
    ] {
        assert!(
            findings(path, bare_org_url.as_bytes(), &tokens).is_empty(),
            "{path} must admit the bare agent-ix org URL"
        );
        assert!(
            findings(path, org_prefixed_url.as_bytes(), &tokens).is_empty(),
            "{path} must admit a URL under the agent-ix org"
        );
        assert!(
            !findings(path, look_alike_org_url.as_bytes(), &tokens).is_empty(),
            "{path} must refuse a look-alike agent-ix org URL"
        );
    }
    assert!(
        !findings("candidate.md", bare_org_url.as_bytes(), &tokens).is_empty(),
        "a non-project-metadata file must not inherit this exemption"
    );
    for path in [
        "nested/package.json",
        "package/child/package.json",
        "other/package/package.json",
    ] {
        assert!(
            !findings(path, org_prefixed_url.as_bytes(), &tokens).is_empty(),
            "{path} must not inherit package metadata context by suffix"
        );
    }
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn official_clause_source_urls_match_spec_at_archive_paths() {
    let tokens: Vec<String> = Vec::new();
    for row in clause_source_rows_from_spec() {
        let source_url = clause_source_url(&row);
        for path in row.member_paths() {
            assert!(
                findings(path, source_url.as_bytes(), &tokens).is_empty(),
                "{path}"
            );
        }
        assert!(
            !findings("candidate.json", source_url.as_bytes(), &tokens).is_empty(),
            "an unrelated path must refuse {source_url}"
        );
        if row.wheel_member.is_none() {
            let unpacked = row
                .npm_member
                .strip_prefix("package/")
                .expect("an npm-only citation names an archive member");
            let wheel = format!("spec_clauses_eu_law/{unpacked}");
            for path in ["none", unpacked, &wheel] {
                assert!(
                    !findings(path, source_url.as_bytes(), &tokens).is_empty(),
                    "an npm-only URL must be refused at {path}"
                );
            }
        }
    }
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn clause_source_paths_refuse_unrelated_lookalike_and_standards_urls() {
    let tokens: Vec<String> = Vec::new();
    let rows = clause_source_rows_from_spec();
    let paths = rows
        .iter()
        .flat_map(ClauseSourceRow::member_paths)
        .collect::<std::collections::BTreeSet<_>>();
    let unrelated = ["https://example.invalid/unrelated"].concat();
    let standards = ["https://standards.example.invalid/catalog/1234"].concat();

    for path in paths {
        let source = rows
            .iter()
            .find(|row| row.member_paths().any(|member| member == path))
            .expect("each table path must have a source row");
        let lookalike = format!(
            "{}://{}.example.invalid{}",
            source.scheme, source.host, source.url_path
        );
        let same_host_wrong_path = format!(
            "{}://{}{}-unlisted",
            source.scheme, source.host, source.url_path
        );
        for rejected in [&unrelated, &lookalike, &standards, &same_host_wrong_path] {
            assert!(
                !findings(path, rejected.as_bytes(), &tokens).is_empty(),
                "{path}"
            );
        }
    }
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn eur_lex_legal_notice_is_limited_to_its_declared_member_paths() {
    let tokens: Vec<String> = Vec::new();
    let rows = clause_source_rows_from_spec();
    let legal_notice_row = rows
        .iter()
        .find(|row| row.url_path == "/content/legal-notice/legal-notice.html")
        .expect("FR-017 must scope the EUR-Lex legal notice");
    let legal_notice = clause_source_url(legal_notice_row);

    for path in rows
        .iter()
        .flat_map(ClauseSourceRow::member_paths)
        .collect::<std::collections::BTreeSet<_>>()
    {
        let explicitly_attributed = rows.iter().any(|row| {
            row.url_path == "/content/legal-notice/legal-notice.html"
                && row.member_paths().any(|member| member == path)
        });
        let observed = findings(path, legal_notice.as_bytes(), &tokens).is_empty();
        assert_eq!(observed, explicitly_attributed, "{path}");
    }
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn query_bearing_clause_sources_refuse_missing_or_altered_queries() {
    let tokens: Vec<String> = Vec::new();
    for row in clause_source_rows_from_spec()
        .into_iter()
        .filter(|row| row.query.is_some())
    {
        let query = row
            .query
            .as_deref()
            .expect("filtered query must be present");
        let url_without_query = format!("{}://{}{}", row.scheme, row.host, row.url_path);
        let url_with_altered_query = format!("{url_without_query}?{query}-changed");

        for path in row.member_paths() {
            for rejected in [&url_without_query, &url_with_altered_query] {
                assert!(
                    !findings(path, rejected.as_bytes(), &tokens).is_empty(),
                    "query mismatch must be refused at {path}"
                );
            }
        }
    }
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn whole_file_boundaries_are_typed_and_short_circuit_content() {
    let cases = [
        (
            "candidate.md",
            ContentEntryKind::SymbolicLink,
            b"ignored".as_slice(),
            ContentRightsCategory::SymbolicLink,
        ),
        (
            "candidate.pdf",
            ContentEntryKind::File,
            b"ignored".as_slice(),
            ContentRightsCategory::ForbiddenFileType,
        ),
        (
            "candidate.bin",
            ContentEntryKind::File,
            b"ignored".as_slice(),
            ContentRightsCategory::UnreviewedFileType,
        ),
        (
            "candidate.md",
            ContentEntryKind::File,
            b"text\0payload".as_slice(),
            ContentRightsCategory::BinaryControlPayload,
        ),
        (
            "candidate.md",
            ContentEntryKind::File,
            &[0xff],
            ContentRightsCategory::NonUtf8Content,
        ),
    ];
    for (path, kind, bytes, expected) in cases {
        let observed = inspect_content(path, kind, bytes, &[])
            .expect("repository-owned policy patterns must compile");
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].line, 0);
        assert_eq!(observed[0].category, expected);
    }

    for suffix in [
        "", ".cfg", ".css", ".html", ".js", ".json", ".lock", ".md", ".mod", ".mjs", ".py", ".rs",
        ".sh", ".toml", ".ts", ".txt", ".yaml", ".yml",
    ] {
        let path = format!("candidate{suffix}");
        assert!(findings(&path, b"ordinary", &[]).is_empty(), "{suffix}");
    }
    for suffix in [
        ".doc", ".docx", ".epub", ".gif", ".jpg", ".jpeg", ".ods", ".odt", ".pdf", ".png", ".ppt",
        ".pptx", ".xls", ".xlsx", ".zip",
    ] {
        let path = format!("candidate{suffix}");
        assert_eq!(
            findings(&path, b"ordinary", &[])[0].category,
            ContentRightsCategory::ForbiddenFileType,
            "{suffix}"
        );
    }

    let at_limit = "x\n".repeat(256_000);
    assert_eq!(
        findings("candidate.txt", at_limit.as_bytes(), &[]),
        [] as [engineering_assurance::content_rights::ContentRightsFinding; 0]
    );
    let oversized = vec![b'x'; 512_001];
    assert_eq!(
        findings("candidate.txt", &oversized, &[])[0].category,
        ContentRightsCategory::OversizedTextFile
    );
    let large_license = "x\n".repeat(256_001);
    for path in [
        "LICENSE",
        "package/LICENSE",
        "engineering_assurance-0.8.2.dist-info/licenses/LICENSE",
    ] {
        assert!(
            findings(path, large_license.as_bytes(), &[]).is_empty(),
            "{path}"
        );
    }

    let lfs = [
        "version ",
        concat!("https:", "//git-lfs.github.com/spec/v1\n"),
    ]
    .concat();
    let lfs_finding = findings("candidate.txt", lfs.as_bytes(), &[]);
    assert_eq!(lfs_finding[0].line, 1);
    assert_eq!(
        lfs_finding[0].category,
        ContentRightsCategory::GitLfsPointer
    );
    assert_eq!(
        findings("README.RS", b"ordinary", &[]),
        [] as [engineering_assurance::content_rights::ContentRightsFinding; 0]
    );
    assert_eq!(
        findings(".gitignore", b"ordinary", &[]),
        [] as [engineering_assurance::content_rights::ContentRightsFinding; 0]
    );
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn unsafe_paths_refuse_before_classification_and_findings_leak_no_match() {
    let unsafe_paths = [
        "",
        "/absolute.md",
        "../escape.md",
        "nested/./candidate.md",
        "nested//candidate.md",
        "nested\\candidate.md",
        "C:/candidate.md",
        "candidate.md/",
        "candidate\nname.md",
    ];
    for path in unsafe_paths {
        let observed = findings(path, b"ordinary", &[]);
        assert_eq!(observed.len(), 1, "{path:?}");
        assert_eq!(observed[0].category, ContentRightsCategory::PathInvalid);
        assert_eq!(observed[0].line, 0);
        assert_eq!(observed[0].path, None);
    }

    let secret = format!("/{}/person/private-value", "home");
    let observed = findings("candidate.md", secret.as_bytes(), &[]);
    let encoded = serde_json::to_string(&observed).expect("findings must serialize");
    assert!(!encoded.contains(&secret));
    assert_eq!(
        observed[0].category,
        ContentRightsCategory::UnixWorkstationLocation
    );
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn python_line_boundaries_and_unicode_casefold_are_preserved() {
    let boundaries = [
        "\n", "\r", "\r\n", "\u{000b}", "\u{000c}", "\u{001c}", "\u{001d}", "\u{001e}", "\u{0085}",
        "\u{2028}", "\u{2029}",
    ];
    let private = format!("/{}/person/private", "home");
    for boundary in boundaries {
        let text = format!("ordinary{boundary}{private}");
        let observed = findings("candidate.md", text.as_bytes(), &[]);
        assert_eq!(observed.len(), 1, "boundary {boundary:?}");
        assert_eq!(observed[0].line, 2, "boundary {boundary:?}");
    }

    let tokens = vec!["Straße".to_owned(), "   ".to_owned()];
    let observed = findings("candidate.md", b"STRASSE", &tokens);
    assert_eq!(observed.len(), 1);
    assert_eq!(
        observed[0].category,
        ContentRightsCategory::ProtectedLocalToken
    );
}

#[test]
#[trace("FR-028-AC-4")]
fn shared_cli_dependency_allowance_is_exact_and_metadata_only() {
    let dependency = ["https://github.com/agent-ix/ix-cli-kit"].concat();
    let tokens = Vec::new();
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "deny.toml",
        "client-evidence-service/Cargo.toml",
        "client-evidence-service/Cargo.lock",
        "production-controls-service/Cargo.toml",
        "production-controls-service/Cargo.lock",
        "fuzz/Cargo.toml",
        "fuzz/Cargo.lock",
    ] {
        for suffix in ["", "?rev=fictional#fictional"] {
            assert_eq!(
                findings(path, format!("{dependency}{suffix}").as_bytes(), &tokens),
                [] as [engineering_assurance::content_rights::ContentRightsFinding; 0]
            );
        }
        for suffix in ["-evil", "/unrelated"] {
            assert_ne!(
                findings(path, format!("{dependency}{suffix}").as_bytes(), &tokens),
                [] as [engineering_assurance::content_rights::ContentRightsFinding; 0]
            );
        }
    }
    for path in [
        "spec/candidate.md",
        "nested/Cargo.toml",
        "nested/deny.toml",
        "client-evidence-service/nested/Cargo.toml",
        "client-evidence-service/deny.toml",
        "production-controls-service/nested/Cargo.toml",
        "production-controls-service/deny.toml",
        "fuzz/deny.toml",
        "fuzz/nested/Cargo.toml",
        "fuzz/src/lib.rs",
        "fuzz/fuzz_targets/candidate.rs",
    ] {
        assert_ne!(
            findings(path, dependency.as_bytes(), &tokens),
            [] as [engineering_assurance::content_rights::ContentRightsFinding; 0]
        );
    }
}

#[test]
#[trace("FR-017-AC-5", "FR-017-CON-3")]
fn gmp_annex_11_urls_are_admitted_only_at_their_member_paths_and_query() {
    let tokens: Vec<String> = Vec::new();
    let pdf = [
        concat!(
            "https:",
            "//health.ec.europa.eu/document/download/8d305550-dd22-4dad-8463-2ddb4a1345f1_en"
        ),
        "?filename=annex11_01-2011_en.pdf",
    ]
    .concat();
    let notice = [concat!("https:", "//commission.europa.eu/legal-notice_en")].concat();
    let pdf_without_query = pdf.split('?').next().expect("split yields one part");
    let pdf_altered_query = format!("{pdf}-changed");
    let annex_paths = [
        "spec_clauses_eu_law/clauses/eu-eu-gmp-annex-11-2011-01.json",
        "package/clauses/eu-eu-gmp-annex-11-2011-01.json",
    ];
    let other_paths = [
        "spec_clauses_eu_law/clauses/eu-mdr-2017-745-2026-07-19.json",
        "package/clauses/eu-gdpr-2016-679-2016-05-04.json",
        "candidate.json",
    ];

    for path in annex_paths {
        for accepted in [&pdf, &notice] {
            assert!(
                findings(path, accepted.as_bytes(), &tokens).is_empty(),
                "{path} must admit {accepted}"
            );
        }
        for refused in [pdf_without_query, pdf_altered_query.as_str()] {
            assert!(
                !findings(path, refused.as_bytes(), &tokens).is_empty(),
                "{path} must refuse {refused}"
            );
        }
    }
    for path in other_paths {
        for refused in [&pdf, &notice] {
            assert!(
                !findings(path, refused.as_bytes(), &tokens).is_empty(),
                "{path} must refuse {refused}"
            );
        }
    }
}

#[test]
#[trace("FR-079-AC-5")]
fn a_url_written_to_escape_the_url_rule_is_refused() {
    for disguised in [
        r#"concat!("https:", "//host.example.test")"#,
        r#"["http:", "https:"]"#,
        r#"format!("{scheme}://host")"#,
        r#""//github.com/owner/name""#,
        r#""\u0068ttps:\u002f\u002fslsa.dev/provenance/v1""#,
        r#"url="${scheme}://host""#,
        r#"format!("https:{}host", "//")"#,
        r#"concat!("https://", "host")"#,
    ] {
        for path in ["src/a.rs", ".github/workflows/a.yml", "scripts/a.sh"] {
            assert!(
                findings(path, disguised.as_bytes(), &[])
                    .iter()
                    .any(|finding| finding.category
                        == ContentRightsCategory::UnapprovedExternalUrl),
                "{path} {disguised}"
            );
        }
    }
}

#[test]
#[trace("FR-079-AC-6")]
fn identifier_urls_are_admitted_by_exact_value_in_source_and_workflow_files() {
    let admitted = |path: &str, line: &str| findings(path, line.as_bytes(), &[]).is_empty();
    for identifier in [
        concat!("\"https:", "//github.com\""),
        concat!("\"https:", "//token.actions.githubusercontent.com\""),
        concat!("\"https:", "//in-toto.io/Statement/v1\""),
        concat!("\"https:", "//slsa.dev/provenance/v1\""),
        concat!("\"https:", "//cyclonedx.org/bom\""),
    ] {
        assert!(admitted("src/a.rs", identifier), "{identifier}");
        assert!(
            admitted(".github/workflows/a.yml", identifier),
            "{identifier}"
        );
        assert!(!admitted("docs/a.md", identifier), "{identifier}");
    }
    for fixture in [
        "\"https://log.example.test/api\"",
        "\"https://github.com/fictional/project\"",
    ] {
        assert!(admitted("tests/a.rs", fixture), "{fixture}");
        assert!(!admitted("docs/a.md", fixture), "{fixture}");
    }
    for refused in [
        concat!("\"https:", "//github.com/other-owner/project\""),
        concat!("\"https:", "//slsa.dev/provenance/v2\""),
        concat!("\"https:", "//example.test.attacker.net\""),
    ] {
        assert!(!admitted("src/a.rs", refused), "{refused}");
    }
}

#[test]
#[trace("FR-079-AC-7")]
fn only_public_first_party_repositories_and_reserved_hosts_are_admitted_in_source() {
    let admitted = |line: &str| findings("src/a.rs", line.as_bytes(), &[]).is_empty();
    for accepted in [
        "'https://github.com/agent-ix/quoin'",
        "\"https://github.com/agent-ix/quoin/tree/main\"",
        "\"https://github.com/agent-ix/qa-corpus?tab=readme\"",
        "\"https://github.com/agent-ix/ix-trace-rs#usage\"",
        "\"https://example.com/a\"",
        "\"https://docs.example.org/a\"",
    ] {
        assert!(admitted(accepted), "{accepted}");
    }
    for refused in [
        concat!("\"https:", "//github.com/agent-ix/unlisted-repository\""),
        concat!(
            "\"https:",
            "//github.com/agent-ix/unlisted-repository/blob/b/p\""
        ),
        concat!("\"https:", "//github.com/agent-ix/quoin-private\""),
        concat!("\"https:", "//github.com/agent-ix/quoin.git\""),
        concat!("\"https:", "//myexample.com/book.pdf\""),
        concat!("\"https:", "//fakeexample.org/book.pdf\""),
        concat!("\"https:", "//a.invalid@thirdparty.net/content\""),
        concat!("\"https:", "//a.invalid:80@thirdparty.net/content\""),
        concat!("\"HTTPS:", "//thirdparty.net/content\""),
        concat!("\"Http:", "//thirdparty.net/content\""),
    ] {
        assert!(!admitted(refused), "{refused}");
    }
    // These sources deliberately split address literals. The split spelling is
    // admitted, while a whole address still has to pass the normal allowlist.
    for path in [
        "src/content_rights.rs",
        "src/release_provenance.rs",
        "src/release_provenance_host.rs",
        "tests/content_rights_parity.rs",
        "tests/content_rights_tree_cli.rs",
    ] {
        let whole = concat!("\"https:", "//thirdparty.net/content\"");
        assert!(!findings(path, whole.as_bytes(), &[]).is_empty(), "{path}");
        let split = concat!("concat!(\"https:", "\", \"//thirdparty.net/content\")");
        assert!(findings(path, split.as_bytes(), &[]).is_empty(), "{path}");
        assert!(
            !findings("src/a.rs", split.as_bytes(), &[]).is_empty(),
            "split literals are refused elsewhere"
        );
    }
}

#[test]
#[trace("FR-095-AC-8")]
fn signet_dependency_allowance_is_exact_and_metadata_only() {
    let dependency = ["https://github.com/agent-ix/signet"].concat();
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "deny.toml",
        "client-evidence-service/Cargo.toml",
        "client-evidence-service/Cargo.lock",
        "production-controls-service/Cargo.toml",
        "production-controls-service/Cargo.lock",
        "fuzz/Cargo.toml",
        "fuzz/Cargo.lock",
        "src/content_rights.rs",
        "tests/content_rights_parity.rs",
    ] {
        for suffix in ["", "?rev=fictional#fictional"] {
            assert!(
                findings(path, format!("{dependency}{suffix}").as_bytes(), &[]).is_empty(),
                "{path} {suffix}"
            );
        }
        for suffix in ["-evil", "/unrelated", ".git"] {
            assert!(
                !findings(path, format!("{dependency}{suffix}").as_bytes(), &[]).is_empty(),
                "{path} {suffix}"
            );
        }
    }
    for path in [
        "spec/candidate.md",
        "nested/Cargo.toml",
        "nested/deny.toml",
        "client-evidence-service/nested/Cargo.lock",
        "client-evidence-service/deny.toml",
        "production-controls-service/nested/Cargo.lock",
        "production-controls-service/deny.toml",
        "fuzz/deny.toml",
        "fuzz/nested/Cargo.toml",
        "fuzz/src/lib.rs",
        "fuzz/fuzz_targets/candidate.rs",
        "src/other.rs",
    ] {
        assert!(
            !findings(path, dependency.as_bytes(), &[]).is_empty(),
            "{path}"
        );
    }
}

#[test]
#[trace("FR-123-AC-5")]
fn module_dependency_and_release_tool_urls_pass_only_in_their_own_files() {
    let dependency = "https://github.com/agent-ix/ix-module";
    let tool = "https://github.com/agent-ix/quire-cli";
    let refused = |path: &str, url: &str| !findings(path, url.as_bytes(), &[]).is_empty();
    let cargo_metadata = [
        "Cargo.toml",
        "Cargo.lock",
        "deny.toml",
        "client-evidence-service/Cargo.toml",
        "client-evidence-service/Cargo.lock",
        "production-controls-service/Cargo.toml",
        "production-controls-service/Cargo.lock",
        "fuzz/Cargo.toml",
        "fuzz/Cargo.lock",
    ];
    for path in cargo_metadata {
        for suffix in ["", "?rev=fictional#fictional"] {
            assert!(!refused(path, &format!("{dependency}{suffix}")), "{path}");
        }
        for suffix in ["-evil", "/unrelated", ".git"] {
            assert!(refused(path, &format!("{dependency}{suffix}")), "{path}");
        }
        assert!(refused(path, tool), "{path}");
    }

    let install = format!("\tcargo install --locked --git {tool} --rev fictional tool");
    assert!(!refused("Makefile", &install));
    for suffix in ["-evil", "/unrelated", ".git", "?rev=fictional"] {
        assert!(refused("Makefile", &format!("{tool}{suffix}")), "{suffix}");
    }
    assert!(refused("Makefile", dependency));

    for path in ["spec/candidate.md", "nested/Cargo.toml", "nested/Makefile"] {
        assert!(refused(path, dependency), "{path}");
        assert!(refused(path, tool), "{path}");
    }
}

#[test]
#[trace("FR-028-AC-5")]
fn service_cargo_metadata_allowance_names_only_the_listed_files() {
    let registry = concat!("https:", "//github.com/rust-lang/crates.io-index");
    let dependency = "https://github.com/agent-ix/ix-trace-rs?rev=fictional#fictional";
    for path in [
        "client-evidence-service/Cargo.toml",
        "client-evidence-service/Cargo.lock",
        "production-controls-service/Cargo.toml",
        "production-controls-service/Cargo.lock",
        "fuzz/Cargo.toml",
        "fuzz/Cargo.lock",
    ] {
        for url in [registry, dependency] {
            assert!(findings(path, url.as_bytes(), &[]).is_empty(), "{path}");
        }
        for url in [
            concat!("https:", "//github.com/agent-ix/ix-trace-rs-lookalike"),
            concat!("https:", "//github.com/agent-ix-evil/ix-trace-rs"),
            "https://example.invalid/unapproved",
        ] {
            assert!(!findings(path, url.as_bytes(), &[]).is_empty(), "{path}");
        }
    }
    for path in [
        "another/Cargo.toml",
        "another/Cargo.lock",
        "client-evidence-service/nested/Cargo.lock",
        "client-evidence-service/nested/Cargo.toml",
        "client-evidence-service/deny.toml",
        "production-controls-service/nested/Cargo.toml",
        "production-controls-service/nested/Cargo.lock",
        "production-controls-service/deny.toml",
        "fuzz/deny.toml",
        "fuzz/nested/Cargo.toml",
        "fuzz/src/lib.rs",
        "fuzz/fuzz_targets/candidate.rs",
        "production-controls-service-copy/Cargo.toml",
    ] {
        for url in [registry, dependency] {
            assert!(!findings(path, url.as_bytes(), &[]).is_empty(), "{path}");
        }
    }
}

#[test]
#[trace("FR-079-AC-6", "FR-079-AC-7")]
fn customer_service_source_urls_follow_only_the_named_source_paths() {
    let issuer = engineering_assurance::identifiers::GITHUB_ACTIONS_ISSUER;
    let fixture = "https://idp.example.invalid/realm";
    for path in [
        "client-evidence-service/src/cloud_objects.rs",
        "client-evidence-service/src/destination.rs",
        "client-evidence-service/src/identity.rs",
        "client-evidence-service/src/private_store.rs",
        "client-evidence-service/src/view.rs",
    ] {
        for url in [issuer, fixture] {
            assert!(findings(path, url.as_bytes(), &[]).is_empty(), "{path}");
        }
        for url in [
            concat!("https:", "//idp.example.invalid.evil.invalidhost"),
            concat!("https:", "//github.com/agent-ix/nonpublic-repository"),
            concat!("https:", "//token.actions.githubusercontent.com/lookalike"),
        ] {
            assert!(!findings(path, url.as_bytes(), &[]).is_empty(), "{path}");
        }
    }
    for path in [
        "client-evidence-service/src/unlisted.rs",
        "client-evidence-service/src/nested/view.rs",
        "production-controls-service/src/controls.rs",
        "production-controls-service/src/host.rs",
        "another/src/view.rs",
    ] {
        for url in [issuer, fixture] {
            assert!(!findings(path, url.as_bytes(), &[]).is_empty(), "{path}");
        }
    }
}
