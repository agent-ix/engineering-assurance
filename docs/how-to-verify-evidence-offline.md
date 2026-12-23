# Verify evidence offline

`offline-verify` checks release and assurance evidence on your own machine. It
starts no other program and makes no network request. The request names the
evidence and every trust input, one check per piece of evidence
([FR-114](../spec/functional/FR-114-portable-offline-verifier.md)):

```sh
engineering-assurance offline-verify --request request.json --report report.txt
```

The exit status is 0 when every check is positive, 1 when any check is negative
or refused, and 2 when the request is rejected or the report cannot be written.

## Read what stands behind a positive status

A positive status says that the signature, the signer and the record check out.
It does not say what the signer wrote: the command gives a meaning no
semantics, so a tag whose meaning is `rejected` is still `approved`. Read the
lines below the status before you file the report:

```text
approval-1 [approval-tag] approved
  approval source: signed tag
  approver: alice@example.invalid
  meaning: rejected
  claimed time: 2026-06-01T12:00:00Z (tagger date, the signer's claim)
  trusted time: none (ssh_signature); the claimed time is not attested
  artifact: /srv/evidence/project
```

- `meaning` is printed as written, one line for each, in the order of the tag or
  statement.
- A `release-attestation` check states the approval of the release tag and, when
  the approvals are retained, of each approval statement. A `receipt` check
  states each approval statement, with the approver's name and role.
- A `signed-response` check states what was signed. A response carries no
  signing time: the request window is judged at the `evaluation_time` that your
  request supplies.
- A `signed-package` check states no approval: a package signature is not one.

A character that could hide or reorder text, such as a text-direction mark, is
printed as an escape such as `\u{202e}`.

### A claimed time can be backdated

The claimed time is the tagger date, which the signer's machine writes. A
`valid-before` on an allowed-signers line does not stop a backdated tag: the
window is applied at that claimed date, so a tag made today with an earlier date
is `approved`. What stops it is a trusted time, one that a service other than the
signer attested, such as the transparency log of a `gitsign` signature. Where the
report says `the claimed time is not attested`, establish the time by other
means, and remove a key that must no longer sign from the signer list.

## What a positive answer leaves open

- **The meaning.** The command does not judge it. An approval that says
  `rejected` is positive.
- **The date.** A claimed time is the signer's word (see above).
- **A later revocation.** The command knows only the signer inputs your request
  names. It does not learn that a key or identity was revoked since you got
  them. When you remove a key from the signer list, its signatures are no longer
  accepted, including ones made before.
- **Failed tests.** An `approval-tag` or `signed-response` check looks at no test
  result. A `verified` receipt can hold test results with warnings. A
  `release-attestation` check relies on the verification summary the pinned
  workflow signed as `PASSED`; it does not judge the test result statement
  again.

## Give it a writable temporary folder

An `approval-tag` or `release-attestation` check keeps a private copy of your
signer list in the temporary folder while it runs. On a locked-down or read-only
machine, point the command at a folder you can write:

| Host | Variable |
| --- | --- |
| Linux, macOS | `TMPDIR` |
| Windows | `TMP`, or `TEMP` when `TMP` is not set |

```sh
TMPDIR="$HOME/scratch" engineering-assurance offline-verify --request request.json
```

```powershell
$env:TMP = "$HOME\scratch"
engineering-assurance offline-verify --request request.json
```

The folder must exist.

## Refusals about the signer list

| Code | What to do |
| --- | --- |
| `temporary_folder_unwritable` | The temporary folder is missing or cannot be written. Your signer list has not been judged. Set the variable above and run the check again. |
| `allowed_signers_invalid` | The signer list, or the enrollment or verifier policy file beside it, is missing, unreadable or malformed. |

The other commands that read a signer list report the same temporary-folder
condition as their own code, for example
`approval_verify_temporary_folder_unwritable`.
