// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Filesystem and Quire adapter for the pure onboarding library boundary.

use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use engineering_assurance::onboarding::{
    ArtifactType, ArtifactValidation, Inventory, OnboardingPlan, OnboardingRequest,
    OnboardingResult, PublicationPlan, authored_result, frontmatter_type, plan,
    render_from_skeleton,
};
use ix_trace_rs::implements;
use thiserror::Error;

use crate::process_host::{self, ProcessLimits};

static STAGE_SEQUENCE: AtomicU64 = AtomicU64::new(0);
const QUIRE_VALIDATION_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_QUIRE_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Error)]
pub(crate) enum OnboardingHostError {
    #[error("invalid onboarding repository root: {detail}")]
    Root { detail: String },
    #[error("invalid installed Engineering Assurance module root: {detail}")]
    ModuleRoot { detail: String },
    #[error("onboarding inventory failed: {detail}")]
    Inventory { detail: String },
    #[error("invalid onboarding publication target: {detail}")]
    Target { detail: String },
    #[error("onboarding publication failed: {detail}")]
    Publication { detail: String },
}

impl OnboardingHostError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Root { .. } => "onboarding_root_invalid",
            Self::ModuleRoot { .. } => "onboarding_module_root_invalid",
            Self::Inventory { .. } => "onboarding_inventory_failed",
            Self::Target { .. } => "onboarding_target_invalid",
            Self::Publication { .. } => "onboarding_publication_failed",
        }
    }
}

pub(crate) fn execute(
    request: &OnboardingRequest,
) -> Result<OnboardingResult, OnboardingHostError> {
    let root = selected_directory(&request.repository_root, RootKind::Repository)?;
    let module_root = selected_directory(&request.module_root, RootKind::Module)?;
    let inventory =
        inventory_repository(&root, &module_root, OsStr::new(&request.quire_executable))?;
    match plan(request, inventory) {
        OnboardingPlan::Complete(result) => Ok(result),
        OnboardingPlan::Publish(publication) => {
            publish(&root, &module_root, &request.quire_executable, &publication)?;
            Ok(authored_result(publication))
        }
    }
}

#[derive(Clone, Copy)]
enum RootKind {
    Repository,
    Module,
}

fn selected_directory(value: &str, kind: RootKind) -> Result<PathBuf, OnboardingHostError> {
    let path = Path::new(value);
    let error = |detail: String| match kind {
        RootKind::Repository => OnboardingHostError::Root { detail },
        RootKind::Module => OnboardingHostError::ModuleRoot { detail },
    };
    if !path.is_absolute() {
        return Err(error("path must be absolute".to_owned()));
    }
    let resolved = fs::canonicalize(path).map_err(|source| error(source.to_string()))?;
    if !resolved.is_dir() {
        return Err(error("path is not a directory".to_owned()));
    }
    if matches!(kind, RootKind::Module)
        && (!resolved.join("manifest.yaml").is_file()
            || !installed_template_dir(&resolved).is_dir())
    {
        return Err(error(
            "path is not an installed Engineering Assurance module".to_owned(),
        ));
    }
    Ok(resolved)
}

/// The template folder of an installed module. Releases before this rename use
/// `skeletons/` (PLAT-3119).
pub(crate) fn installed_template_dir(module_root: &Path) -> PathBuf {
    let current = module_root.join("templates");
    let earlier = module_root.join("skeletons");
    if !current.is_dir() && earlier.is_dir() {
        earlier
    } else {
        current
    }
}

fn inventory_repository(
    root: &Path,
    module_root: &Path,
    quire_executable: &OsStr,
) -> Result<Inventory, OnboardingHostError> {
    let mut inventory = Inventory::default();
    let mut pending_directories = vec![root.to_owned()];
    while let Some(directory) = pending_directories.pop() {
        visit_directory(
            root,
            &directory,
            module_root,
            quire_executable,
            &mut inventory,
            &mut pending_directories,
        )?;
    }
    inventory.sort();
    Ok(inventory)
}

