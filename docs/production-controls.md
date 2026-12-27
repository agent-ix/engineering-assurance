# Production deployment and access review evidence

Engineering Assurance records two private control evidence documents. The caller keeps the results in its private evidence repository and schedules recurring access reviews. Neither command publishes to a transparency log.
The commands are provided by the separate `engineering-assurance-production-controls` program. Releases from v0.21.0 carry it beside the main program:

| File | System |
| --- | --- |
| `engineering-assurance-production-controls` | Linux x86-64 |
| `engineering-assurance-production-controls-linux-arm64` | Linux arm64 |
| `engineering-assurance-production-controls-macos-arm64` | macOS on Apple silicon |
| `engineering-assurance-production-controls-macos-x86_64` | macOS on Intel |
| `engineering-assurance-production-controls-windows-x86_64.exe` | Windows x86-64 |

The files for Linux arm64 and macOS on Intel start with v0.22.0.

Download it and `SHA256SUMS` from one release, compare the checksum and make it executable:

```sh
tag=v0.22.0
gh release download "$tag" --repo agent-ix/engineering-assurance \
  --pattern engineering-assurance --pattern engineering-assurance-production-controls --pattern SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
chmod +x engineering-assurance engineering-assurance-production-controls
```

The release workflow builds both programs from the tagged commit and publishes build provenance for each packaged file. Verify the provenance for the file you downloaded:

```sh
gh attestation verify engineering-assurance-production-controls \
  --repo agent-ix/engineering-assurance \
  --signer-workflow agent-ix/engineering-assurance/.github/workflows/native-release-check.yml \
  --source-ref "refs/tags/$tag"
```

`--version` prints the service's own version. Keep the release tag and the `SHA256SUMS` line with your evidence.

Release v0.20.0 and earlier do not contain this program. A copy that you build from a source checkout has no published checksum, so nobody can compare the program that made your evidence with a released one. Build it with the nested manifest `production-controls-service/Cargo.toml` and its lockfile, and record the commit with the evidence.

Signature verification runs on Linux only. It also needs the main Engineering Assurance program of the same release. The operator supplies its absolute executable path through `--approval-verifier`. Keep that executable under the operator's control. The verifier must report the same Engineering Assurance package version as the controls service dependency and support FR-041's `--inherit-process-group` mode. The service invokes it in the FR-019 process group with private retained stdin, limits each invocation to 120 seconds, and returns `controls_approval_unavailable` if it cannot complete within that boundary. The review JSON cannot choose its verifier or substitute a precomputed approval result.

## Prepare the governance snapshot

Validate the organization's governance declarations before projecting them into the command's `governance` object. Use the reference of the system being reviewed and the organization or team scope in which permissions are assigned. Map the author, approver, deployer and system owner duties to the corresponding role references in the declarations. Each `assignments` entry carries the role assignment's own reference, the targets of `assigned_principal`, `assigned_role` and `applies_to_scope`, and its inclusive start and optional exclusive end. Use the same references throughout the document. Each `principals` entry includes the principal's declared kind and the stable identity bindings maintained by the organization. GitHub accounts use the numeric account id rendered as a string, and other source namespaces use their own stable ids. Different accounts belonging to the same person must map to the same principal.

For example, a resolved governance role assignment might be:

```json
{
  "id": "ix://example-org/governance/assignment-deploy",
  "assigned_principal": "ix://example-org/governance/person-lee",
  "assigned_role": "ix://example-org/governance/role-release-operator",
  "applies_to_scope": "ix://example-org/governance/team-operations",
  "start": "2026-01-01T00:00:00Z"
}
```

The projection is a trust input. Keep its immutable source reference and the account mappings with the evidence. The commands check assignments and identity equality from this snapshot. They do not establish the source's authenticity or discover permissions.

## Record a production deployment

Run the command within the deployment tool's authenticated event handling, after a successful GitHub `deployment_status` event. Pass the tool's native JSON payload as `event` without reconstructing the creator's identity from a login or operator-entered value. Configure exact production environment names in `production_environments`. Use the verified release tag and commit and the complete release change inventory from the release and approval sources in `release`. Each change supplies a stable id, source author event, and verified approval events. An actor event contains `account` (`source` and `id`), `account_type` (`human`, `bot_or_app`, `unknown` or `unavailable`), `source_reference` and `at` (RFC 3339 timestamp).

