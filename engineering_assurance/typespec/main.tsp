// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

import "@typespec/json-schema";
import "@agent-ix/semantic-core";

using TypeSpec.JsonSchema;

namespace AgentIx.EngineeringAssurance;

@minLength(1)
scalar NonEmptyText extends string;

@pattern("^sha256:[0-9a-f]{64}$")
scalar Sha256Digest extends string;

@pattern("^(?:[0-9a-f]{40}|[0-9a-f]{64})$")
scalar GitObjectId extends string;

@pattern("^REL-[0-9]+$")
scalar ReleaseId extends string;

/** The tagged release verifier checks the relation to other paths in the same commit. */
@pattern("^(?:[^/.*?\\[\\]{}\\\\ \\u0000-\\u001f\\u007f][^/*?\\[\\]{}\\\\\\u0000-\\u001f\\u007f]*|\\.[^/.*?\\[\\]{}\\\\ \\u0000-\\u001f\\u007f][^/*?\\[\\]{}\\\\\\u0000-\\u001f\\u007f]*|\\.\\.[^/*?\\[\\]{}\\\\\\u0000-\\u001f\\u007f]+)(?:/(?:[^/.*?\\[\\]{}\\\\ \\u0000-\\u001f\\u007f][^/*?\\[\\]{}\\\\\\u0000-\\u001f\\u007f]*|\\.[^/.*?\\[\\]{}\\\\ \\u0000-\\u001f\\u007f][^/*?\\[\\]{}\\\\\\u0000-\\u001f\\u007f]*|\\.\\.[^/*?\\[\\]{}\\\\\\u0000-\\u001f\\u007f]+))*$")
scalar RepositoryPath extends string;

model RepositoryArtifactBinding<MediaType extends string> {
  artifact_ref: NonEmptyText;
  media_type: MediaType;
  digest: Sha256Digest;
}

@extension("additionalProperties", false)
model ReleaseArtifactBinding
  is RepositoryArtifactBinding<"application/vnd.cyclonedx+json">;

