// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Reads objects of a local Git repository in process, for `offline-verify`
//! (FR-114). Nothing here writes, fetches, or reads repository configuration
//! as trust.

use std::collections::BTreeMap;
use std::path::Path;

use engineering_assurance::signature_verify::{
    header_lines, is_plain_revision, names_tag, object_message, split_tag_object,
};
use git2::{ObjectType, Oid};
use ix_trace_rs::implements;

/// Mode of an executable and of a plain regular file.
const REGULAR_FILE_MODES: [i32; 2] = [0o100_644, 0o100_755];
/// Largest tag, commit, note or tree object read.
pub(crate) const MAX_OBJECT_BYTES: u64 = 8 * 1024 * 1024;
/// Most directories compared to list the changes of one commit.
const MAX_CHANGED_DIRECTORIES: usize = 65_536;
/// Most tag objects followed from a tag ref to the commit.
const MAX_TAG_CHAIN: usize = 32;
/// Most commits walked along first parents to find an earlier release.
const MAX_FIRST_PARENT_STEPS: usize = 4_000_000;
/// The line below which Git ignores the rest of a message.
const CUT_LINE: &str = "------------------------ >8 ------------------------";

/// Why a repository or one of its objects could not be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LocalGitError {
    /// The path is not a readable repository.
    Unavailable,
    /// The history is shallow or replaced, so objects are not what they name.
    Altered,
    /// A named object is absent or has another kind.
    Object,
    /// A named object is larger than the limit for its kind.
    TooLarge,
    /// The tag object names another tag than the one asked for.
    TagName,
}

impl LocalGitError {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "local_repository_unavailable",
            Self::Altered => "local_repository_altered",
            Self::Object => "local_object_unavailable",
            Self::TooLarge => "local_object_too_large",
            Self::TagName => "local_tag_name_mismatch",
        }
    }
}

