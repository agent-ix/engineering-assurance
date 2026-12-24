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

## Write the request

This request checks one signed approval tag of a change
([sign a change approval](how-to-sign-a-change-approval.md)). For a release, see
[Check a signed release tag](#check-a-signed-release-tag). Use absolute paths.

```json
{
  "protocol": "portable-evidence-check/v1",
  "checks": [
    {
      "id": "approval-1",
      "route": "approval-tag",
      "artifact": "/srv/evidence/project",
      "trust": {
        "tag": "approval/CA-001/1",
        "record_id": "CA-001",
        "record_digest": "sha256:<64 hex characters>",
        "allowed_signers_path": "/srv/evidence/allowed_signers"
      }
    }
  ]
}
```

For a change approval, `record_digest` is `sha256:` followed by the SHA-256 of
the record file you hold,
such as `spec/evidence/change-assurance/records/CA-001/1.json`. `sha256sum`
prints the hex digits. Never copy the value from the tag's
`Approved-Record-Digest` trailer: the command only compares your value with that
trailer. It does not read the record file.

Take `allowed_signers` from your own trusted list, not from the sender. The other
routes are `signed-response`, `receipt`, `release-attestation` and
`signed-package`. The fields of each are in
[`offline-evidence.tsp`](../typespec/offline-evidence.tsp).

The user who runs the command must own the Git repository. A copy that belongs to
another user, for example one on a USB stick, in a mounted folder or unpacked as
root, is refused `local_repository_unavailable`: Git does not open a repository
that another user owns. Run the command as the owner (in a container, pass
`--user <uid>:<gid>`), or give your own copy to the user who runs it:

```sh
sudo chown -R "$(id -u):$(id -g)" /srv/evidence/project
```

## Check a signed release tag

A release tag is checked with the `approval-tag` route. You need a clone of the
project that holds the tag, and your own `allowed_signers` file. It has one line
for each signer, with an email address and that person's public key:

```text
alice@example.invalid ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA...
```

1. In the clone, read the record at the release commit. Replace `v1.0.0` with
   your tag:

   ```sh
   cd /srv/evidence/project
   tag=v1.0.0
   git rev-parse "$tag^{commit}:release/$tag.md"
   git show "$tag^{commit}:release/$tag.md"
   ```

   The first command prints the object id of the record file. The second prints
   the record, with its `id` and `decision_owner`.

   `engineering-assurance release` writes the record to `release/<tag>.md`. A
   release [made by hand](how-to-release.md#by-hand) can use another path, such as
   `release/REL-1.md`. `git show --name-only --format= "$tag^{commit}"` lists the
   files that the release commit adds.

2. Save this request as `release.json`:

   ```json
   {
     "protocol": "portable-evidence-check/v1",
     "checks": [
       {
         "id": "release-1",
         "route": "approval-tag",
         "artifact": "/srv/evidence/project",
         "trust": {
           "tag": "v1.0.0",
           "record_id": "REL-1",
           "record_digest": "git-blob:<object id>",
           "allowed_signers_path": "/srv/evidence/allowed_signers"
         }
       }
     ]
   }
   ```

   Set `tag` to your tag, and fill in the two record fields:

   | Field | Value |
   | --- | --- |
   | `record_id` | The record's `id`, such as `REL-1766570000`. |
   | `record_digest` | `git-blob:` and the object id from step 1. |

   Take both from step 1, not from the trailers of the tag.

   A `record_digest` that starts with `git-blob:` makes the command grade the
   signature with the `release` rule of your verifier policy, as `release-verify`
   does. Release 0.20.0 still grades a release tag with the `change_approval` rule in
   the offline check, so use [`release-verify`](how-to-release.md#by-hand) there.

3. Run the check:

   ```sh
   engineering-assurance offline-verify --request - --report release-report.txt < release.json
   ```

   A good release exits 0, and `release-report.txt` holds these lines among others:

   ```text
   release-1 [approval-tag] approved
     approver: alice@example.invalid
     meaning: approved for release
   ```

   Version 0.20.0 prints the status line but not the `approver` and `meaning`
   lines. With 0.20.0, read `approver` and `meaning` in the JSON result that the
   command prints, under `checks[].outcome.result`.

4. Read `meaning`, and compare `approver` with the `decision_owner` of the
   record. The command does neither. With 0.20.0, take both from
   `checks[].outcome.result` in the JSON result.

## Read what stands behind a positive status

A positive status says that the signature, the signer and the record check out.
It does not say what the signer wrote: the command gives a meaning no
semantics, so a tag whose meaning is `rejected` is still `approved`. Read the
lines below the status before you file the report.
Version 0.20.0 does not print the approver, meaning, time and revocation lines,
so in its report a `rejected` tag reads as `approved`. With 0.20.0, read
`approver` and `meaning` in the JSON result of the approval-tag check, under
`checks[].outcome.result`. Later versions print the lines, as here:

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
- A `receipt` check states the signed test result of the newest receipt, and each
  warned and failed test. A `release-attestation` check states the test result of
  the release, and also the receipt's when that is not a clean pass. A receipt
  whose result is `WARNED` is still `verified`; its JSON result holds that test
  result too, as `test_results`.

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
- **The release rules.** An `approval-tag` check of a release tag does not check
  what the release commit changes. [`release-verify`](how-to-release.md#by-hand)
  does.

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
