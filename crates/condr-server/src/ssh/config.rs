//! The hosts the person's own OpenSSH configuration names, offered when adding an SSH
//! Device so it need not be typed.

use std::fs;
use std::path::{Path, PathBuf};

/// A `Host` alias from `~/.ssh/config`, with where it leads as its own blocks spell it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfiguredHost {
    pub alias: String,
    /// `[user@]hostname[:port]` from the blocks naming the alias, empty when they set none.
    /// `ssh -G` would resolve it exactly, at a process per host.
    pub target: String,
}

/// OpenSSH's own limit on nested `Include`s, which also ends a cycle.
const MAX_INCLUDE_DEPTH: usize = 16;

#[derive(Default)]
struct Entry {
    alias: String,
    user: Option<String>,
    host_name: Option<String>,
    port: Option<String>,
}

/// The literal aliases `<home>/.ssh/config` and its `Include`s name, in file order. A
/// pattern, a negation or a `Match` block names nothing one can pick, `/etc/ssh/ssh_config`
/// rarely names more than `Host *`, and a host with `User git` is a Git forge, not a Device.
pub fn configured_hosts(home: &Path) -> Vec<ConfiguredHost> {
    let mut entries = Vec::new();
    read(&home.join(".ssh").join("config"), home, 0, &mut entries);
    entries
        .into_iter()
        .filter(|entry| entry.user.as_deref() != Some("git"))
        .map(|entry| {
            let target =
                if entry.user.is_none() && entry.host_name.is_none() && entry.port.is_none() {
                    String::new()
                } else {
                    let host = entry.host_name.map_or_else(
                        || entry.alias.clone(),
                        |name| name.replace("%h", &entry.alias),
                    );
                    let host = match (&entry.port, host.contains(':')) {
                        (Some(_), true) => format!("[{host}]"),
                        _ => host,
                    };
                    let user = entry
                        .user
                        .map(|user| format!("{user}@"))
                        .unwrap_or_default();
                    let port = entry
                        .port
                        .map(|port| format!(":{port}"))
                        .unwrap_or_default();
                    format!("{user}{host}{port}")
                };
            ConfiguredHost {
                alias: entry.alias,
                target,
            }
        })
        .collect()
}

fn read(path: &Path, home: &Path, depth: usize, entries: &mut Vec<Entry>) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    // The entries the current `Host` block names; an included file starts outside any.
    let mut block: Vec<usize> = Vec::new();
    for line in text.lines() {
        let Some((keyword, arguments)) = directive(line) else {
            continue;
        };
        match keyword.to_ascii_lowercase().as_str() {
            "host" => {
                block = arguments
                    .into_iter()
                    .filter(|alias| !alias.contains(['*', '?', '!']))
                    .map(|alias| {
                        entries
                            .iter()
                            .position(|entry| entry.alias == alias)
                            .unwrap_or_else(|| {
                                entries.push(Entry {
                                    alias,
                                    ..Entry::default()
                                });
                                entries.len() - 1
                            })
                    })
                    .collect();
            }
            "match" => block.clear(),
            "include" if depth < MAX_INCLUDE_DEPTH => {
                for pattern in arguments {
                    for file in included_files(&pattern, home) {
                        read(&file, home, depth + 1, entries);
                    }
                }
            }
            field @ ("user" | "hostname" | "port") => {
                let Some(value) = arguments.into_iter().next() else {
                    continue;
                };
                for &index in &block {
                    let entry = &mut entries[index];
                    let slot = match field {
                        "user" => &mut entry.user,
                        "hostname" => &mut entry.host_name,
                        _ => &mut entry.port,
                    };
                    // As in OpenSSH, the first value a host gets is the one it keeps.
                    slot.get_or_insert_with(|| value.clone());
                }
            }
            _ => {}
        }
    }
}

/// A line's keyword and arguments as OpenSSH splits them: whitespace or one `=` after the
/// keyword, double quotes around an argument with spaces, and `#` starting a comment.
fn directive(line: &str) -> Option<(&str, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let (keyword, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    let mut arguments = Vec::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        match chars.peek() {
            None | Some('#') => break,
            Some('"') => {
                chars.next();
                arguments.push(chars.by_ref().take_while(|&c| c != '"').collect());
            }
            Some(_) => {
                let mut argument = String::new();
                while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                    argument.push(c);
                }
                arguments.push(argument);
            }
        }
    }
    Some((keyword, arguments))
}

