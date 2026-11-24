//! Planner com fixtures de `lsblk` (spec, seção 13): dado um disco fixo, o plano e a
//! lista exata de comandos são os esperados.

use std::path::Path;

use winplay_core::Env;
use winplay_core::config::Config;
use winplay_core::exec::Output;
use winplay_core::exec::fake::{FakeHost, ScriptedExecutor};
use winplay_core::plan::{
    self, ConfirmError, Confirmation, EspPlan, Plan, PlanOptions, SequentialIds, confirm,
};
use winplay_core::stage::iso::{ImageKind, IsoError, IsoInfo, IsoInspector, WimImage};
use winplay_proto::{ByteSize, Role};

const LINUX_DISK: &str = "/dev/disk/by-id/nvme-Samsung_SSD_980_1TB_S64ANS0T000001";
const SECOND_DISK: &str = "/dev/disk/by-id/nvme-WD_BLACK_SN850X_2000GB_WD000002";
const USB_DISK: &str = "/dev/disk/by-id/usb-Generic_Flash_Disk_0001-0:0";
const BACKUP_PARTUUID: &str = "22222222-0000-4000-8000-000000000001";

fn lsblk_fixture() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/lsblk/workstation.json"
    );
    std::fs::read_to_string(path).expect("fixture de lsblk")
}

fn host() -> FakeHost {
    FakeHost::new()
        .link(LINUX_DISK, "/dev/nvme0n1")
        .link(SECOND_DISK, "/dev/nvme1n1")
        .link(USB_DISK, "/dev/sda")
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

fn exec() -> ScriptedExecutor {
    ScriptedExecutor::new()
        .respond("lsblk", None, Output::ok(lsblk_fixture()))
        .respond(
            "efibootmgr",
            None,
            Output::ok("BootCurrent: 0001\nTimeout: 1 seconds\nBootOrder: 0001,0000\nBoot0000* UEFI: PXE\tPciRoot(0x0)\nBoot0001* Linux Boot Manager\tHD(1,GPT,11111111-0000-4000-8000-000000000001)/\\EFI\\systemd\\systemd-bootx64.efi\n"),
        )
}

struct FakeIso;

impl IsoInspector for FakeIso {
    fn inspect(&self, _iso: &Path) -> Result<IsoInfo, IsoError> {
        let image = |index, name: &str| WimImage {
            index,
            name: name.into(),
            architecture: Some("x86_64".into()),
            languages: vec!["pt-BR".into()],
            default_language: Some("pt-BR".into()),
            total_bytes: Some(19_000_000_000),
        };
        Ok(IsoInfo {
            install_path: "sources/install.wim".into(),
            kind: ImageKind::Wim,
            install_size: ByteSize(5_905_580_032), // 5,5 GiB
            boot_files_size: ByteSize::mib(700),
            images: vec![image(1, "Windows 11 Home"), image(2, "Windows 11 Pro")],
        })
    }
}

fn config(alvo: &str, biblioteca: &str) -> Config {
    let yaml = format!(
        "alvo:\n{alvo}\nwindows:\n  iso: /isos/win11.iso\n  edicao: Windows 11 Pro\n  usuario: jogador\n{biblioteca}"
    );
    Config::parse(&yaml).expect("config de teste")
}

fn build_with(host: &FakeHost, config: &Config, options: PlanOptions) -> Plan {
    let exec = exec();
    let env = Env { exec: &exec, host };
    let plan = plan::build(env, &FakeIso, config, options, &mut SequentialIds(0));
    // O plan nunca escreve: nenhum comando com efeito pode ter sido executado.
    assert!(
        exec.log()
            .iter()
            .all(|c| c.effect == winplay_core::exec::Effect::Probe),
        "o plan executou um comando que escreve"
    );
    plan
}

fn build(config: &Config, options: PlanOptions) -> Plan {
    build_with(&host(), config, options)
}

fn codes(plan: &Plan) -> Vec<&'static str> {
    plan.issues.iter().map(|i| i.code).collect()
}

