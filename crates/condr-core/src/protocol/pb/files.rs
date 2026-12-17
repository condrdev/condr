//! A Workspace's files on the wire (ADR 0045, 0046), and the directories a Client browses on
//! the Server: `FilesService`'s messages (ADR 0104). The listings and contents they carry
//! are Session types, in `session.rs`.

use super::*;
use crate::protocol::calls::{self as domain, CallPayload};
use crate::{
    BrowsedDirectory, DirectoryListing, FileContent, FileKind, FileMutation, FileMutationResult,
};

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

// `FilesService`'s messages (ADR 0104). A request's `server_id`, `session_id` and
// `request_id` belong to its flat member, compat(0.3.3): a Call carries its own.

impl CallPayload for domain::PathRequest {
    type Wire = PathRequest;

    fn to_wire(&self) -> Result<PathRequest, String> {
        Ok(PathRequest {
            workspace_id: self.workspace_id.as_u64(),
            path: self.path.to_string(),
            ..Default::default()
        })
    }

    fn from_wire(m: PathRequest) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            path: relative_path(m.path)?,
        })
    }
}

impl CallPayload for domain::FileMutationRequest {
    type Wire = FileMutationRequest;

    fn to_wire(&self) -> Result<FileMutationRequest, String> {
        Ok(FileMutationRequest {
            workspace_id: self.workspace_id.as_u64(),
            mutation: Some(encode_mutation(&self.mutation)),
            ..Default::default()
        })
    }

    fn from_wire(m: FileMutationRequest) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            mutation: decode_mutation(member(m.mutation)?)?,
        })
    }
}

impl CallPayload for domain::BrowseDirectory {
    type Wire = super::BrowseDirectory;

    fn to_wire(&self) -> Result<super::BrowseDirectory, String> {
        Ok(super::BrowseDirectory {
            path: path_text(&self.path)?,
            ..Default::default()
        })
    }

    fn from_wire(m: super::BrowseDirectory) -> WireResult<Self> {
        Ok(Self {
            path: PathBuf::from(m.path),
        })
    }
}

impl CallPayload for domain::RefreshWorkspace {
    type Wire = RefreshWorkspace;

    fn to_wire(&self) -> Result<RefreshWorkspace, String> {
        Ok(RefreshWorkspace {
            workspace_id: self.workspace_id.as_u64(),
            ..Default::default()
        })
    }

    fn from_wire(m: RefreshWorkspace) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
        })
    }
}

impl CallPayload for DirectoryListing {
    type Wire = super::DirectoryListing;

    fn to_wire(&self) -> Result<super::DirectoryListing, String> {
        Ok(self.into())
    }

    fn from_wire(wire: super::DirectoryListing) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for FileContent {
    type Wire = super::FileContent;

    fn to_wire(&self) -> Result<super::FileContent, String> {
        Ok(self.into())
    }

    fn from_wire(wire: super::FileContent) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for domain::FileMutationDone {
    type Wire = FileMutationDone;

    fn to_wire(&self) -> Result<FileMutationDone, String> {
        Ok(FileMutationDone {
            version: self.version,
        })
    }

    fn from_wire(wire: FileMutationDone) -> WireResult<Self> {
        Ok(Self {
            version: wire.version,
        })
    }
}

impl CallPayload for BrowsedDirectory {
    type Wire = super::BrowsedDirectory;

    fn to_wire(&self) -> Result<super::BrowsedDirectory, String> {
        encode_browsed_directory(self)
    }

    fn from_wire(wire: super::BrowsedDirectory) -> WireResult<Self> {
        decode_browsed_directory(wire)
    }
}
