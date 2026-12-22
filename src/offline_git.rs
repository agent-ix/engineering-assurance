// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Reads objects of a local Git repository in process, for `offline-verify`
//! (FR-114). Nothing here writes, fetches, or reads repository configuration
//! as trust.

use std::path::Path;

use engineering_assurance::signature_verify::{
    is_plain_revision, object_message, split_tag_object,
};
use git2::{ObjectType, Oid};
use ix_trace_rs::implements;

/// Mode of an executable and of a plain regular file.
const REGULAR_FILE_MODES: [i32; 2] = [0o100_644, 0o100_755];

/// Why a repository or one of its objects could not be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LocalGitError {
    /// The path is not a readable repository.
    Unavailable,
    /// The history is shallow or replaced, so objects are not what they name.
    Altered,
    /// A named object is absent or has another kind.
    Object,
}

impl LocalGitError {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "local_repository_unavailable",
            Self::Altered => "local_repository_altered",
            Self::Object => "local_object_unavailable",
        }
    }
}

type Result<T> = std::result::Result<T, LocalGitError>;

/// What a tag ref names.
pub(crate) enum TagTarget {
    /// The ref names a commit directly.
    Commit,
    /// The ref names an annotated tag object.
    Annotated {
        id: String,
        object: Vec<u8>,
        /// The commit the tag object names, when it names one.
        commit: Option<String>,
    },
}

/// A commit read from its object bytes.
pub(crate) struct Commit {
    pub(crate) id: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) tree: String,
    pub(crate) parents: Vec<String>,
}

/// One entry of a commit's tree.
pub(crate) struct TreeEntry {
    pub(crate) id: String,
    /// Whether the entry is a regular file rather than a link or directory.
    pub(crate) regular: bool,
}

/// One path that differs between a commit and its first parent.
pub(crate) struct Change {
    pub(crate) path: Vec<u8>,
    pub(crate) added: bool,
}

/// A local repository opened for reading.
pub(crate) struct LocalRepository(git2::Repository);

