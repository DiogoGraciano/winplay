//! Orquestração das fases da instalação (spec, seção 6).
//!
//! As fases 2 a 4 e a 8 rodam no Linux; as 5 a 7, no Windows. Cada uma é
//! idempotente: o `install` lê o estado e continua de onde parou. Tudo que precisa
//! de root passa pelo [`Helper`].

use std::fs;
use std::path::{Path, PathBuf};

use winplay_proto::Role;
use winplay_proto::helper::BootTarget;

use crate::Env;
use crate::config::Config;
use crate::exec::{CancelToken, ExecError};
use crate::helper::{Helper, HelperError};
use crate::plan::{ConfirmedPlan, EspPlan, LibraryPlan};
use crate::render::{self, RenderError, RenderInput, Secrets};
use crate::stage::iso::ImageKind;
use crate::stage::prepare::{self, PrepareError, PrepareInput};
use crate::state::{
    DiscoState, Fase, ImagemState, State, StateError, StateStore, WindowsStatus, now_rfc3339,
    role_key,
};

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error(transparent)]
    Helper(#[from] HelperError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error(transparent)]
    Prepare(#[from] PrepareError),
    #[error("operação cancelada pelo usuário")]
    Cancelled,
    #[error("{0}")]
    Invalid(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        source: std::io::Error,
    },
}

/// Onde a instalação está, do ponto de vista do Linux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Fase 4 concluída: falta reiniciar para o WinPE.
    Armed,
    /// O Linux subiu antes do Windows terminar (fases 5 a 7).
    WindowsPending { status: Option<WindowsStatus> },
    /// O Windows gravou `fase: erro`.
    WindowsFailed { status: WindowsStatus },
    /// Fase 8 concluída.
    Finished,
}

pub struct Installer<'a> {
    pub env: Env<'a>,
    pub helper: &'a Helper<'a>,
    pub store: &'a StateStore,
    /// Diretório de trabalho (cache). Recebe a imagem extraída e o payload.
    pub cache_dir: PathBuf,
    pub progress: &'a dyn Fn(&str),
    pub cancel: CancelToken,
}

/// `~/.cache/winplay`, respeitando `XDG_CACHE_HOME`.
pub fn default_cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|| PathBuf::from(".cache"))
        .join("winplay")
}

