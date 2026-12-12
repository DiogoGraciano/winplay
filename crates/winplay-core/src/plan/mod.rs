//! `winplay plan`: valida e descreve exatamente o que será feito. Nunca escreve nada.
//!
//! A execução só aceita um [`ConfirmedPlan`], que só [`confirm`] constrói (spec, seção 12).

mod confirm;
mod layout;
mod report;

pub use confirm::{ConfirmError, Confirmation, ConfirmedPlan, confirm};
pub use report::render_text;

use std::path::{Path, PathBuf};

use serde::Serialize;
use uuid::Uuid;
use winplay_proto::{ByteSize, Marker, Role, paths, size::GIB};

use crate::Env;
use crate::config::{Config, EspMode, Modo};
use crate::disk::commands::{self, DiskLayout};
use crate::disk::lsblk::{self, BlockDevice, Listing};
use crate::disk::usage;
use crate::doctor::{self, Check, Status};
use crate::exec::Cmd;
use crate::issue::{self, Issue};
use crate::stage::iso::{ImageKind, IsoInfo, IsoInspector};

/// Folga da WPSETUP além do WinPE e da imagem (spec, seção 3).
pub const SETUP_SLACK: ByteSize = ByteSize::mib(512);
/// Estimativa usada quando a ISO não pôde ser lida.
pub const SETUP_FALLBACK: ByteSize = ByteSize::gib(8);
pub const ESP_NEW_SIZE: ByteSize = ByteSize::mib(300);
pub const MSR_SIZE: ByteSize = ByteSize::mib(16);
/// Espaço livre mínimo numa ESP existente para os arquivos de boot do Windows.
pub const ESP_MIN_FREE: ByteSize = ByteSize::mib(64);

/// Fonte de UUIDs, para os testes terem planos determinísticos.
pub trait IdSource {
    fn next_id(&mut self) -> Uuid;
}

pub struct RandomIds;

impl IdSource for RandomIds {
    fn next_id(&mut self) -> Uuid {
        Uuid::new_v4()
    }
}

/// 1, 2, 3... (`00000000-0000-0000-0000-000000000001` etc.).
pub struct SequentialIds(pub u128);

