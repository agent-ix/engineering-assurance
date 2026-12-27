---
id: FR-106
title: "Retain production deployment and periodic access review control evidence"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-041"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-061"
    type: "references"
---

# FR-106: Retain production deployment and periodic access review control evidence

## Description

Engineering Assurance SHALL provide private evidence records linking actual production deployments to releases and identifying segregation of duties exceptions for each released change. It SHALL provide periodic system-owner access review records that can be signed and verified using the existing FR-041 signed-record binding.

## Inputs and trust boundary

- A successful GitHub `deployment_status` event from the deployment system, with stable deployment and status identifiers, repository, release ref and commit, environment, event time, and the deployment creator's stable account identity and account classification. The caller is responsible for authenticated delivery of the event and for configuring which environments count as production.
- The release inventory from the caller's verified release evidence: repository, tag, full commit id, and the complete list of changes with their source author and verified approver identities, source references and times. The caller MUST obtain these from the change and approval sources. A deployment is joined to that inventory only by exact repository, tag and commit, and production environment. The command claims no verification of the upstream inventory or event transport.
- A caller-resolved governance snapshot from validated governance declarations, with stable principal references, kinds and source-account bindings, `assigned_principal`, `assigned_role`, `applies_to_scope` and validity intervals from role assignments. The caller declares which role references represent the author, approver, deployer and system owner, and the applicable system and governance scope. A binding of one source account to multiple principals is invalid. Only a person with the applicable role assignment at the source event time satisfies a duty. Roles are data supplied by the governance consumer.
- An access review document naming its record id, system, review period, review instant, next due date, owner principal, and an explicit inventory of access to code, production and data. Each area has a list of principal references, access descriptions and decisions to retain, remove (open), or remove (completed); completed removals name the removal time and evidence reference. Empty lists explicitly confirm no access for an area.
- For a subsequent review, the caller retrieves the exact immutable retained predecessor and verifies its owner signature and identity before supplying it as `previous`. The service compares the supplied predecessor document to the current review and enforces removal continuity. It cannot establish the predecessor's authenticity from its record id alone. A `verified` result authenticates the current review, subject to the supplied trust inputs; it makes no independent assertion about the supplied history.

## Wire contract

The service SHALL reject unknown fields in its closed request objects. The types below define the members of each JSON object; every member is required unless marked `?` (omissible or null). Strings carry the references and source values described in Inputs. `Time` is an RFC 3339 timestamp, `Ref` a governance `ix://` reference, `Commit` a full lowercase SHA-1 or SHA-256 Git object id, and `Digest` is `sha256:` plus 64 lowercase hexadecimal digits. `Array<T>` contains values of type `T`; `Bool` is a JSON boolean. Protocol fields take exactly the stated string.

| Object | Members |
|---|---|
| Account | `source`, `id`: string |
| Actor | `account`: Account; `account_type`: one of `human`, `bot_or_app`, `unknown`, `unavailable`; `source_reference`: string; `at`: Time |
| Change | `id`: string; `author`: Actor; `approvers`: `Array<Actor>` |
| Release | `repository`, `tag`, `evidence`: string; `commit`: Commit; `changes`: `Array<Change>` |
| Roles | `author`, `approver`, `deployer`, `system_owner`: Ref |
| Principal | `id`: Ref; `kind`: one of `person`, `agent`, `service`, `unknown`; `accounts`: `Array<Account>` |
| Assignment | `id`, `assigned_principal`, `assigned_role`, `applies_to_scope`: Ref; `start`: Time; `end?`: Time |
| Governance | `source`: string; `system`, `scope`: Ref; `roles`: Roles; `principals`: `Array<Principal>`; `assignments`: `Array<Assignment>` |
| Decision | `decision`: one of `retain`, `remove_open`, `remove_completed`; for `remove_completed` only also `removed_at`: Time and `evidence`: string |
| Access entry | `principal`: Ref; `permission`, `description`: string; `decision`: Decision |
| Access | `code`, `production`, `data`: `Array<Access entry>` |
| Review | `protocol`: `engineering-assurance.access-review/v1`; `id`: string; `system`, `owner`: Ref; `period_start`, `period_end`, `reviewed_at`, `next_due_at`: Time; `previous_review_id?`: string; `access`: Access |
| Review input | `governance`: Governance; `review`: Review; `previous?`: Review |

| Command | Request members |
|---|---|
| `controls-deploy` | `protocol`: `engineering-assurance.controls-deploy-request/v1`; `event`: native JSON event; `production_environments`: `Array<string>`; `release`: Release; `governance`: Governance |
| `controls-access-review` | `protocol`: `engineering-assurance.controls-access-review-request/v1`; `input`: Review input |
| `controls-access-review-verify` | `protocol`: `engineering-assurance.controls-access-review-verify-request/v1`; `input`: Review input; `repository`, `tag`, `allowed_signers`: string; `gitsign?`: the FR-041 `gitsign` object; `identity_registry?`: string |

