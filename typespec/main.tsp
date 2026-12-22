import "@typespec/json-schema";
import "@agent-ix/semantic-core";

using TypeSpec.JsonSchema;
using AgentIx.Semantic.Core;

/**
 * Portable offline evidence request and result wire records.
 * These records carry local evidence requests and ordered domain outcomes.
 */
@jsonSchema("https://schemas.agent-ix.org/agent-ix/offline-evidence/")
namespace AgentIx.Evidence.OfflineVerification;

@minLength(1)
@pattern("\\S")
scalar NonBlankText extends string;
@minLength(1)
@maxLength(128)
@pattern("^[A-Za-z0-9._:-]+$")
scalar CheckId extends string;

enum RouteKind {
  `approval-tag`,
  `signed-response`,
  receipt,
  `release-attestation`,
  `signed-package`,
}

enum TargetKind {
  commit,
  tag,
}

enum SubjectKind {
  commit,
  tree,
  sha256,
}

enum TransparencyMode {
  public_log,
  timestamp_only,
}

model SignatureTrust {
  repository: NonBlankText;
  revision: NonBlankText;
  kind: TargetKind;
  allowed_signers: NonBlankText;
  record_id: NonBlankText;
  record_digest: NonBlankText;
  identity_registry?: NonBlankText;
  trusted_root_path?: NonBlankText;
  expected_identity?: NonBlankText;
  expected_issuer?: NonBlankText;
  principal?: NonBlankText;
  tagger_time?: float64;
  ...Record<never>;
}

model SignerSetTrust {
  policy_directory: NonBlankText;
  policy?: NonBlankText;
  purpose: NonBlankText;
  audience: NonBlankText;
  subject_digest: NonBlankText;
  principal: NonBlankText;
  evaluation_time: float64;
  ...Record<never>;
}

model VerificationSigner {
  repository: NonBlankText;
  workflow_path: NonBlankText;
  references: NonBlankText[];
  issuer: NonBlankText;
  transparency: TransparencyMode;
  ...Record<never>;
}

model ExpectedSubject {
  subjectId: NonBlankText;
  name: NonBlankText;
  version: NonBlankText;
  sourceRevision?: NonBlankText | null;
  artifactName: NonBlankText;
  digest: NonBlankText;
  ...Record<never>;
}

model FixedSubject {
  kind: SubjectKind;
  value: NonBlankText;
  ...Record<never>;
}

union StatementSubject {
  fixed: FixedSubject,
  softwareSubjects: NonBlankText[],
}

model VerificationStatement {
  id: NonBlankText;
  payloadPath: NonBlankText;
  bundlePath: NonBlankText;
  predicateType: NonBlankText;
  subject: StatementSubject;
  expectedSourceRevision?: NonBlankText | null;
  expectedRunInvocationUri?: NonBlankText | null;
  signer: VerificationSigner;
  ...Record<never>;
}

model VerificationInput {
  expected_package_id: NonBlankText;
  expected_manifest_sha256: NonBlankText;
  expected_evidence_set_sha256: NonBlankText;
  evidence_set_path: NonBlankText;
  trusted_root_path: NonBlankText;
  signer: VerificationSigner;
  expected_subjects: ExpectedSubject[];
  signed_statements: VerificationStatement[];
  required_statement_ids: NonBlankText[];
  ...Record<never>;
}

model ReceiptSubjectInput {
  repository: NonBlankText;
  commit: NonBlankText;
  commit_sha256: NonBlankText;
  tree: NonBlankText;
  merged_pull_request: NonBlankText;
  ...Record<never>;
}

model WorkflowPolicyInput {
  repository: NonBlankText;
  workflow_path: NonBlankText;
  references: NonBlankText[];
  issuer: NonBlankText;
  transparency: TransparencyMode;
  ...Record<never>;
}

model SourceWorkflowInput {
  repository: NonBlankText;
  workflow_path: NonBlankText;
  event: NonBlankText;
  source_ref?: NonBlankText | null;
  source_ref_prefix?: NonBlankText | null;
  ...Record<never>;
}

model ApprovalProofInput {
  statement_path: NonBlankText;
  bundle_path: NonBlankText;
  ...Record<never>;
}

model ReceiptInput {
  trusted_root_path: NonBlankText;
  note_ref: NonBlankText;
  subject: ReceiptSubjectInput;
  receipt_signer: WorkflowPolicyInput;
  receipt_source: SourceWorkflowInput;
  approval_signer: WorkflowPolicyInput;
  role_policy_path: NonBlankText;
  private_destination: NonBlankText;
  approval_proofs: ApprovalProofInput[];
  ...Record<never>;
}

enum ApprovalSourceInput {
  signed_tag,
  per_pr_statements,
}

model AttestationArtifactInput {
  name: NonBlankText;
  path: NonBlankText;
  ...Record<never>;
}

model StatementFilesInput {
  payload_path: NonBlankText;
  bundle_path: NonBlankText;
  ...Record<never>;
}

model AttestationStatementsInput {
  provenance: StatementFilesInput;
  sbom: StatementFilesInput;
  test_result: StatementFilesInput;
  summary: StatementFilesInput;
  ...Record<never>;
}

model AttestationInput {
  trusted_root_path: NonBlankText;
  signer: VerificationSigner;
  source: SourceWorkflowInput;
  repository: NonBlankText;
  tag: NonBlankText;
  commit: NonBlankText;
  policy_uri: NonBlankText;
  verifier_id: NonBlankText;
  approval_source: ApprovalSourceInput;
  artifacts: AttestationArtifactInput[];
  statements: AttestationStatementsInput;
  release_tag: SignatureTrust;
  release_record_path: NonBlankText;
  receipt?: ReceiptInput;
  ...Record<never>;
}

model BundleTrust {
  trust_root?: NonBlankText;
  expected_subject?: NonBlankText;
  expected_identity?: NonBlankText;
  expected_issuer?: NonBlankText;
  local_repository?: NonBlankText;
  workflow_path?: NonBlankText;
  workflow_reference?: NonBlankText;
  signer_policy?: NonBlankText;
  source_policy?: NonBlankText;
  approval_proofs?: NonBlankText;
  package_id?: NonBlankText;
  verification?: VerificationInput;
  receipt?: ReceiptInput;
  attestation?: AttestationInput;
  ...Record<never>;
}

model EvidenceCheck {
  id: CheckId;
  route: RouteKind;
  artifact: NonBlankText;
  trust: SignatureTrust | SignerSetTrust | BundleTrust;
  ...Record<never>;
}

model EvidenceRequest {
  protocol: "portable-evidence-check/v1";
  @minItems(1)
  @maxItems(32)
  checks: EvidenceCheck[];
  ...Record<never>;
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
