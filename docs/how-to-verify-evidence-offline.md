# Verify evidence offline

`offline-verify` checks release and assurance evidence on your own machine. It
starts no other program and makes no network request. The request names the
evidence and every trust input, one check per piece of evidence
([FR-114](../spec/functional/FR-114-portable-offline-verifier.md)):

```sh
engineering-assurance offline-verify --request - --report report.txt < request.json
```

`--request` takes the JSON text itself, or `-` to read it from standard input. It
does not take a file name.

The exit status is 0 when every check is positive, 1 when any check is negative
or refused, and 2 when the request is rejected or the report cannot be written.
An existing report with other content is not replaced, so use a new name for each
run.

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
  revocation: not checked; the request names no revoked-keys file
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
- A `receipt` and a `release-attestation` check state each signed test result,
  and each warned and failed test. A receipt whose result is `WARNED` is still
  `verified`; its JSON result holds the test results too, as `test_results`.

The JSON result of a `receipt` or `release-attestation` check does not hold the
approver, the meaning or a time. Only the report shows them, so ask for one with
`--report`.

A character that could hide or reorder text, such as a text-direction mark, is
printed as an escape such as `\u{202e}`: controls, line separators,
text-direction marks, zero-width and tag characters.

## What a positive answer leaves open

- **The meaning.** The command does not judge it. An approval that says
  `rejected` is positive.
- **The date.** A claimed time is the signer's word
  ([What the signature does not show](#what-the-signature-does-not-show)).
- **A later revocation.** The command knows only the signer inputs and the
  revoked-keys file your request names. It does not learn that a key or identity
  was revoked since you got them.
- **Failed tests.** An `approval-tag` or `signed-response` check looks at no test
  result.

## Name the revoked keys

The online checks take revoked keys from the file that git's
`gpg.ssh.revocationFile` names. `offline-verify` reads no git configuration:
name the file in the `trust` inputs of an `approval-tag` or
`release-attestation` check.

```json
"trust": { "revoked_keys_path": "/srv/evidence/revoked_keys" }
```

Ask whoever gave you the signer list whether such a file exists, or run
`git config gpg.ssh.revocationFile` in a clone that verifies these tags. The
file is a list of public keys, one per line, or a KRL written by
`ssh-keygen -k`. A check signed by a named key is refused
`signing_key_revoked`. Without the file, the report says that revocation was not
checked.

| Code | What to do |
| --- | --- |
| `revoked_keys_unreadable` | The path is not an absolute path to a readable file. |
| `revoked_keys_empty` | The list names no key, or the KRL has no section. Leave the input out if no key is revoked. |
| `revoked_keys_invalid` | A line of the list is not a public key. |
| `revoked_keys_krl_invalid` | The KRL is truncated or damaged, or uses a section or version the command does not know. |

A KRL cut exactly between two sections cannot be told from a whole one: the
format has no section count and no end marker. Compare the SHA-256 the report
states for the file with the one its source gives. A `signed-response` check
takes no revoked-keys file, and its report says that revocation was not checked.

## Give it a writable temporary folder

An `approval-tag` or `release-attestation` check keeps a private copy of your
signer list in the temporary folder while it runs. On a locked-down or read-only
machine, point the command at a folder you can write:

| Host | Variable |
| --- | --- |
| Linux, macOS | `TMPDIR` |
| Windows | `TMP`, or `TEMP` when `TMP` is not set |

```sh
TMPDIR="$HOME/scratch" engineering-assurance offline-verify --request - < request.json
```

In PowerShell 7:

```powershell
$env:TMP = "$HOME\scratch"
Get-Content -Raw request.json | engineering-assurance offline-verify --request -
```

The folder must exist.

## Refusals about the signer list

| Code | What to do |
| --- | --- |
| `temporary_folder_unwritable` | The temporary folder is missing or cannot be written. Your signer list has not been judged. Set the variable above and run the check again. Version 0.20.0 reports `allowed_signers_invalid` for this. |
| `allowed_signers_invalid` | The signer list is missing or unreadable, or the enrollment or verifier policy file beside it is unreadable or malformed. With version 0.20.0, check the temporary folder first. |
| `allowed_signers_entry_unsupported` | The command cannot use the entry for the key of this signature, although OpenSSH may accept it. Give each key one entry, with a plain principal: no wildcard and no quotes. Two entries for one key with different principals, an entry without a principal, and an option that the command does not support or cannot read are refused too. |

A damaged line that does not hold the key of this signature is passed over. If the
damaged line was meant for that key, the result is `untrusted_signer`.

After version 0.20.0, the other commands that read a signer list report the same
temporary-folder condition as their own code, for example
`approval_verify_temporary_folder_unwritable`.

## What the signature does not show

The released command signs approval tags and release tags with the signer's Git SSH
key, or an approval tag with `gitsign`. It does not sign through Signet. Only a
command built with the feature `guided-approval` signs an approval tag that way.

**An expiry date does not stop a backdated tag.** An SSH signature holds no time
that can be trusted. For a key with a `valid-before` date in the signer list, the
command compares that date with the time that the tag itself claims. Whoever still
has the old key can write an earlier time into a new tag, and the result is
`approved`. The result shows this as `"signed_at_source": "tagger_date"` and
`"trusted_at_missing": "ssh_signature"`.

When a key is lost, stolen or retired, do one of these:

- Remove the key from the signer list, or name it in the revoked-keys file
  ([Name the revoked keys](#name-the-revoked-keys)). The tags that the person
  made with it before are then refused too.
- Keep the key for the tags made before:
  1. Set `valid-before` in the signer list to a time before the key was lost or
     stolen, or to the time when it was retired. With a later date, or none, a thief
     can sign a new tag and get a real timestamp for it.
  2. Accept only tags with a trusted time before that date. `offline-verify` reads no
     timestamp for an SSH tag. Use `approval-verify` with a
     [detached timestamp](how-to-sign-a-change-approval.md#verify-a-detached-timestamp)
     and compare `trusted_at` with the date yourself. The command does not.
