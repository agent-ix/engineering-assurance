import "@typespec/json-schema";

using TypeSpec.JsonSchema;

/**
 * Question set and result of the `cedar-analysis` command. A question names one
 * request environment; the result carries one verdict for each question.
 */
@jsonSchema("https://schemas.agent-ix.org/agent-ix/authorization-policy-analysis/")
namespace AgentIx.Authorization.PolicyAnalysis;

/** Text or an id. The bound admits a percent-encoded change-impact id. */
@minLength(1)
@maxLength(16384)
@pattern("\\S")
scalar AnalysisText extends string;

/** A namespaced entity type name, such as `ClinicApp::User`. */
@maxLength(1024)
@pattern("^[A-Za-z_][A-Za-z0-9_]*(::[A-Za-z_][A-Za-z0-9_]*)*$")
scalar EntityTypeName extends string;

/** An action entity UID, such as `ClinicApp::Action::"view"`. */
@maxLength(1024)
@pattern("^([A-Za-z_][A-Za-z0-9_]*::)+\"([^\"\\\\\\x00-\\x1f]|\\\\[^\\x00-\\x1f])*\"$")
scalar ActionEntityUid extends string;

/** A normalized relative path with `/` separators and no `.` or `..` part. */
@maxLength(4096)
@pattern("^(?!\\.{1,2}(/|$))[^/\\\\\\x00-\\x1f]+(/(?!\\.{1,2}(/|$))[^/\\\\\\x00-\\x1f]+)*$")
scalar RelativeFilePath extends string;

/** A [`RelativeFilePath`] of a Cedar-format or JSON-format schema file. */
@maxLength(4096)
@pattern("^(?=.*\\.cedarschema(\\.json)?$)(?!\\.{1,2}(/|$))[^/\\\\\\x00-\\x1f]+(/(?!\\.{1,2}(/|$))[^/\\\\\\x00-\\x1f]+)*$")
scalar RelativeSchemaPath extends string;

@maxLength(256)
@pattern("^(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)([-+][0-9A-Za-z.+-]+)?$")
scalar ReleaseVersion extends string;

model RequestEnvironment {
  principal_type: EntityTypeName;
  action: ActionEntityUid;
  resource_type: EntityTypeName;
  ...Record<never>;
}

/** Trace ids authored for the change-impact question of one environment. */
model ChangeImpactBinding {
  principal_type: EntityTypeName;
  action: ActionEntityUid;
  resource_type: EntityTypeName;
  @minItems(1)
  @uniqueItems
  trace_ids: AnalysisText[];
  ...Record<never>;
}

/** Does the application policy permit nothing that `policies2_path` describes? */
model NeverPermitsQuestion {
  id: AnalysisText;
  kind: "never_permits";
  role_id: AnalysisText;
  asset_id: AnalysisText;
  verb: AnalysisText;
  request_env: RequestEnvironment;
  policies2_path: RelativeFilePath;
  @uniqueItems
  traces: AnalysisText[];
  ...Record<never>;
}

/** Does the application policy permit nothing in the environment? */
model ActionClosedQuestion {
  id: AnalysisText;
  kind: "action_closed";
  request_env: RequestEnvironment;
  @uniqueItems
  traces: AnalysisText[];
  ...Record<never>;
}

union PolicyQuestion {
  neverPermits: NeverPermitsQuestion,
  actionClosed: ActionClosedQuestion,
}

enum QuestionSetStatus {
  ready,
  no_work,
}

model AuthorizationPolicyQuestionSet {
  schema: "authorization-policy-analysis-question-set/v1";
  status: QuestionSetStatus;
  policy_path: RelativeFilePath;
  schema_path: RelativeSchemaPath;
  source_policy_path: RelativeFilePath;
  source_schema_path: RelativeSchemaPath;
  @uniqueItems
  environments: RequestEnvironment[];
  change_impact_bindings: ChangeImpactBinding[];
  questions: PolicyQuestion[];
  ...Record<never>;
}

enum AnalysisVerdict {
  holds,
  does_not_hold,
  analysis_failed,
  unrecognized_output,
  unavailable,
  timed_out,
}

