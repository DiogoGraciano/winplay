//! Núcleo dos helpers privilegiados (spec, seção 11).
//!
//! Não depende do `winplay-core`, só do `winplay-proto`, para o código que roda
//! como root ser pequeno e auditável. Toda operação:
//!
//! 1. pega o lock em `/var/lib/winplay/lock`;
//! 2. carrega o registro de root da instalação (nunca o `state.json` do usuário);
//! 3. confere a partição pelo registro **e** pelo marcador, e o disco pelo
//!    modelo e serial;
//! 4. só então executa comandos fixos.

mod boot;
mod disk;
mod mount;
mod polkit;
mod registry;

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use winplay_proto::exec::{ExecError, Executor};
use winplay_proto::helper::{Request, Response};

pub use registry::RegistryStore;

/// Ambiente do helper. Os testes trocam os diretórios e o executor.
pub struct Ctx<'a> {
    pub exec: &'a dyn Executor,
    pub registry_dir: PathBuf,
    pub mount_base: PathBuf,
    pub polkit_rules_dir: PathBuf,
    /// Usuário que chamou o pkexec: dono das montagens feitas para ele.
    pub caller_uid: u32,
    pub caller_gid: u32,
    /// Resolve links como `/dev/disk/by-id/...`. Nos testes, um mapa fixo.
    pub resolve: &'a dyn Fn(&Path) -> io::Result<PathBuf>,
    /// Pausa entre tentativas (o udev cria os links depois do `partx`).
    pub sleep: &'a dyn Fn(u64),
    /// Só `true` nos testes de integração com discos de loop; em produção, apenas `/dev/disk/by-id/`.
    pub allow_loop_devices: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum HelperError {
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
}

pub type Result<T> = std::result::Result<T, HelperError>;

pub(crate) fn refuse<T>(message: impl Into<String>) -> Result<T> {
    Err(HelperError::Refused(message.into()))
}

pub(crate) trait IoContext<T> {
    fn ctx(self, context: impl FnOnce() -> String) -> Result<T>;
}

impl<T> IoContext<T> for io::Result<T> {
    fn ctx(self, context: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|source| HelperError::Io {
            context: context(),
            source,
        })
    }
}

/// Qual binário está atendendo: o de sessão só aceita o que dispensa senha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Admin,
    Session,
}

/// Processa um pedido. `op` é o argumento do argv e precisa bater com o JSON.
pub fn handle(ctx: &Ctx<'_>, flavor: Flavor, op: &str, request: &Request) -> Response {
    match dispatch(ctx, flavor, op, request) {
        Ok(data) => Response::Ok { data },
        Err(e) => Response::Erro {
            message: e.to_string(),
        },
    }
}

fn dispatch(
    ctx: &Ctx<'_>,
    flavor: Flavor,
    op: &str,
    request: &Request,
) -> Result<serde_json::Value> {
    if op != request.op() {
        return refuse(format!(
            "a operação do argv (`{op}`) não é a do pedido (`{}`)",
            request.op()
        ));
    }
    if flavor == Flavor::Session && !request.allowed_without_password() {
        return refuse(format!(
            "`{op}` não é permitido no helper de sessão; use o winplay-helper"
        ));
    }
    fs::create_dir_all(&ctx.registry_dir)
        .ctx(|| format!("criando {}", ctx.registry_dir.display()))?;
    let store = RegistryStore::new(&ctx.registry_dir);
    let _lock = store.lock()?;
    let json = |v: &dyn erased::Json| v.to_value();
    use winplay_proto::helper::Request as R;
    Ok(match request {
        R::Partition(req) => json(&disk::partition(ctx, &store, req)?),
        R::Mount {
            install_id,
            role,
            read_only,
        } => json(&mount::mount_for_user(
            ctx,
            &store,
            *install_id,
            *role,
            *read_only,
        )?),
        R::Umount { install_id, role } => {
            mount::umount_for_user(ctx, &store, *install_id, *role)?;
            serde_json::Value::Null
        }
        R::EspBackup { install_id } => json(&boot::esp_backup(ctx, &store, *install_id)?),
        R::EspRestore { install_id } => {
            boot::esp_restore(ctx, &store, *install_id)?;
            serde_json::Value::Null
        }
        R::EfiEntry { install_id } => json(&boot::efi_entry(ctx, &store, *install_id)?),
        R::RemoveEntry {
            install_id,
            windows,
        } => {
            boot::remove_entry(ctx, &store, *install_id, *windows)?;
            serde_json::Value::Null
        }
        R::WriteSession {
            install_id,
            session,
        } => {
            mount::write_session(ctx, &store, *install_id, session)?;
            serde_json::Value::Null
        }
        R::Bootnext { install_id, target } => {
            json(&boot::bootnext(ctx, &store, *install_id, *target)?)
        }
        R::Bootorder { install_id } => json(&boot::restore_boot_order(ctx, &store, *install_id)?),
        R::DeletePartition { install_id, role } => {
            disk::delete_partition(ctx, &store, *install_id, *role)?;
            serde_json::Value::Null
        }
        R::RemoveEspDir { install_id } => {
            boot::remove_esp_dir(ctx, &store, *install_id)?;
            serde_json::Value::Null
        }
        R::InstallPolkitRule { user } => {
            polkit::install_rule(ctx, user)?;
            serde_json::Value::Null
        }
        R::Forget { install_id } => {
            store.forget(*install_id)?;
            serde_json::Value::Null
        }
    })
}

