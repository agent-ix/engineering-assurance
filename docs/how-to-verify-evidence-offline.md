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
| `temporary_folder_unwritable` | The temporary folder is missing or cannot be written. Your signer list has not been judged. Set the variable above and run the check again. Version 0.20.0 reports `allowed_signers_invalid` for this. |
| `allowed_signers_invalid` | The signer list is missing or unreadable, or the enrollment or verifier policy file beside it is unreadable or malformed. With version 0.20.0, check the temporary folder first. |
| `allowed_signers_entry_unsupported` | The command cannot use the entry for the key of this signature, although OpenSSH may accept it. Give each key one entry, with a plain principal: no wildcard and no quotes. Two entries for one key with different principals, an entry without a principal, and an option that the command does not support or cannot read are refused too. |

A damaged line that does not hold the key of this signature is passed over. If the
damaged line was meant for that key, the result is `untrusted_signer`.

After version 0.20.0, the other commands that read a signer list report the same
temporary-folder condition as their own code, for example
`approval_verify_temporary_folder_unwritable`.

## A commit with more than one receipt

The receipt note of a commit can hold more than one receipt, for example after the
workflow ran again. The newest one counts: the one whose signed summary states the
latest time. If its change record or test result is damaged, the result is
`signature_invalid`. The command does not fall back to an older receipt. Versions up to
0.20.0 do, so check a receipt again that such a version reported as `verified` or
`verified_failed`.

`unverified_group` means that the note holds a verified receipt and another one whose
summary does not verify. The time in that summary is not proven, so nobody can tell
whether it is newer. The report names it:

```text
receipt [receipt] unverified_group
  refused group: sha256:<digest>, signature_invalid, states the time <time>
```

1. Fetch `refs/notes/assurance-receipts` from the project again, and read a fresh trusted
   root. A trusted root that lacks a newer certificate authority refuses the receipts
   signed under it.
2. If the result stays, ask the project where the named receipt comes from. A receipt
   made before the repository was renamed, or before a private repository became public,
   does not verify under the present identity.
3. Do not remove the lines yourself to get a positive result.

Two limits follow from how a note is stored:

- Whoever can write the note can add a receipt that does not verify, and so stop a good
  receipt from verifying. The check fails closed.
- Whoever can write the note can also remove a whole receipt. The note alone does not
  show that, neither to this command nor to `receipt-verify`. If it matters which receipt
  is the last one, compare with the workflow runs of the project.

## A release whose tests did not pass

`release_tests_not_passed` means that every signature of the set verifies, but the signed
test result is not a clean pass: its result is not `PASSED`, or it names a failed or
warned test. The report states the result and the tests. A signed summary that says
`PASSED` does not change this. Versions up to 0.20.0 rely on the summary and do not read
the test result, so check a release again that such a version reported as `verified`.

A receipt is different, because it records what happened to a commit. It stays `verified`
when its test result is `WARNED`. The JSON result then holds that test result as
`test_results`. A release that is verified over such a receipt stays `verified`
too: its result holds the same `test_results`, and the report names the receipt's
test result and warned tests.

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

- Remove the key from the signer list. The tags that the person made with it
  before are then refused too.
- Keep the key for the tags made before:
  1. Set `valid-before` in the signer list to a time before the key was lost or
     stolen, or to the time when it was retired. With a later date, or none, a thief
     can sign a new tag and get a real timestamp for it.
  2. Accept only tags with a trusted time before that date. `offline-verify` reads no
     timestamp for an SSH tag. Use `approval-verify` with a
     [detached timestamp](how-to-sign-a-change-approval.md#verify-a-detached-timestamp)
     and compare `trusted_at` with the date yourself. The command does not.
