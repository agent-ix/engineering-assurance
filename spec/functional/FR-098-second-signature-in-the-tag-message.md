---
id: FR-098
title: "Carry a second signature in the tag message, covered by the tag signature"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/ea_signature_grade_machine"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_ssh_signature_verdict_machine"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-036"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-040"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-042"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-094"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-114"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-097"
    type: "references"
---

# FR-098: Carry a second signature in the tag message, covered by the tag signature

## Description

Engineering Assurance SHALL accept a second OpenSSH signature on an annotated
tag, carried as the last line of the tag message. Git signs the tag after that
line is written, so the tag signature, whether an SSH key or gitsign made it,
covers the second signature too. EA uses this to let a tag reach the
`post_quantum_dual` tier of FR-097 while its tag signature stays on the
signer's usual key: the second signature is the one made with an
`mldsa44_ed25519` key. Removing or replacing the second signature changes the
bytes the tag signature covers.

The second signature is made over the tag payload without the carrier line. It
therefore binds the tagged object id, the object type, the tag name, the whole
tagger line (name, email, date and zone) and every other line of the message,
including the record, checkpoint or release trailers. The tagger date that
approval and release results report as `signed_at`, and that the trail orders
by, is thus covered by both signatures.

Commits carry no second signature. A commit's set is its own signature, so a
commit meets a post-quantum rule only when it is itself signed by an
`mldsa44_ed25519` key.

Out of scope: generating or enrolling the companion key, and storing its
passphrase.

## Inputs

- The carrier: the final line of the tag message, `Second-Signature: ` followed
  by the value and one LF. The value is the body of an OpenSSH armored
  signature with its line breaks removed: standard base64 with `=` padding,
  length a multiple of 4, 4 to 16384 characters, no white space.
- The namespace: `engineering-assurance-second-signature`.
- The second-signed payload: the tag payload of FR-036 (the tag object with its
  signature block removed) with the carrier line removed. For a tag created by
  `approval-tag` or `release` the payload is therefore `object <id>`,
  `type <type>`, `tag <name>`, the `tagger` line, an empty line and the message
  without the carrier.
- For signing: the optional `approval-tag` request member `second_signature_key`
  and the `release` option `--second-signature-key`, each an absolute path to a
  key file that `ssh-keygen -Y sign -f` accepts.
- The `approval-tag` request member `allowed_signers`, an allowed-signers source
  as FR-036 defines it, required with `second_signature_key` and refused without
  it. `release` uses the `.engineering-assurance/allowed_signers` file of its
  worktree. This is the file the new second signature is checked against.

## Outputs

- No new result member. The second signature's observations appear in
  `grading.signatures` with role `second`, and `grading.second_signature` is
  `absent`, `verified`, `bad` or `unverifiable` (FR-097).
- A tag created with `second_signature_key` holds the carrier as the final line
  of its message. When the carrier cannot be made or does not verify after the
  tag is written, `approval-tag` and `release` fail with the machine error code
  `approval_tag_second_signature_failed` or `release_second_signature_failed`.
  If the temporary folder cannot hold the private copy of the companion signer
  list, then the command writes no tag and fails instead with
  `approval_tag_temporary_folder_unwritable` or
  `release_temporary_folder_unwritable` (FR-037).

## Behavior

The guided Signet route of FR-042 uses the same carrier format. Its enrolled
companion signs the carrier-free tag under `engineering-assurance-second-signature`,
and the primary signs the complete payload including the carrier under `git`.
The request-supplied key and Git tag creation steps below apply to the
request-only signer.

- The command SHALL treat a carrier as well formed only when exactly one line
  of the tag message has the trailer key `Second-Signature`, compared ASCII
  case-insensitively, and that line is the final line of the tag payload, is
  spelled exactly `Second-Signature: <value>` and ends with one LF, and the value
  obeys the format above.
- The command SHALL report `second_signature_bad` for a carrier that is not
  well formed and SHALL NOT start a verifier for it.
- The command SHALL write the signature to a private file as the line
  `-----BEGIN SSH SIGNATURE-----`, the value split into lines of 70 characters
  with a shorter last line, and the line `-----END SSH SIGNATURE-----`, each
  ending with LF.
- The command SHALL run `ssh-keygen -Y verify -f <the run's private allowed-signers file> -I <principal> -n engineering-assurance-second-signature -s <file>`
  with the second-signed payload on standard input, where the principal is the
  one FR-037 or FR-040 mapped for the tag signature, under the process limits
  of FR-036.
- The command SHALL take the second signature as valid only when that run exits
  0 and its standard output holds exactly one complete success record for that
  namespace and principal naming a recognized key type, and SHALL take the key
  type and fingerprint from that record.