impl IdSource for SequentialIds {
    fn next_id(&mut self) -> Uuid {
        self.0 += 1;
        Uuid::from_u128(self.0)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct PlanOptions {
    /// Aceitar disco removível ou USB (`--allow-removable`).
    pub allow_removable: bool,
    /// Aceitar ESP existente que já tem outro Windows (`--share-esp-with-windows`).
    pub share_esp_with_windows: bool,
    /// Apagar a assinatura da partição em `particao-existente` (`--wipe`).
    pub wipe: bool,
    /// Em `disco-inteiro`, desmontar partições de dados não críticas antes de formatar (`--unmount-disk`).
    pub unmount_disk: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartitionSnapshot {
    pub number: Option<u64>,
    pub device: String,
    pub partuuid: Option<String>,
    pub start: Option<u64>,
    pub size: ByteSize,
    pub fstype: Option<String>,
    pub label: Option<String>,
    pub partlabel: Option<String>,
}

impl PartitionSnapshot {
    fn of(dev: &BlockDevice) -> Self {
        Self {
            number: dev.partn,
            device: dev.path.clone(),
            partuuid: dev.partuuid.clone(),
            start: dev.start,
            size: ByteSize(dev.size),
            fstype: dev.fstype.clone(),
            label: dev.label.clone(),
            partlabel: dev.partlabel.clone(),
        }
    }
}

/// O que o helper confere de novo antes de escrever (spec, seção 12, regras 2 e 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskIdentity {
    pub by_id: String,
    pub device: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub size: ByteSize,
    pub logical_sector_size: u64,
    pub pttype: Option<String>,
    pub ptuuid: Option<String>,
    pub partitions: Vec<PartitionSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum EspPlan {
    Nova {
        partuuid: Uuid,
    },
    Existente {
        device: String,
        partuuid: Option<String>,
        mountpoint: Option<String>,
        /// `None` quando não deu para verificar (ESP desmontada ou sem permissão).
        outro_windows: Option<bool>,
        livre: Option<ByteSize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum LibraryPlan {
    Criar {
        partuuid: Option<Uuid>,
        size: ByteSize,
    },
    Existente {
        partuuid: String,
        device: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImagePlan {
    pub iso: PathBuf,
    pub install_path: String,
    pub kind: ImageKind,
    pub index: u32,
    pub name: String,
    pub languages: Vec<String>,
    pub install_size: ByteSize,
    pub boot_files_size: ByteSize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedMarker {
    pub role: Role,
    pub partuuid: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub install_id: Uuid,
    pub modo: Modo,
    pub esp_mode: EspMode,
    pub options: PlanOptions,
    pub disk: Option<DiskIdentity>,
    pub layout: Option<DiskLayout>,
    /// `disco-inteiro`: partições que deixam de existir.
    pub lost_partitions: Vec<PartitionSnapshot>,
    pub esp: Option<EspPlan>,
    pub library: Option<LibraryPlan>,
    pub image: Option<ImagePlan>,
    pub setup_size: ByteSize,
    /// `false` quando a ISO não pôde ser lida e o tamanho é um chute.
    pub setup_size_from_iso: bool,
    pub hardware: Vec<Check>,
    pub commands: Vec<Cmd>,
    pub markers: Vec<PlannedMarker>,
    pub issues: Vec<Issue>,
}

impl Plan {
    pub fn is_executable(&self) -> bool {
        !issue::has_errors(&self.issues) && self.layout.is_some()
    }

    pub fn count(&self, severity: crate::Severity) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == severity)
            .count()
    }

    /// Label e tamanho que o usuário precisa digitar para confirmar a formatação da GAMEWIN.
    pub fn format_target(&self) -> Option<(&'static str, ByteSize)> {
        let layout = self.layout.as_ref()?;
        let size = match &layout.reused_target {
            Some(r) => r.size,
            None => layout.partition(Role::Target)?.extent.len(),
        };
        Some((Role::Target.label(), ByteSize(size)))
    }

    /// Confirmação extra exigida: partições inteiras ou dados existentes serão perdidos.
    pub fn destroys_data(&self) -> bool {
        !self.lost_partitions.is_empty()
            || self
                .layout
                .as_ref()
                .and_then(|l| l.reused_target.as_ref())
                .is_some_and(|r| r.wipe)
    }
}

/// Monta o plano. Erros não interrompem: o plano volta com a lista de problemas.
pub fn build(
    env: Env<'_>,
    iso: &dyn IsoInspector,
    config: &Config,
    options: PlanOptions,
    ids: &mut dyn IdSource,
) -> Plan {
    let mut issues = crate::config::validate(config);
    let install_id = ids.next_id();

    let hardware = hardware(env, config, &mut issues);
    drivers(env, config, &mut issues);
    let (image, info) = image(iso, config, &mut issues);
    let (setup_size, setup_size_from_iso) = match &info {
        Some(info) => (setup_size(info), true),
        None => (SETUP_FALLBACK, false),
    };

    let mut plan = Plan {
        install_id,
        modo: config.alvo.modo,
        esp_mode: config.alvo.esp,
        options,
        disk: None,
        layout: None,
        lost_partitions: Vec::new(),
        esp: None,
        library: None,
        image,
        setup_size,
        setup_size_from_iso,
        hardware,
        commands: Vec::new(),
        markers: Vec::new(),
        issues: Vec::new(),
    };
    disk(env, config, options, ids, &mut plan, &mut issues);
    plan.issues = issues;
    plan
}

fn hardware(env: Env<'_>, config: &Config, issues: &mut Vec<Issue>) -> Vec<Check> {
    let checks = vec![
        doctor::uefi(env),
        doctor::boot_order(env),
        doctor::tpm(env),
        doctor::secure_boot(env),
        doctor::cpu(env),
        doctor::vmd(env),
    ];
    for check in &checks {
        let code = match check.id {
            "uefi" => "hw.uefi",
            "boot_order" => "hw.boot_order",
            "tpm" => "hw.tpm",
            "secure_boot" => "hw.secure_boot",
            "cpu" => "hw.cpu",
            "vmd" => "hw.vmd",
            _ => "hw",
        };
        let message = format!("{}: {}", check.title, check.detail);
        let issue = match check.status {
            Status::Erro => Issue::error(code, message),
            Status::Aviso if check.id == "vmd" && config.windows.drivers.is_some() => Issue::info(
                code,
                format!("{message}; confira se `windows.drivers` tem o driver Intel RST/VMD"),
            ),
            Status::Aviso => Issue::warning(code, message),
            Status::Ok | Status::Info => continue,
        };
        issues.push(match &check.hint {
            Some(h) => issue.hint(h.clone()),
            None => issue,
        });
    }
    checks
}

fn drivers(env: Env<'_>, config: &Config, issues: &mut Vec<Issue>) {
    let Some(dir) = &config.windows.drivers else {
        return;
    };
    match env.host.read_dir(dir) {
        Ok(names) if names.iter().any(|n| n.to_lowercase().ends_with(".inf")) => {}
        Ok(_) => issues.push(
            Issue::warning(
                "drivers.sem_inf",
                format!(
                    "{} não tem arquivos .inf na raiz; o `drvload` do WinPE só carrega esses",
                    dir.display()
                ),
            )
            .field("windows.drivers"),
        ),
        Err(e) => issues.push(
            Issue::error(
                "drivers.leitura",
                format!("não foi possível ler {}: {e}", dir.display()),
            )
            .field("windows.drivers"),
        ),
    }
}

fn image(
    iso: &dyn IsoInspector,
    config: &Config,
    issues: &mut Vec<Issue>,
) -> (Option<ImagePlan>, Option<IsoInfo>) {
    let w = &config.windows;
    let info = match iso.inspect(&w.iso) {
        Ok(info) => info,
        Err(e) => {
            issues.push(Issue::error("iso.leitura", e.to_string()).field("windows.iso"));
            return (None, None);
        }
    };
    if info.kind == ImageKind::Esd {
        issues.push(Issue::warning(
            "iso.esd",
            "a ISO traz install.esd; a conversão para WIM (compressão LZMS) é lenta e pode levar dezenas de minutos",
        ));
    }
    let Some(img) = info.images.iter().find(|i| i.name == w.edicao) else {
        let names: Vec<_> = info
            .images
            .iter()
            .map(|i| format!("`{}`", i.name))
            .collect();
        issues.push(
            Issue::error(
                "iso.edicao",
                format!(
                    "a edição `{}` não existe na ISO. Disponíveis: {}",
                    w.edicao,
                    names.join(", ")
                ),
            )
            .field("windows.edicao"),
        );
        return (None, Some(info));
    };
    if let Some(arch) = &img.architecture
        && !matches!(arch.as_str(), "x86_64" | "amd64" | "x64")
    {
        issues.push(Issue::error(
            "iso.arquitetura",
            format!("a imagem é {arch}; o winplay só instala Windows x86_64"),
        ));
    }
    if img.languages.is_empty() {
        issues.push(Issue::warning(
            "iso.idioma_desconhecido",
            "a imagem não informa os idiomas",
        ));
    } else if !img
        .languages
        .iter()
        .any(|l| l.eq_ignore_ascii_case(&w.idioma))
    {
        issues.push(
            Issue::error(
                "iso.idioma",
                format!(
                    "o idioma `{}` não está na imagem ({}); o winplay não instala language packs",
                    w.idioma,
                    img.languages.join(", ")
                ),
            )
            .field("windows.idioma"),
        );
    }
    let plan = ImagePlan {
        iso: w.iso.clone(),
        install_path: info.install_path.clone(),
        kind: info.kind,
        index: img.index,
        name: img.name.clone(),
        languages: img.languages.clone(),
        install_size: info.install_size,
        boot_files_size: info.boot_files_size,
    };
    (Some(plan), Some(info))
}

/// WinPE + imagem exportada + folga, arredondado para cima em GiB.
///
/// A imagem exportada só tem o índice escolhido, mas o tamanho exato só se sabe depois
/// do export; a estimativa usa o arquivo inteiro (e 1,5× para ESD, que cresce ao virar LZX).
pub fn setup_size(info: &IsoInfo) -> ByteSize {
    let image = match info.kind {
        ImageKind::Wim => info.install_size.bytes(),
        ImageKind::Esd => info.install_size.bytes().saturating_mul(3) / 2,
    };
    let total = info.boot_files_size.bytes() + image + SETUP_SLACK.bytes();
    ByteSize(total.div_ceil(GIB) * GIB)
}

fn disk(
    env: Env<'_>,
    config: &Config,
    options: PlanOptions,
    ids: &mut dyn IdSource,
    plan: &mut Plan,
    issues: &mut Vec<Issue>,
) {
    let alvo = &config.alvo;
    let is_loop = paths::is_loop_path(&alvo.disco);
    if is_loop && !options.allow_removable {
        issues.push(
            Issue::error(
                "disco.loop",
                "disco de loop só é aceito com `--allow-removable`",
            )
            .field("alvo.disco"),
        );
        return;
    }
    if !is_loop && paths::check_disk_path(&alvo.disco).is_err() {
        return; // já reportado pela validação do config
    }
    let listing = match env
        .exec
        .run_ok(&lsblk::command())
        .map_err(|e| e.to_string())
        .and_then(|out| Listing::parse(&out).map_err(|e| e.to_string()))
    {
        Ok(l) => l,
        Err(e) => {
            issues.push(Issue::error(
                "disco.lsblk",
                format!("não foi possível listar os discos: {e}"),
            ));
            return;
        }
    };
    let device = match env.host.canonicalize(Path::new(&alvo.disco)) {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(_) => {
            issues.push(
                Issue::error("disco.inexistente", format!("{} não existe", alvo.disco))
                    .field("alvo.disco")
                    .hint("liste os discos com `ls -l /dev/disk/by-id/`"),
            );
            return;
        }
    };
    let Some(disk) = listing.find_path(&device) else {
        issues.push(
            Issue::error(
                "disco.inexistente",
                format!("{device} não aparece no lsblk"),
            )
            .field("alvo.disco"),
        );
        return;
    };
    if disk.kind != "disk" && !(is_loop && disk.kind == "loop") {
        issues.push(
            Issue::error(
                "disco.tipo",
                format!(
                    "{} é do tipo `{}`, não um disco inteiro",
                    alvo.disco, disk.kind
                ),
            )
            .field("alvo.disco"),
        );
        return;
    }
    plan.disk = Some(DiskIdentity {
        by_id: alvo.disco.clone(),
        device: disk.path.clone(),
        model: disk.model.clone(),
        serial: disk.serial.clone(),
        size: ByteSize(disk.size),
        logical_sector_size: disk.logical_sector_size(),
        pttype: disk.pttype.clone(),
        ptuuid: disk.ptuuid.clone(),
        partitions: disk.partitions().map(PartitionSnapshot::of).collect(),
    });

    let removable = disk.rm || disk.tran.as_deref() == Some("usb");
    if removable && !options.allow_removable {
        issues.push(
            Issue::error(
                "disco.removivel",
                format!("{} é removível ou USB", alvo.disco),
            )
            .field("alvo.disco")
            .hint("se é isso mesmo, rode de novo com `--allow-removable`"),
        );
    }
    if disk.ro {
        issues.push(Issue::error(
            "disco.somente_leitura",
            format!("{} é somente leitura", alvo.disco),
        ));
    }

    match alvo.modo {
        Modo::DiscoInteiro => {
            let in_use = usage::in_use(disk, &listing);
            if !in_use.is_empty() {
                let reasons: Vec<_> = in_use
                    .iter()
                    .map(|u| format!("{}: {}", u.device, u.reason))
                    .collect();
                if usage::can_unmount_all(&in_use) && options.unmount_disk {
                    issues.push(Issue::warning(
                        "disco.desmontar",
                        format!(
                            "`disco-inteiro` vai desmontar e apagar as partições de dados em uso ({})",
                            reasons.join("; ")
                        ),
                    ));
                } else if usage::can_unmount_all(&in_use) {
                    issues.push(
                        Issue::error(
                            "disco.em_uso",
                            format!(
                                "`disco-inteiro` é proibido num disco em uso ({})",
                                reasons.join("; ")
                            ),
                        )
                        .field("alvo.modo")
                        .hint(
                            "desmonte antes, marque a opção para desmontar partições de dados (`--unmount-disk`) ou use `espaco-livre`",
                        ),
                    );
                } else {
                    issues.push(
                        Issue::error(
                            "disco.em_uso",
                            format!(
                                "`disco-inteiro` é proibido num disco em uso pelo sistema ({})",
                                reasons.join("; ")
                            ),
                        )
                        .field("alvo.modo")
                        .hint("use `espaco-livre` ou `particao-existente` neste disco"),
                    );
                }
            }
            plan.lost_partitions = disk.partitions().map(PartitionSnapshot::of).collect();
            if !plan.lost_partitions.is_empty() {
                let what = match plan.lost_partitions.len() {
                    1 => "a partição atual".to_string(),
                    n => format!("as {n} partições atuais"),
                };
                issues.push(Issue::warning(
                    "disco.perda",
                    format!(
                        "`disco-inteiro` apaga {what} de {}; a confirmação vai pedir que você aceite isso",
                        alvo.disco
                    ),
                ));
            }
        }
        Modo::EspacoLivre | Modo::ParticaoExistente => match disk.pttype.as_deref() {
            Some("gpt") => {}
            Some(other) => issues.push(
                Issue::error(
                    "disco.sem_gpt",
                    format!("{} usa tabela `{other}`; o winplay só suporta GPT", alvo.disco),
                )
                .hint("converter a tabela não é feito pelo winplay; num disco sem dados, use `disco-inteiro`"),
            ),
            None => issues.push(
                Issue::error("disco.sem_gpt", format!("{} não tem tabela de partições", alvo.disco))
                    .hint("num disco vazio, use `modo: disco-inteiro`"),
            ),
        },
    }

    if alvo.esp == EspMode::Existente {
        plan.esp = existing_esp(env, disk, options, issues);
    }
    plan.library = library(config, disk, &listing, issues);

    let request = layout::Request {
        modo: alvo.modo,
        esp_new: alvo.esp == EspMode::Nova,
        target_size: alvo.tamanho,
        setup_size: plan.setup_size,
        games_size: config
            .biblioteca
            .as_ref()
            .filter(|b| b.criar())
            .and_then(|b| b.tamanho),
        target_partuuid: alvo
            .particao
            .as_deref()
            .and_then(|p| paths::parse_partuuid_path(p).ok()),
        wipe: options.wipe,
    };
    let Some(layout) = layout::plan(disk, &listing, &request, ids, issues) else {
        return;
    };

    if let Some(p) = layout.partition(Role::Esp) {
        plan.esp = Some(EspPlan::Nova {
            partuuid: p.partuuid,
        });
    }
    if let Some(LibraryPlan::Criar { partuuid, .. }) = &mut plan.library {
        *partuuid = layout.partuuid(Role::Games);
    }
    plan.commands = commands::phase2(&alvo.disco, &layout);
    plan.markers = markers(plan.install_id, &layout, plan.esp.as_ref());
    plan.layout = Some(layout);
}

fn existing_esp(
    env: Env<'_>,
    disk: &BlockDevice,
    options: PlanOptions,
    issues: &mut Vec<Issue>,
) -> Option<EspPlan> {
    let esps: Vec<&BlockDevice> = disk
        .partitions()
        .filter(|p| p.is_type(winplay_proto::partition::ESP_TYPE.guid))
        .collect();
    let esp = match esps.as_slice() {
        [esp] => *esp,
        [] => {
            issues.push(
                Issue::error(
                    "esp.nao_encontrada",
                    "`alvo.esp: existente`, mas o disco não tem ESP",
                )
                .field("alvo.esp")
                .hint("use `alvo.esp: nova`"),
            );
            return None;
        }
        many => {
            issues.push(
                Issue::error(
                    "esp.varias",
                    format!(
                        "o disco tem {} ESPs; o winplay não escolhe entre elas",
                        many.len()
                    ),
                )
                .field("alvo.esp"),
            );
            return None;
        }
    };
    if esp.fstype.as_deref() != Some("vfat") {
        issues.push(Issue::error(
            "esp.fs",
            format!(
                "a ESP {} não é FAT (fstype: {})",
                esp.path,
                esp.fstype.as_deref().unwrap_or("nenhum")
            ),
        ));
    }
    let mountpoint = esp.mounts().first().map(|m| m.to_string());
    let outro_windows = match &mountpoint {
        Some(mp) => match env
            .host
            .try_exists(&Path::new(mp).join("EFI/Microsoft/Boot/BCD"))
        {
            Ok(found) => Some(found),
            Err(e) => {
                issues.push(Issue::warning(
                    "esp.nao_verificada",
                    format!("não foi possível ler {mp} para procurar outro Windows ({e}); o helper confere antes de escrever"),
                ));
                None
            }
        },
        None => {
            issues.push(Issue::warning(
                "esp.nao_verificada",
                format!("a ESP {} não está montada; o helper procura outro Windows nela antes de escrever", esp.path),
            ));
            None
        }
    };
    if outro_windows == Some(true) {
        let issue = if options.share_esp_with_windows {
            Issue::warning(
                "esp.outro_windows",
                "a ESP já tem \\EFI\\Microsoft\\Boot\\BCD de outro Windows; com `--share-esp-with-windows`, o `uninstall` não vai conseguir desfazer a instalação com segurança",
            )
        } else {
            Issue::error(
                "esp.outro_windows",
                "a ESP já tem \\EFI\\Microsoft\\Boot\\BCD de outro Windows; o bcdboot misturaria as entradas",
            )
            .hint("use `alvo.esp: nova`, ou `--share-esp-with-windows` se aceitar que o uninstall não limpe a ESP")
        };
        issues.push(issue.field("alvo.esp"));
    }
    let livre = esp.fsavail.map(ByteSize);
    if let Some(free) = livre
        && free < ESP_MIN_FREE
    {
        issues.push(Issue::error(
            "esp.sem_espaco",
            format!(
                "a ESP tem só {} livres; o Windows precisa de pelo menos {}",
                free.human(),
                ESP_MIN_FREE.human()
            ),
        ));
    }
    issues.push(Issue::info(
        "esp.fallback",
        "na ESP do Linux, o bcdboot vai sobrescrever \\EFI\\Boot\\bootx64.efi; o winplay guarda o original na fase 4 e o restaura no finalize",
    ));
    Some(EspPlan::Existente {
        device: esp.path.clone(),
        partuuid: esp.partuuid.clone(),
        mountpoint,
        outro_windows,
        livre,
    })
}

fn library(
    config: &Config,
    disk: &BlockDevice,
    listing: &Listing,
    issues: &mut Vec<Issue>,
) -> Option<LibraryPlan> {
    let b = config.biblioteca.as_ref()?;
    if b.criar() {
        return b.tamanho.map(|size| LibraryPlan::Criar {
            partuuid: None,
            size,
        });
    }
    let partuuid = paths::parse_partuuid_path(&b.particao).ok()?.to_string();
    let Some(dev) = listing.find_partuuid(&partuuid) else {
        issues.push(
            Issue::error(
                "biblioteca.inexistente",
                format!("a partição {} não existe", b.particao),
            )
            .field("biblioteca.particao"),
        );
        return None;
    };
    if dev.fstype.as_deref() != Some("ntfs") {
        issues.push(
            Issue::error(
                "biblioteca.fs",
                format!(
                    "a biblioteca precisa ser NTFS; {} é {}",
                    dev.path,
                    dev.fstype.as_deref().unwrap_or("sem sistema de arquivos")
                ),
            )
            .field("biblioteca.particao"),
        );
    }
    let on_target_disk = disk.subtree().iter().any(|d| d.path == dev.path);
    if on_target_disk && config.alvo.modo == Modo::DiscoInteiro {
        issues.push(
            Issue::error(
                "biblioteca.disco_inteiro",
                "a biblioteca está no disco que `disco-inteiro` vai apagar",
            )
            .field("biblioteca.particao"),
        );
    }
    Some(LibraryPlan::Existente {
        partuuid,
        device: dev.path.clone(),
    })
}

fn markers(install_id: Uuid, layout: &DiskLayout, esp: Option<&EspPlan>) -> Vec<PlannedMarker> {
    let mut out = Vec::new();
    let mut push = |role: Role, partuuid: Uuid, criado: bool| {
        let marker = Marker {
            install_id,
            role,
            partuuid,
            criado_por_winplay: criado,
        };
        out.push(PlannedMarker {
            role,
            partuuid: partuuid.to_string(),
            content: marker.to_json(),
        });
    };
    if let Some(r) = &layout.reused_target {
        push(Role::Target, r.partuuid, true);
    }
    for p in layout.new_partitions.iter().filter(|p| p.role.has_marker()) {
        push(p.role, p.partuuid, true);
    }
    if let Some(EspPlan::Existente {
        partuuid: Some(p), ..
    }) = esp
        && let Ok(uuid) = Uuid::parse_str(p)
    {
        push(Role::Esp, uuid, false);
    }
    out
}
