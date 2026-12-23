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
