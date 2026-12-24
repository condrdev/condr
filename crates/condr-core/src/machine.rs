//! What this machine is and how busy it is: its system, CPU, memory, GPUs and the disks
//! that hold a Workspace (ADR 0113). Read afresh each time something asks.

mod gpu;

use crate::protocol::{DiskStatus, MachineStatus, UsedOf};
use std::path::{Path, PathBuf};
use std::time::Instant;
use sysinfo::{DiskRefreshKind, Disks, MINIMUM_CPU_UPDATE_INTERVAL, System};

/// Blocks for as long as the CPU must be watched to say how busy it is, 200 ms, and for a
/// GPU's tool or a network disk that is slower. `roots` are the Workspaces'.
pub fn machine_status(roots: &[PathBuf]) -> MachineStatus {
    let mut system = System::new();
    system.refresh_cpu_usage();
    let watched = Instant::now();
    let gpus = gpu::gpus();
    let disks = Disks::new_with_refreshed_list_specifics(DiskRefreshKind::nothing().with_storage());
    let disks = disks_of(
        roots
            .iter()
            .filter_map(|root| crate::real_path(root).ok())
            .collect(),
        disks
            .iter()
            .map(|disk| {
                let total = disk.total_space();
                let used = total.saturating_sub(disk.available_space());
                (disk.mount_point(), UsedOf { used, total })
            })
            .collect(),
    );
    std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL.saturating_sub(watched.elapsed()));
    system.refresh_cpu_usage();
    system.refresh_memory();
    MachineStatus {
        os: os(),
        arch: System::cpu_arch(),
        cpu_percent: system.global_cpu_usage().round() as u32,
        memory: UsedOf {
            used: system.used_memory(),
            total: system.total_memory(),
        },
        gpus,
        disks,
    }
}

/// `macOS 27.2`, `Ubuntu 24.04`, `Windows 11 Pro`.
fn os() -> String {
    let named = |name: Option<String>| [name, System::os_version()].map(Option::unwrap_or_default);
    match std::env::consts::OS {
        // sysinfo calls it Darwin.
        "macos" => named(Some("macOS".into())).join(" "),
        "windows" => System::long_os_version().unwrap_or_else(|| "Windows".into()),
        _ => named(System::name()).join(" ").trim().to_owned(),
    }
}

/// The disks among `mounts` that hold a root, each once, the one with the least room first.
/// A root on none of them, such as a Windows network path, is left out.
fn disks_of(roots: Vec<PathBuf>, mounts: Vec<(&Path, UsedOf)>) -> Vec<DiskStatus> {
    let mut disks: Vec<DiskStatus> = Vec::new();
    for root in roots {
        let Some((mount, space)) = mounts
            .iter()
            .filter(|(mount, _)| root.starts_with(mount))
            .max_by_key(|(mount, _)| mount.components().count())
        else {
            continue;
        };
        let mount = mount.to_string_lossy();
        if disks.iter().all(|disk| disk.mount != mount) {
            disks.push(DiskStatus {
                mount: mount.into_owned(),
                space: *space,
            });
        }
    }
    disks.sort_by_key(|disk| disk.space.free());
    disks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_says_what_it_is_and_which_disk_a_workspace_is_on() {
        let here = std::env::current_dir().unwrap();
        let status = machine_status(&[here.clone(), here, "/no/such/place".into()]);
        assert!(!status.os.is_empty() && !status.arch.is_empty());
        assert!(status.cpu_percent <= 100, "{status:?}");
        assert!(status.memory.used > 0 && status.memory.used < status.memory.total);
        for gpu in &status.gpus {
            assert!(gpu.percent <= 100, "{gpu:?}");
        }
        assert!(!status.disks.is_empty(), "{status:?}");
        for disk in &status.disks {
            assert!(disk.space.used <= disk.space.total && disk.space.total > 0);
        }
    }

    #[test]
    fn a_disk_counts_once_and_the_fullest_comes_first() {
        let space = |free: u64| UsedOf {
            used: 1000 - free,
            total: 1000,
        };
        let mounts = || {
            vec![
                (Path::new("/"), space(300)),
                (Path::new("/boot"), space(1)),
                (Path::new("/data"), space(200)),
                (Path::new("/data/fast"), space(100)),
            ]
        };
        let on = |roots: &[&str]| {
            disks_of(roots.iter().map(PathBuf::from).collect(), mounts())
                .into_iter()
                .map(|disk| disk.mount)
                .collect::<Vec<_>>()
        };
        assert_eq!(on(&["/home/me/a", "/home/me/b"]), ["/"]);
        // `/database` is not on `/data`.
        assert_eq!(
            on(&["/database", "/data/a", "/data/fast/b", "/data/b"]),
            ["/data/fast", "/data", "/"]
        );
        assert!(on(&["relative"]).is_empty());
    }
}
