---
type: how-to
title: Release provenance for each build route
description: Get provenance and an SBOM for a macOS build, and see which SLSA build level each build route reaches.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Release provenance for each build route

This page says how a macOS build gets the same release attestations as a Linux
build, which SLSA build level Engineering Assurance claims for each build route,
and what an Azure DevOps user can do
([FR-119](../spec/functional/FR-119-release-provenance-for-macos-and-slsa-levels.md)).

## A macOS build on GitHub Actions

The release attestation workflow does not build your software. It takes the
files your own jobs built, computes the SHA-256 of each, and signs provenance,
an SBOM, a test result and a verification summary over them. A macOS file is
such a file. No step of the signing depends on the platform that built it, and
you need no Mac to sign or to verify.

The workflow downloads one workflow artifact, so gather the files of every
platform into it. Give the files different names per platform.

```yaml
jobs:
  build-linux:
    runs-on: ubuntu-24.04
    steps:
      # Your checkout and build steps come first.
      - uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        with:
          name: build-linux
          path: dist/
  build-macos:
    runs-on: macos-15
    steps:
      # Your checkout and build steps come first.
      - uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        with:
          name: build-macos
          path: dist/
  collect:
    needs: [build-linux, build-macos]
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/download-artifact@d3f86a106a0bac45b974a628896c90dbdf5c8093 # v4.3.0
        with:
          pattern: build-*
          merge-multiple: true
          path: release-artifacts
      - uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        with:
          name: release-artifacts
          path: release-artifacts/
```

Call the release attestation workflow after `collect`, with its inputs, as for a
Linux release. Releases 0.17.5 to 0.20.0 of that workflow stop at the Windows
SBOM step, so they sign nothing, for any platform.

GitHub does not charge for its standard hosted macOS runners in a public
repository. A private repository pays for hosted macOS minutes. A Mac you already own, as a
self-hosted runner, costs nothing extra.

A consumer checks the set with `attestation-verify` or with the
`release-attestation` route of
[`offline-verify`](how-to-verify-evidence-offline.md). Either one refuses the
set when a file differs from the file that was signed.

## An SBOM made on a Mac

To bind an SBOM into the release record from a Mac, install the pinned Syft. The
registry holds it for macOS arm64 and x86-64, from the Engineering Assurance
release after 0.20.0. You need `gh`, `jq` and the program. The `producer-execute`
command runs on Linux only, so on a Mac you run Syft directly.

```bash
set -eu
download="$(mktemp -d)"
entry="$(engineering-assurance release-tool-resolve)"
asset="$(jq -r .asset_name <<<"$entry")"
version="$(jq -r .version <<<"$entry")"
gh release download "$(jq -r .release_tag <<<"$entry")" \
  --repo "$(jq -r .source_repository <<<"$entry")" \
  --pattern "$asset" \
  --pattern "syft_${version}_checksums.txt" \
  --pattern "syft_${version}_checksums.txt.sigstore.json" \
  --dir "$download"
engineering-assurance blob-signature-verify --request "$(jq -n \
  --arg file_path "$download/syft_${version}_checksums.txt" \
  --arg bundle_path "$download/syft_${version}_checksums.txt.sigstore.json" \
  '{protocol:"engineering-assurance.blob-signature-verify-request/v1",file_path:$file_path,bundle_path:$bundle_path,repository:"anchore/syft",workflow_path:".github/workflows/release.yaml",ref:"refs/heads/main"}')"
syft="$(engineering-assurance release-tool-install \
  --archive "$download/$asset" \
  --checksums "$download/syft_${version}_checksums.txt" \
  --destination "$download/bin")"
```

Scan a copy of the built files, here `release-artifacts`, in a directory of its
own, so that Syft reads no other configuration:

```sh
work="$(mktemp -d)"
mkdir -p "$work/scan" "$work/out/home" "$work/out/xdg" "$work/out/tmp"
: > "$work/out/empty-config.yaml"
cp -R release-artifacts "$work/scan/"
(cd "$work" && env -i \
  SYFT_CHECK_FOR_APP_UPDATE=false SYFT_CACHE_DIR="$work/out/cache" \
  SYFT_FILE_METADATA_SELECTION=none HOME="$work/out/home" \
  XDG_CONFIG_HOME="$work/out/home" XDG_CONFIG_DIRS="$work/out/xdg" \
  TMPDIR="$work/out/tmp" \
  "$syft" scan dir:scan -o cyclonedx-json=out/sbom.cdx.json -q \
  --config out/empty-config.yaml)
jq -r .bomFormat "$work/out/sbom.cdx.json"
```

The last command prints `CycloneDX`. Pass the file to
[`release`](how-to-release.md) with `--sbom "$work/out/sbom.cdx.json"
--sbom-path release/sbom-v1.0.0.cdx.json`. The signed release record then holds
its digest.

## Checking a signed GitLab release

Keep the output of `gitlab-release-sign` and publish it with the release files.
A consumer needs that file, the release files in one directory, the
`run_policy` object of your receiver configuration, your allowed-signers file,
the signer principal (`provider:<project id>:<pipeline id>:<job id>`) and the
source commit. None of them is the job token or the private key. Get the policy,
the signers, the principal and the commit from a source you trust, not from the
signed set itself.

