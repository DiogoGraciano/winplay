//! `winplay install` e `winplay status`.

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use winplay_core::Env;
use winplay_core::config::{Config, Senha};
use winplay_core::exec::{CancelToken, DryRunExecutor, Executor, RealHost, SystemExecutor};
use winplay_core::helper::Helper;
use winplay_core::install::{Installer, Progress, default_cache_dir};
use winplay_core::plan::{self, Confirmation, PlanOptions, RandomIds};
use winplay_core::render::Secrets;
use winplay_core::stage::iso::SevenZipIso;
use winplay_core::state::{Fase, State, StateStore};
use winplay_proto::helper::BootTarget;

use crate::prompt;

pub struct InstallArgs {
    pub options: PlanOptions,
    pub dry_run: bool,
    pub reboot: bool,
    pub reschedule: bool,
}

fn config_hash(path: &Path) -> String {
    std::fs::read(path)
        .map(|b| {
            Sha256::digest(&b)
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect()
        })
        .unwrap_or_default()
}

fn ask_secrets(config: &Config) -> Result<Secrets> {
    let mut secrets = Secrets::default();
    if config.windows.senha == Senha::Prompt {
        secrets.senha = Some(prompt::new_password(&format!(
            "Senha da conta `{}` do Windows",
            config.windows.usuario
        ))?);
    }
    if let Some(wifi) = config.windows.rede.as_ref().and_then(|r| r.wifi.as_ref()) {
        secrets.wifi_senha = Some(prompt::new_password(&format!(
            "Senha do Wi-Fi `{}`",
            wifi.ssid
        ))?);
    }
    Ok(secrets)
}

fn progress(message: &str) {
    println!("- {message}");
}

pub fn install(config_path: &Path, args: &InstallArgs) -> Result<ExitCode> {
    let store = StateStore::new(StateStore::default_dir());
    let _lock = store.lock("winplay install")?;
    let config = Config::load(config_path)?;

    let dry = DryRunExecutor::new(SystemExecutor);
    let exec: &dyn Executor = if args.dry_run { &dry } else { &SystemExecutor };
    let env = Env {
        exec,
        host: &RealHost,
    };
    let helper = Helper::new(exec);
    let installer = Installer {
        env,
        helper: &helper,
        store: &store,
        cache_dir: default_cache_dir(),
        progress: &progress,
        cancel: CancelToken::new(),
    };

    let Some(mut state) = store.load()? else {
        return fresh_install(config_path, &config, args, &installer, &dry);
    };
    if args.dry_run {
        println!(
            "Instalação existente na fase {}. O --dry-run só vale para uma instalação nova.",
            state.fase.as_str()
        );
        return Ok(ExitCode::SUCCESS);
    }
    if state.config_hash != config_hash(config_path) {
        println!(
            "Aviso: o winplay.yaml mudou desde o início da instalação; a instalação continua com o plano original."
        );
    }
    match state.fase {
        Fase::Particionado => {
            winplay_core::helper::ensure_installed(installer.env, &progress)?;
            let secrets = ask_secrets(&config)?;
            installer.prepare(&mut state, &config, &secrets)?;
            installer.arm(&mut state)?;
            armed(args)
        }
        Fase::Preparado => {
            winplay_core::helper::ensure_installed(installer.env, &progress)?;
            installer.arm(&mut state)?;
            armed(args)
        }
        Fase::Finalizado => {
            println!(
                "A instalação {} já está finalizada. Use `winplay play <jogo>`.",
                state.install_id
            );
            Ok(ExitCode::SUCCESS)
        }
        _ => {
            winplay_core::helper::ensure_installed(installer.env, &progress)?;
            resume(config_path, &installer, &mut state, args)
        }
    }
}

