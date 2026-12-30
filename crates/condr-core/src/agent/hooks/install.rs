//! Reading and writing an agent CLI's configuration on this machine: the installer every
//! hook format shares.

use atomicwrites::{AllowOverwrite, AtomicFile};
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};

use super::*;
use crate::agent::AgentSupport;

const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

impl HookTarget {
    /// This machine and this executable.
    pub fn local() -> Option<Self> {
        // As the CLIs find it: on Windows `USERPROFILE` names it before the system does.
        let home = std::env::home_dir()?;
        let exe = std::env::current_exe().ok()?;
        Some(Self {
            env: true,
            ..Self::in_home(&home, command_name(&exe))
        })
    }
}

/// `condr` if that is what PATH resolves `exe` to, so the hook survives a moved install
/// and needs no quoting under PowerShell; otherwise the absolute path, quoted.
fn command_name(exe: &Path) -> String {
    let resolved = std::fs::canonicalize(exe).ok();
    let on_path = std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            let candidate = dir.join(if cfg!(windows) { "condr.exe" } else { "condr" });
            std::fs::canonicalize(candidate).ok() == resolved && resolved.is_some()
        })
    });
    if on_path {
        "condr".to_owned()
    } else {
        format!("\"{}\"", exe.display())
    }
}

/// Performs `action` for `agent` on this machine and reports the resulting state. The
/// CLI runs it locally; the Server runs it for a GUI, whose hooks files live where the
/// agents run.
pub fn run(target: &HookTarget, agent: AgentKind, action: HooksAction) -> io::Result<HooksReport> {
    let mut warning = None;
    let path = match action {
        HooksAction::Install => {
            let path = install(target, agent)?;
            // The external CLI may inspect its hooks. Release the file transaction
            // before invoking it; the Server still owns this operation until it returns.
            if let Some(enable) = agent.spec().hooks().and_then(|hooks| hooks.enable) {
                warning = enable().err();
            }
            path
        }
        HooksAction::Uninstall => uninstall(target, agent)?,
        HooksAction::Status => target.path(agent),
    };
    Ok(HooksReport {
        agent,
        path,
        state: state(target, agent)?,
        note: match &agent.spec().support {
            AgentSupport::Full(hooks) | AgentSupport::ProgramStatus(hooks) => hooks.note,
            AgentSupport::RecognitionOnly(reason) => Some(*reason),
        }
        .map(str::to_owned),
        warning,
    })
}

pub fn state(target: &HookTarget, agent: AgentKind) -> io::Result<HooksState> {
    let Some(_transaction) = HookTransaction::open(target, agent, false)? else {
        return Ok(if agent.spec().hooks().is_some() {
            HooksState::Missing
        } else {
            HooksState::Unsupported
        });
    };
    let Some(hooks) = agent.spec().hooks() else {
        return Ok(HooksState::Unsupported);
    };
    let path = target.path(agent);
    match &hooks.format {
        HookFormat::NestedMap { .. } | HookFormat::FlatList { .. } => {
            map_state(target, agent, hooks, &path)
        }
        HookFormat::TomlArray { events, keys } => {
            let mut found: Vec<_> = toml_hooks_ours(&read_toml(&path)?, agent, target)
                .map(toml_entry)
                .collect();
            if found.is_empty() {
                return Ok(HooksState::Missing);
            }
            let mut expected: Vec<_> = events
                .iter()
                .map(|entry| toml_entry(&toml_item(target, agent, entry, keys)))
                .collect();
            found.sort();
            expected.sort();
            Ok(if found == expected {
                HooksState::Installed
            } else {
                HooksState::Outdated
            })
        }
        HookFormat::Plugin { .. } => {
            let Some(config) = read_config(&path)? else {
                return Ok(HooksState::Missing);
            };
            let manifest = read_config(&manifest_path(&path))?;
            Ok(
                if config == plugin(target, agent, hooks) && manifest == Some(plugin_manifest()) {
                    HooksState::Installed
                } else if config.to_string().contains(&marker(agent)) {
                    HooksState::Outdated
                } else {
                    HooksState::Missing
                },
            )
        }
        HookFormat::Script { template, registry } => {
            let registered = match registry {
                Some(registry) => registry_config(target, hooks, registry)?.1["plugin"]
                    .as_array()
                    .expect("checked plugin list")
                    .contains(&json!(registry_entry(hooks))),
                None => true,
            };
            Ok(match std::fs::read_to_string(&path) {
                Ok(contents) if registered && contents == script(target, agent, template) => {
                    HooksState::Installed
                }
                Ok(contents) if contents.contains(&marker(agent)) => HooksState::Outdated,
                Ok(_) => HooksState::Missing,
                Err(error) if error.kind() == io::ErrorKind::NotFound => HooksState::Missing,
                Err(error) => return Err(error),
            })
        }
    }
}

