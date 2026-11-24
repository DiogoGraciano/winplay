//! `winplay play`, `windows`, `shortcuts`, `uninstall` e `doctor --fix`.

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Result, bail};
use winplay_core::Env;
use winplay_core::config::Config;
use winplay_core::exec::{Cmd, Executor, RealHost, SystemExecutor};
use winplay_core::helper::Helper;
use winplay_core::install::{Installer, default_cache_dir};
use winplay_core::session::{self, Return};
use winplay_core::state::{Fase, StateStore};

use crate::prompt;

fn progress(message: &str) {
    println!("- {message}");
}

pub fn play(config_path: &Path, game: Option<&str>, now: bool) -> Result<ExitCode> {
    let config = Config::load(config_path)?;
    let store = StateStore::new(StateStore::default_dir());
    let _lock = store.lock(if game.is_some() {
        "winplay play"
    } else {
        "winplay windows"
    })?;
    let Some(state) = store.load()? else {
        bail!("nenhuma instalação; rode `winplay install` primeiro");
    };
    let jogo = game.map(|g| session::find_game(&config, g)).transpose()?;
    if state.fase != Fase::Finalizado {
        bail!(
            "o Windows ainda não foi instalado (fase {}); rode `winplay install`",
            state.fase.as_str()
        );
    }
    if !now {
        let what = jogo
            .map(|j| format!("abrir {}", j.nome))
            .unwrap_or_else(|| "abrir o Windows".into());
        for s in (1..=5).rev() {
            print!("\rReiniciando no Windows para {what} em {s} s (Ctrl+C cancela)... ");
            use std::io::Write;
            let _ = std::io::stdout().flush();
            std::thread::sleep(Duration::from_secs(1));
        }
        println!();
    }
    let env = Env {
        exec: &SystemExecutor,
        host: &RealHost,
    };
    let helper = Helper::new(&SystemExecutor);
    let prepared = session::prepare(env, &helper, &state, &config, jogo)?;
    for w in &prepared.warnings {
        println!("Aviso: {w}; reiniciando em vez de hibernar.");
    }
    let action = match prepared.mode {
        Return::Reboot => "reboot",
        Return::Hibernate => "hibernate",
    };
    SystemExecutor.run_ok(&Cmd::mutate("systemctl", [action]))?;
    Ok(ExitCode::SUCCESS)
}

pub fn shortcuts(config_path: &Path) -> Result<ExitCode> {
    let config = Config::load(config_path)?;
    for path in session::write_shortcuts(&config, &session::applications_dir())? {
        println!("{}", path.display());
    }
    Ok(ExitCode::SUCCESS)
}

pub fn uninstall() -> Result<ExitCode> {
    let store = StateStore::new(StateStore::default_dir());
    let _lock = store.lock("winplay uninstall")?;
    let Some(state) = store.load()? else {
        println!("Nenhuma instalação para remover.");
        return Ok(ExitCode::SUCCESS);
    };
    println!("Isto remove a instalação {} do winplay:", state.install_id);
    println!("  - as entradas de boot da WPSETUP e do Windows;");
    if state.esp_existente {
        println!(
            "  - \\EFI\\Microsoft da ESP do Linux (se foi o winplay que criou) e restaura o \\EFI\\Boot\\bootx64.efi;"
        );
    }
    for (role, partuuid) in &state.particoes {
        let keep =
            (role == "esp" && state.esp_existente) || (role == "games" && state.games_existente);
        if !keep {
            println!(
                "  - a partição {role} (/dev/disk/by-partuuid/{partuuid}) e TUDO que está nela;"
            );
        }
    }
    if state.games_existente {
        println!("A biblioteca existente (games) fica intacta.");
    }
    if prompt::line("Digite APAGAR para continuar: ")? != "APAGAR" {
        println!("Cancelado. Nada foi alterado.");
        return Ok(ExitCode::from(1));
    }
    let helper = Helper::new(&SystemExecutor);
    let installer = Installer {
        env: Env {
            exec: &SystemExecutor,
            host: &RealHost,
        },
        helper: &helper,
        store: &store,
        cache_dir: default_cache_dir(),
        progress: &progress,
    };
    installer.uninstall(&state)?;
    for entry in std::fs::read_dir(session::applications_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("winplay-") && name.ends_with(".desktop") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    println!("Instalação removida.");
    Ok(ExitCode::SUCCESS)
}

/// `doctor --fix`: regra polkit do helper de sessão e ordem de boot.
pub fn doctor_fix() -> Result<()> {
    let helper = Helper::new(&SystemExecutor);
    let user = std::env::var("USER").unwrap_or_default();
    println!("- instalando a regra polkit para `{user}` (play sem senha)");
    helper.install_polkit_rule(&user)?;
    let store = StateStore::new(StateStore::default_dir());
    if let Some(state) = store.load()?
        && state.boot_order_salva.is_some()
    {
        println!("- devolvendo a ordem de boot salva (Linux em primeiro)");
        let order = helper.bootorder(state.install_id)?;
        println!(
            "  BootOrder: {}",
            order
                .iter()
                .map(|n| format!("{n:04X}"))
                .collect::<Vec<_>>()
                .join(",")
        );
    }
    Ok(())
}
