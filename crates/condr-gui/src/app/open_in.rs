//! "Open in": the title bar's split button that opens the presented Workspace's root in
//! an editor or the system file manager.
//!
//! Detection and launching happen in the GUI process, on the GUI's machine, so the
//! button only works against a local Server: a remote Server's root is a path on another
//! machine. Built-in presets are probed at startup; `[[client.editors]]` entries are
//! taken as written; the file manager is always last and always present, the system's or
//! the one `[client.file_manager]` names (ADR 0110).

use super::*;
use crate::widgets::icons::CondrIconName;
use gpui_kit::component::Side;
use gpui_kit::component::button::DropdownButton;
use rust_i18n::t;
use serde::Deserialize;
use std::borrow::Cow;
use std::ffi::OsString;
use std::io;
use std::path::Path;

/// Which mark the button and menu draw for a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OpenTargetIcon {
    Zed,
    VsCode,
    Cursor,
    IntellijIdea,
    /// A `[[client.editors]]` entry: Condr knows nothing about its mark.
    Custom,
    FileManager,
}

impl OpenTargetIcon {
    pub(super) fn icon(self) -> Icon {
        match self {
            Self::Zed => Icon::new(CondrIconName::Zed),
            Self::VsCode => Icon::new(CondrIconName::VsCode),
            Self::Cursor => Icon::new(CondrIconName::Agent(AgentKind::Cursor)),
            Self::IntellijIdea => Icon::new(CondrIconName::IntellijIdea),
            Self::Custom => Icon::new(IconName::ExternalLink),
            Self::FileManager => Icon::new(IconName::Folder),
        }
    }
}

/// Something a Workspace root can be opened in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OpenTarget {
    /// The key saved in `config.toml`: a preset's id, `files`, or a custom entry's name.
    pub(super) id: String,
    name: SharedString,
    pub(super) icon: OpenTargetIcon,
    pub(super) command: OpenCommand,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OpenCommand {
    /// A preset's program and the arguments before the path, which is always the last.
    Program(PathBuf, Vec<OsString>),
    /// A person's command line, parsed at each launch.
    Line(String),
    FileManager(FileManager),
}

impl OpenTarget {
    pub(super) fn new(
        id: impl Into<String>,
        name: impl Into<SharedString>,
        icon: OpenTargetIcon,
        command: OpenCommand,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            icon,
            command,
        }
    }

    pub(super) fn label(&self) -> SharedString {
        match &self.command {
            OpenCommand::FileManager(files) if !files.open.is_empty() => {
                t!("open_in.file_manager").into()
            }
            _ => self.name.clone(),
        }
    }
}

pub(super) const FILE_MANAGER_ID: &str = "files";

/// One `[[client.editors]]` entry, taken as written and never probed.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(super) struct CustomEditor {
    pub name: String,
    /// A command line; the path takes the place of `{path}`, or goes last.
    #[serde(deserialize_with = "command_line")]
    pub command: String,
}

/// compat(0.3.5): `command` was an array, the program and its arguments, up to 0.3.5
/// (ADR 0110). Delete this and `condr_core::join_command` once 0.3.5 no longer updates in
/// place.
fn command_line<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Command {
        Line(String),
        Words(Vec<String>),
    }
    Ok(match Command::deserialize(deserializer)? {
        Command::Line(line) => line,
        Command::Words(words) => condr_core::join_command(&words),
    })
}

impl CustomEditor {
    fn target(&self) -> Option<OpenTarget> {
        let (name, command) = (self.name.trim(), self.command.trim());
        if name.is_empty() || command.is_empty() {
            return None;
        }
        Some(OpenTarget::new(
            name,
            name.to_owned(),
            OpenTargetIcon::Custom,
            OpenCommand::Line(command.to_owned()),
        ))
    }
}

/// `[client.file_manager]`: the person's own commands for showing a folder, and an entry
/// selected in its folder; an empty one leaves that to the system (ADR 0110).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FileManager {
    pub(super) open: String,
    pub(super) reveal: String,
}

impl FileManager {
    /// Shows the contents of `directory`.
    pub(super) fn open(&self, directory: &Path) -> io::Result<()> {
        require(directory)?;
        let directory = native(directory);
        if self.open.is_empty() {
            system_open(&directory)
        } else {
            spawn(line_command(&self.open, &directory)?)
        }
    }

    /// Shows `path`, a file or a directory, selected in its folder (ADR 0045). A dangling
    /// link cannot be selected, nor anything by a command that only opens folders, so its
    /// folder opens instead.
    pub(super) fn reveal(&self, path: &Path) -> io::Result<()> {
        let dangling = !path.exists();
        if dangling {
            std::fs::symlink_metadata(path)?;
        }
        if dangling || (self.reveal.is_empty() && !self.open.is_empty()) {
            return self.open(path.parent().unwrap_or(path));
        }
        let path = native(path);
        if self.reveal.is_empty() {
            system_reveal(&path)
        } else {
            spawn(line_command(&self.reveal, &path)?)
        }
    }

