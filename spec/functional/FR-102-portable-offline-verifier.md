---
id: FR-102
title: "Verify release and assurance evidence offline in one client binary"
type: FR
relationships:
  - {target: 'ix://agent-ix/engineering-assurance/FR-036', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-037', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-040', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-047', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-064', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-078', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-099', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-101', type: references}
  - {target: 'ix://agent-ix/signet/FR-020', type: references}
---

# FR-102: Verify release and assurance evidence offline in one client binary

## Description

Engineering Assurance SHALL provide an `offline-verify` command for a client or
assessor to verify locally supplied approval tags, Signet Responses, receipt
notes, release-attestation sets, and sealed assurance packages. The command is
one Engineering Assurance executable for macOS arm64, Windows x86-64, and Linux
x86-64. It SHALL use native in-process readers and verifiers. The command SHALL
start no Git, OpenSSH, gitsign, GitHub CLI, shell, or package-provided
executable.

The offline command is a separate route from `signature-verify`,
`approval-verify`, `release-verify`, `receipt-verify`, `attestation-verify`, and
`assurance-package verify-release`. Those existing commands retain their own
contracts, including network behavior where their requirements permit it. The
offline command reuses the existing typed domain results and status meanings;
it does not duplicate their domain decision rules or turn route results into an
aggregate trust score.

## Inputs

- One closed, bounded UTF-8 JSON document
  `portable-evidence-check/v1`, read from a local regular
  file or standard input, with a receiver-selected ordered list of 1 through 32
  checks. Every check has a unique non-empty id, a route kind, a local artifact
  locator, and references to receiver-selected trust inputs.
- Local artifact locators are absolute paths or paths within a receiver-selected
  local Git repository. They are not URLs, refspecs, fetch requests, or commands.
  The command rejects remote locators and never fetches a repository or artifact.
- Receiver trust inputs are declared outside artifact data in the request. They
  include allowed-signers bytes or a local repository and resolved commit for a
  committed allowed-signers file; an identity registry selected by the receiver;
  local Sigstore trusted-root bytes; expected certificate identity and issuer;
  Signet receiver enrollment, expected purpose/audience/subject and verifier
  policy; and the workflow-identity policy used by receipt and attestation checks.
  Inputs are captured once per request and cannot be replaced by fields in an
  artifact or in a nested statement.
- A release or approval tag check names a local repository, tag, record path,
  and receiver trust references. A Signet check names a local Response file and
  the receiver inputs required by FR-020. A receipt check names a local
  repository and commit. An attestation check names local statement and bundle
  files and expected subject. A sealed-package check names a local package root
  and receiver-selected expected subjects and trust references.
- `--report <path>` is optional and uses the atomic no-replace publication
  behavior and failure contract of FR-027 and FR-047-AC-20.

## Outputs

- One JSON result, protocol
  `portable-evidence-result/v1`, with one ordered check
  slot for each admitted request check. Each slot carries the input check id,
  route kind, and either the exact existing typed domain result or a stable
  route-local refusal code. It does not rewrite a domain status or reason.
- A route-local refusal occupies its original slot and does not prevent later
  admitted checks from being evaluated. Request-level schema, size, duplicate
  id, or trust-input admission failure yields one machine error and no result
  slots. There is no overall `verified`, `failed`, score, or decision field.
- A plain-text report lists the slots in request order, the exact domain status
  and every domain reason or route-local refusal, and states that it records
  the verifier's results without making a new decision. It contains no
  aggregate verdict.
- Exit status is 0 when every slot has a completed domain result, including
  negative and incomplete domain statuses; 1 when a completed domain result is
  negative or incomplete under that domain's existing exit classification; and
  2 for request admission failure or required verification infrastructure that
  cannot produce a route slot. The report does not change those classifications.

## Behavior

- The command SHALL reject unknown members, duplicate check ids, empty checks,
  more than 32 checks, oversized aggregate input, and invalid route/trust
  combinations before opening any artifact.
- The command SHALL accept only bounded regular local inputs. It SHALL reject
  remote input locators, path traversal, special files, and symbolic links
  where the route contract requires a regular file.
- The command SHALL make no network request, resolve no remote reference, and
  spawn no process. A route that requires unavailable local evidence SHALL
  return its typed refusal in that route's slot.
- Trust inputs SHALL be selected and authorized by the receiver, captured once,
  and held independent of the artifact. A repository-provided or artifact-
  provided trust root, identity registry, allowed-signers file, or policy SHALL
  never replace a receiver input. A repository policy selected by revision is
  resolved to one local commit before checks start.
- Git object access SHALL use the exact object bytes selected by local refs or
  object ids, without replace refs, grafts, working-tree contents, or network
  fetches. Tag and commit signature payloads SHALL use the canonical payload
  defined by FR-036/FR-040.
- The SSH verifier SHALL preserve FR-036/FR-037 signature grammar, allowed-
  signers principal matching, validity-window evaluation, tagger-date behavior
  on Git 2.35 and later, key type/fingerprint observations, and FR-097/FR-098
  grading. Its supported key classes SHALL be fixture-proven; an unsupported
  signature/key combination yields a stable route-local refusal and SHALL NOT
  be reported as valid. A missing tagger date and commit signatures use the
  verification-time semantics specified by FR-036/FR-037.
- For a gitsign-signed Git object, the offline verifier SHALL separately bind
  the CMS signed attributes to the exact canonical Git payload and the Rekor
  hashedrekord to the exact standalone DER SET encoding of those signed
  attributes. It SHALL use the maintained Sigstore verifier with receiver-
  supplied local roots to verify the entry body, inclusion proof, checkpoint,
  and signed entry timestamp. It SHALL evaluate the signer certificate at the
  `integratedTime` of that same verified entry, then compare the certificate
  identity and issuer with receiver-supplied match values. It SHALL never trust
  `integratedTime` without the verified signed entry timestamp, and SHALL not
  use a host-clock fallback for this gitsign path. Missing or unsupported local
  log evidence yields a typed route-local refusal or the existing invalid
  evidence result.
- The Signet route SHALL decode the complete Response v2 and call the public
  in-process Signet re-evaluation API with receiver-selected enrollment,
  expected purpose/audience/subject, policy, clock, and signature provider.
  It SHALL preserve ordered role observations and the existing grade.
  It SHALL keep `accepted` false. It SHALL not read or write replay state.
- The receipt route SHALL verify note bytes from the selected local Git
  object database using the receiver's captured Sigstore root and identity
  policy. The attestation route SHALL pass receiver-selected expected subjects,
  identities, and local roots to the typed release verifier. The sealed-package
  route SHALL pass its expected subject, identity, and local roots to its
  package verifier. The offline verifier SHALL be built without a TUF provider
  dependency.
- A route that cannot evaluate one item SHALL emit a stable refusal in that
  item's slot. It SHALL NOT shift later results, omit the slot, or stop the
  remaining checks. Each result preserves its domain's own status and reasons.
- Report publication SHALL follow FR-027. A failure before link publication
  leaves the destination untouched and reports the machine result already
  written to stdout; a post-publication cleanup or sync failure reports an
  error while leaving the published report present.
- The same local fixture suite SHALL run on macOS arm64, Windows x86-64, and
  Linux x86-64 with network access disabled and no external verifier tools on
  `PATH`. Platform artifacts contain only the Engineering Assurance executable
  and platform metadata required to identify it.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-102-AC-1 | A request with all five route kinds is decoded into one ordered result slot per unique check id; unknown fields, duplicate ids, empty or oversized lists, and invalid route/trust pairings refuse before artifact reads. | Test |
| FR-102-AC-2 | Receiver-selected trust inputs are read once and remain unchanged when artifacts contain alternate roots, identities, allowed-signers data, or policy; all remote locators refuse before a network request or external executable start. | Test |
| FR-102-AC-3 | A mixed request with a refusal between two completed checks preserves all three slots and their order; report text carries each exact domain status/reason or refusal without an aggregate decision. | Test |
| FR-102-AC-4 | SSH-signed commit/tag fixtures match FR-036/FR-037 for authorized, unauthorized, expired, missing, malformed, Git-2.35+ tagger-date, missing-tagger-date, and supported key-type cases; unsupported combinations refuse and never become valid. | Test |
| FR-102-AC-5 | A valid gitsign object passes only when CMS signedAttrs bind to the canonical Git payload and the verified Rekor hashedrekord, inclusion, checkpoint, and signed entry timestamp bind to the exact DER signedAttrs; independent negative fixtures fail each binding and identity/issuer check. | Test |
| FR-102-AC-6 | Valid, incomplete, and mismatched Signet Responses preserve v2 signature-set order and FR-020 grades; purpose/subject mismatch refuses before provider calls, the result has `accepted=false`, and replay bytes remain unchanged. | Test |
| FR-102-AC-7 | Receipt fixtures preserve verified, verified_failed, wrong-subject, signature-invalid, policy-mismatch, and note-absent outcomes using only receiver-supplied local trust roots and local Git objects. | Test |
| FR-102-AC-8 | Release-attestation fixtures preserve valid and each missing/altered subject, bundle, signer identity, issuer, policy, and local-root outcome without invoking the GitHub root provider. | Test |
| FR-102-AC-9 | Sealed-package fixtures preserve valid and negative package-member, manifest, signature, subject, expected-identity, and trust-root outcomes without a release checkout. | Test |
| FR-102-AC-10 | With networking disabled and `git`, `ssh-keygen`, `gitsign`, `gh`, and shells absent from `PATH`, each supported platform executable verifies the same local route fixtures and emits the same ordered domain results. | Test |
| FR-102-AC-11 | A report's check order, exact statuses, all reasons, and refusal slots match the JSON result; destination collision leaves the previous file unchanged and returns the documented error without a second JSON line. | Test |
| FR-102-AC-12 | Inspection confirms that the offline command starts no external executable and opens no network connection, while existing online/workflow commands retain their prior behavior and result protocols. | Inspection |

## Dependencies

- **Upstream**: FR-036, FR-037, FR-040, FR-047, FR-064, FR-078, FR-099,
  FR-101, Signet FR-020, and FR-027.
- **Downstream**: the portable client release for macOS, Windows, and Linux.