`event` is the one extension boundary owned by the deployment provider. The service reads the native object's `repository.full_name`, `deployment.id`, `deployment.ref`, `deployment.sha`, `deployment.environment`, `deployment.created_at`, `deployment.creator.id`, `deployment.creator.type`, `deployment_status.id`, `deployment_status.state`, `deployment_status.environment` and `deployment_status.created_at`. Event and creator ids are JSON integers from 1 through 9007199254740991. Other native fields are ignored. The provider type `User` denotes `human`, `Bot` denotes `bot_or_app`, and other non-empty values denote `unknown`. The deployment creator's account source is `github`, with the numeric account id rendered as a decimal string. The two environment fields must agree and be in `production_environments`.

The following result objects SHALL be emitted as RFC 8785 canonical JSON with a final newline. Optional members of the retained input projections (`end`, `previous_review_id`, `previous`) are serialized as null when absent. In result-only `Finding` objects, optional members are omitted when absent.

| Object | Members |
|---|---|
| Deployment | `repository`, `tag`, `environment`: string; `deployment_id`, `status_id`: integer; `commit`: Commit; `deployer`: Actor; `completed_at`: Time |
| Finding | `reason`: one of `missing_approval`, `unknown_principal`, `non_person`, `unauthorized`, `overlapping_duties`; `duty`: one of `author`, `approver`, `deployer`; `other_duty?`: the same duty enumeration; `principal?`: Ref; `account?`: Account |
| Change result | `id`: string; `satisfied`: Bool; `findings`: `Array<Finding>` |

| Command | Result members |
|---|---|
| `controls-deploy` | `protocol`: `engineering-assurance.production-deployment/v1`; `deployment`: Deployment; `release`: Release; `governance`: Governance; `satisfied`: Bool; `changes`: `Array<Change result>` |
| `controls-access-review` | `protocol`: `engineering-assurance.access-review-prepared/v1`; `review`: Review; `governance`: Governance; `previous`: Review or null; `digest`: Digest of RFC 8785 bytes of the complete `review` object; `tag_message`: string |
| `controls-access-review-verify` | `protocol`: `engineering-assurance.access-review-verification/v1`; `status`: `verified` or `unverified`; `review`: Review; `review_digest`: Digest; `governance`: Governance; `previous`: Review or null; `approval`: the complete delegated FR-041 result document |

A result with `satisfied` false or `status` `unverified` SHALL exit 0, preserving failed control evidence. A refused request or unavailable/invalid verifier SHALL exit 2 with one error object `protocol` = `engineering-assurance.error/v1`, an exact command name in `capability`, a stable `code`, and a human-readable `message`. Codes are `controls_request_invalid`, `controls_governance_invalid`, `controls_event_invalid`, `controls_release_invalid`, `controls_review_invalid`, `controls_owner_unauthorized`, `controls_approval_unavailable` and `controls_encoding_failed`. Ordinary CLI argument parsing failures exit 2 before request evaluation; a stdout write error exits 2. Request and result text remain private.

## Behavior

