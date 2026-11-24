//! `winplay`: CLI fino sobre o `winplay-core` (spec, seções 2 e 5).

mod install;
mod prompt;
mod session;
mod sync;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use winplay_core::Env;
use winplay_core::config::{self, Config};
use winplay_core::doctor::{self, Status};
use winplay_core::exec::{RealHost, SystemExecutor};
use winplay_core::plan::{self, PlanOptions, RandomIds};
use winplay_core::stage::iso::SevenZipIso;

#[derive(Parser)]
#[command(
    name = "winplay",
    version,
    about = "Instala, a partir do Linux, um Windows enxuto para jogos e abre jogos nele com um comando"
)]
struct Cli {
    /// Arquivo de configuração (padrão: ~/.config/winplay/winplay.yaml).
    #[arg(long, global = true, value_name = "ARQUIVO")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Cria o winplay.yaml a partir do exemplo.
    Init {
        /// Sobrescreve um winplay.yaml existente.
        #[arg(long)]
        force: bool,
    },
    /// Valida a configuração e mostra exatamente o que será feito. Nunca escreve nada.
    Plan(PlanArgs),
    /// Executa o plano: particiona, prepara a WPSETUP e agenda o WinPE. Retomável.
    Install {
        #[command(flatten)]
        plan: PlanArgs,
        /// Mostra o que seria feito sem executar nada.
        #[arg(long)]
        dry_run: bool,
        /// Reinicia sozinho quando estiver pronto.
        #[arg(long)]
        reboot: bool,
        /// Agenda de novo o WinPE ou o Windows (retomada, spec seção 6).
        #[arg(long = "reagendar")]
        reschedule: bool,
    },
    /// Fase atual da instalação.
    Status {
        /// Lê também o status gravado pelo Windows na WPSETUP (pede a senha).
        #[arg(long)]
        windows: bool,
    },
    /// Reinicia no Windows e abre o jogo. Volta ao Linux quando o jogo fecha.
    Play {
        /// Nome do jogo, como em `jogos` no winplay.yaml.
        jogo: String,
        /// Sem a contagem regressiva.
        #[arg(long)]
        agora: bool,
    },
    /// Reinicia no Windows sem abrir jogo.
    Windows {
        #[arg(long)]
        agora: bool,
    },
    /// Baixa ou atualiza jogos pela Steam na biblioteca compartilhada.
    Sync {
        /// Só este jogo (padrão: todos os de `jogos`).
        jogo: Option<String>,
        /// Faz o login na Steam (uma vez, com Steam Guard).
        #[arg(long, value_name = "USUARIO", conflicts_with = "jogo")]
        login: Option<String>,
    },
    /// (Re)cria os atalhos .desktop dos jogos.
    Shortcuts,
    /// Remove a instalação: entradas de boot e as partições criadas pelo winplay.
    Uninstall,
    /// Confere dependências, firmware, TPM, Secure Boot, CPU, relógio e Vulkan.
    Doctor {
        /// Saída em JSON.
        #[arg(long)]
        json: bool,
        /// Corrige o que dá: regra polkit do play sem senha e ordem de boot.
        #[arg(long)]
        fix: bool,
    },
}

#[derive(Args)]
struct PlanArgs {
    /// Aceita disco removível ou USB.
    #[arg(long)]
    allow_removable: bool,
    /// Aceita uma ESP existente que já tem outro Windows.
    #[arg(long)]
    share_esp_with_windows: bool,
    /// Em `particao-existente`, apaga o sistema de arquivos atual da partição.
    #[arg(long)]
    wipe: bool,
    /// Saída em JSON.
    #[arg(long)]
    json: bool,
}

