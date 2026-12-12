//! Chamadas ao helper privilegiado via `pkexec` (spec, seção 11).
//!
//! Toda chamada passa pelo [`Executor`] como comando que escreve: no `--dry-run`, o
//! helper nunca é chamado (spec, seção 12, regra 8).

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use uuid::Uuid;
use winplay_proto::Role;
use winplay_proto::helper::{
    BootTarget, EntryResult, EspBackupResult, HELPER_PATH, MountResult, PartitionRequest,
    PartitionResult, Request, Response, SESSION_HELPER_PATH, SessionFile,
};

use crate::Env;
use crate::exec::{Cmd, ExecError, Executor, Host};

pub const POLICY_PATH: &str = "/usr/share/polkit-1/actions/org.winplay.policy";
const EMBEDDED_POLICY: &str = include_str!("../../../packaging/polkit/org.winplay.policy");

#[derive(Debug, thiserror::Error)]
pub enum HelperError {
    #[error(
        "os helpers privilegiados do Winplay não estão instalados em {path}. Clique em \"Corrigir\" no Diagnóstico, rode `winplay doctor --fix`, use `./Winplay.AppImage --install-helpers` ou instale pelo pacote .deb"
    )]
    NotInstalled { path: String },
    #[error("o helper recusou `{op}`: {message}")]
    Refused { op: &'static str, message: String },
    #[error("resposta inválida do helper em `{op}`: {detail}")]
    BadResponse { op: &'static str, detail: String },
    #[error("preparando helpers para instalação: {0}")]
    Staging(#[from] std::io::Error),
    #[error(transparent)]
    Exec(#[from] ExecError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledHelpers {
    pub admin: PathBuf,
    pub session: PathBuf,
    pub policy: Option<PathBuf>,
}

/// Confere quais dos 3 arquivos de sistema obrigatórios para o polkit estão ausentes.
pub fn missing_system_files(host: &dyn Host) -> Vec<&'static str> {
    [HELPER_PATH, SESSION_HELPER_PATH, POLICY_PATH]
        .into_iter()
        .filter(|p| !host.try_exists(Path::new(p)).unwrap_or(false))
        .collect()
}

/// Procura `winplay-helper` e `winplay-helper-session` em pastas candidatas.
pub fn find_bundled_helpers_in(candidates: &[PathBuf]) -> Option<BundledHelpers> {
    for bin_dir in candidates {
        let admin = bin_dir.join("winplay-helper");
        let session = bin_dir.join("winplay-helper-session");
        if admin.is_file() && session.is_file() {
            let policy = bin_dir
                .ancestors()
                .skip(1)
                .take(2)
                .map(|p| p.join("share/polkit-1/actions/org.winplay.policy"))
                .find(|p| p.is_file());
            return Some(BundledHelpers {
                admin,
                session,
                policy,
            });
        }
    }
    None
}

/// Procura os binários dos helpers no pacote atual (AppImage, instalação em prefixo ou `target/{debug,release}`).
pub fn find_bundled_helpers() -> Option<BundledHelpers> {
    let mut candidates = Vec::new();
    for var in ["WINPLAY_BUNDLED_DIR", "APPDIR"] {
        if let Ok(root) = std::env::var(var)
            && !root.is_empty()
        {
            candidates.push(PathBuf::from(root).join("usr/lib/winplay"));
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        if let Some(prefix) = exe_dir.parent() {
            candidates.push(prefix.join("lib/winplay"));
        }
        candidates.push(exe_dir.to_path_buf());
        if exe_dir.file_name().is_some_and(|n| n == "deps")
            && let Some(parent) = exe_dir.parent()
        {
            candidates.push(parent.to_path_buf());
        }
    }
    find_bundled_helpers_in(&candidates)
}

struct TempStageDir(PathBuf);

impl Drop for TempStageDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Instala os helpers privilegiados e a ação polkit via `pkexec` se algum estiver faltando.
/// Copia antes para um diretório temporário comum para funcionar também em mounts FUSE de AppImage.
pub fn ensure_installed(env: Env<'_>, progress: &dyn Fn(&str)) -> Result<bool, HelperError> {
    if std::env::var_os("WINPLAY_HELPER_DIR").is_some_and(|v| !v.is_empty()) {
        return Ok(false);
    }
    if missing_system_files(env.host).is_empty() {
        return Ok(false);
    }
    let Some(bundled) = find_bundled_helpers() else {
        return Err(HelperError::NotInstalled {
            path: HELPER_PATH.into(),
        });
    };
    progress(
        "instalando helpers privilegiados do Winplay em /usr/lib/winplay (o polkit vai pedir sua senha)...",
    );

    use std::os::unix::fs::PermissionsExt;
    let stage_dir =
        TempStageDir(std::env::temp_dir().join(format!("winplay-helpers-{}", Uuid::new_v4())));
    std::fs::create_dir_all(&stage_dir.0)?;
    std::fs::set_permissions(&stage_dir.0, std::fs::Permissions::from_mode(0o755))?;

    let stage_admin = stage_dir.0.join("winplay-helper");
    let stage_session = stage_dir.0.join("winplay-helper-session");
    let stage_policy = stage_dir.0.join("org.winplay.policy");

    std::fs::copy(&bundled.admin, &stage_admin)?;
    std::fs::copy(&bundled.session, &stage_session)?;
    std::fs::set_permissions(&stage_admin, std::fs::Permissions::from_mode(0o755))?;
    std::fs::set_permissions(&stage_session, std::fs::Permissions::from_mode(0o755))?;

    if let Some(policy_src) = &bundled.policy {
        std::fs::copy(policy_src, &stage_policy)?;
    } else {
        std::fs::write(&stage_policy, EMBEDDED_POLICY)?;
    }
    std::fs::set_permissions(&stage_policy, std::fs::Permissions::from_mode(0o644))?;

    let script = "install -Dm755 \"$1\" /usr/lib/winplay/winplay-helper && install -Dm755 \"$2\" /usr/lib/winplay/winplay-helper-session && install -Dm644 \"$3\" /usr/share/polkit-1/actions/org.winplay.policy";
    let cmd = Cmd::mutate(
        "pkexec",
        [
            "/bin/sh",
            "-eu",
            "-c",
            script,
            "--",
            &stage_admin.to_string_lossy(),
            &stage_session.to_string_lossy(),
            &stage_policy.to_string_lossy(),
        ],
    );
    env.exec.run_ok(&cmd)?;
    Ok(true)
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
        let target_path = if request.allowed_without_password() {
            &self.paths.session
        } else {
            &self.paths.admin
        };
        let out = self.exec.run(&self.command(request))?;
        let text = out.text();
        let line = text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        let response: Response = serde_json::from_str(line).map_err(|e| {
            if line.is_empty()
                && out.status == 127
                && (out.stderr.contains("No such file or directory")
                    || out.stderr.contains("Error accessing"))
            {
                HelperError::NotInstalled {
                    path: target_path.clone(),
                }
            } else {
                HelperError::BadResponse {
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
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exec::Output;
    use crate::exec::fake::{FakeHost, ScriptedExecutor};

    #[test]
    fn call_maps_missing_helper_to_not_installed() {
        let exec = ScriptedExecutor::new().respond(
            "pkexec",
            None,
            Output {
                status: 127,
                stdout: Vec::new(),
                stderr:
                    "Error accessing /usr/lib/winplay/winplay-helper: No such file or directory\n"
                        .into(),
            },
        );
        let helper = Helper::new(&exec);
        let err = helper.esp_backup(Uuid::nil()).unwrap_err();
        assert!(matches!(err, HelperError::NotInstalled { .. }), "{err:?}");
    }

    #[test]
    fn finds_bundled_helpers_in_appdir_and_target_layouts() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("empty");
        std::fs::create_dir_all(&missing).unwrap();

        let appdir_bin = tmp.path().join("appdir/usr/lib/winplay");
        let appdir_policy = tmp.path().join("appdir/usr/share/polkit-1/actions");
        std::fs::create_dir_all(&appdir_bin).unwrap();
        std::fs::create_dir_all(&appdir_policy).unwrap();
        std::fs::write(appdir_bin.join("winplay-helper"), b"a").unwrap();
        std::fs::write(appdir_bin.join("winplay-helper-session"), b"b").unwrap();
        std::fs::write(appdir_policy.join("org.winplay.policy"), b"c").unwrap();

        let found = find_bundled_helpers_in(&[missing, appdir_bin.clone()]).unwrap();
        assert_eq!(found.admin, appdir_bin.join("winplay-helper"));
        assert_eq!(found.session, appdir_bin.join("winplay-helper-session"));
        assert_eq!(
            found.policy.as_deref(),
            Some(appdir_policy.join("org.winplay.policy").as_path())
        );

        let cargo_dir = tmp.path().join("target/debug");
        std::fs::create_dir_all(&cargo_dir).unwrap();
        std::fs::write(cargo_dir.join("winplay-helper"), b"a").unwrap();
        std::fs::write(cargo_dir.join("winplay-helper-session"), b"b").unwrap();
        let cargo_found = find_bundled_helpers_in(std::slice::from_ref(&cargo_dir)).unwrap();
        assert_eq!(cargo_found.admin, cargo_dir.join("winplay-helper"));
        assert_eq!(cargo_found.policy, None);
    }

    #[test]
    fn missing_system_files_detects_missing_and_complete() {
        let empty = FakeHost::new();
        assert_eq!(
            missing_system_files(&empty),
            vec![HELPER_PATH, SESSION_HELPER_PATH, POLICY_PATH]
        );

        let full = FakeHost::new()
            .file(HELPER_PATH, "x")
            .file(SESSION_HELPER_PATH, "y")
            .file(POLICY_PATH, "z");
        assert!(missing_system_files(&full).is_empty());
    }
}
