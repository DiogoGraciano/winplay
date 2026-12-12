//! Gerador de prints reais das telas do Winplay para a documentação VitePress.
//!
//! Usa dados de demonstração sanitizados (sem tocar em discos ou arquivos do usuário)
//! e o renderer headless nativo do GPUI. Execute sob demanda com:
//!
//!   cargo test -p winplay-gui screenshots::generate -- --ignored --nocapture

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AppContext as _, Entity, HeadlessAppContext, px, size};
use gpui_component::Root;
use uuid::Uuid;
use winplay_core::config::{Config, EXAMPLE, EspMode, Jogo, Modo, Perfil, Retorno, Senha, Shell};
use winplay_core::doctor::{Check, Status};
use winplay_core::plan::{self, PlanOptions};
use winplay_core::state::{DiscoState, Fase, ImagemState, State};
use winplay_proto::ByteSize;

use crate::app::{AppView, Screen};
use crate::disks::{DiskEntry, PartitionEntry};
use crate::doctor_view::DoctorView;
use crate::env::set_config_path;
use crate::form::FormValues;
use crate::games_view::GamesView;
use crate::home_view::HomeView;
use crate::i18n::t;
use crate::install_view::InstallView;
use crate::test_plans;
use crate::theme;
use crate::wizard::Wizard;

const LINUX_DISK_ID: &str = "/dev/disk/by-id/nvme-Samsung_SSD_980_1TB_S64ANS0T000001";
const DATA_DISK_ID: &str = "/dev/disk/by-id/ata-SSD_256GB_DEMO_0002";
const GAME_DISK_ID: &str = "/dev/disk/by-id/nvme-WD_BLACK_SN850X_2000GB_WD000002";

fn demo_disks() -> Vec<DiskEntry> {
    vec![
        DiskEntry {
            by_id: LINUX_DISK_ID.into(),
            device: "/dev/nvme0n1".into(),
            model: Some("Samsung SSD 980 1TB".into()),
            size: ByteSize::gib(931),
            transport: Some("nvme".into()),
            removable: false,
            mounted: true,
            system_in_use: true,
            mounts: vec!["/".into(), "/boot".into(), "/home".into()],
            partitions: 2,
            partition_list: vec![],
        },
        DiskEntry {
            by_id: DATA_DISK_ID.into(),
            device: "/dev/sda".into(),
            model: Some("SSD 256GB SATA".into()),
            size: ByteSize::gib(238),
            transport: Some("sata".into()),
            removable: false,
            mounted: true,
            system_in_use: false,
            mounts: vec!["/mnt/Dados-SSD2".into()],
            partitions: 1,
            partition_list: vec![PartitionEntry {
                partuuid: "1802cf5c-95f3-4c79-8ec6-18414b3393b9".into(),
                by_partuuid: "/dev/disk/by-partuuid/1802cf5c-95f3-4c79-8ec6-18414b3393b9".into(),
                device: "/dev/sda1".into(),
                size: ByteSize::gib(238),
                fstype: Some("btrfs".into()),
                label: Some("Dados-SSD2".into()),
                mounted: true,
            }],
        },
        DiskEntry {
            by_id: GAME_DISK_ID.into(),
            device: "/dev/nvme1n1".into(),
            model: Some("WD_BLACK SN850X 2000GB".into()),
            size: ByteSize::gib(1863),
            transport: Some("nvme".into()),
            removable: false,
            mounted: false,
            system_in_use: false,
            mounts: vec![],
            partitions: 1,
            partition_list: vec![PartitionEntry {
                partuuid: "33333333-0000-4000-8000-000000000001".into(),
                by_partuuid: "/dev/disk/by-partuuid/33333333-0000-4000-8000-000000000001".into(),
                device: "/dev/nvme1n1p1".into(),
                size: ByteSize::gib(1800),
                fstype: Some("ntfs".into()),
                label: Some("Arquivos".into()),
                mounted: false,
            }],
        },
    ]
}

