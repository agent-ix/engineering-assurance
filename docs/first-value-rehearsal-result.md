# Synthetic first signed release rehearsal result, 2026-12-21

This is the machine-observed result for the fictional reading library in
[the rehearsal procedure](first-value-rehearsal.md). The operator and signing
keys are synthetic. The actual independent assessment belongs on EA-296.
Customer confirmation was never requested and customer first value remains
pending.

## Execution and setup

The focused Rust acceptance test ran at EA source revision
`3521d5038b1595ba47f602c6ef364776ba662552`, using the real Engineering
Assurance 0.17.4 CLI built with `full`, Quoin 0.43.0, Quire 0.57.0 (engine
0.69.0), ix-flow 0.3.5, Engineering Assurance module 0.9.0, Git 2.34.1,
and OpenSSH 10.6p2 with OpenSSL 3.0.2. The selected NIST clause-set version was
`nist/sp800-53@5.2.0` with declared baseline `low`. Both applicable and
non-binding clauses were evaluated using the closed module set.

The admitted `first_value_rehearsal` test returned exit 0 with one passed
and zero failed tests. Request r5756 spent 399.229 seconds queued and
137.907 seconds running, including compilation. The actual rehearsal itself
ran for 76.566 seconds with zero manual interventions inside the automated
run. Its candidate CI job finished at `2026-12-21T19:48:04Z`. The fictional
release owner selected the boundary, linked the requirement, reviewed the
signer and inventory, inspected CI evidence and the audit, corrected the
three deliberately introduced gaps, reviewed the snapshot, and authorized
local release through the scripted operator steps.

The environment setup window was 18:48:36 to 18:53:23 UTC (4 minutes 47
seconds), including overlapping source and fixture investigation. The npm
installation took 8.43 seconds. The source EA CLI build took 60.719 seconds
after 20.339 seconds waiting for admission. The later OpenSSH setup window
was 19:34:26 to 19:35:51 UTC (85.231 seconds), from the upstream portable
release archive to the selected client executables. Its build ran for 13.506
seconds after 1.291 seconds in the scheduler.

Manual setup actions outside the measured rehearsal were selecting isolated
released npm tools, building the current EA CLI because the installed 0.13.0
CLI required the earlier baseline interface, creating a writable Cargo
cache, installing the normal module set and current EA module into a private
configuration root, selecting the official newer OpenSSH portable release
and launching the admitted rehearsal with the explicit tool and config paths.
The archive checksum matched its upstream release notes. No maintainer-only
repository state or customer data was supplied. The automated runner used
fictional software signing keys which were removed at teardown.

## Retained observations

| Stage | Actual result |
| --- | --- |
| Sample | Existing Rust test passed and criterion was tagged |
| Onboarding | Canonical repository and module identities matched, expected schema-derived checklists populated; bounded onboarding response was `no-applicable-work` before requirement authoring |
| Missing trace | Existing Rust test still passed, criterion `untagged`, no binders; restoring only the trace produced `tagged` and the actual `tests::existing_reading_test` binder, with the test passing again |
| Candidate local CI | One test passed, Quoin recorded `bound: [FR-001-AC-1]` with no unmatched traces |
| Evidence audit | After the recommended mock inspection, `healthy: [FR-001-AC-1]`, findings `[]` and unevaluated checks `[]` |
| Missing prerequisite | Snapshot refused exit 2, `release_snapshot_input_unreadable`, context `input: --binding`, message `--binding cannot be read: No such file or directory (os error 2)`; no snapshot written until the required binding report was evaluated |
| Corrected snapshot | Same baseline and criterion with `static_status: tagged`, `evidence_status: bound`, no open findings |
| Untrusted signer | `release_signer_not_listed`, exit 2 and no tag left; restoring the trusted signer produced a locally verified release at the same baseline |
| Primary signed release and independent verification | Both returned `released`; fresh verifier clone returned no reasons. The release commit had only the baseline parent and added only the release record and exact supplied snapshot; branch and working tree remained unchanged |

