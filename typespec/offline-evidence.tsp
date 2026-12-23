import "@typespec/json-schema";

using TypeSpec.JsonSchema;

/**
 * Request and result of the `offline-verify` command. A check pairs one route
 * with the trust inputs of that route.
 */
@jsonSchema("https://schemas.agent-ix.org/agent-ix/offline-evidence/")
namespace AgentIx.Evidence.OfflineVerification;

@minLength(1)
@maxLength(4096)
@pattern("\\S")
scalar NonBlankText extends string;

@minLength(1)
@maxLength(128)
@pattern("^[A-Za-z0-9._:-]+$")
scalar CheckId extends string;

enum TransparencyMode {
  public_log,
  timestamp_only,
}

model SignerIdentityInput {
  repository: NonBlankText;
  workflow_path: NonBlankText;
  @minItems(1)
  @maxItems(64)
  references: NonBlankText[];
  issuer: NonBlankText;
  transparency: TransparencyMode;
  ...Record<never>;
}

model SourceWorkflowInput {
  repository: NonBlankText;
  workflow_path: NonBlankText;
  event: NonBlankText;
  source_ref?: NonBlankText;
  source_ref_prefix?: NonBlankText;
  ...Record<never>;
}

model GitsignInput {
  certificate_identity: NonBlankText;
  certificate_oidc_issuer: NonBlankText;
  identity_registry_path: NonBlankText;
  trusted_root_path: NonBlankText;
  ...Record<never>;
}

model ApprovalTagTrust {
  tag: NonBlankText;
  record_id: NonBlankText;
  record_digest: NonBlankText;
  allowed_signers_path: NonBlankText;
  revoked_keys_path?: NonBlankText;
  gitsign?: GitsignInput;
  ...Record<never>;
}

model SignedResponseTrust {
  policy_directory: NonBlankText;
  policy_path?: NonBlankText;
  purpose: NonBlankText;
  audience: NonBlankText;
  subject_digest: NonBlankText;
  principal: NonBlankText;
  @minValue(0)
  @maxValue(9007199254740991)
  evaluation_time: safeint;
  ...Record<never>;
}

model StatementFilesInput {
  payload_path: NonBlankText;
  bundle_path: NonBlankText;
  ...Record<never>;
}

model ReceiptTrust {
  repository: NonBlankText;
  commit: NonBlankText;
  merged_pull_request: NonBlankText;
  trusted_root_path: NonBlankText;
  receipt_signer: SignerIdentityInput;
  receipt_source: SourceWorkflowInput;
  approval_signer: SignerIdentityInput;
  role_policy_path: NonBlankText;
  @maxItems(64)
  approval_statements: StatementFilesInput[];
  ...Record<never>;
}

model ReleaseArtifactInput {
  name: NonBlankText;
  path: NonBlankText;
  ...Record<never>;
}

model ReleaseStatementsInput {
  provenance: StatementFilesInput;
  sbom: StatementFilesInput;
  test_result: StatementFilesInput;
  summary: StatementFilesInput;
  ...Record<never>;
}

model ReleaseAttestationTrust {
  repository: NonBlankText;
  base_branch: NonBlankText;
  tag: NonBlankText;
  record_path: NonBlankText;
  allowed_signers_path: NonBlankText;
  revoked_keys_path?: NonBlankText;
  gitsign?: GitsignInput;
  trusted_root_path: NonBlankText;
  signer: SignerIdentityInput;
  source: SourceWorkflowInput;
  sink_config_path: NonBlankText;
  @minItems(1)
  @maxItems(64)
  artifacts: ReleaseArtifactInput[];
  statements: ReleaseStatementsInput;
  receipt?: ReceiptTrust;
  ...Record<never>;
}

model PackageSoftwareSubject {
  subjectId: NonBlankText;
  name: NonBlankText;
  version: NonBlankText;
  sourceRevision?: NonBlankText | null;
  artifactName: NonBlankText;
  digest: NonBlankText;
  ...Record<never>;
}

enum FixedSubjectKind {
  commit,
  tree,
  sha256,
}

model PackageFixedSubject {
  kind: FixedSubjectKind;
  value: NonBlankText;
  ...Record<never>;
}

model PackageFixedStatementSubject {
  fixed: PackageFixedSubject;
  ...Record<never>;
}

model PackageSoftwareStatementSubject {
  softwareSubjects: NonBlankText[];
  ...Record<never>;
}

model PackageStatement {
  id: NonBlankText;
  payloadPath: NonBlankText;
  bundlePath: NonBlankText;
  predicateType: NonBlankText;
  subject: PackageFixedStatementSubject | PackageSoftwareStatementSubject;
  expectedSourceRevision?: NonBlankText | null;
  expectedRunInvocationUri?: NonBlankText | null;
  signer: SignerIdentityInput;
  ...Record<never>;
}

model SignedPackageTrust {
  expected_package_id: NonBlankText;
  expected_manifest_sha256: NonBlankText;
  expected_evidence_set_sha256: NonBlankText;
  evidence_set_path: NonBlankText;
  trusted_root_path: NonBlankText;
  signer: SignerIdentityInput;
  expected_subjects: PackageSoftwareSubject[];
  signed_statements: PackageStatement[];
  required_statement_ids: NonBlankText[];
  ...Record<never>;
}

model ApprovalTagCheck {
  id: CheckId;
  route: "approval-tag";
  artifact: NonBlankText;
  trust: ApprovalTagTrust;
  ...Record<never>;
}

model SignedResponseCheck {
  id: CheckId;
  route: "signed-response";
  artifact: NonBlankText;
  trust: SignedResponseTrust;
  ...Record<never>;
}

model ReceiptCheck {
  id: CheckId;
  route: "receipt";
  artifact: NonBlankText;
  trust: ReceiptTrust;
  ...Record<never>;
}

model ReleaseAttestationCheck {
  id: CheckId;
  route: "release-attestation";
  artifact: NonBlankText;
  trust: ReleaseAttestationTrust;
  ...Record<never>;
}

model SignedPackageCheck {
  id: CheckId;
  route: "signed-package";
  artifact: NonBlankText;
  trust: SignedPackageTrust;
  ...Record<never>;
}

union EvidenceCheck {
  approvalTag: ApprovalTagCheck,
  signedResponse: SignedResponseCheck,
  receipt: ReceiptCheck,
  releaseAttestation: ReleaseAttestationCheck,
  signedPackage: SignedPackageCheck,
}

model EvidenceRequest {
  protocol: "portable-evidence-check/v1";
  @minItems(1)
  @maxItems(32)
  checks: EvidenceCheck[];
  ...Record<never>;
}

enum RouteKind {
  `approval-tag`,
  `signed-response`,
  receipt,
  `release-attestation`,
  `signed-package`,
}

model DomainOutcome {
  kind: "domain";
  result: Record<unknown>;
  ...Record<never>;
}

model RefusedOutcome {
  kind: "refused";
  code: NonBlankText;
  ...Record<never>;
}

model EvidenceCheckResult {
  id: CheckId;
  route: RouteKind;
  outcome: DomainOutcome | RefusedOutcome;
  ...Record<never>;
}

model EvidenceResult {
  protocol: "portable-evidence-result/v1";
  @minItems(1)
  @maxItems(32)
  checks: EvidenceCheckResult[];
  ...Record<never>;
}
