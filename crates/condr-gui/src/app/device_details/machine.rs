//! What a Device's machine is and how busy it is, in words.

use super::{fresh, joined};
use crate::app::outbox::Outbox;
use condr_core::protocol::{AdminRequest, GpuStatus, MachineStatus, UsedOf};
use rust_i18n::t;
use std::time::Instant;

#[derive(Default)]
pub(in crate::app) struct DeviceMachine {
    /// A request is on its way. One at a time: a disk that hangs would hold up each.
    asked: bool,
    status: Option<(MachineStatus, Instant)>,
}

impl DeviceMachine {
    pub(super) fn ask(&mut self, outbox: &mut Outbox) {
        if !self.asked {
            self.asked = outbox.call(AdminRequest::GetMachineStatus(())).is_some();
        }
    }

    /// `None`: the Server refused, or predates the question.
    pub(super) fn answered(&mut self, status: Option<MachineStatus>, now: Instant) {
        self.asked = false;
        self.status = status.map(|status| (status, now));
    }
}

/// A memory or a disk in words.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct SpaceText {
    pub(in crate::app) text: String,
    /// At least 90% is taken, which stops an Agent's work before long.
    pub(in crate::app) nearly_full: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct DiskText {
    pub(in crate::app) mount: String,
    /// `807 GB free`.
    pub(in crate::app) free: SpaceText,
    /// `807 GB free of 999 GB`.
    pub(in crate::app) free_of: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct MachineText {
    /// `Ubuntu 24.04 · x86_64`.
    pub(in crate::app) system: String,
    /// `12%`.
    pub(in crate::app) cpu: String,
    /// `18/32 GB`.
    pub(in crate::app) memory: SpaceText,
    /// `38% · VRAM 4/24 GB`, of the GPU that is busiest.
    pub(in crate::app) busiest_gpu: Option<String>,
    /// `NVIDIA GeForce RTX 4090 · 38% · VRAM 4/24 GB`, each GPU.
    pub(in crate::app) gpus: Vec<String>,
    /// The one with the least room first.
    pub(in crate::app) disks: Vec<DiskText>,
}

impl MachineText {
    /// `None` until the Server answers, which one that predates the question never does.
    pub(in crate::app) fn of(machine: &DeviceMachine, now: Instant) -> Option<Self> {
        let status = fresh(&machine.status, now)?;
        Some(Self {
            system: joined([&status.os, &status.arch]),
            cpu: format!("{}%", status.cpu_percent),
            memory: SpaceText {
                text: memory(status.memory),
                nearly_full: nearly_full(status.memory),
            },
            busiest_gpu: status
                .gpus
                .iter()
                .rev() // Of equals, the first.
                .max_by_key(|gpu| gpu.percent)
                .map(load),
            gpus: status
                .gpus
                .iter()
                .map(|gpu| joined([&gpu.name, &load(gpu)]))
                .collect(),
            disks: status
                .disks
                .iter()
                .map(|disk| {
                    let free = disk_size(disk.space.free());
                    DiskText {
                        mount: disk.mount.clone(),
                        free: SpaceText {
                            text: t!("connection.machine.free", free = free).into_owned(),
                            nearly_full: nearly_full(disk.space),
                        },
                        free_of: t!(
                            "connection.machine.free_of",
                            free = free,
                            total = disk_size(disk.space.total)
                        )
                        .into_owned(),
                    }
                })
                .collect(),
        })
    }
}

fn load(gpu: &GpuStatus) -> String {
    let vram = gpu.memory.map_or_else(String::new, |used_of| {
        t!("connection.machine.vram_used", used = memory(used_of)).into_owned()
    });
    joined([&format!("{}%", gpu.percent), &vram])
}

fn nearly_full(UsedOf { used, total }: UsedOf) -> bool {
    total > 0 && used as f64 >= total as f64 * 0.9
}

/// A memory is counted in 1024s, as it is sold.
fn memory(UsedOf { used, total }: UsedOf) -> String {
    let gigabytes = |bytes: u64| short(bytes as f64 / (1u64 << 30) as f64);
    format!("{}/{} GB", gigabytes(used), gigabytes(total))
}

/// A disk is counted in 1000s, as it is sold.
fn disk_size(bytes: u64) -> String {
    match bytes as f64 / 1e9 {
        gigabytes if gigabytes >= 999.5 => format!("{} TB", short(gigabytes / 1000.)),
        gigabytes => format!("{} GB", short(gigabytes)),
    }
}

/// `0.4`, `3.8`, `18`: a decimal only where it says something.
fn short(value: f64) -> String {
    let text = format!("{value:.*}", usize::from(value < 9.95));
    text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::super::FRESH;
    use super::*;
    use condr_core::protocol::DiskStatus;
    use std::time::Duration;

    const GIB: u64 = 1 << 30;

    fn of(used: u64, total: u64) -> UsedOf {
        UsedOf { used, total }
    }

    #[test]
    fn a_machine_reads_as_its_system_its_load_and_its_disks() {
        let now = Instant::now();
        let mut machine = DeviceMachine::default();
        assert_eq!(MachineText::of(&machine, now), None);
        let gpu = |name: &str, percent, memory| GpuStatus {
            name: name.into(),
            percent,
            memory,
        };
        let disk = |mount: &str, space| DiskStatus {
            mount: mount.into(),
            space,
        };
        machine.answered(
            Some(MachineStatus {
                os: "Ubuntu 24.04".into(),
                arch: "x86_64".into(),
                cpu_percent: 100,
                memory: of(18 * GIB, 32 * GIB),
                gpus: vec![
                    gpu("", 5, None),
                    gpu("RTX 4090", 38, Some(of(4 * GIB, 24 * GIB))),
                ],
                disks: vec![
                    disk("/", of(450_000_000_000, 500_000_000_000)),
                    disk("/data", of(800_000_000_000, 2_000_000_000_000)),
                ],
            }),
            now,
        );
        let text = MachineText::of(&machine, now).unwrap();
        assert_eq!(text.system, "Ubuntu 24.04 · x86_64");
        assert_eq!(text.cpu, "100%");
        assert_eq!(text.memory.text, "18/32 GB");
        assert!(!text.memory.nearly_full);
        assert_eq!(
            text.busiest_gpu.as_deref(),
            Some("38% · VRAM 4/24 GB"),
            "the busiest, not the first"
        );
        assert_eq!(text.gpus, ["5%", "RTX 4090 · 38% · VRAM 4/24 GB"]);
        let disks: Vec<_> = text
            .disks
            .iter()
            .map(|disk| (&*disk.free.text, disk.free.nearly_full, &*disk.free_of))
            .collect();
        assert_eq!(
            disks,
            [
                ("50 GB free", true, "50 GB free of 500 GB"),
                ("1.2 TB free", false, "1.2 TB free of 2 TB"),
            ]
        );

        let stale = now + FRESH + Duration::from_millis(1);
        assert_eq!(MachineText::of(&machine, stale), None);
        machine.answered(None, now);
        assert_eq!(MachineText::of(&machine, now), None);
    }

    #[test]
    fn sizes_are_as_short_as_they_can_be() {
        assert_eq!(memory(of(GIB * 2 / 5, 8 * GIB)), "0.4/8 GB");
        assert_eq!(memory(of(0, 24_564 << 20)), "0/24 GB");
        assert_eq!(disk_size(9_960_000_000), "10 GB");
        assert_eq!(disk_size(999_900_000_000), "1 TB");
        assert!(!nearly_full(of(0, 0)));
    }

    #[test]
    fn one_question_is_on_its_way_at_a_time() {
        let (mut outbox, sent) = Outbox::connected();
        let mut machine = DeviceMachine::default();
        machine.ask(&mut outbox);
        machine.ask(&mut outbox);
        assert_eq!(sent.try_iter().count(), 1);
        machine.answered(None, Instant::now());
        machine.ask(&mut outbox);
        assert_eq!(sent.try_iter().count(), 1);
    }
}