fn visit_directory(
    root: &Path,
    directory: &Path,
    module_root: &Path,
    quire_executable: &OsStr,
    inventory: &mut Inventory,
    pending_directories: &mut Vec<PathBuf>,
) -> Result<(), OnboardingHostError> {
    let mut entries = fs::read_dir(directory)
        .map_err(|source| OnboardingHostError::Inventory {
            detail: format!("cannot read {}: {source}", directory.display()),
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| OnboardingHostError::Inventory {
            detail: format!("cannot enumerate {}: {source}", directory.display()),
        })?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let relative = relative_path(root, &path)?;
        let file_type = entry
            .file_type()
            .map_err(|source| OnboardingHostError::Inventory {
                detail: format!("cannot classify {relative}: {source}"),
            })?;
        if file_type.is_symlink() {
            if path.is_dir() {
                continue;
            }
            inventory
                .unresolved_inputs
                .push(format!("symlink-not-inspected:{relative}"));
            continue;
        }
        if file_type.is_dir() {
            if is_excluded_directory(&entry.file_name()) {
                continue;
            }
            pending_directories.push(path);
            continue;
        }
        if file_type.is_file() {
            inspect_file(
                root,
                &path,
                &relative,
                module_root,
                quire_executable,
                inventory,
            );
        }
    }
    Ok(())
}

fn relative_path(root: &Path, path: &Path) -> Result<String, OnboardingHostError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|source| OnboardingHostError::Inventory {
            detail: source.to_string(),
        })?;
    relative
        .to_str()
        .map(|value| value.replace(std::path::MAIN_SEPARATOR, "/"))
        .ok_or_else(|| OnboardingHostError::Inventory {
            detail: format!("non-UTF-8 repository path: {}", relative.display()),
        })
}

fn is_excluded_directory(name: &OsStr) -> bool {
    matches!(name.to_str(), Some(".git" | "node_modules" | "__pycache__"))
}

fn inspect_file(
    root: &Path,
    path: &Path,
    relative: &str,
    module_root: &Path,
    quire_executable: &OsStr,
    inventory: &mut Inventory,
) {
    let suffix = path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);
    if !matches!(suffix.as_deref(), Some("md" | "json" | "yaml" | "yml")) {
        return;
    }
    let relative_path = Path::new(relative);
    let lowered_parts = relative_path
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let mut raw_parts = relative_path
        .components()
        .filter_map(|component| component.as_os_str().to_str());
    let producer = matches!(
        (raw_parts.next(), raw_parts.next()),
        (Some(".github"), Some("workflows"))
    ) || path
        .file_stem()
        .and_then(OsStr::to_str)
        .is_some_and(|stem| stem.to_lowercase().contains("producer"))
        || lowered_parts.iter().any(|part| part == "producers");
    if producer {
        inventory.producer_configurations.push(relative.to_owned());
    } else if lowered_parts.iter().any(|part| part == "evidence") {
        inventory.evidence_references.push(relative.to_owned());
    }
    if suffix.as_deref() != Some("md") {
        return;
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) => {
            inventory.unresolved_inputs.push(format!(
                "unreadable:{}:{relative}",
                io_error_name(source.kind())
            ));
            return;
        }
    };
    let Ok(artifact_type) = frontmatter_type(&text) else {
        inventory
            .unresolved_inputs
            .push(format!("malformed-frontmatter:{relative}"));
        return;
    };
    let Some(type_name) = artifact_type else {
        return;
    };
    if let Ok(artifact_type) = ArtifactType::from_str(&type_name) {
        let validation = validate_artifact(
            root,
            path,
            relative,
            module_root,
            quire_executable,
            artifact_type,
            // The inventory is complete without Quire: it states that Quire is
            // unavailable.
            MissingQuire::Stated,
        );
        if artifact_type == ArtifactType::MeasurementPlan {
            inventory.measurements.push(validation);
        } else {
            inventory.assurance_artifacts.push(validation);
        }
    } else if type_name.to_lowercase().contains("decision")
        || lowered_parts.iter().any(|part| part == "decisions")
    {
        inventory.decisions.push(relative.to_owned());
    }
}

