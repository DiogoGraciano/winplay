//! `winplay sync`: baixa jogos pela Steam na biblioteca compartilhada (spec, seção 10).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use winplay_core::config::Config;
use winplay_core::exec::SystemExecutor;
use winplay_core::helper::Helper;
use winplay_core::state::StateStore;
use winplay_core::steam;
use winplay_proto::Role;

fn user_file(store: &StateStore) -> PathBuf {
    store.dir().join("steam-usuario")
}

/// Login interativo: o steamcmd guarda o token, o winplay guarda só o nome.
pub fn login(user: &str) -> Result<ExitCode> {
    let store = StateStore::new(StateStore::default_dir());
    println!("Abrindo o steamcmd para o login de `{user}` (Steam Guard incluso).");
    let status = std::process::Command::new("steamcmd")
        .args(["+login", user, "+quit"])
        .status()
        .context("não foi possível rodar o steamcmd (instale o pacote steamcmd)")?;
    if !status.success() {
        bail!("o login falhou");
    }
    std::fs::create_dir_all(store.dir())?;
    std::fs::write(user_file(&store), user)?;
    println!("Login guardado. Agora rode `winplay sync`.");
    Ok(ExitCode::SUCCESS)
}

pub fn sync(config_path: &Path, game: Option<&str>) -> Result<ExitCode> {
    let config = Config::load(config_path)?;
    let store = StateStore::new(StateStore::default_dir());
    let _lock = store.lock("winplay sync")?;
    let Some(state) = store.load()? else {
        bail!("nenhuma instalação; a biblioteca é criada pelo `winplay install`");
    };
    if !state.tem_games || state.partuuid(Role::Games).is_none() {
        bail!("esta instalação não tem a partição GAMES (`biblioteca` no winplay.yaml)");
    }
    let user = std::fs::read_to_string(user_file(&store))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .context("faça o login uma vez com `winplay sync --login <usuario>`")?;
    let games: Vec<_> = match game {
        Some(name) => vec![winplay_core::session::find_game(&config, name)?],
        None => config.jogos.iter().collect(),
    };
    if games.is_empty() {
        println!("Nenhum jogo em `jogos` no winplay.yaml.");
        return Ok(ExitCode::SUCCESS);
    }
    let helper = Helper::new(&SystemExecutor);
    let mounted = helper.mount(state.install_id, Role::Games, false)?;
    let root = PathBuf::from(&mounted.path);
    let mut failed = 0;
    for jogo in games {
        println!("== {} (Steam {})", jogo.nome, jogo.steam_id);
        match steam::sync_game(&SystemExecutor, &root, jogo.steam_id, &user, &|m| {
            println!("  {m}")
        }) {
            Ok(manifest) => println!("  pronto: {}", manifest.display()),
            Err(e) => {
                failed += 1;
                println!("  falhou: {e}");
            }
        }
    }
    helper.umount(state.install_id, Role::Games)?;
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}
