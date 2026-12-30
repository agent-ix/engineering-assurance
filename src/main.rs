// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Native Engineering Assurance command-line boundary.

#![forbid(unsafe_code)]

mod agent_evals_approval;
mod agent_evals_host;
mod agent_evals_provider;
mod agent_step_report_host;
mod approval_gate_host;
#[cfg(feature = "guided-approval")]
mod approval_guided_host;
mod approval_rekor;
mod approval_tag_host;
mod approval_trail_host;
mod approval_verify_host;
mod assurance_package_host;
mod attestation_verify_host;
mod cedar_analysis_host;
mod cedar_change_impact_host;
mod change_gate_host;
mod content_rights_host;
mod evaluation_report_host;
mod execution_observation_host;
mod feature_risk_rating_host;
mod github_trust_root_host;
mod integration_evidence_host;
mod manifest_host;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../tests/support/offline_evidence.rs"]
mod offline_evidence;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../tests/support/offline_fixture.rs"]
mod offline_fixture;
mod offline_git;
mod offline_release_host;
mod offline_revocation;
mod offline_signet_host;
mod offline_ssh;
#[cfg(test)]
use offline_ssh::ssh_key_fixture as offline_ssh_key;
mod offline_verify_host;
mod onboard_report;
mod onboarding_host;
mod package_archive;
mod package_audit_host;
mod package_host;
mod package_install;
mod package_tree_host;
mod presentation_host;
mod process_host;
mod producer_execute_host;
mod producer_identity;
mod proof_checkpoint_host;
mod quoin_release;
mod receipt_host;
mod release_changes_host;
mod release_command_host;
mod release_decision_host;
mod release_evidence_host;
mod release_history_host;
mod release_host;
mod release_input_host;
#[cfg(test)]
mod release_outcome_tests;
mod release_provenance_host;
mod release_range_host;
mod release_report_host;
mod release_roles_host;
mod release_setup_host;
mod release_summary_host;
mod release_tool_host;
mod request_schemas;
mod scope_footprint_host;
mod selftest_host;
mod signature_verify_host;
mod signer_policy_host;
mod tag_receipt_host;
#[cfg(test)]
mod test_support;
mod verifier_tools;
mod workflow_host;

use std::{
    fmt::Write as _,
    fs,
    io::{self, Read, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Arg, ArgMatches, Command};
use engineering_assurance::content_rights::ContentRightsTreeOutcome;
use engineering_assurance::onboarding;
use engineering_assurance::package_lifecycle::PackageLifecycleResult;
use engineering_assurance::workflow;
use engineering_assurance::workflow_invariants;
use ix_trace_rs::implements;
use serde::Serialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const ERROR_PROTOCOL: &str = "engineering-assurance.error/v1";
const APPROVAL_TAG_CAPABILITY: &str = "approval-tag";
const APPROVAL_GATE_CAPABILITY: &str = "review-gate";
const APPROVAL_VERIFY_CAPABILITY: &str = "approval-verify";
const APPROVAL_TRAIL_CAPABILITY: &str = "approval-trail";
const ATTESTATION_VERIFY_CAPABILITY: &str = "attestation-verify";
const AGENT_EVALS_PROVIDER_CAPABILITY: &str = "agent-evals-provider";
const AGENT_EVALS_CAPABILITY: &str = "agent-evals";
const AGENT_STEP_REPORT_CAPABILITY: &str = "agent-step-report";
const ASSURANCE_PACKAGE_CAPABILITY: &str = "assurance-package";
const CONTENT_RIGHTS_TREE_CAPABILITY: &str = "content-rights-tree";
const EVALUATION_AGGREGATE_CAPABILITY: &str = "evaluation-aggregate";
const INTEGRATION_EVIDENCE_CAPABILITY: &str = "integration-evidence";
const MANIFEST_VALIDATE_CAPABILITY: &str = "manifest-validate";
const ONBOARDING_CAPABILITY: &str = "onboarding";
const ONBOARD_REPORT_CAPABILITY: &str = "onboard-report";
const OFFLINE_VERIFY_CAPABILITY: &str = "offline-verify";
const PACKAGE_AUDIT_CAPABILITY: &str = "package-audit";
const PACKAGE_LIFECYCLE_CAPABILITY: &str = "package-lifecycle";
const PRODUCER_EXECUTE_CAPABILITY: &str = "producer-execute";
const CEDAR_ANALYSIS_CAPABILITY: &str = "cedar-analysis";
const PROOF_CHECKPOINT_VERIFY_CAPABILITY: &str = "proof-checkpoint-verify";
const RELEASE_CHANGES_CAPABILITY: &str = "release-changes";
const RELEASE_HISTORY_CAPABILITY: &str = "release-history";
const RELEASE_DECISION_CAPABILITY: &str = "release-decision";
const FEATURE_RISK_RATING_CAPABILITY: &str = "feature-risk-rating";
const RATING_ACCEPTANCE_CAPABILITY: &str = "rating-acceptance";
const RELEASE_VERIFY_CAPABILITY: &str = "release-verify";
const RELEASE_EVIDENCE_VERIFY_CAPABILITY: &str = "release-evidence-verify";
const RELEASE_CAPABILITY: &str = "release";
const RELEASE_SETUP_CAPABILITY: &str = "release-setup";
const RELEASE_ROLES_CAPABILITY: &str = "release-roles";
const RELEASE_SUMMARY_CAPABILITY: &str = "release-summary";
const GITLAB_RELEASE_SIGN_CAPABILITY: &str = "gitlab-release-sign";
const RELEASE_TOOL_RESOLVE_CAPABILITY: &str = "release-tool-resolve";
const RELEASE_TOOL_INSTALL_CAPABILITY: &str = "release-tool-install";
const EXECUTION_OBSERVATION_VERIFY_CAPABILITY: &str = "execution-observation-verify";
const ARTIFACT_SUBJECTS_CAPABILITY: &str = "artifact-subjects";
const GITLAB_RELEASE_VERIFY_CAPABILITY: &str = "gitlab-release-verify";
const BLOB_SIGNATURE_VERIFY_CAPABILITY: &str = "blob-signature-verify";
const RELEASE_RECORD_SBOM_CAPABILITY: &str = "release-record-sbom";
const RELEASE_ATTEST_INPUTS_CAPABILITY: &str = "release-attest-inputs";
const RECEIPT_NOTE_CAPABILITY: &str = "receipt-note";
const RECEIPT_MISSING_CAPABILITY: &str = "receipt-missing";
const RECEIPT_VERIFY_CAPABILITY: &str = "receipt-verify";
const RECEIPT_RECORD_CAPABILITY: &str = "receipt-record";
const TAG_RECEIPT_RECORD_CAPABILITY: &str = "tag-receipt-record";
const TAG_RECEIPT_NOTE_CAPABILITY: &str = "tag-receipt-note";
const SCOPE_FOOTPRINT_CAPABILITY: &str = "scope-footprint";
const SIGNATURE_VERIFY_CAPABILITY: &str = "signature-verify";
const WORKFLOW_INVARIANTS_CAPABILITY: &str = "workflow-invariants";
const WORKFLOW_HOST_CAPABILITY: &str = "workflow-host";
const MAX_STDIN_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize)]
struct MachineError<'a> {
    protocol: &'static str,
    capability: &'static str,
    code: &'a str,
    message: &'a str,
}

#[allow(clippy::too_many_lines, reason = "one flat list of subcommands")]
fn command() -> Command {
    Command::new(engineering_assurance::PACKAGE_NAME)
        .version(engineering_assurance::PACKAGE_VERSION)
        .about("Engineering Assurance native command boundary")
        .disable_help_subcommand(true)
        .subcommand_required(true)
        .subcommand(agent_evals_provider_command())
        .subcommand(agent_evals_command())
        .subcommand(agent_step_report_command())
        .subcommand(assurance_package_command())
        .subcommand(
            Command::new(CONTENT_RIGHTS_TREE_CAPABILITY)
                .about("Inspect one complete Git-selected repository tree for content rights")
                .arg(
                    Arg::new("root")
                        .long("root")
                        .value_name("PATH")
                        .value_parser(clap::value_parser!(PathBuf))
                        .required(true),
                ),
        )
        .subcommand(release_tool_resolve_command())
        .subcommand(release_tool_install_command())
        .subcommand(
            Command::new(EVALUATION_AGGREGATE_CAPABILITY)
                .about("Build a complete-only aggregate of retained evaluation reports")
                .arg(required_path_arg("root"))
                .arg(required_path_arg("workspace-root"))
                .arg(
                    Arg::new("report")
                        .long("report")
                        .value_name("PATH")
                        .value_parser(clap::value_parser!(PathBuf))
                        .action(clap::ArgAction::Append)
                        .required(true),
                )
                .arg(required_path_arg("output")),
        )
        .subcommand(integration_evidence_command())
        .subcommand(manifest_validate_command())
        .subcommand(
            Command::new(ONBOARDING_CAPABILITY)
                .about("Inventory a selected repository and produce a bounded onboarding result"),
        )
        .subcommand(
            Command::new(ONBOARD_REPORT_CAPABILITY)
                .about("Explain the installed assurance schemas and inventory a repository"),
        )
        .subcommand(
            Command::new(PACKAGE_AUDIT_CAPABILITY)
                .about("Build and audit the private wheel and npm distributions")
                .arg(
                    Arg::new("root")
                        .long("root")
                        .value_name("PATH")
                        .value_parser(clap::value_parser!(PathBuf))
                        .required(true),
                ),
        )
        .subcommand(producer_execute_command())
        .subcommand(cedar_analysis_command())
        .subcommand(scope_footprint_command())
        .subcommand(selftest_host::command())
        .subcommand(signature_verify_command())
        .subcommand(proof_checkpoint_verify_command())
        .subcommand(attestation_verify_command())
        .subcommand(approval_verify_command())
        .subcommand(approval_tag_command())
        .subcommand(approval_trail_command())
        .subcommand(approval_gate_command())
        .subcommands(release_commands())
        .subcommand(receipt_note_command())
        .subcommand(receipt_missing_command())
        .subcommand(receipt_verify_command())
        .subcommand(receipt_record_command())
        .subcommands(tag_receipt_commands())
        .subcommand(release_changes_command())
        .subcommand(release_history_command())
        .subcommand(release_decision_command())
        .subcommand(feature_risk_rating_command())
        .subcommand(rating_acceptance_command())
        .subcommand(
            Command::new(WORKFLOW_INVARIANTS_CAPABILITY)
                .about("Evaluate a closed workflow projection against named invariants"),
        )
        .subcommand(
            Command::new(WORKFLOW_HOST_CAPABILITY)
                .about("Coordinate a bound workflow lifecycle through ix-flow"),
        )
        .subcommand(
            Command::new(PACKAGE_LIFECYCLE_CAPABILITY)
                .about("Stage, clean, or refuse publication of the npm artifact bundle")
                .subcommand_required(true)
                .subcommand(package_root_command(
                    "stage",
                    "Stage the fixed npm module payload",
                ))
                .subcommand(package_root_command(
                    "clean",
                    "Remove an exactly corresponding staged npm payload",
                ))
                .subcommand(
                    Command::new("refuse-publication")
                        .about("Unconditionally refuse public npm publication")
                        .arg(npm_hook_arg()),
                ),
        )
}

