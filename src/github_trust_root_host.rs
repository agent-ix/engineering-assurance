//! The Sigstore verifiers of the two instances (FR-101).
//!
//! The production (public-good) root is compiled in. The GitHub instance
//! replaces its authorities too often for that, so its root is fetched through
//! TUF when a verification first needs it.

use std::{future::Future, sync::OnceLock, thread, time::Duration};

use engineering_assurance::attestation_signing::{
    BundleVerifier, SigstoreBundleVerifier, TransparencyRequirement,
};
use ix_trace_rs::implements;
use sigstore_verify::trust_root::{SIGSTORE_PRODUCTION_TRUSTED_ROOT, TrustedRoot, TufConfig};
use thiserror::Error;

/// The bound on the whole fetch: the delegate limits each request only.
const FETCH_LIMIT: Duration = Duration::from_secs(30);

/// A trusted root that yields no verifier.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum TrustRootError {
    /// The compiled-in production root did not load.
    #[error("the compiled-in production trusted root could not be read")]
    Production,
    /// The GitHub-instance root could not be obtained.
    #[error("the GitHub trusted root could not be obtained through TUF: {0}")]
    GitHub(String),
}

impl TrustRootError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Production => "trust_root_unreadable",
            Self::GitHub(_) => "github_trust_root_unavailable",
        }
    }
}

/// Where a command takes the verifier of an instance from; tests supply their own.
pub(crate) type VerifierFor<'a> =
    dyn Fn(TransparencyRequirement) -> Result<Box<dyn BundleVerifier>, TrustRootError> + 'a;

/// Where the GitHub-instance root comes from; tests supply their own.
pub(crate) type RootSource<'a> = dyn Fn() -> Result<TrustedRoot, TrustRootError> + 'a;

/// The verifier of the instance that `transparency` names, the GitHub root
/// taken from `github`.
#[implements("FR-101-AC-1")]
pub(crate) fn verifier_from(
    transparency: TransparencyRequirement,
    github: &RootSource<'_>,
) -> Result<SigstoreBundleVerifier, TrustRootError> {
    match transparency {
        TransparencyRequirement::PublicLog => {
            TrustedRoot::from_json(SIGSTORE_PRODUCTION_TRUSTED_ROOT)
                .ok()
                .and_then(|root| SigstoreBundleVerifier::new(&root).ok())
                .ok_or(TrustRootError::Production)
        }
        TransparencyRequirement::TimestampOnly => SigstoreBundleVerifier::new(&github()?)
            .map_err(|_| TrustRootError::GitHub("the fetched root builds no verifier".to_owned())),
    }
}

/// The GitHub-instance root, fetched at most once in this process.
pub(crate) fn fetched_github_root() -> Result<TrustedRoot, TrustRootError> {
    static ROOT: OnceLock<Result<TrustedRoot, TrustRootError>> = OnceLock::new();
    ROOT.get_or_init(|| fetch_within(FETCH_LIMIT, || TrustedRoot::from_tuf(fetch_config())))
        .clone()
}

/// GitHub's TUF repository, bootstrapped from the delegate's compiled-in TUF
/// root, with no disk cache.
#[implements("FR-101-AC-2")]
fn fetch_config() -> TufConfig {
    TufConfig::github().without_cache()
}

