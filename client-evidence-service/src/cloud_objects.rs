// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Conditional object-store operations for a customer-controlled destination (FR-107).

use std::{fs::File, io::Read, sync::Arc, time::Duration};

use crate::destination::ClientCloudDestination;
use futures_util::TryStreamExt;
use ix_trace_rs::implements;
use object_store::{
    ClientConfigKey, ClientOptions, Error, ObjectStore, ObjectStoreExt, PutMode, PutOptions,
    aws::{AmazonS3Builder, AmazonS3ConfigKey, Checksum, S3ConditionalPut},
    azure::{AzureConfigKey, MicrosoftAzureBuilder},
    client::{HttpClient, HttpConnector},
    gcp::{GoogleCloudStorageBuilder, GoogleConfigKey},
    path::Path,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};

const MAX_OBJECT_BYTES: usize = 8 * 1024 * 1024;
const MAX_CREDENTIAL_BYTES: u64 = 1024 * 1024;
const OPERATION_TIMEOUT: Duration = Duration::from_secs(120);

/// A private object operation failed or could not be established.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum CloudError {
    /// The path or bytes did not fit the evidence-store bounds.
    #[error("invalid evidence object")]
    InvalidObject,
    /// A provider operation failed or its outcome was indeterminate.
    #[error("customer object-store operation failed")]
    Unavailable,
    /// A retained object differed from a proposed immutable object.
    #[error("retained evidence object differs")]
    Conflict,
    /// The configured provider environment could redirect the object target.
    #[error("customer object-store endpoint override refused")]
    EndpointOverride,
}

/// The canonical HTTPS object target established by the provider builder.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EffectiveTarget {
    pub(crate) host: String,
    pub(crate) path_prefix: String,
    pub(crate) region: Option<String>,
}

impl EffectiveTarget {
    #[implements("FR-107-AC-1")]
    fn s3(bucket: &str, region: &str) -> Result<Self, CloudError> {
        if region.is_empty()
            || region.len() > 63
            || !region.bytes().all(|b| lower_alphanumeric(b) || b == b'-')
            || !region
                .as_bytes()
                .first()
                .is_some_and(|byte| lower_alphanumeric(*byte))
            || !region
                .as_bytes()
                .last()
                .is_some_and(|byte| lower_alphanumeric(*byte))
        {
            return Err(CloudError::EndpointOverride);
        }
        Ok(Self {
            host: format!("s3.{region}.amazonaws.com"),
            path_prefix: format!("/{bucket}/"),
            region: Some(region.to_owned()),
        })
    }

    #[implements("FR-107-AC-1")]
    fn azure(account: &str, container: &str) -> Self {
        Self {
            host: format!("{account}.blob.core.windows.net"),
            path_prefix: format!("/{container}/"),
            region: None,
        }
    }

    #[implements("FR-107-AC-1")]
    fn gcs(bucket: &str) -> Self {
        Self {
            host: "storage.googleapis.com".into(),
            path_prefix: format!("/{}/", utf8_percent_encode(bucket, NON_ALPHANUMERIC)),
            region: None,
        }
    }

    #[implements("FR-107-AC-1")]
    pub(crate) fn matches(&self, destination: &ClientCloudDestination) -> bool {
        match destination {
            ClientCloudDestination::S3 { bucket } => {
                self.region
                    .as_deref()
                    .and_then(|region| Self::s3(bucket, region).ok())
                    .as_ref()
                    == Some(self)
            }
            ClientCloudDestination::Azure { account, container } => {
                *self == Self::azure(account, container)
            }
            ClientCloudDestination::Gcs { bucket } => *self == Self::gcs(bucket),
        }
    }
}

