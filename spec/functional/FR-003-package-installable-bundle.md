---
id: FR-003
title: "Package the canonical onboarding bundle"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/US-002"
    type: "implements"
  - target: "ix://agent-ix/engineering-assurance/FR-002"
    type: "depends_on"
---

# FR-003: Package the canonical onboarding bundle

## Description

When a Python wheel or npm archive is built, the package SHALL include the
canonical onboarding bundle and supported discovery manifests alongside the
existing engineering-assurance module root.

## Inputs

- Repository-owned Python and npm package definitions.
- Canonical skill, workflow, manifest, schema, template, license, and install
  documentation files.

## Outputs

- Audited private Python wheel.
- Audited private npm archive.
- Separate local-source and repository-source installation instructions.

## Behavior

- The package audit SHALL compare every emitted member with an explicit
  repository-owned allowlist.
- A local-source installation SHALL preserve canonical discovery paths.
- A repository-source installation SHALL preserve canonical discovery paths.
- Installation documentation SHALL distinguish module installation from agent-
  plugin installation and SHALL give separate local-source and repository-source
  procedures for each applicable surface.
- The installed module root SHALL continue to expose `manifest.yaml`, `schemas/`,
  and `templates/` at the paths consumed by Quire.
- The module manifest, the npm package and every agent-plugin manifest SHALL state
  the release version of the crate. A person or a tool that reads the version of an
  installed module can then tell which release it came from.
- The module manifest SHALL export each of its artifact types
  (`AssuranceProfile`, `MeasurementPlan`, `ArchitectureDescription`,
  `ComponentAssuranceContract`, `AssuranceArgument`, `Release`) through its semantic
  contract. Each artifact type SHALL have exactly one schema file, a JSON
  Schema 2020-12 document, named by both its `frontmatter_schema_ref` and its
  `data_schema`. No second copy of a schema SHALL exist.
- The exported schema of an artifact type describes that type's frontmatter
  only; body sections remain the type's `body_extraction`. The consumer applies
  a `data_schema` to the declaration record of an archetype named by a
  document's `object:` key, not to a `type:`-backed document, so the export
  pins the frontmatter contract for typed consumers and does not describe an
  extracted record.
- Every constraint of these schemas SHALL be a keyword a default-options
  2020-12 consumer asserts. A date-time field SHALL carry both `format:
  date-time` and one documented `pattern`, and the pattern alone SHALL be as
  strict as the `format` check the original draft-07 schema received from the
  consumer: month-aware day ranges with the Gregorian leap-year rule, seconds
  00 to 59 only, a `T`, `t` or space separator, `Z`, `z` or a numeric offset of
  at most 23:59, and at least one fraction digit when a fraction is present.
  `format` stays so that a validator that asserts it also checks the value.
- If either package contains an unallowlisted member, then the package audit SHALL
  fail.
- If a packaged manifest or link resolves outside its installed bundle, then the
  package audit SHALL fail.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-003-AC-1 | The wheel member set contains the existing module root plus the canonical skill, workflows, supported manifests, and installation documentation. | Test |
| FR-003-AC-2 | The npm archive member set contains the existing module root plus the canonical skill, workflows, supported manifests, and installation documentation. | Test |
| FR-003-AC-3 | Local-source installation resolves module and onboarding discovery from the installed tree. | Test |
| FR-003-AC-4 | Repository-source installation resolves module and onboarding discovery from the installed tree. | Test |
| FR-003-AC-5 | An unexpected or missing package member, or any installed manifest/link that escapes its bundle, fails the package audit. | Test |
| FR-003-AC-6 | Install documentation separates module installation from agent-plugin installation and presents local-source and repository-source procedures in distinct sections. | Test |
| FR-003-AC-7 | Every name in `semantic.exports` is a declared type with a `data_schema`; every exported schema declares 2020-12; each artifact type's `data_schema` is the same file as its `frontmatter_schema_ref`; the artifact schemas use no draft-07 form; and every `format` at any depth is `date-time` and carries the documented pattern. | Test |
| FR-003-AC-8 | Each artifact schema is a valid schema that accepts its template; and the `review_by` pattern alone gives the verdicts the consumer gave the original `format` check on 40 measured values, and agrees with a format-asserting validator on every calendar day of 1900, 2000, 2023, 2024, 2100 and other boundary years, offsets, fractions, separators and case variants. The two differences from that validator are documented: a leap second (refused, as the consumer refused it) and a space separator (accepted, as the consumer accepted it). | Test |
| FR-003-AC-9 | `engineering_assurance/manifest.yaml`, `package.json`, `setup.cfg` and the plugin manifests of Claude Code, Codex and GitHub Copilot state the version of `Cargo.toml`; a file that stays behind is reported by its path. | Test |

## Dependencies

- **Upstream**: [FR-002](./FR-002-canonical-discovery-bundle.md).
- **Downstream**: Quire consumes the installed module root without a new path
  convention.