fn agent_step_report_command() -> Command {
    let commit = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name("COMMIT")
            .allow_hyphen_values(true)
            .help(help)
            .required(true)
    };
    Command::new(AGENT_STEP_REPORT_CAPABILITY)
        .about("Name what an agent step changed, or refuse a change of signers or workflows")
        .arg(required_path_arg("repository").help("Repository that holds both commits"))
        .arg(commit("base", "Commit the agent started from"))
        .arg(commit("head", "Commit with the agent's change"))
}

#[implements("FR-104-AC-7")]
fn run_agent_step_report(arguments: &ArgMatches) -> ExitCode {
    let required = "the command definition requires this option";
    let commit = |name| arguments.get_one::<String>(name).expect(required);
    let repository = arguments.get_one::<PathBuf>("repository").expect(required);
    match agent_step_report_host::execute(repository, commit("base"), commit("head")) {
        Ok(report) => match ix_cli_kit::streams::write_primary_stdout(report.as_bytes()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write the agent step report: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            AGENT_STEP_REPORT_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn producer_execute_command() -> Command {
    Command::new(PRODUCER_EXECUTE_CAPABILITY)
        .about("Run one bounded producer-execution request and print the canonical result")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Producer-execution request document, or - to read it from stdin")
                .required_unless_present("schema")
                .conflicts_with("schema"),
        )
        .arg(
            Arg::new("schema")
                .long("schema")
                .value_name("KIND")
                .value_parser(["request", "result"])
                .help("Print the published request or result JSON Schema"),
        )
}

/// What a `holds` verdict does not cover.
const CEDAR_ANALYSIS_LIMIT: &str = "\
A holds verdict covers only requests and entities that conform to the supplied
schema. It says nothing about a service that does not validate its entities
against that schema. `cedar validate` is the separate check that finds a policy
which does not fit its schema, and it is not complete either.

Cedar leaves policy templates out of the analysis and rejects a policy that reads
an optional attribute without a `has` check. Both give analysis_failed: write the
template links out as ordinary policies, and add the check.";

#[implements("FR-117-AC-12", "FR-117-AC-13")]
fn cedar_analysis_command() -> Command {
    let version = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name("VERSION")
            .help(help)
            .required(true)
    };
    let revision = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name("REVISION")
            .allow_hyphen_values(true)
            .requires("change-impact")
            .help(help)
    };
    Command::new(CEDAR_ANALYSIS_CAPABILITY)
        .about("Answer a policy-analysis question set with Cedar symbolic analysis")
        .after_help(CEDAR_ANALYSIS_LIMIT)
        .arg(required_path_arg("questions").help("Question-set document"))
        .arg(required_path_arg("result").help("Result file to create; it must not exist"))
        .arg(required_path_arg("cedar").help("Absolute path of the Cedar CLI"))
        .arg(version(
            "cedar-version",
            "Release that the Cedar CLI must report",
        ))
        .arg(required_path_arg("cvc5").help("Absolute path of the cvc5 solver"))
        .arg(version("cvc5-version", "Release that cvc5 must report"))
        .arg(
            Arg::new("change-impact")
                .long("change-impact")
                .action(clap::ArgAction::SetTrue)
                .requires_all(["repository", "from", "to"])
                .help("Report whether access widened between two git revisions instead"),
        )
        .arg(
            required_path_arg("repository")
                .required(false)
                .requires("change-impact")
                .help("Root of the local git repository that holds the policy"),
        )
        .arg(revision("from", "Earlier git revision"))
        .arg(revision("to", "Later git revision"))
}

fn run_cedar_analysis(arguments: &ArgMatches) -> ExitCode {
    let required = "the command definition requires this option";
    let path = |name| arguments.get_one::<PathBuf>(name).expect(required).clone();
    let text = |name| arguments.get_one::<String>(name).expect(required).clone();
    let options = cedar_analysis_host::Options {
        questions: path("questions"),
        result: path("result"),
        cedar: path("cedar"),
        cedar_version: text("cedar-version"),
        cvc5: path("cvc5"),
        cvc5_version: text("cvc5-version"),
        change_impact: arguments.get_flag("change-impact").then(|| {
            cedar_analysis_host::ChangeImpactOptions {
                repository: path("repository"),
                from: text("from"),
                to: text("to"),
            }
        }),
    };
    match cedar_analysis_host::execute(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => emit_error(CEDAR_ANALYSIS_CAPABILITY, error.code(), &error.to_string()),
    }
}

fn scope_footprint_command() -> Command {
    Command::new(SCOPE_FOOTPRINT_CAPABILITY)
        .about("Verify a declared change scope against the candidate change footprint")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Scope-footprint request document, or - to read it from stdin")
                .required(true),
        )
}

fn signature_verify_command() -> Command {
    Command::new(SIGNATURE_VERIFY_CAPABILITY)
        .about("Report whether a commit or annotated tag carries a valid SSH signature")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Signature-verify request document, or - to read it from stdin")
                .required(true),
        )
}

fn assurance_package_operation(operation: &'static str) -> Command {
    Command::new(operation)
        .about("Run one bounded assurance-package operation")
        .arg(required_path_arg("request"))
}

#[implements("FR-070-AC-19")]
fn assurance_package_command() -> Command {
    Command::new(ASSURANCE_PACKAGE_CAPABILITY)
        .about("Prepare, seal, or independently verify a frozen assurance package")
        .subcommand_required(true)
        .subcommand(assurance_package_operation("prepare"))
        .subcommand(assurance_package_operation("seal"))
        .subcommand(assurance_package_operation("verify"))
        .subcommand(assurance_package_operation("verify-release"))
        .subcommand(
            Command::new("release-seal")
                .about("Seal, verify, and assemble the protected release package handoff")
                .arg(required_path_arg("package-root"))
                .arg(required_path_arg("prepare-result"))
                .arg(required_path_arg("policy"))
                .arg(required_path_arg("trusted-root"))
                .arg(required_path_arg("release-subjects"))
                .arg(required_path_arg("output"))
                .arg(Arg::new("repository").long("repository").required(true))
                .arg(Arg::new("server-url").long("server-url").required(true))
                .arg(Arg::new("tag").long("tag").required(true))
                .arg(Arg::new("tooling-tag").long("tooling-tag").required(true))
                .arg(Arg::new("commit").long("commit").required(true))
                .arg(Arg::new("run-id").long("run-id").required(true))
                .arg(Arg::new("run-attempt").long("run-attempt").required(true))
                .arg(
                    Arg::new("expected-policy-sha256")
                        .long("expected-policy-sha256")
                        .required(true),
                ),
        )
        .subcommand(
            Command::new("release-preflight")
                .about("Validate an optional release package handoff against protected policy")
                .arg(required_path_arg("handoff-dir"))
                .arg(required_path_arg("protected-base"))
                .arg(required_path_arg("output"))
                .arg(
                    Arg::new("artifact-name")
                        .long("artifact-name")
                        .default_value(""),
                )
                .arg(
                    Arg::new("policy-path")
                        .long("policy-path")
                        .default_value(""),
                )
                .arg(Arg::new("tooling-tag").long("tooling-tag").required(true)),
        )
}

fn proof_checkpoint_verify_command() -> Command {
    Command::new(PROOF_CHECKPOINT_VERIFY_CAPABILITY)
        .about("Verify a signed proof-integrity checkpoint against one exact annotated tag object")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Proof-checkpoint-verify request document, or - to read it from stdin")
                .required(true),
        )
}

fn attestation_verify_command() -> Command {
    Command::new(ATTESTATION_VERIFY_CAPABILITY)
        .about("Verify a signed release-attestation set against the release and protected policies")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Attestation-verify request document, or - to read it from stdin")
                .required(true),
        )
}

fn approval_verify_command() -> Command {
    let command = Command::new(APPROVAL_VERIFY_CAPABILITY)
        .about("Report whether a signed annotated tag approves one change-assurance record")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Approval-verify request document, or - to read it from stdin")
                .required(true),
        );
    #[cfg(target_os = "linux")]
    let command = command.arg(
        Arg::new("inherit-process-group")
            .long("inherit-process-group")
            .action(clap::ArgAction::SetTrue)
            .help("Keep tools in the ProducerExecutor invocation's process group"),
    );
    command
}

fn receipt_note_command() -> Command {
    Command::new(RECEIPT_NOTE_CAPABILITY)
        .about("Read or store a receipt bundle set in the fixed Git notes ref")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Receipt-note request document, or - to read it from stdin")
                .required(true),
        )
}

fn receipt_missing_command() -> Command {
    Command::new(RECEIPT_MISSING_CAPABILITY)
        .about("List first-parent commits without a verified receipt")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Receipt-missing request document, or - to read it from stdin")
                .required(true),
        )
}

fn receipt_verify_command() -> Command {
    Command::new(RECEIPT_VERIFY_CAPABILITY)
        .about("Verify the signed receipt note for one commit against protected-base policy")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Receipt-verify request document, or - to read it from stdin")
                .required(true),
        )
}

fn tag_receipt_commands() -> [Command; 2] {
    [
        tag_receipt_command(
            TAG_RECEIPT_RECORD_CAPABILITY,
            "Read one pushed tag and sign its tag receipt",
        ),
        tag_receipt_command(
            TAG_RECEIPT_NOTE_CAPABILITY,
            "Store a signed tag receipt in the notes ref and push it",
        ),
    ]
}

fn tag_receipt_command(name: &'static str, about: &'static str) -> Command {
    Command::new(name).about(about).arg(
        Arg::new("request")
            .long("request")
            .value_name("JSON")
            .help("Request document, or - to read it from stdin")
            .required(true),
    )
}

fn receipt_record_command() -> Command {
    Command::new(RECEIPT_RECORD_CAPABILITY)
        .about("Build, sign and publish one receipt from retained inputs and gate evidence")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Receipt-record request document, or - to read it from stdin")
                .required(true),
        )
}

