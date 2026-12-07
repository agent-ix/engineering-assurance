---
type: how-to
title: Verify who signed a commit or tag
description: Check an SSH signature on a commit or annotated tag and map the key to a person.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Verify who signed a commit or tag

Check the SSH signature on a commit or an annotated tag, and learn which person
the signing key belongs to.

## Before you start

You need Engineering Assurance, `jq`, Git and the signer's SSH public key, here
`$HOME/.ssh/release.pub`. Run the commands from the root of the repository that
holds the commit.

Follow these steps:

1. Name the people you trust.
2. Verify the commit or the tag.
3. Read the verdict.

## Name the people you trust

The allowed-signers file maps each public key to a person, one
`<person> <public key>` line each. Put double quotes around a name that holds
spaces, as in `"Jane Doe" ssh-ed25519 AAAA...`. Here it trusts one key:

```sh
mkdir -p build
printf 'alice@example.test %s\n' "$(cat "$HOME/.ssh/release.pub")" \
  > build/allowed_signers
```

This example builds the list from a local key file. A verifier should take the
keys from its own trusted `allowed_signers` list, never one the signer supplies.

## Verify a commit

```sh
jq -n --arg repo "$PWD" '{
  protocol: "engineering-assurance.signature-verify-request/v1",
  repository: $repo,
  revision: "HEAD",
  kind: "commit",
  allowed_signers: ($repo + "/build/allowed_signers")
}' > build/signature.json
engineering-assurance signature-verify --request - < build/signature.json \
  | jq '{status, signer, signed_off_meaning}'
```

```json
{
  "status": "signed_valid",
  "signer": {
    "source": "allowed_signers",
    "mapping": "mapped",
    "principal": "alice@example.test"
  },
  "signed_off_meaning": {
    "presence": "present",
    "values": [
      "reviewed"
    ]
  }
}
```

`signed_off_meaning` lists the `Signed-off-meaning:` trailers of the signed
message.

## Verify a tag

Change `kind` and `revision`. To trust a signers file as committed, rather than
as it is on disk, name it as `<revision>:<path>`. This example reads an
`allowed_signers` file committed on `main` and verifies the tag `v1.0.0`:

```sh
jq '.kind = "tag" | .revision = "v1.0.0"
    | .allowed_signers = "main:allowed_signers"' build/signature.json \
  | engineering-assurance signature-verify --request -
```

## Read the verdict

The command exits 0 for every verdict, so check `status`:

| `status` | Meaning |
| --- | --- |
| `signed_valid` | The signature is good and the key maps to a person. |
| `signed_untrusted` | The signature is good, but no listed person holds the key. |
| `signed_bad` | The signature does not match the content. |
| `unsigned` | The object has no signature. |
| `unverifiable` | The check could not be completed; `reason` says why. |

`unverifiable` never means the signature is good. Treat it as at least as
blocking as `signed_bad`.

The reason `unsupported_key_type` means that a signature check failed and your
`ssh-keygen` cannot read a key in the allowed-signers file. An old `ssh-keygen`
fails a correct signature by a newer key type in the same way, so the command
does not report `signed_bad`. A forged signature is not ruled out. Put an
`ssh-keygen` that reads every listed key first on `PATH`, or fix the entry that
no version can read, and verify again.

## Result

You know whether the signature is good and who holds the key. Whether that person
was allowed to sign is your own rule.