The procedure exposed two tool observations before the final pass. EA 0.17.4's
onboarding summary reported `quoinMeasurementVerify: false` against Quoin
0.43.0 even though direct `quoin measurement verify --help` succeeded. The
summary and direct capability probe were retained separately. The initial
OpenSSH 8.9p1 signer correction also returned `release_not_verified` with
`unverifiable`; direct Git verification succeeded while the UTC-suffixed
`ssh-keygen` principal lookup exited 255. The same signed probe verified as
`signed_valid` with official OpenSSH 10.6p2. The final run used that supported
software signing path. The guide records the prerequisite and the repeated
module roots required by the Quire clause evaluator.

## Actual release and verifier result

- Existing fictional source commit: `6da7fbb543517692b5d6e9c19234f337db4446fa`
- Candidate tested commit: `9404ae8af4a758003bd3586124e73029aa7bfeed`
- Final release baseline: `bb9638500a6e22b61c16cdb41039af16c38797d6`
- Release commit: `46cd8ff5d4cca6312944dd0e43546ddcfc8a7345`
- Tag object: `d3b61ecd276cd3ba78814dc37917e9c1190436c2`
- Tag: `v1.0.0`; pushed: `false`
- Record: `release/v1.0.0.md`; snapshot: `release/v1.0.0.snapshot.json`

Selected fields from the actual standalone verification result (local
filesystem locations omitted):

```json
{
  "protocol": "engineering-assurance.release-verify-result/v1",
  "ea_version": "0.17.4",
  "ea_source_revision": "3521d5038b1595ba47f602c6ef364776ba662552",
  "generated_at": "2026-12-21T19:49:01Z",
  "status": "released",
  "reasons": [],
  "tag": "v1.0.0",
  "approver": "release-owner@example.invalid",
  "meaning": ["approved for release"],
  "signed_at": "2026-12-21T19:49:01Z",
  "signed_at_source": "tagger_date",
  "baseline_commit": "bb9638500a6e22b61c16cdb41039af16c38797d6",
  "trusted_at_missing": "ssh_signature",
  "release": {
    "id": "REL-1797882528",
    "name": "Fictional reading library",
    "snapshot_path": "release/v1.0.0.snapshot.json"
  }
}
```

The nested approval bound the record ID and digest, reported `approved`, and
reported the SSH signature as `signed_valid`, mapped to the fictional owner
with an ed25519 primary key and the reported `classical_256` tier. The signed
tag's date is its claimed tagger time; the report explicitly retains the
missing trusted time.

## Digests of the original retained synthetic evidence

The complete bundle and reports were retained for independent verification
before ticket worktree cleanup. These SHA-256 digests identify their exact
bytes. No signing key or local filesystem location is included in this
record.

| Artifact | SHA-256 |
| --- | --- |
| signed-release.bundle | `72199c939369be1b99885432c94812e0d2346e7c044679153bfd28f56b680cb5` |
| allowed_signers | `5f699fd9dad00abb14a31219cd6c15bf3daa1f816191f9c5a16708b1d88a1f78` |
| rehearsal.json | `b6f40f477400d38feb8318484ad54cf4a1fed96846426b38393572087a587e73` |
| independent-verification.json | `037ebf02df965a993d573efa484b26ce5745b301a8d8ec94d9f361234ae6718d` |
| release.json | `cc6d9f795f6b4045fd27bd690454eabf3b81c8cbf4c3b1c057bb87cee524d4c2` |
| snapshot.json | `a79c68c4c9c07625593daec6821b224845f8840e505aa129df64d10b1258a249` |
| candidate-ci.xml | `d66b56a5cf8791124617b4adfe6a3a8b2d97982d65b957cba74b78c7d546ce84` |
| missing-prerequisite.json | `32ed93c69afb8057efacfa0cc2f205e3278ef72f1b3417754fc4465759881135` |
| untrusted-signer-refusal.json | `f3a27a142e74e76f377a75e9bc9e160f5ff7cf3baf4a501478c5bc34a4514523` |
| repaired-signer-release.json | `8da95e56bba40930ec03316e5f92b9dee323df3645ecc901cd5f415688429f80` |

The automated result establishes the synthetic command and recovery
observations. The independent assessment must examine the actual signed
bundle and record/review the relevant result on the ticket. Installation,
sample, unreviewed report and generic acknowledgement each leave first value
pending. This synthetic run cannot grant customer acceptance.