fn approval_gate_command() -> Command {
    Command::new(APPROVAL_GATE_CAPABILITY)
        .about("Evaluate a pull request's platform reviews against the protected-base role policy")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Review-gate request document, or - to read it from stdin")
                .required(true),
        )
        .arg(
            Arg::new("managed-signers-repository")
                .long("managed-signers-repository")
                .value_parser(clap::value_parser!(PathBuf))
                .help("Absolute checkout for managed signer policy verification")
                .requires_all(["protected-ref", "merge-preview"]),
        )
        .arg(
            Arg::new("protected-ref")
                .long("protected-ref")
                .help("Fetched protected branch ref under refs/remotes/origin/")
                .requires("managed-signers-repository"),
        )
        .arg(
            Arg::new("merge-preview")
                .long("merge-preview")
                .help("GitHub merge preview's full commit id")
                .requires("managed-signers-repository"),
        )
        .arg(
            Arg::new("change-gate-policy")
                .long("change-gate-policy")
                .value_parser(clap::value_parser!(PathBuf))
                .help("Change-gate policy from the protected base revision"),
        )
}

fn approval_tag_command() -> Command {
    let command = Command::new(APPROVAL_TAG_CAPABILITY)
        .about("Write one signed annotated approval tag for a change-assurance record")
        .args(request_schema_args("Approval-tag request document"));
    #[cfg(feature = "guided-approval")]
    let command = approval_guided_host::arguments(command);
    command
}

fn release_decision_command() -> Command {
    Command::new(RELEASE_DECISION_CAPABILITY)
        .about(
            "Present a release candidate to its decision owner and record their release or reject",
        )
        .args(request_schema_args("Release-decision request document"))
}

fn feature_risk_rating_command() -> Command {
    Command::new(FEATURE_RISK_RATING_CAPABILITY)
        .about("Present a feature risk rating to its named human decision owner")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Feature-risk-rating request document, or - to read it from stdin")
                .required(true),
        )
}

fn rating_acceptance_command() -> Command {
    Command::new(RATING_ACCEPTANCE_CAPABILITY)
        .about("Check feature risk rating commits through signature-verify")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Rating-acceptance request document, or - to read it from stdin")
                .required(true),
        )
}

/// The release commands, the release verification commands and the observation verifier.
fn release_commands() -> [Command; 14] {
    [
        release_setup_command(),
        release_cut_command(),
        release_verify_command(),
        offline_verify_command(),
        release_evidence_verify_command(),
        release_roles_command(),
        gitlab_release_sign_command(),
        release_summary_command(),
        execution_observation_verify_command(),
        request_command(
            ARTIFACT_SUBJECTS_CAPABILITY,
            "Write the in-toto subject list of the files in a directory",
        ),
        request_command(
            BLOB_SIGNATURE_VERIFY_CAPABILITY,
            "Verify a file a GitHub Actions workflow signed",
        ),
        request_command(
            GITLAB_RELEASE_VERIFY_CAPABILITY,
            "Verify a signed GitLab release set against the release files",
        ),
        request_command(
            RELEASE_RECORD_SBOM_CAPABILITY,
            "Write the SBOM that a release record binds, from the release commit",
        ),
        request_command(
            RELEASE_ATTEST_INPUTS_CAPABILITY,
            "Check the files of a signing job and write the SBOM to sign",
        ),
    ]
}

fn release_setup_command() -> Command {
    Command::new(RELEASE_SETUP_CAPABILITY)
        .about("Make or reuse a release signing key, list it for the maintainer and set git to sign with it")
        .arg(
            Arg::new("key-type")
                .long("key-type")
                .value_name("TYPE")
                .default_value("ed25519-sk")
                .help("Key type passed unchanged to ssh-keygen -t"),
        )
        .arg(
            Arg::new("key")
                .long("key")
                .value_name("PATH")
                .value_parser(clap::value_parser!(PathBuf))
                .default_value("~/.ssh/release")
                .help("The private key file"),
        )
        .arg(
            Arg::new("principal")
                .long("principal")
                .value_name("EMAIL")
                .help("The identity listed for the key; defaults to git user.email"),
        )
        .arg(
            Arg::new("reuse")
                .long("reuse")
                .action(clap::ArgAction::SetTrue)
                .help("Use the existing key instead of making one"),
        )
}

#[implements("FR-094-AC-10")]
#[allow(clippy::too_many_lines, reason = "one flat list of arguments")]
fn release_cut_command() -> Command {
    Command::new(RELEASE_CAPABILITY)
        .about("Cut a signed, verified release tag from the committed HEAD and push it")
        .arg(Arg::new("tag").value_name("TAG").required(true))
        .arg(Arg::new("name").long("name").value_name("NAME").help(
            "The release name; defaults to the last segment of the origin URL, \
                     or to the working tree folder name where that segment is `origin`",
        ))
        .arg(
            Arg::new("decision-owner")
                .long("decision-owner")
                .value_name("PRINCIPAL")
                .help("The person who decides and signs; defaults to git user.email"),
        )
        .arg(
            Arg::new("snapshot")
                .long("snapshot")
                .value_name("FILE")
                .value_parser(clap::value_parser!(PathBuf))
                .help("The release evidence snapshot to commit"),
        )
        .arg(
            Arg::new("sbom")
                .long("sbom")
                .value_name("FILE")
                .value_parser(clap::value_parser!(PathBuf))
                .requires("sbom-path")
                .help("The final CycloneDX JSON SBOM to commit"),
        )
        .arg(
            Arg::new("sbom-path")
                .long("sbom-path")
                .value_name("PATH")
                .requires("sbom")
                .help("Repository-relative destination for the SBOM"),
        )
        .arg(
            Arg::new("evidence-status")
                .long("evidence-status")
                .value_name("FILE")
                .value_parser(clap::value_parser!(PathBuf))
                .help("A Quoin evidence-status file to show the decision"),
        )
        .arg(
            Arg::new("soup-report")
                .long("soup-report")
                .value_name("FILE")
                .value_parser(clap::value_parser!(PathBuf))
                .help("A Quoin SOUP report file to show the decision"),
        )
        .arg(
            Arg::new("accept-anomaly")
                .long("accept-anomaly")
                .value_name("ID_OR_PATH")
                .action(clap::ArgAction::Append)
                .help("Accept a listed anomaly id or unreadable path; repeatable"),
        )
        .arg(
            Arg::new("quoin")
                .long("quoin")
                .value_name("PROGRAM")
                .default_value("quoin")
                .help("The Quoin 0.46.0 executable that writes the anomaly report"),
        )
        .arg(
            Arg::new("push")
                .long("push")
                .action(clap::ArgAction::SetTrue)
                .conflicts_with("no-push")
                .help("Push the verified tag to origin (the default)"),
        )
        .arg(
            Arg::new("no-push")
                .long("no-push")
                .action(clap::ArgAction::SetTrue)
                .help("Stop after local verification"),
        )
        .arg(
            Arg::new("ix-flow")
                .long("ix-flow")
                .value_name("PROGRAM")
                .default_value("ix-flow")
                .help("The ix-flow executable of the release-decision workflow"),
        )
        .arg(
            Arg::new("skill-root")
                .long("skill-root")
                .value_name("DIR")
                .value_parser(clap::value_parser!(PathBuf))
                .help(
                    "The installed assurance-onboarding skill; defaults to the one under IX_HOME",
                ),
        )
        .arg(
            Arg::new("second-signature-key")
                .long("second-signature-key")
                .value_name("PATH")
                .value_parser(clap::value_parser!(PathBuf))
                .help("Companion key file, by absolute path, that adds a second signature"),
        )
}

fn release_verify_command() -> Command {
    Command::new(RELEASE_VERIFY_CAPABILITY)
        .about("Report whether a signed annotated tag is a named person's release of its parent commit")
        .args(request_schema_args("Release-verify request document"))
        .arg(
            Arg::new("report")
                .long("report")
                .value_name("PATH")
                .value_parser(clap::value_parser!(PathBuf))
                .conflicts_with("schema")
                .help("Write a plain-text copy of the verdict to this file"),
        )
}

fn release_roles_command() -> Command {
    Command::new(RELEASE_ROLES_CAPABILITY)
        .about("Verify release roles from the exact merged pull request and retained statements")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Release-roles request document, or - to read it from stdin")
                .required(true),
        )
}

fn gitlab_release_sign_command() -> Command {
    request_command(
        GITLAB_RELEASE_SIGN_CAPABILITY,
        "Run protected release gates and produce an offline GitLab-signed release set (receiver policy comes from EA_GITLAB_RELEASE_RECEIVER_CONFIG)",
    )
}

fn release_evidence_verify_command() -> Command {
    Command::new(RELEASE_EVIDENCE_VERIFY_CAPABILITY)
        .about("Authenticate source-signed release provenance and bind it to the tag and artifacts")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Release-evidence verification request, or - to read it from stdin")
                .required(true),
        )
}

/// A command whose only argument is its JSON request.
fn request_command(name: &'static str, about: &'static str) -> Command {
    Command::new(name).about(about).arg(
        Arg::new("request")
            .long("request")
            .value_name("JSON")
            .help("Request document, or - to read it from stdin")
            .required(true),
    )
}

fn offline_verify_command() -> Command {
    request_command(
        OFFLINE_VERIFY_CAPABILITY,
        "Verify release and assurance evidence offline with supplied trust inputs",
    )
    .arg(
        Arg::new("report")
            .long("report")
            .value_name("PATH")
            .value_parser(clap::value_parser!(PathBuf))
            .help("Write a plain-text report; an existing file is not replaced"),
    )
}

fn execution_observation_verify_command() -> Command {
    Command::new(EXECUTION_OBSERVATION_VERIFY_CAPABILITY)
        .about("Authenticate a signed execution observation and report the run that signed it")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Execution-observation verification request, or - to read it from stdin")
                .required(true),
        )
}

fn release_summary_command() -> Command {
    Command::new(RELEASE_SUMMARY_CAPABILITY)
        .about("Build and sign the release verification summary from the three input attestations")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Release-summary request document, or - to read it from stdin")
                .required(true),
        )
}

fn release_changes_command() -> Command {
    Command::new(RELEASE_CHANGES_CAPABILITY)
        .about("List the paths changed and the evidence runs added since the previous release")
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Release-changes request document, or - to read it from stdin")
                .required(true),
        )
}

fn release_history_command() -> Command {
    Command::new(RELEASE_HISTORY_CAPABILITY)
        .about("List the change-assurance records merged since the previous release")
        .args(request_schema_args("Release-history request document"))
}