fn demo_config() -> Config {
    let mut cfg = Config::parse(EXAMPLE).expect("exemplo válido");
    cfg.alvo.disco = GAME_DISK_ID.into();
    cfg.alvo.modo = Modo::DiscoInteiro;
    cfg.alvo.tamanho = None;
    cfg.alvo.esp = EspMode::Nova;
    cfg.windows.iso = PathBuf::from("~/Downloads/Win11_24H2_BrazilianPortuguese_x64.iso");
    cfg.windows.edicao = "Windows 11 Pro".into();
    cfg.windows.idioma = "pt-BR".into();
    cfg.windows.teclado = "pt-BR".into();
    cfg.windows.fuso = "E. South America Standard Time".into();
    cfg.windows.usuario = "jogador".into();
    cfg.windows.senha = Senha::Prompt;
    cfg.windows.computador = Some("GAMEPC".into());
    cfg.debloat.perfil = Perfil::Gamer;
    cfg.debloat.manter = vec!["Microsoft.YourPhone".into()];
    cfg.debloat.remover = vec!["Microsoft.Paint".into()];
    cfg.jogos = vec![
        Jogo {
            nome: "pubg".into(),
            steam_id: 578080,
            processo: "TslGame".into(),
            autostart: false,
        },
        Jogo {
            nome: "apex".into(),
            steam_id: 1172470,
            processo: "r5apex".into(),
            autostart: false,
        },
    ];
    cfg.sessao.retorno = Retorno::Reboot;
    cfg.sessao.shell = Shell::Desktop;
    cfg
}

fn demo_state(fase: Fase) -> State {
    let mut particoes = BTreeMap::new();
    particoes.insert(
        "esp".into(),
        Uuid::parse_str("e85791ba-2a3c-4f15-8e70-0fe4e3186ae7").expect("uuid"),
    );
    particoes.insert(
        "target".into(),
        Uuid::parse_str("20691960-9503-4446-bea0-2fec7d7e8baf").expect("uuid"),
    );
    particoes.insert(
        "setup".into(),
        Uuid::parse_str("be87333b-96f0-485f-9013-9fd03cfbad46").expect("uuid"),
    );
    particoes.insert(
        "games".into(),
        Uuid::parse_str("a91d2e4c-7b1a-40e2-9c83-5b3f8d721011").expect("uuid"),
    );
    State {
        versao: 1,
        install_id: Uuid::parse_str("f5c991be-d9fe-4abb-80c4-3eac3414f294").expect("uuid"),
        fase,
        atualizado_em: "2026-12-12T18:30:00Z".into(),
        config_hash: "0123456789abcdef".into(),
        disco: DiscoState {
            by_id: GAME_DISK_ID.into(),
            modelo: Some("WD_BLACK SN850X 2000GB".into()),
            serial: Some("WD000002".into()),
        },
        particoes,
        esp_existente: false,
        tem_games: true,
        games_existente: false,
        imagem: ImagemState {
            iso: PathBuf::from("/home/jogador/Downloads/Win11_24H2_BrazilianPortuguese_x64.iso"),
            install_path: "sources/install.wim".into(),
            indice: 6,
            nome: "Windows 11 Pro".into(),
            esd: false,
        },
        boot_order_salva: Some(vec![0x0001]),
        setup_entry: Some(0x0002),
        checksums: BTreeMap::new(),
        erro: None,
    }
}