fn main() -> ExitCode {
    if rustix::process::geteuid().is_root() {
        eprintln!(
            "winplay: não rode como root. As operações privilegiadas passam pelo winplay-helper, via pkexec."
        );
        return ExitCode::from(2);
    }
    let cli = Cli::parse();
    let config_path = cli
        .config
        .clone()
        .unwrap_or_else(config::default_config_path);
    let result = match cli.command {
        Command::Init { force } => init(&config_path, force),
        Command::Plan(args) => plan(&config_path, &args),
        Command::Install {
            plan,
            dry_run,
            reboot,
            reschedule,
        } => install::install(
            &config_path,
            &install::InstallArgs {
                options: plan.options(),
                dry_run,
                reboot,
                reschedule,
            },
        ),
        Command::Status { windows } => install::status(windows),
        Command::Play { jogo, agora } => session::play(&config_path, Some(&jogo), agora),
        Command::Windows { agora } => session::play(&config_path, None, agora),
        Command::Sync { jogo, login } => match login {
            Some(user) => sync::login(&user),
            None => sync::sync(&config_path, jogo.as_deref()),
        },
        Command::Shortcuts => session::shortcuts(&config_path),
        Command::Uninstall => session::uninstall(),
        Command::Doctor { json, fix } => {
            if fix {
                session::doctor_fix()
                    .map(|()| ExitCode::SUCCESS)
                    .and_then(|_| doctor(json))
            } else {
                doctor(json)
            }
        }
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("winplay: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn init(path: &Path, force: bool) -> Result<ExitCode> {
    if path.exists() && !force {
        bail!(
            "{} já existe (use --force para sobrescrever)",
            path.display()
        );
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("criando {}", dir.display()))?;
    }
    std::fs::write(path, config::EXAMPLE)
        .with_context(|| format!("gravando {}", path.display()))?;
    println!("Criado {} a partir do exemplo.", path.display());
    println!("(O assistente gráfico chega com o winplay-gui, no M6.)");
    println!();
    println!("Preencha pelo menos:");
    println!(
        "  alvo.disco       disco alvo, por /dev/disk/by-id/ (liste com `ls -l /dev/disk/by-id/`)"
    );
    println!("  alvo.modo        espaco-livre, particao-existente ou disco-inteiro");
    println!("  alvo.tamanho     tamanho da partição do Windows (modo espaco-livre)");
    println!("  alvo.esp         nova (SSD só do Windows) ou existente (mesmo disco do Linux)");
    println!("  windows.iso      ISO oficial do Windows 11");
    println!("  windows.edicao   nome exato da edição (ex.: Windows 11 Pro)");
    println!("  windows.usuario  conta local do Windows");
    println!();
    println!("Depois rode `winplay plan` para conferir.");
    Ok(ExitCode::SUCCESS)
}

impl PlanArgs {
    fn options(&self) -> PlanOptions {
        PlanOptions {
            allow_removable: self.allow_removable,
            share_esp_with_windows: self.share_esp_with_windows,
            wipe: self.wipe,
        }
    }
}

fn plan(path: &Path, args: &PlanArgs) -> Result<ExitCode> {
    let config = Config::load(path)?;
    let env = Env {
        exec: &SystemExecutor,
        host: &RealHost,
    };
    let plan = plan::build(
        env,
        &SevenZipIso { env },
        &config,
        args.options(),
        &mut RandomIds,
    );
    if args.json {
        println!("{}", serde_json::to_string_pretty(&plan)?);
    } else {
        print!("{}", plan::render_text(&plan));
    }
    Ok(if plan.is_executable() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn doctor(json: bool) -> Result<ExitCode> {
    let env = Env {
        exec: &SystemExecutor,
        host: &RealHost,
    };
    let mut checks = doctor::run(env);
    let installed =
        winplay_core::state::StateStore::new(winplay_core::state::StateStore::default_dir())
            .load()
            .ok()
            .flatten()
            .is_some_and(|s| s.fase == winplay_core::state::Fase::Finalizado);
    if installed {
        checks.extend(doctor::installed(env));
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&checks)?);
    } else {
        for c in &checks {
            let mark = match c.status {
                Status::Ok => "ok   ",
                Status::Info => "info ",
                Status::Aviso => "aviso",
                Status::Erro => "ERRO ",
            };
            println!("[{mark}] {}: {}", c.title, c.detail);
            if let Some(h) = &c.hint
                && c.status != Status::Ok
            {
                println!("        dica: {h}");
            }
        }
        let errors = checks.iter().filter(|c| c.status == Status::Erro).count();
        let warnings = checks.iter().filter(|c| c.status == Status::Aviso).count();
        println!();
        println!("{errors} erro(s), {warnings} aviso(s).");
    }
    Ok(if doctor::has_errors(&checks) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}