/// Object id and mode of each name in a tree.
type Entries = BTreeMap<Vec<u8>, (Oid, i32)>;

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
    #[implements("FR-114-AC-12")]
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

    /// Reads exactly `refs/tags/<name>`, whose tag object must name `name` too.
    #[implements("FR-114-AC-2", "FR-114-AC-7")]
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
        if !names_tag(&object, &id.to_string(), name) {
            return Err(LocalGitError::TagName);
        }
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

    /// The commit that exactly `refs/tags/<name>` peels to through any tag
    /// objects; `None` when there is no such ref or it peels to another kind.
    #[implements("FR-103-AC-6")]
    pub(crate) fn peeled_tag_commit(&self, name: &str) -> Result<Option<String>> {
        let reference = format!("refs/tags/{name}");
        if !git2::Reference::is_valid_name(&reference) {
            return Ok(None);
        }
        let Some(mut id) = self
            .0
            .find_reference(&reference)
            .ok()
            .and_then(|reference| reference.target())
        else {
            return Ok(None);
        };
        for _ in 0..MAX_TAG_CHAIN {
            match self.kind(id)? {
                ObjectType::Commit => return Ok(Some(id.to_string())),
                ObjectType::Tag => {
                    let object = self.object(id, ObjectType::Tag)?;
                    id = headers(&object, "object ")
                        .next()
                        .and_then(|target| full_id(target).ok())
                        .ok_or(LocalGitError::Object)?;
                }
                _ => return Ok(None),
            }
        }
        Err(LocalGitError::Object)
    }

    /// Whether `previous` is `baseline` or on its first-parent history.
    #[implements("FR-103-AC-6")]
    pub(crate) fn is_first_parent_ancestor(&self, baseline: &str, previous: &str) -> Result<bool> {
        let mut current = baseline.to_owned();
        for _ in 0..MAX_FIRST_PARENT_STEPS {
            if current == previous {
                return Ok(true);
            }
            match self.commit(&current)?.parents.into_iter().next() {
                Some(parent) => current = parent,
                None => return Ok(false),
            }
        }
        Err(LocalGitError::TooLarge)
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
        let mut tree = full_id(&commit.tree)?;
        let mut names = path.split('/').peekable();
        while let Some(name) = names.next() {
            let Some((id, mode)) = self.entries(tree)?.remove(name.as_bytes()) else {
                return Ok(None);
            };
            if names.peek().is_none() {
                return Ok(Some(TreeEntry {
                    id: id.to_string(),
                    regular: REGULAR_FILE_MODES.contains(&mode),
                }));
            }
            if !is_directory(mode) {
                return Ok(None);
            }
            tree = id;
        }
        Ok(None)
    }

    /// The bytes of a blob of at most `limit` bytes.
    pub(crate) fn blob(&self, entry: &TreeEntry, limit: u64) -> Result<Vec<u8>> {
        self.read(full_id(&entry.id)?, ObjectType::Blob, limit)
    }

    /// The paths that differ between the commit and its first parent, or every
    /// path of a commit without one. A rename is an addition and a removal.
    pub(crate) fn changes(&self, commit: &Commit) -> Result<Vec<Change>> {
        let before = match commit.parents.first() {
            Some(parent) => Some(full_id(&self.commit(parent)?.tree)?),
            None => None,
        };
        let mut pending = vec![(Vec::new(), before, Some(full_id(&commit.tree)?))];
        let mut changes = Vec::new();
        let mut directories = 0;
        while let Some((directory, before, after)) = pending.pop() {
            directories += 1;
            if directories > MAX_CHANGED_DIRECTORIES {
                return Err(LocalGitError::TooLarge);
            }
            let before = before.map_or_else(|| Ok(Entries::new()), |id| self.entries(id))?;
            let after = after.map_or_else(|| Ok(Entries::new()), |id| self.entries(id))?;
            let new_names = after.keys().filter(|name| !before.contains_key(*name));
            for name in before.keys().chain(new_names) {
                let (old, new) = (before.get(name), after.get(name));
                if old == new {
                    continue;
                }
                let path = [directory.as_slice(), name].concat();
                let tree = |entry: Option<&(Oid, i32)>| {
                    entry
                        .filter(|(_, mode)| is_directory(*mode))
                        .map(|(id, _)| *id)
                };
                let file = |entry: Option<&(Oid, i32)>| {
                    entry.is_some_and(|(_, mode)| !is_directory(*mode))
                };
                if tree(old) != tree(new) {
                    pending.push(([path.as_slice(), b"/"].concat(), tree(old), tree(new)));
                }
                if file(old) || file(new) {
                    changes.push(Change {
                        path,
                        added: !file(old),
                    });
                }
            }
        }
        Ok(changes)
    }

    /// The note on a commit in `notes_ref`; `None` when there is none.
    pub(crate) fn note(&self, notes_ref: &str, commit: &Commit) -> Result<Option<Vec<u8>>> {
        let notes = match self.0.refname_to_id(notes_ref) {
            Ok(id) => self.commit(&id.to_string())?,
            Err(error) if error.code() == git2::ErrorCode::NotFound => return Ok(None),
            Err(_) => return Err(LocalGitError::Object),
        };
        // The note is named after the commit, below directories that may each
        // take two digits of the name.
        let mut tree = full_id(&notes.tree)?;
        let mut name = commit.id.as_str();
        loop {
            let entries = self.entries(tree)?;
            if let Some((id, _)) = entries.get(name.as_bytes()) {
                return self.object(*id, ObjectType::Blob).map(Some);
            }
            let Some((directory, rest)) = name.split_at_checked(2) else {
                return Ok(None);
            };
            match entries.get(directory.as_bytes()) {
                Some((id, mode)) if is_directory(*mode) => tree = *id,
                _ => return Ok(None),
            }
            name = rest;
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
        self.read(id, kind, MAX_OBJECT_BYTES)
    }

    /// Reads an object after its header shows its kind and a size within `limit`.
    #[implements("FR-114-AC-15")]
    fn read(&self, id: Oid, kind: ObjectType, limit: u64) -> Result<Vec<u8>> {
        let odb = self.odb()?;
        let (size, found) = odb.read_header(id).map_err(|_| LocalGitError::Object)?;
        if found != kind {
            return Err(LocalGitError::Object);
        }
        if u64::try_from(size).map_or(true, |size| size > limit) {
            return Err(LocalGitError::TooLarge);
        }
        let object = odb.read(id).map_err(|_| LocalGitError::Object)?;
        Ok(object.data().to_vec())
    }

    /// The entries of a tree, each under one plain name.
    fn entries(&self, id: Oid) -> Result<Entries> {
        self.object(id, ObjectType::Tree)?;
        let tree = self.0.find_tree(id).map_err(|_| LocalGitError::Object)?;
        let mut entries = Entries::new();
        for entry in &tree {
            let name = entry.name_bytes().to_vec();
            let value = (entry.id(), entry.filemode_raw());
            if name.contains(&b'/') || entries.insert(name, value).is_some() {
                return Err(LocalGitError::Object);
            }
        }
        Ok(entries)
    }
}