/// Writes this `condr`'s hooks, replacing any earlier Condr entries and leaving the
/// user's alone. Returns the file written.
pub fn install(target: &HookTarget, agent: AgentKind) -> io::Result<PathBuf> {
    let _transaction = HookTransaction::open(target, agent, true)?;
    let hooks = match &agent.spec().support {
        AgentSupport::Full(hooks) | AgentSupport::ProgramStatus(hooks) => hooks,
        AgentSupport::RecognitionOnly(reason) => {
            return Err(io::Error::new(io::ErrorKind::Unsupported, *reason));
        }
    };
    let path = target.path(agent);
    match &hooks.format {
        HookFormat::NestedMap { events, .. } | HookFormat::FlatList { events, .. } => {
            let mut root = read_config(&path)?.unwrap_or_else(|| json!({}));
            if matches!(hooks.format, HookFormat::FlatList { .. }) {
                if root.get("version").is_some_and(|version| version != 1) {
                    return Err(invalid(&path, "unsupported hooks configuration version"));
                }
                root["version"] = json!(1);
            }
            strip_ours(hooks_map(&mut root)?, agent, target);
            if hooks.opt_in() {
                switch_on(&mut root);
            }
            let map = hooks_map(&mut root)?;
            for entry in *events {
                let items = map
                    .entry(entry.native)
                    .or_insert_with(|| Value::Array(Vec::new()));
                let Some(items) = items.as_array_mut() else {
                    return Err(invalid(
                        &path,
                        format!("hooks.{} is not an array", entry.native),
                    ));
                };
                items.push(map_item(target, agent, hooks, entry));
            }
            write_config(&path, &root)?;
        }
        HookFormat::TomlArray { events, keys } => {
            let mut document = read_toml(&path)?;
            let tables = toml_hooks(&path, &mut document)?;
            tables.retain(|table| !toml_is_ours(table, agent, target));
            for entry in *events {
                tables.push(toml_item(target, agent, entry, keys));
            }
            write_file(&path, document.to_string().as_bytes())?;
        }
        HookFormat::Plugin { .. } => {
            let manifest = manifest_path(&path);
            check_owned(&path, &marker(agent))?;
            check_manifest(&manifest)?;
            write_config(&manifest, &plugin_manifest())?;
            write_config(&path, &plugin(target, agent, hooks))?;
        }
        HookFormat::Script { template, registry } => {
            check_owned(&path, &marker(agent))?;
            let registry = registry
                .map(|registry| registry_config(target, hooks, registry))
                .transpose()?;
            write_file(&path, script(target, agent, template).as_bytes())?;
            if let Some((registry_path, mut config)) = registry {
                let plugins = config["plugin"]
                    .as_array_mut()
                    .expect("checked plugin list");
                if !plugins.contains(&json!(registry_entry(hooks))) {
                    plugins.push(json!(registry_entry(hooks)));
                }
                write_config(&registry_path, &config)?;
            }
        }
    }
    Ok(path)
}

