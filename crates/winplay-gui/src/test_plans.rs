//! Planos de teste, montados pelo planner de verdade com um `lsblk` fixo (o mesmo
//! `testdata/lsblk/workstation.json` dos testes do core).

use std::path::Path;

use winplay_core::Env;
use winplay_core::config::Config;
use winplay_core::exec::Output;
use winplay_core::exec::fake::{FakeHost, ScriptedExecutor};
use winplay_core::plan::{self, Plan, PlanOptions, SequentialIds};
use winplay_core::stage::iso::{ImageKind, IsoError, IsoInfo, IsoInspector, WimImage};
use winplay_proto::ByteSize;

const LINUX_DISK: &str = "/dev/disk/by-id/nvme-Samsung_SSD_980_1TB_S64ANS0T000001";
const SECOND_DISK: &str = "/dev/disk/by-id/nvme-WD_BLACK_SN850X_2000GB_WD000002";

fn host() -> FakeHost {
    FakeHost::new()
        .link(LINUX_DISK, "/dev/nvme0n1")
        .link(SECOND_DISK, "/dev/nvme1n1")
        .file("/sys/firmware/efi/fw_platform_size", "64\n")
        .file("/sys/class/tpm/tpm0/tpm_version_major", "2\n")
        .file(
            "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c",
            vec![6, 0, 0, 0, 0],
        )
        .file(
            "/proc/cpuinfo",
            "processor\t: 0\nmodel name\t: AMD Ryzen 7 5700X3D 8-Core Processor\nflags\t\t: fpu sse4_2 popcnt avx2\n",
        )
        .file("/boot/vmlinuz-linux", "kernel")
}

struct FakeIso;

impl IsoInspector for FakeIso {
    fn inspect(&self, _iso: &Path) -> Result<IsoInfo, IsoError> {
        Ok(IsoInfo {
            install_path: "sources/install.wim".into(),
            kind: ImageKind::Wim,
            install_size: ByteSize(5_905_580_032),
            boot_files_size: ByteSize::mib(700),
            images: vec![WimImage {
                index: 2,
                name: "Windows 11 Pro".into(),
                architecture: Some("x86_64".into()),
                languages: vec!["pt-BR".into()],
                default_language: Some("pt-BR".into()),
                total_bytes: Some(19_000_000_000),
            }],
        })
    }
}

fn build(alvo: &str) -> Plan {
    let lsblk = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/lsblk/workstation.json"
    ))
    .expect("fixture de lsblk");
    let exec = ScriptedExecutor::new()
        .respond("lsblk", None, Output::ok(lsblk))
        .respond(
            "efibootmgr",
            None,
            Output::ok("BootCurrent: 0001\nTimeout: 1 seconds\nBootOrder: 0001,0000\nBoot0000* UEFI: PXE\tPciRoot(0x0)\nBoot0001* Linux Boot Manager\tHD(1,GPT,11111111-0000-4000-8000-000000000001)/\\EFI\\systemd\\systemd-bootx64.efi\n"),
        );
    let host = host();
    let yaml = format!(
        "alvo:\n{alvo}\nwindows:\n  iso: /isos/win11.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n"
    );
    let config = Config::parse(&yaml).expect("config de teste");
    let env = Env {
        exec: &exec,
        host: &host,
    };
    plan::build(
        env,
        &FakeIso,
        &config,
        PlanOptions::default(),
        &mut SequentialIds(0),
    )
}

/// Espaço livre no segundo disco: executável, não apaga nada.
pub fn free_space_plan() -> Plan {
    build(&format!(
        "  disco: {SECOND_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: nova"
    ))
}

/// Disco inteiro (o segundo): executável, mas apaga partições existentes.
pub fn whole_disk_plan() -> Plan {
    build(&format!(
        "  disco: {SECOND_DISK}\n  modo: disco-inteiro\n  esp: nova"
    ))
}

/// Disco inteiro no disco do Linux: o planner recusa (em uso).
pub fn forbidden_plan() -> Plan {
    build(&format!(
        "  disco: {LINUX_DISK}\n  modo: disco-inteiro\n  esp: nova"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_have_the_expected_shape() {
        let free = free_space_plan();
        assert!(free.is_executable(), "{:#?}", free.issues);
        assert!(!free.destroys_data());
        let whole = whole_disk_plan();
        assert!(whole.is_executable(), "{:#?}", whole.issues);
        assert!(whole.destroys_data());
        assert!(!forbidden_plan().is_executable());
    }
}
