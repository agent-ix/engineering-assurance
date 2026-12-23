# Customer-hosted evidence and sign-in

The evidence store is owned and operated by the customer. An Engineering Assurance publisher transfers canonical private evidence, the linked public form where one exists, the signed publication outcome, and receipt inputs directly to the customer's storage service. Its workload credential can create new objects and retrieve retained objects. A separate read-only credential serves the hosted evidence view. The identity provider or broker receives the login request and authenticates the person. It does not receive the evidence content or the storage credential. A browser sees a private record only after the view verifies its identity token and finds an authorized organization identity binding.

## Storage and audit

The independently deployable Rust package lives in `client-evidence-service/`. Build or install the binary using its committed Cargo lockfile:

```sh
cargo install --locked --path client-evidence-service
```

The `engineering-assurance-client-evidence` program is not part of a release, and no checksum is published for a copy you build yourself. Record the commit you built from with the evidence the program produces.

Select a destination in the customer deployment's protected store configuration, `client-store.json`. For example:

```json
{
  "protocol": "engineering-assurance.client-store/v1",
  "repository": "fictional/ledger",
  "destination": "fictional/evidence",
  "cloud_destination": "s3://fictional-client-evidence",
  "workflow_identities": {
    "protocol": "engineering-assurance.workflow-identities/v1",
    "identities": [{
      "role": "record_publisher",
      "issuer": "<exact publisher issuer from protected workflow policy>",
      "repository": "fictional/ledger",
      "workflow_path": ".github/workflows/publish.yml",
      "ref": "refs/heads/main"
    }]
  },
  "publisher_repository": "fictional/ledger",
  "publisher_workflow_path": ".github/workflows/publish.yml",
  "publisher_ref": "refs/heads/main"
}
```

The logical `destination` is a distinct `owner/name` namespace for the existing record sink; the cloud adapter maps that exact namespace to the separate `cloud_destination`. Supported cloud forms are `s3://bucket`, `az://storageaccount/container` (the account name has no hyphen), and `gs://bucket`. The adapter partitions objects by the logical namespace under `stores/<owner-hex>/<name-hex>/`. Existing Git-repository users continue to select their Git destination through the main Engineering Assurance CLI. Use a separate bucket or container per customer trust boundary. The service process obtains cloud credentials and region settings from the provider's workload identity or its administrator-managed environment. Do not place secrets, session tokens or access keys in the protected deployment document. The adapter refuses custom SDK object endpoints, including service-account endpoint overrides in GCS credentials. It uses HTTPS with the canonical S3 regional host and bucket path, Azure account host and container path, or GCS host and bucket path. The provider transport refuses redirects. Configure the same AWS region for the publisher and the read-only view; when no region is supplied, the S3 builder uses `us-east-1`. Standard GCS application default credentials are supported. Replace the example workflow identities object with the actual protected policy for the publisher and select its exact record-publisher entry.

Provision the bucket, container, encryption keys and audit-log destination in the customer's account. Prevent public access, and grant the publisher only object create, get, and list permissions. Give the hosted view only get and list permissions. The provider controls the storage audit and retention independently of the application's workload credential.

| Provider | Customer configuration |
|---|---|
| Amazon S3 | Use a customer-owned bucket, versioning, Object Lock retention and a bucket policy that requires `If-None-Match: *` on evidence writes. Deny object deletion and retention changes to the application credential. Enable CloudTrail object read and write data events. |
| Azure Blob Storage | Create a private container with an appropriate locked immutable retention policy. Scope the publisher's custom data-plane role to `blobs/add/action` and `blobs/read` in that container. Do not grant `blobs/write`, which can overwrite, or delete or policy modification. Export blob read and write resource logs to a protected log destination. |
| Google Cloud Storage | Use a private bucket with an appropriate locked retention policy and scoped object-creator and object-viewer permissions for the publisher, object-viewer alone for the hosted view. Enable Cloud Audit Logs data reads and writes for the bucket's project. |

### Store permissions that keep a finished record safe

