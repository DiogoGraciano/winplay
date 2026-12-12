//! `winplay play` e `winplay windows` (spec, seção 9) e os atalhos `.desktop`.

use std::fs;
use std::path::{Path, PathBuf};

use winplay_proto::Role;
use winplay_proto::helper::{BootTarget, SessionFile};

use crate::Env;
use crate::config::{Config, Jogo, Retorno};
use crate::disk::lsblk::{self, Listing};
use crate::exec::{Cmd, Executor};
use crate::helper::{Helper, HelperError};
use crate::state::{Fase, State, StateError, StateStore, now_rfc3339};

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("nenhuma instalação; rode `winplay install` primeiro")]
    NoInstall,
    #[error("o Windows ainda não foi instalado (fase atual: {0}); rode `winplay install`")]
    NotInstalled(&'static str),
    #[error("o jogo `{0}` não está em `jogos` no winplay.yaml")]
    UnknownGame(String),
    #[error(transparent)]
    Helper(#[from] HelperError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error("{0}")]
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Return {
    Reboot,
    Hibernate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub mode: Return,
    /// Motivos pelos quais a hibernação pedida caiu para reboot.
    pub warnings: Vec<String>,
    pub entry: u16,
}

pub fn find_game<'a>(config: &'a Config, name: &str) -> Result<&'a Jogo, SessionError> {
    config
        .jogos
        .iter()
        .find(|j| j.nome == name)
        .ok_or_else(|| SessionError::UnknownGame(name.into()))
}

/// Passos 1 a 4 da seção 9. Quem chama faz o `systemctl reboot` ou `hibernate`.
pub fn prepare(
    env: Env<'_>,
    helper: &Helper<'_>,
    state: &State,
    config: &Config,
    game: Option<&Jogo>,
) -> Result<Prepared, SessionError> {
    if state.fase != Fase::Finalizado {
        return Err(SessionError::NotInstalled(state.fase.as_str()));
    }
    let id = state.install_id;
    if let Some(jogo) = game {
        helper.write_session(
            id,
            SessionFile {
                jogo: jogo.nome.clone(),
                steam_id: jogo.steam_id,
                processo: jogo.processo.clone(),
                criado_em: now_rfc3339(),
            },
        )?;
    }
    let listing = listing(env)?;
    for role in [Role::Target, Role::Games] {
        let Some(partuuid) = state.partuuid(role) else {
            continue;
        };
        let mounted = listing
            .find_partuuid(&partuuid.to_string())
            .is_some_and(|d| d.is_mounted());
        if mounted {
            helper.umount(id, role).map_err(|e| {
                SessionError::Other(format!(
                    "não foi possível desmontar {}: {e}. Feche o que estiver usando a partição (veja com `fuser -vm`)",
                    role.label()
                ))
            })?;
        }
    }
    let entry = helper.bootnext(id, BootTarget::Windows)?;
    let (mode, warnings) = match config.sessao.retorno {
        Retorno::Reboot => (Return::Reboot, Vec::new()),
        Retorno::Hibernate => {
            let problems = hibernate_problems(env, state, &listing);
            if problems.is_empty() {
                (Return::Hibernate, problems)
            } else {
                (Return::Reboot, problems)
            }
        }
    };
    Ok(Prepared {
        mode,
        warnings,
        entry,
    })
}

/// Passo 5 da seção 9: aciona `systemctl reboot` ou `systemctl hibernate`.
pub fn execute_return(exec: &dyn Executor, mode: Return) -> Result<(), SessionError> {
    let action = match mode {
        Return::Reboot => "reboot",
        Return::Hibernate => "hibernate",
    };
    exec.run_ok(&Cmd::mutate("systemctl", [action]))
        .map(drop)
        .map_err(|e| SessionError::Other(e.to_string()))
}

/// Fluxo completo de `play`/`windows` (lock, validação, preparação e reinício/hibernação).
pub fn launch(
    env: Env<'_>,
    helper: &Helper<'_>,
    store: &StateStore,
    config: &Config,
    game: Option<&str>,
    lock_label: &str,
) -> Result<Prepared, SessionError> {
    let _lock = store.lock(lock_label)?;
    let state = store.load()?.ok_or(SessionError::NoInstall)?;
    let jogo = game.map(|g| find_game(config, g)).transpose()?;
    if state.fase != Fase::Finalizado {
        return Err(SessionError::NotInstalled(state.fase.as_str()));
    }
    let prepared = prepare(env, helper, &state, config, jogo)?;
    execute_return(env.exec, prepared.mode)?;
    Ok(prepared)
}

fn listing(env: Env<'_>) -> Result<Listing, SessionError> {
    let out = env
        .exec
        .run_ok(&lsblk::command())
        .map_err(|e| SessionError::Other(e.to_string()))?;
    Listing::parse(&out).map_err(|e| SessionError::Other(e.to_string()))
}

