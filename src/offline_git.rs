// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded, process-free access to objects in receiver-selected local Git stores.

use std::path::Path;

use engineering_assurance::signature_verify::{
    PrincipalLookup, SignatureFormat, SshCheck, TagObservation, TrustedKeys, Verdict, classify_tag,
    split_tag_object,
};

#[derive(Debug, thiserror::Error)]
pub(crate) enum LocalGitError {
    #[error("local repository cannot be opened")]
    Open,
    #[error("local repository uses replace refs")]
    ReplaceRefs,
    #[error("requested object is not an annotated tag")]
    NotTag,
}

pub(crate) struct LocalTag {
    pub object_bytes: Vec<u8>,
    pub tagger_time: Option<i64>,
    pub target_id: String,
    pub name: String,
}

pub(crate) struct TagSignatureResult {
    pub verdict: Verdict,
    pub payload: Vec<u8>,
    pub message: Vec<u8>,
}

/// Read one annotated tag from a local repository without invoking Git.
pub(crate) fn read_tag(repository: &Path, revision: &str) -> Result<LocalTag, LocalGitError> {
    let repository = git2::Repository::open(repository).map_err(|_| LocalGitError::Open)?;
    if repository.is_shallow() {
        return Err(LocalGitError::Open);
    }
    let mut replace_refs = repository
        .references_glob("refs/replace/*")
        .map_err(|_| LocalGitError::Open)?;
    if replace_refs.next().is_some() {
        return Err(LocalGitError::ReplaceRefs);
    }
    let object = repository
        .revparse_single(revision)
        .map_err(|_| LocalGitError::NotTag)?;
    let tag = object.as_tag().ok_or(LocalGitError::NotTag)?;
    let odb = repository.odb().map_err(|_| LocalGitError::NotTag)?;
    let object_bytes = odb
        .read(object.id())
        .map_err(|_| LocalGitError::NotTag)?
        .data()
        .to_vec();
    Ok(LocalTag {
        object_bytes,
        tagger_time: tag.tagger().map(|signature| signature.when().seconds()),
        target_id: tag.target_id().to_string(),
        name: tag.name().unwrap_or_default().to_owned(),
    })
}

/// Whether receiver-selected local Git configuration contains any `gitsign.*`
/// key that could choose a verifier root or identity source.
pub(crate) fn repository_sets_gitsign_key(repository: &Path) -> Result<bool, LocalGitError> {
    let repository = git2::Repository::open(repository).map_err(|_| LocalGitError::Open)?;
    let config = repository.config().map_err(|_| LocalGitError::Open)?;
    let mut entries = config
        .entries(Some("gitsign.*"))
        .map_err(|_| LocalGitError::Open)?;
    entries
        .next()
        .transpose()
        .map(|entry| entry.is_some())
        .map_err(|_| LocalGitError::Open)
}

/// Verify a tag's SSHSIG natively and classify it through the domain verifier.
pub(crate) fn verify_tag_signature(
    object: &[u8],
    allowed_signers: &[u8],
    verification_time: i64,
) -> Result<TagSignatureResult, LocalGitError> {
    let split = split_tag_object(object);
    let payload = split
        .as_ref()
        .map_or_else(|| object.to_vec(), |parts| parts.payload.to_vec());
    let message = engineering_assurance::signature_verify::object_message(&payload).to_vec();
    let Some(split) = split else {
        return Ok(TagSignatureResult {
            verdict: classify_tag(&TagObservation::NoSignature, || TrustedKeys::EveryEntryRead),
            payload,
            message,
        });
    };
    if split.format != SignatureFormat::Ssh {
        return Ok(TagSignatureResult {
            verdict: classify_tag(
                &TagObservation::Signature {
                    format: split.format,
                    verify_accepted: false,
                    check: Some(SshCheck::NotStarted),
                    principal: PrincipalLookup::NotRun,
                },
                || TrustedKeys::EveryEntryRead,
            ),
            payload,
            message,
        });
    }
    let signature =
        ssh_key::SshSig::from_pem(split.signature).map_err(|_| LocalGitError::NotTag)?;
    let public = ssh_key::PublicKey::from(signature.public_key().clone());
    let valid =
        signature.namespace() == "git" && public.verify("git", split.payload, &signature).is_ok();
    let principal = authorized_principal(&public, allowed_signers, verification_time)?;
    let observation = if valid && let Some(principal) = principal {
        TagObservation::Signature {
            format: SignatureFormat::Ssh,
            verify_accepted: true,
            check: None,
            principal: PrincipalLookup::Found(principal),
        }
    } else if valid {
        TagObservation::Signature {
            format: SignatureFormat::Ssh,
            verify_accepted: false,
            check: Some(SshCheck::Accepted),
            principal: PrincipalLookup::Rejected,
        }
    } else {
        TagObservation::Signature {
            format: SignatureFormat::Ssh,
            verify_accepted: false,
            check: Some(SshCheck::Rejected),
            principal: PrincipalLookup::NotRun,
        }
    };
    Ok(TagSignatureResult {
        verdict: classify_tag(&observation, || TrustedKeys::EveryEntryRead),
        payload,
        message,
    })
}