impl LocalRepository {
    /// Opens a repository whose objects are the ones their ids name.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        if !path.is_absolute() {
            return Err(LocalGitError::Unavailable);
        }
        let repository = git2::Repository::open(path).map_err(|_| LocalGitError::Unavailable)?;
        let replaced = repository
            .references_glob("refs/replace/*")
            .map_err(|_| LocalGitError::Unavailable)?
            .next()
            .is_some();
        if replaced || repository.is_shallow() {
            return Err(LocalGitError::Altered);
        }
        Ok(Self(repository))
    }

    /// Reads exactly `refs/tags/<name>`.
    pub(crate) fn tag(&self, name: &str) -> Result<TagTarget> {
        let reference = format!("refs/tags/{name}");
        if !is_plain_revision(name) || !git2::Reference::is_valid_name(&reference) {
            return Err(LocalGitError::Object);
        }
        let id = self
            .0
            .find_reference(&reference)
            .ok()
            .and_then(|reference| reference.target())
            .ok_or(LocalGitError::Object)?;
        if self.kind(id)? == ObjectType::Commit {
            return Ok(TagTarget::Commit);
        }
        let object = self.object(id, ObjectType::Tag)?;
        let commit = headers(&object, "type ")
            .eq(["commit"])
            .then(|| headers(&object, "object ").next().map(str::to_owned))
            .flatten();
        Ok(TagTarget::Annotated {
            id: id.to_string(),
            object,
            commit,
        })
    }

    /// Reads the commit with this full object id.
    pub(crate) fn commit(&self, id: &str) -> Result<Commit> {
        let bytes = self.object(full_id(id)?, ObjectType::Commit)?;
        let tree = headers(&bytes, "tree ")
            .next()
            .ok_or(LocalGitError::Object)?
            .to_owned();
        let parents = headers(&bytes, "parent ").map(str::to_owned).collect();
        Ok(Commit {
            id: id.to_owned(),
            bytes,
            tree,
            parents,
        })
    }

    /// Whether the repository has a commit with this full object id.
    pub(crate) fn has_commit(&self, id: &str) -> bool {
        full_id(id).is_ok_and(|id| self.kind(id).is_ok_and(|kind| kind == ObjectType::Commit))
    }

    /// The entry at `path` of the commit's tree; `None` when there is none.
    pub(crate) fn entry(&self, commit: &Commit, path: &str) -> Result<Option<TreeEntry>> {
        match self.tree(commit)?.get_path(Path::new(path)) {
            Ok(entry) => Ok(Some(TreeEntry {
                id: entry.id().to_string(),
                regular: REGULAR_FILE_MODES.contains(&entry.filemode()),
            })),
            Err(error) if error.code() == git2::ErrorCode::NotFound => Ok(None),
            Err(_) => Err(LocalGitError::Object),
        }
    }

    /// The bytes of a blob of at most `limit` bytes.
    pub(crate) fn blob(&self, entry: &TreeEntry, limit: u64) -> Result<Vec<u8>> {
        let id = full_id(&entry.id)?;
        let (size, _) = self
            .odb()?
            .read_header(id)
            .map_err(|_| LocalGitError::Object)?;
        if u64::try_from(size).map_or(true, |size| size > limit) {
            return Err(LocalGitError::Object);
        }
        self.object(id, ObjectType::Blob)
    }

    /// The paths that differ between the commit and its first parent, or every
    /// path of a commit without one. A rename is an addition and a removal.
    pub(crate) fn changes(&self, commit: &Commit) -> Result<Vec<Change>> {
        let before = commit
            .parents
            .first()
            .map(|parent| self.commit(parent).and_then(|parent| self.tree(&parent)))
            .transpose()?;
        let after = self.tree(commit)?;
        let mut options = git2::DiffOptions::new();
        options.include_typechange(true);
        let diff = self
            .0
            .diff_tree_to_tree(before.as_ref(), Some(&after), Some(&mut options))
            .map_err(|_| LocalGitError::Object)?;
        diff.deltas()
            .map(|delta| {
                let added = delta.status() == git2::Delta::Added;
                let file = if delta.status() == git2::Delta::Deleted {
                    delta.old_file()
                } else {
                    delta.new_file()
                };
                Ok(Change {
                    path: file.path_bytes().ok_or(LocalGitError::Object)?.to_vec(),
                    added,
                })
            })
            .collect()
    }

    /// The note on a commit in `notes_ref`; `None` when there is none.
    pub(crate) fn note(&self, notes_ref: &str, commit: &Commit) -> Result<Option<Vec<u8>>> {
        match self.0.find_note(Some(notes_ref), full_id(&commit.id)?) {
            Ok(note) => Ok(Some(note.message_bytes().to_vec())),
            Err(error) if error.code() == git2::ErrorCode::NotFound => Ok(None),
            Err(_) => Err(LocalGitError::Object),
        }
    }

    fn odb(&self) -> Result<git2::Odb<'_>> {
        self.0.odb().map_err(|_| LocalGitError::Unavailable)
    }

    fn kind(&self, id: Oid) -> Result<ObjectType> {
        let (_, kind) = self
            .odb()?
            .read_header(id)
            .map_err(|_| LocalGitError::Object)?;
        Ok(kind)
    }

    fn object(&self, id: Oid, kind: ObjectType) -> Result<Vec<u8>> {
        let odb = self.odb()?;
        let object = odb.read(id).map_err(|_| LocalGitError::Object)?;
        if object.kind() == kind {
            Ok(object.data().to_vec())
        } else {
            Err(LocalGitError::Object)
        }
    }

    fn tree(&self, commit: &Commit) -> Result<git2::Tree<'_>> {
        self.0
            .find_tree(full_id(&commit.tree)?)
            .map_err(|_| LocalGitError::Object)
    }
}

/// A full lowercase object id; an abbreviation is not one.
fn full_id(id: &str) -> Result<Oid> {
    Oid::from_str(id)
        .ok()
        .filter(|parsed| parsed.to_string() == id)
        .ok_or(LocalGitError::Object)
}

/// The values of a header of a commit or tag object, read above its message.
fn headers<'a>(object: &'a [u8], name: &'a str) -> impl Iterator<Item = &'a str> {
    object
        .split(|byte| *byte == b'\n')
        .take_while(|line| !line.is_empty())
        .filter_map(move |line| std::str::from_utf8(line).ok()?.strip_prefix(name))
}

/// The trailer lines of a tag message as `git interpret-trailers --parse`
/// prints them. `None` for a message that is not text, or that has a divider
/// line, which the in-process reader treats as the end of the message.
#[implements("FR-114-AC-2")]
pub(crate) fn tag_trailers(object: &[u8]) -> Option<String> {
    let split = split_tag_object(object);
    let payload = split.as_ref().map_or(object, |split| split.payload);
    let message = std::str::from_utf8(object_message(payload)).ok()?;
    if message.contains('\0') || message.lines().any(|line| line.starts_with("---")) {
        return None;
    }
    let trailers = git2::message_trailers_strs(message).ok()?;
    let mut text = String::new();
    for (key, value) in trailers.iter() {
        text.push_str(key);
        text.push_str(": ");
        let mut lines = value.lines().map(str::trim).filter(|line| !line.is_empty());
        text.push_str(lines.next().unwrap_or_default());
        for line in lines {
            text.push(' ');
            text.push_str(line);
        }
        text.push('\n');
    }
    Some(text)
}
