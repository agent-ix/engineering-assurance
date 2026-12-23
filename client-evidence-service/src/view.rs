// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Read-only authenticated hosted evidence view (FR-107).

use std::{collections::BTreeSet, net::SocketAddr, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use ix_trace_rs::implements;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    cloud_objects::CloudObjects,
    destination::ClientCloudDestination,
    identity::{AuthenticatedPerson, ClientIdentityPolicy, ClientRole, IdentityError},
    private_store::CloudPrivateStore,
    publisher::{RawStoreConfig, StoreConfig},
};
use engineering_assurance::{attestation_signing::BundleVerifier, record_sink::form::RecordId};

const MAX_CONFIG_BYTES: usize = 2 * 1024 * 1024;

/// The client-hosted view could not be configured or started.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum EvidenceViewError {
    /// The operator's policy or local listener configuration was invalid.
    #[error("invalid client evidence view configuration")]
    InvalidConfig,
    /// The cloud provider or local listener could not be reached.
    #[error("client evidence view unavailable")]
    Unavailable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    protocol: String,
    port: u16,
    store: RawStoreConfig,
    identity_policy: Value,
}

/// The local deployment configuration. The client operator supplies this file
/// outside the browser and sets permissions on its configuration and workload
/// credentials. The publisher identity is the same protected identity that
/// signs the retained FR-054 outcomes.
pub struct EvidenceViewConfig {
    port: u16,
    store: StoreConfig,
    identity_policy: ClientIdentityPolicy,
}

impl EvidenceViewConfig {
    /// Parse `engineering-assurance.client-evidence-view/v1`.
    ///
    /// # Errors
    /// Returns an error for invalid provider, organization or publisher policy.
    #[implements("FR-107-AC-5")]
    pub fn parse(bytes: &[u8]) -> Result<Self, EvidenceViewError> {
        if bytes.len() > MAX_CONFIG_BYTES {
            return Err(EvidenceViewError::InvalidConfig);
        }
        let raw: RawConfig =
            serde_json::from_slice(bytes).map_err(|_| EvidenceViewError::InvalidConfig)?;
        if raw.protocol != "engineering-assurance.client-evidence-view/v1" || raw.port == 0 {
            return Err(EvidenceViewError::InvalidConfig);
        }
        let identity_policy = ClientIdentityPolicy::parse(
            &serde_json::to_vec(&raw.identity_policy)
                .map_err(|_| EvidenceViewError::InvalidConfig)?,
        )
        .map_err(|_| EvidenceViewError::InvalidConfig)?;
        let store =
            StoreConfig::from_raw(raw.store).map_err(|_| EvidenceViewError::InvalidConfig)?;
        Ok(Self {
            port: raw.port,
            store,
            identity_policy,
        })
    }
}

struct ViewState {
    config: EvidenceViewConfig,
    objects: CloudObjects,
    verifier: Arc<dyn BundleVerifier + Send + Sync>,
    slots: Arc<tokio::sync::Semaphore>,
}

/// Start a read-only service on loopback. HTTPS and the browser sign-in flow
/// are provided by the client operator's identity-aware reverse proxy. Every
/// evidence response still validates the bearer token at this boundary.
///
/// # Errors
/// Returns an error when the cloud connection or listener cannot be started.
#[implements("FR-107-AC-5")]
pub fn serve(
    config: EvidenceViewConfig,
    verifier: Arc<dyn BundleVerifier + Send + Sync>,
) -> Result<(), EvidenceViewError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .max_blocking_threads(8)
        .build()
        .map_err(|_| EvidenceViewError::Unavailable)?;
    runtime.block_on(async move {
        let address = SocketAddr::from(([127, 0, 0, 1], config.port));
        let destination = ClientCloudDestination::parse(config.store.cloud_destination())
            .map_err(|_| EvidenceViewError::InvalidConfig)?;
        let objects =
            CloudObjects::connect(&destination).map_err(|_| EvidenceViewError::Unavailable)?;
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .map_err(|_| EvidenceViewError::Unavailable)?;
        axum::serve(
            listener,
            router(Arc::new(ViewState {
                config,
                objects,
                verifier,
                slots: Arc::new(tokio::sync::Semaphore::new(8)),
            })),
        )
        .await
        .map_err(|_| EvidenceViewError::Unavailable)
    })
}

