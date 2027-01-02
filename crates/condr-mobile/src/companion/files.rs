//! What a message names beside its text, in a Chat and in a group chat alike: the Workspace's
//! files, the phone's own and images (ADR 0115, ADR 0120).

use super::*;
use crate::{ChatFile, ChatImage, ChatPart};
use condr_core::absolute_path;
use condr_core::chat::MAX_CHAT_IMAGE_BYTES;
use condr_core::protocol::{ChatFileQuery, ChatRequest};

impl Shared {
    pub(super) fn search_files(
        &self,
        address: &str,
        pane: PaneId,
        query: String,
    ) -> Result<Vec<ChatFile>, MobileError> {
        let query = ChatFileQuery { pane, query };
        let found = ask!(self, address, ChatRequest::SearchChatFiles(query))?;
        Ok(found
            .into_iter()
            .map(|file| ChatFile {
                path: file.path.to_string(),
                folder: file.folder,
            })
            .collect())
    }

    pub(super) fn upload_image(
        &self,
        address: &str,
        pane: PaneId,
        image: Vec<u8>,
        mime: String,
        name: Option<String>,
    ) -> Result<ChatPart, MobileError> {
        if image.len() > MAX_CHAT_IMAGE_BYTES {
            return Err(MobileError::Invalid("The image is over 16 MiB.".into()));
        }
        let id = uuid::Uuid::now_v7().to_string();
        let link = self.stream_link(address)?;
        condr_client::upload_chat_image(link.opener()?, pane, id.clone(), &image)?;
        Ok(ChatPart::Image {
            image: ChatImage {
                id,
                mime,
                name,
                bytes: image.len() as u64,
            },
        })
    }

    pub(super) fn upload_file(
        &self,
        address: &str,
        pane: PaneId,
        path: &str,
    ) -> Result<ChatPart, MobileError> {
        let place = {
            let state = self.lock();
            let session = state
                .devices
                .get(address)
                .and_then(|device| device.model.session());
            session.and_then(|session| {
                let workspace = session.workspace_for_pane(pane)?;
                Some((workspace.id(), workspace.root_directory().to_path_buf()))
            })
        };
        let Some((workspace, root)) = place else {
            return Err(MobileError::Connection("Not connected.".into()));
        };
        let link = self.stream_link(address)?;
        let dropped = condr_client::drop_file(
            link.opener()?,
            path.as_ref(),
            workspace,
            &condr_client::TransferCancel::default(),
            |_, _| {},
        )?;
        Ok(ChatPart::File {
            path: absolute_path(&root, &dropped)
                .to_string_lossy()
                .into_owned(),
        })
    }

    pub(super) fn image(
        &self,
        address: &str,
        pane: PaneId,
        id: String,
    ) -> Result<Vec<u8>, MobileError> {
        let link = self.stream_link(address)?;
        Ok(condr_client::fetch_chat_image(link.opener()?, pane, id)?)
    }
}
