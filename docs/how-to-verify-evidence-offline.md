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
| `temporary_folder_unwritable` | The temporary folder is missing or cannot be written. Your signer list has not been judged. Set the variable above and run the check again. |
| `allowed_signers_invalid` | The signer list is missing or unreadable, or the enrollment or verifier policy file beside it is unreadable or malformed. |
| `allowed_signers_entry_unsupported` | The entry for the key of this signature has an option that the command does not support or cannot read. Correct the entry. |

A damaged line that does not hold the key of this signature is passed over. If the
damaged line was meant for that key, the result is `untrusted_signer`.

The other commands that read a signer list report the same temporary-folder
condition as their own code, for example
`approval_verify_temporary_folder_unwritable`.

## What the signature does not show

Approval tags and release tags are signed with the signer's Git SSH key, or an
approval tag with `gitsign`. They are not signed through Signet yet.

**An expiry date does not stop a backdated tag.** An SSH signature holds no time
that can be trusted. For a key with a `valid-before` date in the signer list, the
command compares that date with the time that the tag itself claims. Whoever still
has the old key can write an earlier time into a new tag, and the result is
`approved`. The result shows this as `"signed_at_source": "tagger_date"` and
`"trusted_at_missing": "ssh_signature"`.

When a key is lost, stolen or retired, do one of these:

- Remove the key from the signer list. The tags that the person made with it
  before are then refused too.
- Keep the key, and accept only tags with a trusted time before the expiry date.
  `offline-verify` reads no timestamp for an SSH tag. Use `approval-verify` with a
  [detached timestamp](how-to-sign-a-change-approval.md#verify-a-detached-timestamp)
  and check `trusted_at`.
