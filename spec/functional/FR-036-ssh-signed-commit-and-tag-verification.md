---
id: FR-036
title: "Verify SSH signatures on commits and annotated tags by delegating to git"
type: FR
relationships:
  - target: "ix://agent-ix/signet/FR-003"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_ssh_signature_verdict_machine"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-014"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-028"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-029"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-032"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-097"
    type: "references"
---

# FR-036: Verify SSH signatures on commits and annotated tags by delegating to git

## Description

Engineering Assurance SHALL report whether a commit or an annotated tag carries
a valid SSH signature, by running `git verify-commit` or `git verify-tag` against
a caller-supplied allowed-signers file and classifying what git reports. It adds
no cryptography of its own: git decides whether a signature is valid, and
Engineering Assurance only classifies the outcome, names the signing key as git
reports it, and refuses to guess when git cannot answer. A consumer that records
a signed approval or release reads the result as data and does not re-verify.

Out of scope: the production of signatures, and any policy about squash merges
or which signed commits count as an approval. gitsign (Sigstore keyless)
signatures are verified by delegating to `gitsign`, as
[FR-040](./FR-040-gitsign-sigstore-keyless-commit-and-tag-verification.md)
defines, because `git verify-commit` does not check their signer identity.
Every X.509 (CMS) signature is delegated to `gitsign` and never to git; one
that `gitsign` does not accept is `unverifiable` (FR-040). OpenPGP signatures
are not verified; they yield `unverifiable`. The requirements below that speak
of "the signature" describe SSH signatures unless FR-040 is named.

This requirement governs the existing `signature-verify` command and its
Git/OpenSSH adapters. The separate `offline-verify` command reads Git objects and
checks signatures in process, for the key types and entry forms that
[FR-114](./FR-114-portable-offline-verifier.md) lists. It does not change the
existing command's delegation behavior or result protocol.

## Inputs

- For the pure classifier: a target kind (`commit` or `tag`) and the observed
  outcome. For a commit that is git's exit status and signature grade code
  (one of `G`, `U`, `B`, `X`, `Y`, `R`, `E`, `N`). For a tag that is whether
  the tag object carries a signature block, the exit status of
  `git verify-tag`, and the exit status of the delegated `ssh-keygen` check.
  For both it is the signature format read from the signature header, the key
  fingerprint, and flags saying the output was cut short or the process timed
  out.
- For the `signature-verify` command, one request document
  `engineering-assurance.signature-verify-request/v1` with the members
  `protocol`, `repository` (absolute directory path), `revision`, `kind`
  (`commit` or `tag`) and `allowed_signers` (required: an absolute file
  path, or a `<rev>:<path>` trust source read from a committed revision; see
  FR-037) and the optional `trailer_keys` (see FR-037) and
  `approval_kind` (see FR-097).

## Outputs

- A verdict with `status`, `kind`, `verified_commit_id`, `key_fingerprint` (for a commit only, read
  from git's `%GF` code when git reports one; a tag result carries none, because
  no delegated machine-readable fingerprint source exists for a tag) and
  `reason`. The `signer` member (principal and mapping) is defined by FR-037.
- `verified_commit_id` is a required result member whose value is either the
  canonical full commit object id (40 or 64 lowercase ASCII hexadecimal digits)
  verified for a `kind: "commit"` request, or JSON `null`. For `kind: "tag"`,
  it is always `null`: that result verifies a tag object, not a commit
  revision. For a commit request whose revision resolves, the member carries
  that id on every verdict, including `unsigned` and `unverifiable` results.
  It is `null` when no commit object could be resolved.
