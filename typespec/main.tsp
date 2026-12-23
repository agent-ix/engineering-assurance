import "@typespec/json-schema";
import "@agent-ix/semantic-core";
import "./offline-evidence.tsp";
import "./authorization-policy-analysis.tsp";

using TypeSpec.JsonSchema;
using AgentIx.Semantic.Core;

/**
 * Provider-neutral release evidence records. Provider-specific claim parsing
 * and token verification stay in the provider adapter.
 */
@jsonSchema("https://schemas.agent-ix.org/agent-ix/engineering-assurance-release-records/")
namespace AgentIx.EngineeringAssurance.ReleaseRecords;

model ProviderRunPolicy {
  issuer: string;
  audience: string;
  project_id: string;
  project_path: string;
  protected_ref: string;
  config_uri: string;
  config_sha: string;
  jwks_json: string;
  ...Record<never>;
}

model ProviderRunAssertion {
  issuer: string;
  audience: string;
  project_id: string;
  project_path: string;
  commit_sha: string;
  ref_path: string;
  ref_protected: boolean;
  pipeline_id: string;
  job_id: string;
  jti: string;
  config_uri: string;
  config_sha: string;
  @minValue(0)
  @maxValue(9007199254740991)
  issued_at: safeint;
  @minValue(0)
  @maxValue(9007199254740991)
  admitted_at: safeint;
  ...Record<never>;
}

model SlsaResourceDescriptor {
  uri: string;
  digest: Record<string>;
  ...Record<never>;
}

model SlsaBuildDefinition {
  buildType: string;
  externalParameters: Record<unknown>;
  resolvedDependencies: SlsaResourceDescriptor[];
  ...Record<never>;
}

model SlsaBuilder {
  id: string;
  ...Record<never>;
}

model SlsaRunMetadata {
  invocationId: string;
  ...Record<never>;
}

model SlsaRunDetails {
  builder: SlsaBuilder;
  metadata: SlsaRunMetadata;
  byproducts: unknown[];
  ...Record<never>;
}

model SlsaProvenancePredicate {
  buildDefinition: SlsaBuildDefinition;
  runDetails: SlsaRunDetails;
  ...Record<never>;
}

model SignedRoleApproval {
  principal: string;
  role: string;
  meaning: string;
  timestamp: string;
  change_reference: string;
  signature: string;
  ...Record<never>;
}

model RoleEvidenceRecord {
  protocol: "provider-role-evidence/v1";
  project_id: string;
  project_path: string;
  commit_sha: string;
  pipeline_id: string;
  job_id: string;
  jti: string;
  approvals: SignedRoleApproval[];
  ...Record<never>;
}

model ArtifactSubject {
  name: string;
  digest: Record<string>;
  ...Record<never>;
}

model AttestationStatement {
  _type: string;
  subject: ArtifactSubject[];
  predicateType: string;
  predicate: Record<unknown>;
  ...Record<never>;
}

model SignedTestResultEvidence {
  protocol: "provider-test-evidence/v1";
  project_id: string;
  project_path: string;
  commit_sha: string;
  pipeline_id: string;
  job_id: string;
  jti: string;
  statement: AttestationStatement;
  principal: string;
  signature: string;
  ...Record<never>;
}

model RoleAccountRef {
  source: string;
  id: string;
  ...Record<never>;
}

model RolePolicy {
  protocol: string;
  required_roles: string[];
  individuals: Record<RoleAccountRef[]>;
  roles: Record<string[]>;
  agents?: RoleAccountRef[];
  ...Record<never>;
}

model OfflineSignerConfig {
  private_key_path: string;
  allowed_signers_path: string;
  principal: string;
  replay_directory: string;
  ...Record<never>;
}

model OfflineReleaseProductionRequest {
  protocol: "release-sign-request/v1";
  token: string;
  repository: string;
  artifact_paths: string[];
  sbom_path: string;
  test_result_path: string;
  role_evidence_path: string;
  ...Record<never>;
}

@minItems(1)
model ApprovingMeaningList is string[];

model ReleaseApprovingMeanings {
  release_tag: ApprovingMeaningList;
  roles: Record<ApprovingMeaningList>;
  ...Record<never>;
}

model OfflineReleaseReceiverConfig {
  run_policy: ProviderRunPolicy;
  role_policy: RolePolicy;
  /** The meanings that approve. `gitlab-release-sign` signs nothing without them. */
  approving_meanings?: ReleaseApprovingMeanings;
  test_evidence_principal: string;
  base_branch: string;
  record_path: string;
  allowed_signers_path: string;
  identity_registry?: string;
  signer: OfflineSignerConfig;
  ...Record<never>;
}

model OfflineReleaseEnvelope {
  protocol: "release-envelope/v1";
  statement: AttestationStatement;
  run: ProviderRunAssertion;
  signature: string;
  ...Record<never>;
}

model SignedReleaseAttempt {
  @minItems(4)
  @maxItems(4)
  envelopes: OfflineReleaseEnvelope[];
  ...Record<never>;
}

model ReleaseAttemptLedger {
  input_digest: string;
  assertion: ProviderRunAssertion;
  result: SignedReleaseAttempt | null;
  ...Record<never>;
}
