//! New Workspace's chooser, and the Clone Repository and New Directory forms it turns into
//! in place (ADR 0059).

use super::*;
use crate::widgets::chooser::{Chooser, ChooserRow, chooser_footer, render_chooser};
use crate::widgets::dialogs::field_error;
use crate::widgets::icons::CondrIconName;
use condr_core::protocol::{BrowseDirectory, FilesRequest};
use rust_i18n::t;
use std::borrow::Cow;
use std::collections::HashSet;

/// The ways a New Workspace starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NewWorkspaceWay {
    OpenProject,
    CloneRepository,
    NewDirectory,
}

impl NewWorkspaceWay {
    pub(super) const ALL: [Self; 3] =
        [Self::OpenProject, Self::CloneRepository, Self::NewDirectory];

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::OpenProject => "open-project",
            Self::CloneRepository => "clone-repository",
            Self::NewDirectory => "new-directory",
        }
    }

    pub(super) fn title(self) -> Cow<'static, str> {
        match self {
            Self::OpenProject => t!("new_workspace.way.open_project"),
            Self::CloneRepository => t!("new_workspace.way.clone_repository"),
            Self::NewDirectory => t!("new_workspace.way.new_directory"),
        }
    }

    /// The dialog's title once it shows this way's form.
    fn title_on(self, device: &str) -> Cow<'static, str> {
        match self {
            Self::OpenProject => t!("new_workspace.title.open_project", device = device),
            Self::CloneRepository => t!("new_workspace.title.clone_repository", device = device),
            Self::NewDirectory => t!("new_workspace.title.new_directory", device = device),
        }
    }

    fn description(self, device: &str) -> Cow<'static, str> {
        match self {
            Self::OpenProject => t!("new_workspace.description.open_project", device = device),
            Self::CloneRepository => {
                t!(
                    "new_workspace.description.clone_repository",
                    device = device
                )
            }
            Self::NewDirectory => t!("new_workspace.description.new_directory", device = device),
        }
    }

    pub(super) fn icon(self) -> Icon {
        match self {
            Self::OpenProject => Icon::new(IconName::FolderOpen),
            Self::CloneRepository => Icon::new(CondrIconName::GitBranch),
            Self::NewDirectory => Icon::new(CondrIconName::FolderPlus),
        }
    }
}

/// What the form asked the Server about its parent directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Lookup {
    /// The presented Workspace's Root Directory, whose parent the Server names.
    DefaultParent,
    /// The home directory, when no Root Directory gives a parent.
    Home,
    /// The chosen parent, for the names already in it.
    Names,
}

/// The open New Workspace dialog. The next one replaces it, so a closed one is harmless.
pub(super) struct NewWorkspaceDialog {
    key: ConnectionKey,
    device: String,
    pub(super) chooser: Chooser<NewWorkspaceWay>,
    url: Entity<InputState>,
    pub(super) name: Entity<InputState>,
    /// The name the URL last filled in; a field that differs is the person's own.
    derived_name: String,
    pub(super) parent: Option<PathBuf>,
    /// The directories already in `parent`, once the Server listed them.
    pub(super) taken: Option<HashSet<String>>,
    lookup: Option<(u64, Lookup)>,
    parent_error: Option<String>,
    url_error: Option<String>,
    name_error: Option<String>,
}