/// Removes every Condr entry, leaving the rest of the file as it was.
pub fn uninstall(target: &HookTarget, agent: AgentKind) -> io::Result<PathBuf> {
    let Some(_transaction) = HookTransaction::open(target, agent, false)? else {
        return Ok(target.path(agent));
    };
    let path = target.path(agent);
    let Some(hooks) = agent.spec().hooks() else {
        return Ok(path);
    };
    match &hooks.format {
        HookFormat::NestedMap { .. } | HookFormat::FlatList { .. } => {
            let Some(mut root) = read_config(&path)? else {
                return Ok(path);
            };
            if let Some(map) = root.get_mut("hooks").and_then(Value::as_object_mut) {
                strip_ours(map, agent, target);
                map.retain(|_, items| items.as_array().is_none_or(|items| !items.is_empty()));
            }
            if root
                .get("hooks")
                .and_then(Value::as_object)
                .is_some_and(serde_json::Map::is_empty)
                // MiniMax Code takes a file of its own without `hooks` for a broken one.
                && !hooks.opt_in()
            {
                root.as_object_mut()
                    .expect("read_config checked")
                    .remove("hooks");
            }
            write_config(&path, &root)?;
        }
        HookFormat::TomlArray { .. } => {
            if !path.try_exists()? {
                return Ok(path);
            }
            let mut document = read_toml(&path)?;
            let tables = toml_hooks(&path, &mut document)?;
            tables.retain(|table| !toml_is_ours(table, agent, target));
            if tables.is_empty() {
                document.remove("hooks");
            }
            write_file(&path, document.to_string().as_bytes())?;
        }
        HookFormat::Plugin { .. } => {
            let manifest = manifest_path(&path);
            check_owned(&path, &marker(agent))?;
            check_manifest(&manifest)?;
            // A disabled/enabled preference still belongs to the user, as do other files.
            for file in [&path, &manifest] {
                if file.exists() {
                    std::fs::remove_file(file)?;
                }
            }
        }
        HookFormat::Script { registry, .. } => {
            check_owned(&path, &marker(agent))?;
            let registry = registry
                .map(|registry| registry_config(target, hooks, registry))
                .transpose()?;
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            if let Some((registry_path, mut config)) = registry {
                config["plugin"]
                    .as_array_mut()
                    .expect("checked plugin list")
                    .retain(|plugin| plugin != registry_entry(hooks).as_str());
                if registry_path.exists() {
                    write_config(&registry_path, &config)?;
                }
            }
        }
    }
    Ok(path)
}

/// What marks a hook command or an owned file as Condr's, whichever `condr` wrote it.
fn marker(agent: AgentKind) -> String {
    format!(" agent-hook {} ", agent.id())
}

/// Whether `program` is a `condr` executable, wherever it lives, or the one installing,
/// so another tool's `<tool> agent-hook <agent>` command is never taken for ours.
fn is_condr(program: &str, target: &HookTarget) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    name.eq_ignore_ascii_case("condr")
        || name.eq_ignore_ascii_case("condr.exe")
        || program == target.executable()
}

/// Whether a hook command line is `[& ]condr …` or `[& ]"<path>" …`,
/// `hook_command_for_shell`'s shape, for `agent`.
fn is_our_command(command: &str, agent: AgentKind, target: &HookTarget) -> bool {
    let command = command.strip_prefix("& ").unwrap_or(command);
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => command.split_at(command.find(' ').unwrap_or(command.len())),
    };
    is_condr(program, target) && rest.starts_with(&marker(agent))
}

fn is_ours(hook: &Value, agent: AgentKind, target: &HookTarget) -> bool {
    let command = hook
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|command| is_our_command(command, agent, target));
    let exec = hook
        .get("exec")
        .and_then(Value::as_str)
        .is_some_and(|exec| is_condr(exec, target))
        && hook.get("args").and_then(Value::as_array).is_some_and(|args| {
            matches!(args.as_slice(), [first, second, ..] if first == "agent-hook" && second == agent.id())
        });
    command || exec
}

