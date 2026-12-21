---
id: FR-106
title: "Retain production deployment and periodic access review control evidence"
type: FR
relationships:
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

## Behavior

- `controls-deploy` SHALL accept a closed request containing the event, inventory and governance inputs, extract the event facts, and emit a closed private evidence document with those facts and the per-change results. It SHALL refuse unsupported events, incomplete or contradictory required facts, or a deployment whose release cannot be matched. For each change it SHALL report missing approvers, unresolved or non-person actors, unauthorized actors, and overlapping resolved principals between any two of the three duties. Aliases linked to the same principal SHALL count as the same person. The evidence SHALL retain all exception reasons for a failed check. The command SHALL refuse a deployment with no changes as an incomplete inventory.
- `controls-access-review` SHALL validate the closed review and governance inputs, require the named system owner to be a person authorized at the review time, require all three inventories and ordered review dates, and reject duplicate access entries and invalid removal facts. It SHALL emit the review as canonical JSON, its SHA-256 digest, and the FR-041 approval tag message binding its id and digest to the meaning `Access review confirmed`. The review remains unsigned until that exact document is signed by its owner. A subsequent review can reference the earlier review id. When an earlier review is supplied, the command SHALL require every outstanding removal to carry forward as open or completed with a completion time no earlier than that review.
- `controls-access-review-verify` SHALL revalidate the review against the supplied governance, recompute its canonical digest, and invoke FR-041 using the caller's repository, signed tag and trust input. It SHALL return `verified` only when the approval is valid, the signer principal equals the review's system owner, the meaning matches, and the FR-041 reported signing time is at or after the review time and the owner's role is active at that time. It SHALL retain the approval verification result, including the immutable tag object id and trust evidence, and return `unverified` otherwise.
- The separate `engineering-assurance-production-controls` executable SHALL expose the three commands, accepting a request document or standard input and writing the evidence result to standard output for retention in the caller's private evidence repository. The caller controls retention and review scheduling. These are private documents and are never sent to the public record log.
- The service SHALL obtain the FR-041 result by invoking `approval-verify` from an operator-selected absolute path to a trusted Engineering Assurance executable from the same package version. The review request SHALL NOT select the executable or supply a precomputed approval result. If the verifier cannot run, fails, produces malformed or oversized output, or reports a different producer version, the service SHALL refuse verification. No new cryptography or signing service is introduced.

## Acceptance Criteria

| ID | Criteria | Verification |
|---|---|---|
| FR-106-AC-1 | A successful production event matched by repository, release tag and commit yields evidence naming the source event, release, system, environment, time and deployed-by identity. An unsuccessful or non-production event or mismatched release is refused. | Test |
| FR-106-AC-2 | A change whose deployer resolves to its author, even through a different account, is flagged. The same holds for each overlapping pair of duties. Distinct authorized people satisfy the check. | Test |
| FR-106-AC-3 | Missing approvers, unknown or non-person principals, wrong roles, wrong scope and expired assignments are flagged. An ambiguous account mapping is refused. | Test |
| FR-106-AC-4 | A review for a system with explicit code, production and data inventories, ordered dates and an authorized owner yields canonical bytes, a digest and tag message. Missing area, duplicate access, invalid dates, and unauthorized owner are refused. | Test |
| FR-106-AC-5 | Open and completed removals remain in the review, with completion time and evidence required for completed removals. The successor of a supplied review cannot omit an outstanding removal or report its completion before the preceding review. | Test |
| FR-106-AC-6 | A real signed tag binding the review's id, digest and meaning verifies for its authorized owner. Changed review bytes, another signer, wrong meaning or an unsigned tag do not verify. | Test |
| FR-106-AC-7 | The CLI reads closed requests and emits private evidence for both successful and failed control checks, with input errors distinct from failed checks. | Test |
| FR-106-AC-8 | The independent executable verifies a review through a real explicitly selected FR-041 executable. A missing verifier, a relative verifier path or a request-supplied precomputed approval result is refused. | Test |

## Constraints

| ID | Constraint | Type | Validation |
|---|---|---|---|
| FR-106-CON-1 | The commands SHALL keep governance, account and access evidence private and delegate signature verification to FR-041. | Design | Inspection |

## Dependencies

- **Upstream**: [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md), [FR-061](./FR-061-role-policy-and-distinct-individuals.md) and the governance role assignment declarations.
- **Downstream**: private control evidence retention and period reporting.
