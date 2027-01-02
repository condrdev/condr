//! What a message is written in, and has images to show (ADR 0120): a Chat's view and a group
//! chat's. What the two do alike is in the traits over it, beside what a Chat does alone: the
//! text and its pieces in `composer`, the list over it in `completion`, the images in `images`.

use super::completion::Person;
use super::composer::Composer;
use super::images::ChatImages;
use crate::app::{Condr, ConnectionKey};
use condr_core::chat::ChatCommand;
use condr_core::protocol::ChatRequest;
use condr_core::{PaneId, WorkspaceId};
use gpui_kit::*;
use relative_path::RelativePathBuf;
use std::path::Path;

pub(super) trait Host: Sized + 'static {
    fn owner(&self) -> &WeakEntity<Condr>;
    fn key(&self) -> ConnectionKey;
    fn pane(&self) -> PaneId;
    fn workspace(&self) -> WorkspaceId;
    /// The Workspace's directory, which is where a file dropped here ends up under.
    fn root(&self) -> &Path;
    fn composer(&self) -> &Composer;
    fn composer_mut(&mut self) -> &mut Composer;
    fn images(&self) -> &ChatImages;
    fn images_mut(&mut self) -> &mut ChatImages;
    /// Focus Chat gives its composer the keyboard.
    fn led_to(&self) -> bool;

    /// Sends what is written, with `other` the way Enter does not.
    fn submit(&mut self, other: bool, window: &mut Window, cx: &mut Context<Self>);

    /// What `/` lists, if it lists anything here.
    fn commands(&self) -> Vec<ChatCommand> {
        Vec::new()
    }

    /// Puts the command `name` before `rest`, which is what else is written.
    fn take_command(&mut self, _: String, _: String, _: &mut Window, _: &mut Context<Self>) {}

    /// Whom `@` can name here, before the files.
    fn people(&self, _query: &str) -> Vec<Person> {
        Vec::new()
    }

    /// Follows a link of Condr's own in a text; whether it is one.
    fn follow_link(&mut self, _url: &str, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }

    /// Sends a request that a click or a key asked for.
    fn ask(&self, request: ChatRequest, cx: &mut App) -> bool {
        let key = self.key();
        self.owner()
            .update(cx, |app, _| app.ask_chat(key, request))
            .unwrap_or(false)
    }

    /// Shows a file of the Workspace in its Preview Pane.
    fn show_file(&mut self, path: RelativePathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (key, workspace) = (self.key(), self.workspace());
        let _ = self.owner().update(cx, |app, cx| {
            app.show_file_on(key, workspace, path, window, cx)
        });
    }
}
