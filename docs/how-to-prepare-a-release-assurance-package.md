# Prepare a release assurance package

A release producer prepares a package, uploads it as a workflow artifact and
calls the reusable release workflow, which seals and verifies it. You need three
files:

| File | Written by | Read by |
| --- | --- | --- |
| Prepare request | The producer | `assurance-package prepare` |
| Handoff directory | The producer | The release workflow |
| Verify policy | The repository, on its protected base branch | The release workflow |

## Request contracts

| Request | `protocol` | `version` | Schema | Rust type |
| --- | --- | --- | --- | --- |
| Prepare | `engineering-assurance.assurance-package-prepare-request/v1` | `1` | [prepare schema](../engineering_assurance/schemas/assurance-package-prepare-request-v1.schema.json) | `PrepareRequest` |
| Verify | `engineering-assurance.assurance-package-verify-request/v2` | `2` | [verify schema](../engineering_assurance/schemas/assurance-package-verify-request-v2.schema.json) | `VerifyRequest` |

The types are in `engineering_assurance::assurance_package::request`, under the
crate feature `release-assurance-package`. `PrepareRequest::new` and
`VerifyRequest::new` set `protocol`, `version` and `operation`.

A request with another protocol or version, without a version, or with an
unknown field is refused. A request is at most 1 MiB.

Field names differ by object, so copy them exactly. The request envelope, the
`verify` object and every `signer` object use `snake_case`. The `prepare` object,
its members, `attempt`, each signed statement and its `subject`, and each
expected subject use `camelCase`.