- `controls-deploy` SHALL accept a closed request containing the event, inventory and governance inputs, extract the event facts, and emit a closed private evidence document with those facts and the per-change results. It SHALL refuse unsupported events, incomplete or contradictory required facts, or a deployment whose release cannot be matched. For each change it SHALL report missing approvers, unresolved or non-person actors, unauthorized actors, and overlapping resolved principals between any two of the three duties. Aliases linked to the same principal SHALL count as the same person. The evidence SHALL retain all exception reasons for a failed check. The command SHALL refuse a deployment with no changes as an incomplete inventory.
- `controls-access-review` SHALL validate the closed review and governance inputs, require the named system owner to be a person authorized at the review time, require all three inventories and ordered review dates, and reject duplicate access entries and invalid removal facts. It SHALL emit the review as canonical JSON, its SHA-256 digest, and the FR-041 approval tag message binding its id and digest to the meaning `Access review confirmed`. The review remains unsigned until that exact document is signed by its owner. A subsequent review can reference the earlier review id. When an earlier review is supplied, the command SHALL require every outstanding removal to carry forward as open or completed with a completion time no earlier than that review.
- `controls-access-review-verify` SHALL revalidate the review against the supplied governance, recompute its canonical digest, and invoke FR-041 using the caller's repository, signed tag and trust input. It SHALL compare the result's bare tag to the requested tag after removing a single leading `refs/tags/`, as FR-041 does. The command SHALL return `verified` only when the approval is valid, the signer principal equals the review's system owner, the meaning matches, and the FR-041 reported signing time is at or after the review time and the owner's role is active at that time. It SHALL retain the approval verification result, including the immutable tag object id and trust evidence, and return `unverified` for a valid FR-041 result that fails these control checks.
- The separate `engineering-assurance-production-controls` executable SHALL expose the three commands, accepting a request document or standard input and writing the evidence result to standard output for retention in the caller's private evidence repository. The caller controls retention and review scheduling. These are private documents and are never sent to the public record log.
- The service SHALL obtain the FR-041 result by invoking `approval-verify` from an operator-selected absolute path to a trusted Engineering Assurance executable from the same package version. The review request SHALL NOT select the executable or supply a precomputed approval result. If the verifier cannot run, fails, produces malformed or oversized output, or reports a different producer version, the service SHALL refuse verification. The service SHALL validate the delegated result's protocol, known status, producer provenance, signature verdict, record and tag echoes and trust input echoes. An `approved` result requires both record bindings to match, a mapped `signed_valid` signer matching its approver, matching signature and approval meaning, signature grading evidence, and the FR-041 signing and trusted-time forms. No new cryptography or signing service is introduced.
- When running on Linux, the service SHALL delegate verification through the FR-019 `ProducerExecutor` with the `process-group-v1` containment profile and `approval-verify --inherit-process-group --request -`. The service SHALL supply the exact request as retained private stdin and never as a command-line argument. The service SHALL bound each invocation to 120 seconds, 8 MiB each of input, stdout and stderr, and at most 64 observed descendants. The FR-019 executor SHALL own process cleanup and admit only a normal exit 0 to the service's typed FR-041 response adapter. An unsupported containment profile, timeout, containment breach or other incomplete/invalid execution SHALL yield `controls_approval_unavailable` with exit 2. Only a completed typed observation enters the review result.
- Each release SHALL provide the controls executable beside the main program for the same five systems, as `engineering-assurance-production-controls` (Linux x86-64), `engineering-assurance-production-controls-linux-arm64`, `engineering-assurance-production-controls-macos-arm64`, `engineering-assurance-production-controls-macos-x86_64` and `engineering-assurance-production-controls-windows-x86_64.exe`. It has the provenance of the main program: the manual native release workflow builds both in the same job from the same commit, this one in release mode with its own lockfile. The packaging step SHALL give the programs their release names and write one `SHA256SUMS` line for each of them, and SHALL fail, naming the file, when one is missing. It SHALL NOT create or change a release.

## Acceptance Criteria

| ID | Criteria | Verification |
|---|---|---|
| FR-106-AC-1 | A successful production event matched by repository, release tag and commit yields evidence naming the source event, release, system, environment, time and deployed-by identity. An unsuccessful or non-production event or mismatched release is refused. | Test |
| FR-106-AC-2 | A change whose deployer resolves to its author, even through a different account, is flagged. The same holds for each overlapping pair of duties. Distinct authorized people satisfy the check. | Test |
| FR-106-AC-3 | Missing approvers, unknown or non-person principals, wrong roles, wrong scope and expired assignments are flagged. An ambiguous account mapping is refused. | Test |
| FR-106-AC-4 | A review for a system with explicit code, production and data inventories, ordered dates and an authorized owner yields canonical bytes, a digest and tag message. Missing area, duplicate access, invalid dates, and unauthorized owner are refused. | Test |
| FR-106-AC-5 | Open and completed removals remain in the review, with completion time and evidence required for completed removals. The successor of a supplied review cannot omit an outstanding removal or report its completion before the preceding review. | Test |
| FR-106-AC-6 | A real signed tag binding the review's id, digest and meaning verifies for its authorized owner using either the bare tag or its `refs/tags/` ref, with the same resolved object id. Changed review bytes, another signer, wrong meaning or an unsigned tag do not verify. | Test |
| FR-106-AC-7 | The CLI reads closed requests and emits private evidence for both successful and failed control checks, with input errors distinct from failed checks. | Test |
| FR-106-AC-8 | The independent executable verifies a review through a real explicitly selected FR-041 executable with the FR-019 inherited process group and retained stdin. A missing verifier, a relative verifier path, a nonterminating verifier exceeding the execution deadline, a request-supplied precomputed approval result, a result with an unknown status, or a malformed or inconsistent result with absent or invalid producer provenance, signature, record binding, or trust evidence is refused. | Test |
| FR-106-AC-9 | The native release workflow builds the controls executable with its own lockfile in the job that builds the main program on each of the five systems, and hands both to the packaging step. That step writes the ten programs under their release names with a `SHA256SUMS` line that matches each, and refuses a set without one of them, naming it. | Test |

## Constraints

| ID | Constraint | Type | Validation |
|---|---|---|---|
| FR-106-CON-1 | The commands SHALL keep governance, account and access evidence private and delegate signature verification to FR-041. | Design | Inspection |

## Dependencies

- **Upstream**: [FR-019](./FR-019-bounded-producer-execution.md), [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md), [FR-061](./FR-061-role-policy-and-distinct-individuals.md) and the governance role assignment declarations.
- **Downstream**: private control evidence retention and [FR-110 control-period reporting](./FR-110-control-period-report.md).