#[implements("FR-107-AC-1")]
fn bound_s3(
    builder: AmazonS3Builder,
    bucket: &str,
) -> Result<(AmazonS3Builder, EffectiveTarget), CloudError> {
    if [
        AmazonS3ConfigKey::Endpoint,
        AmazonS3ConfigKey::S3Endpoint,
        AmazonS3ConfigKey::StsEndpoint,
    ]
    .iter()
    .any(|key| builder.get_config_value(key).is_some())
    {
        return Err(CloudError::EndpointOverride);
    }
    let region = builder
        .get_config_value(&AmazonS3ConfigKey::Region)
        .unwrap_or_else(|| "us-east-1".into());
    let target = EffectiveTarget::s3(bucket, &region)?;
    Ok((
        builder
            .with_bucket_name(bucket)
            .with_region(region)
            .with_virtual_hosted_style_request(false)
            .with_s3_express(false)
            .with_conditional_put(S3ConditionalPut::ETagMatch)
            .with_checksum_algorithm(Checksum::SHA256)
            .with_client_options(ClientOptions::new().with_allow_http(false))
            .with_http_connector(BoundConnector)
            .with_skip_signature(false),
        target,
    ))
}

#[implements("FR-107-AC-1")]
fn bound_azure(
    builder: MicrosoftAzureBuilder,
    account: &str,
    container: &str,
) -> Result<(MicrosoftAzureBuilder, EffectiveTarget), CloudError> {
    if builder
        .get_config_value(&AzureConfigKey::Endpoint)
        .is_some()
    {
        return Err(CloudError::EndpointOverride);
    }
    Ok((
        builder
            .with_account(account)
            .with_container_name(container)
            .with_client_options(ClientOptions::new().with_allow_http(false))
            .with_http_connector(BoundConnector)
            .with_use_emulator(false)
            .with_use_fabric_endpoint(false)
            .with_skip_signature(false),
        EffectiveTarget::azure(account, container),
    ))
}

#[implements("FR-107-AC-1")]
fn checked_service_account(key: &str) -> Result<(), CloudError> {
    if u64::try_from(key.len()).map_or(true, |length| length > MAX_CREDENTIAL_BYTES) {
        return Err(CloudError::Unavailable);
    }
    let value: serde_json::Value =
        serde_json::from_str(key).map_err(|_| CloudError::Unavailable)?;
    let fields = value.as_object().ok_or(CloudError::Unavailable)?;
    if fields.contains_key("gcs_base_url")
        || fields.contains_key("base_url")
        || fields
            .get("disable_oauth")
            .is_some_and(|value| value.as_bool() != Some(false))
    {
        return Err(CloudError::EndpointOverride);
    }
    Ok(())
}

#[implements("FR-107-AC-1")]
fn bound_gcs(
    mut builder: GoogleCloudStorageBuilder,
    bucket: &str,
) -> Result<(GoogleCloudStorageBuilder, EffectiveTarget), CloudError> {
    if builder
        .get_config_value(&GoogleConfigKey::BaseUrl)
        .is_some()
    {
        return Err(CloudError::EndpointOverride);
    }
    let explicit_key = match (
        builder.get_config_value(&GoogleConfigKey::ServiceAccount),
        builder.get_config_value(&GoogleConfigKey::ServiceAccountKey),
    ) {
        (Some(path), None) => {
            let mut key = String::new();
            File::open(path)
                .map_err(|_| CloudError::Unavailable)?
                .take(MAX_CREDENTIAL_BYTES + 1)
                .read_to_string(&mut key)
                .map_err(|_| CloudError::Unavailable)?;
            Some(key)
        }
        (None, Some(key)) => Some(key),
        (None, None) => None,
        (Some(_), Some(_)) => return Err(CloudError::Unavailable),
    };
    if let Some(key) = explicit_key {
        checked_service_account(&key)?;
        // Feed the same checked bytes to the SDK. It cannot reopen a key file
        // whose endpoint fields might change between inspection and use.
        builder = GoogleCloudStorageBuilder::new().with_service_account_key(key);
    }
    Ok((
        builder
            .with_bucket_name(bucket)
            .with_client_options(ClientOptions::new().with_allow_http(false))
            .with_http_connector(BoundConnector)
            .with_skip_signature(false),
        EffectiveTarget::gcs(bucket),
    ))
}

