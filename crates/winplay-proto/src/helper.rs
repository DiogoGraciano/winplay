//! Protocolo entre o core e os helpers privilegiados (spec, seção 11).
//!
//! O core chama `pkexec <helper> <operação>` e manda os argumentos em JSON pelo
//! stdin. O helper responde com uma linha JSON ([`Response`]) no stdout. As
//! operações são fechadas: não há como pedir ao helper um comando arbitrário.
//!
//! O helper não confia em nada do que vem do usuário. Ele guarda o próprio registro
//! de cada instalação em `/var/lib/winplay/<install_id>.json` (root, 0600) e
//! confere cada pedido contra esse registro **e** contra o marcador na partição.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Role;
use crate::phase2::DiskLayout;

pub const HELPER_PATH: &str = "/usr/lib/winplay/winplay-helper";
pub const SESSION_HELPER_PATH: &str = "/usr/lib/winplay/winplay-helper-session";
pub const REGISTRY_DIR: &str = "/var/lib/winplay";
pub const MOUNT_BASE: &str = "/run/winplay";
/// Nome da entrada UEFI temporária da WPSETUP.
pub const SETUP_ENTRY_LABEL: &str = "winplay setup";

/// Partição como estava quando o plano foi feito (spec, seção 12, regra 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartitionCheck {
    pub number: u64,
    pub partuuid: Option<String>,
    /// Início em setores de 512 bytes, como no `lsblk`.
    pub start: Option<u64>,
    pub size: u64,
}

/// O disco como o plano o viu. O helper relê tudo e aborta se algo mudou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskCheck {
    pub by_id: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub size: u64,
    pub ptuuid: Option<String>,
    pub partitions: Vec<PartitionCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartitionRequest {
    pub install_id: Uuid,
    pub disk: DiskCheck,
    pub layout: DiskLayout,
    /// ESP existente que recebe um marcador com `criado_por_winplay: false`.
    pub existing_esp: Option<Uuid>,
    /// Partição NTFS existente usada como biblioteca (`biblioteca.particao`).
    #[serde(default)]
    pub existing_games: Option<Uuid>,
    /// Aceita ESP existente que já tem `\EFI\Microsoft\Boot\BCD`.
    pub share_esp_with_windows: bool,
    /// Em `disco-inteiro`, desmonta antes montagens comuns de dados (nunca o sistema Linux).
    #[serde(default)]
    pub unmount_disk: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BootTarget {
    /// A entrada temporária da WPSETUP (WinPE).
    Setup,
    /// O Windows Boot Manager da instalação, achado pelo PARTUUID da ESP.
    Windows,
}

/// Um pedido ao helper. O nome da operação também vai no argv, para aparecer em
/// logs e no diálogo do polkit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Request {
    Partition(Box<PartitionRequest>),
    Mount {
        install_id: Uuid,
        role: Role,
        read_only: bool,
    },
    Umount {
        install_id: Uuid,
        role: Role,
    },
    EspBackup {
        install_id: Uuid,
    },
    EspRestore {
        install_id: Uuid,
    },
    EfiEntry {
        install_id: Uuid,
    },
    RemoveEntry {
        install_id: Uuid,
        /// Também apaga a entrada do Windows desta instalação (`uninstall`).
        #[serde(default)]
        windows: bool,
    },
    /// Grava `winplay/session.json` no canal (GAMES, ou GAMEWIN sem GAMES) e
    /// desmonta. É a única escrita que o helper de sessão faz (spec, seção 9).
    WriteSession {
        install_id: Uuid,
        session: SessionFile,
    },
    Bootnext {
        install_id: Uuid,
        target: BootTarget,
    },
    Bootorder {
        install_id: Uuid,
    },
    DeletePartition {
        install_id: Uuid,
        role: Role,
    },
    RemoveEspDir {
        install_id: Uuid,
    },
    InstallPolkitRule {
        user: String,
    },
    /// Apaga o registro depois do `uninstall`.
    Forget {
        install_id: Uuid,
    },
}

impl Request {
    pub fn op(&self) -> &'static str {
        match self {
            Request::Partition(_) => "partition",
            Request::Mount { .. } => "mount",
            Request::Umount { .. } => "umount",
            Request::EspBackup { .. } => "esp-backup",
            Request::EspRestore { .. } => "esp-restore",
            Request::EfiEntry { .. } => "efi-entry",
            Request::RemoveEntry { .. } => "remove-entry",
            Request::WriteSession { .. } => "write-session",
            Request::Bootnext { .. } => "bootnext",
            Request::Bootorder { .. } => "bootorder",
            Request::DeletePartition { .. } => "delete-partition",
            Request::RemoveEspDir { .. } => "remove-esp-dir",
            Request::InstallPolkitRule { .. } => "install-polkit-rule",
            Request::Forget { .. } => "forget",
        }
    }

    /// Só estas o `winplay-helper-session` aceita, sem senha (spec, seção 11).
    /// `Umount` sem senha fica restrito a `Target`/`Games` para nunca desmontar a ESP do Linux.
    pub fn allowed_without_password(&self) -> bool {
        matches!(
            self,
            Request::Bootnext {
                target: BootTarget::Windows,
                ..
            } | Request::Umount {
                role: Role::Target | Role::Games,
                ..
            } | Request::WriteSession { .. }
        )
    }
}