fn fresh_install(
    config_path: &Path,
    config: &Config,
    args: &InstallArgs,
    installer: &Installer<'_>,
    dry: &DryRunExecutor<SystemExecutor>,
) -> Result<ExitCode> {
    // O plano lê o sistema de verdade mesmo no --dry-run (só consultas).
    let probe_env = Env {
        exec: &SystemExecutor,
        host: &RealHost,
    };
    let plan = plan::build(
        probe_env,
        &SevenZipIso { env: probe_env },
        config,
        args.options,
        &mut RandomIds,
    );
    print!("{}", plan::render_text(&plan));
    if !plan.is_executable() {
        return Ok(ExitCode::from(1));
    }
    if args.dry_run {
        let fake = plan.clone();
        let (label, size) = fake.format_target().context("plano sem alvo")?;
        let size = size.to_string();
        let confirmed = plan::confirm(
            fake,
            Confirmation {
                label,
                size: &size,
                accept_data_loss: true,
            },
        )?;
        if let Some(req) = confirmed.partition_request() {
            let cmd = installer
                .helper
                .command(&winplay_proto::helper::Request::Partition(Box::new(req)));
            println!(
                "\n--dry-run: a fase 2 chamaria `{} {}` com o pedido acima no stdin.",
                cmd.program,
                cmd.args.join(" ")
            );
        }
        println!(
            "--dry-run: nada foi executado ({} comando(s) que escrevem registrados).",
            dry.recorded().len()
        );
        return Ok(ExitCode::SUCCESS);
    }

    let (label, size) = plan.format_target().context("plano sem partição alvo")?;
    let size_str = size.to_string();
    let disk_desc = plan
        .disk
        .as_ref()
        .map(|d| format!("{} ({})", d.device, d.by_id))
        .unwrap_or_else(|| "disco alvo".into());
    println!();
    let confirmation = if plan.destroys_data() {
        println!(
            "Alvo: {disk_desc} · Partição {label} ({}) — este plano APAGA dados existentes (veja \"Partições que serão APAGADAS\" ou o aviso do --wipe acima).",
            size.human()
        );
        let typed =
            prompt::line("Digite APAGAR para confirmar a formatação e aceitar a perda de dados: ")?;
        let accept = typed.trim().eq_ignore_ascii_case("APAGAR");
        (label.to_string(), size_str, accept)
    } else {
        println!(
            "Alvo: {disk_desc} · Partição {label} ({size} / {}).",
            size.human()
        );
        let typed_label = prompt::line(&format!(
            "Digite `{label}` para confirmar a formatação ({size}): "
        ))?;
        (typed_label, size_str, false)
    };
    let confirmed = match plan::confirm(
        plan,
        Confirmation {
            label: &confirmation.0,
            size: &confirmation.1,
            accept_data_loss: confirmation.2,
        },
    ) {
        Ok(c) => c,
        Err(e) => {
            println!("Cancelado: {e}. Nada foi escrito.");
            return Ok(ExitCode::from(1));
        }
    };
    winplay_core::helper::ensure_installed(installer.env, &progress)?;
    let secrets = ask_secrets(config)?;
    installer.start(&confirmed, config, config_hash(config_path), &secrets)?;
    armed(args)
}

fn armed(args: &InstallArgs) -> Result<ExitCode> {
    println!();
    println!(
        "Pronto para instalar o Windows. No próximo boot, o PC entra no WinPE, instala e configura"
    );
    println!(
        "o Windows sozinho e volta para o Linux. Depois rode `winplay install` de novo para finalizar."
    );
    reboot_if(args.reboot)
}

fn reboot_if(reboot: bool) -> Result<ExitCode> {
    if reboot {
        println!("Reiniciando...");
        SystemExecutor.run_ok(&winplay_core::exec::Cmd::mutate("systemctl", ["reboot"]))?;
    } else {
        println!("Reinicie quando quiser (ou rode com --reboot).");
    }
    Ok(ExitCode::SUCCESS)
}