/// What Condr installs for one entry of a nested map or flat list.
fn map_item(target: &HookTarget, agent: AgentKind, hooks: &HookSpec, entry: &HookEntry) -> Value {
    let mut item = match hooks.format {
        HookFormat::NestedMap { ref shell, .. } => json!({
            "hooks": [{
                "type": "command",
                "command": target.hook_command(agent, entry.event, shell),
                "timeout": entry.timeout_secs,
            }]
        }),
        HookFormat::FlatList { exec: true, .. } => json!({
            "type": "command",
            "exec": target.executable(),
            "args": ["agent-hook", agent.id(), entry.event.name()],
            "timeoutSec": entry.timeout_secs,
        }),
        HookFormat::FlatList { exec: false, .. } => json!({
            "command": target.hook_command(agent, entry.event, &HookShell::Plain),
            "timeout": entry.timeout_secs,
        }),
        HookFormat::Plugin { .. } | HookFormat::Script { .. } | HookFormat::TomlArray { .. } => {
            unreachable!("only a map holds items")
        }
    };
    if let Some(matcher) = entry.matcher {
        item["matcher"] = json!(matcher);
    }
    item
}

fn map_state(
    target: &HookTarget,
    agent: AgentKind,
    hooks: &HookSpec,
    path: &Path,
) -> io::Result<HooksState> {
    let (HookFormat::NestedMap { events, .. } | HookFormat::FlatList { events, .. }) = hooks.format
    else {
        unreachable!("only a map holds items");
    };
    let Some(root) = read_config(path)? else {
        return Ok(HooksState::Missing);
    };
    let mut found = Vec::new();
    if let Some(map) = root.get("hooks").and_then(Value::as_object) {
        for (native, items) in map {
            for item in items.as_array().into_iter().flatten() {
                let nested = item.get("hooks").and_then(Value::as_array);
                if is_ours(item, agent, target)
                    || nested.is_some_and(|nested| {
                        nested.iter().any(|hook| is_ours(hook, agent, target))
                    })
                {
                    found.push((native.clone(), item.clone()));
                }
            }
        }
    }
    if found.is_empty() {
        return Ok(HooksState::Missing);
    }
    let mut expected: Vec<(String, Value)> = events
        .iter()
        .map(|entry| {
            (
                entry.native.to_owned(),
                map_item(target, agent, hooks, entry),
            )
        })
        .collect();
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let read = match hooks.format {
        HookFormat::FlatList { .. } => root["version"] == 1,
        _ => !hooks.opt_in() || root["enabled"] == true,
    };
    Ok(if found == expected && read {
        HooksState::Installed
    } else {
        HooksState::Outdated
    })
}

/// Turns on a file that was off, as MiniMax Code does when a hook is added in its own
/// settings: the hooks already there have not run so far, and still do not.
fn switch_on(root: &mut Value) {
    if root["enabled"] == true {
        return;
    }
    root["enabled"] = json!(true);
    let groups = root["hooks"].as_object_mut().into_iter().flatten();
    for group in groups
        .filter_map(|(_, groups)| groups.as_array_mut())
        .flatten()
    {
        let hooks = group.get_mut("hooks").and_then(Value::as_array_mut);
        for hook in hooks.into_iter().flatten().filter_map(Value::as_object_mut) {
            hook.insert("enabled".to_owned(), json!(false));
        }
    }
}

fn hooks_map(root: &mut Value) -> io::Result<&mut serde_json::Map<String, Value>> {
    let object = root
        .as_object_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "top level is not an object"))?;
    object
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "\"hooks\" is not an object"))
}

/// Drops Condr's hooks from every group of every event, and the groups that emptied.
fn strip_ours(map: &mut serde_json::Map<String, Value>, agent: AgentKind, target: &HookTarget) {
    for items in map.values_mut() {
        let Some(items) = items.as_array_mut() else {
            continue;
        };
        for item in items.iter_mut() {
            if let Some(nested) = item.get_mut("hooks").and_then(Value::as_array_mut) {
                nested.retain(|hook| !is_ours(hook, agent, target));
            }
        }
        items.retain(|item| {
            !is_ours(item, agent, target)
                && item
                    .get("hooks")
                    .and_then(Value::as_array)
                    .is_none_or(|nested| !nested.is_empty())
        });
    }
}