```bash
engineering-assurance gitlab-release-verify --request "$(jq -n \
  --slurpfile policy run-policy.json \
  --arg principal "$PRINCIPAL" --arg commit "$COMMIT" \
  '{protocol:"engineering-assurance.gitlab-release-verify-request/v1",
    set_path:"release-set.json", run_policy:$policy[0],
    allowed_signers_path:"allowed-signers", principal:$principal,
    commit_sha:$commit, artifact_root:"release"}')"
```

It prints a result with `"status":"verified"`. A changed, added or removed file,
a changed statement, or another signer, policy or commit is refused with
`gitlab_release_set_refused`. The check needs `ssh-keygen`. The command is in
the Engineering Assurance release after 0.20.0.

## SLSA build levels

The levels below are those of the Build track of SLSA specification version 1.2,
pages `slsa.dev/spec/v1.2/build-track-basics` and
`slsa.dev/spec/v1.2/build-requirements`, as read on 2026-12-22. Build L0 means
that no level is reached.

| Build route | Level claimed |
| --- | --- |
| GitHub Actions with the release attestation workflow, for Linux, macOS and Windows builds | None: Build L0 |
| GitLab.com with `gitlab-release-sign` | None: Build L0 |
| `engineering-assurance release` on your own machine, no attestation | None: Build L0 |
| Azure DevOps | No route; not assessed |
| Any other CI system | Not assessed |
| The programs attached to Engineering Assurance's own releases | Not assessed |

Build L1 asks four things. The tables say where each route stands on them. "Yours"
marks a duty of the producer that Engineering Assurance does not check.

### GitHub Actions

| L1 requirement | State | Reason |
| --- | --- | --- |
| Choose a build platform that can reach the level | Yours | You choose the runners of your build jobs. |
| Build in a consistent way | Yours | The workflow receives built files and does not check how they were made. |
| Distribute provenance to consumers | Not shown | The workflow publishes to the attestations of your repository. No completed run on a hosted runner has been observed. |
| Provenance exists and says how the files were made | Not shown | The statement lists each file by SHA-256 and names the run that signed it. The job that signs did not build the files. |

The verification summary of this workflow lists no verified level
([FR-068](../spec/functional/FR-068-verification-summary-signed-by-the-pinned-workflow.md)).

Missing for Build L1: a completed hosted run of a workflow release that reaches
the signing job, and its provenance compared with the build jobs of that run.
Your build jobs must be in the same run.

Build L2 adds a signature that consumers can check, made by the platform, and a
hosted platform. Build L3 adds provenance that build steps cannot forge, and
builds isolated from each other. The workflow signs in a job apart from your
build jobs with a keyless identity, but neither level was assessed.

### GitLab.com

| L1 requirement | State | Reason |
| --- | --- | --- |
| Choose a build platform that can reach the level | Yours | You choose the runners. Admission does not check which runner ran a job. |
| Build in a consistent way | Yours | The signer receives built files. |
| Distribute provenance to consumers | Not shown | The command returns the signed set, you publish it, and a consumer checks it with `gitlab-release-verify`. No run on a GitLab runner has been observed. |
| Provenance exists and says how the files were made | Not met | The statement names the pipeline configuration, pipeline and job, and its build type says that it describes admission and attestation, not compilation ([FR-111](../spec/functional/FR-111-portable-release-provenance.md)). |

Missing for Build L1: provenance that describes the build. Build L2 and L3 were
not assessed.

### Your own machine

| L1 requirement | State | Reason |
| --- | --- | --- |
| Choose a build platform that can reach the level | Yours | |
| Build in a consistent way | Yours | |
| Distribute provenance to consumers | Not met | There is none. |
| Provenance exists and says how the files were made | Not met | The signed tag and release record state an approval, not a build. |

Missing for Build L1: provenance from a build platform. Use one of the routes
above. A build platform on your own machine cannot reach Build L2, which needs a
hosted one.

## Azure DevOps

No run against Azure Repos or Azure Pipelines has been made. This list follows
from what each command reads.

You can:

- sign and verify a release tag in an Azure Repos clone with
  [`release-setup`, `release` and `release-verify`](how-to-release.md), and bind
  an SBOM into the signed release record with `--sbom`;
- sign and check [change approvals](how-to-sign-a-change-approval.md) and check
  [signatures](how-to-verify-a-signature.md);
- install the pinned Syft on Linux, Windows and macOS agents with
  `release-tool-resolve` and `release-tool-install`, and run it through
  `producer-execute` on a Linux agent.

You cannot:

- get signed provenance, a signed SBOM statement, a signed test result or a
  verification summary: the attestation workflow runs in GitHub Actions only,
  and `gitlab-release-sign` accepts only a GitLab job token;
- have Azure DevOps pull request reviews counted as approval roles: they are
  read from GitHub. The signed release tag is the approval;
- claim an SLSA build level.