- The command SHALL report `unverifiable` with reason `unrecognized_output` when
  the run exits 0 without exactly one such record.
- When the run exits nonzero, the command SHALL decide between
  `second_signature_bad` and `unverifiable` by the reading of the
  [signature verdict machine](../objects/signature-verdict-machine.md), reusing
  the one reading the command makes for its captured allowed-signers bytes.
- The command SHALL report `unverifiable` with reason `ssh_keygen_not_started`,
  `timeout` or `output_exceeded` when the run cannot start, reaches its limit or
  passes its capture bound.
- The command SHALL report `unverifiable` with reason `unrecognized_output` when
  the run ends without an exit status.
- The command SHALL pass the tagger date of the tag to that run as
  `verify-time`, as for the runs that judge the tag signature, so that a tag
  stays verifiable after the second key has expired. When the tagger line holds
  no readable date, it SHALL pass none, and the clock of the run decides. A
  window time without a zone is UTC (FR-037), so the zone of the host does not
  move the window.
- A caller that asks whether the signer may authorize something now SHALL have
  the second signature judged at the time of its run as well (FR-047, FR-109).
- `offline-verify` SHALL judge the second signature at the same date
  ([FR-114](./FR-114-portable-offline-verifier.md)).
- The command SHALL report `second_signature_bad` when the second signature's
  fingerprint equals the tag signature's.
- The command SHALL look for a carrier only in an annotated tag.
- The command SHALL NOT read a carrier from a commit message, a note or the
  tagged commit.
- The command SHALL NOT parse the signature bytes, decode the value or check
  its content beyond the format rules above.
- `approval-tag` and `release` SHALL fix the tagger line before they write the
  tag: they take the committer identity as git itself resolves it (`git var
  GIT_COMMITTER_IDENT`, once) and set `GIT_COMMITTER_NAME`,
  `GIT_COMMITTER_EMAIL` and `GIT_COMMITTER_DATE` in one environment used for
  every later git run of the command that writes or reads the tag. With
  `second_signature_key` or `--second-signature-key` the date is the time the
  command sampled once, as `@<epoch> +0000`.
- They SHALL take the tagger line of the second-signed payload as `tagger `
  followed by the output of `git var GIT_COMMITTER_IDENT` run in that
  environment, without its line end, so the payload holds the identity exactly
  as git formats it for the tag.
- The second-signed payload and the carrier SHALL be built only from a message
  that ends in LF; any other message is refused.
- They SHALL compose the message, build the second-signed payload from the
  target object id, its object type, the tag name, that tagger line and that
  message, sign it with `ssh-keygen -Y sign -n engineering-assurance-second-signature -f <key>`,
  append the carrier line, and then create the tag with `git tag -s` and the
  message stored verbatim, so the tag signature is made last.
- They SHALL give that `ssh-keygen` the terminal only when the request names a
  `gesture` (FR-085) or the command is `release` (with a controlling terminal),
  with a 300 second limit; otherwise the key must sign without a prompt, within
  60 seconds.
- They SHALL run that `ssh-keygen` with a null standard input, in a private
  directory, with no environment but `PATH` (its absolute entries), `HOME` and
  `SSH_AUTH_SOCK`; with the terminal also `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE`
  and `DISPLAY`; without it, `SSH_ASKPASS=/dev/null` and
  `SSH_ASKPASS_REQUIRE=force`, so a key that needs a prompt fails at once and
  nothing reads the terminal.
- They SHALL NOT open the companion key file, pass a passphrase, or put the key
  path or the child's output in a result or an error.
- When they have written the tag, they SHALL verify the second signature of the
  written object against the allowed-signers source above, as above.
- For an SSH tag signature the principal SHALL be the one `ssh-keygen -Y
  find-principals` gives for the tag signature, and its fingerprint the one a
  principal-bound `ssh-keygen -Y verify -n git` run records; for a gitsign tag
  the principal SHALL be the one `find-principals` gives for the second
  signature. Anything but exactly one principal fails the check.
- The command SHALL fail the check when the two fingerprints are equal.
- When that verification fails, they SHALL delete the tag they just wrote and
  fail with the code in Outputs.
- A command SHALL delete a tag ref only by the object id of the tag this run
  wrote. When `git tag -s` fails, it SHALL delete the ref only when the
  payload of the object it names equals the payload this run composed.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-098-CON-1 | A second signature SHALL count toward a set only when it was verified over the second-signed payload of the same resolved tag object whose signature FR-036 or FR-040 verified. | Safety | Test |