fn lower_alphanumeric(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

/// Keep provider redirects from changing the signed HTTPS object destination.
/// The SDK uses separate HTTP options when requesting local workload metadata.
#[derive(Debug)]
struct BoundConnector;

impl HttpConnector for BoundConnector {
    #[implements("FR-107-AC-1")]
    fn connect(&self, options: &ClientOptions) -> object_store::Result<HttpClient> {
        let allow_http = options
            .get_config_value(&ClientConfigKey::AllowHttp)
            .as_deref()
            == Some("true");
        let client = reqwest::Client::builder()
            .https_only(!allow_http)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(if allow_http { 1 } else { 5 }))
            .timeout(Duration::from_secs(30))
            .http1_only()
            .no_gzip()
            .no_brotli()
            .no_zstd()
            .no_deflate()
            .build()
            .map_err(|error| Error::Generic {
                store: "customer object-store transport",
                source: Box::new(error),
            })?;
        Ok(HttpClient::new(client))
    }
}

/// Whether the provider confirmed creation of an absent object or reported a
/// pre-existing object. Only the former permits a new selected-sink invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Creation {
    Created,
    Existing,
}

/// Operations available to the evidence adapter. The internal provider client
/// is deliberately inaccessible to callers, so they cannot overwrite or delete.
#[derive(Clone)]
pub(crate) struct CloudObjects {
    provider: Arc<dyn ObjectStore>,
    target: EffectiveTarget,
}

impl CloudObjects {
    /// Connect with the operator's workload identity or cloud credentials.
    #[implements("FR-107-AC-1")]
    pub(crate) fn connect(destination: &ClientCloudDestination) -> Result<Self, CloudError> {
        let (provider, target): (Arc<dyn ObjectStore>, _) = match destination {
            ClientCloudDestination::S3 { bucket } => {
                let (builder, target) = bound_s3(AmazonS3Builder::from_env(), bucket)?;
                (
                    Arc::new(builder.build().map_err(|_| CloudError::Unavailable)?),
                    target,
                )
            }
            ClientCloudDestination::Azure { account, container } => {
                let (builder, target) =
                    bound_azure(MicrosoftAzureBuilder::from_env(), account, container)?;
                (
                    Arc::new(builder.build().map_err(|_| CloudError::Unavailable)?),
                    target,
                )
            }
            ClientCloudDestination::Gcs { bucket } => {
                let (builder, target) = bound_gcs(GoogleCloudStorageBuilder::from_env(), bucket)?;
                (
                    Arc::new(builder.build().map_err(|_| CloudError::Unavailable)?),
                    target,
                )
            }
        };
        Ok(Self { provider, target })
    }

    pub(crate) const fn target(&self) -> &EffectiveTarget {
        &self.target
    }

    #[cfg(test)]
    pub(crate) fn from_provider(provider: Arc<dyn ObjectStore>) -> Self {
        Self {
            provider,
            target: EffectiveTarget::s3("fictional-client-records", "us-east-1").unwrap(),
        }
    }

    #[implements("FR-107-AC-2", "FR-107-AC-15", "FR-107-CON-1")]
    pub(crate) async fn create(&self, key: &str, bytes: &[u8]) -> Result<Creation, CloudError> {
        let location = key_path(key)?;
        if bytes.len() > MAX_OBJECT_BYTES {
            return Err(CloudError::InvalidObject);
        }
        let result = tokio::time::timeout(
            OPERATION_TIMEOUT,
            self.provider.put_opts(
                &location,
                bytes.to_vec().into(),
                PutOptions {
                    mode: PutMode::Create,
                    ..PutOptions::default()
                },
            ),
        )
        .await
        .map_err(|_| CloudError::Unavailable)?;
        match result {
            Ok(_) => Ok(Creation::Created),
            Err(Error::AlreadyExists { .. }) => Ok(Creation::Existing),
            // Azure documents a permission refusal for an identity that may
            // create but not overwrite. It can stand for an existing object,
            // which the caller then compares.
            Err(Error::PermissionDenied { .. }) => match self.read(key).await? {
                Some(_) => Ok(Creation::Existing),
                None => Err(CloudError::Unavailable),
            },
            // An unknown write result cannot authorize a new invocation. A
            // subsequent caller may inspect the retained state and replay it.
            Err(_) => Err(CloudError::Unavailable),
        }
    }

