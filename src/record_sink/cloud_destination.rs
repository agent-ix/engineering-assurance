// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Customer object-storage destinations in protected sink policy (FR-107).

use ix_trace_rs::implements;

/// An object-store destination in the protected sink policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClientCloudDestination {
    /// Amazon S3 bucket.
    S3 {
        /// Bucket name.
        bucket: String,
    },
    /// Azure Storage account and container.
    Azure {
        /// Storage account name.
        account: String,
        /// Blob container name.
        container: String,
    },
    /// Google Cloud Storage bucket.
    Gcs {
        /// Bucket name.
        bucket: String,
    },
}

/// An invalid customer object-storage destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("invalid customer object-store destination")]
pub struct InvalidCloudDestination;

impl ClientCloudDestination {
    /// Parse an exact provider destination. A destination names the complete
    /// bucket or container, without an endpoint override or object prefix.
    ///
    /// # Errors
    /// Returns [`InvalidCloudDestination`] for an invalid destination.
    #[implements("FR-107-AC-1")]
    pub fn parse(value: &str) -> Result<Self, InvalidCloudDestination> {
        let (scheme, name) = value.split_once("://").ok_or(InvalidCloudDestination)?;
        match scheme {
            "s3" if valid_bucket(name, false) => Ok(Self::S3 {
                bucket: name.to_owned(),
            }),
            "gs" if valid_bucket(name, true) => Ok(Self::Gcs {
                bucket: name.to_owned(),
            }),
            "az" => {
                let (account, container) = name.split_once('/').ok_or(InvalidCloudDestination)?;
                if !(3..=24).contains(&account.len())
                    || !account.bytes().all(lower_alphanumeric)
                    || !valid_bucket(container, false)
                    || container.contains(['.', '_'])
                    || container.contains("--")
                {
                    return Err(InvalidCloudDestination);
                }
                Ok(Self::Azure {
                    account: account.to_owned(),
                    container: container.to_owned(),
                })
            }
            _ => Err(InvalidCloudDestination),
        }
    }
}

fn lower_alphanumeric(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

fn valid_bucket(value: &str, allow_underscore: bool) -> bool {
    let mut labels = value.split('.');
    let ip_shaped = labels.clone().count() == 4 && labels.all(|part| part.parse::<u8>().is_ok());
    let length_valid = if allow_underscore {
        (3..=222).contains(&value.len()) && value.split('.').all(|part| part.len() <= 63)
    } else {
        (3..=63).contains(&value.len())
    };
    length_valid
        && value.bytes().next().is_some_and(lower_alphanumeric)
        && value.bytes().last().is_some_and(lower_alphanumeric)
        && value.bytes().all(|byte| {
            lower_alphanumeric(byte)
                || matches!(byte, b'-' | b'.')
                || (allow_underscore && byte == b'_')
        })
        && !value.contains("..")
        && !ip_shaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[test]
    #[trace("FR-107-AC-1")]
    fn cloud_destinations_name_exact_provider_and_container() {
        assert_eq!(
            ClientCloudDestination::parse("s3://client-records"),
            Ok(ClientCloudDestination::S3 {
                bucket: "client-records".into()
            })
        );
        assert_eq!(
            ClientCloudDestination::parse("az://clientaccount/evidence"),
            Ok(ClientCloudDestination::Azure {
                account: "clientaccount".into(),
                container: "evidence".into()
            })
        );
        assert_eq!(
            ClientCloudDestination::parse("gs://client-records"),
            Ok(ClientCloudDestination::Gcs {
                bucket: "client-records".into()
            })
        );
        for invalid in [
            "https://client-records.invalid/path",
            "s3://other@client-records",
            "s3://client-records/path",
            "az://clientaccount/../evidence",
            "gs://client-records?token=x",
        ] {
            assert_eq!(
                ClientCloudDestination::parse(invalid),
                Err(InvalidCloudDestination)
            );
        }
    }
}
