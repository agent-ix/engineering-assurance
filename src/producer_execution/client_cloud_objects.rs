// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Conditional object-store operations for a customer-controlled destination (FR-107).

use std::{sync::Arc, time::Duration};

use crate::record_sink::cloud_destination::ClientCloudDestination;
use futures_util::TryStreamExt;
use ix_trace_rs::implements;
use object_store::{
    ClientOptions, Error, ObjectStore, ObjectStoreExt, PutMode, PutOptions,
    aws::{AmazonS3Builder, Checksum, S3ConditionalPut},
    azure::MicrosoftAzureBuilder,
    gcp::GoogleCloudStorageBuilder,
    path::Path,
};

const MAX_OBJECT_BYTES: usize = 8 * 1024 * 1024;
const MAX_LISTED_OBJECTS: usize = 100_000;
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
}

fn lower_alphanumeric(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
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
}

impl CloudObjects {
    /// Connect with the operator's workload identity or cloud credentials.
    #[implements("FR-107-AC-1")]
    pub(crate) fn connect(destination: &ClientCloudDestination) -> Result<Self, CloudError> {
        let provider: Arc<dyn ObjectStore> = match destination {
            ClientCloudDestination::S3 { bucket } => Arc::new(
                AmazonS3Builder::from_env()
                    .with_bucket_name(bucket)
                    .with_conditional_put(S3ConditionalPut::ETagMatch)
                    .with_checksum_algorithm(Checksum::SHA256)
                    .with_allow_http(false)
                    .with_skip_signature(false)
                    .build()
                    .map_err(|_| CloudError::Unavailable)?,
            ),
            ClientCloudDestination::Azure { account, container } => Arc::new(
                MicrosoftAzureBuilder::from_env()
                    .with_account(account)
                    .with_container_name(container)
                    .with_allow_http(false)
                    .with_use_emulator(false)
                    .with_skip_signature(false)
                    .build()
                    .map_err(|_| CloudError::Unavailable)?,
            ),
            ClientCloudDestination::Gcs { bucket } => Arc::new(
                GoogleCloudStorageBuilder::from_env()
                    .with_bucket_name(bucket)
                    .with_client_options(ClientOptions::new().with_allow_http(false))
                    .with_skip_signature(false)
                    .build()
                    .map_err(|_| CloudError::Unavailable)?,
            ),
        };
        Ok(Self { provider })
    }

    #[cfg(test)]
    pub(crate) fn from_provider(provider: Arc<dyn ObjectStore>) -> Self {
        Self { provider }
    }

    #[implements("FR-107-AC-2", "FR-107-CON-1")]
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
        let path = key_path(prefix.trim_end_matches('/'))?;
        tokio::time::timeout(OPERATION_TIMEOUT, async {
            let mut listing = self.provider.list(Some(&path));
            let mut objects = Vec::new();
            while let Some(meta) = listing
                .try_next()
                .await
                .map_err(|_| CloudError::Unavailable)?
            {
                let key = meta.location.to_string();
                if !key.starts_with(prefix) || objects.len() == MAX_LISTED_OBJECTS {
                    return Err(CloudError::InvalidObject);
                }
                objects.push(key);
            }
            objects.sort_unstable();
            Ok(objects)
        })
        .await
        .map_err(|_| CloudError::Unavailable)?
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
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use object_store::memory::InMemory;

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