fn plugin(target: &HookTarget, agent: AgentKind, hooks: &HookSpec) -> Value {
    let HookFormat::Plugin { events } = hooks.format else {
        unreachable!("only a plugin is built as one");
    };
    let mut map = serde_json::Map::new();
    for entry in events {
        let command = json!({
            "type": "command",
            "command": target.hook_command(agent, entry.event, &HookShell::Plain),
            "timeout": entry.timeout_secs,
        });
        let item = match entry.matcher {
            Some(matcher) => json!({"matcher": matcher, "hooks": [command]}),
            None => command,
        };
        map.entry(entry.native)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("built as an array")
            .push(item);
    }
    json!({ "condr": map })
}

fn plugin_manifest() -> Value {
    json!({"name": "condr", "description": "Condr agent status hooks (generated by condr)"})
}

fn manifest_path(hooks: &Path) -> PathBuf {
    hooks.with_file_name("plugin.json")
}

fn check_manifest(path: &Path) -> io::Result<()> {
    if read_config(path)?.is_some_and(|value| value != plugin_manifest()) {
        return Err(invalid(path, "exists and was not written by condr"));
    }
    Ok(())
}

fn script(target: &HookTarget, agent: AgentKind, template: &str) -> String {
    template
        .replace(
            "__CONDR_EXECUTABLE__",
            &serde_json::to_string(target.executable()).expect("string serializes"),
        )
        .replace(
            "__CONDR_AGENT__",
            &serde_json::to_string(agent.id()).expect("string serializes"),
        )
        .replace("__CONDR_AGENT_MARKER__", agent.id())
}

/// How the registry's `plugin` list names the script, beside it in the same directory.
fn registry_entry(hooks: &HookSpec) -> String {
    format!("./{}", hooks.file)
}

fn registry_config(
    target: &HookTarget,
    hooks: &HookSpec,
    registry: &str,
) -> io::Result<(PathBuf, Value)> {
    let path = (hooks.dir)(target).join(registry);
    let mut root = read_config(&path)?.unwrap_or_else(|| json!({}));
    let plugins = root
        .as_object_mut()
        .expect("read_config checked")
        .entry("plugin")
        .or_insert_with(|| json!([]));
    if !plugins.is_array() {
        return Err(invalid(&path, "plugin is not an array"));
    }
    Ok((path, root))
}

/// Someone else's file at our name is theirs to keep.
fn check_owned(path: &Path, marker: &str) -> io::Result<()> {
    match std::fs::read_to_string(path) {
        Ok(contents) if !contents.contains(marker) => {
            Err(invalid(path, "exists and was not written by condr"))
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// A TOML configuration as written, or an empty one where there is none.
fn read_toml(path: &Path) -> io::Result<toml_edit::DocumentMut> {
    match std::fs::read_to_string(path) {
        Ok(text) => text.parse().map_err(|error| invalid(path, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Default::default()),
        Err(error) => Err(error),
    }
}

/// Its `[[hooks]]` array, created when absent.
fn toml_hooks<'a>(
    path: &Path,
    document: &'a mut toml_edit::DocumentMut,
) -> io::Result<&'a mut toml_edit::ArrayOfTables> {
    document
        .entry("hooks")
        .or_insert(toml_edit::Item::ArrayOfTables(Default::default()))
        .as_array_of_tables_mut()
        .ok_or_else(|| invalid(path, "hooks is not an array of tables"))
}

fn toml_hooks_ours<'a>(
    document: &'a toml_edit::DocumentMut,
    agent: AgentKind,
    target: &'a HookTarget,
) -> impl Iterator<Item = &'a toml_edit::Table> {
    document
        .get("hooks")
        .and_then(toml_edit::Item::as_array_of_tables)
        .into_iter()
        .flat_map(toml_edit::ArrayOfTables::iter)
        .filter(move |table| toml_is_ours(table, agent, target))
}

fn toml_is_ours(table: &toml_edit::Table, agent: AgentKind, target: &HookTarget) -> bool {
    table
        .get("command")
        .and_then(toml_edit::Item::as_str)
        .is_some_and(|command| is_our_command(command, agent, target))
}

