//! Estado da instalação em `~/.local/state/winplay/state.json` (spec, seção 6).
//!
//! O helper não confia neste arquivo (ele é do usuário); aqui ele serve para o
//! `install` saber onde parou e para o `status` mostrar o andamento.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use winplay_proto::Role;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fase {
    Validado,
    Particionado,
    Preparado,
    Armado,
    Aplicado,
    Configurado,
    Provisionado,
    Finalizado,
    Erro,
}

impl Fase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Fase::Validado => "validado",
            Fase::Particionado => "particionado",
            Fase::Preparado => "preparado",
            Fase::Armado => "armado",
            Fase::Aplicado => "aplicado",
            Fase::Configurado => "configurado",
            Fase::Provisionado => "provisionado",
            Fase::Finalizado => "finalizado",
            Fase::Erro => "erro",
        }
    }

    /// Número da fase na tabela da seção 6 (1 a 8).
    pub const fn number(self) -> u8 {
        match self {
            Fase::Validado => 1,
            Fase::Particionado => 2,
            Fase::Preparado => 3,
            Fase::Armado => 4,
            Fase::Aplicado => 5,
            Fase::Configurado => 6,
            Fase::Provisionado => 7,
            Fase::Finalizado => 8,
            Fase::Erro => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoState {
    pub by_id: String,
    pub modelo: Option<String>,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagemState {
    pub iso: PathBuf,
    pub install_path: String,
    pub indice: u32,
    pub nome: String,
    pub esd: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub versao: u32,
    pub install_id: Uuid,
    pub fase: Fase,
    pub atualizado_em: String,
    /// SHA-256 do `winplay.yaml` usado; a GUI avisa se ele mudou fora dela.
    pub config_hash: String,
    pub disco: DiscoState,
    pub particoes: BTreeMap<String, Uuid>,
    pub esp_existente: bool,
    pub tem_games: bool,
    /// A biblioteca é uma partição que já existia: o uninstall não a apaga.
    #[serde(default)]
    pub games_existente: bool,
    pub imagem: ImagemState,
    pub boot_order_salva: Option<Vec<u16>>,
    pub setup_entry: Option<u16>,
    /// Arquivos da WPSETUP e seus SHA-256 (fase 3).
    pub checksums: BTreeMap<String, String>,
    pub erro: Option<String>,
}

impl State {
    pub fn partuuid(&self, role: Role) -> Option<Uuid> {
        self.particoes.get(role_key(role)).copied()
    }

    pub fn set_fase(&mut self, fase: Fase) {
        self.fase = fase;
        self.atualizado_em = now_rfc3339();
    }

    /// Onde o canal fica depois do finalize (spec, seção 2).
    pub fn canal_role(&self) -> Role {
        if self.tem_games {
            Role::Games
        } else {
            Role::Target
        }
    }
}

pub fn role_key(role: Role) -> &'static str {
    match role {
        Role::Target => "target",
        Role::Games => "games",
        Role::Setup => "setup",
        Role::Esp => "esp",
        Role::Msr => "msr",
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
    #[error("{0} está corrompido: {1}")]
    Corrupt(PathBuf, String),
    #[error("outro comando do winplay está rodando ({0}); espere ele terminar")]
    Busy(String),
}

fn io_err(context: impl Into<String>) -> impl FnOnce(io::Error) -> StateError {
    let context = context.into();
    move |source| StateError::Io { context, source }
}

pub struct StateStore {
    dir: PathBuf,
}

/// Lock exclusivo: só um `install`, `uninstall`, `play` ou `sync` por vez (spec, seção 6).
pub struct StateLock {
    _file: File,
}

impl StateStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `~/.local/state/winplay`, respeitando `XDG_STATE_HOME`.
    pub fn default_dir() -> PathBuf {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .unwrap_or_else(|| PathBuf::from(".local/state"))
            .join("winplay")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.dir.join("logs")
    }

    fn path(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    pub fn lock(&self, what: &str) -> Result<StateLock, StateError> {
        fs::create_dir_all(&self.dir).map_err(io_err(format!("criando {}", self.dir.display())))?;
        let path = self.dir.join("lock");
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(io_err(format!("abrindo {}", path.display())))?;
        if rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_err() {
            let mut holder = String::new();
            let _ = file.read_to_string(&mut holder);
            let holder = holder.trim();
            return Err(StateError::Busy(if holder.is_empty() {
                "desconhecido".into()
            } else {
                holder.into()
            }));
        }
        let _ = file.set_len(0);
        let _ = file.rewind();
        let _ = write!(file, "PID {} ({what})", std::process::id());
        Ok(StateLock { _file: file })
    }

    pub fn load(&self) -> Result<Option<State>, StateError> {
        let path = self.path();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| StateError::Corrupt(path, e.to_string())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(format!("lendo {}", path.display()))(e)),
        }
    }

    pub fn save(&self, state: &State) -> Result<(), StateError> {
        fs::create_dir_all(&self.dir).map_err(io_err(format!("criando {}", self.dir.display())))?;
        let path = self.path();
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(state).unwrap_or_default();
        fs::write(&tmp, json).map_err(io_err(format!("gravando {}", tmp.display())))?;
        fs::rename(&tmp, &path).map_err(io_err(format!("gravando {}", path.display())))
    }

    pub fn remove(&self) -> Result<(), StateError> {
        match fs::remove_file(self.path()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_err("apagando o estado")(e)),
            _ => Ok(()),
        }
    }
}

/// Status que o Windows grava em `winplay/status.json` (WPSETUP durante a instalação).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsStatus {
    pub fase: String,
    #[serde(default)]
    pub atualizado_em: Option<String>,
    #[serde(default)]
    pub erro: Option<String>,
    #[serde(default)]
    pub etapas: Vec<Etapa>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Etapa {
    pub nome: String,
    pub ok: bool,
    #[serde(default)]
    pub detalhe: Option<String>,
}

impl WindowsStatus {
    /// Aceita o BOM que o PowerShell 5.1 às vezes grava.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text.trim_start_matches('\u{feff}').trim())
    }

    pub fn fase(&self) -> Option<Fase> {
        serde_json::from_value(serde_json::Value::String(self.fase.clone())).ok()
    }
}

/// Data e hora UTC em RFC 3339 (`2026-11-23T20:00:00Z`).
pub fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    rfc3339(secs)
}

pub fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Algoritmo civil_from_days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_795_464_000), "2026-11-23T20:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn windows_status_accepts_bom() {
        let s = WindowsStatus::parse(
            "\u{feff}{\"fase\":\"provisionado\",\"etapas\":[{\"nome\":\"rede\",\"ok\":true}]}",
        )
        .unwrap();
        assert_eq!(s.fase(), Some(Fase::Provisionado));
        assert_eq!(s.etapas.len(), 1);
        assert_eq!(
            WindowsStatus::parse("{\"fase\":\"x\"}").unwrap().fase(),
            None
        );
    }

    #[test]
    fn lock_is_exclusive() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path());
        let first = store.lock("install").unwrap();
        match store.lock("play") {
            Err(StateError::Busy(holder)) => assert!(holder.contains("install"), "{holder}"),
            other => panic!("deveria estar ocupado: {:?}", other.err()),
        }
        drop(first);
        assert!(store.lock("play").is_ok());
    }
}
