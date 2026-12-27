// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Guarded Windows paths and process capture for fixed-output producers.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io,
    os::windows::{
        fs::{MetadataExt as _, OpenOptionsExt as _},
        io::AsHandle as _,
    },
    path::{Component, Path, PathBuf, Prefix},
    process::{Command, Stdio},
};

use cap_std::fs::{Dir, OpenOptions, OpenOptionsExt as _};
use ix_trace_rs::implements;

use super::{
    super::{
        ArgumentBinding, CapturedProcessOutcome, ExecutionRefusal, ProducerExecutionRequest,
        windows_host,
    },
    PrelaunchFailure,
};

const FILE_SHARE_READ: u32 = 0x1;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub(super) fn reopen_snapshot(snapshot: &File) -> io::Result<File> {
    use winx::file::{AccessMode, Flags, ShareMode, reopen_file};

    reopen_file(
        snapshot.as_handle(),
        AccessMode::GENERIC_READ,
        ShareMode::FILE_SHARE_READ,
        Flags::empty(),
    )
}

pub(super) struct Paths {
    _root: GuardedDirectory,
    _executable_parent: GuardedDirectory,
    _executable: File,
    output: GuardedOutput,
}

struct GuardedDirectory {
    directory: Dir,
    _ancestors: Vec<Dir>,
}

struct GuardedOutput {
    parent: GuardedDirectory,
    name: OsString,
}

#[implements("FR-019-AC-16")]
pub(super) fn prepare(request: &ProducerExecutionRequest) -> Result<Paths, PrelaunchFailure> {
    let containment = PrelaunchFailure::containment;
    let refuse_output =
        |diagnostic| PrelaunchFailure::refused(ExecutionRefusal::Output, diagnostic);
    // Windows starts the child with a named working directory. The guarded
    // child directory keeps that root nonempty, so the filesystem cannot
    // change the root into a reparse point while we hold the directory chain.
    let [output] = request.outputs.as_slice() else {
        return Err(containment(
            "Windows requires exactly one fixed output to establish directory custody",
        ));
    };
    let relative_output = Path::new(&output.path);
    let relative_parent = relative_output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| {
            containment("Windows cannot pin the working directory without a nested output parent")
        })?;
    let output_name = relative_output
        .file_name()
        .ok_or_else(|| refuse_output("Windows cannot establish the fixed output name"))?;

    let refuse_root =
        |diagnostic| PrelaunchFailure::refused(ExecutionRefusal::CapabilityRoot, diagnostic);
    let root = open_absolute_directory(Path::new(&request.capability_root)).map_err(|_| {
        refuse_root("Windows capability root could not be pinned without reparse traversal")
    })?;
    let root_handle = root
        .directory
        .try_clone()
        .map_err(|_| refuse_root("Windows capability root handle could not be retained"))?;
    let output_parent = open_directories(root_handle, relative_parent).map_err(|_| {
        refuse_output("Windows output parent could not be pinned without reparse traversal")
    })?;
    match open_child(&output_parent.directory, output_name, false) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        _ => {
            return Err(refuse_output(
                "Windows requires an absent fixed output at its guarded parent",
            ));
        }
    }

    let executable_path = Path::new(&request.producer.executable);
    let executable_name = executable_path
        .file_name()
        .filter(|name| Path::new(name).extension().is_some_and(is_exe))
        .ok_or_else(|| containment("Windows requires a direct .exe producer executable"))?;
    let executable_parent = open_absolute_directory(executable_path.parent().ok_or_else(|| {
        PrelaunchFailure::unavailable("Windows producer has no parent directory")
    })?)
    .map_err(|_| {
        PrelaunchFailure::unavailable(
            "Windows producer executable parent could not be pinned without reparse traversal",
        )
    })?;
    let executable =
        open_child(&executable_parent.directory, executable_name, false).map_err(|error| {
            if error.kind() == io::ErrorKind::InvalidData {
                PrelaunchFailure::refused(
                    ExecutionRefusal::Executable,
                    "Windows producer is not a regular executable",
                )
            } else {
                PrelaunchFailure::unavailable("Windows producer executable could not be opened")
            }
        })?;

    Ok(Paths {
        _root: root,
        _executable_parent: executable_parent,
        _executable: executable,
        output: GuardedOutput {
            parent: output_parent,
            name: output_name.to_owned(),
        },
    })
}

fn is_exe(extension: &OsStr) -> bool {
    extension.eq_ignore_ascii_case("exe")
}

fn open_absolute_directory(path: &Path) -> io::Result<GuardedDirectory> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        || components.next() != Some(Component::RootDir)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut volume = PathBuf::from(prefix.as_os_str());
    volume.push(Component::RootDir.as_os_str());
    let file = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(volume)?;
    guard_type(&file, true)?;
    open_directories(Dir::from_std_file(file), components.as_path())
}

fn open_directories(mut directory: Dir, path: &Path) -> io::Result<GuardedDirectory> {
    let mut ancestors = Vec::new();
    for component in path.components() {
        let Component::Normal(name) = component else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let child = Dir::from_std_file(open_child(&directory, name, true)?);
        ancestors.push(directory);
        directory = child;
    }
    Ok(GuardedDirectory {
        directory,
        _ancestors: ancestors,
    })
}

fn open_child(parent: &Dir, name: &OsStr, directory: bool) -> io::Result<File> {
    // Open relative to the retained parent and inspect the returned handle.
    // Using one component at a time avoids traversing a reparse point before
    // the flag takes effect on the final path component.
    let mut options = OpenOptions::new();
    options.read(true).share_mode(FILE_SHARE_READ);
    let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
    if directory {
        flags |= FILE_FLAG_BACKUP_SEMANTICS;
    }
    options.custom_flags(flags);
    let file = parent.open_with(Path::new(name), &options)?.into_std();
    guard_type(&file, directory)?;
    Ok(file)
}

fn guard_type(file: &File, directory: bool) -> io::Result<()> {
    let metadata = file.metadata()?;
    let expected_type = if directory {
        metadata.is_dir()
    } else {
        metadata.is_file()
    };
    if !expected_type || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

#[implements("FR-019-AC-17")]
pub(super) fn capture(
    request: &ProducerExecutionRequest,
    _paths: &Paths,
    diagnostic: &mut Option<&'static str>,
) -> Result<CapturedProcessOutcome, PrelaunchFailure> {
    let mut command = Command::new(&request.producer.executable);
    for argument in &request.arguments {
        let ArgumentBinding::Literal { value } = argument else {
            return Err(PrelaunchFailure::containment(
                "Windows cannot resolve a descriptor-bound producer argument",
            ));
        };
        command.arg(value);
    }
    command
        .current_dir(&request.capability_root)
        .env_clear()
        .envs(&request.environment)
        .stdin(Stdio::null());
    // Windows compares environment names without regard to case. Detect a
    // collision using the same mapping that will produce the child's block.
    if command.get_envs().count() != request.environment.len() {
        return Err(PrelaunchFailure::containment(
            "Windows cannot preserve colliding explicit environment names",
        ));
    }
    windows_host::run_producer(command, request.budget, diagnostic)
}

#[implements("FR-019-AC-16")]
pub(super) fn open_output(paths: &Paths, index: usize) -> io::Result<File> {
    if index != 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let output = &paths.output;
    open_child(&output.parent.directory, &output.name, false)
}