fn commands(plan: &Plan) -> String {
    plan.commands.iter().map(|c| format!("{c}\n")).collect()
}

fn snapshot(name: &str, value: String) {
    insta::with_settings!({ snapshot_path => "../../../testdata/golden", prepend_module_to_snapshot => false }, {
        insta::assert_snapshot!(name, value);
    });
}

#[test]
fn free_space_on_second_disk_with_new_esp_and_library() {
    let alvo =
        format!("  disco: {SECOND_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: nova");
    let plan = build(
        &config(&alvo, "biblioteca:\n  particao: criar\n  tamanho: 500G\n"),
        PlanOptions::default(),
    );

    assert!(plan.is_executable(), "{:#?}", plan.issues);
    assert_eq!(
        plan.setup_size,
        ByteSize::gib(7),
        "5,5 GiB + 700 MiB + 512 MiB, arredondado"
    );
    let layout = plan.layout.as_ref().unwrap();
    let roles: Vec<_> = layout
        .new_partitions
        .iter()
        .map(|p| (p.number, p.role))
        .collect();
    assert_eq!(
        roles,
        [
            (2, Role::Esp),
            (3, Role::Msr),
            (4, Role::Target),
            (5, Role::Setup),
            (6, Role::Games)
        ]
    );
    // A WPSETUP fica logo depois da GAMEWIN (spec, seção 3).
    let target = layout.partition(Role::Target).unwrap();
    let setup = layout.partition(Role::Setup).unwrap();
    assert_eq!(setup.extent.start, target.extent.end);
    assert_eq!(target.extent.len(), ByteSize::gib(200).bytes());
    assert!(matches!(plan.esp, Some(EspPlan::Nova { .. })));
    // Um marcador por partição com sistema de arquivos, nenhum na MSR.
    assert_eq!(plan.markers.len(), 4);

    snapshot("espaco_livre_esp_nova.commands", commands(&plan));
    snapshot("espaco_livre_esp_nova.report", plan::render_text(&plan));
}