    /// "Open in Finder" and its counterparts.
    pub(super) fn open_label(&self) -> Cow<'static, str> {
        if !self.open.is_empty() {
            t!("sidebar.workspace_menu.open_in_file_manager.other")
        } else if cfg!(target_os = "macos") {
            t!("sidebar.workspace_menu.open_in_file_manager.macos")
        } else if cfg!(windows) {
            t!("sidebar.workspace_menu.open_in_file_manager.windows")
        } else {
            t!("sidebar.workspace_menu.open_in_file_manager.other")
        }
    }

    /// "Reveal in Finder" and its counterparts; Linux opens the folder without selecting.
    pub(super) fn reveal_label(&self) -> Cow<'static, str> {
        if *self != Self::default() {
            t!("files.menu.reveal.custom")
        } else if cfg!(target_os = "macos") {
            t!("files.menu.reveal.macos")
        } else if cfg!(windows) {
            t!("files.menu.reveal.windows")
        } else {
            t!("files.menu.reveal.linux")
        }
    }
}

/// The platform whose install layout is probed; a parameter so every layout is testable
/// on the Linux CI box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Where a machine keeps programs: the roots the presets are probed under.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct InstallRoots {
    pub(super) platform: Option<Platform>,
    /// `PATH`, split.
    pub(super) path: Vec<PathBuf>,
    pub(super) home: Option<PathBuf>,
    /// Windows `%LOCALAPPDATA%`.
    pub(super) local_app_data: Option<PathBuf>,
    /// Windows `%ProgramFiles%`.
    pub(super) program_files: Option<PathBuf>,
    /// macOS `/Applications` and `~/Applications`.
    pub(super) applications: Vec<PathBuf>,
}

impl InstallRoots {
    pub(super) fn from_environment() -> Self {
        let home = std::env::home_dir();
        let applications = if cfg!(target_os = "macos") {
            let mut applications = vec![PathBuf::from("/Applications")];
            applications.extend(home.as_ref().map(|home| home.join("Applications")));
            applications
        } else {
            Vec::new()
        };
        Self {
            platform: Some(Platform::current()),
            path: std::env::var_os("PATH")
                .map(|path| std::env::split_paths(&path).collect())
                .unwrap_or_default(),
            local_app_data: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            program_files: std::env::var_os("ProgramFiles").map(PathBuf::from),
            applications,
            home,
        }
    }

    fn platform(&self) -> Platform {
        self.platform.unwrap_or(Platform::current())
    }

    /// The first `PATH` entry holding one of `names` as a file.
    fn on_path(&self, names: &[&str]) -> Option<PathBuf> {
        self.path
            .iter()
            .flat_map(|directory| names.iter().map(move |name| directory.join(name)))
            .find(|candidate| candidate.is_file())
    }

    fn first_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
        candidates.into_iter().find(|candidate| candidate.is_file())
    }

    /// `<root>/<prefix>*/<tail>` for the best-sorting matching directory: JetBrains
    /// installs carry their version in the directory name.
    fn versioned(root: Option<&Path>, prefix: &str, tail: &str) -> Option<PathBuf> {
        let mut matches = std::fs::read_dir(root?)
            .ok()?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name();
                name.to_str()?.starts_with(prefix).then(|| entry.path())
            })
            .collect::<Vec<_>>();
        // The Ultimate edition sorts before "IntelliJ IDEA Community Edition …", and the
        // newest version of either sorts last within its edition; prefer the edition.
        matches.sort();
        let ultimate = matches
            .iter()
            .rfind(|path| !path.to_string_lossy().contains("Community"));
        ultimate
            .or(matches.last())
            .map(|path| path.join(tail))
            .filter(|path| path.is_file())
    }

    fn mac_application(&self, name: &str) -> bool {
        self.applications
            .iter()
            .any(|root| root.join(format!("{name}.app")).is_dir())
    }
}

fn target(
    id: &str,
    label: &str,
    icon: OpenTargetIcon,
    program: PathBuf,
    args: &[&str],
) -> OpenTarget {
    let args = args.iter().map(OsString::from).collect();
    OpenTarget::new(
        id,
        label.to_owned(),
        icon,
        OpenCommand::Program(program, args),
    )
}

/// `open -na <app> --args`: a new instance that takes the directory as an argument.
/// A plain `open -a` hands a running JetBrains IDE an open-document event, which reopens
/// its last project instead; Cursor routes bare directories to its last window.
fn mac_open(id: &str, label: &str, icon: OpenTargetIcon, app: &str, args: &[&str]) -> OpenTarget {
    let mut open_args = vec!["-n", "-a", app, "--args"];
    open_args.extend_from_slice(args);
    target(id, label, icon, PathBuf::from("/usr/bin/open"), &open_args)
}

fn detect_zed(roots: &InstallRoots) -> Option<OpenTarget> {
    const ID: &str = "zed";
    const LABEL: &str = "Zed";
    let program = match roots.platform() {
        Platform::Windows => InstallRoots::first_file(
            roots
                .local_app_data
                .iter()
                .map(|root| root.join("Programs").join("Zed").join("Zed.exe")),
        )
        .or_else(|| roots.on_path(&["Zed.exe", "zed.exe"])),
        Platform::MacOs => match roots.on_path(&["zed"]) {
            Some(cli) => Some(cli),
            None if roots.mac_application("Zed") => {
                return Some(mac_open(ID, LABEL, OpenTargetIcon::Zed, "Zed", &[]));
            }
            None => None,
        },
        Platform::Linux => roots.on_path(&["zed", "zeditor", "zedit"]),
    }?;
    Some(target(ID, LABEL, OpenTargetIcon::Zed, program, &[]))
}

