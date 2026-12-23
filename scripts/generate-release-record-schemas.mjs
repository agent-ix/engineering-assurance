#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const releaseRecordNames = [
  "ApprovingMeaningList",
  "ArtifactSubject",
  "AttestationStatement",
  "OfflineReleaseEnvelope",
  "OfflineReleaseProductionRequest",
  "OfflineReleaseReceiverConfig",
  "OfflineSignerConfig",
  "ProviderRunAssertion",
  "ProviderRunPolicy",
  "ReleaseApprovingMeanings",
  "ReleaseAttemptLedger",
  "RoleAccountRef",
  "RoleEvidenceRecord",
  "RolePolicy",
  "SignedReleaseAttempt",
  "SignedRoleApproval",
  "SignedTestResultEvidence",
  "SlsaBuilder",
  "SlsaBuildDefinition",
  "SlsaResourceDescriptor",
  "SlsaRunDetails",
  "SlsaRunMetadata",
  "SlsaProvenancePredicate",
];
const offlineEvidenceNames = [
  "ApprovalTagCheck",
  "ApprovalTagTrust",
  "CheckId",
  "DomainOutcome",
  "EvidenceCheck",
  "EvidenceCheckResult",
  "EvidenceRequest",
  "EvidenceResult",
  "FixedSubjectKind",
  "GitsignInput",
  "NonBlankText",
  "PackageFixedStatementSubject",
  "PackageFixedSubject",
  "PackageSoftwareStatementSubject",
  "PackageSoftwareSubject",
  "PackageStatement",
  "ReceiptCheck",
  "ReceiptTrust",
  "RefusedOutcome",
  "ReleaseArtifactInput",
  "ReleaseAttestationCheck",
  "ReleaseAttestationTrust",
  "ReleaseStatementsInput",
  "RouteKind",
  "SignedPackageCheck",
  "SignedPackageTrust",
  "SignedResponseCheck",
  "SignedResponseTrust",
  "SignerIdentityInput",
  "SourceWorkflowInput",
  "StatementFilesInput",
  "TransparencyMode",
];
const authorizationPolicyAnalysisNames = [
  "ActionClosedInputs",
  "ActionClosedQuestion",
  "ActionClosedResult",
  "ActionClosedStep",
  "ActionEntityUid",
  "AnalysisText",
  "AnalysisVerdict",
  "AuthorizationPolicyAnalysisResult",
  "AuthorizationPolicyQuestionSet",
  "ChangeImpactBinding",
  "ChangeImpactInputs",
  "ChangeImpactKind",
  "ChangeImpactResult",
  "ChangeImpactStep",
  "Counterexample",
  "EntityTypeName",
  "NeverPermitsInputs",
  "NeverPermitsQuestion",
  "NeverPermitsResult",
  "NeverPermitsStep",
  "PolicyPairInputs",
  "PolicyQuestion",
  "PolicyQuestionResult",
  "PolicySetInputs",
  "QuestionSetStatus",
  "RelativeFilePath",
  "RelativeSchemaPath",
  "ReleaseVersion",
  "RequestEnvironment",
];
const groups = [
  { directory: "release-records", names: releaseRecordNames },
  { directory: "offline-evidence", names: offlineEvidenceNames },
  {
    directory: "authorization-policy-analysis",
    names: authorizationPolicyAnalysisNames,
  },
];

const scratch = mkdtempSync(join(tmpdir(), "ea-release-record-schemas-"));
try {
  try {
    execFileSync(
      process.execPath,
      [
        resolve(root, "node_modules/@typespec/compiler/entrypoints/cli.js"),
        "compile",
        resolve(root, "typespec"),
        "--output-dir",
        scratch,
      ],
      { cwd: root, stdio: "inherit" },
    );
  } catch {
    process.exitCode = 1;
    throw new Error("TypeSpec compilation failed");
  }

  for (const { directory, names } of groups) {
    const schemaDir = resolve(root, "engineering_assurance/schemas", directory);
    const expected = new Map(
      names.map((name) => [
        `${name}.json`,
        readFileSync(join(scratch, `${name}.json`), "utf8"),
      ]),
    );
    if (process.argv.includes("--check")) {
      for (const [name, contents] of expected) {
        const path = join(schemaDir, name);
        if (!existsSync(path) || readFileSync(path, "utf8") !== contents) {
          throw new Error(`${path} is stale; run pnpm schemas:release:generate`);
        }
      }
      const stale = readdirSync(schemaDir).filter(
        (name) => name.endsWith(".json") && !expected.has(name),
      );
      if (stale.length) throw new Error(`unrecognized generated schemas: ${stale.join(", ")}`);
      process.stdout.write(`${directory} schemas are current\n`);
    } else {
      mkdirSync(schemaDir, { recursive: true });
      for (const [name, contents] of expected) {
        writeFileSync(join(schemaDir, name), contents);
      }
      for (const name of readdirSync(schemaDir)) {
        if (name.endsWith(".json") && !expected.has(name)) rmSync(join(schemaDir, name));
      }
      process.stdout.write(`${directory} schemas generated from TypeSpec\n`);
    }
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
