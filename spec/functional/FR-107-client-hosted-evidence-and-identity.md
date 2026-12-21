---
id: FR-107
title: "Client-hosted private evidence and federated organizational identity"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-054"
    type: "depends_on"
  - target: "ix://agent-ix/engineering-assurance/FR-055"
    type: "depends_on"
  - target: "ix://agent-ix/engineering-assurance/FR-056"
    type: "depends_on"
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "references"
---

# FR-107: Client-hosted private evidence and federated organizational identity

## Description

Tracked by Linear EA-289. A customer can retain assurance records in an object store in its own cloud account and authenticate people using its identity provider. The separate client evidence service consumes the public Engineering Assurance record and private-store interfaces. Its publisher runs in the customer's signing workload; its hosted view uses a separate read-only workload. Engineering Assurance delegates federation and cryptographic verification to established identity and storage software. The client operator controls the destination, permissions, retention, and identity mapping. The existing record forms, signed outcome semantics, and release and receipt decisions retain their meanings.

## Behavior

- The client evidence service SHALL accept an explicit logical private-store namespace in `owner/name` form and a separate customer object-storage destination for Amazon S3, Azure Blob Storage, or Google Cloud Storage from its operator-protected deployment configuration.
- The publisher SHALL construct a private-store sink through the existing `SinkLayer` interface using that logical destination. The service passes no cloud URI to the sink's destination field.
- The object-storage adapter SHALL map the exact configured logical destination to the customer cloud destination, using the customer's workload credentials and a key prefix `stores/<owner-hex>/<name-hex>/` for each logical namespace. The hex components are the lowercase hexadecimal encodings of the exact UTF-8 namespace components. The adapter writes to no secondary destination on failure.
- The adapter SHALL use the provider's canonical HTTPS object endpoint for the configured bucket or Azure account and container, with the validated AWS region when applicable. It SHALL refuse SDK endpoint overrides and explicit GCS SDK service-account overrides that can change the data endpoint. Provider workload credentials and standard application default credentials remain supported.
- The adapter SHALL use provider-enforced atomic create-if-absent operations for immutable record objects.
- When the proposed object bytes equal the stored bytes, the adapter SHALL preserve the stored bytes.
- When the proposed object bytes differ from existing bytes, the adapter SHALL refuse the write.
- When the result of a create is unknown, the adapter SHALL fail closed until the stored state is read and validated.
- The adapter SHALL preserve the canonical FR-054 and FR-056 private and public forms and receipt-input contracts.
- The adapter SHALL write a canonical `engineering-assurance.cloud-signed-outcome/v1` envelope containing `protocol`, `evidence`, and `signature_bundle` at the record's `outcome.json` key. The `evidence` object has protocol `engineering-assurance.cloud-terminal-outcome/v1`, `repository`, `destination` (the logical namespace), `cloud_destination`, `effective_target` (HTTPS host, object path prefix and AWS region or null), `record_id`, `sink` (`private_store`), and `status` (`published` or `refused`). The delegated record-publisher identity signs the canonical bytes of that evidence object, binding the outcome to the exact repository, logical namespace, cloud destination and effective target. This is the cloud service's retained proof of the same FR-054 terminal outcome.
- The adapter SHALL validate a retained outcome and its signer before classifying replay or returning approval evidence.
- The adapter SHALL permit at most one selected-sink invocation for each record identifier.
- When preparing a private record, the adapter SHALL establish an immutable claim at the record's `claim.json` key before creating a query index or private record. The canonical JSON claim contains `private_sha256` (lowercase SHA-256 of the canonical private form) and `approval_index` (the exact object key for the approval index entry, or null when the private form has no approval statement). The adapter SHALL refuse a conflicting claim before creating any index entry. It SHALL validate the claim and applicable index before accepting retained private bytes.
- When retaining an approval statement, the adapter SHALL create the claimed immutable index entry before preparing the private record. The index key within the logical namespace is `approval-index/<query-sha256>/<record-id>.json`, with lowercase SHA-256 over the canonical JSON array of exact repository, pull request and merged commit. Its value is the canonical record identifier. The adapter refuses an approval statement that does not bind one exact query.
- When reading an approval query, the adapter SHALL list the exact query prefix through the provider's paginated object listing. The adapter validates every indexed private record, its terminal outcome and exact query binding; a missing, incomplete or mismatched indexed record fails the lookup closed. Unrelated retained records do not impose a repository-wide object-count bound on the query.
- The hosted evidence view SHALL require an identity provider-issued signed bearer token for each read.
- The view SHALL verify its signature with a configured provider key, the configured issuer and audience, and the validity interval.
- The view SHALL refuse an absent or unrecognized subject. OIDC clients can supply a token from their configured provider. SAML clients use an identity broker that validates the assertion and issues an OIDC token for the same hosted audience.
- The view SHALL verify broker-issued tokens by the same identity-provider token rule.
- The view SHALL map the exact verified issuer and subject using administrator-configured principal and role bindings.
- The view SHALL authorize only the mapped reader, signer or approver roles.
- The view SHALL return the mapped principal and roles.
- The view SHALL ignore caller-supplied principal and role claims for authorization and treat sign-in as authentication only.
- The view SHALL expose only the explicitly configured repository's retained evidence through authenticated reads.
- The view SHALL refuse invalid record identifiers and malformed or incomplete retained records.
- The view SHALL keep bearer tokens and cloud credentials out of returned evidence.
- Customer deployment documentation SHALL describe configuring cloud credentials, create-only object permissions, immutable retention and provider audit logs, identity provider and broker trust, readers, data flow, and retention.
- The operator SHALL configure and retain these provider controls independently of the application credential.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-107-AC-1 | With an explicit logical private-store namespace and supported cloud destination, the actual AWS, Azure and GCS builders address the configured bucket or account/container through their canonical HTTPS endpoint. An invalid namespace, the publishing repository as destination, an invalid cloud destination, or a custom SDK endpoint override is refused. The existing Git sink contract remains valid. | Test |
| FR-107-AC-2 | Two preparations of the same record identifier result in at most one new record. Concurrent different approval queries for one identifier leave only the winning claim's index. Identical object replay preserves the bytes and different bytes fail. A transport failure before or after claim or index creation, or before private create, permits safe creation on identical retry after validating retained objects; a lost response after private create leaves incomplete evidence and cannot authorize a selected-sink invocation on retry. No failure triggers fallback publication. | Test |
| FR-107-AC-3 | A cloud-retained record with its signed terminal outcome can be read and replayed through the existing record interfaces; incomplete or inconsistent records, absent or mismatched claims, untrusted outcomes, and outcomes for another repository, logical namespace, cloud destination or effective target fail closed. Receipt inputs and approval evidence remain retrievable by their exact queries, including when unrelated retained objects exceed 100,000. A dangling, incomplete or mismatched approval index fails closed. | Test |
| FR-107-AC-4 | A correctly signed token from a configured OIDC provider or SAML-federating broker resolves to the configured principal and roles. Wrong signature, issuer, audience, validity interval, or subject yields refusal. Role and principal claims in the token cannot elevate that binding. | Test |
| FR-107-AC-5 | An authenticated approver can retrieve retained evidence in the configured repository. Missing or invalid authentication, unmapped subjects, invalid record identifiers and incomplete retained records yield refusal and no private evidence. | Test |
| FR-107-AC-6 | The client security overview explains data flow, readers, configuration of OIDC and SAML federation, credential boundaries, outbound signing and timestamp services and metadata, provider retention and access auditing, and the customer account acceptance exercise. | Inspection |
| FR-107-AC-7 | In a separately administered cloud account, publish a fictional record, read and replay it without rewriting objects, observe its retained outcome and storage audit. As an approver, sign in through the direct OIDC provider and read the record. Repeat through the customer-configured SAML broker with a validated SAML assertion exchanged for an OIDC session and read the same record as the mapped approver. An unmapped identity cannot read that record through either sign-in route. | Demonstration |

## Constraints

| ID | Constraint | Type | Validation |
|----|------------|------|------------|
| FR-107-CON-1 | The application SHALL NOT attempt an overwrite or deletion of a retained evidence object, expose cloud credentials to the identity provider or browser, or transmit customer evidence to a public log when the private sink is selected. | Design | Test |
| FR-107-CON-2 | The customer operator owns provider retention and data-event auditing, identity brokering and TLS termination. A passing local adapter test SHALL NOT be represented as proof of those live controls. | Design | Inspection |

## Dependencies

- **Upstream:** FR-054, FR-055, FR-056 and FR-064.