impl Installer<'_> {
    /// Fases 2, 3 e 4 a partir de um plano confirmado.
    pub fn start(
        &self,
        confirmed: &ConfirmedPlan,
        config: &Config,
        config_hash: String,
        secrets: &Secrets,
    ) -> Result<State, InstallError> {
        let plan = confirmed.plan();
        let request = confirmed
            .partition_request()
            .ok_or_else(|| InstallError::Invalid("o plano não tem layout de disco".into()))?;
        let image = plan
            .image
            .as_ref()
            .ok_or_else(|| InstallError::Invalid("o plano não tem imagem do Windows".into()))?;
        let disk = plan
            .disk
            .as_ref()
            .ok_or_else(|| InstallError::Invalid("o plano não tem disco".into()))?;

        (self.progress)("fase 2: particionando (o winplay-helper pede a senha de administrador)");
        let result = self.helper.partition(request)?;
        let mut state = State {
            versao: 1,
            install_id: plan.install_id,
            fase: Fase::Particionado,
            atualizado_em: now_rfc3339(),
            config_hash,
            disco: DiscoState {
                by_id: disk.by_id.clone(),
                modelo: disk.model.clone(),
                serial: disk.serial.clone(),
            },
            particoes: result
                .created
                .iter()
                .map(|p| (role_key(p.role).to_string(), p.partuuid))
                .collect(),
            esp_existente: matches!(plan.esp, Some(EspPlan::Existente { .. })),
            tem_games: matches!(
                plan.library,
                Some(LibraryPlan::Criar { .. } | LibraryPlan::Existente { .. })
            ),
            games_existente: matches!(plan.library, Some(LibraryPlan::Existente { .. })),
            imagem: ImagemState {
                iso: image.iso.clone(),
                install_path: image.install_path.clone(),
                indice: image.index,
                nome: image.name.clone(),
                esd: image.kind == ImageKind::Esd,
            },
            boot_order_salva: None,
            setup_entry: None,
            checksums: Default::default(),
            erro: None,
        };
        if let Some(EspPlan::Existente {
            partuuid: Some(p), ..
        }) = &plan.esp
            && let Ok(uuid) = p.parse()
        {
            state.particoes.insert(role_key(Role::Esp).into(), uuid);
        }
        self.store.save(&state)?;
        self.prepare(&mut state, config, secrets)?;
        self.arm(&mut state)?;
        Ok(state)
    }

    /// Fase 3: monta a WPSETUP, gera o payload e prepara os arquivos de boot e a imagem.
    pub fn prepare(
        &self,
        state: &mut State,
        config: &Config,
        secrets: &Secrets,
    ) -> Result<(), InstallError> {
        (self.progress)("fase 3: preparando a WPSETUP");
        if self.cancel.is_cancelled() {
            return Err(InstallError::Cancelled);
        }
        let work = self.cache_dir.join(state.install_id.to_string());
        let payload = work.join("payload");
        let stage_dir = work.join("stage");
        let _ = fs::remove_dir_all(&work);

        let rendered = render::render(
            &RenderInput {
                config,
                install_id: state.install_id,
                tem_games: state.tem_games,
            },
            secrets,
            &payload,
        );
        if let Err(e) = rendered {
            let _ = fs::remove_dir_all(&work);
            return Err(e.into());
        }

        let mounted = self.helper.mount(state.install_id, Role::Setup, false)?;
        let kind = if state.imagem.esd {
            ImageKind::Esd
        } else {
            ImageKind::Wim
        };
        let input = PrepareInput {
            iso: &state.imagem.iso,
            install_path: &state.imagem.install_path,
            kind,
            index: state.imagem.indice,
            setup_root: Path::new(&mounted.path),
            work_dir: &stage_dir,
            payload_dir: &payload,
        };
        let result =
            prepare::prepare_cancelable(self.env.exec, &input, &self.cancel, self.progress);
        // O payload tem a senha: some antes de qualquer outra coisa.
        let _ = fs::remove_dir_all(&work);
        let unmounted = self.helper.umount(state.install_id, Role::Setup);
        state.checksums = match result {
            Ok(c) => c,
            Err(PrepareError::Exec(ExecError::Cancelled)) => return Err(InstallError::Cancelled),
            Err(e) => return Err(e.into()),
        };
        unmounted?;
        state.set_fase(Fase::Preparado);
        self.store.save(state)?;
        Ok(())
    }

    /// Fase 4: backup do fallback da ESP, entrada UEFI da WPSETUP e `BootNext`.
    pub fn arm(&self, state: &mut State) -> Result<(), InstallError> {
        if self.cancel.is_cancelled() {
            return Err(InstallError::Cancelled);
        }
        (self.progress)("fase 4: criando a entrada de boot da WPSETUP");
        if state.esp_existente {
            self.helper.esp_backup(state.install_id)?;
        }
        let entry = self.helper.efi_entry(state.install_id)?;
        state.setup_entry = Some(entry.entry);
        state.boot_order_salva = Some(entry.saved_boot_order);
        self.helper.bootnext(state.install_id, BootTarget::Setup)?;
        state.set_fase(Fase::Armado);
        self.store.save(state)?;
        Ok(())
    }

    /// Lê o `status.json` que o Windows grava na WPSETUP, copiando os logs.
    pub fn windows_status(&self, state: &State) -> Result<Option<WindowsStatus>, InstallError> {
        let mounted = self.helper.mount(state.install_id, Role::Setup, true)?;
        let root = PathBuf::from(&mounted.path);
        let status = fs::read_to_string(root.join("winplay/status.json"))
            .ok()
            .and_then(|t| WindowsStatus::parse(&t).ok());
        let copied = copy_logs(&root.join("winplay/logs"), &self.store.logs_dir());
        self.helper.umount(state.install_id, Role::Setup)?;
        copied?;
        Ok(status)
    }

    /// O que fazer agora com uma instalação já armada.
    pub fn check(&self, state: &mut State) -> Result<Progress, InstallError> {
        match state.fase {
            Fase::Finalizado => return Ok(Progress::Finished),
            Fase::Validado | Fase::Particionado | Fase::Preparado => {
                return Err(InstallError::Invalid(format!(
                    "a instalação parou na fase {}; rode `winplay install` para continuar",
                    state.fase.as_str()
                )));
            }
            _ => {}
        }
        let status = self.windows_status(state)?;
        match status.as_ref().and_then(WindowsStatus::fase) {
            Some(Fase::Provisionado) => {
                state.set_fase(Fase::Provisionado);
                self.store.save(state)?;
                self.finalize(state)?;
                Ok(Progress::Finished)
            }
            Some(Fase::Erro) => {
                let status = status.unwrap_or_else(|| WindowsStatus {
                    fase: "erro".into(),
                    atualizado_em: None,
                    erro: None,
                    etapas: Vec::new(),
                });
                state.erro = status.erro.clone();
                state.set_fase(Fase::Erro);
                self.store.save(state)?;
                Ok(Progress::WindowsFailed { status })
            }
            Some(fase @ (Fase::Aplicado | Fase::Configurado)) => {
                state.set_fase(fase);
                self.store.save(state)?;
                Ok(Progress::WindowsPending { status })
            }
            _ if state.fase == Fase::Armado && status.is_none() => Ok(Progress::Armed),
            _ => Ok(Progress::WindowsPending { status }),
        }
    }

    /// Agenda de novo o próximo boot (spec, seção 6, retomada): o WinPE se a imagem
    /// ainda não foi aplicada, o Windows se já foi.
    pub fn reschedule(&self, state: &State) -> Result<BootTarget, InstallError> {
        let target = if state.fase >= Fase::Aplicado && state.fase != Fase::Erro {
            BootTarget::Windows
        } else {
            BootTarget::Setup
        };
        self.helper.bootnext(state.install_id, target)?;
        Ok(target)
    }

    /// Fase 8: logs, entrada UEFI, fallback da ESP, WPSETUP e ordem de boot.
    pub fn finalize(&self, state: &mut State) -> Result<(), InstallError> {
        (self.progress)("fase 8: finalizando");
        let id = state.install_id;
        self.helper.remove_entry(id)?;
        if state.esp_existente {
            self.helper.esp_restore(id)?;
        }
        if state.partuuid(Role::Setup).is_some() {
            self.helper.delete_partition(id, Role::Setup)?;
            state.particoes.remove(role_key(Role::Setup));
        }
        self.helper.bootorder(id)?;
        state.setup_entry = None;
        state.checksums.clear();
        state.erro = None;
        state.set_fase(Fase::Finalizado);
        self.store.save(state)?;
        Ok(())
    }
}