impl Condr {
    /// Opens the chooser on `key`'s Device, or straight into one of its forms.
    pub(super) fn open_new_workspace(
        &mut self,
        key: ConnectionKey,
        way: Option<NewWorkspaceWay>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if way == Some(NewWorkspaceWay::OpenProject) {
            return self.choose_workspace_directory_on(key, window, cx);
        }
        if !self.begin_new_workspace(key, way, window, cx) {
            return;
        }
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            open_new_workspace_dialog(owner.clone(), window, cx);
            let _ = owner.update(cx, |this, cx| this.focus_new_workspace(window, cx));
        });
    }

    /// The chooser, or `way`'s form, on `key`'s Device, its Server asked for the parent
    /// directory; says whether there is one. First-run setup draws the form in place (ADR
    /// 0105).
    pub(super) fn begin_new_workspace(
        &mut self,
        key: ConnectionKey,
        way: Option<NewWorkspaceWay>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(device) = self
            .connection(key)
            .map(|connection| connection.label.clone())
        else {
            return false;
        };
        // A Managed Worktree's parent would be its `<repo>.worktrees/`; its repository's
        // parent is where a person keeps repositories.
        let root = self
            .presented()
            .filter(|(presented, ..)| *presented == key)
            .and_then(|(_, session, workspace_id, _)| session.workspace(workspace_id))
            .map(|workspace| {
                workspace
                    .worktree()
                    .map_or(workspace.root_directory(), |association| {
                        association.parent_root_directory()
                    })
                    .to_path_buf()
            });
        let url = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://github.com/owner/repository.git")
        });
        let name = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&url, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.new_workspace_url_changed(window, cx);
            }
        })
        .detach();
        cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(dialog) = this.new_workspace.as_mut() {
                    dialog.name_error = None;
                }
                cx.notify();
            }
        })
        .detach();
        self.new_workspace = Some(NewWorkspaceDialog {
            key,
            device,
            chooser: Chooser::new(&NewWorkspaceWay::ALL, way, cx),
            url,
            name,
            derived_name: String::new(),
            parent: None,
            taken: None,
            lookup: None,
            parent_error: None,
            url_error: None,
            name_error: None,
        });
        match root {
            Some(root) => self.request_new_workspace_lookup(root, Lookup::DefaultParent),
            None => self.request_new_workspace_lookup(PathBuf::new(), Lookup::Home),
        }
        true
    }

    pub(super) fn focus_new_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.new_workspace.as_ref() else {
            return;
        };
        match dialog.chooser.form {
            None => dialog.chooser.focus.focus(window, cx),
            Some(NewWorkspaceWay::CloneRepository) => {
                dialog.url.update(cx, |input, cx| input.focus(window, cx))
            }
            Some(_) => dialog.name.update(cx, |input, cx| input.focus(window, cx)),
        }
    }

    /// The name follows the URL until the person writes one of their own.
    fn new_workspace_url_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.new_workspace.as_mut() else {
            return;
        };
        dialog.url_error = None;
        if dialog.name.read(cx).value() != dialog.derived_name {
            return cx.notify();
        }
        let url = dialog.url.read(cx).value().to_string();
        let derived = condr_core::clone_directory_name(&url).unwrap_or_default();
        dialog.derived_name = derived.clone();
        dialog
            .name
            .update(cx, |input, cx| input.set_value(derived, window, cx));
        cx.notify();
    }

    fn request_new_workspace_lookup(&mut self, path: PathBuf, lookup: Lookup) {
        let Some(key) = self.new_workspace.as_ref().map(|dialog| dialog.key) else {
            return;
        };
        let Some(connection) = self
            .connection_mut(key)
            .filter(|connection| connection.status == ConnectionStatus::Connected)
        else {
            return;
        };
        if let Some(request_id) = connection
            .outbox
            .call(FilesRequest::BrowseDirectory(BrowseDirectory { path }))
            && let Some(dialog) = self.new_workspace.as_mut()
        {
            dialog.lookup = Some((request_id, lookup));
        }
    }

    /// Takes the Server's answer to the form's own lookup, and says whether it was one.
    pub(super) fn apply_new_workspace_lookup(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: &Result<BrowsedDirectory, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self
            .new_workspace
            .as_mut()
            .filter(|dialog| dialog.key == key)
        else {
            return false;
        };
        let Some((_, lookup)) = dialog.lookup.take_if(|(id, _)| *id == request_id) else {
            return false;
        };
        let listed = |browsed: &BrowsedDirectory| {
            browsed
                .listing
                .entries
                .iter()
                .map(|entry| entry.name.clone())
                .collect::<HashSet<_>>()
        };
        match (lookup, result) {
            (Lookup::DefaultParent, Ok(browsed)) => match browsed.parent.clone() {
                Some(parent) => {
                    dialog.parent = Some(parent.clone());
                    self.request_new_workspace_lookup(parent, Lookup::Names);
                }
                // A root directory is its own parent.
                None => {
                    dialog.parent = Some(browsed.path.clone());
                    dialog.taken = Some(listed(browsed));
                }
            },
            (Lookup::DefaultParent, Err(_)) => {
                self.request_new_workspace_lookup(PathBuf::new(), Lookup::Home);
            }
            (Lookup::Home | Lookup::Names, Ok(browsed)) => {
                dialog.parent = Some(browsed.path.clone());
                dialog.taken = Some(listed(browsed));
                dialog.parent_error = None;
            }
            (Lookup::Home, Err(reason)) => dialog.parent_error = Some(reason.clone()),
            // The Server refuses a name it finds anyway.
            (Lookup::Names, Err(_)) => dialog.taken = Some(HashSet::new()),
        }
        cx.notify();
        true
    }

    fn change_new_workspace_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, device)) = self
            .new_workspace
            .as_ref()
            .map(|dialog| (dialog.key, dialog.device.clone()))
        else {
            return;
        };
        self.prompt_directory_on(
            key,
            t!("new_workspace.choose_parent", device = device).into_owned(),
            t!("new_workspace.choose"),
            move |this, parent, _, cx| {
                let Some(dialog) = this
                    .new_workspace
                    .as_mut()
                    .filter(|dialog| dialog.key == key)
                else {
                    return;
                };
                dialog.parent = Some(parent.clone());
                dialog.taken = None;
                dialog.parent_error = None;
                this.request_new_workspace_lookup(parent, Lookup::Names);
                cx.notify();
            },
            window,
            cx,
        );
    }

    /// Enter or the primary button: the chooser opens its highlighted way, a form sends
    /// its request. Returns whether the dialog closes.
    pub(super) fn confirm_new_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.new_workspace.as_mut() else {
            return true;
        };
        let key = dialog.key;
        let Some(way) = dialog.chooser.form else {
            let way = dialog.chooser.highlighted();
            if way == NewWorkspaceWay::OpenProject {
                self.new_workspace = None;
                self.choose_workspace_directory_on(key, window, cx);
                return true;
            }
            dialog.chooser.form = Some(way);
            self.focus_new_workspace(window, cx);
            cx.notify();
            return false;
        };
        let clone_url = (way == NewWorkspaceWay::CloneRepository)
            .then(|| {
                condr_core::validate_clone_url(&dialog.url.read(cx).value())
                    .map(str::to_owned)
                    .map_err(|reason| dialog.url_error = Some(reason))
            })
            .transpose();
        let name = dialog.name.read(cx).value().trim().to_owned();
        let named = condr_core::validate_directory_name(&name)
            .map_err(crate::widgets::dialogs::directory_name_error)
            .and_then(|()| match &dialog.taken {
                Some(taken) if taken.contains(&name) => {
                    Err(t!("new_workspace.name_taken").into_owned())
                }
                _ => Ok(()),
            });
        if let Err(reason) = &named {
            dialog.name_error = Some(reason.clone());
        }
        if dialog.parent.is_none() {
            dialog.parent_error = Some(t!("new_workspace.parent_missing").into_owned());
        }
        let (Ok(clone_url), Ok(()), Some(parent)) = (clone_url, named, dialog.parent.clone())
        else {
            cx.notify();
            return false;
        };
        self.new_workspace = None;
        self.send_new_workspace_layout(
            key,
            LayoutCommand::CreateWorkspaceDirectory {
                parent_directory: parent,
                directory_name: name,
                name: None,
                clone_url,
            },
            window,
            cx,
        );
        true
    }

    /// Esc: a form goes back to the chooser, which closes. Returns whether it closes.
    fn cancel_new_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.new_workspace.as_mut() else {
            return true;
        };
        if !dialog.chooser.back() {
            self.focus_new_workspace(window, cx);
            cx.notify();
            return false;
        }
        self.new_workspace = None;
        true
    }
}