fn demo_checks(polkit_ok: bool) -> Vec<Check> {
    let mut checks = vec![
        Check {
            id: "helpers",
            title: "helpers privilegiados".into(),
            status: Status::Ok,
            detail: "/usr/lib/winplay e ação polkit instalados".into(),
            hint: None,
        },
        Check {
            id: "uefi",
            title: "firmware UEFI".into(),
            status: Status::Ok,
            detail: "o Linux deu boot em modo UEFI".into(),
            hint: None,
        },
        Check {
            id: "boot_order",
            title: "ordem de boot".into(),
            status: Status::Ok,
            detail: "o Linux (Boot0001 \"Linux Boot Manager\") é o primeiro".into(),
            hint: None,
        },
        Check {
            id: "tpm",
            title: "TPM 2.0".into(),
            status: Status::Ok,
            detail: "TPM 2.0 presente".into(),
            hint: None,
        },
        Check {
            id: "secure_boot",
            title: "Secure Boot".into(),
            status: Status::Info,
            detail: "suportado e ligado".into(),
            hint: None,
        },
        Check {
            id: "cpu",
            title: "processador".into(),
            status: Status::Ok,
            detail: "AMD Ryzen 7 5700X3D 8-Core Processor".into(),
            hint: None,
        },
        Check {
            id: "vmd",
            title: "Intel VMD".into(),
            status: Status::Ok,
            detail: "nenhum controlador VMD ativo".into(),
            hint: None,
        },
        Check {
            id: "rtc",
            title: "relógio da placa (RTC)".into(),
            status: Status::Ok,
            detail: "em UTC".into(),
            hint: None,
        },
        Check {
            id: "vulkan",
            title: "Vulkan (para a GUI)".into(),
            status: Status::Ok,
            detail: "driver Vulkan instalado".into(),
            hint: None,
        },
    ];
    if !polkit_ok {
        checks.push(Check {
            id: "polkit",
            title: "jogar sem senha".into(),
            status: Status::Aviso,
            detail: "o play vai pedir a senha de administrador".into(),
            hint: Some("rode `winplay doctor --fix` uma vez".into()),
        });
    }
    for (bin, path) in [
        ("lsblk", "/usr/bin/lsblk"),
        ("sgdisk", "/usr/bin/sgdisk"),
        ("wimlib-imagex", "/usr/bin/wimlib-imagex"),
        ("efibootmgr", "/usr/bin/efibootmgr"),
        ("7z", "/usr/bin/7z"),
        ("steamcmd", "/usr/bin/steamcmd"),
    ] {
        checks.push(Check {
            id: "deps",
            title: format!("dependência: {bin}"),
            status: Status::Ok,
            detail: path.into(),
            hint: None,
        });
    }
    checks
}

fn save_shot(cx: &mut HeadlessAppContext, win: gpui::AnyWindowHandle, dir: &Path, name: &str) {
    cx.run_until_parked();
    let img = cx
        .capture_screenshot(win)
        .unwrap_or_else(|e| panic!("falha ao capturar {name}: {e}"));
    let path = dir.join(name);
    img.save(&path)
        .unwrap_or_else(|e| panic!("falha ao salvar {}: {e}", path.display()));
    println!("saved: {}", path.display());
}