impl Installer<'_> {
    /// `winplay uninstall`: entradas UEFI, fallback da ESP, `\EFI\Microsoft` e as
    /// partições que o winplay criou (spec, seção 12, regras 7 e 10).
    pub fn uninstall(&self, state: &State) -> Result<(), InstallError> {
        let id = state.install_id;
        (self.progress)("removendo as entradas de boot");
        self.helper.remove_all_entries(id)?;
        if state.esp_existente {
            (self.progress)("restaurando o fallback da ESP do Linux");
            self.helper.esp_restore(id)?;
            self.helper.remove_esp_dir(id)?;
        }
        for role in [Role::Setup, Role::Games, Role::Target, Role::Msr, Role::Esp] {
            if state.partuuid(role).is_none()
                || (role == Role::Esp && state.esp_existente)
                || (role == Role::Games && state.games_existente)
            {
                continue;
            }
            (self.progress)(&format!("apagando a partição {}", role.label()));
            self.helper.delete_partition(id, role)?;
        }
        if state.fase >= Fase::Armado {
            self.helper.bootorder(id)?;
        }
        self.helper.forget(id)?;
        self.store.remove()?;
        Ok(())
    }
}

fn copy_logs(from: &Path, to: &Path) -> Result<(), InstallError> {
    let Ok(entries) = fs::read_dir(from) else {
        return Ok(());
    };
    fs::create_dir_all(to).map_err(|source| InstallError::Io {
        context: format!("criando {}", to.display()),
        source,
    })?;
    for entry in entries.flatten() {
        let src = entry.path();
        if src.is_file() {
            fs::copy(&src, to.join(entry.file_name())).map_err(|source| InstallError::Io {
                context: format!("copiando {}", src.display()),
                source,
            })?;
        }
    }
    Ok(())
}