fn detect_vscode(roots: &InstallRoots) -> Option<OpenTarget> {
    const ID: &str = "vscode";
    const LABEL: &str = "VS Code";
    let program = match roots.platform() {
        // The .exe rather than bin\code.cmd: no console-window flash, no cmd.exe quoting.
        Platform::Windows => InstallRoots::first_file(
            roots
                .local_app_data
                .iter()
                .map(|root| root.join("Programs"))
                .chain(roots.program_files.iter().cloned())
                .map(|root| root.join("Microsoft VS Code").join("Code.exe")),
        )
        .or_else(|| roots.on_path(&["Code.exe", "code.cmd"])),
        Platform::MacOs => match roots.on_path(&["code"]) {
            Some(cli) => Some(cli),
            None if roots.mac_application("Visual Studio Code") => {
                return Some(mac_open(
                    ID,
                    LABEL,
                    OpenTargetIcon::VsCode,
                    "Visual Studio Code",
                    &[],
                ));
            }
            None => None,
        },
        Platform::Linux => roots.on_path(&["code"]),
    }?;
    Some(target(ID, LABEL, OpenTargetIcon::VsCode, program, &[]))
}

fn detect_cursor(roots: &InstallRoots) -> Option<OpenTarget> {
    const ID: &str = "cursor";
    const LABEL: &str = "Cursor";
    const NEW_WINDOW: &[&str] = &["--new-window"];
    let program = match roots.platform() {
        Platform::Windows => InstallRoots::first_file(
            roots
                .local_app_data
                .iter()
                .map(|root| root.join("Programs").join("cursor").join("Cursor.exe"))
                .chain(
                    roots
                        .program_files
                        .iter()
                        .map(|root| root.join("Cursor").join("Cursor.exe")),
                ),
        )
        .or_else(|| roots.on_path(&["Cursor.exe", "cursor.cmd"])),
        Platform::MacOs => match roots.on_path(&["cursor"]) {
            Some(cli) => Some(cli),
            None if roots.mac_application("Cursor") => {
                return Some(mac_open(
                    ID,
                    LABEL,
                    OpenTargetIcon::Cursor,
                    "Cursor",
                    NEW_WINDOW,
                ));
            }
            None => None,
        },
        Platform::Linux => roots.on_path(&["cursor"]),
    }?;
    Some(target(
        ID,
        LABEL,
        OpenTargetIcon::Cursor,
        program,
        NEW_WINDOW,
    ))
}

fn detect_idea(roots: &InstallRoots) -> Option<OpenTarget> {
    const ID: &str = "idea";
    const LABEL: &str = "IntelliJ IDEA";
    let program = match roots.platform() {
        Platform::Windows => {
            const EXE: &str = "bin/idea64.exe";
            // A Program Files install, a Toolbox 2 install, then the Toolbox launcher
            // script; the latter is a .cmd, which std runs through cmd.exe for us.
            let jetbrains = roots
                .program_files
                .as_ref()
                .map(|root| root.join("JetBrains"));
            let programs = roots
                .local_app_data
                .as_ref()
                .map(|root| root.join("Programs"));
            InstallRoots::versioned(jetbrains.as_deref(), LABEL, EXE)
                .or_else(|| InstallRoots::versioned(programs.as_deref(), LABEL, EXE))
                .or_else(|| {
                    InstallRoots::first_file(roots.local_app_data.iter().map(|root| {
                        root.join("JetBrains")
                            .join("Toolbox")
                            .join("scripts")
                            .join("idea.cmd")
                    }))
                })
                .or_else(|| roots.on_path(&["idea64.exe", "idea.cmd"]))
        }
        Platform::MacOs => {
            let toolbox = roots.home.iter().map(|home| {
                home.join("Library")
                    .join("Application Support")
                    .join("JetBrains")
                    .join("Toolbox")
                    .join("scripts")
                    .join("idea")
            });
            match InstallRoots::first_file(toolbox).or_else(|| roots.on_path(&["idea"])) {
                Some(cli) => Some(cli),
                None => {
                    let app = ["IntelliJ IDEA", "IntelliJ IDEA CE"]
                        .into_iter()
                        .find(|app| roots.mac_application(app))?;
                    return Some(mac_open(ID, LABEL, OpenTargetIcon::IntellijIdea, app, &[]));
                }
            }
        }
        Platform::Linux => {
            let toolbox = roots.home.iter().map(|home| {
                home.join(".local")
                    .join("share")
                    .join("JetBrains")
                    .join("Toolbox")
                    .join("scripts")
                    .join("idea")
            });
            InstallRoots::first_file(toolbox).or_else(|| {
                roots.on_path(&["idea", "intellij-idea-ultimate", "intellij-idea-community"])
            })
        }
    }?;
    Some(target(
        ID,
        LABEL,
        OpenTargetIcon::IntellijIdea,
        program,
        &[],
    ))
}

/// The file manager's entry, always offered: every platform has one.
fn file_manager(platform: Platform, files: &FileManager) -> OpenTarget {
    let name = match platform {
        Platform::Windows => "Explorer",
        Platform::MacOs => "Finder",
        Platform::Linux => "Files",
    };
    OpenTarget::new(
        FILE_MANAGER_ID,
        name,
        OpenTargetIcon::FileManager,
        OpenCommand::FileManager(files.clone()),
    )
}