/// The files an `Include` names, sorted as glob(3) returns them: `~` is the home
/// directory, a relative path is under `~/.ssh`, and `*` and `?` match within a name.
fn included_files(pattern: &str, home: &Path) -> Vec<PathBuf> {
    let path = match pattern.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches(['/', '\\'])),
        None if Path::new(pattern).is_absolute() => PathBuf::from(pattern),
        None => home.join(".ssh").join(pattern),
    };
    let mut found = vec![PathBuf::new()];
    for component in path.components() {
        let name = component.as_os_str();
        let Some(pattern) = name.to_str().filter(|name| name.contains(['*', '?'])) else {
            found.iter_mut().for_each(|path| path.push(name));
            continue;
        };
        let pattern: Vec<char> = pattern.chars().collect();
        found = found
            .iter()
            .flat_map(|directory| {
                let mut names: Vec<String> = fs::read_dir(directory)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    // As glob(3), a wildcard never matches a leading dot.
                    .filter(|name| pattern[0] == '.' || !name.starts_with('.'))
                    .filter(|name| matches(&pattern, &name.chars().collect::<Vec<_>>()))
                    .collect();
                names.sort();
                names.into_iter().map(|name| directory.join(name))
            })
            .collect();
    }
    found
}

fn matches(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|skip| matches(rest, &name[skip..])),
        Some(('?', rest)) => !name.is_empty() && matches(rest, &name[1..]),
        Some((c, rest)) => name.first() == Some(c) && matches(rest, &name[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(files: &[(&str, &str)]) -> PathBuf {
        let home = std::env::temp_dir().join(format!("condr-ssh-hosts-{}", uuid::Uuid::now_v7()));
        for (path, text) in files {
            let path = home.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        home
    }

    fn listed(home: &Path) -> Vec<(String, String)> {
        let hosts = configured_hosts(home);
        fs::remove_dir_all(home).unwrap();
        hosts
            .into_iter()
            .map(|host| (host.alias, host.target))
            .collect()
    }

    #[test]
    fn lists_literal_aliases_with_where_their_blocks_lead() {
        let home = home(&[(
            ".ssh/config",
            "# devices\nHost *\n  User everyone\n\nHost build gpu-?? !bastion\n  HostName=10.0.0.5\n  User rocky # me\n\
             Host \"quoted\" nas\n  Port 2222\nhost nas\n  Port 22\n  HostName %h.lan\n\
             Match host build\n  User someone\nHost v6\n  HostName ::1\n  Port 2200\n\
             Host github.com\n  User git\nHost bare\n",
        )]);
        assert_eq!(
            listed(&home),
            [
                ("build", "rocky@10.0.0.5"),
                ("quoted", "quoted:2222"),
                ("nas", "nas.lan:2222"),
                ("v6", "[::1]:2200"),
                ("bare", ""),
            ]
            .map(|(alias, target)| (alias.to_owned(), target.to_owned()))
        );
    }

    #[test]
    fn follows_includes_in_glob_order_up_to_openssh_depth() {
        let home = home(&[
            (
                ".ssh/config",
                "Include config.d/*\nInclude ~/.orb/ssh_config\nInclude self\n",
            ),
            (".ssh/config.d/b", "Host second\n"),
            (".ssh/config.d/a", "Host first\n"),
            (".ssh/config.d/.hidden", "Host hidden\n"),
            (".orb/ssh_config", "Host orb\n  User me\n"),
            (".ssh/self", "Host looped\nInclude self\n"),
        ]);
        assert_eq!(
            listed(&home),
            [
                ("first", ""),
                ("second", ""),
                ("orb", "me@orb"),
                ("looped", "")
            ]
            .map(|(alias, target)| (alias.to_owned(), target.to_owned()))
        );
    }

    #[test]
    fn no_config_lists_nothing() {
        let home = home(&[]);
        fs::create_dir_all(&home).unwrap();
        assert!(listed(&home).is_empty());
    }
}