mod erased {
    pub trait Json {
        fn to_value(&self) -> serde_json::Value;
    }

    impl<T: serde::Serialize> Json for T {
        fn to_value(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
        }
    }
}

/// `main` dos dois binários.
pub fn run_main(flavor: Flavor) -> std::process::ExitCode {
    let respond = |r: Response| {
        println!("{}", serde_json::to_string(&r).unwrap_or_default());
        match r {
            Response::Ok { .. } => std::process::ExitCode::SUCCESS,
            Response::Erro { .. } => std::process::ExitCode::from(1),
        }
    };
    let erro = |m: String| Response::Erro { message: m };

    if !rustix::process::geteuid().is_root() {
        return respond(erro("o helper precisa rodar como root (via pkexec)".into()));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [op] = args.as_slice() else {
        return respond(erro("uso: winplay-helper <operação> < pedido.json".into()));
    };
    let mut input = String::new();
    if let Err(e) = io::stdin().take(1024 * 1024).read_to_string(&mut input) {
        return respond(erro(format!("falha ao ler o pedido: {e}")));
    }
    let request: Request = match serde_json::from_str(&input) {
        Ok(r) => r,
        Err(e) => return respond(erro(format!("pedido inválido: {e}"))),
    };
    let Some((uid, gid)) = caller() else {
        return respond(erro(
            "não foi possível saber quem chamou o helper (PKEXEC_UID)".into(),
        ));
    };
    let exec = winplay_proto::exec::SystemExecutor;
    let resolve = |p: &Path| fs::canonicalize(p);
    let sleep = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
    let ctx = Ctx {
        exec: &exec,
        registry_dir: PathBuf::from(winplay_proto::helper::REGISTRY_DIR),
        mount_base: PathBuf::from(winplay_proto::helper::MOUNT_BASE),
        polkit_rules_dir: PathBuf::from("/etc/polkit-1/rules.d"),
        caller_uid: uid,
        caller_gid: gid,
        resolve: &resolve,
        sleep: &sleep,
        allow_loop_devices: false,
    };
    respond(handle(&ctx, flavor, op, &request))
}

/// `PKEXEC_UID` vem do pkexec, que é setuid e confiável; o gid é o primário do usuário.
fn caller() -> Option<(u32, u32)> {
    let uid: u32 = std::env::var("PKEXEC_UID")
        .or_else(|_| std::env::var("SUDO_UID"))
        .ok()?
        .parse()
        .ok()?;
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    let gid = passwd
        .lines()
        .map(|l| l.split(':').collect::<Vec<_>>())
        .find(|f| f.len() > 3 && f[2] == uid.to_string())
        .and_then(|f| f[3].parse().ok())?;
    Some((uid, gid))
}

#[cfg(test)]
mod tests;
