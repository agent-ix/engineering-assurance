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
  - target: "ix://agent-ix/engineering-assurance/FR-097"
    type: "references"
---

# FR-098: Carry a second signature in the tag message, covered by the tag signature

## Description

No security key makes a post-quantum SSH signature today. An approval that must
survive a broken 256-bit curve therefore needs a second signature from a
software `mldsa44_ed25519` key beside the signature that shows the person was
present. Engineering Assurance SHALL carry that second signature in the message
of the annotated tag, so the tag's own signature, made last by the hardware key
or by gitsign, covers it. A forger then needs both a classical break, or the
hardware key, and the passphrase-protected software key.

The second signature is an OpenSSH signature over the tag's payload without its
tagger line and without the carrier line. It binds the tagged object id, the
object type, the tag name and every other line of the message, including the
record, checkpoint or release trailers. It does not cover the tagger date,
which remains the signer's own claim covered by the tag signature alone.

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
  signature block removed) with the header line that begins `tagger ` removed
  when present, and with the carrier line removed. For an approval tag created
  by `approval-tag` the payload is therefore `object <id>`, `type <type>`,
  `tag <name>`, an empty line and the message without the carrier.
- For signing: the optional `approval-tag` request member `second_signature_key`
  and the `release` option `--second-signature-key`, each an absolute path to a
  key file that `ssh-keygen -Y sign -f` accepts.

## Outputs

- No new result member. The second signature's observations appear in
  `grading.signatures` with role `second`, and `grading.second_signature` is
  `absent`, `verified`, `bad` or `unverifiable` (FR-097).
- A tag created with `second_signature_key` holds the carrier as the final line
  of its message. When the carrier cannot be made or does not verify after the
  tag is written, `approval-tag` and `release` fail with the machine error code
  `approval_tag_second_signature_failed` or `release_second_signature_failed`.

## Behavior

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
- The command SHALL report `second_signature_bad` when the second signature's
  fingerprint equals the tag signature's.
- The command SHALL look for a carrier only in an annotated tag.
- The command SHALL NOT read a carrier from a commit message, a note or the
  tagged commit.
- The command SHALL NOT parse the signature bytes, decode the value or check
  its content beyond the format rules above.
- `approval-tag` with `second_signature_key`, and `release` with
  `--second-signature-key`, SHALL compose the message, build the second-signed
  payload from the target object id, its object type, the tag name and that
  message, sign it with `ssh-keygen -Y sign -n engineering-assurance-second-signature -f <key>`,
  append the carrier line, and then create the tag with `git tag -s` and the
  message stored verbatim, so the tag signature is made last.
- They SHALL give that `ssh-keygen` the terminal only when the request names a
  `gesture` (FR-085) or the command is `release`; otherwise the key must sign
  without a prompt.
- When they have written the tag, they SHALL verify its second signature against
  the caller's allowed-signers file as above.
- When that verification fails, they SHALL delete the tag they just wrote and
  fail with the code in Outputs.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-098-CON-1 | A second signature SHALL count toward a set only when it was verified over the second-signed payload of the same resolved tag object whose signature FR-036 or FR-040 verified. | Safety | Test |
| FR-098-CON-2 | No signature parser or decoder is added; the carrier value is only checked against its format and rewrapped. | Architecture | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-098-AC-1 | With OpenSSH 10.4 or later, a tag created by `approval-tag` with a fictional software `ed25519` tag key and an `mldsa44_ed25519` `second_signature_key` holds the carrier as its final line, and `approval-verify` yields `approved` with a `second` signature of key type `mldsa44_ed25519` and `grading.second_signature` `verified`. Without such OpenSSH the test is recorded as not run. | Test |
| FR-098-AC-2 | Changing any byte of the second-signed payload after signing (the tag name, the object id, a trailer value or the subject) and re-signing only the tag yields `second_signature_bad`; changing only the tagger date and re-signing the tag keeps the second signature valid. | Test |
| FR-098-AC-3 | A carrier that is not the final line, is repeated, differs in key case from `Second-Signature: `, has white space, bad padding or a non-base64 character, or exceeds 16384 characters yields `second_signature_bad` and starts no `ssh-keygen` for it. | Test |
| FR-098-AC-4 | A second signature by a key the allowed-signers file does not list for the principal yields `second_signature_bad` with an `ssh-keygen` that reads every entry, and `unverifiable` with reason `unsupported_key_type` with one that cannot read the companion's entry. | Test |
| FR-098-AC-5 | A second signature made by the tag signature's own key yields `second_signature_bad`. | Test |
| FR-098-AC-6 | A gitsign tag whose message carries a valid second signature by the registry principal's `mldsa44_ed25519` key yields `tier` `post_quantum_dual`; a carrier added to the message after gitsign signed the tag fails gitsign verification, so the result is not `approved`. | Test (live, ignored by default) |
| FR-098-AC-7 | A commit whose message holds a `Second-Signature` line is graded on its own signature alone and reports `grading.second_signature` `absent`. | Test |
| FR-098-AC-8 | When the second signature cannot be made, or the written tag's second signature does not verify, `approval-tag` deletes only the tag it wrote and fails with `approval_tag_second_signature_failed`; `release` does the same with `release_second_signature_failed`. | Test |
| FR-098-AC-9 | Static inspection shows that the carrier is checked only against its format, rewrapped and passed to `ssh-keygen`, with no signature decoding (CON-2). | Inspection |

## Dependencies

- **Upstream**: [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md) for
  the tag payload, process limits and the verdict machine;
  [FR-040](./FR-040-gitsign-sigstore-keyless-commit-and-tag-verification.md) for
  gitsign tags; [FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md)
  and [FR-094](./FR-094-release-command.md) for tag creation.
- **Downstream**: [FR-097](./FR-097-grade-signatures-by-algorithm-under-a-verifier-policy.md)
  grades the set.