Send the resulting request document with protocol `engineering-assurance.controls-deploy-request/v1` to:

```sh
engineering-assurance-production-controls controls-deploy --request - < deploy-request.json > deploy-evidence.json
```

The result names the deployment and status ids, release, target environment, creator account, creation and success times. Each change has an independent segregation verdict. The deployment creator is the actor the deployment tool reports. When the tool reports a service or bot, the control reports an exception rather than inferring the human behind that account. A result with `satisfied: false` still contains the deployment evidence and findings. A malformed or unmatched event fails with exit 2. Keep both the source event and the evidence, indexed by the source deployment and status ids to distinguish repeated deliveries from new events.

## Record and sign an access review

The `controls-access-review` request protocol is `engineering-assurance.controls-access-review-request/v1`. Its `input` holds `governance`, `review` and, for a subsequent review, the `previous` review document. The `review` object has protocol `engineering-assurance.access-review/v1`, an id, system and owner references, `period_start`, `period_end`, `reviewed_at`, `next_due_at`, optional `previous_review_id`, and an `access` object with arrays `code`, `production` and `data`. Include every reviewed permission. An empty array confirms that the area has no permissions. A permission includes `principal`, `permission`, `description`, and `decision`. A completed removal decision looks like:

```json
{
  "decision": "remove_completed",
  "removed_at": "2026-03-01T09:00:00Z",
  "evidence": "fictional access removal event 84"
}
```

Use `{"decision":"retain"}` for continuing access or `{"decision":"remove_open"}` for an outstanding removal. Carry outstanding removals forward into the next period until a completed removal is recorded. Retrieve the exact immutable preceding review retained by the organization and independently verify its signature and identity before supplying it. Keep the preceding signature and evidence alongside it. Continuity is evaluated against that supplied document; the current review's verification does not authenticate the preceding review. The system owner's role assignment must cover the review instant, and the next due date must follow that instant.

```sh
engineering-assurance-production-controls controls-access-review --request - < review-request.json > review-prepared.json
```

The prepared result contains the review document, the SHA-256 digest of its canonical JSON, the governance snapshot and the approval tag message. The system owner places `tag_message` into a message file, then signs an annotated Git tag in the private evidence repository using their configured signing key. The FR-041 verifier accepts the tag's binding to the review id and digest. Here the example tag is `reviews/orders-2026-03`:

```sh
jq -r .tag_message review-prepared.json > review-message.txt
git tag -s -F review-message.txt reviews/orders-2026-03
```

The caller supplies the trusted allowed-signers file or immutable revision containing its mappings. The signer principal in those mappings must be the system owner's exact governance principal reference. Verify with a request document of protocol `engineering-assurance.controls-access-review-verify-request/v1`, the same `input`, the absolute `repository` directory containing the signed tag, the `tag` name and `allowed_signers` source. For gitsign, the same optional `gitsign` and `identity_registry` inputs as `approval-verify` are available.

```sh
engineering-assurance-production-controls controls-access-review-verify --approval-verifier /opt/engineering-assurance/bin/engineering-assurance --request - < verify-request.json > review-verification.json
```

Only `status: verified` confirms a valid signature by the authorized system owner over that exact review and meaning. Retain the immutable tag object and the result, which includes the delegated signature verification and trust details. Altered review content or a different signer yields `unverified`. A valid signature confirms the owner's recorded review decisions. The organization still has to enact outstanding removals, retain the records and sign its next scheduled review.

## Report on a control period

`controls-period-report` joins the retained deployments, changes, access events and signed reviews of one period into a population, a sample and a list of deficiencies. It also lists the grants still held and each holder of an access event of the period whom no verified review lists; such a period is not complete and its sample does not pass. The report sees only the collected events: access granted before the period, with no event in it, is in neither list. To find it, compare the signed review with the access system. A change or deployment made to installed equipment has no repository or deployment event. Record it in a site register and name the register in the approved definition: `site_change` or `site_deployment` as the source of the stream, and the approved policy in `site_policy`. Give your decision for each of these events in `sites`, with its evidence. Decide `authorized` or `violation` only with evidence, and `unknown` otherwise.

The [session for a control owner](session-control-period.md) goes through a dated fictional period with every command and its expected result. The [requirement](../spec/functional/FR-110-control-period-report.md) describes the request.