/// Everything the menu offers, in menu order: detected presets, custom entries, the
/// file manager. A custom entry named like a preset replaces the preset.
pub(super) fn available_targets(
    roots: &InstallRoots,
    custom: &[CustomEditor],
    files: &FileManager,
) -> Vec<OpenTarget> {
    let custom = custom
        .iter()
        .filter_map(CustomEditor::target)
        .collect::<Vec<_>>();
    let mut targets = [detect_zed, detect_vscode, detect_cursor, detect_idea]
        .into_iter()
        .filter_map(|detect| detect(roots))
        .filter(|preset| !custom.iter().any(|entry| entry.id == preset.id))
        .collect::<Vec<_>>();
    targets.extend(custom);
    targets.push(file_manager(roots.platform(), files));
    targets
}

/// Starts the target on `path`, a directory or a file, and returns once it has been
/// spawned.
pub(super) fn launch(target: &OpenTarget, path: &Path) -> io::Result<()> {
    require(path)?;
    match &target.command {
        OpenCommand::Program(program, args) => {
            let mut command = std::process::Command::new(program);
            command.args(args).arg(path);
            spawn(command)
        }
        OpenCommand::Line(line) => spawn(line_command(line, path)?),
        OpenCommand::FileManager(files) if path.is_dir() => files.open(path),
        // Every file manager opens a file it is handed in that file's default program.
        OpenCommand::FileManager(files) => files.reveal(path),
    }
}

fn require(path: &Path) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        t!("open_in.path_missing", path = path.display()).into_owned(),
    ))
}

/// `path` with the platform's own separators: handed a `/`, Explorer shows its home page.
fn native(path: &Path) -> PathBuf {
    path.components().collect()
}

/// Why `line` cannot start, in the interface's language.
pub(super) fn command_refusal(line: &str) -> Option<String> {
    condr_core::parse_command(line).err().map(refusal)
}

fn refusal(error: condr_core::ShellError) -> String {
    match error {
        condr_core::ShellError::UnclosedQuote => t!("settings.text_field.unclosed_quote"),
        condr_core::ShellError::NotFound(program) => {
            t!("settings.text_field.program_not_found", program = program)
        }
    }
    .into_owned()
}

const PATH_PLACEHOLDER: &str = "{path}";

/// The program and arguments of a person's command line, `path` in place of each `{path}`
/// or, without one, after them.
fn line_command(line: &str, path: &Path) -> io::Result<std::process::Command> {
    let (program, args) = condr_core::parse_command(line)
        .map_err(|error| io::Error::new(io::ErrorKind::NotFound, refusal(error)))?;
    let mut command = std::process::Command::new(program);
    let mut placed = false;
    for word in &args {
        if word.contains(PATH_PLACEHOLDER) {
            placed = true;
            place_path(&mut command, word, path);
        } else {
            command.arg(word);
        }
    }
    if !placed {
        command.arg(path);
    }
    Ok(command)
}

/// `word` as one argument with `path` in place of `{path}`.
fn place_path(command: &mut std::process::Command, word: &str, path: &Path) {
    let filled = |path: &std::ffi::OsStr| {
        let mut filled = OsString::new();
        for (index, part) in word.split(PATH_PLACEHOLDER).enumerate() {
            if index > 0 {
                filled.push(path);
            }
            filled.push(part);
        }
        filled
    };
    // A program that parses its own command line, as Explorer does, wants `/select,"C:\a b"`:
    // std would quote the switch along with the path. A batch file stays with std, which
    // escapes a folder named `%CMDCMDLINE%&calc` for cmd.exe.
    #[cfg(windows)]
    if word != PATH_PLACEHOLDER && !word.contains(char::is_whitespace) && !is_batch(command) {
        use std::os::windows::process::CommandExt as _;
        // A path that ends in a backslash ends in two before the quote.
        let mut quoted = OsString::from("\"");
        quoted.push(path);
        quoted.push(if path.as_os_str().as_encoded_bytes().ends_with(b"\\") {
            "\\\""
        } else {
            "\""
        });
        command.raw_arg(filled(&quoted));
        return;
    }
    command.arg(filled(path.as_os_str()));
}

#[cfg(windows)]
fn is_batch(command: &std::process::Command) -> bool {
    let extension = Path::new(command.get_program()).extension();
    extension.is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    })
}

/// Shows `directory` in the system's file manager.
fn system_open(directory: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return condr_host::desktop_shell::open_folder(directory);
    #[cfg(not(windows))]
    spawn(system_command(directory, false))
}

/// Shows `path` selected in its folder in the system's file manager.
fn system_reveal(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return condr_host::desktop_shell::select_item(path);
    #[cfg(not(windows))]
    spawn(system_command(path, true))
}

#[cfg(target_os = "macos")]
fn system_command(path: &Path, select: bool) -> std::process::Command {
    let mut command = std::process::Command::new("/usr/bin/open");
    if select {
        command.arg("-R");
    }
    command.arg(path);
    command
}

