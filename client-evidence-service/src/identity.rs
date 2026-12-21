// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Organizational identity mapping over a verified OIDC bearer token (FR-107).
//!
//! SAML federation terminates at the customer's identity broker. The broker
//! issues the same audience-scoped token as a native OIDC provider, so neither
//! a SAML assertion nor a forwarded identity header is trusted here.

use std::collections::{BTreeMap, BTreeSet};

use ix_trace_rs::implements;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Serialize};

const MAX_POLICY_BYTES: usize = 1024 * 1024;
const MAX_TOKEN_BYTES: usize = 16 * 1024;
const MAX_TOKEN_LIFETIME: u64 = 3600;

/// A role granted to an organizational identity by the client operator.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientRole {
    /// May read the private evidence view.
    Reader,
    /// Organization recognizes this person as a signer.
    Signer,
    /// Organization recognizes this person as an approver.
    Approver,
}

/// The customer-configured authentication route associated with an issuer.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Federation {
    /// A direct `OpenID Connect` identity provider.
    Oidc,
    /// An `OpenID Connect` broker that authenticates against a SAML provider.
    SamlBroker,
}

/// The mapped organizational identity resulting from successful authentication.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AuthenticatedPerson {
    /// Exact organization principal identifier.
    pub principal: String,
    /// Explicit grants from the protected identity policy.
    pub roles: BTreeSet<ClientRole>,
    /// The provider issuer that verified the token.
    pub issuer: String,
    /// The federation route configured for that trusted issuer.
    pub federation: Federation,
    /// The provider's immutable subject identifier.
    pub subject: String,
}

