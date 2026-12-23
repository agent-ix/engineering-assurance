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
- The adapter SHALL write a canonical `engineering-assurance.cloud-signed-outcome/v1` envelope containing `protocol`, `evidence`, and `signature_bundle` at the record's `outcome.json` key. The `evidence` object has protocol `engineering-assurance.cloud-terminal-outcome/v2`, `repository`, `destination` (the logical namespace), `cloud_destination`, `effective_target` (HTTPS host, object path prefix and AWS region or null), `record_id`, `sink` (`private_store`), `status` (`published` or `refused`), and `forms`. The `forms` object has exactly `private_sha256` and `public_sha256`, the lowercase SHA-256 of the exact retained bytes of `private.json` and `public.json`; `public_sha256` is null when the record has no public form. The delegated record-publisher identity signs the canonical bytes of that evidence object, binding the outcome to the exact repository, logical namespace, cloud destination, effective target and retained record forms. This is the cloud service's retained proof of the same FR-054 terminal outcome.
- The adapter SHALL validate a retained outcome and its signer before classifying replay or returning approval evidence.
- When the retained outcome names the record forms, the adapter SHALL compare both digests, or the signed absence of a public form, with the retained objects before returning evidence or classifying replay.
- The adapter SHALL verify the signature of every retained public form it reads, over the public form's canonical bytes without its `signature` member, against the same record-publisher identity as the outcome.
- The adapter SHALL refuse a record whose public form and private form do not belong together. A public form of kind `approval` and an approval statement in the private form require each other, and `hashes.statement` of the public form equals the SHA-256 of the canonical statement (FR-056-AC-7). A `hashes.private_form`, when present, equals the SHA-256 of the canonical private form. The adapter SHALL apply this rule before it prepares a record, before it signs an outcome, and whenever it reads a record that has a public form, for v1 and v2 outcomes.
- The adapter SHALL sign an outcome only when the public form's signature verifies and the retained private form equals the form that the same publisher instance prepared.
- The adapter SHALL accept an outcome with protocol `engineering-assurance.cloud-terminal-outcome/v1`, which has no `forms` member, as proof of the publication result only. It SHALL refuse a v1 statement that has `forms` and a v2 statement that has none, and SHALL sign no v1 statement.
- When returning a record, the adapter SHALL state its integrity: `verified` when the signed outcome names the record forms, `not_provable` for a v1 outcome, with an explanation for a person.
- The adapter SHALL permit at most one selected-sink invocation for each record identifier.
- When preparing a private record, the adapter SHALL establish an immutable claim at the record's `claim.json` key before creating a query index or private record. The canonical JSON claim contains `private_sha256` (lowercase SHA-256 of the canonical private form) and `approval_index` (the exact object key for the approval index entry, or null when the private form has no approval statement). The adapter SHALL refuse a conflicting claim before creating any index entry. It SHALL validate the claim and applicable index before accepting retained private bytes.
- When retaining an approval statement, the adapter SHALL create the claimed immutable index entry before preparing the private record. The index key within the logical namespace is `approval-index/<query-sha256>/<record-id>.json`, with lowercase SHA-256 over the canonical JSON array of exact repository, pull request and merged commit. Its value is the canonical record identifier. The adapter refuses an approval statement that does not bind one exact query.
- When reading an approval query, the adapter SHALL list the exact query prefix through the provider's paginated object listing. The adapter validates every indexed private record, its terminal outcome and exact query binding; a missing, incomplete or mismatched indexed record fails the lookup closed. Unrelated retained records do not impose a repository-wide object-count bound on the query.
- When reading an approval query, the adapter SHALL fail the lookup as lost evidence when a retained record's claim, or its private form when the claim is lost, names an approval index entry of that query that does not exist. The adapter SHALL find such a record by comparing the listings of the repository's records and of the approval index, reading only the records that have no index entry and whose claim can name one. A claim without any record form is an unfinished publication and not lost evidence.
- When the listing shows a public form or an outcome of a record that has no claim, no private form and no index entry, the adapter SHALL fail every approval lookup of the repository and name the lost private form.
- When a record has no index entry and neither its claim nor its private form can tell which query it belongs to, the adapter SHALL fail every approval lookup of the repository and name the object that cannot be read, because the record can belong to any query.
- The adapter SHALL ignore a folder below the repository's records whose name is not a record identifier.
- The adapter SHALL treat an entry `approval-index/reviewed/<record-id>.json`, which only the customer operator creates, as an index entry of no query. The operator uses it to restore lookups after investigating a named record that retention forbids to delete. Reading that record by its identifier stays refused.
- When the provider refuses a create for missing permission, the adapter SHALL read the object. It SHALL treat the create as meeting an existing object when the object exists, and as failed otherwise.
- The adapter SHALL name a lost, incomplete or inconsistent object by its key within the logical namespace in the error it returns, without any retained content. The service SHALL write that name to its own standard error and SHALL NOT return it to a requester.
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
- The view SHALL return the integrity state of the record in its `integrity` member.
- The view SHALL keep bearer tokens and cloud credentials out of returned evidence.
- The adapter SHALL document that receipt inputs carry no signature and are returned as not proven.
- Customer deployment documentation SHALL describe which store permissions keep a finished record unalterable, how to check records whose integrity is not provable, what a lookup cannot detect, and how to restore lookups that a named record stops. It SHALL tell programs to accept only the integrity state `verified` and to treat every other value and a missing member as not verified.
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
| FR-107-AC-8 | The view refuses, with an empty body, a record whose private form was altered together with its claim, whose public form was altered with a forged signature or replaced by another validly signed public form, whose named public form was removed, or whose signed outcome says that it has no public form while one is present. An unaltered record is returned with integrity `verified`. | Test |
| FR-107-AC-9 | A record with a v1 outcome is returned with integrity `not_provable` and an explanation, and never as `verified`; its approval statements and its replay keep working. A forged public form is refused for it too. A v2 outcome rewritten as v1, a v1 statement with `forms`, and a v2 statement without `forms` are refused. | Test |
| FR-107-AC-10 | After the approval index entry of a retained approval record is deleted, the lookup of that query fails and names the index entry, also when another approval of the query remains and when the claim or the private form is deleted as well. A query that never had approvals, beside records without approvals and unfinished claims, returns an empty list, and more than 100,000 unrelated objects do not change either answer. | Test |
| FR-107-AC-11 | The publisher signs no outcome when the retained private form differs from the form it prepared or when the public form's signature does not verify. | Test |
| FR-107-AC-12 | A record whose private form holds an approval statement other than the one that its signed public form names, or holds none, or whose public form is not of kind `approval`, is refused on read, in the approval lookup and on replay, also with a v1 outcome and an adjusted claim and index. The publisher refuses to prepare or sign such a pair and stores nothing for it. | Test |
| FR-107-AC-13 | After the claim, the private form and the index entry of a record are deleted while its outcome or public form remains, the approval lookup fails and names the lost private form. | Test |
| FR-107-AC-14 | A record without an index entry whose claim is unreadable is looked up through its private form. When that is unreadable or missing too, every approval lookup of the repository fails and names the object. A `reviewed` entry for the record restores the lookups, and the record itself stays refused. A folder whose name is not a record identifier changes no answer. | Test |
| FR-107-AC-15 | When the provider answers a create of an existing object with a permission refusal, an identical retry succeeds and different bytes are refused; when the object does not exist, the create fails. | Test |

## Constraints

| ID | Constraint | Type | Validation |
|----|------------|------|------------|
| FR-107-CON-1 | The application SHALL NOT attempt an overwrite or deletion of a retained evidence object, expose cloud credentials to the identity provider or browser, or transmit customer evidence to a public log when the private sink is selected. | Design | Test |
| FR-107-CON-2 | The customer operator owns provider retention and data-event auditing, identity brokering and TLS termination. A passing local adapter test SHALL NOT be represented as proof of those live controls. | Design | Inspection |

## Dependencies

- **Upstream:** FR-054, FR-055, FR-056 and FR-064.