#[test]
fn free_space_on_linux_disk_with_existing_esp() {
    let alvo =
        format!("  disco: {LINUX_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: existente");
    let plan = build(&config(&alvo, ""), PlanOptions::default());

    assert!(plan.is_executable(), "{:#?}", plan.issues);
    assert_eq!(codes(&plan), ["esp.fallback"]);
    match &plan.esp {
        Some(EspPlan::Existente {
            device,
            outro_windows,
            ..
        }) => {
            assert_eq!(device, "/dev/nvme0n1p1");
            assert_eq!(*outro_windows, Some(false));
        }
        other => panic!("ESP inesperada: {other:?}"),
    }
    let roles: Vec<_> = plan
        .layout
        .as_ref()
        .unwrap()
        .new_partitions
        .iter()
        .map(|p| p.role)
        .collect();
    assert_eq!(roles, [Role::Target, Role::Setup]);
    // O marcador da ESP existente diz que a partição não é do winplay.
    let esp_marker = plan.markers.iter().find(|m| m.role == Role::Esp).unwrap();
    assert!(esp_marker.content.contains(r#""criado_por_winplay":false"#));
    snapshot("espaco_livre_esp_existente.commands", commands(&plan));
}

#[test]
fn existing_esp_with_another_windows_is_rejected_without_flag() {
    let alvo =
        format!("  disco: {LINUX_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: existente");
    let config = config(&alvo, "");
    let host = host().file("/boot/EFI/Microsoft/Boot/BCD", "bcd");

    let plan = build_with(&host, &config, PlanOptions::default());
    assert!(codes(&plan).contains(&"esp.outro_windows"));
    assert!(!plan.is_executable());

    let options = PlanOptions {
        share_esp_with_windows: true,
        ..Default::default()
    };
    let plan = build_with(&host, &config, options);
    assert!(plan.is_executable(), "{:#?}", plan.issues);
}

#[test]
fn unreadable_esp_is_a_warning_left_to_the_helper() {
    let alvo =
        format!("  disco: {LINUX_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: existente");
    let host = host().deny("/boot/EFI");
    let plan = build_with(&host, &config(&alvo, ""), PlanOptions::default());
    assert!(codes(&plan).contains(&"esp.nao_verificada"));
    assert!(plan.is_executable());
}

#[test]
fn whole_disk_in_use_is_forbidden() {
    let alvo = format!("  disco: {LINUX_DISK}\n  modo: disco-inteiro\n  esp: nova");
    let plan = build(&config(&alvo, ""), PlanOptions::default());
    assert!(codes(&plan).contains(&"disco.em_uso"));
    let message = &plan
        .issues
        .iter()
        .find(|i| i.code == "disco.em_uso")
        .unwrap()
        .message;
    assert!(
        message.contains("/dev/nvme0n1p2: montado em /home"),
        "{message}"
    );
    assert!(!plan.is_executable());
}

#[test]
fn whole_disk_requires_accepting_data_loss() {
    let alvo = format!("  disco: {SECOND_DISK}\n  modo: disco-inteiro\n  esp: nova");
    let plan = build(&config(&alvo, ""), PlanOptions::default());
    assert!(plan.is_executable(), "{:#?}", plan.issues);
    assert_eq!(codes(&plan), ["disco.perda"]);
    assert_eq!(plan.lost_partitions.len(), 1);

    let layout = plan.layout.as_ref().unwrap();
    assert!(layout.new_table);
    let numbers: Vec<_> = layout.new_partitions.iter().map(|p| p.number).collect();
    assert_eq!(numbers, [1, 2, 3, 4]);
    snapshot("disco_inteiro.commands", commands(&plan));

    let (label, size) = plan.format_target().unwrap();
    let size = size.to_string();
    let typed = Confirmation {
        label,
        size: &size,
        accept_data_loss: false,
    };
    assert_eq!(
        confirm(plan.clone(), typed).unwrap_err(),
        ConfirmError::DataLossNotAccepted
    );
    let typed = Confirmation {
        accept_data_loss: true,
        ..typed
    };
    assert!(confirm(plan, typed).is_ok());
}

#[test]
fn existing_partition_must_be_empty_or_wiped() {
    let alvo = format!(
        "  disco: {SECOND_DISK}\n  modo: particao-existente\n  particao: /dev/disk/by-partuuid/{BACKUP_PARTUUID}\n  esp: nova"
    );
    let config = config(&alvo, "");

    let plan = build(&config, PlanOptions::default());
    assert_eq!(codes(&plan), ["particao.nao_vazia"]);

    let plan = build(
        &config,
        PlanOptions {
            wipe: true,
            ..Default::default()
        },
    );
    assert!(plan.is_executable(), "{:#?}", plan.issues);
    assert_eq!(codes(&plan), ["particao.wipe"]);
    assert!(plan.destroys_data());
    let layout = plan.layout.as_ref().unwrap();
    let reused = layout.reused_target.as_ref().unwrap();
    assert_eq!(reused.number, 1);
    // Há espaço logo depois da partição, então a WPSETUP fica ao lado dela.
    let setup = layout.partition(Role::Setup).unwrap();
    assert_eq!(setup.extent.start, 2048 * 512 + reused.size);
    snapshot("particao_existente_wipe.commands", commands(&plan));
}

#[test]
fn removable_disk_needs_flag() {
    let alvo = format!("  disco: {USB_DISK}\n  modo: disco-inteiro\n  esp: nova");
    let plan = build(&config(&alvo, ""), PlanOptions::default());
    let codes = codes(&plan);
    assert!(codes.contains(&"disco.removivel"), "{codes:?}");
    assert!(
        codes.contains(&"disco.em_uso"),
        "o pendrive está montado: {codes:?}"
    );
}

#[test]
fn unstable_disk_path_is_rejected_before_touching_disks() {
    let plan = build(
        &config(
            "  disco: /dev/nvme1n1\n  modo: disco-inteiro\n  esp: nova",
            "",
        ),
        PlanOptions::default(),
    );
    assert_eq!(codes(&plan), ["config.disco"]);
    assert!(plan.disk.is_none());
}

#[test]
fn not_enough_space() {
    let alvo =
        format!("  disco: {LINUX_DISK}\n  modo: espaco-livre\n  tamanho: 900G\n  esp: existente");
    let plan = build(&config(&alvo, ""), PlanOptions::default());
    assert!(codes(&plan).contains(&"layout.sem_espaco"));
    assert!(plan.layout.is_none());
    assert!(plan.commands.is_empty());
}

#[test]
fn edition_and_language_come_from_the_iso() {
    let alvo =
        format!("  disco: {SECOND_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: nova");
    let mut config = config(&alvo, "");
    config.windows.edicao = "Windows 11 Enterprise".into();
    let plan = build(&config, PlanOptions::default());
    let issue = plan.issues.iter().find(|i| i.code == "iso.edicao").unwrap();
    assert!(
        issue.message.contains("`Windows 11 Pro`"),
        "{}",
        issue.message
    );

    config.windows.edicao = "Windows 11 Pro".into();
    config.windows.idioma = "en-US".into();
    let plan = build(&config, PlanOptions::default());
    assert_eq!(codes(&plan), ["iso.idioma"]);
}

#[test]
fn hardware_requirements_reject_the_plan() {
    let alvo =
        format!("  disco: {SECOND_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: nova");
    let host = host()
        .file("/sys/class/tpm/tpm0/tpm_version_major", "1\n")
        .file(
            "/proc/cpuinfo",
            "model name\t: Intel(R) Core(TM) i7-7700K CPU @ 4.20GHz\nflags\t: sse4_2 popcnt\n",
        );
    let plan = build_with(&host, &config(&alvo, ""), PlanOptions::default());
    assert_eq!(codes(&plan), ["hw.tpm", "hw.cpu"]);
}

#[test]
fn confirmation_checks_label_and_size() {
    let alvo =
        format!("  disco: {SECOND_DISK}\n  modo: espaco-livre\n  tamanho: 200G\n  esp: nova");
    let plan = build(&config(&alvo, ""), PlanOptions::default());
    let ok = Confirmation {
        label: "GAMEWIN",
        size: "200G",
        accept_data_loss: false,
    };

    assert!(matches!(
        confirm(
            plan.clone(),
            Confirmation {
                label: "GAMES",
                ..ok
            }
        ),
        Err(ConfirmError::LabelMismatch { .. })
    ));
    assert!(matches!(
        confirm(plan.clone(), Confirmation { size: "120G", ..ok }),
        Err(ConfirmError::SizeMismatch { .. })
    ));
    // Outra forma de escrever o mesmo tamanho também vale.
    assert!(
        confirm(
            plan.clone(),
            Confirmation {
                size: "204800M",
                ..ok
            }
        )
        .is_ok()
    );
    let confirmed = confirm(plan, ok).unwrap();
    assert!(confirmed.plan().is_executable());
}

#[test]
fn rejected_plan_cannot_be_confirmed() {
    let plan = build(
        &config(
            "  disco: /dev/nvme1n1\n  modo: disco-inteiro\n  esp: nova",
            "",
        ),
        PlanOptions::default(),
    );
    let typed = Confirmation {
        label: "GAMEWIN",
        size: "1T",
        accept_data_loss: true,
    };
    assert!(matches!(
        confirm(plan, typed),
        Err(ConfirmError::HasErrors(_))
    ));
}