fn resume(
    config_path: &Path,
    installer: &Installer<'_>,
    state: &mut State,
    args: &InstallArgs,
) -> Result<ExitCode> {
    match installer.check(state)? {
        Progress::Finished => {
            println!(
                "Instalação finalizada. Logs do Windows em {}.",
                installer.store.logs_dir().display()
            );
            if let Ok(config) = Config::load(config_path)
                && let Ok(paths) = winplay_core::session::write_shortcuts(
                    &config,
                    &winplay_core::session::applications_dir(),
                )
            {
                println!("Atalhos criados: {}.", paths.len());
            }
            println!(
                "Para jogar sem senha, rode `winplay doctor --fix` uma vez (instala a regra polkit)."
            );
            Ok(ExitCode::SUCCESS)
        }
        Progress::Armed => {
            println!("O WinPE ainda não rodou (o firmware pode ter ignorado o BootNext).");
            if args.reschedule {
                installer.reschedule(state)?;
                println!("Boot no WinPE agendado de novo.");
                return reboot_if(args.reboot);
            }
            println!("Rode `winplay install --reagendar` para agendar o WinPE de novo.");
            Ok(ExitCode::from(1))
        }
        Progress::WindowsPending { status } => {
            let fase = status
                .as_ref()
                .map(|s| s.fase.as_str())
                .unwrap_or(state.fase.as_str());
            println!("O Windows ainda não terminou: última fase registrada `{fase}`.");
            if args.reschedule {
                let target = installer.reschedule(state)?;
                println!(
                    "Próximo boot agendado no {}.",
                    if target == BootTarget::Windows {
                        "Windows"
                    } else {
                        "WinPE"
                    }
                );
                return reboot_if(args.reboot);
            }
            println!(
                "Rode `winplay install --reagendar` para voltar ao Windows e deixar ele terminar."
            );
            Ok(ExitCode::from(1))
        }
        Progress::WindowsFailed { status } => {
            println!(
                "O Windows registrou um erro: {}",
                status.erro.as_deref().unwrap_or("(sem mensagem)")
            );
            for e in status.etapas.iter().filter(|e| !e.ok) {
                println!(
                    "  etapa `{}` falhou: {}",
                    e.nome,
                    e.detalhe.as_deref().unwrap_or("")
                );
            }
            println!("Logs em {}.", installer.store.logs_dir().display());
            Ok(ExitCode::from(1))
        }
    }
}

pub fn status(read_windows: bool) -> Result<ExitCode> {
    let store = StateStore::new(StateStore::default_dir());
    let Some(mut state) = store.load()? else {
        println!("Nenhuma instalação. Comece com `winplay plan` e `winplay install`.");
        return Ok(ExitCode::SUCCESS);
    };
    println!("Instalação {}", state.install_id);
    println!(
        "  fase {}: {} (atualizado em {})",
        state.fase.number(),
        state.fase.as_str(),
        state.atualizado_em
    );
    println!(
        "  disco: {} ({})",
        state.disco.by_id,
        state.disco.modelo.as_deref().unwrap_or("-")
    );
    println!(
        "  imagem: {} (índice {})",
        state.imagem.nome, state.imagem.indice
    );
    for (role, partuuid) in &state.particoes {
        println!("  {role}: /dev/disk/by-partuuid/{partuuid}");
    }
    if let Some(e) = &state.erro {
        println!("  erro: {e}");
    }
    if state.partuuid(winplay_proto::Role::Setup).is_some() {
        println!(
            "  aviso: a WPSETUP ainda existe e guarda a senha do Windows no payload; ela é apagada no finalize."
        );
    }
    if !read_windows {
        if (Fase::Armado..Fase::Finalizado).contains(&state.fase) {
            println!(
                "Use `winplay status --windows` para ler o status gravado pelo Windows (pede a senha)."
            );
        }
        return Ok(ExitCode::SUCCESS);
    }
    let _lock = store.lock("winplay status")?;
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
        cancel: CancelToken::new(),
    };
    match installer.windows_status(&state)? {
        None => println!("O Windows ainda não gravou status."),
        Some(s) => {
            println!("Status do Windows: {}", s.fase);
            for e in &s.etapas {
                println!(
                    "  [{}] {} {}",
                    if e.ok { "ok" } else { "ERRO" },
                    e.nome,
                    e.detalhe.as_deref().unwrap_or("")
                );
            }
            if let Some(err) = &s.erro {
                println!("  erro: {err}");
            }
        }
    }
    let _ = &mut state;
    if state.fase == Fase::Erro {
        bail!("a instalação falhou");
    }
    Ok(ExitCode::SUCCESS)
}