fn io_error_name(kind: io::ErrorKind) -> &'static str {
    match kind {
        io::ErrorKind::InvalidData => "UnicodeDecodeError",
        _ => "OSError",
    }
}

/// Whether a Quire that is not installed needs a line on standard error.
#[derive(Clone, Copy)]
enum MissingQuire {
    Stated,
    Explained,
}

#[implements("FR-120-AC-4", "FR-120-AC-7")]
fn validate_artifact(
    root: &Path,
    path: &Path,
    relative: &str,
    module_root: &Path,
    quire_executable: &OsStr,
    artifact_type: ArtifactType,
    missing_quire: MissingQuire,
) -> ArtifactValidation {
    let arguments = [
        OsStr::new("validate"),
        OsStr::new("--module"),
        module_root.as_os_str(),
        OsStr::new("--strict"),
        path.as_os_str(),
    ];
    let output = process_host::run_configured(
        quire_executable,
        &arguments,
        Some(root),
        &[],
        &[],
        ProcessLimits {
            timeout: QUIRE_VALIDATION_TIMEOUT,
            max_output_bytes: MAX_QUIRE_OUTPUT_BYTES,
        },
    );
    let (valid, diagnostics) = match output {
        Ok(output) => {
            let diagnostics: Vec<String> = String::from_utf8_lossy(&output.stderr)
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_owned)
                .collect();
            // The diagnostics hold standard error only; without one the reader
            // would see no reason.
            if !output.status.success() && diagnostics.is_empty() {
                process_host::report_failure("quire validate", Ok(&output));
            }
            (output.status.success(), diagnostics)
        }
        Err(error) => {
            if matches!(missing_quire, MissingQuire::Explained)
                || !process_host::not_installed(&error)
            {
                process_host::report_failure("quire validate", Err(&error));
            }
            (false, vec!["quire-unavailable".to_owned()])
        }
    };
    ArtifactValidation {
        path: relative.to_owned(),
        artifact_type,
        valid,
        diagnostics,
    }
}

fn publish(
    root: &Path,
    module_root: &Path,
    quire_executable: &str,
    plan: &PublicationPlan,
) -> Result<(), OnboardingHostError> {
    let target = confined_target(&plan.target)?;
    let root_dir = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|source| publication_error(&source))?;
    match root_dir.symlink_metadata(&target) {
        Ok(_) => {
            return Err(OnboardingHostError::Target {
                detail: format!("artifact already exists: {}", plan.target),
            });
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(target_error(&source)),
    }
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    root_dir
        .create_dir_all(parent)
        .map_err(|source| target_error(&source))?;
    let template_path =
        installed_template_dir(module_root).join(format!("{}.md", plan.artifact_type));
    let template =
        fs::read_to_string(&template_path).map_err(|source| OnboardingHostError::Publication {
            detail: format!("cannot read {}: {source}", template_path.display()),
        })?;
    let content = render_from_skeleton(plan.artifact_type, &template, &plan.frontmatter).map_err(
        |source| OnboardingHostError::Publication {
            detail: source.to_string(),
        },
    )?;
    let stage = stage_path(&target)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let mut staged = root_dir
        .open_with(&stage, &options)
        .map_err(|source| publication_error(&source))?;
    if let Err(source) = staged
        .write_all(content.as_bytes())
        .and_then(|()| staged.sync_all())
    {
        drop(staged);
        let _ = root_dir.remove_file(&stage);
        return Err(publication_error(&source));
    }
    drop(staged);
    let absolute_stage = root.join(&stage);
    let validation = validate_artifact(
        root,
        &absolute_stage,
        &stage.to_string_lossy(),
        module_root,
        OsStr::new(quire_executable),
        plan.artifact_type,
        MissingQuire::Explained,
    );
    if !validation.valid {
        let _ = root_dir.remove_file(&stage);
        return Err(OnboardingHostError::Publication {
            detail: format!(
                "Quire rejected staged artifact: {}",
                validation.diagnostics.join("; ")
            ),
        });
    }
    if let Err(source) = root_dir.hard_link(&stage, &root_dir, &target) {
        let _ = root_dir.remove_file(&stage);
        return Err(target_error(&source));
    }
    let _ = root_dir.remove_file(&stage);
    Ok(())
}