/// What Condr writes for one event of a TOML hook array.
fn toml_item(
    target: &HookTarget,
    agent: AgentKind,
    entry: &HookEntry,
    keys: &TomlKeys,
) -> toml_edit::Table {
    let mut table = toml_edit::Table::new();
    if keys.named {
        table["name"] = toml_edit::value(format!("condr-{}", entry.event.name()));
    }
    table[keys.event] = toml_edit::value(entry.native);
    if let Some(matcher) = entry.matcher {
        table[keys.matcher] = toml_edit::value(matcher);
    }
    table["command"] = toml_edit::value(target.hook_command(agent, entry.event, &HookShell::Plain));
    table["timeout"] = toml_edit::value(entry.timeout_secs as i64);
    table
}

/// A table's keys and values, as written, to compare installations by.
fn toml_entry(table: &toml_edit::Table) -> Vec<(String, String)> {
    let mut entry: Vec<_> = table
        .iter()
        .map(|(key, item)| (key.to_owned(), item.to_string().trim().to_owned()))
        .collect();
    entry.sort();
    entry
}

/// `None` when the file does not exist. Anything unreadable, oversized or not a JSON
/// object is an error, so a broken file is never overwritten.
fn read_config(path: &Path) -> io::Result<Option<Value>> {
    let bytes = match std::fs::metadata(path) {
        Ok(metadata) if metadata.len() > MAX_CONFIG_BYTES => {
            return Err(invalid(path, "larger than 4 MiB"));
        }
        Ok(_) => std::fs::read(path)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|error| invalid(path, error.to_string()))?;
    if !value.is_object() {
        return Err(invalid(path, "top level is not a JSON object"));
    }
    Ok(Some(value))
}

fn write_config(path: &Path, root: &Value) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(root)?;
    text.push('\n');
    write_file(path, text.as_bytes())
}

/// Locks all files one installation edits through their actual paths. The stable order
/// also covers aliases sharing a plugin registry; one file must never be locked twice.
struct HookTransaction {
    _locks: Vec<File>,
}

impl HookTransaction {
    fn open(target: &HookTarget, agent: AgentKind, create: bool) -> io::Result<Option<Self>> {
        let Some(hooks) = agent.spec().hooks() else {
            return Ok(None);
        };
        let path = target.path(agent);
        let mut paths = vec![path.clone()];
        match hooks.format {
            HookFormat::Plugin { .. } => paths.push(manifest_path(&path)),
            HookFormat::Script {
                registry: Some(registry),
                ..
            } => paths.push((hooks.dir)(target).join(registry)),
            _ => {}
        }
        // Inspecting or removing an absent installation must not create agent folders.
        if !create {
            let mut exists = false;
            for path in &paths {
                exists |= path.try_exists()?;
            }
            if !exists {
                return Ok(None);
            }
        }
        let mut lock_paths = Vec::with_capacity(paths.len());
        for path in paths {
            let path = std::path::absolute(&path)?;
            let parent = path
                .parent()
                .ok_or_else(|| invalid(&path, "has no parent"))?;
            std::fs::create_dir_all(parent)?;
            let path = std::fs::canonicalize(parent)?.join(
                path.file_name()
                    .ok_or_else(|| invalid(&path, "must name a file"))?,
            );
            let path = match std::fs::canonicalize(&path) {
                Ok(real) => real,
                Err(error) if error.kind() == io::ErrorKind::NotFound => path,
                Err(error) => return Err(error),
            };
            let mut lock_path = path.into_os_string();
            lock_path.push(".condr-lock");
            lock_paths.push(PathBuf::from(lock_path));
        }
        lock_paths.sort();
        lock_paths.dedup();
        let mut locks = Vec::with_capacity(lock_paths.len());
        for path in lock_paths {
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)?;
            lock.lock()?;
            locks.push(lock);
        }
        Ok(Some(Self { _locks: locks }))
    }
}

