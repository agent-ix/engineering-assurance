---
id: FR-079
title: "Admit the organization's attestation schema prefix in the content-rights URL check"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-058"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-072"
    type: "references"
---

# FR-079: Admit the organization's attestation schema prefix in the content-rights URL check

## Description

Tracked by Linear EA-97 and EA-98. The predicate types of [FR-058](./FR-058-approval-statement-and-predicate.md) and [FR-072](./FR-072-change-record-predicate.md) are URIs under the organization's own schema host. The content-rights check rejects an external URL that is not on its allowlist, so a literal predicate type cannot be written in code, tests or documents until the check admits it. Once it does, the code and tests write the literal approval and change-record predicate URIs in place of the spelled-out form this specification uses. Admitting the prefix adds no hosting requirement: the URIs remain identity strings.

## Behavior

- The content-rights check SHALL admit a URL whose scheme is `https`, whose host is exactly `schemas.agent-ix.ai` and whose path begins with `/attestation/`, in every file kind it scans.
- The content-rights check SHALL reject a URL on a different host that contains the admitted text.
- The content-rights check SHALL reject a URL with the same host and a path outside `/attestation/`.
- The content-rights check SHALL reject a URL with the same host over a scheme other than `https`.
- The content-rights check SHALL read a URL scheme without regard to letter case.
- The content-rights check SHALL reject, in Rust, workflow and shell files, a URL written as a split scheme, a scheme placeholder or an escaped scheme or slash.
- The content-rights check SHALL admit the third-party identifier URIs of `src/identifiers.rs`, the GitHub origin, the package registry origin and the JSON Schema dialects by exact value in Rust sources under `src` and `tests` and in workflow files.
- The content-rights check SHALL admit in Rust sources under `src` and `tests` a URL whose host is `example.com` or `example.org`, a subdomain of either, or a name ending `.invalid`, `.test` or `.example`.
- The content-rights check SHALL admit in Rust sources under `src` and `tests` a URL on a fictional GitHub repository, or into one of the public first-party repositories `agent-plugins`, `engineering-assurance`, `ix-cli-kit`, `ix-trace-rs`, `qa-corpus` and `quoin`, matched by exact repository URL ending at the end of the URL or at `/`, `?` or `#`.
- The content-rights check SHALL apply the same Rust source identifier and fixture URL rules to the exact paths `client-evidence-service/src/cloud_objects.rs`, `client-evidence-service/src/destination.rs`, `client-evidence-service/src/identity.rs`, `client-evidence-service/src/private_store.rs` and `client-evidence-service/src/view.rs`.
- The content-rights check SHALL exempt `src/content_rights.rs`, `tests/content_rights_parity.rs` and `tests/content_rights_tree_cli.rs`, which hold refused addresses as split literals, from the disguised-spelling rule only.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-079-AC-1 | The two literal predicate URIs pass the check in a Markdown file and in a Rust source file. | Test |
| FR-079-AC-2 | A lookalike host (the admitted host as a subdomain of another domain, or followed by a credential separator) is rejected with the unapproved external URL finding. | Test |
| FR-079-AC-3 | The same host with the path `/other/` and with the `http` scheme is rejected. | Test |
| FR-079-AC-4 | The full tree check passes on a tree that contains the literal URIs. | Test |
| FR-079-AC-5 | Each disguised spelling of a URL in a Rust, workflow or shell file yields the unapproved external URL finding. | Test |
| FR-079-AC-6 | An identifier URI passes by exact value in a source and a workflow file, including the five exact client evidence service Rust source paths. It is refused in a Markdown file or another nested source path; a URL that only resembles an admitted one is refused. | Test |
| FR-079-AC-7 | In a Rust source, including the five exact client evidence service Rust source paths, a URL into a public first-party repository or on a reserved example host passes; another first-party repository, a name that only ends with a reserved domain, a reserved name given as user information, an uppercase-scheme third-party URL and a reserved example host URL in another nested source path are refused, in the three exempt files as elsewhere. | Test |

## Dependencies

- **Upstream**: [FR-058](./FR-058-approval-statement-and-predicate.md), [FR-072](./FR-072-change-record-predicate.md).