fn open_new_workspace_dialog(owner: WeakEntity<Condr>, window: &mut Window, cx: &mut App) {
    window.open_modal(cx, move |dialog, _, cx| {
        let Some(condr) = owner.upgrade() else {
            return dialog;
        };
        let Some(state) = condr.read(cx).new_workspace.as_ref() else {
            return dialog;
        };
        let title = match state.chooser.form {
            None => t!("new_workspace.title.chooser", device = state.device),
            Some(way) => way.title_on(&state.device),
        };
        let footer = match state.chooser.form {
            None => chooser_footer(cx).into_any_element(),
            Some(way) => form_footer(way).takes_enter().into_any_element(),
        };
        let (content, ok, cancel, close) =
            (owner.clone(), owner.clone(), owner.clone(), owner.clone());
        dialog
            .title(title)
            .content(move |body, _, cx| {
                body.children(
                    content
                        .upgrade()
                        .and_then(|condr| render_new_workspace(&content, &condr, cx)),
                )
            })
            .footer(footer)
            .on_ok(move |_, window, cx| {
                ok.update(cx, |this, cx| this.confirm_new_workspace(window, cx))
                    .unwrap_or(true)
            })
            .on_cancel(move |_, window, cx| {
                cancel
                    .update(cx, |this, cx| this.cancel_new_workspace(window, cx))
                    .unwrap_or(true)
            })
            .on_close(move |_, _, cx| {
                let _ = close.update(cx, |this, _| this.new_workspace = None);
            })
    });
}

