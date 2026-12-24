# Session: make a first signed release from the guide alone

For a person from another team who did not build the product. You take a real
repository of yours to its first signed release with the guide
[First signed release from an existing repository](first-signed-release.md), and
a second computer or account confirms it.

Use only this page, the guide and what the guide links. Do not ask the people who
built it. A question that you would have asked is a finding: write it down, and go
on if you can.

This page does not repeat the commands of the guide, because the session tests
the guide. It says which step comes when, what you should see, and what to write
down.

## Before you start

You need:

- a repository that your team owns and may release, with a test that passes;
- a new tag name for it. Work in a full clone that you can throw away;
- a person who owns the release decision. That can be you;
- Rust, Node.js, `jq`, Git and an OpenSSH that the guide accepts;
- a second computer, or a second account on the same one, for step 7. It needs
  Rust, `jq`, Git and OpenSSH too.

Do not put names, findings or files of your repository into this public
repository.

Write down the versions before you begin:

```sh
engineering-assurance --version
quoin --version
"$QUOIN_0_46" --version
quire --version
ix-flow --version
git --version
ssh -V
```

Expected, after the installation of step 1: the releases of the
[version table](first-signed-release.md#versions-this-guide-uses). The exact
wording of each line: to be filled from the slot run. If a release differs from
the table, stop: you would test something else.

## The steps

The expected results come from the
[recorded run of 2026-12-21](first-value-rehearsal-result.md), which a script made
on a fictional library with older releases, and from its test
`tests/first_value_rehearsal.rs`. That run had one requirement, `FR-001-AC-1`, and
one test. With your repository, names and numbers differ. The output with the
releases of the table: to be filled from the slot run.

Write down the start time.

| Step | In the guide | You should see |
| --- | --- | --- |
| 1. Install | [Before you begin](first-signed-release.md#before-you-begin), and the README it links | Each command ends without an error; the versions match the table |
| 2. Take stock | [Inventory before writing](first-signed-release.md#1-inventory-before-writing) | `targetRepo` is your repository, `installedModuleVersion` is `0.9.0`: the module of release 0.20.0 still calls itself that. From the next release on, it is the release in the table. In the recorded run the skill then answered `no-applicable-work`, which is a good answer |
| 3. One requirement for code that exists | [Add requirements for existing behavior](first-signed-release.md#2-add-requirements-for-existing-behavior) | `quire validate` accepts the file; `quire matrix` shows your criterion as `tagged` |
| 4. Signer, test result, evidence | [Establish CI evidence](first-signed-release.md#3-establish-ci-evidence) | `quoin evidence record --json` names your criterion under `bound` and nothing under `unmatched`. After `inspect-mocks`, the audit has `"findings": []` |
| 5. History, clause report, snapshot | The rest of the same section | The snapshot file exists. Its `coverage` shows your criterion with `static_status` `tagged` and `evidence_status` `bound` |
| 6. Decide and sign | [Decide, sign, and verify](first-signed-release.md#4-decide-sign-and-verify). Add `--no-push` if the tag must not leave your computer | A result with `"status": "released"`, your tag and the baseline commit |

In step 5 the owner chooses a clause set. The guide cannot choose it for you. If
you do not know which one applies, write that down as a finding. To go on, the
recorded run used `nist/sp800-53@5.2.0` with the context `baseline=low`, and six
module folders for `--module`; the
[rehearsal procedure](first-value-rehearsal.md) names them. That choice says
nothing about your product.

These two refusals are part of the recorded run, and the way out of each:

| Code | Reason | Way out |
| --- | --- | --- |
| `release_snapshot_input_unreadable` | A file for the snapshot is missing; `context.input` names the option | Make the file, then run the snapshot command again |
| `release_signer_not_listed` | You sign with a key that is not in the committed signer list | Set the listed key with `git config user.signingkey` |

## 7. Verify on the second computer or account

The second place needs Engineering Assurance from the table, Git, OpenSSH and
`jq`. The `cargo install` command of the [README](../README.md#install) installs
Engineering Assurance and needs Rust. The second place must not have your signing
key. Give it the repository with the tag: push the tag and clone, or carry it over
as a file:

```sh
git bundle create "$HOME/release-state/release.bundle" --all
```

Give it the signer list by another way than the repository, for example by hand:
the second place must not take the list from the repository that it checks.

On the second computer, with your own paths and tag:

```sh
git clone release.bundle checked-release
cd checked-release
engineering-assurance release-verify --request - <<EOF | jq '{status, reasons, approver, meaning}'
{
  "protocol": "engineering-assurance.release-verify-request/v1",
  "repository": "$PWD",
  "tag": "v1.0.0",
  "record_path": "release/v1.0.0.md",
  "allowed_signers": "/absolute/path/to/allowed_signers"
}
EOF
```

Expected, from the recorded run, with your signer in place of the fictional one:

```json
{
  "status": "released",
  "reasons": [],
  "approver": "release-owner@example.invalid",
  "meaning": [
    "approved for release"
  ]
}
```

Write down the end time.

## Questions

Answer them right after the last step:

1. Which step took longest, and why?
2. Where did you have to guess? What did you guess?
3. Which word or message did you not understand?
4. Did you know at each moment whether you, the owner or the tool had to decide?
5. What does the signed release prove, in your own words? What does it not prove?
6. Would your team do this again for the next release? What would have to change?

## Stop when

- a tool refuses the release for a reason that the guide does not name;
- only someone who built the product could explain the next step;
- an installed release is not the one in the table;
- the second computer does not give `released`.

Copy the command and its whole output. A session that stops is a result too.

## What to write down

Copy the tables into the ticket that asked for the session, PLAT-2856, and fill
them in there. Do not add them to this repository.

| Field | Entry |
| --- | --- |
| Name, team and role | |
| Name of the release owner | |
| Name of the person at the second computer | |
| Date | |
| Versions of all tools | |
| Commit that you released, and its tag | |
| Start and end time | |
| Last step reached; if you stopped, why | |

One line for each decision:

| Step | Decision | Who decided | Reason |
| --- | --- | --- | --- |
| | | | |

One line for each step that failed, was unclear or left a question. If there was
none, write that there was none:

| Step | What you did | What you expected | What happened |
| --- | --- | --- | --- |
| | | | |

The session is done when the second computer or account gave `released` for a
release that you made from the guide alone. Every problem in the last table gets
its own ticket.