fn authorized_principal(
    public: &ssh_key::PublicKey,
    allowed_signers: &[u8],
    verification_time: i64,
) -> Result<Option<String>, LocalGitError> {
    let text = std::str::from_utf8(allowed_signers).map_err(|_| LocalGitError::Open)?;
    let public_line = public.to_openssh().map_err(|_| LocalGitError::NotTag)?;
    let public_fields: Vec<&str> = public_line.split_ascii_whitespace().take(2).collect();
    if public_fields.len() != 2 {
        return Err(LocalGitError::NotTag);
    }
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        let key_index = fields.iter().position(|field| {
            field.starts_with("ssh-") || field.starts_with("ecdsa-") || field.starts_with("sk-")
        });
        let Some(key_index) = key_index else {
            return Err(LocalGitError::Open);
        };
        if key_index == 0 || fields.len() <= key_index + 1 {
            return Err(LocalGitError::Open);
        }
        if fields[key_index] != public_fields[0] || fields[key_index + 1] != public_fields[1] {
            continue;
        }
        if !allowed_options(&fields[1..key_index], verification_time)? {
            continue;
        }
        if let Some(principal) = fields[0].split(',').find(|principal| !principal.is_empty()) {
            return Ok(Some(principal.to_owned()));
        }
    }
    Ok(None)
}

fn allowed_options(options: &[&str], verification_time: i64) -> Result<bool, LocalGitError> {
    for option in options {
        for item in split_options(option)? {
            if let Some(value) = item.strip_prefix("namespaces=") {
                let value = unquote(value)?;
                if !value.split(',').any(|namespace| namespace == "git") {
                    return Ok(false);
                }
            } else if let Some(value) = item.strip_prefix("valid-after=") {
                let time = parse_signer_time(unquote(value)?, false)?;
                if verification_time < time {
                    return Ok(false);
                }
            } else if let Some(value) = item.strip_prefix("valid-before=") {
                let time = parse_signer_time(unquote(value)?, true)?;
                if verification_time > time {
                    return Ok(false);
                }
            } else {
                return Err(LocalGitError::Open);
            }
        }
    }
    Ok(true)
}

fn split_options(value: &str) -> Result<Vec<&str>, LocalGitError> {
    let mut options = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (index, character) in value.char_indices() {
        match character {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                options.push(&value[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    if quoted {
        return Err(LocalGitError::Open);
    }
    options.push(&value[start..]);
    Ok(options)
}

fn unquote(value: &str) -> Result<&str, LocalGitError> {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .ok_or(LocalGitError::Open)
}

fn parse_signer_time(value: &str, end_of_day: bool) -> Result<i64, LocalGitError> {
    let digits = value.strip_suffix('Z').unwrap_or(value);
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) || !matches!(digits.len(), 8 | 14) {
        return Err(LocalGitError::Open);
    }
    let number = |start: usize, end: usize| {
        digits
            .get(start..end)
            .and_then(|part| part.parse::<u8>().ok())
            .ok_or(LocalGitError::Open)
    };
    let year = digits
        .get(..4)
        .and_then(|part| part.parse::<i32>().ok())
        .ok_or(LocalGitError::Open)?;
    let month = time::Month::try_from(number(4, 6)?).map_err(|_| LocalGitError::Open)?;
    let day = number(6, 8)?;
    let date = time::Date::from_calendar_date(year, month, day).map_err(|_| LocalGitError::Open)?;
    let (hour, minute, second) = if digits.len() == 14 {
        (number(8, 10)?, number(10, 12)?, number(12, 14)?)
    } else if end_of_day {
        (23, 59, 59)
    } else {
        (0, 0, 0)
    };
    let time = time::Time::from_hms(hour, minute, second).map_err(|_| LocalGitError::Open)?;
    Ok(time::PrimitiveDateTime::new(date, time)
        .assume_utc()
        .unix_timestamp())
}