    /// Store the exact immutable bytes; a same-value replay is idempotent.
    #[implements("FR-107-AC-2", "FR-107-CON-1")]
    pub(crate) async fn write_exact(&self, key: &str, bytes: &[u8]) -> Result<(), CloudError> {
        match self.create(key, bytes).await? {
            Creation::Created => Ok(()),
            Creation::Existing if self.read(key).await?.as_deref() == Some(bytes) => Ok(()),
            Creation::Existing => Err(CloudError::Conflict),
        }
    }

    #[implements("FR-107-AC-3")]
    pub(crate) async fn read(&self, key: &str) -> Result<Option<Vec<u8>>, CloudError> {
        let path = key_path(key)?;
        tokio::time::timeout(OPERATION_TIMEOUT, async {
            let result = match self.provider.get(&path).await {
                Ok(result) => result,
                Err(Error::NotFound { .. }) => return Ok(None),
                Err(_) => return Err(CloudError::Unavailable),
            };
            if usize::try_from(result.meta.size).map_or(true, |size| size > MAX_OBJECT_BYTES) {
                return Err(CloudError::InvalidObject);
            }
            let mut stream = result.into_stream();
            let mut bytes = Vec::new();
            while let Some(chunk) = stream
                .try_next()
                .await
                .map_err(|_| CloudError::Unavailable)?
            {
                if chunk.len() > MAX_OBJECT_BYTES.saturating_sub(bytes.len()) {
                    return Err(CloudError::InvalidObject);
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(Some(bytes))
        })
        .await
        .map_err(|_| CloudError::Unavailable)?
    }

    #[implements("FR-107-AC-3")]
    pub(crate) async fn list(&self, prefix: &str) -> Result<Vec<String>, CloudError> {
        let mut objects = Vec::new();
        self.visit(prefix, |key, _| objects.push(key.to_owned()))
            .await?;
        objects.sort_unstable();
        Ok(objects)
    }

    /// Visit the key and size of every object below `prefix`. The deadline
    /// applies to each step of the listing, so the number of objects has no
    /// ceiling.
    #[implements("FR-107-AC-3", "FR-107-AC-10")]
    pub(crate) async fn visit(
        &self,
        prefix: &str,
        mut visitor: impl FnMut(&str, u64),
    ) -> Result<(), CloudError> {
        let path = key_path(prefix.trim_end_matches('/'))?;
        let mut listing = self.provider.list(Some(&path));
        while let Some(meta) = tokio::time::timeout(OPERATION_TIMEOUT, listing.try_next())
            .await
            .map_err(|_| CloudError::Unavailable)?
            .map_err(|_| CloudError::Unavailable)?
        {
            let key = meta.location.as_ref();
            if !key.starts_with(prefix) {
                return Err(CloudError::InvalidObject);
            }
            visitor(key, meta.size);
        }
        Ok(())
    }
}

fn key_path(key: &str) -> Result<Path, CloudError> {
    if key.is_empty()
        || key.split('/').any(|part| {
            part.is_empty()
                || matches!(part, "." | "..")
                || !part
                    .bytes()
                    .all(|byte| lower_alphanumeric(byte) || matches!(byte, b'-' | b'.' | b'_'))
        })
    {
        return Err(CloudError::InvalidObject);
    }
    Path::parse(key).map_err(|_| CloudError::InvalidObject)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use futures_util::stream::BoxStream;
    use ix_trace_rs::trace;
    use object_store::memory::InMemory;
    use object_store::{
        CopyOptions, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta,
        PutMultipartOptions, PutPayload, PutResult,
    };
    use object_store::{
        StaticCredentialProvider,
        client::{
            HttpError, HttpErrorKind, HttpRequest, HttpRequestBody, HttpResponse, HttpService,
        },
        gcp::GcpCredential,
    };
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::sync::Barrier;

    #[derive(Clone, Copy, Debug)]
    pub(crate) enum CreateFault {
        Before,
        After,
    }

    #[derive(Clone, Copy, Debug)]
    pub(crate) enum CreateStage {
        Claim,
        Index,
        Private,
    }

    impl CreateStage {
        fn matches(self, path: &str) -> bool {
            match self {
                Self::Claim => path.ends_with("/claim.json"),
                Self::Index => path.contains("/approval-index/"),
                Self::Private => path.ends_with("/private.json"),
            }
        }
    }

    #[derive(Debug)]
    enum StoreInteraction {
        FailCreate {
            stage: CreateStage,
            mode: CreateFault,
            armed: AtomicBool,
        },
        RacePrivateReads {
            barrier: Barrier,
            reads: AtomicUsize,
        },
        /// Answer creates with a permission refusal: of existing objects, or
        /// of every object.
        DenyCreate { existing_only: bool },
    }

    #[derive(Debug)]
    pub(crate) struct FaultStore {
        inner: InMemory,
        interaction: StoreInteraction,
        private_creates: AtomicUsize,
    }

    impl FaultStore {
        pub(crate) fn new(stage: CreateStage, mode: CreateFault) -> Self {
            Self {
                inner: InMemory::new(),
                interaction: StoreInteraction::FailCreate {
                    stage,
                    mode,
                    armed: AtomicBool::new(true),
                },
                private_creates: AtomicUsize::new(0),
            }
        }
        pub(crate) fn race_private_reads() -> Self {
            Self {
                inner: InMemory::new(),
                interaction: StoreInteraction::RacePrivateReads {
                    barrier: Barrier::new(2),
                    reads: AtomicUsize::new(0),
                },
                private_creates: AtomicUsize::new(0),
            }
        }
        fn deny_creates(existing_only: bool) -> Self {
            Self {
                inner: InMemory::new(),
                interaction: StoreInteraction::DenyCreate { existing_only },
                private_creates: AtomicUsize::new(0),
            }
        }
        pub(crate) fn private_creates(&self) -> usize {
            self.private_creates.load(Ordering::SeqCst)
        }
    }

    impl std::fmt::Display for FaultStore {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("fault fixture")
        }
    }

    fn injected_failure() -> Error {
        Error::Generic {
            store: "fault fixture",
            source: Box::new(std::io::Error::other("injected transport failure")),
        }
    }

    #[async_trait::async_trait]
    impl ObjectStore for FaultStore {
        async fn put_opts(
            &self,
            location: &Path,
            payload: PutPayload,
            opts: PutOptions,
        ) -> object_store::Result<PutResult> {
            assert!(
                matches!(opts.mode, PutMode::Create),
                "only conditional creates are allowed"
            );
            let private = location.as_ref().ends_with("/private.json");
            let inject = match &self.interaction {
                StoreInteraction::FailCreate { stage, mode, armed }
                    if stage.matches(location.as_ref()) && armed.swap(false, Ordering::SeqCst) =>
                {
                    Some(*mode)
                }
                _ => None,
            };
            if matches!(inject, Some(CreateFault::Before)) {
                return Err(injected_failure());
            }
            if let StoreInteraction::DenyCreate { existing_only } = self.interaction
                && (!existing_only || self.inner.head(location).await.is_ok())
            {
                return Err(Error::PermissionDenied {
                    path: location.to_string(),
                    source: Box::new(std::io::Error::other("injected permission refusal")),
                });
            }
            let result = self.inner.put_opts(location, payload, opts).await?;
            if private {
                self.private_creates.fetch_add(1, Ordering::SeqCst);
            }
            if matches!(inject, Some(CreateFault::After)) {
                return Err(injected_failure());
            }
            Ok(result)
        }
        async fn put_multipart_opts(
            &self,
            _: &Path,
            _: PutMultipartOptions,
        ) -> object_store::Result<Box<dyn MultipartUpload>> {
            panic!("unexpected multipart write")
        }
        async fn get_opts(
            &self,
            location: &Path,
            opts: GetOptions,
        ) -> object_store::Result<GetResult> {
            let result = self.inner.get_opts(location, opts).await;
            if let StoreInteraction::RacePrivateReads { barrier, reads } = &self.interaction
                && location.as_ref().ends_with("/private.json")
                && reads.fetch_add(1, Ordering::SeqCst) < 2
            {
                assert!(matches!(&result, Err(Error::NotFound { .. })));
                tokio::time::timeout(Duration::from_secs(10), barrier.wait())
                    .await
                    .expect("both preparations inspected the absent private record");
            }
            result
        }
        fn delete_stream(
            &self,
            _: BoxStream<'static, object_store::Result<Path>>,
        ) -> BoxStream<'static, object_store::Result<Path>> {
            panic!("unexpected deletion")
        }
        fn list(
            &self,
            prefix: Option<&Path>,
        ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
            self.inner.list(prefix)
        }
        async fn list_with_delimiter(
            &self,
            prefix: Option<&Path>,
        ) -> object_store::Result<ListResult> {
            self.inner.list_with_delimiter(prefix).await
        }
        async fn copy_opts(&self, _: &Path, _: &Path, _: CopyOptions) -> object_store::Result<()> {
            panic!("unexpected copy")
        }
    }

