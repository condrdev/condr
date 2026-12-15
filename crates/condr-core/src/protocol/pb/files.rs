//! A Workspace's files on the wire (ADR 0045, 0046), and the directories a Client browses on
//! the Server. The listings and contents they carry are Session types, in `session.rs`.

use super::*;
use crate::{BrowsedDirectory, FileKind, FileMutation, FileMutationResult};

pub(super) fn encode_mutation(mutation: &FileMutation) -> file_mutation_request::Mutation {
    use file_mutation_request::Mutation;
    match mutation {
        FileMutation::Write { path, text, base } => Mutation::Write(super::WriteFile {
            path: path.to_string(),
            text: text.clone(),
            base: *base,
        }),
        FileMutation::Create { path, kind } => Mutation::Create(CreateEntry {
            path: path.to_string(),
            kind: match kind {
                FileKind::Directory => super::FileKind::Directory,
                FileKind::File => super::FileKind::File,
            } as i32,
        }),
        FileMutation::Rename { from, to } => Mutation::Rename(RenameEntry {
            from: from.to_string(),
            to: to.to_string(),
        }),
        FileMutation::Delete { path } => Mutation::Delete(path.to_string()),
    }
}

pub(super) fn decode_mutation(
    mutation: file_mutation_request::Mutation,
) -> WireResult<FileMutation> {
    use file_mutation_request::Mutation;
    Ok(match mutation {
        Mutation::Write(write) => FileMutation::Write {
            path: relative_path(write.path)?,
            text: write.text,
            base: write.base,
        },
        // No fallback: creating a kind this build does not know is not creating a file.
        Mutation::Create(create) => FileMutation::Create {
            path: relative_path(create.path)?,
            kind: match enum_value(create.kind, "file kind")? {
                super::FileKind::Unspecified => unreachable!("enum_value rejects 0"),
                super::FileKind::Directory => FileKind::Directory,
                super::FileKind::File => FileKind::File,
            },
        },
        Mutation::Rename(rename) => FileMutation::Rename {
            from: relative_path(rename.from)?,
            to: relative_path(rename.to)?,
        },
        Mutation::Delete(path) => FileMutation::Delete {
            path: relative_path(path)?,
        },
    })
}

pub(super) fn encode_mutation_result(result: &FileMutationResult) -> file_mutation_reply::Result {
    match result {
        FileMutationResult::Done { version } => {
            file_mutation_reply::Result::Done(FileMutationDone { version: *version })
        }
        FileMutationResult::Conflict => file_mutation_reply::Result::Conflict(Empty {}),
        FileMutationResult::Invalid(reason) => file_mutation_reply::Result::Invalid(reason.clone()),
        FileMutationResult::Failed(error) => file_mutation_reply::Result::Failed(error.clone()),
    }
}

pub(super) fn decode_mutation_result(result: file_mutation_reply::Result) -> FileMutationResult {
    match result {
        file_mutation_reply::Result::Done(done) => FileMutationResult::Done {
            version: done.version,
        },
        file_mutation_reply::Result::Conflict(_) => FileMutationResult::Conflict,
        file_mutation_reply::Result::Invalid(reason) => FileMutationResult::Invalid(reason),
        file_mutation_reply::Result::Failed(error) => FileMutationResult::Failed(error),
    }
}

pub(super) fn encode_browsed_directory(
    browsed: &BrowsedDirectory,
) -> Result<super::BrowsedDirectory, String> {
    Ok(super::BrowsedDirectory {
        path: path_text(&browsed.path)?,
        parent: optional_path_text(browsed.parent.as_ref())?,
        listing: Some((&browsed.listing).into()),
    })
}

pub(super) fn decode_browsed_directory(
    browsed: super::BrowsedDirectory,
) -> WireResult<BrowsedDirectory> {
    Ok(BrowsedDirectory {
        path: PathBuf::from(browsed.path),
        parent: browsed.parent.map(PathBuf::from),
        listing: required(browsed.listing, "directory listing")?.try_into()?,
    })
}
