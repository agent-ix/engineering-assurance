---
id: FR-101
title: "Obtain the GitHub-instance trusted root through TUF at run time"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-081"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/NFR-010"
    type: "references"
---

# FR-101: Obtain the GitHub-instance trusted root through TUF at run time

## Description

Tracked by Linear EA-252. GitHub replaces the certificate and timestamp authorities of its private Sigstore instance
about twice a year, so a root compiled into the binary stops accepting new signatures. A command that verifies a
GitHub-instance signature therefore obtains the trusted root from GitHub's TUF repository through the delegated stack
([NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md)) when it first needs it.

Trust starts from the TUF root compiled into `sigstore-trust-root`. The verification needs HTTPS to
`tuf-repo.github.com`, and there is no offline mode. The root that GitHub publishes at the time of the run decides which
authorities, and which validity windows, apply: the result for an old receipt depends on it and not on the binary
alone.

This requirement covers the GitHub instance only. The compiled-in production (public-good) root stays in use, including
the transparency-log time of [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md) and
[FR-040](./FR-040-gitsign-sigstore-keyless-commit-and-tag-verification.md). Commands that take the caller's trusted-root
file are not covered. The separate `offline-verify` command of
[FR-114](./FR-114-portable-offline-verifier.md) requires a receiver-supplied
local root and SHALL NOT call this TUF provider.

## Behavior

- The host SHALL fetch the GitHub-instance trusted root through TUF from `tuf-repo.github.com`, starting from the TUF
  root compiled into the delegated stack.
- The host SHALL NOT read or write a TUF cache on disk.
- The host SHALL fetch the root at most once in one process, and only when a verification needs it.
- The host SHALL end the whole fetch after 30 seconds.
- When the fetch fails, the metadata is expired or the fetched root cannot build a verifier, the command SHALL fail
  closed: no compiled-in or cached GitHub root, no retry and no override is used.
- The failed command SHALL report `github_trust_root_unavailable` and write the cause to standard error. As exceptions,
  `receipt-verify` reports `unverifiable` with `trust_root_unreadable`
  ([FR-078](./FR-078-receipt-verify.md)), and `execution-observation-verify` reports `refused` with the reason
  `github_trust_root_unavailable` ([FR-092](./FR-092-execution-observation-verify.md)).
- A tag receipt verifier ([FR-081](./FR-081-tag-receipt-on-approval-and-release-tag-push.md)) SHALL fetch the GitHub
  root only for a receipt line that the production root does not verify. This includes such a line in a public
  repository.
- When that fetch fails, the command SHALL fail with `github_trust_root_unavailable` in place of reporting the line as
  an invalid receipt.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-101-AC-1 | A GitHub-instance verifier is built from the root that the supplied source returns, and a production verifier is built without calling the source. | Test |
| FR-101-AC-2 | The fetch configuration names `tuf-repo.github.com` and has the disk cache disabled. | Test |
| FR-101-AC-3 | A fetch that fails, and one that does not finish within the time limit, yield `github_trust_root_unavailable` with the cause, also when called from inside an asynchronous runtime. | Test |
| FR-101-AC-4 | With the source failing, `release-roles`, `receipt-missing` tag findings and `approval-trail` report `github_trust_root_unavailable`, and `execution-observation-verify` reports it as its refusal reason; none reports a policy, request or signature failure. | Test |
| FR-101-AC-5 | A tag receipt line that the production root verifies calls the GitHub source zero times, and repeated lines that need it call the source once. | Test |
| FR-101-AC-6 | Each command that can use the GitHub instance maps the failure to the code this requirement names. | Inspection |
| FR-101-AC-7 | The live repository yields a root with a certificate authority and a timestamp authority valid at the time of the run. | Test (live, ignored by default) |
| FR-101-AC-8 | With the root unobtainable, `receipt-verify` reports `trust_root_unreadable`, and `receipt-note` storing over an existing note reports `github_trust_root_unavailable` and not a note conflict. | Test |
| FR-101-AC-9 | For a history without receipt notes `receipt-missing` loads no verification setup; for a history with notes it loads the setup once, and an unobtainable root ends the command with `github_trust_root_unavailable`. | Test |

## Dependencies

- **Upstream**: [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md), [NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md).
