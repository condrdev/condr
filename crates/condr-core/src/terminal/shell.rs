use super::*;
use crate::agent::discovery::executable_file;

/// What PowerShell on Windows runs after its profile: a prompt hook that reports the
/// directory with OSC 9;9, then the shell integration when the Server turned it on (ADR
/// 0080), read as text so the execution policy, which governs script files, cannot
/// stop it.
#[cfg(any(windows, test))]
const WINDOWS_POWERSHELL_HOOK: &str = r"if ($null -eq $global:__CondrOriginalPrompt) { $global:__CondrOriginalPrompt = $function:prompt; function global:prompt { $out = @(& $global:__CondrOriginalPrompt) -join ' '; $loc = $ExecutionContext.SessionState.Path.CurrentLocation; if ($loc.Provider.Name -eq 'FileSystem') { try { [Environment]::CurrentDirectory = $loc.ProviderPath } catch {}; $esc = [string][char]27; $out += $esc + ']9;9;' + $loc.ProviderPath + $esc + '\' }; $out } }; & { $path = $env:CONDR_POWERSHELL_INTEGRATION; if ($path) { Remove-Item Env:CONDR_POWERSHELL_INTEGRATION; try { . ([scriptblock]::Create([IO.File]::ReadAllText($path))) } catch {} } }";

/// bash's rc file: the user's `~/.bashrc`, an exit trap that reports the last cwd, and
/// the shell integration when the Server turned it on (ADR 0055), announced before
/// `~/.bashrc` when this bash gets marks (ADR 0059).
#[cfg(unix)]
const BASH_RC_WRAPPER: &str = r#"exec 3<<'__CONDR_BASHRC__'
__condr_integration=${CONDR_BASH_INTEGRATION-}
unset CONDR_BASH_INTEGRATION
if [[ -n $__condr_integration ]] && ((BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4))); then
  builtin printf '\e]777;notify;condr://shell;integration\a'
fi
if [[ -r "$HOME/.bashrc" ]]; then source "$HOME/.bashrc"; fi
if [[ -n $__condr_integration ]]; then source "$__condr_integration"; fi
unset __condr_integration
__condr_user_exit=
__condr_trap=$(trap -p EXIT)
if [[ -n $__condr_trap ]]; then
  __condr_trap=${__condr_trap% EXIT}
  eval "__condr_user_exit=${__condr_trap#trap -- }"
fi
__condr_return_status(){ return "$1"; }
trap '__condr_status=$?; printf "\033]9;9;%s\033\\" "$PWD"; if [[ -n $__condr_user_exit ]]; then __condr_return_status "$__condr_status"; eval "$__condr_user_exit"; fi; __condr_return_status "$__condr_status"' EXIT
unset __condr_trap
__CONDR_BASHRC__
exec "$1" --rcfile /dev/fd/3 -i
"#;

/// What a Pane's shell and everything it starts learn about their surroundings, as
/// environment variables. herdr does the same with `HERDR_*`; a `condr` CLI or an agent
/// hook running inside the Pane uses these to reach the Server and name its Pane.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaneEnvironment {
    pub pane_id: PaneId,
    /// The Server's endpoint as `CONDR_SOCKET_PATH`: a local socket or pipe path, or
    /// `tcp://host:port`.
    pub socket_path: String,
    /// Where the Server wrote the shell integration, when it is on (ADR 0055).
    pub shell_integration: Option<PathBuf>,
    /// The Workspace's Root Directory, and a worktree's repository's, which scripts a
    /// repository declares copy from (ADR 0084).
    pub workspace_root: Option<PathBuf>,
    pub repository_root: Option<PathBuf>,
}

impl PaneEnvironment {
    pub const PANE_ID: &'static str = "CONDR_PANE_ID";
    pub const SOCKET_PATH: &'static str = "CONDR_SOCKET_PATH";
    pub const BIN_PATH: &'static str = "CONDR_BIN_PATH";
    pub const WORKSPACE_ROOT: &'static str = "CONDR_WORKSPACE_ROOT";
    pub const REPOSITORY_ROOT: &'static str = "CONDR_REPOSITORY_ROOT";

