---
id: NFR-004
title: "Do not introduce a parallel assurance framework"
type: NFR
relationships:
  - target: "ix://agent-ix/engineering-assurance/StR-002"
    type: "constrains"
---

# NFR-004: Do not introduce a parallel assurance framework

## Statement

The verification-semantics modules SHALL remain a definition, mapping,
validation, and projection boundary. Producer execution SHALL occur only
through the request-bound [FR-019](../functional/FR-019-bounded-producer-execution.md)
Rust module, which SHALL NOT scrape arbitrary stdout for verdicts, persist
evidence, define a second generic envelope or manifest, or infer a human
decision.

## Scope

The constraint applies to schemas, mapping code, projections, compatibility
fixtures, packaging, CLI integrations, and reports introduced by issue #5.

## Measurement and Evaluation

| Metric | Target | Threshold | Method |
| --- | --- | --- | --- |
| Duplicate authoritative record families | 0 | 0 | architecture-conformance |
| Producer execution paths outside the FR-019 module | 0 | 0 | architecture-conformance |
| Generic stdout verdict scraping paths | 0 | 0 | architecture-conformance |

## Rationale

The shared migration succeeds only if repositories reuse Quire, Quoin, and
ix-flow instead of replacing eight local frameworks with a ninth one.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| NFR-004-AC-1 | The issue #5 package adds no duplicate authoritative record family. | Test |
| NFR-004-AC-2 | Producer execution exists only in the bounded FR-019 module, and the package contains no generic stdout verdict scraper, evidence persistence, or automatic human decision path. | Test |

## Verification

Inspect the ownership registry, schema titles and record discriminators, and
the complete package dependency/call surface. The source scan of
`tests/sbom_start_points.rs` finds a verdict word searched for in a text, and
process output compared or matched with one; output bound to another name is
left to the inspection.

## Dependencies

FR-008, FR-009, and FR-019 define the constrained implementation
boundary.
