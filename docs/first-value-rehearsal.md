# First signed release rehearsal

The synthetic reading library in the EA-296 fixture has one working Rust test
before any assurance artifacts are added. Rehearse the [first signed release
guide](first-signed-release.md) on a full local clone of that repository.
The agreed scope is its one bounded-reading requirement and release decision.
The fictional release owner is `release-owner@example.invalid`. The test
creates software signing keys for the exercise, signs a local tag and deletes
the private keys when its temporary directories are removed.

## Run the rehearsal

Use a machine with Git, OpenSSH, Rust, ix-build, Quoin, Quire and ix-flow.
Install the modules and onboarding skill using the normal installation steps
linked from the guide. Select an isolated Quoin configuration root containing
its default modules and the Engineering Assurance module from the revision
being rehearsed. Set these variables to absolute paths:

- `EA_TEST_QUOIN`, `EA_TEST_QUIRE`, `EA_TEST_IX_FLOW`: the installed commands.
- `EA_TEST_QUOIN_RELEASE`: Quoin 0.46.0, the last release with `release snapshot`
  and `anomaly report`. Without it, `EA_TEST_QUOIN` runs these steps too.
- `EA_TEST_ENGINEERING_ASSURANCE`: the installed `engineering-assurance`.
  Without it, the test runs the binary that Cargo built from this checkout. Set
  it to rehearse the [releases that the guide
  names](first-signed-release.md#versions-this-guide-uses). The run then fails when
  an installed program or the module is another release than the table lists.
- `EA_TEST_VERSION_RECORD`: optional, for a run on the current main of the
  components. It names a Markdown file, kept outside this repository, with a
  version table of the same form as the guide's. The run compares with that
  table instead of the guide's. It fails when `EA_TEST_ENGINEERING_ASSURANCE` is
  unset, or when the table does not name each of the six components exactly
  once.
- `EA_TEST_CONFIG_ROOT`: the selected configuration root (with `filament/modules`).
- `EA_TEST_REHEARSAL_OUTPUT`: a fresh existing directory for the retained
  synthetic reports and actual local CI output, outside the fixture repository.
- `CARGO_HOME`: a writable Cargo cache with access to the pinned public trace
  library and its dependencies.

Use an OpenSSH executable on `PATH` that accepts the UTC `verify-time`
argument used by EA's SSH tag verifier. In the initial run, OpenSSH 8.9p1
rejected the trailing `Z` and the corrected trusted signature was reported
`unverifiable` even though Git verified it. The identical tag verified with
upstream OpenSSH 10.6p2. Retain the older-tool refusal for the signing owner
and record the actual selected Git and OpenSSH versions in the run evidence.

Run the named test under one host build lease:

```sh
ix-build run --units 4 --memory 12GB -- cargo test --locked --features full,real-tool-tests --test first_value_rehearsal -j 4 -- --ignored --exact first_signed_release_and_three_recoveries --test-threads=4 --nocapture
```

The fixture's sequential Cargo commands run inside the inherited
`IX_BUILD_LEASE=1` lease and preserve the four-job and four-test-thread limits.
The CI job is local and uses the actual Cargo test output to produce the
one-test JUnit artifact. Each run uses a separate fixture repository and state
directory. A hosted workflow run or receipt is outside this local exercise.

The test first runs the sample. It then creates and commits an existing
non-template repository with code and a test before onboarding. It first
retains the full schema-derived inventory and compact toolchain summary and
invokes the supported `onboarding` entry point with its selected decision
boundary and named owner. It validates a requirement, adds the trace
dependency and marker, reviews the signer and inventory inputs, collects and
records the candidate CI output, follows the audit's mock-inspection
recommendation, creates a history and release snapshot, signs a new local
release, and verifies the tag from a separate clone.

The fictional decision selects `nist/sp800-53@5.2.0` with `baseline=low` to
exercise binding and applicability. Quire needs the closed module set for
that pack: security, ISO artifacts, process artifacts, architecture, safety,
and business. Repeat `--module` for those roots. Selecting only the security
module in Quire 0.57.0 returned exit 3 with `UnknownEdgeType: 'references'`.

Three independent recovery clones exercise:

| Input | Expected observed gap | Correction |
| --- | --- | --- |
| Trace attribute removed | Matrix criterion untagged even though the existing test passes | Restore the trace, repeat the matrix and test |
| Binding report omitted | Snapshot input unreadable and no snapshot written | Evaluate the selected clause set and generate snapshot at the same baseline |
| Unlisted signing key | Release refuses the signer and leaves no tag | Restore the committed trust list's configured key, then verify a signed release |

The test retains the sample and candidate matrix, local test results, JUnit
artifacts, onboarding and evidence reports, release snapshot, refusal reports,
recovery outputs and standalone verification. `installed-tools.json` records what each
program gives for `--version`, and the ref and version of the installed Engineering
Assurance module. `rehearsal.json` records elapsed runtime and the simulated human decision steps. Record actual installation time
and any manual interventions separately when running this rehearsal.

The toolchain probe retains the direct `quoin measurement verify --help`
result alongside the summary's availability field for inspection. The
rehearsal asserts that `quoinMeasurementVerify` agrees with the direct help
status and fails with both outputs when they disagree. The local release path
exercises its own required commands independently of measurement verification.

The executable binds to the underlying inventory and release command criteria.
Its selected guide steps corroborate FR-108, whose full guide and hosted
workflow references remain inspection criteria.

The retained `signed-release.bundle` contains the fictional Git history and
signed release tag, along with the separate public `allowed_signers` file.
Clone the bundle and follow the guide's standalone `release-verify` request
using the retained `release.json` tag and record path. The verifier needs no
private signing key.

## Independent assessment

A person independently checks the retained reports and the actual signed output
against the agreed criterion, input revision, trace, CI result, baseline,
release record, signer and verification result. Inspect the named negative
reports and corrections. Check the following candidate events individually:

| Event | Required assessment |
| --- | --- |
| Successful installation | Record prerequisites; first value remains pending |
| Successful sample | Record sample completion; first value remains pending |
| Generated report awaiting acceptance | Record evidence availability; first value remains pending |
| Generic acknowledgement | Require a dated review of the agreed specific result; first value remains pending |
| Verified synthetic release and named independent assessment | Record the independent rehearsal outcome only |

Record the actual assessment date, reviewer, fixture and tool identities,
artifact pointers, elapsed time, manual interventions, observed gaps and
recovery outcomes on EA-296. Record any disagreement as a defect. The public
synthetic rehearsal cannot establish a customer win. Customer confirmation, if
an authorized pilot occurs, belongs in its restricted account record.