    type CapturedRequest = (String, String, String, String);

    #[derive(Clone, Debug, Default)]
    struct Capture(Arc<Mutex<Vec<CapturedRequest>>>);

    impl HttpConnector for Capture {
        fn connect(&self, _: &ClientOptions) -> object_store::Result<HttpClient> {
            Ok(HttpClient::new(self.clone()))
        }
    }

    #[async_trait::async_trait]
    impl HttpService for Capture {
        async fn call(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
            self.0.lock().unwrap().push((
                request.uri().scheme_str().unwrap().into(),
                request.uri().host().unwrap().into(),
                request.uri().path().into(),
                request
                    .headers()
                    .get("authorization")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default()
                    .into(),
            ));
            Err(HttpError::new(
                HttpErrorKind::Decode,
                std::io::Error::other("fixture stops before network"),
            ))
        }
    }

    async fn assert_actual_target(
        provider: Arc<dyn ObjectStore>,
        capture: &Capture,
        target: &EffectiveTarget,
        cloud_destination: &'static str,
    ) {
        use crate::private_store::{
            CloudPrivateStore,
            tests::{DESTINATION, FixtureSignatures, RECORD_ID, REPOSITORY, publisher_policy},
        };
        use engineering_assurance::record_sink::form::RecordId;
        let objects = CloudObjects {
            provider,
            target: target.clone(),
        };
        tokio::task::spawn_blocking(move || {
            let policy = publisher_policy();
            let store = CloudPrivateStore::new(
                objects,
                DESTINATION,
                cloud_destination,
                REPOSITORY,
                None,
                &FixtureSignatures,
                &policy,
            )
            .unwrap();
            let record_id = RecordId::try_from(RECORD_ID.to_owned()).unwrap();
            assert!(store.read_record(&record_id).is_err());
        })
        .await
        .unwrap();
        let key = format!(
            "stores/66696374696f6e616c/65766964656e6365/records/66696374696f6e616c/6c6564676572/{RECORD_ID}/private.json"
        );
        let key = if cloud_destination.starts_with("gs://") {
            utf8_percent_encode(&key, NON_ALPHANUMERIC).to_string()
        } else {
            key
        };
        let requests = capture.0.lock().unwrap();
        let (scheme, host, path, authorization) =
            requests.last().expect("real SDK issued a request");
        assert_eq!(scheme, "https");
        assert_eq!(host, &target.host);
        assert_eq!(path, &format!("{}{key}", target.path_prefix));
        if let Some(region) = &target.region {
            assert!(authorization.contains(&format!("/{region}/s3/")));
        }
    }