The publisher needs to create, get and list objects. The view needs to get and list them. Grant nothing more. With these permissions, conditional writes and no overwrite or delete, nobody who holds an application credential can change a finished record.

| Permission in the wrong hands | What it allows | What Engineering Assurance shows |
|---|---|---|
| Create only | Adding objects that did not exist, such as a public form beside a refused record | The view refuses the record: the signed outcome says that there is no public form |
| Create only | Adding a folder with a record identifier and unreadable content | Every approval lookup of the repository fails and names the object. See [Restore lookups that a record stops](#restore-lookups-that-a-record-stops) |
| Overwrite | Changing a private form, public form, claim or index entry | The view refuses the record. A record signed before digests existed is shown as `not_provable` |
| Delete | Removing one object of a record | The view refuses the record, and an approval lookup reports a lost index entry by name |
| Delete, for a whole record | Removing every trace | Nothing. Only provider retention prevents this, and only the audit log shows it |

Versioning alone does not protect a record. An overwrite creates a new version, and readers get the newest one. Object Lock and versioned retention keep the old version for an investigation, but they do not stop the new one either. Deny the overwrite itself. Test this with the publisher's credential and the provider's own command-line tool, because Engineering Assurance never tries it: an unconditional overwrite and a delete of a fictional object must both be refused.

Choose the retention interval and audit retention with the customer's records owner. Keep retention administration and audit administration separate from both application roles. Use the provider's current conditional-write, retention and data-event configuration guidance.

Engineering Assurance creates each object using the provider's atomic conditional write. It never requests overwrite or delete. It checks an existing record's bytes and its signed final outcome before accepting an identical replay. An incomplete record or an untrusted outcome stops publication and prevents an authenticated read. The customer operations team may investigate the retained partial evidence using its own audit access. Retry an identical publication with its original record identifier. Assign a new record identifier to each new record. Audit events in the storage service identify the workload credential. To audit the person who viewed an object, retain identity-provider sign-in events and reverse-proxy access logs in the customer's log store. Correlate the authenticated subject, request path and time with the provider event. Keep bearer tokens, credentials and response bodies out of HTTP logs.

Each record identifier first receives an immutable `claim.json` object binding the digest of its canonical private form to the exact approval index key, if applicable. Approval statements are indexed by the SHA-256 digest of the canonical repository, pull request and merged commit tuple. The publisher creates the claimed index before the corresponding private record. Competing publications with different private forms for the same identifier cannot create additional index entries. Lookup lists only the exact query prefix across all provider pages and validates each indexed record, its claim and its signed final outcome. Each lookup also compares a listing of the repository's records with a listing of the index. When a record names an index entry of this query that no longer exists, the lookup fails and names the entry instead of returning a list without it. When nothing tells which query such a record belongs to, every lookup of the repository fails and names the object. The two listings need about one request for each 1,000 objects in the store. Total repository history does not impose an object-count limit on a query. A dangling or mismatched index entry fails the query closed. A failure creating a claim or index, or before private creation, permits an identical retry to validate the retained objects and complete the record. An indeterminate private creation with retained private bytes and missing terminal proof requires investigation. Claims, index entries and records share the provider's retention and audit controls.

Publish through the existing private sink interface from the customer's authorized record-publisher CI workload. The service consumes an `engineering-assurance.client-evidence-publish/v1` request with the `public` and `private` record forms and returns the existing typed sink result. Use an unsigned public form paired with its exact private record identifier. For instance, a fictional receipt request can contain:

```json
{
  "protocol": "engineering-assurance.client-evidence-publish/v1",
  "public": {
    "protocol": "engineering-assurance.record-public/v1",
    "record_id": "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e34",
    "kind": "change_record",
    "subject": {"kind": "repo", "id": "fictional/ledger"},
    "references": []
  },
  "private": {
    "protocol": "engineering-assurance.record-private/v1",
    "record_id": "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e34",
    "ticket_text": "Fictional change evidence"
  }
}
```

The publisher uses the existing Sigstore signer and the customer-managed trust root. In CI, grant the authorized publisher workload its ambient signing identity and the restricted object-store credential. Provision a trusted Sigstore root document from the organization's established trusted-root distribution process, independent of the record request. Run:

```sh
engineering-assurance-client-evidence publish --config ./client-store.json --trusted-root ./trusted-root.json --request ./record.json
```

The private signing path uses the GitHub Sigstore instance, whose signing service configuration is embedded in the installed signer. The publisher needs outbound TLS access to its GitHub Actions ambient OIDC token service, Fulcio at `fulcio.githubapp.com`, the timestamp authority at `timestamp.githubapp.com`, and the cloud provider's workload identity and storage services. Fulcio receives the workload identity token, ephemeral public key and proof of key possession and returns a short-lived signing certificate. The evidence bytes are hashed and signed locally. The timestamp authority receives an RFC 3161 request containing a SHA-256 imprint of the signature and returns the timestamp token. The signer assembles the certificate, signature, evidence digest and timestamp into a bundle locally. The GitHub signing instance has no Rekor transparency-log submission on this path. Verification uses the supplied trusted-root document.

Private and public record forms, receipt input content, approval statements, terminal-outcome evidence, evidence digests and assembled signature bundles are retained in the customer store. The signing services receive the workload identity claims (including workflow and repository identity), the certificate request, signature imprint and ordinary request metadata such as source address and request time. The timestamp imprint represents the signature rather than the evidence content; the evidence payload itself is signed locally. Cloud credential exchanges likewise disclose the workload's identity to its provider. The customer should account for these service-side metadata disclosures when deciding its signing and audit policy. The hosted view uses local verification and its read-only cloud credential, with browser sign-in handled by the selected identity provider or SAML broker.

The cloud terminal proof records the repository, logical destination, exact cloud destination, effective HTTPS host and object path prefix (and AWS region when applicable), record identifier, sink, final status and the digests of the record forms in the signed evidence object. This location binding prevents a copied outcome from establishing authority in another logical namespace or cloud destination. The record and receipt-input forms remain those of Engineering Assurance. The package also implements its public `PrivateStore`, `ReceiptInputReader`, `ReceiptInputWriter` and `ApprovalStatementReader` traits for native callers.

## What a returned record proves

`GET /evidence/{record-id}` returns the record with an `integrity` object. Its `state` is for a program and its `explanation` is for a person.

| `state` | Meaning |
|---|---|
| `verified` | The signed outcome names the SHA-256 digests of the private and the public form, and both match. |
| `not_provable` | The record was signed by a version that did not sign these digests. The signature proves the result, `published` or `refused`. It does not prove that the private form shown is the one that was published. |

A program must accept only `verified`. It must treat every other value, and a record without `integrity`, as not verified. A program written for an earlier version does not know this member and still gets status 200, so add the check to it.

Each object of a record is checked against something signed, or is marked as not proven:

| Object | Check |
|---|---|
| `outcome.json` | Signed by the record publisher. The signature is verified on every read. |
| `private.json` | Its digest is in the signed outcome. In a `not_provable` record it is not. There, only an approval statement is proven: the signed public form names its digest. |
| `public.json` | Its own signature is verified against the record publisher on every read. Its digest, or the statement that there is no public form, is in the signed outcome. In a `not_provable` record that second check is missing. |
| `claim.json` and the approval index entry | Not signed. Both must equal the values computed from the private form. |
| Receipt input | Not signed and not part of a record. The view never returns it. Code that reads it through `ReceiptInputReader` gets it as not proven. |

A refused record returns status 502 and an empty body. The service writes the name of the lost or altered object to its standard error, so keep that output in the operator's log. The name is an object key without the customer namespace. It holds no evidence content.

### Check records that are not provable

A `not_provable` record is not known to be altered. If it is an approval with a public form, its approval statement is proven, because the signed public form names the digest of the statement; a record with another statement is refused. Nothing in the store proves the other content of the private form, such as the ticket text, so compare that with a source outside the record:

1. If your storage permissions always denied overwrite, the storage audit log and the list of object versions confirm it. Each of `private.json`, `public.json`, `claim.json` and `outcome.json` must have one version, written by the publisher's identity.
2. If you still have the original request, run `publish` again with the same record identifier. It returns `published` only when the stored private form is byte for byte the one in the request. It writes and signs nothing.
3. Otherwise treat the private form as unproven. To keep it as evidence, publish it again under a new record identifier after a person confirmed the content.

An old record does not become `verified` later. The publisher cannot know what the record held when it was first signed.

The approval lookup still returns the approvals of `not_provable` records. The signature of each statement proves who approved, and the signed public form proves that the result `published` belongs to that statement. An old record without a public form is always `refused` and is returned as refused.

### What a lookup cannot find

An approval lookup reports a lost index entry while the record's claim or private form still names it. When only the outcome or the public form of a record is left, it reports the lost private form. It cannot report:

- a record that was deleted completely;
- an index entry that was deleted while the claim was also overwritten so that it names no index, or while a false entry for the same record was created under another query or under `reviewed`. Reading that record by its identifier refuses it.

These need delete permission in the store. Keep retention locked, and alert on delete events in the storage audit log.

### Restore lookups that a record stops

One record can stop every approval lookup of the repository. This happens when the record has no index entry and its claim and private form are lost or unreadable, because it could belong to any query. Leaving it out would hide a lost approval.

1. Read the object key in the standard error of the service, after `approval lookup refused:`. It holds the record identifier.
2. Find in the storage audit log who created, changed or deleted the objects in that record's folder.
3. If an object was deleted or changed, restore its original bytes from the earlier object version or a backup. The lookup then works again.
4. If the record was never a real one, delete its folder. If retention forbids that, create an object `approval-index/reviewed/<record-id>.json` below the namespace prefix `stores/<owner-hex>/<name-hex>/`, with the content `{}`. Use an operator identity, not the publisher's, so that the audit log shows who decided it.

The `reviewed` entry says that a person checked the record and that no approval is missing. Lookups then pass over the record. Reading it by its identifier stays refused. Alert on new objects below `approval-index/reviewed/`.

## Update the view before the publisher

A view from an older version refuses records that a newer publisher signed. Update the hosted view and every other reader before the publisher.

## Organizational sign-in

The view verifies RS256-signed bearer tokens from the configured issuer with a dedicated audience and an administrator-pinned RSA public key. The token lifetime must not exceed one hour. The issuer's immutable subject identifies an organization person. The client config maps that subject to a principal and the `reader`, `signer`, or `approver` role. The signer and approver labels describe the person's organization role. Signing an assurance record still requires its existing cryptographic signing operation and identity checks.

For OIDC, register a confidential application with the organization's identity provider, restricted to the evidence service. Use a client-controlled authentication proxy in front of the loopback service. Configure the proxy for the identity provider's issuer, application audience and HTTPS callback. For example, an OIDC proxy can use the `pass_authorization_header` setting of OAuth2 Proxy to forward the authenticated ID token. Make the proxy replace incoming authorization and identity headers on its upstream request. Use secure cookies, normal redirect URI checks, and TLS. The upstream also verifies the token for every private read.

For SAML, register the customer-managed identity broker as the SAML service provider in the organization's IdP. The broker validates the assertion's signing trust, issuer, response/recipient, audience, timing and correlation, maps the SAML identity to a durable broker subject, and establishes the OIDC session for the evidence application. A broker such as Keycloak can receive SAML assertions and expose an OIDC application to the proxy. Use a dedicated broker realm and application that require the configured SAML identity provider for authentication. Disable alternate login paths and automatic account linking by mutable attributes such as email. Configure the proxy against the broker's issuer and pin the broker's signing public key in the view. The view treats the verified broker token as the identity-provider boundary; it does not parse raw SAML assertions or trust forwarded user or group headers.

An example identity policy is below. The PEM placeholder is to be replaced by the actual provider public key acquired through the customer's trusted provider metadata process. Configure separate entries for a direct OIDC issuer and a SAML-broker issuer when both are available. Keep the configured public key identifiers synchronized with provider rotation, allowing the old and new public keys during the transition. Remove stale keys and mappings after the permitted token lifetime and revoke the relevant provider/proxy sessions immediately on access removal.

```json
{
  "protocol": "engineering-assurance.client-identity/v1",
  "providers": [
    {
      "issuer": "<OIDC issuer HTTPS URL>",
      "audience": "evidence-view",
      "federation": "oidc",
      "keys": [{"key_id": "current", "rsa_public_pem": "<issuer public PEM>"}],
      "people": [{"subject": "person-001", "principal": "reviewer-one", "roles": ["approver"]}]
    },
    {
      "issuer": "<SAML broker issuer HTTPS URL>",
      "audience": "evidence-view",
      "federation": "saml_broker",
      "keys": [{"key_id": "current", "rsa_public_pem": "<broker public PEM>"}],
      "people": [{"subject": "federated-001", "principal": "reviewer-one", "roles": ["approver", "signer"]}]
    }
  ]
}
```

The view returns the verified `issuer`, `subject`, configured federation route, principal and grants from this policy. It ignores provider-supplied role and principal claims. Changes to a mapping require client administrator access to the deployment file and a service restart. Protect that file and the workflow identities document against changes by ordinary users and the application credential.

## Hosted view deployment

Run the view within the customer trust boundary alongside its TLS and sign-in proxy. The view binds to `127.0.0.1` on the configured port and supports `GET /identity` and `GET /evidence/{record-id}`. The latter returns the retained record from the one repository in the deployment file. There are no write routes. Responses containing identities or evidence have `Cache-Control: no-store`.

The view configuration has protocol `engineering-assurance.client-evidence-view/v1`, numeric `port`, `store` (the complete `client-store.json` document above), and `identity_policy` (the complete identity document above). The client operator obtains the workflow identities document from the protected publishing repository and deploys it through an administrator-controlled configuration channel. The view verifies retained outcomes against that role and location before rendering private evidence. Run the service with its read-only cloud credential and the same trusted Sigstore root:

```sh
engineering-assurance-client-evidence serve --config ./client-view.json --trusted-root ./trusted-root.json
```

Do not expose the loopback port through another proxy that bypasses TLS, redirects or identity-provider authentication. The application rejects malformed or unrecognized tokens, unmapped users, invalid record IDs, incomplete records, and untrusted terminal outcomes without returning private content. The UI role mapping does not change the protected workflow identity used to verify evidence.

## Customer acceptance exercise

Use a fictional repository and a separate cloud account administered by the customer's cloud team. Use its protected deployment configuration to select the cloud destination and publish a record via the `publish` command in the authorized signing workload. Confirm the record forms and the signed terminal outcome in the customer's bucket and record the provider's audit event. Replay the exact record request and compare bytes and object versions. Interrupt a publication after its claim is stored, repeat the request, and confirm that it is published: a provider can answer the create of an existing object with a permission refusal, and the publisher then compares the stored bytes. Attempt a conflicting write using the application credential. Confirm refusal and the original objects. With the same credential and the provider's own tool, attempt an unconditional overwrite and a delete, and confirm that the provider refuses both. Confirm only the intended destination received private data and the public log was untouched. Check that provider-managed retention and restricted credentials remain in force.

Open the hosted `/identity` and `/evidence/{record-id}` via the HTTPS authentication proxy. First authenticate as the configured approver through the direct OIDC provider and confirm the exact principal and role; repeat through the SAML broker, observing the IdP's signed SAML response validated at the broker, the successful OIDC session issued by the broker, and the expected identity binding in the returned view. Repeat with an unmapped identity and without a session; neither request may expose private evidence. Retain the cloud account identifier (redacted where needed), audit events, provider configuration evidence, record ID and the results of both sign-in routes in the customer's review record. Do not retain the session token or the raw SAML assertion in that review record.

The local adapter and identity-token tests exercise the application contracts against isolated fixtures. The separate-account publication, provider retention and audit, and actual OIDC and SAML login exchange require the customer environment; their completion is recorded independently.