fn router(state: Arc<ViewState>) -> Router {
    Router::new()
        .route("/identity", get(identity))
        .route("/evidence/{record_id}", get(evidence))
        .with_state(state)
}

#[implements("FR-107-AC-5")]
fn authenticate(
    headers: &HeaderMap,
    policy: &ClientIdentityPolicy,
) -> Result<AuthenticatedPerson, StatusCode> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let token = values
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if values.next().is_some() {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let person = policy.authenticate(token).map_err(|error| match error {
        IdentityError::Unauthorized => StatusCode::FORBIDDEN,
        IdentityError::Unauthenticated | IdentityError::InvalidPolicy => StatusCode::UNAUTHORIZED,
    })?;
    let view_roles = BTreeSet::from([ClientRole::Reader, ClientRole::Signer, ClientRole::Approver]);
    if person.roles.is_disjoint(&view_roles) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(person)
}

fn private_response(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn refusal(status: StatusCode) -> Response {
    let mut response = private_response(status.into_response());
    if status == StatusCode::UNAUTHORIZED {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
}

async fn identity(State(state): State<Arc<ViewState>>, headers: HeaderMap) -> Response {
    match authenticate(&headers, &state.config.identity_policy) {
        Ok(person) => private_response(Json(person).into_response()),
        Err(status) => refusal(status),
    }
}

#[implements("FR-107-AC-5", "FR-107-AC-8", "FR-107-AC-9")]
async fn evidence(
    State(state): State<Arc<ViewState>>,
    headers: HeaderMap,
    Path(record_id): Path<String>,
) -> Response {
    let person = match authenticate(&headers, &state.config.identity_policy) {
        Ok(person) => person,
        Err(status) => return refusal(status),
    };
    let Ok(record_id) = RecordId::try_from(record_id) else {
        return refusal(StatusCode::BAD_REQUEST);
    };
    let Ok(slot) = Arc::clone(&state.slots).try_acquire_owned() else {
        return refusal(StatusCode::SERVICE_UNAVAILABLE);
    };
    let result = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let store = CloudPrivateStore::new(
            state.objects.clone(),
            state.config.store.destination(),
            state.config.store.cloud_destination(),
            state.config.store.repository(),
            None,
            state.verifier.as_ref(),
            state.config.store.publisher_policy(),
        )
        .map_err(|_| EvidenceViewError::Unavailable)?;
        let record = store.read_record(&record_id).map_err(|error| {
            // Only the operator learns which object is lost or altered. The
            // requester gets a refusal without detail.
            eprintln!("evidence record {} refused: {error}", record_id.as_str());
            EvidenceViewError::Unavailable
        })?;
        Ok::<_, EvidenceViewError>(json!({"identity": person, "record": record}))
    })
    .await;
    match result {
        Ok(Ok(body)) => private_response(Json(body).into_response()),
        _ => refusal(StatusCode::BAD_GATEWAY),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        identity::{
            Federation,
            tests::{claims, policy_document, signing_keys, token},
        },
        private_store::tests::{
            DESTINATION, FixtureSignatures, RECORD_ID, approval_record, finish_as, memory_store,
            publisher_policy,
        },
        publisher::tests::store_config_document,
    };
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use engineering_assurance::record_sink::{
        config::SinkKind,
        form::{PublicRecord, Signature},
        sink::{ApprovalStatementPublishOutcome, PrivateStore, Signer, StorePreparation},
    };
    use ix_trace_rs::trace;
    use object_store::{ObjectStoreExt, memory::InMemory};
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use tower::ServiceExt;

    async fn request(app: &Router, path: &str, bearer: Option<&str>) -> Response {
        let mut builder = Request::builder().uri(path);
        if let Some(bearer) = bearer {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        }
        app.clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    #[trace("FR-107-AC-4", "FR-107-AC-5")]
    async fn hosted_view_requires_verified_oidc_or_broker_identity_before_reading() {
        let objects = CloudObjects::from_provider(Arc::new(InMemory::new()));
        let seed = objects.clone();
        tokio::task::spawn_blocking(move || {
            let policy = publisher_policy();
            let store = memory_store(seed, &policy);
            let record = approval_record();
            assert_eq!(
                store
                    .prepare_record(
                        DESTINATION,
                        record.private(),
                        record.public(),
                        SinkKind::PrivateStore
                    )
                    .unwrap(),
                StorePreparation::NewRecord
            );
            finish_as(&store, &record, ApprovalStatementPublishOutcome::Published);
        })
        .await
        .unwrap();
        let keys = tempfile::tempdir().unwrap();
        let (signing_key, public_key) = signing_keys(keys.path());
        for (issuer, federation) in [
            ("https://idp.example.test", Federation::Oidc),
            ("https://broker.example.test", Federation::SamlBroker),
        ] {
            let app = router(Arc::new(ViewState {
                config: EvidenceViewConfig::parse(&serde_json::to_vec(&json!({
                    "protocol":"engineering-assurance.client-evidence-view/v1", "port":8080,
                    "store":store_config_document(), "identity_policy":policy_document(issuer, &public_key, federation)
                })).unwrap()).unwrap(),
                verifier: Arc::new(FixtureSignatures),
                objects: objects.clone(),
                slots: Arc::new(tokio::sync::Semaphore::new(8)),
            }));
            let path = format!("/evidence/{RECORD_ID}");
            for bearer in [None, Some("invalid")] {
                let response = request(&app, &path, bearer).await;
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
                assert!(
                    to_bytes(response.into_body(), 1024)
                        .await
                        .unwrap()
                        .is_empty()
                );
            }
            let claims = claims(issuer);
            let approved = token(&signing_key, &claims);
            let response = request(&app, &path, Some(&approved)).await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            let body: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                    .unwrap();
            assert_eq!(body["identity"]["principal"], "jane-reviewer");
            assert_eq!(body["identity"]["roles"], json!(["approver"]));
            assert_eq!(
                body["record"]["private"]["ticket_text"],
                "Fictional private change evidence"
            );
            assert!(!body.to_string().contains(&approved));
            let who = request(&app, "/identity", Some(&approved)).await;
            assert_eq!(who.status(), StatusCode::OK);
            let mut wrong = claims;
            wrong["sub"] = json!("unmapped");
            let response = request(&app, &path, Some(&token(&signing_key, &wrong))).await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert!(
                to_bytes(response.into_body(), 1024)
                    .await
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(
                request(&app, "/evidence/invalid", Some(&approved))
                    .await
                    .status(),
                StatusCode::BAD_REQUEST
            );
            let missing = request(
                &app,
                "/evidence/0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e35",
                Some(&approved),
            )
            .await;
            assert_eq!(missing.status(), StatusCode::BAD_GATEWAY);
            assert!(
                to_bytes(missing.into_body(), 1024)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    }

    const RECORD_KEYS: &str =
        "stores/66696374696f6e616c/65766964656e6365/records/66696374696f6e616c/6c6564676572";

    /// The stored objects of one record, by file name.
    type Stored = BTreeMap<&'static str, Vec<u8>>;

    /// How the fixture record was finished before somebody changed the store.
    #[derive(Clone, Copy, Debug)]
    enum Finished {
        Published,
        Refused,
        RefusedWithPublicForm,
    }

    fn seed(objects: CloudObjects, finished: Finished) {
        let policy = publisher_policy();
        let store = memory_store(objects, &policy);
        let record = approval_record();
        let preparation = store.prepare_record(
            DESTINATION,
            record.private(),
            record.public(),
            SinkKind::PrivateStore,
        );
        assert_eq!(preparation.unwrap(), StorePreparation::NewRecord);
        match finished {
            Finished::Published => {
                finish_as(&store, &record, ApprovalStatementPublishOutcome::Published);
            }
            Finished::RefusedWithPublicForm => {
                finish_as(&store, &record, ApprovalStatementPublishOutcome::Refused);
            }
            Finished::Refused => store
                .write_publish_outcome(
                    DESTINATION,
                    record.id(),
                    SinkKind::PrivateStore,
                    ApprovalStatementPublishOutcome::Refused,
                )
                .unwrap(),
        }
    }

    /// Finish a record, change its stored objects with `alter`, and return the
    /// answer of the authenticated view.
    async fn view_after(
        finished: Finished,
        alter: impl FnOnce(&mut Stored),
    ) -> (StatusCode, Value) {
        let provider = Arc::new(InMemory::new());
        let objects = CloudObjects::from_provider(provider.clone());
        let seeded = objects.clone();
        tokio::task::spawn_blocking(move || seed(seeded, finished))
            .await
            .unwrap();
        let key = |name: &str| {
            object_store::path::Path::parse(format!("{RECORD_KEYS}/{RECORD_ID}/{name}")).unwrap()
        };
        let names = ["claim.json", "private.json", "public.json", "outcome.json"];
        let mut stored = Stored::new();
        for name in names {
            if let Ok(object) = provider.get(&key(name)).await {
                stored.insert(name, object.bytes().await.unwrap().to_vec());
            }
        }
        alter(&mut stored);
        for name in names {
            match stored.remove(name) {
                Some(bytes) => drop(provider.put(&key(name), bytes.into()).await.unwrap()),
                None => provider.delete(&key(name)).await.unwrap(),
            }
        }
        let keys = tempfile::tempdir().unwrap();
        let (signing_key, public_key) = signing_keys(keys.path());
        let issuer = "https://idp.example.test";
        let app = router(Arc::new(ViewState {
            config: EvidenceViewConfig::parse(&serde_json::to_vec(&json!({
                "protocol":"engineering-assurance.client-evidence-view/v1", "port":8080,
                "store":store_config_document(), "identity_policy":policy_document(issuer, &public_key, Federation::Oidc)
            })).unwrap()).unwrap(),
            verifier: Arc::new(FixtureSignatures),
            objects,
            slots: Arc::new(tokio::sync::Semaphore::new(8)),
        }));
        let bearer = token(&signing_key, &claims(issuer));
        let response = request(&app, &format!("/evidence/{RECORD_ID}"), Some(&bearer)).await;
        let status = response.status();
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        if status != StatusCode::OK {
            assert!(body.is_empty(), "a refusal carries no detail");
            return (status, Value::Null);
        }
        (status, serde_json::from_slice(&body).unwrap())
    }

    fn edit(stored: &mut Stored, name: &'static str, change: impl FnOnce(&mut Value)) {
        let mut document = serde_json::from_slice(&stored[name]).unwrap();
        change(&mut document);
        stored.insert(name, serde_json_canonicalizer::to_vec(&document).unwrap());
    }

    fn alter_private(stored: &mut Stored) {
        edit(stored, "private.json", |private| {
            private["ticket_text"] = json!("ALTERED BY STORAGE WRITER");
        });
    }

    fn alter_private_and_claim(stored: &mut Stored) {
        alter_private(stored);
        let digest = format!("{:x}", Sha256::digest(&stored["private.json"]));
        edit(stored, "claim.json", |claim| {
            claim["private_sha256"] = json!(digest);
        });
    }

    fn alter_statement_and_claim(stored: &mut Stored) {
        edit(stored, "private.json", |private| {
            private["statement"]["statement"]["predicate"]["meaning"] = json!("ALTERED");
        });
        alter_private_and_claim(stored);
    }

    fn alter_public(stored: &mut Stored) {
        edit(stored, "public.json", |public| {
            public["verdicts"] = json!({"approval": "unsatisfied"});
            public["signature"] = json!("Zm9yZ2Vk");
        });
    }

    fn plant_public(stored: &mut Stored, signature: Option<&str>) {
        let mut public = approval_record().public().clone();
        public.signature = signature.map(|text| Signature::try_from(text).unwrap());
        assert_eq!(
            stored.insert("public.json", public.entry_bytes().unwrap()),
            None
        );
    }

    /// Another public form of the same record that the publisher did sign.
    fn signed_public(verdict: &str) -> Vec<u8> {
        let mut document = serde_json::to_value(approval_record().public()).unwrap();
        document["verdicts"] = json!({"approval": verdict});
        let mut public = PublicRecord::from_json(&serde_json::to_vec(&document).unwrap()).unwrap();
        let signature = FixtureSignatures
            .sign_record_without_public_log(&public.signed_bytes().unwrap())
            .unwrap();
        public.signature = Some(Signature::try_from(signature).unwrap());
        public.entry_bytes().unwrap()
    }

    /// Change the signed statement and sign it again as the publisher.
    fn sign_outcome_again(stored: &mut Stored, change: impl FnOnce(&mut Value)) {
        edit(stored, "outcome.json", |envelope| {
            change(&mut envelope["evidence"]);
            let statement = serde_json_canonicalizer::to_vec(&envelope["evidence"]).unwrap();
            envelope["signature_bundle"] = json!(
                FixtureSignatures
                    .sign_without_public_log(&statement)
                    .unwrap()
            );
        });
    }

    fn as_v1(statement: &mut Value) {
        statement["protocol"] = json!("engineering-assurance.cloud-terminal-outcome/v1");
        statement.as_object_mut().unwrap().remove("forms");
    }

    #[tokio::test]
    #[trace("FR-107-AC-5", "FR-107-AC-8")]
    async fn altered_forms_are_never_shown_beside_the_original_signed_outcome() {
        type Case = (&'static str, Finished, fn(&mut Stored));
        let refused: [Case; 12] = [
            (
                "control: claim not updated",
                Finished::Published,
                alter_private,
            ),
            (
                "control: signed outcome altered",
                Finished::Published,
                |stored| {
                    edit(stored, "outcome.json", |outcome| {
                        outcome["evidence"]["status"] = json!("refused");
                    });
                },
            ),
            (
                "private form and claim altered",
                Finished::Published,
                alter_private_and_claim,
            ),
            (
                "public form altered, signature forged",
                Finished::Published,
                alter_public,
            ),
            ("all forms altered", Finished::Published, |stored| {
                alter_private_and_claim(stored);
                alter_public(stored);
            }),
            ("forged public form added", Finished::Refused, |stored| {
                plant_public(stored, Some("Zm9yZ2Vk"));
            }),
            ("unsigned public form added", Finished::Refused, |stored| {
                plant_public(stored, None);
            }),
            ("signed public form added", Finished::Refused, |stored| {
                stored.insert("public.json", signed_public("satisfied"));
            }),
            ("other signed public form", Finished::Published, |stored| {
                stored.insert("public.json", signed_public("unsatisfied"));
            }),
            ("public form removed", Finished::Published, |stored| {
                stored.remove("public.json");
            }),
            (
                "public form of a refusal removed",
                Finished::RefusedWithPublicForm,
                |stored| {
                    stored.remove("public.json");
                },
            ),
            ("claim removed", Finished::Published, |stored| {
                stored.remove("claim.json");
            }),
        ];
        let mut served = Vec::new();
        for (name, finished, alter) in refused {
            if view_after(finished, alter).await.0 != StatusCode::BAD_GATEWAY {
                served.push(name);
            }
        }
        assert_eq!(served, [""; 0], "altered records were served");
        for finished in [
            Finished::Published,
            Finished::Refused,
            Finished::RefusedWithPublicForm,
        ] {
            let (status, body) = view_after(finished, |_| {}).await;
            assert_eq!(status, StatusCode::OK, "{finished:?}");
            assert_eq!(body["record"]["integrity"]["state"], "verified");
        }
    }

    #[tokio::test]
    #[trace("FR-107-AC-9", "FR-107-AC-12")]
    async fn a_record_signed_without_form_digests_is_shown_as_not_provable() {
        type Case = (&'static str, Finished, fn(&mut Stored));
        let shown: [Case; 3] = [
            ("published", Finished::Published, |_| {}),
            ("refused", Finished::Refused, |_| {}),
            // Nothing in an old record reveals a change of this text, so the
            // answer has to say that its integrity is not provable.
            (
                "private form and claim altered",
                Finished::Published,
                alter_private_and_claim,
            ),
        ];
        for (name, finished, alter) in shown {
            let (status, body) = view_after(finished, |stored| {
                sign_outcome_again(stored, as_v1);
                alter(stored);
            })
            .await;
            assert_eq!(status, StatusCode::OK, "{name}");
            let integrity = &body["record"]["integrity"];
            assert_eq!(integrity["state"], "not_provable", "{name}");
            assert!(
                integrity["explanation"]
                    .as_str()
                    .is_some_and(|text| text.contains("cannot be proven")),
                "{name}"
            );
        }
        let refused: [Case; 5] = [
            ("claim not updated", Finished::Published, alter_private),
            (
                "approval statement and claim altered",
                Finished::Published,
                alter_statement_and_claim,
            ),
            (
                "public form altered, signature forged",
                Finished::Published,
                alter_public,
            ),
            ("forged public form added", Finished::Refused, |stored| {
                plant_public(stored, Some("Zm9yZ2Vk"));
            }),
            ("public form removed", Finished::Published, |stored| {
                stored.remove("public.json");
            }),
        ];
        for (name, finished, alter) in refused {
            let (status, _) = view_after(finished, |stored| {
                sign_outcome_again(stored, as_v1);
                alter(stored);
            })
            .await;
            assert_eq!(status, StatusCode::BAD_GATEWAY, "{name}");
        }
    }

    #[tokio::test]
    #[trace("FR-107-AC-9")]
    async fn a_store_writer_cannot_turn_a_new_record_into_an_old_one() {
        type Case = (&'static str, fn(&mut Stored));
        let attempts: [Case; 5] = [
            ("rewritten as v1 without a signing identity", |stored| {
                edit(stored, "outcome.json", |outcome| {
                    as_v1(&mut outcome["evidence"]);
                });
            }),
            ("only the protocol rewritten", |stored| {
                edit(stored, "outcome.json", |outcome| {
                    outcome["evidence"]["protocol"] =
                        json!("engineering-assurance.cloud-terminal-outcome/v1");
                });
            }),
            ("signed v1 outcome of another record", |stored| {
                sign_outcome_again(stored, |statement| {
                    as_v1(statement);
                    statement["record_id"] = json!("0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e35");
                });
            }),
            ("signed v1 statement with digests", |stored| {
                sign_outcome_again(stored, |statement| {
                    statement["protocol"] =
                        json!("engineering-assurance.cloud-terminal-outcome/v1");
                });
            }),
            ("signed v2 statement without digests", |stored| {
                sign_outcome_again(stored, |statement| {
                    statement.as_object_mut().unwrap().remove("forms");
                });
            }),
        ];
        for (name, alter) in attempts {
            let (status, _) = view_after(Finished::Published, alter).await;
            assert_eq!(status, StatusCode::BAD_GATEWAY, "{name}");
        }
    }
}