enum ChangeImpactKind {
  unchanged,
  narrowed,
  widened,
  widened_and_narrowed,
}

/** Input names of a comparison of two policy sets. */
model PolicyPairInputs {
  policies1_path: RelativeFilePath;
  policies2_path: RelativeFilePath;
  schema_path: RelativeSchemaPath;
  ...Record<never>;
}

/** Input names of an analysis of one policy set. */
model PolicySetInputs {
  policies_path: RelativeFilePath;
  schema_path: RelativeSchemaPath;
  ...Record<never>;
}

model NeverPermitsInputs {
  policy_path: RelativeFilePath;
  schema_path: RelativeSchemaPath;
  policies2_path: RelativeFilePath;
  ...Record<never>;
}

model ActionClosedInputs {
  policy_path: RelativeFilePath;
  schema_path: RelativeSchemaPath;
  ...Record<never>;
}

model ChangeImpactInputs {
  source_policy_path: RelativeFilePath;
  source_schema_path: RelativeSchemaPath;
  from_policy_path: RelativeFilePath;
  to_policy_path: RelativeFilePath;
  schema_path: RelativeSchemaPath;
  from: AnalysisText;
  to: AnalysisText;
  ...Record<never>;
}

/**
 * What one retained process result showed. `exit_code` is absent when the
 * process did not complete or the primitive did not run.
 */
model StepObservation {
  id: AnalysisText;
  verdict: AnalysisVerdict;
  exit_code?: integer;
  counterexample: Counterexample | null;
  @maxLength(4096)
  stdout_excerpt: string;
  @maxLength(4096)
  stderr_excerpt: string;
}

/** The request, context and entities that Cedar printed, verbatim. */
@minLength(1)
scalar Counterexample extends string;

model NeverPermitsStep {
  ...StepObservation;
  primitive: "disjoint";
  inputs: PolicyPairInputs;
  ...Record<never>;
}

model ActionClosedStep {
  ...StepObservation;
  primitive: "always-denies";
  inputs: PolicySetInputs;
  ...Record<never>;
}

model ChangeImpactStep {
  ...StepObservation;
  primitive: "equivalent" | "implies";
  inputs: PolicyPairInputs;
  ...Record<never>;
}

model NeverPermitsResult {
  id: AnalysisText;
  kind: "never_permits";
  request_env: RequestEnvironment;
  inputs: NeverPermitsInputs;
  verdict: AnalysisVerdict;
  @minItems(1)
  @maxItems(1)
  steps: NeverPermitsStep[];
  @uniqueItems
  traces: AnalysisText[];
  ...Record<never>;
}

model ActionClosedResult {
  id: AnalysisText;
  kind: "action_closed";
  request_env: RequestEnvironment;
  inputs: ActionClosedInputs;
  verdict: AnalysisVerdict;
  @minItems(1)
  @maxItems(1)
  steps: ActionClosedStep[];
  @uniqueItems
  traces: AnalysisText[];
  ...Record<never>;
}

model ChangeImpactResult {
  id: AnalysisText;
  kind: "change_impact";
  request_env: RequestEnvironment;
  inputs: ChangeImpactInputs;
  verdict: AnalysisVerdict;
  /** Absent when the steps do not establish a classification. */
  change_impact?: ChangeImpactKind;
  @minItems(1)
  @maxItems(3)
  steps: ChangeImpactStep[];
  @uniqueItems
  traces: AnalysisText[];
  trace_binding: ChangeImpactBinding | null;
  ...Record<never>;
}

union PolicyQuestionResult {
  neverPermits: NeverPermitsResult,
  actionClosed: ActionClosedResult,
  changeImpact: ChangeImpactResult,
}

model AuthorizationPolicyAnalysisResult {
  schema: "authorization-policy-analysis-result/v1";
  cedar_version: ReleaseVersion;
  analysis_feature: "analyze";
  cvc5_version: ReleaseVersion;
  @minItems(1)
  questions: PolicyQuestionResult[];
  ...Record<never>;
}