/// Writes through a symlink (dotfile managers keep the real file elsewhere), replaces
/// the target atomically, and leaves an already identical file untouched so a status
/// check or a no-op uninstall never dirties the user's dotfiles.
fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let path = match std::fs::canonicalize(path) {
        Ok(real) => real,
        Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
        Err(error) => return Err(error),
    };
    if std::fs::read(&path).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    AtomicFile::new(&path, AllowOverwrite)
        .write(|file| file.write_all(bytes))
        .map_err(io::Error::from)
}

fn invalid(path: &Path, detail: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{}: {detail}", path.display()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> (HookTarget, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "condr-hooks-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let target = HookTarget::in_home(&root, "\"/opt/condr bin/condr\"".to_owned());
        (target, root)
    }

    fn read(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// The shell a nested map's command runs under; every other format's is plain.
    fn shell(agent: AgentKind) -> &'static HookShell {
        match agent.spec().hooks() {
            Some(HookSpec {
                format: HookFormat::NestedMap { shell, .. },
                ..
            }) => shell,
            _ => &HookShell::Plain,
        }
    }

    #[test]
    fn quoted_hook_paths_follow_the_cli_shell() {
        let (target, _) = target();
        let command = |agent, windows, choice| {
            target.hook_command_for_shell(
                agent,
                AgentEventKind::Stop,
                shell(agent),
                windows,
                choice,
            )
        };
        for choice in [None, Some("pwsh"), Some("PowerShell"), Some("unknown")] {
            assert_eq!(
                command(AgentKind::Grok, true, choice),
                "& \"/opt/condr bin/condr\" agent-hook grok stop"
            );
            assert_eq!(
                command(AgentKind::Grok, false, choice),
                "\"/opt/condr bin/condr\" agent-hook grok stop"
            );
        }
        for choice in ["bash", "gitbash", "git-bash", "cmd", " CMD.EXE "] {
            assert_eq!(
                command(AgentKind::Grok, true, Some(choice)),
                "\"/opt/condr bin/condr\" agent-hook grok stop"
            );
        }
        assert_eq!(
            command(AgentKind::Codex, true, Some("bash")),
            "& \"/opt/condr bin/condr\" agent-hook codex stop",
            "GROK_SHELL does not select Codex's shell"
        );
        for agent in [AgentKind::Claude, AgentKind::Cursor, AgentKind::Antigravity] {
            assert_eq!(
                command(agent, true, None),
                format!("\"/opt/condr bin/condr\" agent-hook {} stop", agent.id())
            );
        }
        let target = HookTarget {
            command: "condr".into(),
            ..target
        };
        assert_eq!(
            target.hook_command_for_shell(
                AgentKind::Grok,
                AgentEventKind::Stop,
                shell(AgentKind::Grok),
                true,
                None
            ),
            "condr agent-hook grok stop"
        );
    }

    #[test]
    fn only_a_condr_executable_makes_an_agent_hook_ours() {
        let (target, _) = target();
        let ours =
            |command: &str| is_ours(&json!({ "command": command }), AgentKind::Claude, &target);
        assert!(ours("condr agent-hook claude stop"));
        assert!(ours("\"/old/condr\" agent-hook claude stop"));
        assert!(ours(
            "& \"C:\\Program Files\\Condr\\condr.exe\" agent-hook claude stop"
        ));
        assert!(!ours("cmux agent-hook claude stop"));
        assert!(!ours("\"/opt/condr bin/condr-dev\" agent-hook claude stop"));
        assert!(!ours("notify condr agent-hook claude stop"));
        assert!(!ours("condr agent-hook codex stop"));
        let exec = |exec: &str| {
            is_ours(
                &json!({ "exec": exec, "args": ["agent-hook", "claude", "stop"] }),
                AgentKind::Claude,
                &target,
            )
        };
        assert!(exec("/opt/condr bin/condr"));
        assert!(!exec("/usr/local/bin/cmux"));
        // Whatever the installing executable is called, its own hooks are ours.
        let renamed = HookTarget {
            command: "\"/opt/tools/renamed\"".to_owned(),
            ..target.clone()
        };
        assert!(is_ours(
            &json!({ "command": "\"/opt/tools/renamed\" agent-hook claude stop" }),
            AgentKind::Claude,
            &renamed,
        ));
        assert!(is_ours(
            &json!({ "exec": "/opt/tools/renamed", "args": ["agent-hook", "claude", "stop"] }),
            AgentKind::Claude,
            &renamed,
        ));
    }

    #[test]
    fn install_is_idempotent_preserves_user_hooks_and_uninstall_leaves_only_theirs() {
        let (target, root) = target();
        let path = target.path(AgentKind::Claude);
        assert_eq!(
            state(&target, AgentKind::Claude).unwrap(),
            HooksState::Missing
        );

        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let user = json!({
            "model": "opus",
            "hooks": {
                "Stop": [{"hooks": [
                    {"type": "command", "command": "notify-send done"},
                    {"type": "command", "command": "condr-dev agent-hook claude stop"}
                ]}],
                "PreToolUse": [{"matcher": "Bash", "hooks": [
                    {"type": "command", "command": "lint"},
                    {"type": "command", "command": "\"/old/condr\" agent-hook claude tool-start"}
                ]}]
            }
        });
        std::fs::write(&path, user.to_string()).unwrap();
        // An older condr's entry counts as ours, but not as current.
        assert_eq!(
            state(&target, AgentKind::Claude).unwrap(),
            HooksState::Outdated
        );

        assert_eq!(install(&target, AgentKind::Claude).unwrap(), path);
        assert_eq!(
            state(&target, AgentKind::Claude).unwrap(),
            HooksState::Installed
        );
        let once = read(&path);
        install(&target, AgentKind::Claude).unwrap();
        assert_eq!(read(&path), once, "a second install changes nothing");

        assert_eq!(once["model"], "opus");
        // The user's key order survives; a no-op rewrite would show up as a dotfile diff.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.find("\"model\"").unwrap() < text.find("\"hooks\"").unwrap());
        assert!(text.find("\"Stop\"").unwrap() < text.find("\"PreToolUse\"").unwrap());
        let stop = once["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[0]["hooks"][0]["command"], "notify-send done");
        assert_eq!(
            stop[1]["hooks"][0]["command"],
            "\"/opt/condr bin/condr\" agent-hook claude stop"
        );
        assert_eq!(stop[1]["hooks"][0]["timeout"], 5);
        let pre = once["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(
            pre[0]["hooks"].as_array().unwrap().len(),
            1,
            "old condr entry gone"
        );
        assert_eq!(pre[0]["matcher"], "Bash");
        assert_eq!(
            once["hooks"]["Notification"][0]["matcher"],
            "permission_prompt|elicitation_dialog"
        );
        assert!(once["hooks"]["SessionStart"][0].get("matcher").is_none());
        let Some(HookSpec {
            format: HookFormat::NestedMap { events, .. },
            ..
        }) = AgentKind::Claude.spec().hooks()
        else {
            unreachable!("Claude's hooks are a nested map");
        };
        assert_eq!(
            once["hooks"].as_object().unwrap().len(),
            events
                .iter()
                .map(|entry| entry.native)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        );

        assert_eq!(uninstall(&target, AgentKind::Claude).unwrap(), path);
        let after = read(&path);
        assert_eq!(after["model"], "opus");
        assert_eq!(after["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(
            after["hooks"]["Stop"][0]["hooks"][1]["command"], "condr-dev agent-hook claude stop",
            "another tool's agent-hook survives"
        );
        assert_eq!(
            after["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "lint"
        );
        assert!(after["hooks"].get("SessionStart").is_none());
        assert_eq!(
            state(&target, AgentKind::Claude).unwrap(),
            HooksState::Missing
        );

        // Uninstalling everything that was ours alone removes the hooks object too.
        install(&target, AgentKind::Codex).unwrap();
        let codex = target.path(AgentKind::Codex);
        assert!(read(&codex)["hooks"]["Interrupt"].is_array());
        uninstall(&target, AgentKind::Codex).unwrap();
        assert_eq!(read(&codex), json!({}));
        std::fs::remove_dir_all(root).unwrap();
    }
}