/// O que impede hibernar com segurança (spec, seção 9). Vazio: pode hibernar.
pub fn hibernate_problems(env: Env<'_>, state: &State, listing: &Listing) -> Vec<String> {
    let mut problems = Vec::new();
    let host = env.host;
    let power = host
        .read_to_string(Path::new("/sys/power/state"))
        .unwrap_or_default();
    if !power.split_whitespace().any(|s| s == "disk") {
        problems.push(
            "o kernel não oferece hibernação (`disk` ausente em /sys/power/state; com Secure Boot, o lockdown desliga a hibernação)"
                .into(),
        );
    }
    let meminfo = host
        .read_to_string(Path::new("/proc/meminfo"))
        .unwrap_or_default();
    let kb = |key: &str| {
        meminfo
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    if kb("SwapTotal:") < kb("MemTotal:") {
        problems.push("o swap é menor que a RAM".into());
    }
    let cmdline = host
        .read_to_string(Path::new("/proc/cmdline"))
        .unwrap_or_default();
    if !cmdline.split_whitespace().any(|a| a.starts_with("resume=")) {
        problems.push("o kernel não tem `resume=` na linha de comando".into());
    }
    if state.esp_existente
        && let Some(esp) = state.partuuid(Role::Esp)
        && listing
            .find_partuuid(&esp.to_string())
            .is_some_and(|d| d.is_mounted())
    {
        problems.push(
            "a ESP é compartilhada com o Windows e está montada; hibernar assim corromperia a ESP (use automount com idle-timeout)"
                .into(),
        );
    }
    problems
}

/// `~/.local/share/applications`, respeitando `XDG_DATA_HOME`.
pub fn applications_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from(".local/share"))
        .join("applications")
}

fn desktop_entry(name: &str, comment: &str, exec: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment={comment}\nExec={exec}\nIcon=winplay\nTerminal=false\nCategories=Game;\n"
    )
}

/// Um `.desktop` por jogo e um para abrir só o Windows. Remove atalhos de jogos
/// que saíram do YAML.
pub fn write_shortcuts(config: &Config, dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    fs::create_dir_all(dir)?;
    let mut written = Vec::new();
    let windows = dir.join("winplay-windows.desktop");
    fs::write(
        &windows,
        desktop_entry(
            "Windows (winplay)",
            "Reiniciar no Windows de jogos",
            "winplay windows",
        ),
    )?;
    written.push(windows);
    for jogo in &config.jogos {
        let path = dir.join(format!("winplay-jogo-{}.desktop", jogo.nome));
        fs::write(
            &path,
            desktop_entry(
                &format!("{} (Windows)", jogo.nome),
                &format!("Abrir {} no Windows com o winplay", jogo.nome),
                &format!("winplay play {}", jogo.nome),
            ),
        )?;
        written.push(path);
    }
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("winplay-jogo-")
            && name.ends_with(".desktop")
            && !written.contains(&path)
        {
            fs::remove_file(&path)?;
        }
    }
    Ok(written)
}

/// Remove todos os atalhos `.desktop` criados pelo winplay (usado no `uninstall`).
pub fn remove_shortcuts(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("winplay-") && name.ends_with(".desktop") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EXAMPLE;
    use crate::exec::fake::{FakeHost, ScriptedExecutor};

    #[test]
    fn shortcuts_follow_the_config() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("winplay-jogo-antigo.desktop"), "x").unwrap();
        fs::write(dir.path().join("outro.desktop"), "x").unwrap();
        let config = Config::parse(EXAMPLE).unwrap();
        let written = write_shortcuts(&config, dir.path()).unwrap();
        assert_eq!(written.len(), 2);
        let pubg = fs::read_to_string(dir.path().join("winplay-jogo-pubg.desktop")).unwrap();
        assert!(pubg.contains("Exec=winplay play pubg"));
        assert!(!dir.path().join("winplay-jogo-antigo.desktop").exists());
        assert!(
            dir.path().join("outro.desktop").exists(),
            "atalhos de outros programas ficam"
        );
    }

    #[test]
    fn hibernation_preflight() {
        let host = FakeHost::new()
            .file("/sys/power/state", "freeze mem disk\n")
            .file(
                "/proc/meminfo",
                "MemTotal:       32000000 kB\nSwapTotal:      8000000 kB\n",
            )
            .file("/proc/cmdline", "root=UUID=x rw\n");
        let exec = ScriptedExecutor::new();
        let env = Env {
            exec: &exec,
            host: &host,
        };
        let listing = Listing::parse(r#"{"blockdevices":[]}"#).unwrap();
        let state: State = serde_json::from_value(serde_json::json!({
            "versao": 1, "install_id": "00000000-0000-0000-0000-000000000001", "fase": "finalizado",
            "atualizado_em": "x", "config_hash": "", "disco": {"by_id": "x", "modelo": null, "serial": null},
            "particoes": {}, "esp_existente": false, "tem_games": true,
            "imagem": {"iso": "/w.iso", "install_path": "sources/install.wim", "indice": 1, "nome": "Pro", "esd": false},
            "boot_order_salva": null, "setup_entry": null, "checksums": {}, "erro": null
        }))
        .unwrap();
        let problems = hibernate_problems(env, &state, &listing);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("swap"));
        assert!(problems[1].contains("resume="));
    }
}