const fn is_directory(mode: i32) -> bool {
    mode & 0o170_000 == 0o040_000
}

/// A full lowercase object id; an abbreviation is not one.
fn full_id(id: &str) -> Result<Oid> {
    Oid::from_str(id)
        .ok()
        .filter(|parsed| parsed.to_string() == id)
        .ok_or(LocalGitError::Object)
}

/// The values of a header of a commit or tag object.
fn headers<'a>(object: &'a [u8], name: &'a str) -> impl Iterator<Item = &'a str> {
    header_lines(object).filter_map(move |line| std::str::from_utf8(line).ok()?.strip_prefix(name))
}

/// The trailers of a tag message, one `Token: value` line each, as
/// `git interpret-trailers --parse` prints them.
///
/// `None` unless the last paragraph, which must not be the only one, consists
/// entirely of such lines: any other line could be read in more than one way.
#[implements("FR-114-AC-14")]
pub(crate) fn tag_trailers(object: &[u8]) -> Option<String> {
    let split = split_tag_object(object);
    let payload = split.as_ref().map_or(object, |split| split.payload);
    let message = std::str::from_utf8(object_message(payload)).ok()?;
    if message.contains('\0') || message.contains(CUT_LINE) {
        return None;
    }
    let (text, trailers) = message.trim_end_matches('\n').rsplit_once("\n\n")?;
    let accepted = !text.trim().is_empty() && trailers.split('\n').all(is_trailer);
    accepted.then(|| format!("{trailers}\n"))
}

/// Whether a line is a token, a colon, one space and a value without control
/// characters or outer white space.
fn is_trailer(line: &str) -> bool {
    let is_space = |c: char| c.is_ascii_whitespace();
    line.split_once(": ").is_some_and(|(token, value)| {
        token.starts_with(|c: char| c.is_ascii_alphanumeric())
            && token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && !value.is_empty()
            && !value.contains(char::is_control)
            && !value.starts_with(is_space)
            && !value.ends_with(is_space)
    })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "tests assert infallible in-memory fixtures"
)]
mod tests {
    use std::{ffi::OsStr, io::Write, path::Path, time::Duration};

    use engineering_assurance::{
        approval_tag::compose_message, approval_verify::SigningGesture,
        second_signature::append_carrier,
    };
    use git2::{ObjectType, Oid};
    use ix_trace_rs::trace;

    use super::{LocalGitError, LocalRepository, MAX_OBJECT_BYTES, tag_trailers};
    use crate::process_host::{ProcessLimits, run_configured_stdin};

    const NOTES_REF: &str = "refs/notes/fixture";

    /// What Git prints for the trailers of a message.
    fn git_trailers(message: &str) -> String {
        let mut input = tempfile::tempfile().expect("temporary file");
        input.write_all(message.as_bytes()).expect("message");
        std::io::Seek::rewind(&mut input).expect("message start");
        let arguments = ["interpret-trailers", "--parse", "--no-divider"].map(OsStr::new);
        let limits = ProcessLimits {
            timeout: Duration::from_secs(60),
            max_output_bytes: 1024 * 1024,
        };
        let run =
            run_configured_stdin(OsStr::new("git"), &arguments, None, &[], &[], input, limits)
                .expect("git runs");
        assert!(run.status.success());
        String::from_utf8(run.stdout).expect("trailers are text")
    }

    fn read(message: &str) -> Option<String> {
        let header = format!("object {}\ntype commit\ntag one\n", "0".repeat(40));
        tag_trailers(
            format!("{header}tagger Fixture <f@example.invalid> 0 +0000\n\n{message}").as_bytes(),
        )
    }