    /// Sets the `CONDR_*` variables and puts the directory holding this executable in
    /// front of `PATH`, so a portable or `cargo run` build has `condr` on the Pane's PATH
    /// without an install step.
    pub fn apply(&self, command: &mut CommandBuilder) {
        command.env(crate::agent::hook::IN_PANE, "1");
        command.env(Self::PANE_ID, self.pane_id.as_u64().to_string());
        command.env(Self::SOCKET_PATH, &self.socket_path);
        if let Some(root) = &self.workspace_root {
            command.env(Self::WORKSPACE_ROOT, root);
        }
        if let Some(root) = &self.repository_root {
            command.env(Self::REPOSITORY_ROOT, root);
        }
        if let Ok(executable) = std::env::current_exe() {
            command.env(Self::BIN_PATH, executable);
        }
        if let Some(path) = prepend_executable_directory(
            command
                .get_env("PATH")
                .map(ToOwned::to_owned)
                .or_else(|| std::env::var_os("PATH")),
        ) {
            command.env("PATH", path);
        }
    }

    /// `program` as this process starts it itself, with what a Pane's shell would start with
    /// in `directory`: on Windows the registry's environment as it is now, on Unix this
    /// process's, whose values that are not UTF-8 it inherits.
    pub fn command(&self, program: &Path, directory: &Path) -> std::process::Command {
        let mut pane = CommandBuilder::new(program);
        self.apply(&mut pane);
        #[cfg(target_os = "macos")]
        set_missing_locale(&mut pane);
        let mut command = std::process::Command::new(program);
        #[cfg(windows)]
        command.env_clear();
        command
            .envs(pane.iter_full_env_as_str())
            .current_dir(directory);
        command
    }
}

fn prepend_executable_directory(path: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    let directory = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let rest = path.unwrap_or_default();
    let mut entries = vec![directory.clone()];
    entries.extend(
        std::env::split_paths(&rest)
            .filter(|entry| !entry.as_os_str().is_empty() && *entry != directory),
    );
    std::env::join_paths(entries).ok()
}

/// The shell a terminal runs when none is configured: `$SHELL`, then the password
/// database, on Unix (as herdr and Zed do); on Windows PowerShell 7 when installed,
/// else Windows PowerShell, else `%ComSpec%`, in Zed's order.
pub fn default_shell_program() -> String {
    #[cfg(windows)]
    {
        // ponytail: PATH lookup only; Zed also probes Program Files, MSIX, scoop and
        // dotnet tools for pwsh. Add those when a real install goes unnoticed.
        if is_on_path("pwsh.exe") {
            return "pwsh.exe".to_owned();
        }
        if is_on_path("powershell.exe") {
            return "powershell.exe".to_owned();
        }
        std::env::var("ComSpec")
            .ok()
            .map(|comspec| comspec.trim().to_owned())
            .filter(|comspec| !comspec.is_empty())
            .unwrap_or_else(|| "cmd.exe".to_owned())
    }
    #[cfg(not(windows))]
    CommandBuilder::new_default_prog().get_shell()
}

/// Why the configured shell cannot start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ShellError {
    UnclosedQuote,
    /// No such program, by the name the line gives it.
    NotFound(String),
}

impl std::fmt::Display for ShellError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnclosedQuote => formatter.write_str("unclosed quote"),
            Self::NotFound(program) => write!(formatter, "can't find \"{program}\""),
        }
    }
}

/// The program and arguments of `[server.terminal] shell`, a command line (ADR 0109).
pub fn parse_shell(line: &str) -> Result<(String, Vec<String>), ShellError> {
    // What a Pane's shell starts with, which on Windows is newer than this process's own.
    let environment = CommandBuilder::new_default_prog();
    split_shell(
        line,
        cfg!(windows),
        |name| Some(environment.get_env(name)?.to_str()?.to_owned()),
        |program| is_program(program, &environment),
    )
}

