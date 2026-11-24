//! Chamadas ao helper privilegiado via `pkexec` (spec, seção 11).
//!
//! Toda chamada passa pelo [`Executor`] como comando que escreve: no `--dry-run`, o
//! helper nunca é chamado (spec, seção 12, regra 8).

use serde::de::DeserializeOwned;
use uuid::Uuid;
use winplay_proto::Role;
use winplay_proto::helper::{
    BootTarget, EntryResult, EspBackupResult, HELPER_PATH, MountResult, PartitionRequest,
    PartitionResult, Request, Response, SESSION_HELPER_PATH, SessionFile,
};

use crate::exec::{Cmd, ExecError, Executor};

#[derive(Debug, thiserror::Error)]
pub enum HelperError {
    #[error("o helper recusou `{op}`: {message}")]
    Refused { op: &'static str, message: String },
    #[error("resposta inválida do helper em `{op}`: {detail}")]
    BadResponse { op: &'static str, detail: String },
    #[error(transparent)]
    Exec(#[from] ExecError),
}

/// Onde estão os helpers. Em desenvolvimento, `WINPLAY_HELPER_DIR` aponta para outra
/// pasta (que precisa ser de root, senão o pkexec pede senha a cada chamada).
#[derive(Debug, Clone)]
pub struct HelperPaths {
    pub admin: String,
    pub session: String,
}

impl Default for HelperPaths {
    fn default() -> Self {
        match std::env::var("WINPLAY_HELPER_DIR") {
            Ok(dir) if !dir.is_empty() => Self {
                admin: format!("{dir}/winplay-helper"),
                session: format!("{dir}/winplay-helper-session"),
            },
            _ => Self {
                admin: HELPER_PATH.into(),
                session: SESSION_HELPER_PATH.into(),
            },
        }
    }
}

pub struct Helper<'a> {
    pub exec: &'a dyn Executor,
    pub paths: HelperPaths,
}

impl<'a> Helper<'a> {
    pub fn new(exec: &'a dyn Executor) -> Self {
        Self {
            exec,
            paths: HelperPaths::default(),
        }
    }

    /// O comando exato que a chamada roda (para o `plan` e o `--dry-run` mostrarem).
    pub fn command(&self, request: &Request) -> Cmd {
        let path = if request.allowed_without_password() {
            &self.paths.session
        } else {
            &self.paths.admin
        };
        let json = serde_json::to_string(request).unwrap_or_default();
        Cmd::mutate("pkexec", [path.as_str(), request.op()]).with_stdin(json)
    }

    pub fn call<T: DeserializeOwned>(&self, request: &Request) -> Result<T, HelperError> {
        let op = request.op();
        let out = self.exec.run(&self.command(request))?;
        let text = out.text();
        let line = text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        let response: Response =
            serde_json::from_str(line).map_err(|e| HelperError::BadResponse {
                op,
                detail: if line.is_empty() {
                    format!(
                        "sem resposta (código {}): {}",
                        out.status,
                        out.stderr.trim()
                    )
                } else {
                    e.to_string()
                },
            })?;
        match response {
            Response::Ok { data } => {
                serde_json::from_value(data).map_err(|e| HelperError::BadResponse {
                    op,
                    detail: e.to_string(),
                })
            }
            Response::Erro { message } => Err(HelperError::Refused { op, message }),
        }
    }

    pub fn partition(&self, req: PartitionRequest) -> Result<PartitionResult, HelperError> {
        self.call(&Request::Partition(Box::new(req)))
    }

    pub fn mount(
        &self,
        install_id: Uuid,
        role: Role,
        read_only: bool,
    ) -> Result<MountResult, HelperError> {
        self.call(&Request::Mount {
            install_id,
            role,
            read_only,
        })
    }

    pub fn umount(&self, install_id: Uuid, role: Role) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::Umount { install_id, role })
            .map(drop)
    }

    pub fn esp_backup(&self, install_id: Uuid) -> Result<EspBackupResult, HelperError> {
        self.call(&Request::EspBackup { install_id })
    }

    pub fn esp_restore(&self, install_id: Uuid) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::EspRestore { install_id })
            .map(drop)
    }

    pub fn efi_entry(&self, install_id: Uuid) -> Result<EntryResult, HelperError> {
        self.call(&Request::EfiEntry { install_id })
    }

    pub fn remove_entry(&self, install_id: Uuid) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::RemoveEntry {
            install_id,
            windows: false,
        })
        .map(drop)
    }

    /// Remove a entrada da WPSETUP e a do Windows desta instalação (`uninstall`).
    pub fn remove_all_entries(&self, install_id: Uuid) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::RemoveEntry {
            install_id,
            windows: true,
        })
        .map(drop)
    }

    pub fn write_session(&self, install_id: Uuid, session: SessionFile) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::WriteSession {
            install_id,
            session,
        })
        .map(drop)
    }

    pub fn bootnext(&self, install_id: Uuid, target: BootTarget) -> Result<u16, HelperError> {
        self.call(&Request::Bootnext { install_id, target })
    }

    pub fn bootorder(&self, install_id: Uuid) -> Result<Vec<u16>, HelperError> {
        self.call(&Request::Bootorder { install_id })
    }

    pub fn delete_partition(&self, install_id: Uuid, role: Role) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::DeletePartition { install_id, role })
            .map(drop)
    }

    pub fn remove_esp_dir(&self, install_id: Uuid) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::RemoveEspDir { install_id })
            .map(drop)
    }

    pub fn install_polkit_rule(&self, user: &str) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::InstallPolkitRule { user: user.into() })
            .map(drop)
    }

    pub fn forget(&self, install_id: Uuid) -> Result<(), HelperError> {
        self.call::<serde_json::Value>(&Request::Forget { install_id })
            .map(drop)
    }
}