/// Runs `fetch` on its own thread and runtime, so that a caller inside a
/// runtime does not nest one, and gives up after `limit`.
#[implements("FR-101-AC-3")]
fn fetch_within<Fetch, Work, Failure>(
    limit: Duration,
    fetch: Fetch,
) -> Result<TrustedRoot, TrustRootError>
where
    Fetch: FnOnce() -> Work + Send + 'static,
    Work: Future<Output = Result<TrustedRoot, Failure>>,
    Failure: std::fmt::Display,
{
    let failed = |cause: &dyn std::fmt::Display| TrustRootError::GitHub(cause.to_string());
    thread::Builder::new()
        .name("github-trust-root".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| failed(&error))?;
            let outcome = runtime.block_on(async { tokio::time::timeout(limit, fetch()).await });
            // Dropping the runtime would wait for a stalled name lookup.
            runtime.shutdown_background();
            match outcome {
                Ok(root) => root.map_err(|error| failed(&error)),
                Err(_) => Err(failed(&format_args!(
                    "no answer within {} seconds",
                    limit.as_secs()
                ))),
            }
        })
        .map_err(|error| failed(&error))?
        .join()
        .map_err(|_| failed(&"the fetch thread panicked"))?
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{cell::Cell, future::pending};

    use ix_trace_rs::trace;
    use sigstore_verify::trust_root::SIGSTORE_STAGING_TRUSTED_ROOT;

    use super::*;

    /// A source that cannot obtain the GitHub root.
    pub(crate) fn unreachable_source() -> Result<TrustedRoot, TrustRootError> {
        Err(TrustRootError::GitHub("fixture outage".to_owned()))
    }

    /// A well-formed root standing in for a fetched one; no network.
    pub(crate) fn fixture_root() -> TrustedRoot {
        TrustedRoot::from_json(SIGSTORE_STAGING_TRUSTED_ROOT).expect("fixture root")
    }

    #[test]
    #[trace("FR-101-AC-1")]
    fn only_the_github_instance_asks_the_source() {
        let calls = Cell::new(0);
        let source = || {
            calls.set(calls.get() + 1);
            Ok(fixture_root())
        };
        assert!(verifier_from(TransparencyRequirement::PublicLog, &source).is_ok());
        assert_eq!(calls.get(), 0);
        assert!(verifier_from(TransparencyRequirement::TimestampOnly, &source).is_ok());
        assert_eq!(calls.get(), 1);

        assert_eq!(
            verifier_from(TransparencyRequirement::TimestampOnly, &unreachable_source)
                .err()
                .map(|error| error.code()),
            Some("github_trust_root_unavailable")
        );
        assert!(verifier_from(TransparencyRequirement::PublicLog, &unreachable_source).is_ok());
    }

    #[test]
    #[trace("FR-101-AC-2")]
    fn the_fetch_uses_githubs_repository_without_a_disk_cache() {
        let config = format!("{:?}", fetch_config());
        assert!(config.contains("tuf-repo.github.com"), "{config}");
        assert!(config.contains("disable_cache: true"), "{config}");
        assert!(config.contains("offline: false"), "{config}");
    }

    #[test]
    #[trace("FR-101-AC-3")]
    fn a_failed_or_unanswered_fetch_names_its_cause() {
        let failed = fetch_within(FETCH_LIMIT, || async {
            Err::<TrustedRoot, _>("timestamp metadata expired")
        })
        .expect_err("failed fetch");
        assert_eq!(failed.code(), "github_trust_root_unavailable");
        assert!(failed.to_string().contains("timestamp metadata expired"));

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("outer runtime");
        let silent = runtime.block_on(async {
            fetch_within(
                Duration::from_millis(20),
                pending::<Result<TrustedRoot, String>>,
            )
        });
        let silent = silent.expect_err("unanswered fetch");
        assert_eq!(silent.code(), "github_trust_root_unavailable");
        assert!(silent.to_string().contains("no answer within"), "{silent}");
    }

    #[test]
    #[trace("FR-101-AC-7")]
    #[ignore = "fetches from tuf-repo.github.com"]
    fn the_live_github_root_has_authorities_valid_now() {
        let root = fetched_github_root().expect("live GitHub root");
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let valid_now = |window: Option<sigstore_verify::trust_root::TimeRange>| {
            window.is_some_and(|window| {
                window.start.as_second() <= now
                    && window.end.is_none_or(|end| now <= end.as_second())
            })
        };
        let authorities = root
            .certificate_authorities
            .iter()
            .filter(|authority| valid_now(authority.valid_for))
            .count();
        let timestampers = root
            .timestamp_authorities
            .iter()
            .filter(|authority| valid_now(authority.valid_for))
            .count();
        for authority in &root.certificate_authorities {
            println!("certificate authority {:?}", authority.valid_for);
        }
        assert!(authorities > 0, "no certificate authority is valid now");
        assert!(timestampers > 0, "no timestamp authority is valid now");
        assert!(
            verifier_from(TransparencyRequirement::TimestampOnly, &fetched_github_root).is_ok()
        );
    }
}