// ponytail: no portable "select" on Linux, so the folder opens; the FileManager1
// D-Bus ShowItems call selects the file where a file manager implements it.
#[cfg(not(any(windows, target_os = "macos")))]
fn system_command(path: &Path, select: bool) -> std::process::Command {
    let folder = path.parent().filter(|_| select).unwrap_or(path);
    let mut command = std::process::Command::new("xdg-open");
    command.arg(folder);
    command
}

/// Starts `command`. The child is reaped on a helper thread so a CLI that exits at once
/// leaves no zombie behind.
fn spawn(mut command: std::process::Command) -> io::Result<()> {
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // A .cmd launcher would otherwise flash a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The key a Workspace's editor choice is saved under: the repository, so every worktree
/// of it shares one choice.
/// How long a successful launch keeps the button spinning. Spawning returns in
/// milliseconds while the editor's window takes seconds to appear, and nothing tells us
/// when it does; the floor is what makes the click visibly land.
// ponytail: fixed floor; watch the child's first window if editors ever report it.
const OPEN_IN_FEEDBACK: Duration = Duration::from_millis(1500);

pub(super) fn project_root(workspace: &condr_core::Workspace) -> &Path {
    workspace
        .worktree()
        .map_or(workspace.root_directory(), |worktree| {
            worktree.parent_root_directory()
        })
}

impl Condr {
    /// Probes the presets off the GUI thread; until it reports, the button is not shown.
    /// Again once Settings changed what it offers.
    pub(super) fn scan_open_targets(&mut self, cx: &mut Context<Self>) {
        let custom = self.custom_editors.clone();
        let files = self.file_manager.clone();
        self._open_targets_scan = Some(cx.spawn(async move |this, cx| {
            let targets = cx
                .background_spawn(async move {
                    available_targets(&InstallRoots::from_environment(), &custom, &files)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.open_targets = Some(targets);
                cx.notify();
            });
        }));
    }

    /// Adds an editor, or puts it in place of the one named `previous`; the projects that
    /// open in that one keep it under its new name.
    pub(super) fn put_editor(
        &mut self,
        previous: Option<String>,
        editor: CustomEditor,
        cx: &mut Context<Self>,
    ) {
        if let Some(previous) = previous.as_ref().filter(|name| **name != editor.name) {
            let choices = self.workspace_editors.values_mut();
            for choice in choices.chain(&mut self.default_editor) {
                if choice == previous {
                    choice.clone_from(&editor.name);
                }
            }
            self.save_open_in_choices(cx);
        }
        self.edit_editors(
            move |editors| {
                let replaced = previous.as_deref().and_then(|previous| {
                    editors
                        .iter_mut()
                        .find(|editor| editor.name.trim() == previous)
                });
                match replaced {
                    Some(replaced) => *replaced = editor.clone(),
                    None => editors.push(editor.clone()),
                }
            },
            cx,
        );
    }

    pub(super) fn remove_editor(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit_editors(
            move |editors| editors.retain(|editor| editor.name.trim() != name),
            cx,
        );
    }

    /// Changes the list here and in `config.toml`, where it may have been edited by hand
    /// since the GUI read it.
    fn edit_editors(
        &mut self,
        edit: impl Fn(&mut Vec<CustomEditor>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        edit(&mut self.custom_editors);
        self.save_editors(edit, cx);
        self.scan_open_targets(cx);
        cx.notify();
    }

    pub(super) fn set_file_manager(&mut self, files: FileManager, cx: &mut Context<Self>) {
        if self.file_manager == files {
            return;
        }
        self.file_manager = files;
        self.save_file_manager(cx);
        self.scan_open_targets(cx);
        cx.notify();
    }

    /// This project's choice, else the last editor used anywhere, else the first target;
    /// a saved choice whose program is gone falls through rather than being rewritten.
    pub(super) fn open_target_for(&self, project_root: &Path) -> Option<&OpenTarget> {
        let targets = self.open_targets.as_deref()?;
        let find = |id: &str| targets.iter().find(|target| target.id == id);
        self.workspace_editors
            .get(project_root)
            .and_then(|id| find(id))
            .or_else(|| self.default_editor.as_deref().and_then(find))
            .or_else(|| targets.first())
    }

    /// The title bar's "Open in" control for the presented Workspace, or nothing while the
    /// scan is still running.
    pub(super) fn render_open_in(
        &self,
        connection: &ServerConnection,
        workspace: &condr_core::Workspace,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let targets = self.open_targets.as_deref()?;
        let current = self.open_target_for(project_root(workspace))?;
        let is_local = connection.endpoint.as_local_path().is_some();
        let key = connection.key;
        let workspace_id = workspace.id();
        let tooltip: SharedString = if is_local {
            t!("open_in.open_in", editor = current.label()).into()
        } else {
            t!("open_in.needs_local").into()
        };
        let primary_owner = cx.weak_entity();
        let current_id = current.id.clone();
        let opening = self.opening_workspace == Some((key, workspace_id));
        let primary = Button::new("open-in")
            .debug_selector(|| "open-in".into())
            // The default variant: the border is what tells the split control apart
            // from the Tabs beside it.
            .small()
            .icon(current.icon.icon())
            .tooltip(tooltip.clone())
            .accessibility_label(tooltip)
            .disabled(!is_local)
            .loading(opening)
            .on_click(move |_, _, cx| {
                let _ = primary_owner.update(cx, |this, cx| {
                    this.open_workspace_in(key, workspace_id, current_id.clone(), cx)
                });
            });
        let control = if targets.len() > 1 {
            let menu_owner = cx.weak_entity();
            let items = targets
                .iter()
                .map(|target| (target.id.clone(), target.label(), target.icon))
                .collect::<Vec<_>>();
            let checked = current.id.clone();
            DropdownButton::new("open-in-menu")
                .button(primary)
                .disabled(!is_local)
                .dropdown_menu(move |menu, _, _| {
                    items.iter().fold(
                        menu.check_side(Side::Right).min_w(px(180.)),
                        |menu, (id, label, icon)| {
                            let owner = menu_owner.clone();
                            let id = id.clone();
                            menu.item(
                                PopupMenuItem::new(label.clone())
                                    .icon(menu_icon(icon.icon()))
                                    .checked(*id == checked)
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.open_workspace_in(
                                                key,
                                                workspace_id,
                                                id.clone(),
                                                cx,
                                            )
                                        });
                                    }),
                            )
                        },
                    )
                })
                .into_any_element()
        } else {
            primary.into_any_element()
        };
        Some(
            h_flex()
                .debug_selector(|| "open-in-control".into())
                .flex_none()
                .h_full()
                .items_center()
                .px_2()
                // Inside the title bar an unclaimed press starts a window move on
                // Windows, and the move swallows the click.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(control)
                .into_any_element(),
        )
    }

    /// Opens the Workspace's root in `target_id`; on success that becomes the project's
    /// editor and the last one used, and both are saved.
    pub(super) fn open_workspace_in(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        target_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection(key) else {
            return;
        };
        let Some(session) = connection.session() else {
            return;
        };
        let Some(workspace) = session.workspace(workspace_id) else {
            return;
        };
        let Some(target) = self
            .open_targets
            .as_deref()
            .and_then(|targets| targets.iter().find(|target| target.id == target_id))
            .cloned()
        else {
            return;
        };
        if self.opening_workspace.is_some() {
            return;
        }
        let root = workspace.root_directory().to_path_buf();
        let project = project_root(workspace).to_path_buf();
        self.opening_workspace = Some((key, workspace_id));
        cx.notify();
        let started = self.spawn_launch(
            t!(
                "open_in.open_failed",
                path = root.display(),
                editor = target.label()
            )
            .into_owned(),
            {
                let target = target.clone();
                move || launch(&target, &root)
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            // A failure's toast is feedback enough; only a launch that went quiet keeps
            // the spinner up.
            if started.await {
                let _ = this.update(cx, |this, cx| {
                    this.remember_open_target(project, target.id, cx)
                });
                cx.background_executor().timer(OPEN_IN_FEEDBACK).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.opening_workspace = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs `launch`, which starts a program on this machine, off the UI thread. A
    /// failure is one `report_error` toast, `failure` ("Couldn't open …") and the error
    /// (ADR 0020); the task says whether the program started.
    pub(super) fn spawn_launch(
        &self,
        failure: String,
        launch: impl FnOnce() -> io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        cx.spawn(async move |this, cx| {
            let Err(error) = cx.background_spawn(async move { launch() }).await else {
                return true;
            };
            let _ = this.update(cx, |this, cx| {
                this.report_error(
                    t!("open_in.launch_failed", failure = failure, error = error),
                    cx,
                )
            });
            false
        })
    }

    fn remember_open_target(&mut self, project: PathBuf, id: String, cx: &mut Context<Self>) {
        let changed_default = self.default_editor.as_deref() != Some(id.as_str());
        let changed_project = self.workspace_editors.get(&project) != Some(&id);
        if !changed_default && !changed_project {
            return;
        }
        self.default_editor = Some(id.clone());
        self.workspace_editors.insert(project, id);
        self.save_open_in_choices(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Named imports: a glob would pull in GPUI's `test` attribute over std's.
    use super::{
        CustomEditor, FILE_MANAGER_ID, FileManager, InstallRoots, OpenCommand, OpenTarget,
        OpenTargetIcon, Platform, available_targets, launch, line_command, target,
    };
    use std::ffi::OsString;
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::thread;

    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "condr-open-in-{name}-{}-{:?}",
                std::process::id(),
                thread::current().id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn file(&self, relative: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"").unwrap();
            path
        }

        fn directory(&self, relative: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(&path).unwrap();
            path
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ids(targets: &[OpenTarget]) -> Vec<&str> {
        targets.iter().map(|target| target.id.as_str()).collect()
    }

    fn detected(roots: &InstallRoots) -> Vec<OpenTarget> {
        available_targets(roots, &[], &FileManager::default())
    }

    fn program(target: &OpenTarget) -> &Path {
        match &target.command {
            OpenCommand::Program(program, _) => program,
            other => panic!("not a preset: {other:?}"),
        }
    }

    fn args(target: &OpenTarget) -> &[OsString] {
        match &target.command {
            OpenCommand::Program(_, args) => args,
            other => panic!("not a preset: {other:?}"),
        }
    }

    #[test]
    fn nothing_installed_still_offers_the_file_manager() {
        for (platform, label) in [
            (Platform::Windows, "Explorer"),
            (Platform::MacOs, "Finder"),
            (Platform::Linux, "Files"),
        ] {
            let roots = InstallRoots {
                platform: Some(platform),
                ..InstallRoots::default()
            };
            let targets = detected(&roots);
            assert_eq!(ids(&targets), [FILE_MANAGER_ID]);
            assert_eq!(targets[0].label(), label);
            assert_eq!(targets[0].icon, OpenTargetIcon::FileManager);
        }
    }

    #[test]
    fn windows_presets_prefer_the_installed_exe_over_the_path_shim() {
        let sandbox = Sandbox::new("windows");
        let local = sandbox.directory("Local");
        let programs = sandbox.directory("Program Files");
        let bin = sandbox.directory("bin");
        let code_exe = sandbox.file("Local/Programs/Microsoft VS Code/Code.exe");
        sandbox.file("bin/code.cmd");
        let zed_exe = sandbox.file("Local/Programs/Zed/Zed.exe");
        let cursor_exe = sandbox.file("Program Files/Cursor/Cursor.exe");
        // Both editions installed: the Ultimate edition wins, whatever its version.
        sandbox
            .file("Program Files/JetBrains/IntelliJ IDEA Community Edition 2025.1/bin/idea64.exe");
        let idea_exe =
            sandbox.file("Program Files/JetBrains/IntelliJ IDEA 2024.3.2/bin/idea64.exe");
        let roots = InstallRoots {
            platform: Some(Platform::Windows),
            path: vec![bin],
            local_app_data: Some(local),
            program_files: Some(programs),
            ..InstallRoots::default()
        };

        let targets = detected(&roots);

        assert_eq!(
            ids(&targets),
            ["zed", "vscode", "cursor", "idea", FILE_MANAGER_ID]
        );
        assert_eq!(program(&targets[0]), zed_exe);
        assert_eq!(program(&targets[1]), code_exe);
        assert_eq!(program(&targets[2]), cursor_exe);
        assert_eq!(args(&targets[2]), [OsString::from("--new-window")]);
        assert_eq!(program(&targets[3]), idea_exe);
    }

    #[test]
    fn windows_falls_back_to_path_shims_and_the_toolbox_script() {
        let sandbox = Sandbox::new("windows-path");
        let bin = sandbox.directory("bin");
        let code_cmd = sandbox.file("bin/code.cmd");
        let idea_cmd = sandbox.file("Local/JetBrains/Toolbox/scripts/idea.cmd");
        let roots = InstallRoots {
            platform: Some(Platform::Windows),
            path: vec![bin],
            local_app_data: Some(sandbox.0.join("Local")),
            ..InstallRoots::default()
        };

        let targets = detected(&roots);

        assert_eq!(ids(&targets), ["vscode", "idea", FILE_MANAGER_ID]);
        assert_eq!(program(&targets[0]), code_cmd);
        assert_eq!(program(&targets[1]), idea_cmd);
    }

    #[test]
    fn macos_uses_the_cli_when_present_and_open_otherwise() {
        let sandbox = Sandbox::new("macos");
        let bin = sandbox.directory("bin");
        let zed_cli = sandbox.file("bin/zed");
        sandbox.directory("Applications/Visual Studio Code.app");
        sandbox.directory("Applications/IntelliJ IDEA CE.app");
        let roots = InstallRoots {
            platform: Some(Platform::MacOs),
            path: vec![bin],
            applications: vec![sandbox.0.join("Applications")],
            ..InstallRoots::default()
        };

        let targets = detected(&roots);

        assert_eq!(ids(&targets), ["zed", "vscode", "idea", FILE_MANAGER_ID]);
        assert_eq!(program(&targets[0]), zed_cli);
        assert_eq!(program(&targets[1]), PathBuf::from("/usr/bin/open"));
        assert_eq!(
            args(&targets[1]),
            ["-n", "-a", "Visual Studio Code", "--args"].map(OsString::from)
        );
        assert_eq!(
            args(&targets[2]),
            ["-n", "-a", "IntelliJ IDEA CE", "--args"].map(OsString::from)
        );
    }

    #[test]
    fn linux_probes_the_path_and_the_toolbox_script_only() {
        let sandbox = Sandbox::new("linux");
        let bin = sandbox.directory("bin");
        let code = sandbox.file("bin/code");
        let idea = sandbox.file("home/.local/share/JetBrains/Toolbox/scripts/idea");
        let roots = InstallRoots {
            platform: Some(Platform::Linux),
            path: vec![bin],
            home: Some(sandbox.0.join("home")),
            ..InstallRoots::default()
        };

        let targets = detected(&roots);

        assert_eq!(ids(&targets), ["vscode", "idea", FILE_MANAGER_ID]);
        assert_eq!(program(&targets[0]), code);
        assert_eq!(program(&targets[1]), idea);
    }

    #[test]
    fn custom_editors_follow_the_presets_and_may_replace_one() {
        let sandbox = Sandbox::new("custom");
        let bin = sandbox.directory("bin");
        sandbox.file("bin/code");
        let roots = InstallRoots {
            platform: Some(Platform::Linux),
            path: vec![bin],
            ..InstallRoots::default()
        };
        let custom = [
            CustomEditor {
                name: "Helix".into(),
                command: "wezterm start hx".into(),
            },
            CustomEditor {
                name: "vscode".into(),
                command: "code-insiders".into(),
            },
            CustomEditor {
                name: "  ".into(),
                command: "ignored".into(),
            },
            CustomEditor {
                name: "No command".into(),
                command: " ".into(),
            },
        ];

        let files = FileManager {
            open: "doublecmd".into(),
            reveal: String::new(),
        };
        let targets = available_targets(&roots, &custom, &files);

        assert_eq!(ids(&targets), ["Helix", "vscode", FILE_MANAGER_ID]);
        assert_eq!(targets[0].icon, OpenTargetIcon::Custom);
        assert_eq!(
            targets[0].command,
            OpenCommand::Line("wezterm start hx".into())
        );
        assert_eq!(
            targets[1].command,
            OpenCommand::Line("code-insiders".into())
        );
        assert_eq!(targets[2].label(), "File Manager", "no longer Files");
    }

    /// A program every machine has.
    const SHELL: &str = if cfg!(windows) { "cmd" } else { "sh" };

    fn placed(line: &str, path: &Path) -> Vec<OsString> {
        let command = line_command(&format!("{SHELL} {line}"), path).unwrap();
        command.get_args().map(OsString::from).collect()
    }

    #[test]
    fn a_command_takes_the_path_where_it_says_or_last() {
        let path = Path::new("/a b/c");
        assert_eq!(placed("--wait", path), ["--wait", "/a b/c"]);
        assert_eq!(placed("-g {path} -w", path), ["-g", "/a b/c", "-w"]);
        assert_eq!(placed(r#"-g "{path}" -w"#, path), ["-g", "/a b/c", "-w"]);
        assert_eq!(placed(r#""x y={path}""#, path), ["x y=/a b/c"]);
        // Only Windows quotes the path alone: its programs read the line themselves.
        let switch = if cfg!(windows) {
            r#"/select,"/a b/c""#
        } else {
            "/select,/a b/c"
        };
        assert_eq!(placed("/select,{path}", path), [switch]);

        let missing = line_command("condr-no-such-program", path).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert!(missing.to_string().contains("condr-no-such-program"));
    }

    #[cfg(windows)]
    #[test]
    fn a_path_beside_a_switch_is_quoted_whole_but_never_for_a_batch_file() {
        assert_eq!(placed("/L={path}", Path::new(r"C:\")), [r#"/L="C:\\""#]);
        let sandbox = Sandbox::new("batch");
        let script = sandbox.file("edit.cmd");
        let command = line_command(
            &format!("\"{}\" /L={{path}}", script.display()),
            Path::new(r"C:\%CMDCMDLINE%&calc"),
        )
        .unwrap();
        // std's own argument, which it escapes when it starts the script.
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [r"/L=C:\%CMDCMDLINE%&calc"]
        );
    }

    /// What ran, as each command writes its first argument and the path into a file.
    #[cfg(unix)]
    #[test]
    fn revealing_falls_back_to_opening_the_folder() {
        let sandbox = Sandbox::new("files");
        let file = sandbox.file("src/main.rs");
        let folder = sandbox.0.join("src");
        let dangling = folder.join("dangling");
        std::os::unix::fs::symlink("gone", &dangling).unwrap();
        let log = sandbox.0.join("log");
        let command = |name: &str| {
            format!(
                r#"sh -c 'echo "$0 $1" > "{0}.new" && mv "{0}.new" "{0}"' {name}"#,
                log.display()
            )
        };
        let shown = |files: &FileManager, path: &Path| {
            files.reveal(path).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                if let Ok(text) = fs::read_to_string(&log) {
                    fs::remove_file(&log).unwrap();
                    return text.trim().to_owned();
                }
                assert!(std::time::Instant::now() < deadline, "nothing ran");
                thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let both = FileManager {
            open: command("open"),
            reveal: command("reveal"),
        };
        assert_eq!(shown(&both, &file), format!("reveal {}", file.display()));
        assert_eq!(
            shown(&both, &dangling),
            format!("open {}", folder.display())
        );
        let open_only = FileManager {
            reveal: String::new(),
            ..both
        };
        assert_eq!(
            shown(&open_only, &file),
            format!("open {}", folder.display())
        );
    }

    #[test]
    fn any_command_of_the_persons_own_names_no_file_manager() {
        let system = FileManager::default();
        let [open, reveal] = ["open", "reveal"].map(|field| FileManager {
            open: if field == "open" { "x" } else { "" }.into(),
            reveal: if field == "reveal" { "x" } else { "" }.into(),
        });
        assert_eq!(open.reveal_label(), "Reveal in File Manager");
        assert_eq!(reveal.reveal_label(), "Reveal in File Manager");
        assert_eq!(open.open_label(), "Open in File Manager");
        // Folders still open in the system's.
        assert_eq!(reveal.open_label(), system.open_label());
        assert_ne!(system.reveal_label(), "Reveal in File Manager");
    }

    #[test]
    fn launching_into_a_missing_directory_fails_before_spawning() {
        let sandbox = Sandbox::new("launch");
        let target = target(
            "x",
            "X",
            OpenTargetIcon::Custom,
            PathBuf::from("condr-no-such-program"),
            &[],
        );
        let error = launch(&target, &sandbox.0.join("gone")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("does not exist"), "{error}");
        let error = launch(&target, &sandbox.0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