/// [`parse_shell`] for a program this process starts itself (ADR 0110), by the path it is
/// found at: `std::process::Command` tries no extension but `.exe` on Windows.
pub fn parse_command(line: &str) -> Result<(PathBuf, Vec<String>), ShellError> {
    let (program, args) = parse_shell(line)?;
    match find_program(&program, &CommandBuilder::new_default_prog()) {
        Some(path) => Ok((path, args)),
        None => Err(ShellError::NotFound(program)),
    }
}

/// `words` as a line [`parse_command`] splits back into them.
pub fn join_command(words: &[String]) -> String {
    if !cfg!(windows) {
        return shell_words::join(words);
    }
    let quoted = |word: &String| {
        if word.is_empty() || word.contains(char::is_whitespace) {
            format!("\"{word}\"")
        } else {
            word.clone()
        }
    };
    words.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// [`parse_shell`] by either platform's rules: Windows quotes with `"` alone and expands
/// `%NAME%`; Unix quotes as a POSIX shell does and expands `$NAME`, `${NAME}` and a
/// leading `~`.
fn split_shell(
    line: &str,
    windows: bool,
    variable: impl Fn(&str) -> Option<String>,
    is_program: impl Fn(&str) -> bool,
) -> Result<(String, Vec<String>), ShellError> {
    // A program's path is taken as written, whatever is in it.
    if is_program(line) {
        return Ok((line.to_owned(), Vec::new()));
    }
    let words = if windows {
        split_windows(line)
    } else {
        shell_words::split(line).ok()
    }
    .ok_or(ShellError::UnclosedQuote)?;
    // Expanded once split, so a value with spaces stays in its word.
    let mut program = words
        .iter()
        .map(|word| expand(word, windows, &variable))
        .collect::<Vec<_>>();
    // An unquoted path with spaces is several words; the first of them that name a program
    // are it, as `CreateProcess` has it.
    let Some(count) = (1..=program.len()).find(|&count| is_program(&program[..count].join(" ")))
    else {
        return Err(ShellError::NotFound(
            program.into_iter().next().unwrap_or_default(),
        ));
    };
    let args = program.split_off(count);
    Ok((program.join(" "), args))
}

/// `None` for an unclosed quote. A backslash is only ever a path's.
fn split_windows(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    for character in line.chars() {
        if character == '"' {
            quoted = !quoted;
            word.get_or_insert_default();
        } else if character.is_ascii_whitespace() && !quoted {
            words.extend(word.take());
        } else {
            word.get_or_insert_default().push(character);
        }
    }
    words.extend(word);
    (!quoted).then_some(words)
}

/// `word` with its variables' values; one that is not set stays as written.
fn expand(word: &str, windows: bool, variable: &impl Fn(&str) -> Option<String>) -> String {
    let mut expanded = String::new();
    let mut rest = word;
    if !windows
        && (word == "~" || word.starts_with("~/"))
        && let Some(home) = variable("HOME")
    {
        expanded.push_str(&home);
        rest = &word[1..];
    }
    let sigil = if windows { '%' } else { '$' };
    while let Some(start) = rest.find(sigil) {
        expanded.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let (name, behind) = if windows {
            after.split_once('%')
        } else if let Some(braced) = after.strip_prefix('{') {
            braced.split_once('}')
        } else {
            let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
            Some(after.split_at(after.find(|c| !part(c)).unwrap_or(after.len())))
        }
        .unwrap_or_default();
        if let Some(value) = variable(name) {
            expanded.push_str(&value);
            rest = behind;
        } else {
            expanded.push(sigil);
            rest = after;
        }
    }
    expanded + rest
}

/// Whether the terminal library finds `program`: a path, or a name on the Pane's PATH,
/// which on Windows may go without its extension.
fn is_program(program: &str, environment: &CommandBuilder) -> bool {
    find_program(program, environment).is_some()
}

fn find_program(program: &str, environment: &CommandBuilder) -> Option<PathBuf> {
    let extensions = if cfg!(windows) {
        environment
            .get_env("PATHEXT")
            .and_then(|extensions| extensions.to_str())
            .unwrap_or(".EXE")
    } else {
        ""
    };
    // Added to the whole name, as Windows does: `pwsh.exe -NoLogo` ends in no extension to
    // replace. The name as it is goes last, since VS Code keeps a `code` script for Git Bash
    // beside `code.cmd`.
    let found = |path: PathBuf| {
        extensions.split(';').chain([""]).find_map(|extension| {
            let mut path = path.clone().into_os_string();
            path.push(extension);
            Some(PathBuf::from(path)).filter(|path| executable_file(path))
        })
    };
    if Path::new(program).is_absolute() {
        return found(program.into());
    }
    let path = environment.get_env("PATH")?;
    std::env::split_paths(path).find_map(|directory| found(directory.join(program)))
}

/// A Server started by the app inherits launchd's environment, which names no locale, so
/// the shell would fall back to C and mangle UTF-8 input. Name the system locale the way
/// Terminal.app does, or only the UTF-8 encoding when that locale is not installed (an
/// `en_CN` system); a locale the environment already names wins.
#[cfg(target_os = "macos")]
pub(super) fn set_missing_locale(command: &mut CommandBuilder) {
    if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|name| command.get_env(name).is_some_and(|value| !value.is_empty()))
    {
        return;
    }
    match system_locale().filter(|locale| Path::new("/usr/share/locale").join(locale).is_dir()) {
        Some(locale) => command.env("LANG", locale),
        None => command.env("LC_CTYPE", "UTF-8"),
    }
}

