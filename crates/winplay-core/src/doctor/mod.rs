//! `winplay doctor`: checagens do sistema (spec, seção 5).
//!
//! O `plan` reaproveita as checagens de hardware e firmware (spec, seção 4, regras 7 a 9).

mod cpu;

pub use cpu::{CpuInfo, cpu_supported};

use std::path::Path;

use serde::Serialize;

use crate::Env;
use crate::boot::efi;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Info,
    Aviso,
    Erro,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub title: String,
    pub status: Status,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Check {
    fn new(
        id: &'static str,
        title: impl Into<String>,
        status: Status,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            id,
            title: title.into(),
            status,
            detail: detail.into(),
            hint: None,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// Ferramenta externa, com o pacote que a traz.
struct Dependency {
    program: &'static str,
    package: &'static str,
    required: bool,
    why: &'static str,
}

const DEPENDENCIES: &[Dependency] = &[
    Dependency {
        program: "lsblk",
        package: "util-linux",
        required: true,
        why: "listar discos",
    },
    Dependency {
        program: "partx",
        package: "util-linux",
        required: true,
        why: "registrar partições novas",
    },
    Dependency {
        program: "wipefs",
        package: "util-linux",
        required: true,
        why: "conferir assinaturas",
    },
    Dependency {
        program: "udevadm",
        package: "systemd/udev",
        required: true,
        why: "esperar o udev",
    },
    Dependency {
        program: "sgdisk",
        package: "gptfdisk (Debian/Fedora: gdisk)",
        required: true,
        why: "particionar",
    },
    Dependency {
        program: "mkfs.ntfs",
        package: "ntfs-3g (Fedora: ntfsprogs)",
        required: true,
        why: "formatar NTFS",
    },
    Dependency {
        program: "mkfs.fat",
        package: "dosfstools",
        required: true,
        why: "formatar FAT32",
    },
    Dependency {
        program: "wimlib-imagex",
        package: "wimlib (Debian: wimtools; Fedora: wimlib-utils)",
        required: true,
        why: "ler e exportar a imagem do Windows",
    },
    Dependency {
        program: "efibootmgr",
        package: "efibootmgr",
        required: true,
        why: "entradas de boot UEFI",
    },
    Dependency {
        program: "pkexec",
        package: "polkit",
        required: true,
        why: "chamar o helper privilegiado",
    },
    Dependency {
        program: "udisksctl",
        package: "udisks2",
        required: true,
        why: "montar partições sem root",
    },
    Dependency {
        program: "7z",
        package: "7zip (Debian: 7zip ou p7zip-full)",
        required: true,
        why: "ler a ISO do Windows sem root",
    },
    Dependency {
        program: "steamcmd",
        package: "steamcmd",
        required: false,
        why: "baixar jogos pelo Linux (`winplay sync`)",
    },
];

pub const SECURE_BOOT_VAR: &str =
    "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";

pub fn run(env: Env<'_>) -> Vec<Check> {
    let mut checks = dependencies(env);
    checks.extend([
        helpers(env),
        uefi(env),
        boot_order(env),
        tpm(env),
        secure_boot(env),
        cpu(env),
        vmd(env),
        rtc(env),
        vulkan(env),
    ]);
    checks
}

pub fn helpers(env: Env<'_>) -> Check {
    let title = "helpers privilegiados";
    let missing = crate::helper::missing_system_files(env.host);
    if missing.is_empty() {
        Check::new(
            "helpers",
            title,
            Status::Ok,
            "/usr/lib/winplay e ação polkit instalados",
        )
    } else {
        Check::new(
            "helpers",
            title,
            Status::Erro,
            format!("faltam: {}", missing.join(", ")),
        )
        .hint("clique em \"Corrigir\" no Diagnóstico ou rode `winplay doctor --fix` (ou instale pelo pacote .deb)")
    }
}

pub fn dependencies(env: Env<'_>) -> Vec<Check> {
    DEPENDENCIES
        .iter()
        .map(|d| {
            let title = format!("dependência: {}", d.program);
            match env.host.which(d.program) {
                Some(path) => Check::new("deps", title, Status::Ok, path.display().to_string()),
                None => {
                    let status = if d.required {
                        Status::Erro
                    } else {
                        Status::Info
                    };
                    Check::new(
                        "deps",
                        title,
                        status,
                        format!("não encontrado (usado para {})", d.why),
                    )
                    .hint(format!("instale o pacote {}", d.package))
                }
            }
        })
        .collect()
}

pub fn uefi(env: Env<'_>) -> Check {
    match env.host.try_exists(Path::new("/sys/firmware/efi")) {
        Ok(true) => Check::new(
            "uefi",
            "firmware UEFI",
            Status::Ok,
            "o Linux deu boot em modo UEFI",
        ),
        _ => Check::new(
            "uefi",
            "firmware UEFI",
            Status::Erro,
            "o Linux deu boot em modo BIOS legado",
        )
        .hint("o winplay só suporta UEFI + GPT; ative o UEFI (e desative o CSM) no firmware"),
    }
}

/// A entrada que deu boot no Linux precisa ser a primeira da `BootOrder` (spec, seção 4, regra 7).
pub fn boot_order(env: Env<'_>) -> Check {
    let title = "ordem de boot";
    let out = match env.exec.run_ok(&efi::command()) {
        Ok(out) => out,
        Err(e) => {
            return Check::new(
                "boot_order",
                title,
                Status::Aviso,
                format!("não foi possível ler: {e}"),
            );
        }
    };
    let state = efi::parse(&out);
    let name = |n: u16| {
        state
            .entry(n)
            .map(|e| format!("Boot{n:04X} \"{}\"", e.label))
            .unwrap_or_else(|| format!("Boot{n:04X}"))
    };
    match (state.current, state.order.first()) {
        (Some(cur), Some(&first)) if cur == first => {
            Check::new("boot_order", title, Status::Ok, format!("o Linux ({}) é o primeiro", name(cur)))
        }
        (Some(cur), Some(&first)) => Check::new(
            "boot_order",
            title,
            Status::Erro,
            format!("o Linux deu boot por {}, mas a primeira da BootOrder é {}", name(cur), name(first)),
        )
        .hint("coloque a entrada do Linux em primeiro (no firmware ou com `efibootmgr --bootorder`); se você escolheu o Linux no menu de boot, ignore"),
        _ => Check::new("boot_order", title, Status::Aviso, "o efibootmgr não informou BootCurrent ou BootOrder"),
    }
}

pub fn tpm(env: Env<'_>) -> Check {
    let title = "TPM 2.0";
    let base = Path::new("/sys/class/tpm/tpm0");
    if !env.host.try_exists(base).unwrap_or(false) {
        return Check::new("tpm", title, Status::Erro, "nenhum TPM encontrado")
            .hint("ative o fTPM (AMD) ou PTT (Intel) no firmware; o Windows 11 exige TPM 2.0");
    }
    match env.host.read_to_string(&base.join("tpm_version_major")) {
        Ok(v) if v.trim() == "2" => Check::new("tpm", title, Status::Ok, "TPM 2.0 presente"),
        Ok(v) => Check::new(
            "tpm",
            title,
            Status::Erro,
            format!("TPM versão {}", v.trim()),
        )
        .hint("o Windows 11 exige TPM 2.0"),
        Err(_) => Check::new(
            "tpm",
            title,
            Status::Erro,
            "não foi possível ler a versão do TPM",
        )
        .hint("o kernel não expõe tpm_version_major; confira a versão do TPM no firmware"),
    }
}

/// Suporte a Secure Boot é exigido; o estado (ligado ou desligado) é só informado.
pub fn secure_boot(env: Env<'_>) -> Check {
    let title = "Secure Boot";
    match env.host.read(Path::new(SECURE_BOOT_VAR)) {
        Ok(bytes) if bytes.len() >= 5 && bytes[4] == 1 => {
            Check::new("secure_boot", title, Status::Info, "suportado e ligado")
        }
        Ok(bytes) if bytes.len() >= 5 => Check::new("secure_boot", title, Status::Info, "suportado e desligado")
            .hint("vários anti-cheats já exigem Secure Boot (ex.: Vanguard, Javelin); ligar exige que o Linux esteja assinado (shim ou sbctl)"),
        _ => Check::new("secure_boot", title, Status::Erro, "o firmware não expõe a variável SecureBoot")
            .hint("o Windows 11 exige firmware com suporte a Secure Boot"),
    }
}

pub fn cpu(env: Env<'_>) -> Check {
    let title = "processador";
    let info = match env.host.read_to_string(Path::new("/proc/cpuinfo")) {
        Ok(text) => CpuInfo::parse(&text),
        Err(e) => {
            return Check::new(
                "cpu",
                title,
                Status::Aviso,
                format!("não foi possível ler /proc/cpuinfo: {e}"),
            );
        }
    };
    let missing: Vec<&str> = ["popcnt", "sse4_2"]
        .into_iter()
        .filter(|f| !info.flags.iter().any(|x| x == f))
        .collect();
    if !missing.is_empty() {
        return Check::new(
            "cpu",
            title,
            Status::Erro,
            format!(
                "{}: faltam as instruções {}",
                info.model,
                missing.join(", ")
            ),
        )
        .hint("sem elas o Windows 11 24H2 nem dá boot");
    }
    if cpu_supported(&info.model) {
        Check::new("cpu", title, Status::Ok, info.model)
    } else {
        Check::new("cpu", title, Status::Erro, format!("{} não está na lista de processadores do Windows 11", info.model))
            .hint("a lista embutida é aproximada (crates/winplay-core/data/win11-cpus.txt); se o seu processador é suportado, avise")
    }
}

/// Intel VMD esconde o NVMe do WinPE sem driver (spec, seção 4, regra 9).
pub fn vmd(env: Env<'_>) -> Check {
    let title = "Intel VMD";
    let active = env
        .host
        .read_dir(Path::new("/sys/bus/pci/drivers/vmd"))
        .map(|names| {
            names
                .iter()
                .any(|n| n.len() == 12 && n.as_bytes()[4] == b':')
        })
        .unwrap_or(false);
    if active {
        Check::new(
            "vmd",
            title,
            Status::Aviso,
            "há um controlador Intel VMD ativo",
        )
        .hint("o WinPE não vê o NVMe sem o driver Intel RST/VMD em `windows.drivers`")
    } else {
        Check::new("vmd", title, Status::Ok, "nenhum controlador VMD ativo")
    }
}

/// O relógio da placa precisa estar em UTC dos dois lados (spec, seção 8.3).
pub fn rtc(env: Env<'_>) -> Check {
    let title = "relógio da placa (RTC)";
    let cmd = crate::exec::Cmd::probe("timedatectl", ["show", "--property=LocalRTC", "--value"]);
    match env.exec.run_ok(&cmd).map(|s| s.trim().to_string()) {
        Ok(v) if v == "no" => Check::new("rtc", title, Status::Ok, "em UTC"),
        Ok(v) if v == "yes" => Check::new("rtc", title, Status::Erro, "em hora local")
            .hint("rode `timedatectl set-local-rtc 0`; o Windows do winplay usa o RTC em UTC"),
        Ok(v) => Check::new(
            "rtc",
            title,
            Status::Aviso,
            format!("resposta inesperada do timedatectl: {v}"),
        ),
        Err(e) => Check::new(
            "rtc",
            title,
            Status::Aviso,
            format!("não foi possível consultar: {e}"),
        ),
    }
}

/// A GUI usa Vulkan; sem ele, só o CLI funciona (spec, seção 5.1).
pub fn vulkan(env: Env<'_>) -> Check {
    let title = "Vulkan (para a GUI)";
    let found = ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"]
        .iter()
        .any(|dir| {
            env.host
                .read_dir(Path::new(dir))
                .map(|names| names.iter().any(|n| n.ends_with(".json")))
                .unwrap_or(false)
        });
    if found {
        Check::new("vulkan", title, Status::Ok, "driver Vulkan instalado")
    } else {
        Check::new("vulkan", title, Status::Aviso, "nenhum driver Vulkan (ICD) encontrado")
            .hint("a GUI não abre sem Vulkan; o CLI continua funcionando. Instale o driver Vulkan da sua placa (ex.: vulkan-radeon, vulkan-intel, nvidia-utils)")
    }
}

/// Checagens que só fazem sentido com o Windows instalado.
pub fn installed(env: Env<'_>) -> Vec<Check> {
    vec![passwordless_play(env)]
}

/// O `play` sem senha depende da regra polkit do `doctor --fix` (spec, seção 11).
/// O `pkcheck` responde pelo código de saída, sem texto traduzido.
pub fn passwordless_play(env: Env<'_>) -> Check {
    let title = "jogar sem senha";
    let pid = std::process::id().to_string();
    let cmd = crate::exec::Cmd::probe(
        "pkcheck",
        ["--action-id", "org.winplay.session", "--process"],
    )
    .arg(pid);
    match env.exec.run(&cmd) {
        Ok(out) if out.success() => Check::new("polkit", title, Status::Ok, "a regra polkit libera o play"),
        // 127: a ação org.winplay.session não existe (pacote não instalado).
        Ok(out) if out.status == 127 => Check::new(
            "polkit",
            title,
            Status::Erro,
            "a ação polkit do winplay não está instalada",
        )
        .hint("instale o winplay pelo pacote (ele instala /usr/share/polkit-1/actions/org.winplay.policy)"),
        Ok(_) => Check::new("polkit", title, Status::Aviso, "o play vai pedir a senha de administrador")
            .hint("rode `winplay doctor --fix` uma vez"),
        Err(e) => Check::new("polkit", title, Status::Aviso, format!("não foi possível consultar o polkit: {e}")),
    }
}

pub fn has_errors(checks: &[Check]) -> bool {
    checks.iter().any(|c| c.status == Status::Erro)
}

/// Roda todas as checagens do sistema, incluindo as de pós-instalação quando finalizada.
pub fn run_all(env: Env<'_>, store: &crate::state::StateStore) -> Vec<Check> {
    let mut checks = run(env);
    let installed_ok = store
        .load()
        .ok()
        .flatten()
        .is_some_and(|s| s.fase == crate::state::Fase::Finalizado);
    if installed_ok {
        checks.extend(installed(env));
    }
    checks
}

#[derive(Debug, thiserror::Error)]
pub enum FixError {
    #[error(transparent)]
    Helper(#[from] crate::helper::HelperError),
    #[error(transparent)]
    State(#[from] crate::state::StateError),
}

/// Etapas emitidas por [`fix`] para CLI e GUI exibirem progresso no próprio formato/idioma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixEvent {
    InstallingHelpers,
    InstallingPolkitRule { user: String },
    RestoringBootOrder,
    BootOrderRestored { order: Vec<u16> },
}

/// `doctor --fix`: garante helpers instalados, instala a regra polkit do `play` sem senha e restaura a `BootOrder` salva.
pub fn fix(
    env: Env<'_>,
    helper: &crate::helper::Helper<'_>,
    store: &crate::state::StateStore,
    user: &str,
    on_event: &dyn Fn(FixEvent),
) -> Result<(), FixError> {
    if !crate::helper::missing_system_files(env.host).is_empty() {
        on_event(FixEvent::InstallingHelpers);
    }
    let _ = crate::helper::ensure_installed(env, &|_| {})?;
    on_event(FixEvent::InstallingPolkitRule {
        user: user.to_string(),
    });
    helper.install_polkit_rule(user)?;
    if let Some(state) = store.load()?
        && state.boot_order_salva.is_some()
    {
        on_event(FixEvent::RestoringBootOrder);
        let order = helper.bootorder(state.install_id)?;
        on_event(FixEvent::BootOrderRestored { order });
    }
    Ok(())
}