    #[tokio::test]
    #[trace("FR-107-AC-1")]
    async fn transport_enforces_https_and_does_not_follow_redirects() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let router = axum::Router::new()
                .route(
                    "/redirect",
                    axum::routing::get(|| async { axum::response::Redirect::temporary("/other") }),
                )
                .route(
                    "/other",
                    axum::routing::get(|| async { axum::http::StatusCode::OK }),
                );
            axum::serve(listener, router).await.unwrap();
        });
        let uri = axum::http::Uri::builder()
            .scheme("http")
            .authority(address.to_string())
            .path_and_query("/redirect")
            .build()
            .unwrap();
        let request = || {
            axum::http::Request::builder()
                .uri(uri.clone())
                .body(HttpRequestBody::empty())
                .unwrap()
        };
        let data = BoundConnector
            .connect(&ClientOptions::new().with_allow_http(false))
            .unwrap();
        assert!(data.execute(request()).await.is_err());
        let metadata = BoundConnector
            .connect(&ClientOptions::new().with_allow_http(true))
            .unwrap();
        let response = metadata.execute(request()).await.unwrap();
        assert_eq!(
            response.status(),
            axum::http::StatusCode::TEMPORARY_REDIRECT
        );
        server.abort();
    }

    #[tokio::test]
    #[trace("FR-107-AC-1")]
    async fn real_builders_use_only_configured_bucket_or_account_container_and_https_target() {
        let capture = Capture::default();
        let (builder, target) = bound_s3(
            AmazonS3Builder::new()
                .with_bucket_name("wrong")
                .with_region("us-west-2")
                .with_virtual_hosted_style_request(true)
                .with_access_key_id("fixture")
                .with_secret_access_key("fixture"),
            "client-bucket",
        )
        .unwrap();
        assert_eq!(
            builder
                .get_config_value(&AmazonS3ConfigKey::Bucket)
                .as_deref(),
            Some("client-bucket")
        );
        assert_eq!(target.host, "s3.us-west-2.amazonaws.com");
        assert_eq!(target.path_prefix, "/client-bucket/");
        assert_eq!(target.region.as_deref(), Some("us-west-2"));
        let provider = builder
            .with_http_connector(capture.clone())
            .build()
            .unwrap();
        assert_actual_target(Arc::new(provider), &capture, &target, "s3://client-bucket").await;

        let capture = Capture::default();
        let (builder, target) = bound_azure(
            MicrosoftAzureBuilder::new()
                .with_account("wrong")
                .with_container_name("wrong")
                .with_use_fabric_endpoint(true)
                .with_bearer_token_authorization("fixture"),
            "clientaccount",
            "client-container",
        )
        .unwrap();
        assert_eq!(
            builder
                .get_config_value(&AzureConfigKey::AccountName)
                .as_deref(),
            Some("clientaccount")
        );
        assert_eq!(
            builder
                .get_config_value(&AzureConfigKey::ContainerName)
                .as_deref(),
            Some("client-container")
        );
        assert_eq!(target.host, "clientaccount.blob.core.windows.net");
        assert_eq!(target.path_prefix, "/client-container/");
        assert_eq!(target.region, None);
        let provider = builder
            .with_http_connector(capture.clone())
            .build()
            .unwrap();
        assert_actual_target(
            Arc::new(provider),
            &capture,
            &target,
            "az://clientaccount/client-container",
        )
        .await;

        let capture = Capture::default();
        let (builder, target) = bound_gcs(
            GoogleCloudStorageBuilder::new()
                .with_bucket_name("wrong")
                .with_credentials(Arc::new(StaticCredentialProvider::new(GcpCredential {
                    bearer: "fixture".into(),
                }))),
            "client-bucket",
        )
        .unwrap();
        assert_eq!(
            builder
                .get_config_value(&GoogleConfigKey::Bucket)
                .as_deref(),
            Some("client-bucket")
        );
        assert_eq!(target.host, "storage.googleapis.com");
        assert_eq!(target.path_prefix, "/client%2Dbucket/");
        assert_eq!(target.region, None);
        let provider = builder
            .with_http_connector(capture.clone())
            .build()
            .unwrap();
        assert_actual_target(Arc::new(provider), &capture, &target, "gs://client-bucket").await;
    }

    #[test]
    #[trace("FR-107-AC-1")]
    fn provider_configuration_refuses_https_redirects_and_gcs_credential_endpoint_overrides() {
        let override_url = "https://another-client.invalid/redirect";
        for key in [
            "aws_endpoint_url_s3",
            "aws_endpoint_url",
            "aws_endpoint",
            "aws_endpoint_url_sts",
        ] {
            let builder = AmazonS3Builder::new().with_config(key.parse().unwrap(), override_url);
            assert!(
                matches!(
                    bound_s3(builder, "client-bucket"),
                    Err(CloudError::EndpointOverride)
                ),
                "{key}"
            );
        }
        assert!(matches!(
            bound_s3(
                AmazonS3Builder::new().with_region("wrong.invalid/path"),
                "client-bucket"
            ),
            Err(CloudError::EndpointOverride)
        ));
        for key in ["azure_storage_endpoint", "azure_endpoint"] {
            let builder =
                MicrosoftAzureBuilder::new().with_config(key.parse().unwrap(), override_url);
            assert!(
                matches!(
                    bound_azure(builder, "clientaccount", "client-container"),
                    Err(CloudError::EndpointOverride)
                ),
                "{key}"
            );
        }
        let builder = GoogleCloudStorageBuilder::new()
            .with_config("google_base_url".parse().unwrap(), override_url);
        assert!(matches!(
            bound_gcs(builder, "client-bucket"),
            Err(CloudError::EndpointOverride)
        ));
        for field in ["base_url", "gcs_base_url"] {
            let mut credentials = serde_json::json!({"private_key":"fixture", "private_key_id":"fixture", "client_email":"fixture"});
            credentials[field] = serde_json::json!(override_url);
            let credentials = credentials.to_string();
            let builder =
                GoogleCloudStorageBuilder::new().with_service_account_key(credentials.clone());
            assert!(
                matches!(
                    bound_gcs(builder, "client-bucket"),
                    Err(CloudError::EndpointOverride)
                ),
                "{field}"
            );
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(file.path(), credentials).unwrap();
            let builder = GoogleCloudStorageBuilder::new()
                .with_service_account_path(file.path().to_str().unwrap());
            assert!(
                matches!(
                    bound_gcs(builder, "client-bucket"),
                    Err(CloudError::EndpointOverride)
                ),
                "{field}"
            );
        }
    }

    #[tokio::test]
    #[trace("FR-107-AC-15")]
    async fn a_permission_refusal_for_an_existing_object_permits_only_an_exact_replay() {
        let key = "records/61/62/first/private.json";
        let objects = CloudObjects::from_provider(Arc::new(FaultStore::deny_creates(true)));
        assert_eq!(objects.create(key, b"one").await, Ok(Creation::Created));
        assert_eq!(objects.create(key, b"one").await, Ok(Creation::Existing));
        assert_eq!(objects.write_exact(key, b"one").await, Ok(()));
        assert_eq!(
            objects.write_exact(key, b"two").await,
            Err(CloudError::Conflict)
        );
        let objects = CloudObjects::from_provider(Arc::new(FaultStore::deny_creates(false)));
        assert_eq!(
            objects.write_exact(key, b"one").await,
            Err(CloudError::Unavailable)
        );
    }

    #[tokio::test]
    #[trace("FR-107-AC-2", "FR-107-CON-1")]
    async fn concurrent_creation_and_exact_replay_do_not_change_bytes() {
        let provider = Arc::new(InMemory::new());
        let objects = CloudObjects::from_provider(provider.clone());
        let key = "records/61/62/first/private.json";
        let (first, second) =
            tokio::join!(objects.create(key, b"one"), objects.create(key, b"two"));
        let winner = match (first.unwrap(), second.unwrap()) {
            (Creation::Created, Creation::Existing) => b"one",
            (Creation::Existing, Creation::Created) => b"two",
            pair => panic!("unexpected creation verdicts: {pair:?}"),
        };
        objects.write_exact(key, winner).await.unwrap();
        assert_eq!(
            objects.write_exact(key, b"different").await,
            Err(CloudError::Conflict)
        );
        assert_eq!(
            objects.read(key).await.unwrap().as_deref(),
            Some(winner.as_slice())
        );
        objects
            .write_exact("records/61/62/second/private.json", b"other")
            .await
            .unwrap();
        assert_eq!(
            objects.list("records/61/62/").await.unwrap(),
            vec![key, "records/61/62/second/private.json"]
        );
        assert_eq!(
            objects
                .read("records/61/62/missing/private.json")
                .await
                .unwrap(),
            None
        );
    }
}