A signed statement is written differently in the two requests. The prepare
request, written after the build, gives `subjectKind` and `expectedSubject`. The
verify request gives `predicateType` and `subject`, described under
[Statement subjects](#statement-subjects).

## Preparation payload

Run:

```sh
engineering-assurance assurance-package prepare --request prepare-request.json
```

```json
{
  "protocol": "engineering-assurance.assurance-package-prepare-request/v1",
  "version": 1,
  "operation": "prepare",
  "package_root": "/work/handoff/package",
  "prepare": {
    "evidenceSetPath": "evidence/evidence-set.json",
    "reportRequestPath": "/work/report-request.json",
    "reportRequestSha256": "1111111111111111111111111111111111111111111111111111111111111111",
    "rendererExecutable": "/absolute/path/to/quoin-0.46.0/node_modules/@agent-ix/quoin-linux-x64/bin/quoin",
    "rendererSha256": "2222222222222222222222222222222222222222222222222222222222222222",
    "releaseCheckout": "/work/source",
    "trustedRootPath": "/work/trusted-root.json",
    "signedStatements": [
      {
        "id": "build",
        "payloadPath": "attestations/build.json",
        "bundlePath": "attestations/build.sigstore.json",
        "subjectKind": "sha256",
        "expectedSubject": "3333333333333333333333333333333333333333333333333333333333333333",
        "signer": {
          "repository": "example/widget",
          "workflow_path": ".github/workflows/build.yml",
          "references": ["refs/tags/v1.2.3"],
          "issuer": "<GitHub Actions issuer>",
          "transparency": "timestamp_only"
        }
      }
    ],
    "requiredStatementIds": ["build"],
    "expectedMembers": [
      {"path": "widget-1.2.3.tar.gz", "kind": "software_archive"},
      {"path": "evidence/evidence-set.json", "kind": "evidence"},
      {"path": "evidence/unit-tests.json", "kind": "evidence"},
      {"path": "attestations/build.json", "kind": "attestation"},
      {"path": "attestations/build.sigstore.json", "kind": "original_bundle"},
      {"path": "report/index.html", "kind": "html_report"},
      {"path": "report/assurance-report.json", "kind": "json_report"},
      {"path": "report/assurance-report.md", "kind": "markdown_report"},
      {"path": "report/workflow-summary.md", "kind": "workflow_summary"},
      {"path": "report/manifest.json", "kind": "evidence"}
    ],
    "attempt": {
      "protocol": "engineering-assurance.verification-attempt/v1",
      "version": 1,
      "attemptId": "widget-1.2.3-attempt-1",
      "packageId": "widget-1.2.3",
      "kind": "initial",
      "predecessor": null,
      "reason": null,
      "actor": "release-producer",
      "occurredAt": "2026-01-02T03:04:05Z",
      "predecessorReceipt": null
    }
  }
}
```

### Fields

| Field | Rule |
| --- | --- |
| `package_root` | Absolute directory with no symlink in its path. |
| `evidenceSetPath` | Package-relative path of the evidence set (`engineering-assurance.evidence-set/v1`), also declared as an `evidence` member. At most 8 MiB. |
| `reportRequestPath`, `reportRequestSha256` | Absolute path and SHA-256 of the report request, described below. |
| `rendererExecutable`, `rendererSha256` | Absolute path and SHA-256 of the native executable of [Quoin 0.46.0](#renderer). It is outside the release checkout and outside the package. |
| `releaseCheckout` | Absolute path of the release checkout. |
| `trustedRootPath` | Sigstore trusted-root file. |
| `signedStatements` | One to 256 original producer statements. Identifiers and paths are unique. Each payload and bundle is a declared member of kind `attestation`, `original_bundle` or `evidence`. |
| `requiredStatementIds` | Exactly the identifiers in `signedStatements`. |
| `expectedMembers` | Every file in the package after rendering, and no other. |
| `attempt` | The initial attempt. `kind` is `initial`; `predecessor`, `reason` and `predecessorReceipt` are null. `packageId` names the package. |

`subjectKind` is `commit`, `tree` or `sha256`. `transparency` is `public_log` or
`timestamp_only`. A statement may also set `expectedSourceRevision` and
`expectedRunInvocationUri`, which the signing certificate must then claim.

Where an example shows `<provenance predicate type>`, write the `predicateType`
string of the attestation your build signs, copied from its payload.

Where an example shows `<GitHub Actions issuer>`, write the `iss` value of a
GitHub Actions OIDC token: the HTTPS origin of the host
`token.actions.githubusercontent.com`, with no trailing slash.

A member `kind` is one of `html_report`, `json_report`, `markdown_report`,
`evidence`, `decision`, `software_archive`, `policy`, `attestation`,
`original_bundle`, `workflow_summary` or `verify_instructions`.

The members must agree with the evidence set:

- each software subject has exactly one `software_archive` member whose file name
  is the subject's `artifactName` and whose bytes have its digest;
- each evidence item's `location` is a member with the item's digest;
- the intended-use and policy references are `policy` or `evidence` members.

### Report request

`prepare` runs `<rendererExecutable> dossier assurance-report --request
<reportRequestPath>` in the package root.

#### Renderer

Quoin 0.46.0 is the last Quoin release with this command, which moved to Dossier
in Quoin 0.47.0. Install it outside the release checkout:

```sh
npm install --prefix "$HOME/.local/share/quoin-0.46.0" @agent-ix/quoin@0.46.0
```

`prepare` removes every environment variable except those for the home
directory, locale and temporary directory. `PATH` is removed, so
`rendererExecutable` is the native `quoin` binary and not a launcher script that
looks up an interpreter. npm installs the native binary for your platform at
`node_modules/@agent-ix/quoin-<platform>/bin/quoin`, for example
`quoin-linux-x64`. Quoin 0.46.0 has native binaries for Linux on x64 and arm64,
macOS on arm64 and Windows on x64, where the file is `bin/quoin.exe`. Print the two values the request needs:

```sh
sha256sum "$HOME"/.local/share/quoin-0.46.0/node_modules/@agent-ix/quoin-*/bin/quoin
```

With a renderer that lacks the command, `prepare` stops with
`assurance_package_renderer_command_missing`. The message gives the
install command above and the two request members to set.

#### Request file

The request file is Quoin's contract: requirement FR-239,
`spec/functional/FR-239-frozen-evidence-assurance-report.md` in the
`agent-ix/quoin` repository.
This one goes with the preparation payload above, saved as
`/work/report-request.json`:

```json
{
  "protocol": "quoin.assurance-report-request/v1",
  "schemaVersion": 1,
  "operation": "generate",
  "inputRoot": "handoff/package/evidence",
  "outputDirectory": "handoff/package/report",
  "evidenceSetId": "widget-1.2.3",
  "scope": "Unit tests of widget 1.2.3",
  "subjects": [
    {
      "subjectId": "widget",
      "name": "widget",
      "version": "1.2.3",
      "artifactName": "widget-1.2.3.tar.gz",
      "sha256": "3333333333333333333333333333333333333333333333333333333333333333",
      "sourceRevision": "4444444444444444444444444444444444444444"
    }
  ],
  "expectedPopulation": {
    "declarationId": "widget-1.2.3-tests",
    "items": [
      {"itemId": "unit-tests-linux", "kind": "test_activity", "subjectId": "widget"}
    ]
  },
  "inputs": [
    {
      "id": "unit-tests",
      "role": "test_activity",
      "path": "unit-tests.json",
      "sha256": "5555555555555555555555555555555555555555555555555555555555555555",
      "format": "json",
      "visibility": "public",
      "subjectId": "widget",
      "activityKind": "source_library",
      "platform": "linux-x86_64",
      "runIdentity": "unit-tests-1",
      "relationships": [
        {"relation": "satisfies_expected", "targetId": "unit-tests-linux"}
      ]
    }
  ]
}
```

Here `unit-tests.json` is a Quoin run record:

```json
{
  "schemaVersion": 1,
  "suite": "SUITE-001",
  "tool": "widget-runner 1.0.0",
  "evidenceKind": "test",
  "timestamp": "2026-01-02T03:00:00Z",
  "entries": [{"symbol": "widget::starts", "outcome": "pass"}]
}
```

`prepare` also requires the following:

- relative `inputRoot` and `outputDirectory` start at the request file's
  directory, and both are inside the package;
- `outputDirectory` does not exist yet, its parent does, and it is not inside
  `inputRoot`;
- the request file is outside the package;
- `evidenceSetId` and `subjects` equal those of the evidence set, with each
  subject's `digest` written as `sha256`;
- every file listed in `inputs` is a declared member;
- the five rendered files are declared members, with the kinds shown in the
  preparation payload.

Sealing needs more than `prepare` does. `release-seal` and `verify` require that:

- `expectedPopulation` declares at least one item, and a test activity satisfies
  each item. Without it `prepare` succeeds and sealing refuses the package.
- every outcome in every test activity is `pass`.

## Handoff directory

On success `prepare` prints one JSON line. Save it unchanged as
`prepare-result.json` next to the package directory:

```sh
mkdir -p handoff/package
engineering-assurance assurance-package prepare \
  --request prepare-request.json > handoff/prepare-result.json
```

`release-preflight` requires exactly these two entries:

```text
handoff/
  package/              a directory, not a symlink; the package_root of prepare
  prepare-result.json   a regular file of at most 2 MiB
```

No other file or directory may be in `handoff/`. Do not add `manifest.json` or a
package signature at the top of `package/`: sealing creates them. The prepare
result must carry an `initial` attempt and at least one `software_archive`
member.

Upload the contents of `handoff/` as one workflow artifact, so that `package/`
and `prepare-result.json` are at its root. Pass the artifact's name as
`assurance_package_artifact`.

## Verify policy

`assurance_package_policy_path` names a verify request committed on the
protected base branch. Set both inputs or neither.

Call the reusable workflow at the same tag you pass as `ea_tooling_tag`:
`release-attestation.yml@<ea_tooling_tag>`. The signing certificate names the ref
the workflow was called at. With another ref, `release-seal` fails after it has
signed.

```json
{
  "protocol": "engineering-assurance.assurance-package-verify-request/v2",
  "version": 2,
  "operation": "verify",
  "package_root": "/replaced/by/release-seal",
  "verify": {
    "expected_package_id": "",
    "expected_manifest_sha256": "",
    "expected_evidence_set_sha256": "",
    "evidence_set_path": "evidence/evidence-set.json",
    "trusted_root_path": ".engineering-assurance/trusted-root.json",
    "signer": {
      "repository": "agent-ix/engineering-assurance",
      "workflow_path": ".github/workflows/release-attestation.yml",
      "references": ["refs/tags/v1.0.0"],
      "issuer": "<GitHub Actions issuer>",
      "transparency": "timestamp_only"
    },
    "expected_subjects": [
      {
        "subjectId": "widget",
        "name": "widget",
        "version": "1.2.3",
        "sourceRevision": null,
        "artifactName": "widget-1.2.3.tar.gz",
        "digest": ""
      }
    ],
    "signed_statements": [
      {
        "id": "build",
        "payloadPath": "attestations/build.json",
        "bundlePath": "attestations/build.sigstore.json",
        "predicateType": "<provenance predicate type>",
        "subject": {"softwareSubjects": ["widget"]},
        "signer": {
          "repository": "example/widget",
          "workflow_path": ".github/workflows/build.yml",
          "references": ["refs/tags/v1.2.3"],
          "issuer": "<GitHub Actions issuer>",
          "transparency": "timestamp_only"
        }
      }
    ],
    "required_statement_ids": ["build"]
  }
}
```

The policy must satisfy these rules:

- The path in `assurance_package_policy_path` and `trusted_root_path` are
  relative to the root of the protected base branch, without `.`, `..` or
  symlinks.
- `signer` names `agent-ix/engineering-assurance`,
  `.github/workflows/release-attestation.yml`, and a reference
  `refs/tags/<ea_tooling_tag>` equal to the tag you pass to the workflow.
- `expected_subjects` has one entry for each `software_archive` member, and one
  for each software subject of the evidence set. `artifactName` is the file name
  of the archive in the release artifacts.
- `signed_statements` is not empty.

Every field must be present. `release-seal` replaces these with values from the
release run, so write any string, or null for the optional ones:

| Field | Replaced by |
| --- | --- |
| `package_root` | The handoff's `package/` |
| `expected_package_id`, `expected_manifest_sha256`, `expected_evidence_set_sha256` | The sealed package |
| `trusted_root_path` | The copy of the protected trusted root |
| `expected_subjects[].sourceRevision` | The release commit |
| `expected_subjects[].digest` | The digest of the release artifact |
| `signed_statements[].expectedSourceRevision` | The release commit |
| `signed_statements[].expectedRunInvocationUri` | This release run and attempt |

All other fields are used as written and must match the release, including each
subject's `name` and `version`, each statement's `predicateType`, and a `fixed`
subject. Update the policy on the protected base branch for a release that
changes any of them, such as a signer reference that names the release tag.

Two more things follow:

- the evidence set records the release commit as each subject's
  `sourceRevision`;
- each producer statement is signed in the same workflow run and attempt as the
  release.

### Statement subjects

Each verify statement has a `predicateType`, which the signed statement must
carry exactly, and a `subject` in one of two forms.

| Form | Use it when | The statement must name |
| --- | --- | --- |
| `{"fixed": {"kind": "commit", "value": "<digest>"}}` | The digest is known when you commit the policy. `kind` is `commit`, `tree` or `sha256`. | That digest |
| `{"softwareSubjects": ["widget"]}` | The digest exists only after the build. Each entry is a `subjectId` in `expected_subjects`. | The SHA-256 of every listed subject |

Subjects are compared by digest, not by name. A statement may name other files
too, so one attestation over `release-artifacts/**` satisfies a list of any of
its files. Write one entry for each attestation the release needs: the predicate
type keeps an SBOM or test-result attestation from passing as provenance.

In the release workflow the bound digest is the one the `verify` job computes
from the release artifact bytes. The subject's `artifactName` selects the file.

A binding shows that the policy's signer, in this run and attempt, signed a
statement naming the bytes being released. It does not show how the bytes were
made: the signer chooses them, where with a `fixed` subject the policy author
does.

The policy is refused when a list is empty or repeats an entry, an entry is not
in `expected_subjects` or matches more than one, two expected subjects share its
`artifactName`, or a `predicateType` or `fixed` value is empty.

### Sign the statements before the handoff

- Sign in a job of the calling run that finishes before this workflow is called,
  and put the statement and its bundle in the package. `payloadPath` holds the
  exact bytes of the bundle's DSSE payload.
- The attestations this workflow makes over the release artifacts are made after
  the package is sealed, so they cannot be in it.
- The signing certificate names the run attempt. A re-run must re-run the signing
  job: after "Re-run failed jobs", a signature from the earlier attempt is
  refused.
- If the repository whose run signs is public, set `transparency` to `public_log`
  on its statements; `actions/attest` then signs with the public Sigstore instance.
  A `timestamp_only` statement whose certificate says the repository was public
  when it signed is refused as untrusted. A certificate that says nothing about
  visibility is not constrained. The package and release-context signatures are
  not producer statements, so this does not apply to them.

### Trusted root

`trusted_root_path` is one file, used for the package signature and for every
producer statement. The package signature comes from GitHub's Sigstore instance.
When a producer statement comes from the public instance, merge both:

```sh
gh attestation trusted-root | jq -s -c '{
  mediaType: .[0].mediaType,
  tlogs: (map(.tlogs // []) | add),
  certificateAuthorities: (map(.certificateAuthorities // []) | add),
  ctlogs: (map(.ctlogs // []) | add),
  timestampAuthorities: (map(.timestampAuthorities // []) | add)
}' > trusted-root.json
```

A merged root widens trust. A signer with `timestamp_only` is then accepted from
a certificate of either instance, except a producer statement from a public
repository. A public-instance certificate still needs its signed certificate
timestamp. The repository, workflow, reference and issuer are still required.
`public_log` requires a public log entry, which only the public instance makes.

### Moving from a version 1 policy

Releases of Engineering Assurance up to v0.16.0 read a version 1 policy, and
later ones read only version 2. Change `ea_tooling_tag`, the workflow reference
and the policy in one commit. A mismatch is refused by `release-preflight`.

## When `release-seal` refuses

`release-seal` exits 2 with one of these codes and leaves nothing to publish.

| Code | Meaning |
| --- | --- |
| `assurance_package_request_invalid` | The prepare result or the release subject list is missing or malformed. |
| `assurance_package_invalid` | A package file is missing, unlisted, altered or malformed. |
| `assurance_package_expected_identity_mismatch` | A package, subject or release value does not match. |
| `assurance_package_trust_policy_invalid` | The verify policy, its signer or the trusted root is not accepted, or the certificate that signed the release files does not match the release. |
| `assurance_package_signing_unavailable` | Signing failed. |
| `assurance_package_verification_unsatisfied` | The package was verified and a required check is not satisfied. |
| `assurance_package_result_encoding_failed` | The result could not be written. |

The message of `assurance_package_verification_unsatisfied` gives the receipt's
outcome and the code of each unsatisfied required check:

```text
assurance-package verification did not satisfy the release policy: outcome negative_or_incomplete; unsatisfied required checks: factual_outcomes (facts_failed)
```

| Check | Code | What to correct |
| --- | --- | --- |
| `report_consistency` | `evidence_incomplete` | Supply the evidence that `expectedPopulation` declares. |
| `factual_outcomes` | `facts_failed` | A test in the report failed, errored or was skipped. |
| `producer_attestations` | `trust_untrusted` | Another workflow signed a statement, or a public repository signed it without the public log. |
| `producer_attestations` | `subject_mismatch` | A statement names another subject, predicate type, commit or run. |
| `producer_attestations` | `package_integrity_failure` | A statement's signature does not verify. |
| `producer_attestations` | `evidence_incomplete` | `signed_statements` and `required_statement_ids` differ. |
| `producer_attestations` | `verification_unavailable` | The certificate does not state the commit or run. |
| `package_signature` | `trust_untrusted` | The release workflow's identity is not the policy's `signer`. |
| `package_signature` | `package_integrity_failure` | The package signature does not verify against the trusted root. |

Correct the cause and prepare a new package. A changed report or statement needs
new signed evidence.

## Verify a sealed package yourself

Write the same verify request with the real expected values and an absolute
`package_root`. Take them from outside the package:

1. Run [`verify-release`](how-to-check-a-released-assurance-package.md). It
   authenticates the manifest digest, the commit, the run invocation URI and the
   policy digest.
2. Take the statements from the protected policy file, after checking that its
   SHA-256 is that policy digest.
3. Set each expected subject's `digest` to the hash of the artifact you hold.
   A digest copied out of the package only checks the package against itself.
4. Set `expectedSourceRevision` to the commit and `expectedRunInvocationUri` to
   the run invocation URI. A `softwareSubjects` statement without both is
   refused.

A release sealed by v0.16.0 or earlier pins a version 1 policy, which later
versions refuse. Check it with the tooling that sealed it, or, after checking the
policy's hash, rewrite its statements in the `fixed` form with their
`predicateType`.

Then run:

```sh
engineering-assurance assurance-package verify --request verify-request.json
```

It exits 0 when every required check is satisfied, 1 for a negative or
incomplete result, and 2 when verification is invalid or unavailable.

To check the files a release published, see
[Check a released assurance package](how-to-check-a-released-assurance-package.md).