    #[test]
    #[trace("FR-114-AC-14")]
    fn trailers_are_read_only_when_they_read_one_way_and_then_as_git_reads_them() {
        let record = "Approved-Record-Id: REC-1\nApproved-Record-Digest: sha256:one\n";
        let full = format!("{record}Signed-off-meaning: reviewed\n");
        let composed = |gesture| compose_message("REC-1", "sha256:one", "reviewed: twice", gesture);
        let accepted = [
            composed(None),
            composed(Some(SigningGesture::DeviceTouch)),
            append_carrier(&composed(None), &"QUJD".repeat(80)).expect("second signature line"),
            format!("Release one\n\n{}", full.trim_end()),
            format!("Subject\n\nBody: text\nmore\n\n{full}"),
            format!("Subject\n---\nBody\n\n{full}\n\n"),
            format!("Subject\n\n{full}Note: v #1\n"),
        ];
        for message in accepted {
            let trailers = read(&message);
            assert!(trailers.is_some(), "{message:?}");
            assert_eq!(trailers, Some(git_trailers(&message)), "{message:?}");
        }

        let cut = "------------------------ >8 ------------------------";
        let refused = [
            // A value that is empty, before a trailer or before a second record.
            format!("Subject\n\n{record}Signed-off-meaning:\nSigning-Gesture: none\n"),
            format!("Subject\n\n{full}Note:\nApproved-Record-Id: REC-2\n"),
            // A value that continues on the next line.
            "Subject\n\nApproved-Record-Id: REC-1\n\t-draft\nSigned-off-meaning: reviewed\n"
                .to_owned(),
            format!("Subject\n\n{full} twice\n"),
            // Comments, other text and other separators.
            format!("Subject\n\n{full}# comment\n"),
            format!("Subject\n\n{full}text\n"),
            format!("Subject\n\n{full}Note :v\n"),
            format!("Subject\n\n{full}Note:v\n"),
            format!("Subject\n\n{full}Note:  v\n"),
            format!("Subject\n\n{full}Note: v \n"),
            format!("Subject\n\n{full}-Note: v\n"),
            format!("Subject\n\n{}\r\n", full.trim_end()),
            format!("Subject\n\n{full} \n"),
            // Git reads nothing below this line.
            format!("Subject\n\nNote: v\n# {cut}\n\n{full}"),
            // One paragraph, or none.
            full.clone(),
            format!("\n\n{full}"),
            "Subject\n".to_owned(),
            String::new(),
        ];
        for message in refused {
            assert_eq!(read(&message), None, "{message:?}");
        }
    }

    #[test]
    #[trace("FR-114-AC-15")]
    fn an_object_over_the_limit_is_refused_before_it_is_loaded() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let repository = git2::Repository::init_bare(directory.path()).expect("repository");
        let limit = usize::try_from(MAX_OBJECT_BYTES).expect("limit");
        let write = |kind, start: &str, size: usize| {
            let mut object = start.as_bytes().to_vec();
            object.resize(size, b' ');
            let database = repository.odb().expect("object database");
            database.write(kind, &object).expect("fixture object")
        };
        let commit_on = |tree: Oid, size| {
            let start = format!("tree {tree}\nauthor F <f> 0 +0000\ncommitter F <f> 0 +0000\n\n");
            write(ObjectType::Commit, &start, size)
        };
        let empty = repository
            .treebuilder(None)
            .and_then(|builder| builder.write())
            .expect("empty tree");
        let base = commit_on(empty, 200).to_string();
        let local = LocalRepository::open(Path::new(directory.path())).expect("local repository");
        let target = local.commit(&base).expect("base commit");

        for (size, expected) in [(limit, None), (limit + 1, Some(LocalGitError::TooLarge))] {
            let start = format!("object {base}\ntype commit\ntag large\n\n");
            let tag = write(ObjectType::Tag, &start, size);
            repository
                .reference("refs/tags/large", tag, true, "fixture")
                .expect("tag ref");
            assert_eq!(local.tag("large").err(), expected, "tag of {size}");

            let commit = commit_on(empty, size).to_string();
            assert_eq!(local.commit(&commit).err(), expected, "commit of {size}");

            let note = write(ObjectType::Blob, "", size);
            let mut notes = repository.treebuilder(None).expect("tree builder");
            notes.insert(&base, note, 0o100_644).expect("note entry");
            let notes = commit_on(notes.write().expect("notes tree"), 200);
            repository
                .reference(NOTES_REF, notes, true, "fixture")
                .expect("notes ref");
            assert_eq!(
                local.note(NOTES_REF, &target).err(),
                expected,
                "note of {size}"
            );
        }

        let tree = write(ObjectType::Tree, "", limit + 1);
        let commit = commit_on(tree, 200).to_string();
        let commit = local.commit(&commit).expect("commit of a large tree");
        let large = Some(LocalGitError::TooLarge);
        assert_eq!(local.entry(&commit, "a").err(), large);
        assert_eq!(local.changes(&commit).err(), large);
    }
}
