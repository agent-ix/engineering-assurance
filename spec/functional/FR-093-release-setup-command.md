---
id: FR-093
title: "Set up a maintainer's release signing key, trust entry and git signing configuration with one command"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-042"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-094"
    type: "references"
---

# FR-093: Set up a maintainer's release signing key, trust entry and git signing configuration with one command

## Description

Tracked by Linear EA-192. The `release-setup` command prepares one maintainer to sign release tags in one repository, once. It takes arguments, not a request document:

`engineering-assurance release-setup [--key-type <type>] [--key <path>] [--principal <email>] [--reuse]`

`--key-type` defaults to `ed25519-sk`, a hardware-backed key. `--key` defaults to `~/.ssh/release`. `--principal` defaults to the repository's git `user.email`. The command runs in the current git repository and does four things.

1. It makes the key. Without `--reuse` it runs `ssh-keygen -t <key-type> -O resident -O verify-required -f <key>` with the terminal in the foreground, so a touch or PIN prompt reaches the person, and it refuses when the key file exists. The key type is passed to `ssh-keygen` unchanged: the command holds no list of key types, so a type `ssh-keygen` gains later (including a post-quantum one) works with no change here. With `--reuse` it makes no key and reads the existing public key `<key>.pub`; it refuses when that file is absent.
2. It adds the line `<principal> <key type> <public key>` (the comment of the public key file is not kept) to `.engineering-assurance/allowed_signers`, the default trust source of [FR-094](./FR-094-release-command.md) and of the release attestation workflow ([FR-070](./FR-070-release-and-receipt-workflow-files.md)). It creates the file when it is absent and adds nothing when the same line is already there.
3. It sets the repository-local git configuration `gpg.format=ssh` and `user.signingkey=<key>`, then checks that the configuration can sign a tag that `approval-verify` verifies, with the check of [FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md).
4. It prints one JSON line, protocol `engineering-assurance.release-setup-result/v1`, that names what it did: `key`, `public_key`, `key_generated`, `key_passphrase`, `principal`, `allowed_signers` (the path) with `allowed_signers_change` (`added` or `present`) and the two git settings.

The command commits nothing. The change to `allowed_signers` reaches the protected branch through an ordinary pull request, so the trust entry is reviewed like any other policy change.

## Behavior

- The command SHALL pass `--key-type` to `ssh-keygen` as the value of `-t`, unchanged and without checking it against any list.
- The command SHALL run `ssh-keygen` with the terminal in the foreground, from the absolute entries of `PATH`.
- The command SHALL, when it makes a key, first create the directory of the key file, readable by the owner only, if it does not exist, and refuse with `release_setup_io_failed`, naming that directory, when it cannot.
- The command SHALL check the private key file of the key it makes, or reuses, with `ssh-keygen -y -P "" -f <key>` and report `key_passphrase` as `none` (the file opens with an empty passphrase), `set` (`ssh-keygen` rejects the empty passphrase) or `unknown` (the check gave neither answer, for example because there is no private key file).
- When `key_passphrase` is `none` or `unknown`, the command SHALL say so on standard error directly after the check, so that a later refusal does not lose it, naming the key file and the `ssh-keygen -p -f <key>` command that sets a passphrase. It SHALL NOT refuse for this reason: a person can choose a key without a passphrase at the `ssh-keygen` prompt, and a security-key file needs the security key with or without one.
- The command SHALL refuse to overwrite an existing key file when `--reuse` is absent.
- The command SHALL refuse with `release_setup_key_missing` when `--reuse` is given and the public key file is absent.
- The command SHALL refuse with `release_setup_principal_missing` when neither `--principal` nor `user.email` gives a principal, and with `release_setup_principal_invalid` for a principal that is empty or holds whitespace, a comma or a control character.
- The command SHALL add the allowed-signers line at most once.
- The command SHALL set only `gpg.format` and `user.signingkey`, in the repository-local configuration.
- The command SHALL NOT commit, push or create any ref.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-093-CON-1 | The command SHALL contain no list of key types. | Architecture | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-093-AC-1 | With `--reuse` and an existing software `ed25519` key, the command adds `<principal> <type> <key>` to a missing `.engineering-assurance/allowed_signers`, sets `gpg.format=ssh` and `user.signingkey=<key>` in the repository configuration, and prints the result; a second run reports `allowed_signers_change` `present` and leaves the file byte-identical. | Test |
| FR-093-AC-2 | Without `--reuse`, the command runs `ssh-keygen -t <key-type> -O resident -O verify-required -f <key>` with the exact arguments for an arbitrary key-type string, here one no OpenSSH release knows, and the stand-in program receives it unchanged; an existing key file is refused and left untouched. | Test |
| FR-093-AC-3 | `--reuse` with an absent public key file yields `release_setup_key_missing`; no principal yields `release_setup_principal_missing`; an invalid principal yields `release_setup_principal_invalid`; none of them changes the allowed-signers file or the git configuration. | Test |
| FR-093-AC-4 | Static inspection shows no list of key types in the command. | Inspection |
| FR-093-AC-5 | In a home without `~/.ssh`, `release-setup` creates the directory with mode 0700 and makes the key. | Test |
| FR-093-AC-6 | With no terminal, a key that `ssh-keygen` makes with an empty passphrase yields `key_passphrase` `none` and a warning on standard error that names the key file and `ssh-keygen -p -f`; a key made with a passphrase yields `set` and no warning. With `--reuse`, a key without a passphrase yields `none` and the warning, and a public key with no private key file yields `unknown` and a warning. The warning also appears when a later step refuses. | Test |

## Dependencies

- **Upstream**: [FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md), [FR-047](./FR-047-release-record-and-signed-release-tag.md).
- **Downstream**: [FR-094](./FR-094-release-command.md).