/// Conteúdo do `session.json` que o `launcher.ps1` lê (spec, seção 8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionFile {
    pub jogo: String,
    pub steam_id: u32,
    pub processo: String,
    /// UTC, RFC 3339 (`2026-11-23T20:00:00Z`).
    pub criado_em: String,
}

impl SessionFile {
    /// Validação estrita: o helper de sessão roda como root sem senha.
    pub fn validate(&self) -> Result<(), String> {
        let slug = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        };
        let process = |s: &str| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_. ".contains(&b))
        };
        let date = self.criado_em.len() == 20
            && self.criado_em.ends_with('Z')
            && self.criado_em.as_bytes()[10] == b'T'
            && self
                .criado_em
                .bytes()
                .all(|b| b.is_ascii_digit() || b"-:TZ".contains(&b));
        if !slug(&self.jogo) {
            return Err(format!("nome de jogo inválido: `{}`", self.jogo));
        }
        if self.steam_id == 0 {
            return Err("steam_id inválido".into());
        }
        if !process(&self.processo) {
            return Err(format!("processo inválido: `{}`", self.processo));
        }
        if !date {
            return Err(format!("criado_em inválido: `{}`", self.criado_em));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Response {
    Ok { data: serde_json::Value },
    Erro { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartitionResult {
    pub created: Vec<RegisteredPartition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountResult {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryResult {
    pub entry: u16,
    pub saved_boot_order: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspBackupResult {
    /// `None`: a ESP não tinha `\EFI\Boot\bootx64.efi`.
    pub sha256: Option<String>,
}

/// Registro de root de uma instalação, em `/var/lib/winplay/<install_id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    pub install_id: Uuid,
    pub disk: DiskRecord,
    pub partitions: Vec<RegisteredPartition>,
    pub esp: Option<EspRecord>,
    /// Entrada UEFI temporária da WPSETUP.
    pub setup_entry: Option<u16>,
    /// `BootOrder` salva na fase 4, antes de qualquer mudança.
    pub saved_boot_order: Option<Vec<u16>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskRecord {
    pub by_id: String,
    pub model: Option<String>,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredPartition {
    pub role: Role,
    pub partuuid: Uuid,
    pub number: u64,
    /// `false` para partição que já existia (ESP existente, GAMEWIN reaproveitada
    /// continua `true` porque foi formatada pelo winplay).
    pub created: bool,
    /// Disco da partição, quando não é o disco alvo (biblioteca existente noutro
    /// disco). Só o modelo e o serial são conferidos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_disk: Option<DiskRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EspRecord {
    pub partuuid: Uuid,
    /// ESP que já existia (a do Linux).
    pub existing: bool,
    /// `\EFI\Microsoft` não existia antes da instalação.
    pub microsoft_dir_created: bool,
    /// Hash do `\EFI\Boot\bootx64.efi` original, se havia um.
    pub fallback_sha256: Option<String>,
    /// O backup do fallback já foi feito (mesmo que não houvesse arquivo).
    pub fallback_backed_up: bool,
}

impl Registry {
    pub fn partition(&self, role: Role) -> Option<&RegisteredPartition> {
        self.partitions.iter().find(|p| p.role == role)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_with_op_tag() {
        let req = Request::Mount {
            install_id: Uuid::from_u128(1),
            role: Role::Setup,
            read_only: false,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.starts_with(r#"{"op":"mount""#), "{json}");
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), req);
        assert_eq!(req.op(), "mount");
    }

    #[test]
    fn only_bootnext_to_windows_and_umount_skip_the_password() {
        let id = Uuid::from_u128(1);
        assert!(
            Request::Bootnext {
                install_id: id,
                target: BootTarget::Windows
            }
            .allowed_without_password()
        );
        assert!(
            !Request::Bootnext {
                install_id: id,
                target: BootTarget::Setup
            }
            .allowed_without_password()
        );
        assert!(
            Request::Umount {
                install_id: id,
                role: Role::Games,
            }
            .allowed_without_password()
        );
        assert!(
            Request::Umount {
                install_id: id,
                role: Role::Target,
            }
            .allowed_without_password()
        );
        assert!(
            !Request::Umount {
                install_id: id,
                role: Role::Esp,
            }
            .allowed_without_password()
        );
        assert!(
            !Request::Umount {
                install_id: id,
                role: Role::Setup,
            }
            .allowed_without_password()
        );
        assert!(!Request::EspRestore { install_id: id }.allowed_without_password());
    }

    #[test]
    fn session_file_is_strictly_validated() {
        let ok = SessionFile {
            jogo: "pubg".into(),
            steam_id: 578080,
            processo: "TslGame".into(),
            criado_em: "2026-11-23T20:00:00Z".into(),
        };
        assert!(ok.validate().is_ok());
        assert!(
            SessionFile {
                jogo: "../x".into(),
                ..ok.clone()
            }
            .validate()
            .is_err()
        );
        assert!(
            SessionFile {
                processo: "a\\b".into(),
                ..ok.clone()
            }
            .validate()
            .is_err()
        );
        assert!(
            SessionFile {
                criado_em: "ontem".into(),
                ..ok.clone()
            }
            .validate()
            .is_err()
        );
        assert!(SessionFile { steam_id: 0, ..ok }.validate().is_err());
    }
}
