//! Execução de comandos externos (spec, seção 12).
//!
//! Toda chamada a ferramenta externa passa pela trait [`Executor`]. O `--dry-run`
//! usa [`DryRunExecutor`], que roda as consultas e só registra o que escreveria.

mod host;

pub mod fake;

pub use host::{Host, RealHost};

use std::fmt;
use std::io;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use serde::Serialize;

/// Se o comando altera o sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    /// Só consulta: `lsblk`, `efibootmgr` sem argumentos, `wimlib-imagex info`.
    /// Também entram aqui ações reversíveis que não tocam discos, como montar a ISO
    /// em modo leitura. Roda mesmo no `--dry-run`.
    Probe,
    /// Escreve em disco, na NVRAM ou em arquivo. No `--dry-run`, só é registrado.
    Mutate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    pub effect: Effect,
}

impl Cmd {
    pub fn probe<I, S>(program: &str, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::new(program, args, Effect::Probe)
    }

    pub fn mutate<I, S>(program: &str, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::new(program, args, Effect::Mutate)
    }

    fn new<I, S>(program: &str, args: I, effect: Effect) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            program: program.to_string(),
            args: args.into_iter().map(Into::into).collect(),
            effect,
        }
    }
}

fn shell_quote(arg: &str) -> String {
    let plain = !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b));
    if plain {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

impl fmt::Display for Cmd {
    /// Linha de shell equivalente, com aspas onde precisa.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&shell_quote(&self.program))?;
        for arg in &self.args {
            write!(f, " {}", shell_quote(arg))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            status: 0,
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }

    pub fn failed(status: i32, stderr: impl Into<String>) -> Self {
        Self {
            status,
            stdout: String::new(),
            stderr: stderr.into(),
        }
    }

    pub fn success(&self) -> bool {
        self.status == 0
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("não foi possível executar `{program}`: {source}")]
    Spawn { program: String, source: io::Error },
    #[error("`{cmd}` terminou com código {status}: {stderr}")]
    Failed {
        cmd: String,
        status: i32,
        stderr: String,
    },
    #[error("nenhuma resposta programada para `{0}`")]
    Unscripted(String),
}

impl ExecError {
    /// O programa não existe no sistema.
    pub fn is_not_found(&self) -> bool {
        matches!(self, ExecError::Spawn { source, .. } if source.kind() == io::ErrorKind::NotFound)
    }
}

pub trait Executor: Send + Sync {
    fn run(&self, cmd: &Cmd) -> Result<Output, ExecError>;

    /// Roda e devolve o stdout, tratando código de saída diferente de zero como erro.
    fn run_ok(&self, cmd: &Cmd) -> Result<String, ExecError> {
        let out = self.run(cmd)?;
        if out.success() {
            Ok(out.stdout)
        } else {
            Err(ExecError::Failed {
                cmd: cmd.to_string(),
                status: out.status,
                stderr: out.stderr.trim().to_string(),
            })
        }
    }
}

/// Roda os comandos de verdade, sempre com `LC_ALL=C` para a saída não vir traduzida.
pub struct SystemExecutor;

impl Executor for SystemExecutor {
    fn run(&self, cmd: &Cmd) -> Result<Output, ExecError> {
        let out = Command::new(&cmd.program)
            .args(&cmd.args)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .output()
            .map_err(|source| ExecError::Spawn {
                program: cmd.program.clone(),
                source,
            })?;
        Ok(Output {
            status: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// Roda as consultas no executor interno e só registra os comandos que escrevem.
pub struct DryRunExecutor<E> {
    inner: E,
    recorded: Mutex<Vec<Cmd>>,
}

impl<E: Executor> DryRunExecutor<E> {
    pub fn new(inner: E) -> Self {
        Self {
            inner,
            recorded: Mutex::new(Vec::new()),
        }
    }

    /// Comandos que teriam escrito alguma coisa, na ordem.
    pub fn recorded(&self) -> Vec<Cmd> {
        self.recorded
            .lock()
            .map(|log| log.clone())
            .unwrap_or_default()
    }
}

impl<E: Executor> Executor for DryRunExecutor<E> {
    fn run(&self, cmd: &Cmd) -> Result<Output, ExecError> {
        match cmd.effect {
            Effect::Probe => self.inner.run(cmd),
            Effect::Mutate => {
                if let Ok(mut log) = self.recorded.lock() {
                    log.push(cmd.clone());
                }
                Ok(Output::default())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::ScriptedExecutor;
    use super::*;

    #[test]
    fn display_quotes_only_when_needed() {
        let cmd = Cmd::mutate("sgdisk", ["--change-name=2:GAMEWIN", "a b", "it's"]);
        assert_eq!(
            cmd.to_string(),
            r"sgdisk --change-name=2:GAMEWIN 'a b' 'it'\''s'"
        );
    }

    #[test]
    fn dry_run_records_mutations_and_runs_probes() {
        let inner = ScriptedExecutor::new().respond("lsblk", None, Output::ok("{}"));
        let dry = DryRunExecutor::new(inner);
        assert_eq!(dry.run_ok(&Cmd::probe("lsblk", ["--json"])).unwrap(), "{}");
        dry.run_ok(&Cmd::mutate("sgdisk", ["--zap-all", "/dev/x"]))
            .unwrap();
        let recorded = dry.recorded();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].program, "sgdisk");
    }
}