- `status` is one of:
  - `signed_valid`: git reports a good signature by a key the allowed-signers
    file names (commit: grade `G`; tag: `git verify-tag` exit 0).
  - `signed_untrusted`: git reports a good signature by a key the file does
    not accept at signing time, being a key it does not name or a key whose
    entry is outside its validity window (commit: grade `U`; tag: `git verify-tag` nonzero and the
    delegated signature check succeeded).
  - `signed_bad`: a signature that does not verify (commit: grade `B`; tag:
    the delegated signature check failed), from an `ssh-keygen` that reads
    every entry of the allowed-signers bytes, as the
    [verdict machine](../objects/signature-verdict-machine.md) defines.
  - `unsigned`: the object carries no signature (commit: grade `N`; tag: no
    SSH signature block in the tag object).
  - `unverifiable`: no classification is possible.
  - a status FR-097 adds when it grades a `signed_valid` signature with a
    mapped signer: `second_signature_bad`, `key_type_mismatch`,
    `role_mismatch`, `second_signature_missing`, `weak_algorithm`,
    `below_policy` or `post_quantum_missing`. A verdict FR-097 graded also
    carries its `grading` member, and `signed_valid` is reported only when
    grading reaches it.
- `reason` is present only for `unsigned` with value `lightweight_tag` and for
  `unverifiable`, where it is exactly one of the codes below or, for
  gitsign signatures, one of those FR-040 adds: `git_not_started`,
  `repository_unavailable`, `revision_unresolved`, `timeout`,
  `output_exceeded`, `signature_unchecked` (grade `E`),
  `ssh_keygen_not_started`, `unsupported_signature_format`, `unrecognized_output`,
  `unsupported_key_type` (a signature check failed and `ssh-keygen` does not
  read some entry of the allowed-signers bytes), the reason
  `key_type_unobserved` that FR-097 adds, and `tag_name_mismatch` (the tag
  object does not have the standard header with the requested tag name).
- Every verdict also carries `ea_version` (the running executable's Cargo
  package version), `ea_source_revision` (the full commit id of the Engineering
  Assurance source used to build the executable, or JSON `null` when the build
  did not embed a source commit; a non-null value is 40 or 64 lowercase ASCII
  hexadecimal digits), `generated_at` (a UTC instant in the form
  `YYYY-MM-DDTHH:MM:SSZ`), and `generated_at_source` with the value
  `host_clock`. `ea_source_revision` identifies the producer build; it is not
  the requested or verified object id. `generated_at` is an observation of the
  host wall clock and is not signed, independently attested, or evidence that
  the clock is accurate. These producer fields are additive and do not change
  the `engineering-assurance.signature-verify-result/v1` protocol value.
- The command writes one line of JSON to stdout, the verdict with the member
  `protocol` equal to `engineering-assurance.signature-verify-result/v1`, and
  exits with status 0 for every status, as FR-029 does for every closed state.
- A request that yields no verdict writes the `engineering-assurance.error/v1`
  machine error for capability `signature-verify` to stdout and its message to
  stderr, and exits with status 2. The codes are
  `signature_verify_request_unreadable`, `signature_verify_request_invalid`,
  `signature_verify_revision_invalid`, `signature_verify_result_encoding_failed`
  and, from FR-037, `signature_verify_allowed_signers_invalid`,
  `signature_verify_temporary_folder_unwritable` and
  `signature_verify_trailer_keys_invalid`, and, from FR-040,
  `signature_verify_gitsign_principal_refused` and
  `signature_verify_identity_registry_invalid`.
- Machine errors that carry no verdict SHALL NOT contain `verified_commit_id`.
  The additive `verified_commit_id` member does not change the
  `engineering-assurance.signature-verify-result/v1` protocol value.

## Behavior

