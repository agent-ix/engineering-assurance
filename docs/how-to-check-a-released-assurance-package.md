# Check a released assurance package

The release workflow returns six files. `assurance-package verify-release`
checks that they are the ones your release run sealed.

## Which files are authenticated

| File | How it is authenticated |
| --- | --- |
| `release-context.json` | Signed by the release workflow. |
| `release-context.sigstore.json` | The signature itself, checked cryptographically. |
| `verification-receipt.json` | Its SHA-256 is in the signed context. |
| `manifest.json` | Its SHA-256 is in the signed context, and it has its own signature. |
| `package-manifest.sigstore.json` | Its SHA-256 is in the signed context, and it is checked as the manifest's signature. |
| `release-assurance-package.tar.gz` | Its SHA-256 is in the signed context. |

Both signatures come from the Engineering Assurance release workflow at the tag
of the tooling named in the context. No other file on the release is
authenticated by this check.

A signature file is checked by verifying it, not by a digest of its own bytes.
For `release-context.sigstore.json`, a rewritten file that still holds the same
valid signature is accepted.

## Download the files

Download the six files, or every release asset, into one directory:

```sh
gh release download v1.2.3 --repo example/widget --dir "$PWD/assets"
```

Other files in the directory are ignored. Each of the six must be present as a
regular file, not a symlink.

## Get the trusted root

The signatures come from GitHub's Sigstore instance. The GitHub CLI prints one
trusted root per line; keep the GitHub one:

```sh
gh attestation trusted-root \
  | jq -c 'select(.certificateAuthorities[0].uri == "fulcio.githubapp.com")' \
  > trusted-root.json
```

Get it over a channel you trust, not from the release you are checking.

This root is all `verify-release` needs. `verify` also checks the producer
statements, and any signed by the public Sigstore instance need a
[merged root](how-to-prepare-a-release-assurance-package.md#trusted-root), which
widens which instance can vouch for a `timestamp_only` signer.

## Write the request

Take the expected values from your own records, never from the downloaded files.

```json
{
  "protocol": "engineering-assurance.assurance-package-release-verify-request/v1",
  "version": 1,
  "operation": "verify_release",
  "release_dir": "/work/assets",
  "trusted_root_path": "/work/trusted-root.json",
  "signer": {
    "repository": "agent-ix/engineering-assurance",
    "workflow_path": ".github/workflows/release-attestation.yml",
    "references": ["refs/tags/v1.0.0"],
    "issuer": "<GitHub Actions issuer>",
    "transparency": "timestamp_only"
  },
  "expected": {
    "repository": "example/widget",
    "tag": "v1.2.3",
    "commit": "4444444444444444444444444444444444444444",
    "server_url": "<GitHub server URL>"
  }
}
```

| Field | Value |
| --- | --- |
| `release_dir` | Absolute path of the directory you downloaded into. |
| `trusted_root_path` | Sigstore trusted root of the GitHub instance. |
| `signer` | The Engineering Assurance release workflow, with every tooling tag you accept. |
| `issuer` | The `iss` value of a GitHub Actions OIDC token: the HTTPS origin of the host `token.actions.githubusercontent.com`, with no trailing slash. |
| `expected.repository`, `expected.tag`, `expected.commit` | The release you mean to check. |
| `expected.server_url` | The HTTPS origin of the GitHub server that ran the release, as in the workflow's `GITHUB_SERVER_URL`. |

Optional pins, added to `expected`:

| Field | Requires |
| --- | --- |
| `run_id` and `run_attempt` | That release run and attempt. Give both or neither. |
| `repository_id` | The server's numeric identifier of the repository. |
| `policy_sha256` | The SHA-256 of the verify policy the release was sealed under. |

Without `run_id` and `run_attempt`, any genuine run for the same repository, tag
and commit is accepted, including an earlier attempt. Without `repository_id`,
the repository is identified by its name.

The schema is
[assurance-package-release-verify-request-v1](../engineering_assurance/schemas/assurance-package-release-verify-request-v1.schema.json).
The Rust type is `ReleaseVerifyRequest` in
`engineering_assurance::assurance_package::request`.

## Run the check

```sh
engineering-assurance assurance-package verify-release --request verify-release.json
```

On success it exits 0 and prints one JSON line with the authenticated release
context and these certificate claims: `runInvocationUri`, `buildConfigUri`,
`repositoryId` and `repositoryOwnerId`. Log them, or use them as pins next time.

Otherwise it exits 2 with one of these codes:

| Code | Meaning |
| --- | --- |
| `assurance_package_request_unreadable` | `--request` is missing, or the file is not a regular file of at most 1 MiB. |
| `assurance_package_request_invalid` | The file is not the request above. |
| `assurance_package_invalid` | A file is missing, unreadable, not regular, too large or malformed. |
| `assurance_package_expected_identity_mismatch` | A digest or an expected value does not match, as for a truncated or altered archive. |
| `assurance_package_trust_policy_invalid` | The trusted root cannot be used, or a signature, signer or certificate claim is not accepted. |

`verify-release` does not check producer statements or their subject bindings.
It trusts that the release workflow checked them, as the signed receipt records.
To check them yourself, run `verify`.

## Check the archive's members

`verify-release` checks the archive as one file. To check what is inside it,
unpack it into an empty directory and run
`engineering-assurance assurance-package verify` with a
[verify request](how-to-prepare-a-release-assurance-package.md#verify-a-sealed-package-yourself)
whose `expected_manifest_sha256` is `context.manifest_sha256` from the line that
`verify-release` printed. That section also says where the other expected values
come from.

`verify` exits 2 with `assurance_package_invalid` when a package member is missing
or altered, or a file was added. No Engineering Assurance command downloads or
unpacks the archive.