fn request_schema_args(request_help: &'static str) -> [Arg; 2] {
    [
        Arg::new("request")
            .long("request")
            .value_name("JSON")
            .help(format!("{request_help}, or - to read it from stdin"))
            .required_unless_present("schema")
            .conflicts_with("schema"),
        Arg::new("schema")
            .long("schema")
            .value_name("KIND")
            .value_parser(["request"])
            .help("Print the published request JSON Schema"),
    ]
}

fn approval_trail_command() -> Command {
    Command::new(APPROVAL_TRAIL_CAPABILITY)
        .about(
            "List every signed approval tag that names one change-assurance record, oldest first",
        )
        .arg(
            Arg::new("request")
                .long("request")
                .value_name("JSON")
                .help("Approval-trail request document, or - to read it from stdin")
                .required(true),
        )
        .arg(
            Arg::new("format")
                .long("format")
                .value_parser(["json", "table"])
                .default_value("json"),
        )
}

fn agent_evals_provider_command() -> Command {
    Command::new(AGENT_EVALS_PROVIDER_CAPABILITY)
        .about("Serve Engineering Assurance evaluation semantics to cli-agent-evals")
        .arg(required_path_arg("root"))
}

fn agent_evals_command() -> Command {
    Command::new(AGENT_EVALS_CAPABILITY)
        .arg(required_path_arg("root"))
        .arg(Arg::new("agent").long("agent").required(true))
        .arg(
            Arg::new("run")
                .long("run")
                .value_parser(["canary", "all"])
                .default_value("canary"),
        )
        .arg(Arg::new("filter").long("filter"))
        .arg(Arg::new("model").long("model"))
        .arg(
            Arg::new("keep")
                .long("keep")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(required_path_arg("report"))
}

fn integration_evidence_command() -> Command {
    Command::new(INTEGRATION_EVIDENCE_CAPABILITY)
        .about("Verify typed Quire traceability")
        .arg(required_path_arg("root"))
        .arg(
            Arg::new("quire")
                .long("quire")
                .value_name("COMMAND")
                .default_value("quire"),
        )
}

fn manifest_validate_command() -> Command {
    Command::new(MANIFEST_VALIDATE_CAPABILITY)
        .about(
            "Qualify the Engineering Assurance module against explicit schema and \
             edge-registry roots",
        )
        .arg(required_path_arg("root"))
        .arg(required_path_arg("schema-root"))
        .arg(required_path_arg("registry-root"))
}

fn package_root_command(name: &'static str, about: &'static str) -> Command {
    Command::new(name)
        .about(about)
        .arg(
            Arg::new("root")
                .long("root")
                .value_name("PATH")
                .value_parser(clap::value_parser!(PathBuf))
                .required(true),
        )
        .arg(npm_hook_arg())
}

fn npm_hook_arg() -> Arg {
    Arg::new("npm-hook")
        .long("npm-hook")
        .action(clap::ArgAction::SetTrue)
        .help("Leave stdout to the invoking npm lifecycle command")
}

fn main() -> ExitCode {
    #[cfg(target_os = "macos")]
    if std::env::args_os().nth(1).is_some_and(|argument| {
        argument == engineering_assurance::producer_execution::__private::MACOS_EXPORT_CHILD_ARG
    }) {
        return producer_execute_host::macos_export_child();
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|argument| argument == ONBOARD_REPORT_CAPABILITY)
    {
        return onboard_report::run_argv();
    }
    let matches = command().get_matches();
    match matches.subcommand() {
        Some((AGENT_EVALS_CAPABILITY, arguments)) => run_agent_evals(arguments),
        Some((AGENT_EVALS_PROVIDER_CAPABILITY, arguments)) => run_agent_evals_provider(arguments),
        Some((AGENT_STEP_REPORT_CAPABILITY, arguments)) => run_agent_step_report(arguments),
        Some((ASSURANCE_PACKAGE_CAPABILITY, arguments)) => run_assurance_package(arguments),
        Some((CONTENT_RIGHTS_TREE_CAPABILITY, arguments)) => run_content_rights_tree(arguments),
        Some((RELEASE_TOOL_RESOLVE_CAPABILITY, arguments)) => run_release_tool_resolve(arguments),
        Some((RELEASE_TOOL_INSTALL_CAPABILITY, arguments)) => run_release_tool_install(arguments),
        Some((EVALUATION_AGGREGATE_CAPABILITY, arguments)) => run_evaluation_aggregate(arguments),
        Some((INTEGRATION_EVIDENCE_CAPABILITY, arguments)) => run_integration_evidence(arguments),
        Some((MANIFEST_VALIDATE_CAPABILITY, arguments)) => run_manifest_validate(arguments),
        Some((ONBOARDING_CAPABILITY, _)) => run_onboarding(),
        Some((PACKAGE_AUDIT_CAPABILITY, arguments)) => run_package_audit(arguments),
        Some((PRODUCER_EXECUTE_CAPABILITY, arguments)) => run_producer_execute(arguments),
        Some((CEDAR_ANALYSIS_CAPABILITY, arguments)) => run_cedar_analysis(arguments),
        Some((SCOPE_FOOTPRINT_CAPABILITY, arguments)) => run_scope_footprint(arguments),
        Some((selftest_host::CAPABILITY, arguments)) => selftest_host::run(arguments),
        Some((SIGNATURE_VERIFY_CAPABILITY, arguments)) => run_signature_verify(arguments),
        Some((OFFLINE_VERIFY_CAPABILITY, arguments)) => run_offline_verify(arguments),
        Some((PROOF_CHECKPOINT_VERIFY_CAPABILITY, arguments)) => {
            run_proof_checkpoint_verify(arguments)
        }
        Some((ATTESTATION_VERIFY_CAPABILITY, arguments)) => run_attestation_verify(arguments),
        Some((APPROVAL_VERIFY_CAPABILITY, arguments)) => run_approval_verify(arguments),
        Some((APPROVAL_TAG_CAPABILITY, arguments)) => run_approval_tag(arguments),
        Some((APPROVAL_GATE_CAPABILITY, arguments)) => run_approval_gate(arguments),
        Some((APPROVAL_TRAIL_CAPABILITY, arguments)) => run_approval_trail(arguments),
        Some((RELEASE_SETUP_CAPABILITY, arguments)) => run_release_setup(arguments),
        Some((RELEASE_CAPABILITY, arguments)) => run_release(arguments),
        Some((RELEASE_VERIFY_CAPABILITY, arguments)) => run_release_verify(arguments),
        Some((RELEASE_EVIDENCE_VERIFY_CAPABILITY, arguments)) => {
            run_release_evidence_verify(arguments)
        }
        Some((RELEASE_ROLES_CAPABILITY, arguments)) => run_release_roles(arguments),
        Some((GITLAB_RELEASE_SIGN_CAPABILITY, arguments)) => run_gitlab_release_sign(arguments),
        Some((RELEASE_SUMMARY_CAPABILITY, arguments)) => run_release_summary(arguments),
        Some((EXECUTION_OBSERVATION_VERIFY_CAPABILITY, arguments)) => {
            run_execution_observation_verify(arguments)
        }
        Some((ARTIFACT_SUBJECTS_CAPABILITY, arguments)) => run_release_input(
            arguments,
            ARTIFACT_SUBJECTS_CAPABILITY,
            "artifact_subjects_request_unreadable",
            release_input_host::artifact_subjects,
        ),
        Some((BLOB_SIGNATURE_VERIFY_CAPABILITY, arguments)) => run_release_input(
            arguments,
            BLOB_SIGNATURE_VERIFY_CAPABILITY,
            "blob_signature_request_unreadable",
            release_input_host::blob_signature,
        ),
        Some((GITLAB_RELEASE_VERIFY_CAPABILITY, arguments)) => run_release_input(
            arguments,
            GITLAB_RELEASE_VERIFY_CAPABILITY,
            "gitlab_release_verify_request_unreadable",
            release_input_host::gitlab_release_verify,
        ),
        Some((RELEASE_RECORD_SBOM_CAPABILITY, arguments)) => run_release_input(
            arguments,
            RELEASE_RECORD_SBOM_CAPABILITY,
            "release_record_sbom_request_unreadable",
            release_input_host::record_sbom,
        ),
        Some((RELEASE_ATTEST_INPUTS_CAPABILITY, arguments)) => run_release_input(
            arguments,
            RELEASE_ATTEST_INPUTS_CAPABILITY,
            "release_attest_inputs_request_unreadable",
            release_input_host::attest_inputs,
        ),
        Some((RECEIPT_NOTE_CAPABILITY, arguments)) => run_receipt_note(arguments),
        Some((RECEIPT_MISSING_CAPABILITY, arguments)) => run_receipt_missing(arguments),
        Some((RECEIPT_VERIFY_CAPABILITY, arguments)) => run_receipt_verify(arguments),
        Some((RECEIPT_RECORD_CAPABILITY, arguments)) => run_receipt_record(arguments),
        Some((TAG_RECEIPT_RECORD_CAPABILITY, arguments)) => run_tag_receipt_record(arguments),
        Some((TAG_RECEIPT_NOTE_CAPABILITY, arguments)) => run_tag_receipt_note(arguments),
        Some((RELEASE_CHANGES_CAPABILITY, arguments)) => run_release_changes(arguments),
        Some((RELEASE_HISTORY_CAPABILITY, arguments)) => run_release_history(arguments),
        Some((RELEASE_DECISION_CAPABILITY, arguments)) => run_release_decision(arguments),
        Some((FEATURE_RISK_RATING_CAPABILITY, arguments)) => run_feature_risk_rating(arguments),
        Some((RATING_ACCEPTANCE_CAPABILITY, arguments)) => run_rating_acceptance(arguments),
        Some((WORKFLOW_INVARIANTS_CAPABILITY, _)) => run_workflow_invariants(),
        Some((WORKFLOW_HOST_CAPABILITY, _)) => run_workflow_host(),
        Some((PACKAGE_LIFECYCLE_CAPABILITY, arguments)) => run_package_lifecycle(arguments),
        Some(_) | None => ExitCode::from(2),
    }
}

fn run_manifest_validate(arguments: &ArgMatches) -> ExitCode {
    let (Some(root), Some(schema_root), Some(registry_root)) = (
        arguments.get_one::<PathBuf>("root"),
        arguments.get_one::<PathBuf>("schema-root"),
        arguments.get_one::<PathBuf>("registry-root"),
    ) else {
        return emit_error(
            MANIFEST_VALIDATE_CAPABILITY,
            "manifest_validate_arguments_invalid",
            "manifest-validate requires repository, schema, and registry roots",
        );
    };
    let result = match manifest_host::execute(root, schema_root, registry_root) {
        Ok(result) => result,
        Err(error) => {
            return emit_error(
                MANIFEST_VALIDATE_CAPABILITY,
                error.code(),
                &error.to_string(),
            );
        }
    };
    let exit = result.exit_code();
    match manifest_host::to_json_line(&result) {
        Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
            Ok(()) => exit,
            Err(error) => {
                eprintln!("failed to write manifest-validate result: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            MANIFEST_VALIDATE_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn run_agent_evals(arguments: &ArgMatches) -> ExitCode {
    let (Some(root), Some(agent), Some(run), Some(report)) = (
        arguments.get_one::<PathBuf>("root"),
        arguments.get_one::<String>("agent"),
        arguments.get_one::<String>("run"),
        arguments.get_one::<PathBuf>("report"),
    ) else {
        return ExitCode::from(2);
    };
    match agent_evals_host::run(&agent_evals_host::RunRequest {
        root,
        agent,
        selector: run,
        filter: arguments.get_one::<String>("filter").map(String::as_str),
        model: arguments.get_one::<String>("model").map(String::as_str),
        keep: arguments.get_flag("keep"),
        report,
    }) {
        Ok((code, stdout, stderr)) => {
            let _ = ix_cli_kit::streams::write_primary_stdout(&stdout);
            eprint!("{}", String::from_utf8_lossy(&stderr));
            code
        }
        Err(error) => emit_error(
            AGENT_EVALS_CAPABILITY,
            "agent_evals_failed",
            &error.to_string(),
        ),
    }
}

fn run_agent_evals_provider(arguments: &ArgMatches) -> ExitCode {
    let Some(root) = arguments.get_one::<PathBuf>("root") else {
        return emit_error(
            AGENT_EVALS_PROVIDER_CAPABILITY,
            "agent_evals_provider_root_invalid",
            "agent-evals provider repository root is missing",
        );
    };
    let bytes = match read_stdin(
        AGENT_EVALS_PROVIDER_CAPABILITY,
        "agent_evals_provider_request_invalid",
    ) {
        Ok(bytes) => bytes,
        Err(exit_code) => return exit_code,
    };
    match agent_evals_provider::execute(root, &bytes) {
        Ok(response) => match ix_cli_kit::streams::write_primary_stdout(&response) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write agent-evals provider response: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            AGENT_EVALS_PROVIDER_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn run_integration_evidence(arguments: &ArgMatches) -> ExitCode {
    let Some(root) = arguments.get_one::<PathBuf>("root") else {
        return emit_error(
            INTEGRATION_EVIDENCE_CAPABILITY,
            "integration_evidence_root_invalid",
            "integration-evidence repository root is missing",
        );
    };
    let Some(quire) = arguments.get_one::<String>("quire") else {
        return emit_error(
            INTEGRATION_EVIDENCE_CAPABILITY,
            "integration_evidence_quire_unavailable",
            "quire command is missing",
        );
    };
    let result = integration_evidence_host::traceability(root, std::ffi::OsStr::new(quire));
    match result {
        Ok(evidence) => {
            for unread in &evidence.unread_sources {
                eprintln!("not read, and it names no requirement: {unread}");
            }
            match ix_cli_kit::streams::write_primary_stdout(
                b"integration evidence passed: traceability complete\n",
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("failed to write integration-evidence summary: {error}");
                    ExitCode::from(2)
                }
            }
        }
        Err(error) => emit_error(
            INTEGRATION_EVIDENCE_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn required_path_arg(name: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .value_name("PATH")
        .value_parser(clap::value_parser!(PathBuf))
        .required(true)
}

fn run_evaluation_aggregate(arguments: &ArgMatches) -> ExitCode {
    let Some(root) = arguments.get_one::<PathBuf>("root") else {
        return emit_error(
            EVALUATION_AGGREGATE_CAPABILITY,
            "evaluation_report_repository_root_invalid",
            "evaluation report repository root is missing",
        );
    };
    let Some(workspace_root) = arguments.get_one::<PathBuf>("workspace-root") else {
        return emit_error(
            EVALUATION_AGGREGATE_CAPABILITY,
            "evaluation_report_workspace_root_invalid",
            "evaluation workspace root is missing",
        );
    };
    let Some(reports) = arguments.get_many::<PathBuf>("report") else {
        return emit_error(
            EVALUATION_AGGREGATE_CAPABILITY,
            "evaluation_report_collection_invalid",
            "evaluation report collection is missing",
        );
    };
    let Some(output) = arguments.get_one::<PathBuf>("output") else {
        return emit_error(
            EVALUATION_AGGREGATE_CAPABILITY,
            "evaluation_report_output_path_invalid",
            "evaluation aggregate output path is missing",
        );
    };
    let generated_at = match OffsetDateTime::now_utc().format(&Rfc3339) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("failed to render evaluation aggregate timestamp: {error}");
            return ExitCode::from(2);
        }
    };
    let report_paths = reports.cloned().collect::<Vec<_>>();
    let artifact =
        match evaluation_report_host::execute(root, workspace_root, &report_paths, generated_at) {
            Ok(artifact) => artifact,
            Err(error) => {
                return emit_error(
                    EVALUATION_AGGREGATE_CAPABILITY,
                    error.code(),
                    &error.to_string(),
                );
            }
        };
    if let Err(error) = evaluation_report_host::write_artifact(root, output, &artifact) {
        return emit_error(
            EVALUATION_AGGREGATE_CAPABILITY,
            error.code(),
            &error.to_string(),
        );
    }
    let mut rendered = format!(
        "evaluation aggregate: {}/{} complete",
        artifact.complete_cells(),
        artifact.required_cells()
    );
    rendered.push('\n');
    let _ = writeln!(&mut rendered, "report: {}", output.display());
    for failure in artifact.failures() {
        let _ = writeln!(&mut rendered, "- {failure}");
    }
    if let Err(error) = ix_cli_kit::streams::write_primary_stdout(rendered.as_bytes()) {
        eprintln!("failed to write evaluation aggregate summary: {error}");
        return ExitCode::from(2);
    }
    if artifact.ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn run_package_audit(arguments: &ArgMatches) -> ExitCode {
    let Some(root) = arguments.get_one::<PathBuf>("root") else {
        return emit_error(
            PACKAGE_AUDIT_CAPABILITY,
            "package_audit_root_invalid",
            "package-audit repository root is missing",
        );
    };
    let result = match package_audit_host::execute(root) {
        Ok(result) => result,
        Err(error) => {
            return emit_error(PACKAGE_AUDIT_CAPABILITY, error.code(), &error.to_string());
        }
    };
    match result.to_json_line() {
        Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write package-audit result: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(PACKAGE_AUDIT_CAPABILITY, error.code(), &error.to_string()),
    }
}

fn run_content_rights_tree(arguments: &ArgMatches) -> ExitCode {
    let Some(root) = arguments.get_one::<PathBuf>("root") else {
        return emit_error(
            CONTENT_RIGHTS_TREE_CAPABILITY,
            "content_rights_root_invalid",
            "content-rights repository root is missing",
        );
    };
    let result = match content_rights_host::execute(root) {
        Ok(result) => result,
        Err(error) => {
            return emit_error(
                CONTENT_RIGHTS_TREE_CAPABILITY,
                error.code(),
                &error.to_string(),
            );
        }
    };
    let outcome = result.outcome();
    match result.to_json_line() {
        Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
            Ok(()) if outcome == ContentRightsTreeOutcome::Accepted => ExitCode::SUCCESS,
            Ok(()) => ExitCode::from(1),
            Err(error) => {
                eprintln!("failed to write content-rights tree result: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            CONTENT_RIGHTS_TREE_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn release_tool_resolve_command() -> Command {
    Command::new(RELEASE_TOOL_RESOLVE_CAPABILITY).about(
        "Resolve one pinned release tool from this runner's operating system and architecture",
    )
}

fn release_tool_install_command() -> Command {
    Command::new(RELEASE_TOOL_INSTALL_CAPABILITY)
        .about("Verify and extract the pinned release tool archive for this runner tuple")
        .arg(required_path_arg("archive"))
        .arg(required_path_arg("checksums"))
        .arg(required_path_arg("destination"))
}

fn run_release_tool_resolve(arguments: &ArgMatches) -> ExitCode {
    let _ = arguments;
    match release_tool_host::resolve_current_release_tool().and_then(|entry| {
        serde_json::to_vec(&entry).map_err(|_| {
            engineering_assurance::release_tool_registry::ReleaseToolError::InvalidRegistry
        })
    }) {
        Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write release-tool resolution: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            RELEASE_TOOL_RESOLVE_CAPABILITY,
            "resolution_refused",
            &error.to_string(),
        ),
    }
}

#[implements("FR-111-AC-2")]
fn run_release_tool_install(arguments: &ArgMatches) -> ExitCode {
    let (Some(archive), Some(checksums), Some(destination)) = (
        arguments.get_one::<PathBuf>("archive"),
        arguments.get_one::<PathBuf>("checksums"),
        arguments.get_one::<PathBuf>("destination"),
    ) else {
        return emit_error(
            RELEASE_TOOL_INSTALL_CAPABILITY,
            "install_request_invalid",
            "archive, checksums, or destination is missing",
        );
    };
    match release_tool_host::install_release_tool(archive, checksums, destination) {
        Ok(path) => {
            match ix_cli_kit::streams::write_primary_stdout(path.to_string_lossy().as_bytes()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("failed to write release-tool install path: {error}");
                    ExitCode::from(2)
                }
            }
        }
        Err(error) => emit_error(
            RELEASE_TOOL_INSTALL_CAPABILITY,
            "install_refused",
            &error.to_string(),
        ),
    }
}

fn run_package_lifecycle(arguments: &ArgMatches) -> ExitCode {
    let (result, npm_hook) = match arguments.subcommand() {
        Some(("stage", values)) => (
            package_root(values).and_then(package_host::stage),
            values.get_flag("npm-hook"),
        ),
        Some(("clean", values)) => (
            package_root(values).and_then(package_host::clean),
            values.get_flag("npm-hook"),
        ),
        Some(("refuse-publication", values)) => (
            Ok(PackageLifecycleResult::publication_refused()),
            values.get_flag("npm-hook"),
        ),
        Some(_) | None => {
            return emit_error(
                PACKAGE_LIFECYCLE_CAPABILITY,
                "package_operation_invalid",
                "package-lifecycle operation is invalid",
            );
        }
    };
    let result = match result {
        Ok(result) => result,
        Err(error) if npm_hook => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
        Err(error) => {
            return emit_error(
                PACKAGE_LIFECYCLE_CAPABILITY,
                error.code(),
                &error.to_string(),
            );
        }
    };
    let refused = result.operation()
        == engineering_assurance::package_lifecycle::PackageLifecycleOperation::RefusePublication;
    if npm_hook {
        if refused {
            eprintln!("public package publication is disabled for engineering-assurance");
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }
    match result.to_json_line() {
        Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
            Ok(()) if refused => {
                eprintln!("public package publication is disabled for engineering-assurance");
                ExitCode::from(1)
            }
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write package-lifecycle result: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            PACKAGE_LIFECYCLE_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn package_root(
    arguments: &ArgMatches,
) -> Result<&std::path::Path, package_host::PackageHostError> {
    arguments
        .get_one::<PathBuf>("root")
        .map(PathBuf::as_path)
        .ok_or(package_host::PackageHostError::RootInvalid)
}

fn run_workflow_host() -> ExitCode {
    let bytes = match read_stdin(WORKFLOW_HOST_CAPABILITY, "workflow_host_request_invalid") {
        Ok(bytes) => bytes,
        Err(exit_code) => return exit_code,
    };
    let request = match workflow::parse_request_bytes(&bytes) {
        Ok(request) => request,
        Err(error) => {
            return emit_error(WORKFLOW_HOST_CAPABILITY, error.code(), &error.to_string());
        }
    };
    let result = match workflow_host::execute(&request) {
        Ok(result) => result,
        Err(error) => {
            return emit_error(WORKFLOW_HOST_CAPABILITY, error.code(), &error.to_string());
        }
    };
    match result.to_json_line() {
        Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write workflow-host result: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(WORKFLOW_HOST_CAPABILITY, error.code(), &error.to_string()),
    }
}

fn run_producer_execute(arguments: &ArgMatches) -> ExitCode {
    let output = if let Some(kind) = arguments
        .get_one::<String>("schema")
        .and_then(|value| producer_execute_host::SchemaKind::parse(value))
    {
        kind.document().to_vec()
    } else {
        let Some(request) = arguments.get_one::<String>("request") else {
            return emit_error(
                PRODUCER_EXECUTE_CAPABILITY,
                "producer_execute_request_unreadable",
                "producer-execute requires --request or --schema",
            );
        };
        let bytes = if request == "-" {
            match read_stdin(
                PRODUCER_EXECUTE_CAPABILITY,
                "producer_execute_request_unreadable",
            ) {
                Ok(bytes) => bytes,
                Err(exit_code) => return exit_code,
            }
        } else if request.len() > MAX_STDIN_BYTES {
            return emit_error(
                PRODUCER_EXECUTE_CAPABILITY,
                "producer_execute_request_unreadable",
                "producer-execute request exceeds the input limit",
            );
        } else {
            request.clone().into_bytes()
        };
        match producer_execute_host::execute(&bytes) {
            Ok(line) => line,
            Err(error) => {
                return emit_error(
                    PRODUCER_EXECUTE_CAPABILITY,
                    error.code(),
                    &error.to_string(),
                );
            }
        }
    };
    match ix_cli_kit::streams::write_primary_stdout(&output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("failed to write producer-execute output: {error}");
            ExitCode::from(2)
        }
    }
}

fn run_scope_footprint(arguments: &ArgMatches) -> ExitCode {
    let Some(request) = arguments.get_one::<String>("request") else {
        return emit_error(
            SCOPE_FOOTPRINT_CAPABILITY,
            "scope_footprint_request_unreadable",
            "scope-footprint requires --request",
        );
    };
    let bytes = if request == "-" {
        match read_stdin(
            SCOPE_FOOTPRINT_CAPABILITY,
            "scope_footprint_request_unreadable",
        ) {
            Ok(bytes) => bytes,
            Err(exit_code) => return exit_code,
        }
    } else if request.len() > MAX_STDIN_BYTES {
        return emit_error(
            SCOPE_FOOTPRINT_CAPABILITY,
            "scope_footprint_request_unreadable",
            "scope-footprint request exceeds the input limit",
        );
    } else {
        request.clone().into_bytes()
    };
    match scope_footprint_host::execute(&bytes) {
        Ok(line) => match ix_cli_kit::streams::write_primary_stdout(&line) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write scope-footprint output: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(SCOPE_FOOTPRINT_CAPABILITY, error.code(), &error.to_string()),
    }
}

fn run_signature_verify(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        SIGNATURE_VERIFY_CAPABILITY,
        "signature_verify_request_unreadable",
        |bytes| {
            signature_verify_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

#[implements("FR-114-AC-9", "FR-114-AC-10")]
fn run_offline_verify(arguments: &ArgMatches) -> ExitCode {
    let report = arguments.get_one::<PathBuf>("report");
    run_request_line_with_postprocess(
        arguments,
        OFFLINE_VERIFY_CAPABILITY,
        "offline_verify_request_unreadable",
        |bytes| {
            let result = offline_verify_host::execute(bytes)
                .map_err(|error| ("offline_verify_request_invalid", error.to_string()))?;
            let line = result
                .encode()
                .map_err(|error| ("offline_verify_result_encoding_failed", error.to_string()))?;
            Ok((line, result))
        },
        |result| {
            if let Some(path) = report {
                engineering_assurance::atomic_publish::write_file_atomic_no_replace(
                    path,
                    result.plain_report().as_bytes(),
                    "a file already exists at the report path",
                )
                .map_err(|error| error.to_string())?;
            }
            Ok(if result.all_positive() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        },
    )
}

#[implements("FR-099-AC-1", "FR-070-AC-19")]
#[allow(clippy::too_many_lines)]
fn run_assurance_package(arguments: &ArgMatches) -> ExitCode {
    let Some((operation, selected)) = arguments.subcommand() else {
        return emit_error(
            ASSURANCE_PACKAGE_CAPABILITY,
            "assurance_package_request_unreadable",
            "assurance-package requires an operation",
        );
    };
    if operation == "release-preflight" {
        let (
            Some(handoff),
            Some(protected_base),
            Some(output),
            Some(artifact_name),
            Some(policy_path),
            Some(tooling_tag),
        ) = (
            selected.get_one::<PathBuf>("handoff-dir"),
            selected.get_one::<PathBuf>("protected-base"),
            selected.get_one::<PathBuf>("output"),
            selected.get_one::<String>("artifact-name"),
            selected.get_one::<String>("policy-path"),
            selected.get_one::<String>("tooling-tag"),
        )
        else {
            return emit_error(
                ASSURANCE_PACKAGE_CAPABILITY,
                "assurance_package_request_unreadable",
                "release package preflight inputs are incomplete",
            );
        };
        return match assurance_package_host::preflight_release_handoff(
            artifact_name,
            handoff,
            protected_base,
            policy_path,
            tooling_tag,
            output,
        ) {
            Ok(_) => ExitCode::SUCCESS,
            Err(error) => emit_error(
                ASSURANCE_PACKAGE_CAPABILITY,
                error.code(),
                &error.to_string(),
            ),
        };
    }
    if operation == "release-seal" {
        let path = |name: &str| selected.get_one::<PathBuf>(name);
        let string = |name: &str| selected.get_one::<String>(name);
        let (
            Some(package_root),
            Some(prepare_result),
            Some(policy),
            Some(trusted_root),
            Some(release_subjects),
            Some(output),
            Some(repository),
            Some(server_url),
            Some(tag),
            Some(tooling_tag),
            Some(commit),
            Some(run_id),
            Some(run_attempt),
            Some(expected_policy_sha256),
        ) = (
            path("package-root"),
            path("prepare-result"),
            path("policy"),
            path("trusted-root"),
            path("release-subjects"),
            path("output"),
            string("repository"),
            string("server-url"),
            string("tag"),
            string("tooling-tag"),
            string("commit"),
            string("run-id"),
            string("run-attempt"),
            string("expected-policy-sha256"),
        )
        else {
            return emit_error(
                ASSURANCE_PACKAGE_CAPABILITY,
                "assurance_package_request_unreadable",
                "release package inputs are incomplete",
            );
        };
        return match assurance_package_host::seal_release_handoff(
            &assurance_package_host::ReleaseHandoffRequest {
                package_root,
                prepare_result_path: prepare_result,
                policy_path: policy,
                trusted_root_path: trusted_root,
                release_subjects_path: release_subjects,
                release_repository: repository,
                github_server_url: server_url,
                release_tag: tag,
                tooling_tag,
                release_commit: commit,
                run_id,
                run_attempt,
                expected_policy_sha256,
                output_dir: output,
            },
        ) {
            Ok(name) => {
                if let Some(output_path) = std::env::var_os("GITHUB_OUTPUT") {
                    match std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(output_path)
                        .and_then(|mut file| writeln!(file, "name={name}"))
                    {
                        Ok(()) => ExitCode::SUCCESS,
                        Err(_) => emit_error(
                            ASSURANCE_PACKAGE_CAPABILITY,
                            "assurance_package_result_encoding_failed",
                            "release package output could not be recorded",
                        ),
                    }
                } else {
                    println!("{{\"name\":\"{name}\"}}");
                    ExitCode::SUCCESS
                }
            }
            Err(error) => emit_error(
                ASSURANCE_PACKAGE_CAPABILITY,
                error.code(),
                &error.to_string(),
            ),
        };
    }
    let Some(request_path) = selected.get_one::<PathBuf>("request") else {
        return emit_error(
            ASSURANCE_PACKAGE_CAPABILITY,
            "assurance_package_request_unreadable",
            "assurance-package operation requires --request",
        );
    };
    let bytes = if request_path == Path::new("-") {
        match read_stdin(
            ASSURANCE_PACKAGE_CAPABILITY,
            "assurance_package_request_unreadable",
        ) {
            Ok(bytes) => bytes,
            Err(exit_code) => return exit_code,
        }
    } else {
        let metadata = match fs::symlink_metadata(request_path) {
            Ok(metadata) if !metadata.file_type().is_symlink() && metadata.is_file() => metadata,
            _ => {
                return emit_error(
                    ASSURANCE_PACKAGE_CAPABILITY,
                    "assurance_package_request_unreadable",
                    "assurance-package request file is unavailable",
                );
            }
        };
        if metadata.len() > 1_048_576 {
            return emit_error(
                ASSURANCE_PACKAGE_CAPABILITY,
                "assurance_package_request_unreadable",
                "assurance-package request exceeds the input limit",
            );
        }
        let Ok(file) = fs::File::open(request_path) else {
            return emit_error(
                ASSURANCE_PACKAGE_CAPABILITY,
                "assurance_package_request_unreadable",
                "assurance-package request file is unavailable",
            );
        };
        let mut bytes = Vec::new();
        if file.take(1_048_577).read_to_end(&mut bytes).is_err()
            || u64::try_from(bytes.len()).ok() != Some(metadata.len())
        {
            return emit_error(
                ASSURANCE_PACKAGE_CAPABILITY,
                "assurance_package_request_unreadable",
                "assurance-package request changed or could not be read",
            );
        }
        bytes
    };
    match assurance_package_host::execute(&bytes, operation) {
        Ok((line, exit_code)) => match ix_cli_kit::streams::write_primary_stdout(&line) {
            Ok(()) => ExitCode::from(exit_code),
            Err(error) => {
                eprintln!("failed to write assurance-package output: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            ASSURANCE_PACKAGE_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn run_proof_checkpoint_verify(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        PROOF_CHECKPOINT_VERIFY_CAPABILITY,
        "proof_checkpoint_verify_request_unreadable",
        |bytes| {
            proof_checkpoint_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_attestation_verify(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        ATTESTATION_VERIFY_CAPABILITY,
        "attestation_verify_request_unreadable",
        |bytes| {
            attestation_verify_host::execute(bytes)
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_receipt_note(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        RECEIPT_NOTE_CAPABILITY,
        "receipt_note_request_unreadable",
        |bytes| receipt_host::execute(bytes).map_err(|error| (error.code(), error.to_string())),
    )
}

fn run_receipt_missing(arguments: &ArgMatches) -> ExitCode {
    let Some(request) = arguments.get_one::<String>("request") else {
        return emit_error(
            RECEIPT_MISSING_CAPABILITY,
            "receipt_missing_request_unreadable",
            "receipt-missing requires --request",
        );
    };
    let bytes = if request == "-" {
        match read_stdin(
            RECEIPT_MISSING_CAPABILITY,
            "receipt_missing_request_unreadable",
        ) {
            Ok(bytes) => bytes,
            Err(exit_code) => return exit_code,
        }
    } else if request.len() > MAX_STDIN_BYTES {
        return emit_error(
            RECEIPT_MISSING_CAPABILITY,
            "receipt_missing_request_unreadable",
            "receipt-missing request exceeds the input limit",
        );
    } else {
        request.clone().into_bytes()
    };
    let result = match receipt_host::execute_missing(&bytes) {
        Ok(result) => result,
        Err(error) => {
            return emit_error(RECEIPT_MISSING_CAPABILITY, error.code(), &error.to_string());
        }
    };
    if let Err(error) = ix_cli_kit::streams::write_primary_stdout(&result) {
        eprintln!("failed to write receipt-missing output: {error}");
        return ExitCode::from(2);
    }
    if receipt_host::missing_result_is_non_failing(&result) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn run_receipt_verify(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        RECEIPT_VERIFY_CAPABILITY,
        "receipt_verify_request_unreadable",
        |bytes| {
            receipt_host::execute_verify(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_receipt_record(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        RECEIPT_RECORD_CAPABILITY,
        "receipt_record_request_unreadable",
        |bytes| {
            receipt_host::execute_record(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_tag_receipt_record(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        TAG_RECEIPT_RECORD_CAPABILITY,
        "tag_receipt_request_unreadable",
        |bytes| {
            tag_receipt_host::execute_record(bytes)
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_tag_receipt_note(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        TAG_RECEIPT_NOTE_CAPABILITY,
        "tag_receipt_request_unreadable",
        |bytes| {
            tag_receipt_host::execute_note(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_approval_verify(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        APPROVAL_VERIFY_CAPABILITY,
        "approval_verify_request_unreadable",
        |bytes| {
            #[cfg(target_os = "linux")]
            if arguments.get_flag("inherit-process-group") {
                engineering_assurance::producer_execution::__private::enable_inherited_process_group()
                    .map_err(|error| ("approval_verify_process_group_unavailable", error.to_string()))?;
            }
            approval_verify_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_approval_tag(arguments: &ArgMatches) -> ExitCode {
    #[cfg(feature = "guided-approval")]
    if let Some(directory) = arguments.get_one::<std::path::PathBuf>("verifier-policy-dir") {
        return approval_guided_host::run(arguments, directory);
    }
    run_request_schema_line(
        arguments,
        APPROVAL_TAG_CAPABILITY,
        APPROVAL_TAG_CAPABILITY,
        "approval_tag_request_unreadable",
        |bytes| {
            approval_tag_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_approval_gate(arguments: &ArgMatches) -> ExitCode {
    let managed = arguments
        .get_one::<PathBuf>("managed-signers-repository")
        .zip(arguments.get_one::<String>("protected-ref"))
        .zip(arguments.get_one::<String>("merge-preview"))
        .map(
            |((repository, protected_ref), merge_preview)| signer_policy_host::ManagedSource {
                repository,
                protected_ref,
                merge_preview,
            },
        );
    let change_gate_policy = arguments
        .get_one::<PathBuf>("change-gate-policy")
        .map(PathBuf::as_path);
    run_request_line(
        arguments,
        APPROVAL_GATE_CAPABILITY,
        "review_gate_request_unreadable",
        |bytes| {
            approval_gate_host::execute(bytes, managed, change_gate_policy)
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_release_setup(arguments: &ArgMatches) -> ExitCode {
    let options = release_setup_host::Options {
        key_type: arguments
            .get_one::<String>("key-type")
            .cloned()
            .unwrap_or_default(),
        key: arguments
            .get_one::<PathBuf>("key")
            .cloned()
            .unwrap_or_default(),
        principal: arguments.get_one::<String>("principal").cloned(),
        reuse: arguments.get_flag("reuse"),
    };
    emit_line(
        RELEASE_SETUP_CAPABILITY,
        release_setup_host::execute(&options).map_err(|error| (error.code(), error.to_string())),
    )
}

fn run_release(arguments: &ArgMatches) -> ExitCode {
    let options = release_command_host::Options {
        tag: arguments
            .get_one::<String>("tag")
            .cloned()
            .unwrap_or_default(),
        name: arguments.get_one::<String>("name").cloned(),
        decision_owner: arguments.get_one::<String>("decision-owner").cloned(),
        snapshot: arguments.get_one::<PathBuf>("snapshot").cloned(),
        sbom: arguments
            .get_one::<PathBuf>("sbom")
            .cloned()
            .zip(arguments.get_one::<String>("sbom-path").cloned()),
        evidence_status: arguments.get_one::<PathBuf>("evidence-status").cloned(),
        soup_report: arguments.get_one::<PathBuf>("soup-report").cloned(),
        accept_anomalies: arguments
            .get_many::<String>("accept-anomaly")
            .map_or_default(|values| values.cloned().collect()),
        quoin: arguments
            .get_one::<String>("quoin")
            .cloned()
            .unwrap_or_default(),
        push: !arguments.get_flag("no-push"),
        ix_flow: arguments
            .get_one::<String>("ix-flow")
            .cloned()
            .unwrap_or_default(),
        skill_root: arguments.get_one::<PathBuf>("skill-root").cloned(),
        second_signature_key: arguments
            .get_one::<PathBuf>("second-signature-key")
            .cloned(),
    };
    emit_line(
        RELEASE_CAPABILITY,
        release_command_host::execute(&options).map_err(|error| (error.code(), error.to_string())),
    )
}

/// Write one result line, or the machine error of a refusal.
fn emit_line(
    capability: &'static str,
    result: Result<Vec<u8>, (&'static str, String)>,
) -> ExitCode {
    match result {
        Ok(line) => match ix_cli_kit::streams::write_primary_stdout(&line) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write {capability} output: {error}");
                ExitCode::from(2)
            }
        },
        Err((code, message)) => emit_error(capability, code, &message),
    }
}

#[implements("FR-047-AC-20")]
fn run_release_verify(arguments: &ArgMatches) -> ExitCode {
    if arguments.get_one::<String>("schema").is_some() {
        return run_request_schema_line(
            arguments,
            RELEASE_VERIFY_CAPABILITY,
            RELEASE_VERIFY_CAPABILITY,
            "release_verify_request_unreadable",
            |bytes| release_host::execute(bytes).map_err(|error| (error.code(), error.to_string())),
        );
    }
    run_request_line_with_postprocess(
        arguments,
        RELEASE_VERIFY_CAPABILITY,
        "release_verify_request_unreadable",
        |bytes| {
            let (line, report) = release_host::execute_with_report(bytes)
                .map_err(|error| (error.code(), error.to_string()))?;
            let result = serde_json::from_slice(&line).unwrap_or_default();
            let refusals = release_host::refusal_lines(&result);
            Ok((line, (report, refusals)))
        },
        |(report, refusals)| {
            for refusal in refusals {
                eprintln!("{refusal}");
            }
            let Some(path) = arguments.get_one::<PathBuf>("report") else {
                return Ok(ExitCode::SUCCESS);
            };
            engineering_assurance::atomic_publish::write_file_atomic_no_replace(
                path,
                report.as_bytes(),
                "release verification report already exists",
            )
            .map(|_| ExitCode::SUCCESS)
            .map_err(|error| error.to_string())
        },
    )
}

fn run_release_roles(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        RELEASE_ROLES_CAPABILITY,
        "release_roles_request_unreadable",
        |bytes| {
            release_roles_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_release_evidence_verify(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        RELEASE_EVIDENCE_VERIFY_CAPABILITY,
        "release_evidence_request_unreadable",
        |bytes| {
            release_evidence_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

#[implements("FR-111-AC-4", "FR-111-AC-5", "FR-111-AC-6")]
fn run_gitlab_release_sign(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        GITLAB_RELEASE_SIGN_CAPABILITY,
        "gitlab_release_sign_request_unreadable",
        |bytes| {
            let request: engineering_assurance::release_provenance::OfflineReleaseProductionRequest =
                serde_json::from_slice(bytes)
                    .map_err(|_| ("gitlab_release_sign_request_invalid", "request is invalid".to_owned()))?;
            let config_path = std::env::var_os("EA_GITLAB_RELEASE_RECEIVER_CONFIG")
                .map(PathBuf::from)
                .ok_or((
                    "gitlab_release_sign_config_missing",
                    "receiver config path is not configured".to_owned(),
                ))?;
            let config_metadata = fs::symlink_metadata(&config_path).map_err(|_| {
                (
                    "gitlab_release_sign_config_invalid",
                    "receiver config is unreadable".to_owned(),
                )
            })?;
            if config_metadata.file_type().is_symlink()
                || !config_metadata.is_file()
                || config_metadata.len() > 1024 * 1024
            {
                return Err((
                    "gitlab_release_sign_config_invalid",
                    "receiver config is not a bounded regular file".to_owned(),
                ));
            }
            let config_bytes = fs::read(config_path).map_err(|_| {
                (
                    "gitlab_release_sign_config_invalid",
                    "receiver config is unreadable".to_owned(),
                )
            })?;
            let receiver: engineering_assurance::release_provenance::OfflineReleaseReceiverConfig =
                serde_json::from_slice(&config_bytes).map_err(|_| {
                    (
                        "gitlab_release_sign_config_invalid",
                        "receiver config is invalid".to_owned(),
                    )
                })?;
            release_provenance_host::produce_offline_release_attempt(&request, &receiver)
                .and_then(|result| {
                    serde_json::to_vec(&result)
                        .map_err(|_| release_provenance_host::OfflineReleaseError.into())
                })
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_execution_observation_verify(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        EXECUTION_OBSERVATION_VERIFY_CAPABILITY,
        "execution_observation_request_unreadable",
        |bytes| {
            execution_observation_host::execute(bytes)
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_release_summary(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        RELEASE_SUMMARY_CAPABILITY,
        "release_summary_request_unreadable",
        |bytes| {
            release_summary_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_release_changes(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        RELEASE_CHANGES_CAPABILITY,
        "release_changes_request_unreadable",
        |bytes| {
            release_changes_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_release_history(arguments: &ArgMatches) -> ExitCode {
    run_request_schema_line(
        arguments,
        RELEASE_HISTORY_CAPABILITY,
        RELEASE_HISTORY_CAPABILITY,
        "release_history_request_unreadable",
        |bytes| {
            release_history_host::execute(bytes).map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_release_decision(arguments: &ArgMatches) -> ExitCode {
    run_request_schema_line(
        arguments,
        RELEASE_DECISION_CAPABILITY,
        RELEASE_DECISION_CAPABILITY,
        "release_decision_request_invalid",
        |bytes| {
            release_decision_host::execute(bytes, release_decision_host::ReleaseId::OfTheRequest)
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_feature_risk_rating(arguments: &ArgMatches) -> ExitCode {
    run_request_line(
        arguments,
        FEATURE_RISK_RATING_CAPABILITY,
        "feature_risk_rating_request_invalid",
        |bytes| {
            feature_risk_rating_host::execute_workflow(bytes)
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

fn run_rating_acceptance(arguments: &ArgMatches) -> ExitCode {
    let Some(request) = arguments.get_one::<String>("request") else {
        return emit_error(
            RATING_ACCEPTANCE_CAPABILITY,
            "rating_acceptance_request_invalid",
            "rating-acceptance requires --request",
        );
    };
    let bytes = if request == "-" {
        match read_stdin(
            RATING_ACCEPTANCE_CAPABILITY,
            "rating_acceptance_request_invalid",
        ) {
            Ok(bytes) => bytes,
            Err(exit_code) => return exit_code,
        }
    } else if request.len() > MAX_STDIN_BYTES {
        return emit_error(
            RATING_ACCEPTANCE_CAPABILITY,
            "rating_acceptance_request_invalid",
            "rating-acceptance request exceeds the input limit",
        );
    } else {
        request.clone().into_bytes()
    };
    match feature_risk_rating_host::execute_acceptance(&bytes) {
        Ok((line, verdict)) => match ix_cli_kit::streams::write_primary_stdout(&line) {
            Ok(()) => match verdict {
                feature_risk_rating_host::AcceptanceVerdict::AllAccepted => ExitCode::SUCCESS,
                feature_risk_rating_host::AcceptanceVerdict::NotAccepted => ExitCode::from(1),
                feature_risk_rating_host::AcceptanceVerdict::NoRating(folder) => {
                    eprintln!(
                        "rating-acceptance found no rating in {}; \
                         check `repository` in the request",
                        folder.display()
                    );
                    ExitCode::from(1)
                }
            },
            Err(error) => {
                eprintln!("failed to write rating-acceptance output: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(
            RATING_ACCEPTANCE_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn run_approval_trail(arguments: &ArgMatches) -> ExitCode {
    let format = if arguments.get_one::<String>("format").map(String::as_str) == Some("table") {
        approval_trail_host::Format::Table
    } else {
        approval_trail_host::Format::Json
    };
    run_request_line(
        arguments,
        APPROVAL_TRAIL_CAPABILITY,
        "approval_trail_request_unreadable",
        |bytes| {
            approval_trail_host::execute(bytes, format)
                .map_err(|error| (error.code(), error.to_string()))
        },
    )
}

/// Reads the `--request` document (inline, or stdin for `-`), runs `execute`
/// on it and writes the one result line, or the machine error.
fn run_release_input(
    arguments: &ArgMatches,
    capability: &'static str,
    unreadable_code: &str,
    execute: fn(&[u8]) -> Result<Vec<u8>, release_input_host::ReleaseInputError>,
) -> ExitCode {
    run_request_line(arguments, capability, unreadable_code, |bytes| {
        execute(bytes).map_err(|error| (error.code(), error.to_string()))
    })
}

fn run_request_line(
    arguments: &ArgMatches,
    capability: &'static str,
    unreadable_code: &str,
    execute: impl FnOnce(&[u8]) -> Result<Vec<u8>, (&'static str, String)>,
) -> ExitCode {
    run_request_line_with_postprocess(
        arguments,
        capability,
        unreadable_code,
        |bytes| execute(bytes).map(|line| (line, ())),
        |()| Ok(ExitCode::SUCCESS),
    )
}

fn run_request_line_with_postprocess<T>(
    arguments: &ArgMatches,
    capability: &'static str,
    unreadable_code: &str,
    execute: impl FnOnce(&[u8]) -> Result<(Vec<u8>, T), (&'static str, String)>,
    postprocess: impl FnOnce(&T) -> Result<ExitCode, String>,
) -> ExitCode {
    let Some(request) = arguments.get_one::<String>("request") else {
        return emit_error(
            capability,
            unreadable_code,
            &format!("{capability} requires --request"),
        );
    };
    let bytes = if request == "-" {
        match read_stdin(capability, unreadable_code) {
            Ok(bytes) => bytes,
            Err(exit_code) => return exit_code,
        }
    } else if request.len() > MAX_STDIN_BYTES {
        return emit_error(
            capability,
            unreadable_code,
            &format!("{capability} request exceeds the input limit"),
        );
    } else {
        request.clone().into_bytes()
    };
    match execute(&bytes) {
        Ok((line, result)) => {
            if let Err(error) = ix_cli_kit::streams::write_primary_stdout(&line) {
                eprintln!("failed to write {capability} output: {error}");
                return ExitCode::from(2);
            }
            match postprocess(&result) {
                Ok(exit_code) => exit_code,
                Err(error) => {
                    eprintln!("failed to write {capability} report: {error}");
                    ExitCode::from(2)
                }
            }
        }
        Err((code, message)) => emit_error(capability, code, &message),
    }
}

fn run_request_schema_line(
    arguments: &ArgMatches,
    command: &'static str,
    capability: &'static str,
    unreadable_code: &str,
    execute: impl FnOnce(&[u8]) -> Result<Vec<u8>, (&'static str, String)>,
) -> ExitCode {
    if arguments.get_one::<String>("schema").is_some() {
        let Some(schema) = request_schemas::for_command(command) else {
            return emit_error(
                capability,
                unreadable_code,
                "request schema is unavailable for this command",
            );
        };
        return match ix_cli_kit::streams::write_primary_stdout(schema) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write {capability} request schema: {error}");
                ExitCode::from(2)
            }
        };
    }
    run_request_line(arguments, capability, unreadable_code, execute)
}

fn run_onboarding() -> ExitCode {
    let bytes = match read_stdin(ONBOARDING_CAPABILITY, "onboarding_request_invalid") {
        Ok(bytes) => bytes,
        Err(exit_code) => return exit_code,
    };
    let request = match onboarding::parse_request_bytes(&bytes) {
        Ok(request) => request,
        Err(error) => {
            return emit_error(ONBOARDING_CAPABILITY, error.code(), &error.to_string());
        }
    };
    let result = match onboarding_host::execute(&request) {
        Ok(result) => result,
        Err(error) => {
            return emit_error(ONBOARDING_CAPABILITY, error.code(), &error.to_string());
        }
    };
    match result.to_json_line() {
        Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("failed to write onboarding result: {error}");
                ExitCode::from(2)
            }
        },
        Err(error) => emit_error(ONBOARDING_CAPABILITY, error.code(), &error.to_string()),
    }
}

fn run_workflow_invariants() -> ExitCode {
    let bytes = match read_stdin(
        WORKFLOW_INVARIANTS_CAPABILITY,
        "workflow_invariant_request_invalid",
    ) {
        Ok(bytes) => bytes,
        Err(exit_code) => return exit_code,
    };
    match workflow_invariants::evaluate_request_bytes(&bytes) {
        Ok(result) => match result.to_json_line() {
            Ok(encoded) => match ix_cli_kit::streams::write_primary_stdout(&encoded) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("failed to write workflow-invariant result: {error}");
                    ExitCode::from(2)
                }
            },
            Err(error) => emit_error(
                WORKFLOW_INVARIANTS_CAPABILITY,
                error.code(),
                &error.to_string(),
            ),
        },
        Err(error) => emit_error(
            WORKFLOW_INVARIANTS_CAPABILITY,
            error.code(),
            &error.to_string(),
        ),
    }
}

fn read_stdin(capability: &'static str, error_code: &str) -> Result<Vec<u8>, ExitCode> {
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_STDIN_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    if let Err(error) = io::stdin().lock().take(limit).read_to_end(&mut bytes) {
        return Err(emit_error(
            capability,
            error_code,
            &format!("failed to read {capability} request: {error}"),
        ));
    }
    if bytes.len() > MAX_STDIN_BYTES {
        return Err(emit_error(
            capability,
            error_code,
            &format!("{capability} request exceeds the {MAX_STDIN_BYTES}-byte input limit"),
        ));
    }
    Ok(bytes)
}

fn emit_error(capability: &'static str, code: &str, message: &str) -> ExitCode {
    let result = MachineError {
        protocol: ERROR_PROTOCOL,
        capability,
        code,
        message,
    };
    let encoded = match ix_cli_kit::json::encode(&result, false) {
        Ok(encoded) => {
            let mut bytes = encoded.into_bytes();
            bytes.push(b'\n');
            bytes
        }
        Err(_) => format!(
            "{{\"protocol\":\"{ERROR_PROTOCOL}\",\"capability\":\"{capability}\",\"code\":\"error_result_serialization_failed\",\"message\":\"error result serialization failed\"}}\n"
        )
        .into_bytes(),
    };
    if let Err(error) = ix_cli_kit::streams::write_primary_stdout(&encoded) {
        eprintln!("{message}; failed to write error result: {error}");
    } else {
        eprintln!("{message}");
    }
    ExitCode::from(2)
}