/// The user's locale as `language_COUNTRY.UTF-8`.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // CFLocale has no safe wrapper in the CoreFoundation crates GPUI builds.
fn system_locale() -> Option<String> {
    use core_foundation_sys::base::CFRelease;
    use core_foundation_sys::locale::{
        CFLocaleCopyCurrent, CFLocaleGetValue, CFLocaleKey, CFLocaleRef, kCFLocaleCountryCode,
        kCFLocaleLanguageCode,
    };
    use core_foundation_sys::string::{CFStringGetCString, kCFStringEncodingUTF8};

    let code = |locale: CFLocaleRef, key: CFLocaleKey| {
        let mut buffer = [0; 16];
        // SAFETY: `locale` is live and owns the CFString it returns, which is copied into
        // `buffer` within its length and NUL-terminated when the copy succeeds.
        unsafe {
            let value = CFLocaleGetValue(locale, key);
            (!value.is_null()
                && CFStringGetCString(
                    value.cast(),
                    buffer.as_mut_ptr(),
                    buffer.len() as _,
                    kCFStringEncodingUTF8,
                ) != 0)
                .then(|| {
                    std::ffi::CStr::from_ptr(buffer.as_ptr())
                        .to_string_lossy()
                        .into_owned()
                })
        }
    };
    // SAFETY: the copied locale is released once, after its codes were copied out.
    unsafe {
        let locale = CFLocaleCopyCurrent();
        if locale.is_null() {
            return None;
        }
        let name = code(locale, kCFLocaleLanguageCode)
            .zip(code(locale, kCFLocaleCountryCode))
            .map(|(language, country)| format!("{language}_{country}.UTF-8"));
        CFRelease(locale.cast());
        name
    }
}

#[cfg(windows)]
fn is_on_path(file_name: &str) -> bool {
    find_on_path(file_name).is_some()
}

#[cfg(windows)]
fn find_on_path(file_name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(file_name))
        .find(|path| path.is_file())
}

