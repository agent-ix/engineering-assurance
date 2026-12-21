# Customer-hosted evidence and sign-in

The evidence store is owned and operated by the customer. An Engineering Assurance publisher transfers canonical private evidence, the linked public form where one exists, the signed publication outcome, and receipt inputs directly to the customer's storage service. Its workload credential can create new objects and retrieve retained objects. A separate read-only credential serves the hosted evidence view. The identity provider or broker receives the login request and authenticates the person. It does not receive the evidence content or the storage credential. A browser sees a private record only after the view verifies its identity token and finds an authorized organization identity binding.

## Storage and audit

Select a destination in the protected `.engineering-assurance/sinks.json` policy. For a private source repository, an example is:

```json
{
  "protocol": "engineering-assurance.sink-config/v1",
  "sink": "private_store",
  "private_store": {"destination": "s3://fictional-client-evidence"}
}
```

Supported forms are `s3://bucket`, `az://storageaccount/container` (the account name has no hyphen), and `gs://bucket`. The existing Git-repository destination remains supported. Use a separate bucket or container per customer trust boundary. The service process obtains cloud credentials and region settings from the provider's workload identity or its administrator-managed environment. Do not place secrets, session tokens, custom endpoints, or access keys in the protected sink document. The administrator controls any provider endpoint overrides in the service environment.

Provision the bucket, container, encryption keys and audit-log destination in the customer's account. Prevent public access, and grant the publisher only object create, get, and list permissions. Give the hosted view only get and list permissions. The provider controls the storage audit and retention independently of the application's workload credential.

| Provider | Customer configuration |
|---|---|
| Amazon S3 | Use a customer-owned bucket, versioning, Object Lock retention and a bucket policy that requires `If-None-Match: *` on evidence writes. Deny object deletion and retention changes to the application credential. Enable CloudTrail object read and write data events. |
| Azure Blob Storage | Create a private container with an appropriate locked immutable retention policy. Scope the publisher's custom data-plane permissions to creating and reading blobs in that container. Do not grant delete or policy modification. Export blob read and write resource logs to a protected log destination. |
| Google Cloud Storage | Use a private bucket with an appropriate locked retention policy and scoped object-creator and object-viewer permissions for the publisher, object-viewer alone for the hosted view. Enable Cloud Audit Logs data reads and writes for the bucket's project. |

Choose the retention interval and audit retention with the customer's records owner. Keep retention administration and audit administration separate from both application roles. Use the provider's current conditional-write, retention and data-event configuration guidance.

Engineering Assurance creates each object using the provider's atomic conditional write. It never requests overwrite or delete. It checks an existing record's bytes and its signed final outcome before accepting an identical replay. An incomplete record or an untrusted outcome stops publication and prevents an authenticated read. The customer operations team may investigate the retained partial evidence using its own audit access. Use a new record identifier for a new publish attempt. Audit events in the storage service identify the workload credential. To audit the person who viewed an object, retain identity-provider sign-in events and reverse-proxy access logs in the customer's log store. Correlate the authenticated subject, request path and time with the provider event. Keep bearer tokens, credentials and response bodies out of HTTP logs.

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

The view configuration has protocol `engineering-assurance.client-evidence-view/v1`, numeric `port`, exact `repository` (`owner/repository`), `destination` (the same cloud bucket/container as the publisher), `identity_policy` (the document above), `workflow_identities` (the publisher's trusted protected workflow identities document), and `publisher_repository`, `publisher_workflow_path` and `publisher_ref` selecting the existing record publisher entry. The client operator obtains the workflow identities document from the protected publishing repository and deploys it through an administrator-controlled configuration channel. The view verifies retained outcomes against that role before rendering private evidence. Launch with:

```sh
engineering-assurance client-evidence-serve --config ./client-view.json
```

Do not expose the loopback port through another proxy that bypasses TLS, redirects or identity-provider authentication. The application rejects malformed or unrecognized tokens, unmapped users, invalid record IDs, incomplete records, and untrusted terminal outcomes without returning private content. The UI role mapping does not change the protected workflow identity used to verify evidence.

## Customer acceptance exercise

Use a fictional repository and a separate cloud account administered by the customer's cloud team. Use its protected policy to select the cloud destination and publish an approval or a receipt through the existing Engineering Assurance flow. Confirm the record forms and the signed terminal outcome in the customer's bucket and record the provider's audit event. Replay the exact record identifier and compare bytes and object versions. Attempt a conflicting write using the application credential. Confirm refusal and the original objects. Confirm only the intended destination received private data and the public log was untouched. Check that provider-managed retention and restricted credentials remain in force.

Open the hosted `/identity` and `/evidence/{record-id}` via the HTTPS authentication proxy. First authenticate as the configured approver through the direct OIDC provider and confirm the exact principal and role; repeat through the SAML broker, observing the IdP's signed SAML response validated at the broker, the successful OIDC session issued by the broker, and the expected identity binding in the returned view. Repeat with an unmapped identity and without a session; neither request may expose private evidence. Retain the cloud account identifier (redacted where needed), audit events, provider configuration evidence, record ID and the results of both sign-in routes in the customer's review record. Do not retain the session token or the raw SAML assertion in that review record.

The local adapter and identity-token tests exercise the application contracts against isolated fixtures. The separate-account publication, provider retention and audit, and actual OIDC and SAML login exchange require the customer environment; their completion is recorded independently.