- The command SHALL run `git verify-commit` for kind `commit` and
  `git verify-tag` for kind `tag`, with `gpg.ssh.allowedSignersFile` set to a private
  file written from the allowed-signers bytes FR-037 reads once for the run
  (the request's file, or the committed content of its `<rev>:<path>`).
- The command SHALL sample the UTC host clock once when the
  `signature-verify` invocation starts.
- The command SHALL set `generated_at` on every verdict to that one sampled
  value.
- The command SHALL NOT use `generated_at` as a signing or trusted time or
  claim that the value was independently verified.
- The executable SHALL report its Cargo package version as `ea_version`.
- The executable SHALL report the full commit id embedded for the Engineering
  Assurance source used to build it as `ea_source_revision`, or JSON `null`
  when the build has no embedded source commit.
- The executable SHALL NOT infer `ea_source_revision` from the repository
  being verified, the executable path, or a version string.
- For kind `commit`, the command SHALL resolve the caller's `revision` exactly
  once to the canonical full id of its commit object before classifying its
  signature.
- For kind `commit`, the command SHALL use that resolved commit id for all
  later reads and verification, including `git verify-commit`, delegated
  `gitsign` verification, and the `%G?` grade lookup.
- For kind `commit`, the command SHALL NOT re-resolve the caller's symbolic
  revision after resolution.
- For kind `commit`, the command SHALL emit the resolved commit id as
  `verified_commit_id` on every verdict after resolution, including `unsigned`,
  `signed_bad`, `signed_untrusted` and `unverifiable` verdicts caused by later
  process or classification failures.
- The command SHALL emit JSON `null` for `verified_commit_id` on every kind
  `tag` result and on a kind `commit` result when no commit object could be
  resolved, including an unresolved or wrong-kind revision, unavailable
  repository or git, resolution timeout, or resolution output-bound failure.
- The command SHALL grade a commit with `git log -1 --format=%G?`, read
  alongside `git verify-commit`. The `%G?` code is the commit mechanism only;
  it grades commits and not tag objects.
- The command SHALL grade an annotated tag object itself, never the commit it
  points to, in this order:
  - a tag object with no signature block of any format is `unsigned`;
  - otherwise a tag object whose signature block is an X.509 (CMS) block is
    handled by FR-040, and git is not asked to verify it;
  - otherwise a tag object whose signature block is not an SSH signature
    block (it begins a PGP signature block) is `unverifiable` with
    reason `unsupported_signature_format`, and git is not asked to verify it;
  - otherwise `git verify-tag` exit 0 is `signed_valid`;
  - otherwise the command runs `ssh-keygen -Y check-novalidate -n git` with the
    extracted signature over the tag payload, being the tag object with the
    signature block removed: success is `signed_untrusted` and failure is a
    failed signature check.
- The command SHALL, for a failed signature check (commit grade `B`, or a tag
  that both checks reject) and for no other outcome, ask `ssh-keygen` to read
  the entries of the run's allowed-signers bytes before it reports a verdict, as
  the [verdict machine](../objects/signature-verdict-machine.md) defines.
- The command SHALL report `signed_bad` only when every entry is read.
- The command SHALL report `unverifiable` with reason `unsupported_key_type`
  when an entry is not read.
- The command SHALL report `unverifiable` when the entry reads cannot complete,
  with reason `ssh_keygen_not_started` when a read cannot start, `timeout` when
  a limit is reached, `output_exceeded` when the capture bound is passed and
  `unrecognized_output` when a read cannot be prepared (the captured
  allowed-signers file cannot be read back, or the private directory or key
  file for a run cannot be made) or a run ends in no observable exit status.
- The command SHALL read the entries at most once for its captured
  allowed-signers bytes and use that answer for every failed check it makes.
- The command SHALL bound that reading by one 60 second wall-clock limit, by
  4096 program runs and, for each run, by the capture bound of the other runs.
- The command SHALL NOT give an entry read any byte of the signature or of the
  signed object.
- Every consumer of the verdict SHALL treat `unverifiable` as at least as
  blocking as `signed_bad`: neither approves, releases, verifies or accepts
  anything.
- The command SHALL split the tag object at the signature block header line.
- The command SHALL pass the two parts to `ssh-keygen` unchanged.
- The command SHALL require `ssh-keygen` for the signature check of a tag whose
  `git verify-tag` exits nonzero and for the principal lookup of FR-037 on a
  tag that `git verify-tag` accepts, and SHALL run it under the same process
  limits.
- The command SHALL report `unverifiable` with reason `ssh_keygen_not_started`
  when a required `ssh-keygen` cannot start.
- The command SHALL find `git` and `ssh-keygen` as FR-040 pins its programs:
  only in the absolute entries of `PATH`, never in the repository.
- The command SHALL run git without the user's or the system's git
  configuration other than that setting, and without repository-selecting
  environment variables.
- The command SHALL run git without replace refs and without a graft file,
  because either changes the object an id names, so a repository could alter
  the bytes a signature or a signed object id is read over.
- The command SHALL run git through the process host of FR-019 with a 60 second
  wall-clock timeout and an 8 MiB capture bound, as the existing git adapters
  do.
- The command SHALL NOT implement signature parsing or verification itself.
- The classifier SHALL map the grade code and exit status to the statuses
  above and SHALL NOT classify from git's or ssh-keygen's free-form message
  text.
- The classifier SHALL report `unverifiable` with reason `unrecognized_output`
  for grades `X`, `Y` and `R`, which SSH signatures do not produce.
- The classifier SHALL treat `signed_untrusted`, `signed_bad` and `unverifiable`
  as distinct from `unsigned`.
- The classifier SHALL report `unverifiable` with reason
  `unsupported_signature_format` when the signature header is neither an SSH
  signature nor an X.509 (CMS) signature, and SHALL NOT report `signed_bad` or
  `unsigned` for it.
- The classifier SHALL report `unverifiable` when git cannot start, the
  repository or revision cannot be resolved, git exits nonzero with a status
  code that is not a signature outcome, git times out, its output exceeds the
  capture bound, or its output matches no known outcome, with the matching
  reason, and SHALL NOT report `signed_valid` in those cases.
- For kind `tag`, the command SHALL report `unverifiable` with reason
  `tag_name_mismatch` in place of `signed_valid`, before FR-097 grades it,
  unless the tag object has the standard header and its name is the requested
  one, without `refs/tags/`. The tag object is the one whose signature was
  verified. Every other status stands.
- The standard header of a tag object is these lines, each once and in this
  order: `object` with a full lowercase hexadecimal id as long as the id of the
  tag object, `type` with a git object type, `tag` with the name, and then at
  most one `tagger` line. No line has a carriage return or white space at
  either end, and there is no other line. A `gpgsig` or `gpgsig-sha256` header
  is not part of it.
- Kind `tag` SHALL require an annotated tag. A lightweight tag (a ref directly
  to a commit) carries no signature of its own and SHALL yield `unsigned` with
  reason `lightweight_tag`, never a verification of the commit it points to.
- The command SHALL copy a commit's `key_fingerprint` from git's `%GF` code.
- The command SHALL NOT derive, normalize or invent a `key_fingerprint`.
- The command SHALL refuse a revision that is empty, longer than 256 bytes,
  begins with `-`, or contains a control character or whitespace, before it
  starts git.
- The command SHALL NOT modify the repository or decide that a signed object is
  acceptable.
- The SSH path SHALL NOT fetch from a network. Only the `gitsign` runs of
  FR-040 may contact a network.
- The pure classifier SHALL perform no I/O. It lives in the `signature-verify`
  Cargo feature; the git adapter lives in the binary, as for FR-032.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-036-CON-1 | An SSH-signature result SHALL NOT be `signed_valid` unless git itself reported the signature accepted for a key the allowed-signers file names, being grade `G` for a commit and `git verify-tag` exit 0 for a tag. | Safety | Test |
| FR-036-CON-2 | The `signature-verify` implementation SHALL contain no signature-parsing or cryptographic code, other than the SHA-256 content digest of trust-input bytes that FR-037-CON-3 allows. | Architecture | Inspection |
| FR-036-CON-3 | The separate `offline-verify` implementation SHALL decide SSH signatures only as FR-114 defines: through `sigstore-verify`, and only for the key types and allowed-signers entries that FR-114 lists. | Architecture | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-036-AC-1 | On a real repository with fictional test keys, a commit and an annotated tag signed by a key the allowed-signers file names each yield `signed_valid`, and the commit result carries the `key_fingerprint` from `%GF`; a tag result carries no `key_fingerprint`. | Test |
| FR-036-AC-2 | An unsigned commit and an unsigned annotated tag each yield `unsigned`, distinct from every other status. | Test |
| FR-036-AC-3 | A commit and an annotated tag signed by a key absent from the allowed-signers file each yield `signed_untrusted`, and a commit and a tag altered after signing each yield `signed_bad`, on git 2.34.1 with an `ssh-keygen` that reads every entry of the allowed-signers file. | Test |
| FR-036-AC-4 | A lightweight tag yields `unsigned` with reason `lightweight_tag`. | Test |
| FR-036-AC-5 | A missing git executable, an unknown revision and a directory that is not a repository each yield `unverifiable` with reason `git_not_started`, `revision_unresolved` and `repository_unavailable` respectively, exit 0, never `signed_valid` or `unsigned`. | Test |
| FR-036-AC-6 | A simulated process outcome at the adapter boundary for a timeout and for output above the 8 MiB bound yields `unverifiable` with reason `timeout` and `output_exceeded` respectively. | Test |
| FR-036-AC-7 | A revision that is empty, 257 bytes long, begins with `-`, or contains whitespace or a control character yields `signature_verify_revision_invalid` and exit status 2, and does not start git. | Test |
| FR-036-AC-8 | An unreadable or non-conforming request, including one without `allowed_signers`, yields the matching machine error and exit status 2. | Test |
| FR-036-AC-9 | The classifier maps the commit grade codes `G`, `U`, `B`, `N` and `E`, the codes `X`, `Y` and `R`, an unrecognized code, and a header that is neither SSH nor X.509 (CMS) to the statuses and reasons above, and maps each tag outcome (no signature block, `git verify-tag` exit 0, delegated check success, delegated check failure) to its status, all from captured outcomes without running git or `ssh-keygen`. | Test |
| FR-036-AC-10 | An OpenPGP-signed commit and an OpenPGP-signed annotated tag each yield `unverifiable` with reason `unsupported_signature_format`. An X.509 (CMS) signature never yields that reason; FR-040 handles it. | Test |
| FR-036-AC-11 | When `git verify-tag` exits nonzero on a signed tag and `ssh-keygen` cannot start, the verdict is `unverifiable` with reason `ssh_keygen_not_started`; a tag with no signature block or with a non-SSH signature block does not need `ssh-keygen`. | Test |
| FR-036-AC-12 | The `signature-verify` feature consumes Signet's shared OpenSSH observation and metadata definitions without duplicating them. The classifier performs no I/O and adds no direct signature or cryptographic primitive dependency, other than the digest FR-037-CON-3 allows; the only verifying programs invoked are git and `ssh-keygen`, plus `gitsign` for FR-040. | Test |
| FR-036-AC-13 | A commit request using an object-id revision and a request using a symbolic alias for that same commit each return the same full commit object id in `verified_commit_id`; all later commit verifier calls and the `%G?` lookup use that id, not the caller's alias. | Test |
| FR-036-AC-14 | Every tag verdict has `verified_commit_id: null`, including an annotated tag (whose verified object is a tag object) and a lightweight tag (`unsigned`/`lightweight_tag`); the existing FR-040 tag-name invocation remains unchanged. | Test |
| FR-036-AC-15 | Every commit verdict after successful resolution, including `signed_valid`, `signed_untrusted`, `signed_bad`, `unsigned` and post-resolution `unverifiable`, carries the exact resolved commit id; an unresolved/wrong-kind revision, unavailable repository or git, or resolution timeout/output-bound failure carries `null`; machine errors carry no result member. | Test |
| FR-036-AC-16 | Every verdict for both commit and tag requests, including `unsigned` and `unverifiable`, carries the running package version, the build-embedded Engineering Assurance source commit or `null` when unavailable, and one UTC `generated_at` value with source `host_clock`; all verdicts produced by one invocation share that value, which is not used as signing or trusted time. | Test |
| FR-036-AC-17 | From captured outcomes without running a program, a failed commit check and a failed tag check yield `signed_bad` only when every trusted entry was read; an unread entry yields `unverifiable` with reason `unsupported_key_type`. | Test |
| FR-036-AC-18 | From captured outcomes, a failed check whose entry reads did not start, reached the wall-clock or run limit, exceeded the capture bound, or could not be prepared or observed yields `unverifiable` with reason `ssh_keygen_not_started`, `timeout`, `output_exceeded` and `unrecognized_output` respectively, never `signed_bad`. | Test |
| FR-036-AC-19 | The entry reads are requested only for a failed signature check: `signed_valid`, `signed_untrusted`, `unsigned` and every other `unverifiable` outcome are reached without them, also with an unread entry in the allowed-signers file. | Test |
| FR-036-AC-20 | Each entry read is given a directory holding one file with a key type and key taken from the allowed-signers bytes and nothing else, and different signatures over the same allowed-signers bytes produce the same reason. | Test |
| FR-036-AC-21 | An entry with principals, quoted principals containing spaces, one or several options, `cert-authority` or a trailing comment is read when its key type is implemented; blank and comment lines are skipped; a key that several entries hold is run once, so a file with more entries than the run limit and few keys is read; an entry whose key type `ssh-keygen` does not implement and an entry holding no key are not read. | Test |
| FR-036-AC-22 | With an `ssh-keygen` that does not implement the signing key's type and an allowed-signers file naming that key, a correctly signed commit and annotated tag each yield `unverifiable` with reason `unsupported_key_type`; with one that implements it they yield `signed_valid`, and the same objects altered after signing yield `signed_bad`. | Test |
| FR-036-AC-23 | For one failed signature check reported as `signed_bad` and as `unverifiable` with reason `unsupported_key_type`, `approval-verify` is not `approved`, `approval-trail` lists the tag with the verdict and approves nothing, `release verify` is not `released`, the proof checkpoint is not `verified` and a feature risk rating is not `accepted`. | Test |
| FR-036-AC-24 | The signature verification how-to states that `unverifiable` never means the signature is good, and that with reason `unsupported_key_type` a forged signature is not ruled out. | Inspection |
| FR-036-AC-25 | A second failed check of one command against the same captured allowed-signers bytes starts no further entry read and gets the same answer. | Test |
| FR-036-AC-26 | An SSH-signed and a gitsign-signed annotated tag that are each `signed_valid` under the name inside the tag yield `unverifiable` with reason `tag_name_mismatch` and no `signer` when requested by another ref name. A tag object without the standard header yields the same when the verifier accepts its signature: one with no `tag` line, with two `tag` or two `object` lines, with a longer object id, with a `gpgsig` header or with white space at an end of a line. A tag with the standard header is `signed_valid` with and without a `tagger` line, and in a SHA-256 repository. An unsigned tag stays `unsigned` and a tag altered after signing stays `signed_bad` under another ref name. | Test |

## Dependencies

- **Upstream**: [FR-014](./FR-014-versioned-rust-boundary.md) for the Cargo
  feature discipline; [FR-019](./FR-019-bounded-producer-execution.md) for the
  process host limits; [FR-028](./FR-028-shared-cli-output.md) for stdout and
  machine-error encoding; [FR-029](./FR-029-producer-execute-command.md) for the
  exit-code convention; [FR-032](./FR-032-declared-scope-footprint-verification.md)
  for the pure-core and git-adapter split.
- **Downstream**: [FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md),
  [FR-040](./FR-040-gitsign-sigstore-keyless-commit-and-tag-verification.md),
  and consumers that record signed approvals and read this result as data.
