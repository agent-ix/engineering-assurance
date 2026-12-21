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
    attestation_signing::{
        BundleVerifier, TransparencyRequirement, WorkflowIdentityDocument, WorkflowIdentityPolicy,
        WorkflowRole,
    },
    producer_execution::{
        client_cloud_objects::CloudObjects,
        client_identity::{AuthenticatedPerson, ClientIdentityPolicy, ClientRole, IdentityError},
        client_private_store::CloudPrivateStore,
    },
    record_sink::{
        cloud_destination::ClientCloudDestination, config::valid_repository, form::RecordId,
    },
};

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
    repository: String,
    destination: String,
    identity_policy: Value,
    workflow_identities: Value,
    publisher_repository: String,
    publisher_workflow_path: String,
    publisher_ref: String,
}

/// The local deployment configuration. The client operator supplies this file
/// outside the browser and sets permissions on its configuration and workload
/// credentials. The publisher identity is the same protected identity that
/// signs the retained FR-054 outcomes.
pub struct EvidenceViewConfig {
    port: u16,
    repository: String,
    destination: String,
    identity_policy: ClientIdentityPolicy,
    publisher_policy: WorkflowIdentityPolicy,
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
        if raw.protocol != "engineering-assurance.client-evidence-view/v1"
            || raw.port == 0
            || !valid_repository(&raw.repository)
        {
            return Err(EvidenceViewError::InvalidConfig);
        }
        ClientCloudDestination::parse(&raw.destination)
            .map_err(|_| EvidenceViewError::InvalidConfig)?;
        let identity_policy = ClientIdentityPolicy::parse(
            &serde_json::to_vec(&raw.identity_policy)
                .map_err(|_| EvidenceViewError::InvalidConfig)?,
        )
        .map_err(|_| EvidenceViewError::InvalidConfig)?;
        let publisher_policy = WorkflowIdentityDocument::parse(
            &serde_json::to_vec(&raw.workflow_identities)
                .map_err(|_| EvidenceViewError::InvalidConfig)?,
        )
        .map_err(|_| EvidenceViewError::InvalidConfig)?
        .signer_policy(
            WorkflowRole::RecordPublisher,
            &raw.publisher_repository,
            &raw.publisher_workflow_path,
            &raw.publisher_ref,
            TransparencyRequirement::TimestampOnly,
        )
        .ok_or(EvidenceViewError::InvalidConfig)?;
        Ok(Self {
            port: raw.port,
            destination: raw.destination,
            repository: raw.repository,
            identity_policy,
            publisher_policy,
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
        let destination = ClientCloudDestination::parse(&config.destination)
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

#[implements("FR-107-AC-5")]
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
            &state.config.destination,
            &state.config.repository,
            None,
            state.verifier.as_ref(),
            &state.config.publisher_policy,
        )
        .map_err(|_| EvidenceViewError::Unavailable)?;
        let record = store
            .read_record(&record_id)
            .map_err(|_| EvidenceViewError::Unavailable)?;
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
        producer_execution::{
            client_identity::{
                Federation,
                tests::{claims, policy, signing_keys, token},
            },
            client_private_store::tests::{
                DESTINATION, FixtureSignatures, RECORD_ID, REPOSITORY, approval_record, finish,
                memory_store, publisher_policy,
            },
        },
        record_sink::{
            config::SinkKind,
            sink::{PrivateStore, StorePreparation},
        },
    };
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use ix_trace_rs::trace;
    use object_store::memory::InMemory;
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
            finish(&store, &record);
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
                config: EvidenceViewConfig {
                    port: 8080,
                    repository: REPOSITORY.into(),
                    destination: DESTINATION.into(),
                    identity_policy: policy(issuer, &public_key, federation),
                    publisher_policy: publisher_policy(),
                },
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
}