fn form_footer(way: NewWorkspaceWay) -> DialogFooter {
    DialogFooter::new()
        .child(
            Button::new("dialog-cancel")
                .debug_selector(|| "dialog-cancel".into())
                .label(t!("dialogs.back"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)),
        )
        .child(
            Button::new("dialog-primary-action")
                .debug_selector(|| "dialog-primary-action".into())
                .primary()
                .label(match way {
                    NewWorkspaceWay::CloneRepository => t!("new_workspace.clone"),
                    _ => t!("new_workspace.create"),
                })
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
                }),
        )
}

fn render_new_workspace(
    owner: &WeakEntity<Condr>,
    condr: &Entity<Condr>,
    cx: &App,
) -> Option<AnyElement> {
    let state = condr.read(cx).new_workspace.as_ref()?;
    Some(match state.chooser.form {
        None => render_chooser(
            "new-workspace-chooser",
            owner,
            |this| Some(&mut this.new_workspace.as_mut()?.chooser),
            &state.chooser,
            NewWorkspaceWay::ALL
                .iter()
                .map(|way| ChooserRow {
                    id: format!("new-workspace-{}", way.id()),
                    icon: way.icon(),
                    title: way.title().into(),
                    description: way.description(&state.device).into(),
                })
                .collect(),
            cx,
        ),
        Some(way) => render_form(owner, state, way, cx),
    })
}

pub(super) fn render_form(
    owner: &WeakEntity<Condr>,
    state: &NewWorkspaceDialog,
    way: NewWorkspaceWay,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let label = |text: Cow<'static, str>| div().text_sm().child(text);
    let name = state.name.read(cx).value().trim().to_owned();
    let name_error = state.name_error.clone().or_else(|| {
        state
            .taken
            .as_ref()
            .filter(|taken| taken.contains(&name))
            .map(|_| t!("new_workspace.name_taken").into_owned())
    });
    let parent = match (&state.parent, &state.parent_error) {
        (Some(parent), _) => parent.display().to_string(),
        (None, Some(_)) => String::new(),
        (None, None) => t!("new_workspace.looking_up").into_owned(),
    };
    let change = owner.clone();
    v_flex()
        .gap_3()
        .when(way == NewWorkspaceWay::CloneRepository, |form| {
            form.child(
                v_flex()
                    .gap_1()
                    .child(label(t!("new_workspace.repository_url")))
                    .child(
                        div()
                            .debug_selector(|| "new-workspace-url".into())
                            .child(Input::new(&state.url).w_full()),
                    )
                    .children(field_error(state.url_error.clone(), cx)),
            )
        })
        .child(
            v_flex()
                .gap_1()
                .child(label(t!("new_workspace.location")))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .debug_selector(|| "new-workspace-parent".into())
                                .min_w_0()
                                .flex_1()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                // A path's last directories say the most.
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_start()
                                .child(parent),
                        )
                        .child(
                            Button::new("new-workspace-change-parent")
                                .debug_selector(|| "new-workspace-change-parent".into())
                                .small()
                                .label(t!("new_workspace.change"))
                                .on_click(move |_, window, cx| {
                                    let _ = change.update(cx, |this, cx| {
                                        this.change_new_workspace_parent(window, cx)
                                    });
                                }),
                        ),
                )
                .children(field_error(state.parent_error.clone(), cx)),
        )
        .child(
            v_flex()
                .gap_1()
                .child(label(t!("new_workspace.name")))
                .child(
                    div()
                        .debug_selector(|| "new-workspace-name".into())
                        .child(Input::new(&state.name).w_full()),
                )
                .children(field_error(name_error, cx)),
        )
        .into_any_element()
}
