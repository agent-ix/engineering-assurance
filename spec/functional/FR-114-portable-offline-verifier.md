---
id: FR-114
title: "Verify release and assurance evidence offline in one client binary"
type: FR
relationships:
  - {target: 'ix://agent-ix/engineering-assurance/FR-027', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-036', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-037', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-040', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-041', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-047', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-067', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-068', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-078', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-099', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-103', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/NFR-010', type: references}
  - {target: 'ix://agent-ix/signet/FR-020', type: references}
---

# FR-114: Verify release and assurance evidence offline in one client binary

## Description

The `offline-verify` command SHALL let a person who received release or assurance
evidence check it on their own machine and file a plain report of the result. It
checks approval tags, Signet responses, receipts, release attestations and sealed
assurance packages. It is one executable on macOS arm64, macOS x86-64, Windows x86-64,
Linux x86-64 and Linux arm64, starts no other program and makes no network request.

The command reuses the domain decisions of the online commands. It replaces only the
parts that need Git, OpenSSH, gitsign, the GitHub CLI or a network with in-process
readers and with trust inputs the receiver supplies. The online commands keep their
own contracts.

## Inputs

- `--request`: one JSON document, protocol `portable-evidence-check/v1`, or `-` to read
  it from standard input, with 1 to 32 `checks`. Each check has a unique `id`, a `route`, the
  absolute local path of the `artifact`, and the `trust` inputs of that route. The
  request schema is generated from `typespec/offline-evidence.tsp`.
- `--report`: optional path of a plain-text report.

| Route | `artifact` | `trust` |
| --- | --- | --- |
| `approval-tag` | Git repository | tag name, record id and digest, allowed-signers file, optional revoked-keys file, and for gitsign the expected identity and issuer, an identity registry file and a Sigstore trusted root |
| `signed-response` | Signet response file | Signet verifier policy directory, optional policy file, expected purpose, audience, subject, principal, and evaluation time |
| `receipt` | Git repository | repository name, commit, merged pull request, Sigstore trusted root, receipt and approval signer identities, role policy file, and the approval statements with their bundles |
| `release-attestation` | Git repository | tag and record path with the `approval-tag` signer inputs, repository name and base branch, Sigstore trusted root, signer identity, sink configuration file, artifact files, the four signed statements, and a `receipt` input when approvals are retained |
| `signed-package` | package directory | the FR-099 verify payload |

## Outputs

- One JSON line, protocol `portable-evidence-result/v1`, with one slot per check in
  request order. A slot holds the domain result of the route, or a refusal code when the
  route could not reach one. There is no overall verdict field.
- The report names the tool version and the UTC time of the checks once, and states that
  it records verification results and makes no decision. It lists the same slots in the
  same order with each status, reason or refusal code, and what was checked: the artifact
  path; the tag, record id, record digest, repository and commit, or the expected response
  or package values, that the route has; and the path of each file the `trust` inputs name
  with the SHA-256 it had when the check started. It says once that each file digest was
  taken just before its check began. A file that cannot be read is listed as `unavailable`.
  Below a slot's status and reasons the report states what its route's verdict rests on, as
  [Report lines](#report-lines) defines.
- Exit status 0 when every check completed with the positive status of its route; 1 when
  any check is negative, incomplete or refused; 2 when the request is rejected or the
  report cannot be written.

| Route | Positive status |
| --- | --- |
| `approval-tag` | `approved` |
| `signed-response` | grade `approved` with the request window open |
| `receipt` | `verified` |
| `release-attestation` | `verified` |
| `signed-package` | `current` is `satisfied` |

## Report lines

A status alone does not say who approved, what they wrote or when. The report states it
below the status. It shows a meaning as written and gives it no semantics
([FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md)): a person reads
it.

For each approval a check established, the report states, in this order:

- where the approval is: a signed tag, or an approval statement;
- the approver, and for a statement also the approver's name and role;
- every meaning, one line each, in the order written;
- the claimed time with its source, or that there is none and why;
- the trusted time with its source, or that there is none and that the claimed time is
  not attested;
- for a signed tag, what was checked about revocation of the signing key.

| Route | What the report states below the status |
| --- | --- |
| `approval-tag` | the approval of the tag, when the status is `approved` |
| `receipt` | the approval of each approval statement, when the status is `verified` or `verified_failed` |
| `release-attestation` | the approval of the release tag, when that tag is `approved`, and, when the approvals are retained and the status is `verified`, the approval of each statement of the receipt |
| `signed-response` | when the grade is `approved`: that the response states no signing time, that its window is judged at the evaluation time of the request, each member of the signed purpose with the issue and expiry times the request inside the response states, and that revocation was not checked |
| `signed-package` | nothing: a package signature is not a human approval ([FR-099](./FR-099-assurance-package-operations.md)) |

The report also states the signed test results behind a `verified` or `verified_failed`
verdict. For a receipt these are the results of its newest receipts
([FR-078](./FR-078-receipt-verify.md)): `PASSED` when the JSON result has no
`test_results`, and otherwise the result of the test-result statement as written with each
warned and failed test it names, within the bounds of FR-068. A `verified` release states
its own test result, which is a clean `PASSED`, and the receipt's when the receipt has
`test_results`. A `WARNED` receipt stays `verified`.

A refused check states no approval.

A value of a report line is written on that one line. A control character, a line or
paragraph separator and every character that is hidden or reorders text when printed
([FR-043](./FR-043-approval-trail-of-a-change-assurance-record.md), the set the trail
table replaces), and a backslash, are written as escapes.

## Revoked keys

The `approval-tag` and `release-attestation` routes take an optional revoked-keys file,
the file `gpg.ssh.revocationFile` names for the online checks. It is read as
`ssh-keygen -Q` reads it, in process: a list of public keys, one per line, or a KRL of
format version 1 with explicit keys, SHA1 and SHA256 fingerprints and certificate
sections. A certificate section revokes no plain key.

- A check whose tag, or second signature, is signed by a key the file names SHALL be
  refused `signing_key_revoked`, whatever the signer list says.
- A file that is named and cannot be read SHALL refuse the check: `revoked_keys_unreadable`
  when it is missing or unreadable, `revoked_keys_empty` for a list that names no key or a KRL with no section,
  `revoked_keys_invalid` for a list with a line that is not a public key, and
  `revoked_keys_krl_invalid` for a KRL that is truncated, has bytes left over, or has a
  version or a section the command does not know.
- A KRL has no section count and no end marker, so a KRL cut at a section boundary cannot
  be told from a whole one. The receiver compares the SHA-256 the report states for the file
  with the one its source gives.
- The report SHALL say below an approval whether revocation was checked, and that it was
  not when the request names no file or the tag has no SSH signature.


## Behavior

- The command SHALL reject a request that does not satisfy its schema, repeats an id or
  pairs a route with the trust inputs of another route, before it reads any artifact or
  trust input.
- Trust SHALL come only from the request's `trust` inputs. A trust root, signer list,
  registry or policy inside an artifact is never used in their place. For an approval tag,
  the enrollment and verifier policy files beside the allowed-signers file are read as in
  FR-095 and FR-097.
- A check that reads an allowed-signers file keeps a private copy of it in the temporary
  folder of the host (`TMPDIR` on Linux and macOS, `TMP` or `TEMP` on Windows). When
  that copy cannot be created, written or read back, the command SHALL refuse the check
  with `temporary_folder_unwritable`, never with `allowed_signers_invalid`. No other route
  writes a temporary file.
- A check that is refused SHALL keep its slot, and the later checks SHALL still run.
- The command SHALL start no process and open no network connection.
- Git objects SHALL be read by id from the local object database. A shallow repository or
  one with replace refs is refused.
- The size and kind of a Git object SHALL be read from its header before the object is
  loaded. A tag, commit, note, tree or release SBOM over 8 MiB is not read, nor is a
  release record over 16 MiB. A check is refused when the changes of its release commit
  span more than 65,536 directories.
- An annotated tag object SHALL have the standard header of FR-036 with the requested
  tag name. Otherwise the check is refused.
- The trailers of a tag SHALL be read only when they can be read in one way: the last
  paragraph of the message is not its only one and consists entirely of single
  `Token: value` lines, with a token of letters, digits and hyphens and a value that is not
  empty. A tag whose last paragraph holds anything else, such as an empty value, a
  continuation line or a comment, or whose message holds Git's cut line, has no readable
  trailers and is not `approved`.
- Every signature decision SHALL be made by `sigstore-verify`, a delegate of
  [NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md). `ssh-key` only parses
  the OpenSSH signature and key formats.
- An SSH signature SHALL be checked for Ed25519, ECDSA P-256 and P-384 keys and for the
  FIDO forms of Ed25519 and ECDSA P-256. A tag signed with any other key type, such as
  ECDSA P-521 or RSA, or with a certificate is `unverifiable`.
- The namespace and validity window of an allowed-signers entry SHALL be applied at the
  tagger time of a tag, and at the host clock when the tag has none. A window time without
  a zone is read as UTC.
- A check whose signing key is on an allowed-signers line that this command does not
  decide or that `ssh-keygen` refuses SHALL be refused. Such a line has a quoted or pattern
  principal, no principal, an empty element in its principal list, options in more than one
  field, an unknown, repeated or malformed option, a window that does not end after it
  starts, or a key that is not where the line format puts it.
- A check whose signing key is on several allowed-signers lines with different principal
  lists SHALL be refused, whatever the options or validity windows of those lines.
- A gitsign tag SHALL be accepted only when its CMS signature covers the exact tag payload
  and its embedded log entry verifies against the supplied trusted root. An entry that is
  missing is not looked up.
- The `approval-tag` route SHALL reach its result with the FR-041 decision and the FR-097
  and FR-098 grading. A request whose record digest is the `git-blob:` form of
  [FR-047](./FR-047-release-record-and-signed-release-tag.md) asks about a release tag, and
  the route SHALL grade it with the `release` kind, as `release-verify` does. It SHALL grade
  every other request with the `change_approval` kind. A tag is `approved` only when it
  names the requested digest, so no release tag is approved under the `change_approval` rule.
- The `receipt` route SHALL derive the commit digest and tree from the commit object and
  reach its result with the FR-078 rules.
- The `release-attestation` route SHALL derive the FR-047 release verdict from the tag, the
  record and the commit. It SHALL take the approval source from the supplied sink
  configuration: the signed tag when the repository retains no approval statements, and
  otherwise a `verified` receipt for the same repository and commit. For a record that names
  a change report it SHALL apply the record rules and the report checks of
  [FR-103](./FR-103-signed-change-report-in-the-release-commit.md) to the Git objects of the
  repository, and give the same reasons as `release-verify`.
- The `release-attestation` route SHALL refuse a set whose signed Test Result is not a clean
  pass under [FR-068](./FR-068-verification-summary-signed-by-the-pinned-workflow.md) with
  `release_tests_not_passed`, whatever the summary states.
- When the receipt that gives the approval source has `test_results`
  ([FR-078](./FR-078-receipt-verify.md)), the `verified` result of the `release-attestation`
  route SHALL hold them as `test_results`, and the report SHALL state them as the receipt's.
- Below the status the report SHALL name each refused group of a receipt note
  ([FR-078](./FR-078-receipt-verify.md)), and below the refusal `release_tests_not_passed`
  the signed result and the failed tests.

- The offline verification guide SHALL name a repository owned by another user
  than the one who runs the command as a cause of
  `local_repository_unavailable`, and SHALL give the remedy.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-114-AC-1 | An unknown member, a duplicate id, an empty or oversized check list, and trust inputs of another route each reject the request with exit status 2 and no result line. | Test |
| FR-114-AC-2 | An approval tag signed by an allowed key and bound to the record is `approved`. A changed tag, a tag object that names another tag, a key outside the allowed-signers file, another record and an expired key are not. | Test |
| FR-114-AC-3 | Every supported SSH key type verifies. An altered payload, another namespace, an ECDSA P-521 key and each refused form of allowed-signers entry are not accepted. | Test |
| FR-114-AC-4 | A gitsign tag is `approved` with the expected identity and trusted root. A changed payload, another identity, another issuer, another trusted root and a missing log entry are not, also when the identity registry names the other identity and issuer. | Test |
| FR-114-AC-5 | A Signet response is graded `approved` for the enrolled key and expected context. A changed response, another subject, another enrolled key and a closed window are not positive. | Test |
| FR-114-AC-6 | A receipt is `verified` for its commit. Altered statements, another signer identity, another trusted root, another commit and an absent note are not. | Test |
| FR-114-AC-7 | A release attestation set is `verified` for its tag, commit and artifacts. An altered artifact, another signer identity, another trusted root, a tag object that names another tag, a tag that is not a release, a receipt for another commit and a signed test result that is not a clean pass are not. | Test |
| FR-114-AC-8 | A sealed package is `satisfied` with the expected identity, digests and trusted root. An altered member, another signer identity and another trusted root are not. | Test |
| FR-114-AC-9 | A mixed request keeps every slot in request order in the result and in the report, with exact statuses and refusal codes. An existing report file is not replaced. | Test |
| FR-114-AC-10 | The exit status is 0, 1 or 2 as the outputs define. | Test |
| FR-114-AC-11 | On macOS arm64, macOS x86-64, Windows x86-64, Linux x86-64 and Linux arm64 the release binary gives these results with an empty `PATH`. | Test |
| FR-114-AC-12 | A repository that is shallow and one that has a replace ref are refused, with the evidence that is accepted without them. | Test |
| FR-114-AC-13 | The modules of the command name no process or network interface and do not use this repository's process runners, and neither do the functions of other modules that they call. | Inspection |
| FR-114-AC-14 | Trailers are read from every tag message this repository's approval command writes. Whenever trailers are read they equal what `git interpret-trailers --parse --no-divider` prints, and a message that can be read in two ways has none. | Test |
| FR-114-AC-15 | A tag, commit, note and tree over the limit are each refused before they are loaded. | Test |
| FR-114-AC-16 | The report states the tool version, the time and, for each check, what the outputs define, with the digests of the supplied files. A line break or control character in a request or artifact value adds no line to the report. | Test |
| FR-114-AC-17 | An SSH-signed change approval tag is `approved` only when `approval-verify` with Git and OpenSSH also approves it: valid, changed, for another record, by an expired key, for another namespace, and with a message that can be read in two ways. | Test |
| FR-114-AC-18 | With a temporary folder that does not exist, is not a folder or cannot be written, an `approval-tag` and a `release-attestation` check are each refused `temporary_folder_unwritable` with exit status 1, the other routes keep their results, a damaged allowed-signers file is `allowed_signers_invalid`, and the same checks with a usable temporary folder are positive. | Test |
| FR-114-AC-19 | For an `approved` approval tag, also of a release that is not released, the report states the approver, every meaning as written and in order, whatever the meaning says, the claimed time with its source, and the trusted time with its source or that the claimed time is not attested; a tag with no readable tagger date is reported with no claimed time and why. An approver or meaning with line separators, control characters, text-direction marks, zero-width or tag characters, or a very long one, stays on its own line with those characters written as escapes. | Test |
| FR-114-AC-20 | A `verified` or `verified_failed` receipt and a `verified` release report the approvals behind the verdict, a release its tag's approval and, when approvals are retained, its statements' approvals; a signed response graded `approved` reports what was signed and that it states no signing time; a refused check reports no approval. | Test |
| FR-114-AC-21 | For a receipt note with a refused group the report names the group by summary digest, claimed time and status, and for a set refused with `release_tests_not_passed` it states the signed result and the failed tests. A line break or control character in a test name adds no line, and a long name or list is cut at the bounds of FR-068. | Test |
| FR-114-AC-22 | A release set verified over a receipt whose signed test result is `WARNED` is `verified`, its result holds that test result as `test_results`, and the report names the receipt's test result and warned tests. Over a receipt with a clean `PASSED` it has no `test_results` and no such line. | Test |
| FR-114-AC-23 | The report of a `verified` receipt and release states the signed test results, as Report lines defines, with each warned test; a receipt whose signed result is `WARNED` stays `verified`, and its JSON result and report name the result and the warned tests. | Test |
| FR-114-AC-24 | With a revoked-keys file that names the signing key, as a list or as a KRL by key, SHA1 or SHA256 fingerprint, an `approval-tag` and a `release-attestation` check are refused `signing_key_revoked`; with one that does not, they are positive and the report says the key is not listed; with none, the report says revocation was not checked. Each answer for a list or KRL written for the case agrees with `ssh-keygen -Q`. A missing, empty, invalid or unknown file, and a KRL truncated inside a header or a section, refuse the check with their codes. | Test |
| FR-114-AC-25 | Over one table of releases that name a change report (valid, report missing, already present at the baseline, replaced from a directory at the baseline, altered, wrong previous baseline, wrong current baseline, malformed previous tag, unknown previous tag, report path equal to the record or the snapshot, symbolic link, directory, and an unnamed extra file), a `release-attestation` check gives the same `not_released` reasons as `release-verify`, and a release that `release-verify` accepts passes the release checks. | Test |
| FR-114-AC-26 | Under a verifier policy whose `release` rule refuses the signing key and whose default rule accepts it, an `approval-tag` check of a release tag is `below_policy` and one of a change approval tag is `approved`. Under a policy that refuses the key for `change_approval` only, the two results are the other way round. | Test |
| FR-114-AC-27 | The offline verification guide names the other-owner cause of `local_repository_unavailable` and the remedy: run the command as the owner, or give the copy to the user who runs it. | Inspection |

## Dependencies

- **Upstream**: FR-027, FR-036, FR-037, FR-040, FR-041, FR-047, FR-067, FR-068, FR-078,
  FR-095, FR-097, FR-098, FR-099, NFR-010 and Signet FR-020.
