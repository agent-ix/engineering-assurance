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

An entry can limit when its key counts, with `valid-after` and `valid-before`
between the person and the key:

```text
alice@example.test valid-after="20300101Z",valid-before="20310101120000Z" ssh-ed25519 AAAA...
```

Engineering Assurance reads a time without a zone as UTC, on every host. OpenSSH
and Git read it in the local time of the host when you run them yourself. Write
the `Z`, so that all tools agree. OpenSSH before 9.1 does not know the `Z` and
ignores an entry that has one; there, omit it and set `TZ=UTC0` for your own runs.

This example builds the list from a local key file. A verifier takes the keys
from a list it trusts: a `<revision>:<path>` whose revision it has reviewed, or
a file it holds outside the repository being verified. Never name the branch or
change you are verifying, because its author could then change who is trusted
and how strong a signature must be.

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

## Set how strong a signature must be

Every `signed_valid` signature by a mapped signer is graded by its key type.
With no policy file, every key type except `rsa` and `dsa` passes. To ask for
more, put `<allowed-signers-path>.verifier-policy.json` beside the signers file,
in the same commit for a `<revision>:<path>` source:

```json
{
  "protocol": "engineering-assurance.verifier-policy/v1",
  "default_rule": {
    "accepted_key_types": ["ed25519", "ed25519_sk", "ecdsa384_sk", "mldsa44_ed25519"],
    "minimum_tier": "classical_256",
    "require_post_quantum": false
  },
  "kind_rules": [
    {
      "kind": "release",
      "rule": {
        "accepted_key_types": ["ed25519_sk", "ecdsa384_sk", "mldsa44_ed25519"],
        "minimum_tier": "classical_256",
        "require_post_quantum": true
      }
    }
  ],
  "cut_over": "2030-01-01T00:00:00Z"
}
```

- `accepted_key_types` takes `ed25519`, `ed25519_sk`, `ecdsa`, `ecdsa_sk`,
  `ecdsa384_sk` and `mldsa44_ed25519`.
- `minimum_tier` is `classical_256` or `classical_384`. An `ecdsa384_sk` key is
  `classical_384`, `mldsa44_ed25519` is above it and the other accepted types
  are `classical_256`.
- A kind rule replaces the default rule for one use: `change_approval`
  (`approval-verify` and `approval-trail`), `release` (`release-verify`),
  `proof_checkpoint` (`proof-checkpoint-verify`) or `risk_rating`
  (`rating-acceptance`). A `signature-verify` request may name one in
  `approval_kind`.
- `cut_over` postpones `require_post_quantum`, and nothing else, until that UTC
  instant. A key type outside the list and a tier below the minimum are refused
  before and after it. While the requirement is postponed, the result says what
  it will be in `grading.status_after_cut_over`.

A policy file that is present and breaks a rule, is a symlink or is a directory
stops the command with its `allowed_signers_invalid` error.

Anyone who can change the trust source can delete the policy file and the
enrollment file, and later runs then grade with neither. Keep the trust source
at a revision you have reviewed, never at the change under review.

### Tags with a second signature

An annotated tag can carry a second signature as the last line of its message,
`Second-Signature: <base64>`. The tag signature covers that line, and the second
signature covers everything else in the tag. A commit carries none.
`approval-tag` and `release` [create one](how-to-sign-a-change-approval.md#add-a-second-signature).

The command verifies it with `ssh-keygen` against the same allowed-signers
source, for the person who signed the tag:

- List the second key for that person. An entry with a `namespaces=` option must
  include `engineering-assurance-second-signature`.
- Only the person's enrolled `companion` key raises the tier. With such a key
  of type `mldsa44_ed25519` the tag reaches `post_quantum_dual`. A second
  signature by a key with no companion entry is verified and reported, and
  adds no strength.
- The second key is judged at the date the tag claims, as the first one is, so a
  tag stays valid after that key has expired.
- An `mldsa44_ed25519` key needs an `ssh-keygen` of OpenSSH 10.4 or later;
  an older one gives `unverifiable`.
- When the enrollment names a `companion` for the person, each of their tags
  needs a second signature by that key.

`grading.second_signature` is `absent`, `verified`, `bad` or `unverifiable`.

### What a cut-over rests on

An SSH signature carries no time that can be trusted, so it is graded at the
clock of the verifying host. `approval-verify` grades a gitsign tag at the
transparency-log (Rekor) time it verifies for it. Every gitsign signature grades
`classical_256`, and the Rekor time is P-256 evidence: the log key, the
certificate transparency key and the signing key are all ECDSA P-256. It does
not survive a P-256 break, because whoever breaks P-256 can make an entry with
an earlier time. If approvals must survive that, set `require_post_quantum` with
no `cut_over`.

## Read the verdict

The command exits 0 for every verdict, so check `status`:

| `status` | Meaning |
| --- | --- |
| `signed_valid` | The signature is good and the key maps to a person. |
| `signed_untrusted` | The signature is good, but no listed person holds the key. |
| `signed_bad` | The signature does not match the content. |
| `unsigned` | The object has no signature. |
| `unverifiable` | The check could not be completed; `reason` says why. |
| `key_type_mismatch` | The key is of another type than its enrollment records. |
| `role_mismatch` | The key is enrolled for another person or role. |
| `second_signature_missing` | The signer has an enrolled second key and the tag has no second signature. |
| `second_signature_bad` | The second signature is malformed, rejected or made by the first key. |
| `weak_algorithm` | The rule does not accept the key type. |
| `below_policy` | The key is below the rule's minimum tier. |
| `post_quantum_missing` | The rule requires a post-quantum signature and there is none. |

Only `signed_valid` is acceptable. A graded verdict names the signer, and its
`grading` member shows the rule, the policy digest, the instant and the key type
that decided it. One `unverifiable` reason comes from grading:
`key_type_unobserved`, when the verifying program reported no single key for the
signature.

`unverifiable` never means the signature is good. Treat it as at least as
blocking as `signed_bad`.

The reason `unsupported_key_type` means that a signature check failed and your
`ssh-keygen` cannot read a key in the allowed-signers file. An old `ssh-keygen`
fails a correct signature by a newer key type in the same way, so the command
does not report `signed_bad`. A forged signature is not ruled out. Put an
`ssh-keygen` that reads every listed key first on `PATH`, or fix the entry that
no version can read, and verify again.

The reason `tag_name_mismatch` means that the name inside the signed tag is not
the name you asked for, or that the tag does not have the standard header.
Nothing is verified for the requested name. Treat it like any other
`unverifiable`.

## Result

You know whether the signature is good and who holds the key. Whether that person
was allowed to sign is your own rule.