@jsonSchema
@id("https://schemas.agent-ix.org/agent-ix/engineering-assurance-campaign/release-frontmatter.schema.json")
@extension("additionalProperties", false)
@extension("dependentRequired", #{ change_report_path: #["previous_release_tag"] })
model Release {
  id: ReleaseId;
  title: NonEmptyText;
  type: "Release";
  name: NonEmptyText;

  /** Full object ID of the baseline commit, the release commit's single parent. */
  baseline_commit: GitObjectId;

  /** Repository-relative snapshot path in the release commit. */
  snapshot_path: RepositoryPath;

  /** Optional binding to the actual artifact bytes in the release commit. */
  sbom_artifact?: ReleaseArtifactBinding;

  /** Tag of the previous release. The verifier checks its syntax. */
  previous_release_tag?: NonEmptyText;

  /** Repository-relative path of the change report in the release commit. */
  change_report_path?: RepositoryPath;

  /** The verifier requires the mapped signer to match this owner. */
  decision_owner: NonEmptyText;

  accepted_anomalies?: NonEmptyText[];
}

@format("date-time")
@pattern("Z$")
scalar UtcInstant extends string;

@format("date-time")
scalar Rfc3339Instant extends string;

@minValue(1)
@maxValue(9007199254740991)
scalar NativeDeploymentId extends uint64;

model ArtifactReference {
  reference: NonEmptyText;
  digest: Sha256Digest;
}

model RetainedJson {
  artifact: ArtifactReference;
  bytes: string;
}

model TimeWindow {
  start: UtcInstant;
  end: UtcInstant;
}

union EventKind {
  "change",
  "deployment",
  "access",
}
union CollectionMethod {
  "paginated",
  "checkpoint",
}
union AccessArea {
  "code",
  "production",
  "data",
}
union AccessAction {
  "grant",
  "removal",
}
union CoverageStatus {
  "complete",
  "incomplete",
}
union AssessmentStatus {
  "pass",
  "fail",
  "insufficient_evidence",
}
union SampleVerdict {
  "not_sampled",
  "pass",
  "insufficient_evidence",
  "fail",
}
union ReviewStatus {
  "verified",
  "unverified",
}

@oneOf
union EventSource {
  {
    kind: "change",
    repository: NonEmptyText,
  },
  {
    kind: "deployment",
    repository: NonEmptyText,
    environment: NonEmptyText,
  },
  {
    kind: "access",
    source: NonEmptyText,
    scope: NonEmptyText,
  },
  {
    kind: "site_change",
    source: NonEmptyText,
    scope: NonEmptyText,
  },
  {
    kind: "site_deployment",
    source: NonEmptyText,
    scope: NonEmptyText,
  },
}

model CollectionStream {
  id: NonEmptyText;
  provider: NonEmptyText;
  source: EventSource;
  query: NonEmptyText;
  method: CollectionMethod;
}

model ControlPeriodDefinition {
  // These values can be native control keys or caller labels. A SemanticId
  // would exclude existing opaque risk descriptions and routing keys.
  control: NonEmptyText;

  system: NonEmptyText;
  owner: NonEmptyText;
  risk: NonEmptyText;
  corrective_action_route: NonEmptyText;
  governance: ArtifactReference;
  access_policy: ArtifactReference;

  // Required with a site stream and refused without one; the reporter enforces it.
  site_policy?: ArtifactReference;

  period: NonEmptyText;
  window: TimeWindow;

  @minItems(1)
  streams: CollectionStream[];
}

model EventKey {
  kind: EventKind;
  stream: NonEmptyText;
  id: NonEmptyText;
}

model AccessEventFacts {
  source: NonEmptyText;
  scope: NonEmptyText;
  area: AccessArea;
  principal: NonEmptyText;
  permission: NonEmptyText;
  actor: NonEmptyText;
  action: AccessAction;

  // Required on a removal and refused on a grant; the reporter enforces it.
  ends_grant?: NonEmptyText;
}

/** A change or deployment that a site register records for installed equipment. */
model SiteEventFacts {
  source: NonEmptyText;
  scope: NonEmptyText;

  @minItems(1)
  @uniqueItems
  items: NonEmptyText[];
}

@oneOf
union EventFacts {
  {
    kind: "change",
    repository: NonEmptyText,
    author_event: NonEmptyText,
  },
  {
    kind: "deployment",
    repository: NonEmptyText,
    environment: NonEmptyText,
    deployment_id: NativeDeploymentId,
    status_id: NativeDeploymentId,
    tag: NonEmptyText,
    commit: GitObjectId,
  },
  {
    kind: "access",
    ...AccessEventFacts,
  },
  {
    kind: "site_change",
    ...SiteEventFacts,
  },
  {
    kind: "site_deployment",
    ...SiteEventFacts,
  },
}

model PopulationEvent {
  key: EventKey;
  occurred_at: UtcInstant;
  evidence: ArtifactReference;
  facts: EventFacts;
}

model CollectionMember {
  id: NonEmptyText;
  digest: Sha256Digest;
}

@oneOf
union CollectionCompletion {
  {
    kind: "incomplete",
  },
  {
    kind: "paginated",
    first_page: boolean,
    contiguous: boolean,
    terminal_page: boolean,
    finalized_through: UtcInstant,
    terminal: ArtifactReference,
  },
  {
    kind: "checkpoint",
    contiguous: boolean,
    finalized_through: UtcInstant,
    expected_start: ArtifactReference,
    high_water: ArtifactReference,
  },
}

model CollectionReceipt {
  stream: NonEmptyText;
  provider: NonEmptyText;
  source: EventSource;
  query: NonEmptyText;
  window: TimeWindow;
  read: ArtifactReference;
  completion: CollectionCompletion;
  members: CollectionMember[];
}

model CollectionIssue {
  stream: NonEmptyText;
  window: TimeWindow;
  reason:
    | "missing_interval"
    | "collection_not_finalized"
    | "membership_mismatch"
    | "release_change_missing";
  change?: NonEmptyText;
}

model CollectionEvidence {
  receipts: CollectionReceipt[];
  issues: CollectionIssue[];
}

model EventBinding {
  definition_digest: Sha256Digest;
  event: EventKey;
  evidence_digest: Sha256Digest;
}

model ApprovalAbsence {
  change_id: NonEmptyText;
  cutoff: UtcInstant;
  evidence: ArtifactReference;
}

model DeploymentAssessment {
  binding: EventBinding;
  artifact: ArtifactReference;
  request: ProductionDeploymentRequest;
  absent_approvals: ApprovalAbsence[];
}

model ChangeAssessment {
  binding: EventBinding;
  linkage: ArtifactReference;
  deployments: EventBinding[];
}

@oneOf
union AuthorizationDecision {
  {
    decision: "authorized",
    evidence: ArtifactReference,
  },
  {
    decision: "violation",
    rule: NonEmptyText,
    evidence: ArtifactReference,
  },
  {
    decision: "unknown",
  },
}

model AuthorizationAssessment<Facts> {
  binding: EventBinding;
  occurred_at: UtcInstant;
  facts: Facts;
  policy: ArtifactReference;
  decision: AuthorizationDecision;
}

model AccessAssessment is AuthorizationAssessment<AccessEventFacts>;
model SiteAssessment is AuthorizationAssessment<SiteEventFacts>;

model ReviewIdentityFields {
  repository: NonEmptyText;
  tag: NonEmptyText;
  review_id: NonEmptyText;
  review_digest: Sha256Digest;
}

model ReviewInvocationInput {
  ...ReviewIdentityFields;
  tag_object_id?: GitObjectId | null;
}

model ReviewInvocationOutput {
  ...ReviewIdentityFields;
  tag_object_id: GitObjectId | null;
}

model ReviewAcquisition {
  binding?: EventBinding | null;
  acquisition: ArtifactReference;
  identity: ReviewInvocationInput;
  result: RetainedJson;
}

model ReviewCorroboration {
  event: EventKey | null;
  acquisition: ArtifactReference;
  result: ArtifactReference;
  identity: ReviewInvocationOutput;
  status: ReviewStatus;
  corroborated: boolean;
  signer: NonEmptyText | null;
  reviewed_at: Rfc3339Instant;
  access: ReviewedAccess;
}

model HeldGrant {
  event: EventKey;
  source: NonEmptyText;
  scope: NonEmptyText;
  area: AccessArea;
  principal: NonEmptyText;
  permission: NonEmptyText;
  granted_by: NonEmptyText;
  granted_at: UtcInstant;
}

model AccessHolder {
  area: AccessArea;
  principal: NonEmptyText;
  permission: NonEmptyText;

  @minItems(1)
  events: EventKey[];
}

model ReviewCoverage {
  period_reviewed: boolean;
  unreviewed_holders: AccessHolder[];

  /** Each approved access stream, in definition order. */
  scopes: ReviewedScope[];

  /** Entries of verified reviews that no event of the population matches. */
  unmatched_entries: UnmatchedReviewEntry[];
}

model ReviewedScope {
  stream: NonEmptyText;
  source: NonEmptyText;
  scope: NonEmptyText;
  reviewed_areas: AccessArea[];
}

model UnmatchedReviewEntry {
  area: AccessArea;
  principal: NonEmptyText;
  permission: NonEmptyText;
  decision: ReviewedAccessDecision;
}

model AssessmentFinding {
  reason: NonEmptyText;
  confirmed: boolean;
  change?: NonEmptyText;
  evidence?: ArtifactReference;
  finding?: DeploymentFinding;
  source_event?: SourceActor;
}

model EventAssessment {
  event: EventKey;
  source_evidence: ArtifactReference;
  assessment_evidence: ArtifactReference[];
  status: AssessmentStatus;
  has_insufficient_evidence: boolean;
  findings: AssessmentFinding[];
}

model SampleEvent {
  event: EventKey;
  source_evidence: ArtifactReference;
  assessment_evidence: ArtifactReference[];
  status: AssessmentStatus;
  release?: DeploymentRelease;
}

model DeploymentRelease {
  tag: NonEmptyText;
  commit: GitObjectId;
  changes: ReleasedChange[];
  deployer: SourceActor;
}

model SampleEvidence {
  artifact: ArtifactReference | null;
  sampler_reported: NonEmptyText | null;
  independence_reported: boolean | null;
  verdict: SampleVerdict;
  has_insufficient_evidence: boolean;
  events: SampleEvent[];
}

model DeficiencyDirective {
  id: Sha256Digest;
  status: "open";
  event: EventKey;
  owner: NonEmptyText;
  route: NonEmptyText;
  evidence: ArtifactReference;

  @minItems(1)
  findings: AssessmentFinding[];
}

@jsonSchema
@id("https://schemas.agent-ix.org/agent-ix/engineering-assurance-campaign/control-period-request-v2.schema.json")
model ControlPeriodRequest {
  protocol: "engineering-assurance.control-period-request/v2";
  definition: ControlPeriodDefinition;
  events: PopulationEvent[];
  receipts: CollectionReceipt[];
  deployments: DeploymentAssessment[];
  changes: ChangeAssessment[];
  access: AccessAssessment[];
  sites?: SiteAssessment[];
  reviews: ReviewAcquisition[];
  selection?: RetainedJson | null;
}

@jsonSchema
@id("https://schemas.agent-ix.org/agent-ix/engineering-assurance-campaign/control-period-selection-v1.schema.json")
model SampleSelection {
  protocol: "engineering-assurance.control-period-selection/v1";
  definition_digest: Sha256Digest;
  population_digest: Sha256Digest;
  sampler: NonEmptyText;
  independence_reported?: boolean | null;
  events: EventKey[];
}

@jsonSchema
@id("https://schemas.agent-ix.org/agent-ix/engineering-assurance-campaign/control-period-report-v2.schema.json")
model ControlPeriodReport {
  protocol: "engineering-assurance.control-period-report/v2";
  definition: ControlPeriodDefinition;
  definition_digest: Sha256Digest;
  population: PopulationEvent[];
  population_digest: Sha256Digest;
  collection: CollectionEvidence;
  completeness: CoverageStatus;
  assessments: EventAssessment[];
  grants_held: HeldGrant[];
  review_coverage: ReviewCoverage;
  reviews: ReviewCorroboration[];
  sample: SampleEvidence;
  deficiencies: DeficiencyDirective[];
}

// Existing production-controls contracts used by the period acquisitions.
// The provider event retains its open JSON fields. The existing control host
// extracts the event facts and owns all semantic and verification checks.

model AccountReference {
  source: NonEmptyText;
  id: NonEmptyText;
}

model SourceActor {
  account: AccountReference;
  account_type: "human" | "bot_or_app" | "unknown" | "unavailable";
  source_reference: NonEmptyText;
  at: Rfc3339Instant;
}

model ReleasedChange {
  id: NonEmptyText;
  author: SourceActor;
  approvers: SourceActor[];
}

model ReleaseInventory {
  repository: NonEmptyText;
  tag: NonEmptyText;
  commit: GitObjectId;
  evidence: NonEmptyText;
  changes: ReleasedChange[];
}

model GovernanceRoles {
  author: NonEmptyText;
  approver: NonEmptyText;
  deployer: NonEmptyText;
  system_owner: NonEmptyText;
}

model GovernancePrincipal {
  id: NonEmptyText;
  kind: "person" | "agent" | "service" | "unknown";
  accounts: AccountReference[];
}

model AssignmentFields {
  id: NonEmptyText;
  assigned_principal: NonEmptyText;
  assigned_role: NonEmptyText;
  applies_to_scope: NonEmptyText;
  start: Rfc3339Instant;
}

model AssignmentInput {
  ...AssignmentFields;
  end?: Rfc3339Instant | null;
}

model AssignmentOutput {
  ...AssignmentFields;
  end: Rfc3339Instant | null;
}

model GovernanceFields {
  // The existing governance parser owns acceptance of its reference form.
  // Preserve those strings in the inherited verification contract.
  source: NonEmptyText;

  system: NonEmptyText;
  scope: NonEmptyText;
  roles: GovernanceRoles;
  principals: GovernancePrincipal[];
}

model DeploymentGovernance {
  ...GovernanceFields;
  assignments: AssignmentInput[];
}

model ReviewGovernance {
  ...GovernanceFields;
  assignments: AssignmentOutput[];
}

model ProductionDeploymentRequest {
  protocol: "engineering-assurance.controls-deploy-request/v1";
  event: Record<unknown>;
  production_environments: NonEmptyText[];
  release: ReleaseInventory;
  governance: DeploymentGovernance;
}

union DeploymentDuty {
  "author",
  "approver",
  "deployer",
}

model DeploymentFinding {
  reason:
    | "missing_approval"
    | "unknown_principal"
    | "non_person"
    | "unauthorized"
    | "overlapping_duties";
  duty: DeploymentDuty;
  other_duty?: DeploymentDuty;
  principal?: NonEmptyText;
  account?: AccountReference;
}

@oneOf
union ReviewedAccessDecision {
  {
    decision: "retain",
  },
  {
    decision: "remove_open",
  },
  {
    decision: "remove_completed",
    removed_at: Rfc3339Instant,
    evidence: NonEmptyText,
  },
}

model ReviewedAccessEntry {
  principal: NonEmptyText;
  permission: NonEmptyText;
  description: NonEmptyText;
  decision: ReviewedAccessDecision;
}

model ReviewedAccess {
  code: ReviewedAccessEntry[];
  production: ReviewedAccessEntry[];
  data: ReviewedAccessEntry[];
}

model AccessReview {
  protocol: "engineering-assurance.access-review/v1";
  id: NonEmptyText;
  system: NonEmptyText;
  owner: NonEmptyText;
  period_start: Rfc3339Instant;
  period_end: Rfc3339Instant;
  reviewed_at: Rfc3339Instant;
  next_due_at: Rfc3339Instant;
  previous_review_id: NonEmptyText | null;
  access: ReviewedAccess;
}

union ApprovalStatus {
  "approved",
  "wrong_record",
  "untrusted_signer",
  "meaning_missing",
  "signed_bad",
  "unsigned",
  "unverifiable",
  "second_signature_bad",
  "key_type_mismatch",
  "role_mismatch",
  "second_signature_missing",
  "weak_algorithm",
  "below_policy",
  "post_quantum_missing",
}

union RecordBindingStatus {
  "match",
  "mismatch",
  "missing",
  "repeated",
}

model ApprovalRecordBinding {
  record_id: RecordBindingStatus;
  record_digest: RecordBindingStatus;
}

model ApprovalVerificationProjection {
  protocol: "engineering-assurance.approval-verify-result/v1";
  status: ApprovalStatus;
  tag: NonEmptyText;
  tag_object_id: GitObjectId | null;
  record_id: NonEmptyText;
  record_digest: Sha256Digest;
  binding?: ApprovalRecordBinding | null;
  approver?: NonEmptyText | null;
  ...Record<unknown>;
}

@jsonSchema
@id("https://schemas.agent-ix.org/agent-ix/engineering-assurance-campaign/access-review-verification-projection-v1.schema.json")
model AccessReviewVerificationProjection {
  protocol: "engineering-assurance.access-review-verification/v1";
  status: ReviewStatus;
  review: AccessReview;
  review_digest: Sha256Digest;
  governance: ReviewGovernance;
  previous: AccessReview | null;
  approval: ApprovalVerificationProjection;
}