| FR-098-CON-2 | No signature parser or decoder is added; the carrier value is only checked against its format and rewrapped. | Architecture | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-098-AC-1 | With OpenSSH 10.4 or later, a tag created by `approval-tag` with a fictional software `ed25519` tag key and an `mldsa44_ed25519` `second_signature_key` holds the carrier as its final line, and `approval-verify` yields `approved` with a `second` signature of key type `mldsa44_ed25519` and `grading.second_signature` `verified`. Without such OpenSSH the test is recorded as not run. | Test |
| FR-098-AC-2 | Changing any byte of the second-signed payload after signing (the tag name, the object id, a trailer value or the subject) and re-signing only the tag yields `second_signature_bad`; changing only the tagger name, email or date and re-signing the tag also yields `second_signature_bad`, so a re-signed tag cannot move `signed_at` or the trail order without the companion key. | Test |
| FR-098-AC-3 | A carrier that is not the final line, is repeated, differs in key case from `Second-Signature: `, has white space, bad padding or a non-base64 character, or exceeds 16384 characters yields `second_signature_bad` and starts no `ssh-keygen` for it. | Test |
| FR-098-AC-4 | A second signature by a key the allowed-signers file does not list for the principal yields `second_signature_bad` with an `ssh-keygen` that reads every entry, and `unverifiable` with reason `unsupported_key_type` with one that cannot read the companion's entry. | Test |
| FR-098-AC-5 | A second signature made by the tag signature's own key yields `second_signature_bad`. | Test |
| FR-098-AC-6 | A gitsign tag whose message carries a valid second signature by the registry principal's enrolled `mldsa44_ed25519` companion yields `tier` `post_quantum_dual`; a carrier added to the message after gitsign signed the tag fails gitsign verification, so the result is not `approved`. | Test (live, ignored by default) |
| FR-098-AC-7 | A commit whose message holds a `Second-Signature` line is graded on its own signature alone and reports `grading.second_signature` `absent`. | Test |
| FR-098-AC-8 | When the second signature cannot be made, or the written tag's second signature does not verify, `approval-tag` deletes only the tag it wrote and fails with `approval_tag_second_signature_failed`; `release` does the same with `release_second_signature_failed`. A temporary folder that cannot hold the private copy of the companion signer list is not this case: no tag is written and the codes are `approval_tag_temporary_folder_unwritable` and `release_temporary_folder_unwritable`. | Test |
| FR-098-AC-9 | Static inspection shows that the carrier is checked only against its format, rewrapped and passed to `ssh-keygen`, with no signature decoding (CON-2). | Inspection |
| FR-098-AC-10 | A second-signature run that exits 0 but prints no success record, or two, yields `unverifiable` with reason `unrecognized_output`, never `second_signature_bad` or `signed_valid`. | Test |
| FR-098-AC-11 | A tag created by `approval-tag` with `second_signature_key` has a tagger line equal byte for byte to the one in the payload its second signature covers. | Test |
| FR-098-AC-12 | A tag of the same name that another writer creates while the command runs, or puts in place of the written one, is still there with its own object id after the command fails. | Test |
| FR-098-AC-13 | The companion `ssh-keygen` sees a null standard input and only the listed environment. With a `gesture`, an askpass program answers a passphrase-protected key and the tag is created. Without one, from a terminal or not, nothing prompts, the caller's askpass is not run and the command fails at once, within 60 seconds; an agent-held key signs. No output holds the passphrase or the key path. | Test |
| FR-098-AC-14 | A message that does not end in LF yields no second-signed payload and no carrier. | Test |
| FR-098-AC-15 | At creation, a second signature by the tag key, and a signing key for which `find-principals` prints two principals (the first entry holding it names both), each fail with the code in Outputs and leave no tag. | Test |
| FR-098-AC-16 | A second signature made now by a key whose `valid-before` passed an hour ago, or whose `valid-after` is an hour ahead, yields `second_signature_bad`, and one whose `valid-before` is an hour ahead, or whose `valid-after` passed an hour ago, is `verified`. Each result is the same with the zone of the command set to UTC, west and east of it, with and without the suffix `Z`, and when `TZDIR` names a folder whose files `UTC` and `UTC0` hold another zone. | Test |
| FR-098-AC-17 | A second signature on a tag dated 2019 by a key whose `valid-before` is in 2020 is `verified`, and one on a tag dated 2021 by the same key yields `second_signature_bad`, for `signature-verify` and for `offline-verify`. | Test |

## Dependencies

- **Upstream**: [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md) for
  the tag payload, process limits and the verdict machine;
  [FR-040](./FR-040-gitsign-sigstore-keyless-commit-and-tag-verification.md) for
  gitsign tags; [FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md)
  and [FR-094](./FR-094-release-command.md) for tag creation.
- **Downstream**: [FR-097](./FR-097-grade-signatures-by-algorithm-under-a-verifier-policy.md)
  grades the set.
