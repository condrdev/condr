//! How busy this machine's GPUs are. No library covers every vendor without a dependency,
//! so each platform is asked the way it answers without one: `ioreg` on macOS;
//! `nvidia-smi`, which comes with NVIDIA's driver, elsewhere; then the kernel's own files
//! for AMD on Linux, and the counters behind Task Manager on Windows.
//!
//! shortcut: an Intel GPU on Linux is not shown, since its load needs root or a perf
//! event; add it if someone asks.

#[cfg(windows)]
mod counters;

use crate::protocol::GpuStatus;
#[cfg(any(not(target_os = "macos"), test))]
use crate::protocol::UsedOf;
use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Longer than `nvidia-smi` takes to wake a sleeping GPU.
const TOOL_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) fn gpus() -> Vec<GpuStatus> {
    #[cfg(target_os = "macos")]
    return output(
        "/usr/sbin/ioreg",
        &["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"],
    )
    .map(|text| from_ioreg(&text))
    .unwrap_or_default();

    #[cfg(not(target_os = "macos"))]
    {
        let mut gpus = output(
            "nvidia-smi",
            &[
                "--query-gpu=name,utilization.gpu,memory.used,memory.total",
                "--format=csv,noheader,nounits",
            ],
        )
        .map(|text| from_nvidia_smi(&text))
        .unwrap_or_default();
        #[cfg(target_os = "linux")]
        gpus.extend(from_amdgpu(std::path::Path::new("/sys/class/drm")));
        // The counters name no GPU and count NVIDIA's too.
        #[cfg(windows)]
        if gpus.is_empty() {
            gpus.extend(counters::busiest());
        }
        gpus
    }
}

/// What a tool that ends by itself printed; `None` when it is not installed, failed or
/// hung.
fn output(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // The Server runs without a console; a console child would pop up a window.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut tree = crate::ProcessTree::spawn(&mut command).ok()?;
    let mut stdout = tree.child().stdout.take()?;
    // Read as it runs: a full pipe would stop it.
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stdout.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let status = tree.wait_for(TOOL_TIMEOUT).ok()??;
    status.success().then(|| reader.join().ok()).flatten()
}

/// Each GPU's entry starts with `+-o`; its load is one of `"PerformanceStatistics"`, and an
/// entry without one says nothing. The memory is the machine's own, shared.
#[cfg(any(target_os = "macos", test))]
fn from_ioreg(text: &str) -> Vec<GpuStatus> {
    let after = |entry: &str, key: &str, end: fn(char) -> bool| {
        let value = &entry[entry.find(key)? + key.len()..];
        Some(value.split(end).next()?.to_owned())
    };
    text.split("+-o ")
        .filter_map(|entry| {
            let percent = after(entry, "\"Device Utilization %\"=", |c| !c.is_ascii_digit())?;
            Some(GpuStatus {
                name: after(entry, "\"model\" = \"", |c| c == '"').unwrap_or_default(),
                percent: percent.parse().ok()?,
                memory: None,
            })
        })
        .collect()
}

/// `NVIDIA GeForce RTX 4090, 38, 4096, 24564` per GPU, in MiB; a GPU that shares the
/// machine's memory says `[N/A]` for it.
#[cfg(any(not(target_os = "macos"), test))]
fn from_nvidia_smi(text: &str) -> Vec<GpuStatus> {
    let mebibytes = |text: &str| Some(text.trim().parse::<u64>().ok()? << 20);
    text.lines()
        .filter_map(|line| {
            let mut fields = line.rsplitn(4, ',');
            let (total, used) = (fields.next()?, fields.next()?);
            Some(GpuStatus {
                percent: fields.next()?.trim().parse().ok()?,
                name: fields.next()?.trim().to_owned(),
                memory: mebibytes(used)
                    .zip(mebibytes(total))
                    .map(|(used, total)| UsedOf { used, total }),
            })
        })
        .collect()
}