/// A federated authentication or identity-policy refusal.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum IdentityError {
    /// The customer's identity-policy document was invalid.
    #[error("invalid organizational identity policy")]
    InvalidPolicy,
    /// A bearer token was absent, malformed, expired, or untrusted.
    #[error("organizational identity authentication failed")]
    Unauthenticated,
    /// The verified identity has no authorized organizational mapping.
    #[error("organizational identity is not authorized")]
    Unauthorized,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPolicy {
    protocol: String,
    providers: Vec<Provider>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    issuer: String,
    audience: String,
    federation: Federation,
    keys: Vec<ProviderKey>,
    people: Vec<IdentityBinding>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderKey {
    key_id: String,
    rsa_public_pem: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdentityBinding {
    subject: String,
    principal: String,
    roles: Vec<ClientRole>,
}

struct TrustedProvider {
    audience: String,
    keys: BTreeMap<String, DecodingKey>,
    people: BTreeMap<String, AuthenticatedPerson>,
}

/// Administrator-provisioned provider keys and immutable subject bindings.
/// It is loaded independently of browser input and can contain multiple
/// issuers, including an OIDC provider that brokers a SAML identity provider.
pub struct ClientIdentityPolicy {
    providers: BTreeMap<String, TrustedProvider>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    exp: u64,
    iat: u64,
    azp: Option<String>,
    // Provider extension claims are deliberately not interpreted. Authorization
    // uses only the administrator's bindings below, even if a token has roles.
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    Single(String),
    Multiple(Vec<String>),
}

impl Audience {
    fn permits(&self, expected: &str, authorized_party: Option<&str>) -> bool {
        let matches = match self {
            Self::Single(audience) => audience == expected,
            Self::Multiple(audiences) => {
                audiences.iter().any(|audience| audience == expected)
                    && (audiences.len() == 1 || authorized_party == Some(expected))
            }
        };
        matches && authorized_party.is_none_or(|party| party == expected)
    }
}

impl ClientIdentityPolicy {
    /// Parse the operator's `engineering-assurance.client-identity/v1` policy.
    /// Keys are pinned RSA public keys from the provider's trusted publishing
    /// channel. A policy can hold multiple key IDs during a rotation.
    ///
    /// # Errors
    /// Returns [`IdentityError::InvalidPolicy`] for malformed, ambiguous or
    /// unsupported provider or identity bindings.
    #[implements("FR-107-AC-4")]
    pub fn parse(bytes: &[u8]) -> Result<Self, IdentityError> {
        if bytes.len() > MAX_POLICY_BYTES {
            return Err(IdentityError::InvalidPolicy);
        }
        let raw: RawPolicy =
            serde_json::from_slice(bytes).map_err(|_| IdentityError::InvalidPolicy)?;
        if raw.protocol != "engineering-assurance.client-identity/v1" || raw.providers.is_empty() {
            return Err(IdentityError::InvalidPolicy);
        }
        let mut providers = BTreeMap::new();
        for raw_provider in raw.providers {
            let issuer = raw_provider.issuer;
            if !valid_issuer(&issuer)
                || !valid_identity(&raw_provider.audience)
                || raw_provider.keys.is_empty()
                || raw_provider.people.is_empty()
            {
                return Err(IdentityError::InvalidPolicy);
            }
            let mut keys = BTreeMap::new();
            for key in raw_provider.keys {
                if !valid_identity(&key.key_id) {
                    return Err(IdentityError::InvalidPolicy);
                }
                let decoding_key = DecodingKey::from_rsa_pem(key.rsa_public_pem.as_bytes())
                    .map_err(|_| IdentityError::InvalidPolicy)?;
                if keys.insert(key.key_id, decoding_key).is_some() {
                    return Err(IdentityError::InvalidPolicy);
                }
            }
            let mut people = BTreeMap::new();
            for binding in raw_provider.people {
                if !valid_identity(&binding.subject)
                    || !valid_identity(&binding.principal)
                    || binding.roles.is_empty()
                {
                    return Err(IdentityError::InvalidPolicy);
                }
                let roles: BTreeSet<_> = binding.roles.iter().copied().collect();
                if roles.len() != binding.roles.len() {
                    return Err(IdentityError::InvalidPolicy);
                }
                let person = AuthenticatedPerson {
                    principal: binding.principal,
                    roles,
                    issuer: issuer.clone(),
                    federation: raw_provider.federation,
                    subject: binding.subject.clone(),
                };
                if people.insert(binding.subject, person).is_some() {
                    return Err(IdentityError::InvalidPolicy);
                }
            }
            if providers
                .insert(
                    issuer,
                    TrustedProvider {
                        audience: raw_provider.audience,
                        keys,
                        people,
                    },
                )
                .is_some()
            {
                return Err(IdentityError::InvalidPolicy);
            }
        }
        Ok(Self { providers })
    }

    /// Authenticate an audience-scoped bearer token against the configured
    /// providers and return its organizational mapping. It never uses a key
    /// URL, principal, or role taken from an unverified claim.
    ///
    /// # Errors
    /// Returns a typed refusal for an untrusted token or missing mapping.
    #[implements("FR-107-AC-4", "FR-107-AC-5")]
    pub fn authenticate(&self, token: &str) -> Result<AuthenticatedPerson, IdentityError> {
        if token.is_empty() || token.len() > MAX_TOKEN_BYTES {
            return Err(IdentityError::Unauthenticated);
        }
        let header = decode_header(token).map_err(|_| IdentityError::Unauthenticated)?;
        if header.alg != Algorithm::RS256 {
            return Err(IdentityError::Unauthenticated);
        }
        let key_id = header
            .kid
            .as_deref()
            .ok_or(IdentityError::Unauthenticated)?;
        // A key ID is meaningful only within an issuer. Try the configured
        // issuers that hold that ID and require the exact issuer and audience
        // in the verified token. An unverified issuer selects no trust root.
        for (issuer, provider) in &self.providers {
            let Some(key) = provider.keys.get(key_id) else {
                continue;
            };
            let mut validation = Validation::new(Algorithm::RS256);
            validation.set_issuer(&[issuer]);
            validation.set_audience(&[&provider.audience]);
            validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
            validation.validate_nbf = true;
            validation.leeway = 0;
            let Ok(verified) = decode::<Claims>(token, key, &validation) else {
                continue;
            };
            let claims = verified.claims;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| IdentityError::Unauthenticated)?
                .as_secs();
            if claims.iss != *issuer
                || claims.iat > now
                || claims.exp <= now
                || claims
                    .exp
                    .checked_sub(claims.iat)
                    .is_none_or(|duration| duration > MAX_TOKEN_LIFETIME)
                || !claims
                    .aud
                    .permits(&provider.audience, claims.azp.as_deref())
            {
                return Err(IdentityError::Unauthenticated);
            }
            return provider
                .people
                .get(&claims.sub)
                .cloned()
                .ok_or(IdentityError::Unauthorized);
        }
        Err(IdentityError::Unauthenticated)
    }
}

fn valid_identity(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 1024
        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn valid_issuer(issuer: &str) -> bool {
    valid_identity(issuer)
        && issuer.strip_prefix("https://").is_some_and(|rest| {
            let authority = rest.split('/').next().unwrap_or_default();
            !authority.is_empty() && !issuer.contains(['@', '?', '#', '\\'])
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde_json::{Value, json};
    use std::{
        path::Path,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };

    pub(crate) fn signing_keys(directory: &Path) -> (EncodingKey, String) {
        let private = directory.join("private.pem");
        let public = directory.join("public.pem");
        let generated = Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
                "-out",
            ])
            .arg(&private)
            .output()
            .unwrap();
        assert!(generated.status.success());
        let extracted = Command::new("openssl")
            .args(["pkey", "-in"])
            .arg(&private)
            .args(["-pubout", "-out"])
            .arg(&public)
            .output()
            .unwrap();
        assert!(extracted.status.success());
        (
            EncodingKey::from_rsa_pem(&std::fs::read(private).unwrap()).unwrap(),
            std::fs::read_to_string(public).unwrap(),
        )
    }

    pub(crate) fn policy(
        issuer: &str,
        public: &str,
        federation: Federation,
    ) -> ClientIdentityPolicy {
        ClientIdentityPolicy::parse(
            &serde_json::to_vec(&policy_document(issuer, public, federation)).unwrap(),
        )
        .unwrap()
    }

    pub(crate) fn policy_document(issuer: &str, public: &str, federation: Federation) -> Value {
        json!({
            "protocol": "engineering-assurance.client-identity/v1",
            "providers": [{
                "issuer": issuer, "audience": "evidence-view", "federation": federation,
                "keys": [{"key_id":"fixture", "rsa_public_pem":public}],
                "people": [{"subject":"person-001", "principal":"jane-reviewer", "roles":["approver"]}]
            }]
        })
    }

    pub(crate) fn claims(issuer: &str) -> Value {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        json!({"iss":issuer,"aud":"evidence-view","sub":"person-001","iat":now,"exp":now+300,"roles":["signer"],"principal":"invented"})
    }

    pub(crate) fn token(key: &EncodingKey, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("fixture".into());
        encode(&header, claims, key).unwrap()
    }

    #[test]
    #[trace("FR-107-AC-4")]
    fn verifies_provider_or_broker_token_and_uses_only_bound_roles() {
        let temp = tempfile::tempdir().unwrap();
        let (key, public) = signing_keys(temp.path());
        let forged_dir = tempfile::tempdir().unwrap();
        let (forged_key, _) = signing_keys(forged_dir.path());
        for (issuer, federation) in [
            ("https://oidc.example.test", Federation::Oidc),
            ("https://saml-broker.example.test", Federation::SamlBroker),
        ] {
            let policy = policy(issuer, &public, federation);
            let claims = claims(issuer);
            let person = policy.authenticate(&token(&key, &claims)).unwrap();
            assert_eq!(person.principal, "jane-reviewer");
            assert_eq!(person.federation, federation);
            assert_eq!(person.roles, BTreeSet::from([ClientRole::Approver]));
            assert_eq!(
                policy.authenticate(&token(&forged_key, &claims)),
                Err(IdentityError::Unauthenticated)
            );
            for (name, value) in [
                ("iss", json!("https://untrusted.example.test")),
                ("aud", json!("another-app")),
                ("exp", json!(1)),
                ("nbf", json!(u64::MAX / 2)),
                ("iat", json!(u64::MAX / 2)),
                ("aud", json!(["evidence-view", "another-app"])),
            ] {
                let mut bad = claims.clone();
                bad[name] = value;
                assert_eq!(
                    policy.authenticate(&token(&key, &bad)),
                    Err(IdentityError::Unauthenticated),
                    "claim {name}"
                );
            }
            let mut unknown = claims.clone();
            unknown["sub"] = json!("not-mapped");
            assert_eq!(
                policy.authenticate(&token(&key, &unknown)),
                Err(IdentityError::Unauthorized)
            );
        }
    }
}
