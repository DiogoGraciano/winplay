//! Prepara a árvore da WPSETUP para o teste em VM (`test/vm/run.sh`).
//!
//! ```sh
//! WINPLAY_VM_PASSWORD=winplay cargo run -p winplay-core --example vm_payload -- \
//!     <winplay.yaml> <install_id> <saída> [--tem-games] [--reutilizar]
//! ```
//!
//! Gera o payload real (scripts, `winplay.json`, unattend com a senha) e prepara
//! `<saída>/wpsetup` a partir da ISO do YAML. Com `--reutilizar` e uma árvore já
//! pronta, só regrava o payload no `boot.wim`, sem exportar a imagem de novo.

use std::path::PathBuf;
use std::process::ExitCode;

use winplay_core::Env;
use winplay_core::config::Config;
use winplay_core::exec::{Executor, RealHost, SystemExecutor};
use winplay_core::render::{self, RenderInput, Secrets};
use winplay_core::stage::iso::{IsoInspector, SevenZipIso};
use winplay_core::stage::prepare::{self, PrepareInput};
use zeroize::Zeroizing;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vm_payload: {e}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [config_path, id, out, flags @ ..] = args.as_slice() else {
        return Err(
            "uso: vm_payload <winplay.yaml> <install_id> <saída> [--tem-games] [--reutilizar]"
                .into(),
        );
    };
    let tem_games = flags.iter().any(|f| f == "--tem-games");
    let reuse = flags.iter().any(|f| f == "--reutilizar");
    let config = Config::load(config_path.as_ref())?;
    let install_id = id.parse()?;
    let out = PathBuf::from(out);
    let payload = out.join("payload");
    let setup = out.join("wpsetup");
    let _ = std::fs::remove_dir_all(&payload);

    let secrets = Secrets {
        senha: std::env::var("WINPLAY_VM_PASSWORD")
            .ok()
            .map(Zeroizing::new),
        wifi_senha: None,
    };
    render::render(
        &RenderInput {
            config: &config,
            install_id,
            tem_games,
        },
        &secrets,
        &payload,
    )?;
    if std::env::var_os("WINPLAY_VM_DEBUG").is_some() {
        // O deploy.cmd mostra o log e não reinicia em caso de erro.
        std::fs::write(payload.join("winplay/debug"), "1")?;
    }

    let env = Env {
        exec: &SystemExecutor,
        host: &RealHost,
    };
    let info = SevenZipIso { env }.inspect(&config.windows.iso)?;
    let image = info
        .images
        .iter()
        .find(|i| i.name == config.windows.edicao)
        .ok_or("a edição do YAML não está na ISO")?;
    let input = PrepareInput {
        iso: &config.windows.iso,
        install_path: &info.install_path,
        kind: info.kind,
        index: image.index,
        setup_root: &setup,
        work_dir: &out.join("work"),
        payload_dir: &payload,
    };
    if reuse && setup.join("sources/install.swm").exists() {
        println!(
            "- reaproveitando {}; regravando só o payload no boot.wim",
            setup.display()
        );
        let cmds = prepare::commands(&input);
        // update e info --boot são os dois últimos.
        for cmd in &cmds[cmds.len() - 2..] {
            SystemExecutor.run_ok(cmd)?;
        }
    } else {
        let _ = std::fs::remove_dir_all(&setup);
        std::fs::create_dir_all(&setup)?;
        prepare::prepare(&SystemExecutor, &input, &|m| println!("- {m}"))?;
    }
    std::fs::remove_dir_all(&payload)?;
    println!("WPSETUP pronta em {}", setup.display());
    Ok(())
}