#[test]
#[ignore = "gera prints da interface em docs/public/screenshots"]
fn generate() {
    set_config_path(PathBuf::from("/home/jogador/.config/winplay/winplay.yaml"));

    let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/public/screenshots");
    std::fs::create_dir_all(&out_dir).expect("criar pasta de prints");

    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(theme::WinplayAssets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|app| {
        gpui_component::init(app);
        theme::init(app);
    });

    let cfg = demo_config();
    let form = FormValues::from_config(&cfg);
    let disks = demo_disks();
    let plan = test_plans::whole_disk_plan();
    let plan_text = plan::render_text(&plan);

    let launcher = Arc::new(|_: Option<String>| Ok(String::new()));
    let win = cx
        .open_window(size(px(1240.), px(900.)), |window, app| {
            let home: Entity<HomeView> = app
                .new(|_| HomeView::new_demo(Some(demo_state(Fase::Finalizado)), demo_checks(true)));
            let install: Entity<InstallView> = app.new(|_| {
                InstallView::new_demo(
                    Some(demo_state(Fase::Armado)),
                    vec![
                        "Particionando /dev/nvme1n1 (ESP, MSR, GAMEWIN, WPSETUP, GAMES)...".into(),
                        "Formatando GAMEWIN (NTFS) e WPSETUP (FAT32)...".into(),
                        "Extraindo sources/boot.wim e exportando Windows 11 Pro (índice 6)..."
                            .into(),
                        "Renderizando unattend.xml, deploy.cmd e provision.ps1...".into(),
                        "Configurando BootNext para winplay setup (Boot0002)...".into(),
                    ],
                    Some((true, t("install.armed").to_string())),
                    false,
                )
            });
            let games: Entity<GamesView> = app.new(|_| {
                let mut g = GamesView::with_data(
                    Some(Ok(cfg.clone())),
                    Some(demo_state(Fase::Finalizado)),
                    launcher,
                );
                g.set_sync_status(
                    "pubg",
                    "pronto: /mnt/GAMES/SteamLibrary/steamapps/appmanifest_578080.acf",
                );
                g
            });
            let doctor: Entity<DoctorView> = app.new(|_| DoctorView::new_demo(demo_checks(false)));
            let wizard: Entity<Wizard> = app.new(|cx| {
                Wizard::new_demo(
                    cfg.clone(),
                    form.clone(),
                    disks.clone(),
                    vec![
                        "Windows 11 Home".into(),
                        "Windows 11 Home Single Language".into(),
                        "Windows 11 Pro".into(),
                    ],
                    vec!["pt-BR".into(), "en-US".into()],
                    plan.clone(),
                    plan_text.clone(),
                    PlanOptions::default(),
                    window,
                    cx,
                )
            });
            let app_view =
                app.new(|_| AppView::new_demo(Screen::Home, home, wizard, install, games, doctor));
            app.new(|cx| Root::new(app_view, window, cx))
        })
        .expect("abrir janela headless");

    let handle: gpui::AnyWindowHandle = win.into();

    // 1) Telas principais
    save_shot(&mut cx, handle, &out_dir, "01-inicio.png");

    let screens = [
        (Screen::Install, "02-instalacao.png"),
        (Screen::Games, "03-jogos.png"),
        (Screen::Doctor, "04-diagnostico.png"),
    ];
    for (screen, file) in screens {
        cx.update_window(handle, |view, _, app| {
            let root = view.downcast::<Root>().expect("Root");
            let app_view = root
                .read(app)
                .view()
                .clone()
                .downcast::<AppView>()
                .expect("AppView");
            app_view.update(app, |a, cx| a.set_screen_static(screen, cx));
        })
        .expect("trocar tela");
        save_shot(&mut cx, handle, &out_dir, file);
    }

    // 2) Os 8 passos do Assistente
    cx.update_window(handle, |view, window, app| {
        let root = view.downcast::<Root>().expect("Root");
        let app_view = root
            .read(app)
            .view()
            .clone()
            .downcast::<AppView>()
            .expect("AppView");
        let wiz = app_view.read(app).wizard().clone();
        wiz.update(app, |w, cx| {
            w.set_demo_target(DATA_DISK_ID, Modo::DiscoInteiro, true, window, cx);
            w.set_demo_step(0, window, cx);
        });
        app_view.update(app, |a, cx| a.set_screen_static(Screen::Wizard, cx));
    })
    .expect("abrir assistente passo 1");
    save_shot(&mut cx, handle, &out_dir, "assistente-01-disco.png");

    // Passos 2 a 8 usando o SSD dedicado como destino do plano
    cx.update_window(handle, |view, window, app| {
        let root = view.downcast::<Root>().expect("Root");
        let app_view = root
            .read(app)
            .view()
            .clone()
            .downcast::<AppView>()
            .expect("AppView");
        let wiz = app_view.read(app).wizard().clone();
        wiz.update(app, |w, cx| {
            w.set_demo_target(GAME_DISK_ID, Modo::DiscoInteiro, false, window, cx);
        });
    })
    .expect("ajustar disco demo");

    let wizard_steps = [
        (1, "assistente-02-esp.png"),
        (2, "assistente-03-iso.png"),
        (3, "assistente-04-conta.png"),
        (4, "assistente-05-debloat.png"),
        (5, "assistente-06-jogos.png"),
        (6, "assistente-07-revisao.png"),
        (7, "assistente-08-confirmacao.png"),
    ];
    for (idx, file) in wizard_steps {
        cx.update_window(handle, |view, window, app| {
            let root = view.downcast::<Root>().expect("Root");
            let app_view = root
                .read(app)
                .view()
                .clone()
                .downcast::<AppView>()
                .expect("AppView");
            let wiz = app_view.read(app).wizard().clone();
            wiz.update(app, |w, cx| w.set_demo_step(idx, window, cx));
        })
        .expect("mudar passo");
        save_shot(&mut cx, handle, &out_dir, file);
    }
}