/// `drm` is `/sys/class/drm`, whose `card0/device` holds what the `amdgpu` driver knows.
#[cfg(any(target_os = "linux", all(unix, test)))]
fn from_amdgpu(drm: &std::path::Path) -> Vec<GpuStatus> {
    let mut cards: Vec<_> = std::fs::read_dir(drm)
        .into_iter()
        .flatten()
        .flatten()
        // `card0-DP-1` is a connector.
        .filter(|entry| !entry.file_name().to_string_lossy().contains('-'))
        .map(|entry| entry.path().join("device"))
        .filter(|device| device.join("gpu_busy_percent").exists())
        .collect();
    cards.sort();
    cards
        .into_iter()
        .filter_map(|device| {
            let read = |file: &str| std::fs::read_to_string(device.join(file)).ok();
            let number = |file: &str| read(file)?.trim().parse::<u64>().ok();
            let name = "AMD".to_owned();
            // Asking a sleeping GPU anything would wake it.
            if read("power/runtime_status").is_some_and(|status| status.trim() == "suspended") {
                return Some(GpuStatus {
                    name,
                    ..GpuStatus::default()
                });
            }
            Some(GpuStatus {
                name,
                percent: number("gpu_busy_percent")? as u32,
                memory: number("mem_info_vram_used")
                    .zip(number("mem_info_vram_total"))
                    .map(|(used, total)| UsedOf { used, total }),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioreg_names_each_gpu_and_its_load() {
        let text = r#"+-o AGXAcceleratorG18G  <class AGXAcceleratorG18G, id 0x100000446>
    {
      "PerformanceStatistics" = {"In use system memory"=68681728,"Tiler Utilization %"=1,"Device Utilization %"=38,"SplitSceneCount"=0}
      "model" = "Apple M6"
      "gpu-core-count" = 12
    }

+-o Nameless  <class IOAccelerator, id 0x1>
    {
      "PerformanceStatistics" = {"Device Utilization %"=100}
    }
+-o Silent  <class IOAccelerator, id 0x2>
    {
      "model" = "Says nothing"
    }
"#;
        let found = from_ioreg(text);
        let gpus: Vec<_> = found.iter().map(|gpu| (&*gpu.name, gpu.percent)).collect();
        assert_eq!(gpus, [("Apple M6", 38), ("", 100)]);
        assert!(from_ioreg("").is_empty());
    }

    #[test]
    fn nvidia_smi_lists_a_gpu_per_line() {
        let gpus = from_nvidia_smi(
            "NVIDIA GeForce RTX 4090, 38, 4096, 24564\r\n\
             NVIDIA GH200, 480GB, 7, [N/A], [N/A]\n\
             Broken, [N/A], 1, 2\n\n",
        );
        assert_eq!(
            gpus,
            [
                GpuStatus {
                    name: "NVIDIA GeForce RTX 4090".into(),
                    percent: 38,
                    memory: Some(UsedOf {
                        used: 4096 << 20,
                        total: 24564 << 20,
                    }),
                },
                GpuStatus {
                    name: "NVIDIA GH200, 480GB".into(),
                    percent: 7,
                    memory: None,
                },
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn amdgpus_files_give_its_load_and_a_sleeping_one_is_not_read() {
        let drm = std::env::temp_dir().join(format!("condr-drm-{}", std::process::id()));
        let card = |name: &str, files: &[(&str, &str)]| {
            let device = drm.join(name).join("device");
            std::fs::create_dir_all(device.join("power")).unwrap();
            for (file, text) in files {
                std::fs::write(device.join(file), text).unwrap();
            }
        };
        card(
            "card0",
            &[
                ("gpu_busy_percent", "42\n"),
                ("mem_info_vram_used", "1024\n"),
                ("mem_info_vram_total", "4096\n"),
                ("power/runtime_status", "active\n"),
            ],
        );
        card(
            "card1",
            &[
                ("gpu_busy_percent", "99\n"),
                ("power/runtime_status", "suspended\n"),
            ],
        );
        card("card0-DP-1", &[("gpu_busy_percent", "1\n")]);
        card("card2", &[]);
        let gpus: Vec<_> = from_amdgpu(&drm)
            .into_iter()
            .map(|gpu| (gpu.percent, gpu.memory.map(|memory| memory.free())))
            .collect();
        std::fs::remove_dir_all(&drm).unwrap();
        assert_eq!(gpus, [(42, Some(3072)), (0, None)]);
    }

    #[test]
    fn a_tool_that_is_missing_or_fails_says_nothing() {
        assert_eq!(output("condr-no-such-tool", &[]), None);
        #[cfg(unix)]
        {
            assert_eq!(output("sh", &["-c", "echo 1; exit 1"]), None);
            assert_eq!(output("sh", &["-c", "echo 1"]).as_deref(), Some("1\n"));
        }
    }
}
