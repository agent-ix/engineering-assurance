---
id: NFR-005
title: "Enforce Rust containment and test traceability"
type: NFR
relationships:
  - target: "ix://agent-ix/engineering-assurance/StR-003"
    type: "constrains"
---

# NFR-005: Enforce Rust containment and test traceability

## Statement

Engineering Assurance first-party production and qualification semantics SHALL
be implemented, tested, and locally qualified in Rust.

## Scope

This constraint covers libraries, CLIs, generators, validators,
canonicalization, result adapters, workflow and evaluation assertions, fixture
and package audits, and rights checks. Declarative host configuration and inert
foreign-language fixture samples are not semantic implementations.

## Measurement and Evaluation

| Metric | Target | Threshold | Method |
| --- | --- | --- | --- |
| Unsafe Rust blocks | 0 | 0 | compile-time-check |

## Rationale

The port must cover actual executable paths, while test traces use the exact
macro form Quire recognizes.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| NFR-005-AC-2 | The parsed source audit, under the attribute grammar, flags a test with no bare `#[trace(...)]` attribute or no `*-AC-N` literal, and a missing, aliased, path-qualified or malformed marker. | Analysis |

NFR-005-AC-3, NFR-005-AC-4 and NFR-005-AC-5 are withdrawn. Their rows and the unapproved-path metric are removed;
the identifiers are not reused.

## Verification

Run the repository's formatting, Clippy, build, test,
documentation, dependency-policy, package, and rights checks
locally. Inspect Rust syntax with the Rust-owned pure source-audit boundary, and
inspect first-party executable and host-dispatch paths against ADR-002. The
source audit refuses a non-UTF-8, syntactically invalid, or greater-than-
2,097,152-byte individual source before analysis. Its alias resolution is
lexical and per document; it does not replace compiler or whole-program gates.

## Dependencies

FR-014 through FR-018 define the port scope constrained by this requirement.
`ix-trace-rs` is a compile-time procedural macro for trace and implements markers; the pinned attributes expand each annotated item unchanged, adding no runtime code, and its license and source disposition remain part of the package audit.