/// Whether `program`, a path or a name on PATH, is the bash of Git for Windows or MSYS2:
/// `usr\bin\bash.exe` beside `msys-2.0.dll`, or Git's `bin\bash.exe`, which starts that
/// one. WSL's `bash.exe` in System32 is neither.
#[cfg(windows)]
pub(super) fn is_msys_bash(program: &str) -> bool {
    let path = Path::new(program);
    let path = if path
        .parent()
        .is_some_and(|parent| !parent.as_os_str().is_empty())
    {
        Some(path.to_path_buf())
    } else if path.extension().is_some() {
        find_on_path(program)
    } else {
        find_on_path(&format!("{program}.exe"))
    };
    path.as_deref()
        .and_then(Path::parent)
        .is_some_and(|directory| {
            directory.join("msys-2.0.dll").is_file()
                || directory.join(r"..\usr\bin\msys-2.0.dll").is_file()
        })
}

/// The shell's file name without `.exe`, lower-cased; both separators count so a
/// Windows path classifies the same on every host.
pub(super) fn shell_name(program: &str) -> String {
    let name = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

/// Whether [`shell_command`] hooks this shell's prompt to report its directory with
/// OSC 9;9 at every prompt, after its profile: PowerShell on Windows (ADR 0059).
pub(super) fn prompt_reports_cwd(program: &str, args: &[String]) -> bool {
    cfg!(windows)
        && args.is_empty()
        && matches!(shell_name(program).as_str(), "pwsh" | "powershell")
}

/// The interactive shell command, with cwd reporting for the shells we know how to
/// hook: bash through a wrapper rc file, PowerShell on Windows through a prompt hook.
/// Any other shell starts plain, and so does one with arguments of its own, which the
/// hooks' would clash with (ADR 0109).
pub(super) fn shell_command(program: &str, args: &[String]) -> CommandBuilder {
    match shell_name(program).as_str() {
        #[cfg(unix)]
        "bash" if args.is_empty() => {
            let mut command = CommandBuilder::new("/bin/sh");
            command.args(["-c", BASH_RC_WRAPPER, "condr-shell", program]);
            command
        }
        #[cfg(windows)]
        "pwsh" | "powershell" if args.is_empty() => {
            let mut command = CommandBuilder::new(program);
            command.args(["-NoLogo", "-NoExit", "-Command", WINDOWS_POWERSHELL_HOOK]);
            command
        }
        _ => {
            let mut command = CommandBuilder::new(program);
            command.args(args);
            command
        }
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;

    #[test]
    fn shell_names_ignore_directories_extensions_and_case() {
        assert_eq!(shell_name("/usr/bin/bash"), "bash");
        assert_eq!(
            shell_name(r"C:\Program Files\PowerShell\7\pwsh.exe"),
            "pwsh"
        );
        assert_eq!(shell_name("PowerShell.EXE"), "powershell");
        assert_eq!(shell_name("fish"), "fish");
    }

    #[test]
    fn unknown_shells_start_without_extra_arguments() {
        assert_eq!(shell_command("fish", &[]).get_argv(), &["fish"]);
    }

    #[test]
    fn a_shell_with_arguments_starts_as_written() {
        for program in ["bash", "pwsh", "cmd"] {
            let command = shell_command(program, &["-x".into(), "a b".into()]);
            assert_eq!(command.get_argv(), &[program, "-x", "a b"]);
            assert!(!prompt_reports_cwd(program, &["-x".into()]));
        }
    }

    /// `line` split by one platform's rules, where `programs` exist and `HOME`, `NAME` and
    /// `OneDrive` are set.
    fn split(
        line: &str,
        windows: bool,
        programs: &[&str],
    ) -> Result<(String, Vec<String>), ShellError> {
        split_shell(
            line,
            windows,
            |name| {
                let value = match name {
                    "HOME" => "/home/me",
                    "NAME" => "a b",
                    "OneDrive" => r"C:\Users\me\OneDrive - Acme",
                    _ => return None,
                };
                Some(value.to_owned())
            },
            |program| programs.contains(&program),
        )
    }

    fn words(program: &str, args: &[&str]) -> Result<(String, Vec<String>), ShellError> {
        Ok((
            program.to_owned(),
            args.iter().map(|&arg| arg.to_owned()).collect(),
        ))
    }

    #[test]
    fn a_windows_command_line_splits_on_double_quotes_and_expands_percent_names() {
        // A value with spaces stays one argument, quoted or not.
        for line in [
            r"cmd /k %OneDrive%\Cmder\init.bat",
            r#"cmd /k "%OneDrive%\Cmder\init.bat""#,
        ] {
            assert_eq!(
                split(line, true, &["cmd"]),
                words(
                    "cmd",
                    &["/k", r"C:\Users\me\OneDrive - Acme\Cmder\init.bat"]
                )
            );
        }
        let bash = r"C:\Program Files\Git\bin\bash.exe";
        assert_eq!(split(bash, true, &[bash]), words(bash, &[]));
        for line in [
            format!("{bash} --login -i"),
            format!("\"{bash}\" --login -i"),
        ] {
            assert_eq!(
                split(&line, true, &[bash]),
                words(bash, &["--login", "-i"]),
                "{line}"
            );
        }
        assert_eq!(
            split(
                r#"cmd "C:\dir\" "" 'x y' 100% %NOPE% $HOME ~"#,
                true,
                &["cmd"]
            ),
            words(
                "cmd",
                &[r"C:\dir\", "", "'x", "y'", "100%", "%NOPE%", "$HOME", "~"]
            )
        );
        assert_eq!(
            split(r#"cmd /k "C:\a b"#, true, &["cmd"]),
            Err(ShellError::UnclosedQuote)
        );
    }

    #[test]
    fn a_unix_command_line_splits_as_a_shell_does_and_expands_dollar_names() {
        assert_eq!(split("zsh -l", false, &["zsh"]), words("zsh", &["-l"]));
        assert_eq!(
            split(
                "~/bin/fish --init-command 'cd ~'",
                false,
                &["/home/me/bin/fish"]
            ),
            words("/home/me/bin/fish", &["--init-command", "cd ~"])
        );
        assert_eq!(
            split(
                r"sh $NAME ${NAME}s $NOPE ${NOPE} $1 $(x) a\ b %NAME% x~",
                false,
                &["sh"]
            ),
            words(
                "sh",
                &[
                    "a b", "a bs", "$NOPE", "${NOPE}", "$1", "$(x)", "a b", "%NAME%", "x~"
                ]
            )
        );
        let spaced = "/Applications/My Shell/zsh";
        assert_eq!(split(spaced, false, &[spaced]), words(spaced, &[]));
        assert_eq!(
            split("/opt/it's/zsh", false, &["/opt/it's/zsh"]),
            words("/opt/it's/zsh", &[]),
            "a path that exists is no command line"
        );
        assert_eq!(
            split("zsh -c 'x", false, &["zsh"]),
            Err(ShellError::UnclosedQuote)
        );
    }

    #[test]
    fn joined_words_split_back_into_the_same_command() {
        let shell = if cfg!(windows) { "cmd" } else { "sh" };
        let words = [shell, "-c", "a b", "", "--x=1"].map(str::to_owned);
        let (program, args) = parse_command(&join_command(&words)).unwrap();
        assert!(program.is_absolute(), "{program:?}");
        assert_eq!(args, words[1..]);
    }

    #[cfg(windows)]
    #[test]
    fn a_name_without_an_extension_finds_the_script_windows_can_run() {
        let directory =
            std::env::temp_dir().join(format!("condr-find-program-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        for name in ["edit", "edit.cmd"] {
            std::fs::write(directory.join(name), "").unwrap();
        }
        let (program, _) = parse_command(&directory.join("edit").display().to_string()).unwrap();
        let extension = program.extension().unwrap();
        assert!(extension.eq_ignore_ascii_case("cmd"), "{program:?}");
        std::fs::remove_dir_all(directory).unwrap();
    }

    /// `exe -x` was taken for an extension, and the whole line for `cmd.exe`.
    #[cfg(windows)]
    #[test]
    fn a_program_named_with_its_extension_keeps_its_arguments() {
        let (program, args) = parse_shell("cmd.exe -x").unwrap();
        assert_eq!((program.as_str(), args), ("cmd.exe", vec!["-x".to_owned()]));
        let (program, args) = parse_command("cmd.exe -x").unwrap();
        assert!(program.is_absolute(), "{program:?}");
        assert_eq!(args, ["-x"]);
    }

    #[test]
    fn a_line_without_a_program_names_what_is_missing() {
        assert_eq!(
            split("zhs -l", false, &["zsh"]),
            Err(ShellError::NotFound("zhs".into()))
        );
        let missing = "condr-no-such-shell --flag";
        assert_eq!(
            parse_shell(missing),
            Err(ShellError::NotFound("condr-no-such-shell".into()))
        );
        // The platform's own shell, by name and by path.
        let name = if cfg!(windows) { "cmd" } else { "sh" };
        assert_eq!(parse_shell(&format!("{name} -x")), words(name, &["-x"]));
        let path = std::env::current_exe().unwrap().display().to_string();
        assert_eq!(parse_shell(&path), words(&path, &[]));
        let directory = std::env::temp_dir().display().to_string();
        assert!(
            parse_shell(&directory).is_err(),
            "a directory is no program"
        );
    }

    #[cfg(unix)]
    #[test]
    fn bash_is_wrapped_for_cwd_reporting() {
        let command = shell_command("/usr/local/bin/bash", &[]);
        let argv = command.get_argv();
        assert_eq!(argv[0], "/bin/sh");
        assert_eq!(argv.last().unwrap(), "/usr/local/bin/bash");
    }

    #[cfg(windows)]
    #[test]
    fn powershell_gets_the_prompt_hook() {
        for program in [
            "pwsh.exe",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        ] {
            let command = shell_command(program, &[]);
            let argv = command.get_argv();
            assert_eq!(argv[0], program);
            assert_eq!(argv.last().unwrap(), WINDOWS_POWERSHELL_HOOK);
        }
        assert_eq!(shell_command("cmd.exe", &[]).get_argv(), &["cmd.exe"]);
    }

    #[test]
    fn the_pane_environment_names_the_server_and_pane_and_leads_path() {
        let mut command = CommandBuilder::new("sh");
        command.env("PATH", "/usr/bin");
        PaneEnvironment {
            pane_id: PaneId::from_u64(42),
            socket_path: "/run/condr.sock".into(),
            shell_integration: None,
            workspace_root: Some("/src/api.worktrees/fix".into()),
            repository_root: Some("/src/api".into()),
        }
        .apply(&mut command);
        assert_eq!(command.get_env("CONDR_ENV").unwrap(), "1");
        assert_eq!(
            command.get_env("CONDR_WORKSPACE_ROOT").unwrap(),
            "/src/api.worktrees/fix"
        );
        assert_eq!(
            command.get_env("CONDR_REPOSITORY_ROOT").unwrap(),
            "/src/api"
        );
        assert_eq!(command.get_env("CONDR_PANE_ID").unwrap(), "42");
        assert_eq!(
            command.get_env("CONDR_SOCKET_PATH").unwrap(),
            "/run/condr.sock"
        );
        assert_eq!(
            command.get_env("CONDR_BIN_PATH").unwrap(),
            std::env::current_exe().unwrap().as_os_str()
        );
        let path = command.get_env("PATH").unwrap().to_owned();
        let mut entries = std::env::split_paths(&path);
        assert_eq!(
            entries.next().as_deref(),
            std::env::current_exe().unwrap().parent()
        );
        assert_eq!(entries.next().as_deref(), Some(Path::new("/usr/bin")));
    }

    #[test]
    fn the_default_shell_is_never_blank() {
        assert!(!default_shell_program().trim().is_empty());
    }
    #[test]
    fn powershell_cwd_hook_syncs_win32_before_reporting() {
        let sync = WINDOWS_POWERSHELL_HOOK
            .find("[Environment]::CurrentDirectory = $loc.ProviderPath")
            .unwrap();
        let report = WINDOWS_POWERSHELL_HOOK.find("]9;9;").unwrap();
        assert!(sync < report);
    }
}