fn confined_target(value: &str) -> Result<PathBuf, OnboardingHostError> {
    let path = Path::new(value);
    if value.is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
        || path.file_name().is_none()
    {
        return Err(OnboardingHostError::Target {
            detail: format!("target is not a confined relative path: {value}"),
        });
    }
    Ok(path.to_owned())
}

fn stage_path(target: &Path) -> Result<PathBuf, OnboardingHostError> {
    let filename =
        target
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(|| OnboardingHostError::Target {
                detail: format!("target has no UTF-8 filename: {}", target.display()),
            })?;
    let sequence = STAGE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let stage_name = format!(".{filename}.{}.{sequence}.staged", std::process::id());
    Ok(target
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(stage_name))
}

fn target_error(source: &io::Error) -> OnboardingHostError {
    OnboardingHostError::Target {
        detail: source.to_string(),
    }
}

fn publication_error(source: &io::Error) -> OnboardingHostError {
    OnboardingHostError::Publication {
        detail: source.to_string(),
    }
}

#[cfg(test)]
mod template_dir_tests {
    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-016-AC-1")]
    fn a_module_released_before_the_rename_is_read_from_its_earlier_folder() {
        let module = tempfile::tempdir().expect("directory");
        let earlier = module.path().join("skeletons");
        fs::create_dir(&earlier).expect("earlier folder");
        assert_eq!(installed_template_dir(module.path()), earlier);

        let current = module.path().join("templates");
        fs::create_dir(&current).expect("current folder");
        assert_eq!(installed_template_dir(module.path()), current);
    }
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::take_reports;

    #[trace("FR-120-AC-4")]
    #[test]
    fn a_quire_that_fails_without_standard_error_shows_why() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = tempfile::tempdir().expect("directory");
        let quire = directory.path().join("quire");
        fs::write(&quire, "#!/bin/sh\necho stand-in-stdout-reason\nexit 3\n").expect("stand-in");
        fs::set_permissions(&quire, fs::Permissions::from_mode(0o755)).expect("executable");
        take_reports();
        let validation = validate_artifact(
            directory.path(),
            &directory.path().join("plan.md"),
            "plan.md",
            directory.path(),
            quire.as_os_str(),
            ArtifactType::MeasurementPlan,
            MissingQuire::Stated,
        );
        assert!(!validation.valid);
        let reports = take_reports();
        assert!(reports.contains("stand-in-stdout-reason"), "{reports}");
    }

    #[trace("FR-120-AC-4", "FR-120-AC-7")]
    #[test]
    fn a_missing_quire_shows_why_only_where_the_command_needs_it() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        let path = directory.path().join("plan.md");
        let validate = |quire: &OsStr, missing_quire| {
            let validation = validate_artifact(
                directory.path(),
                &path,
                "plan.md",
                directory.path(),
                quire,
                ArtifactType::MeasurementPlan,
                missing_quire,
            );
            assert!(!validation.valid);
            take_reports()
        };
        let missing = OsStr::new("/nonexistent/quire");
        assert_eq!(validate(missing, MissingQuire::Stated), "");
        let line = "quire validate could not be run to its end";
        assert!(validate(missing, MissingQuire::Explained).contains(line));
        // A Quire that is there and cannot be run is a failure either way.
        let unrunnable = directory.path().as_os_str();
        assert!(validate(unrunnable, MissingQuire::Stated).contains(line));
    }
}
