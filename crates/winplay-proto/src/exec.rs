//! Execução de comandos externos (spec, seção 12).
//!
//! Toda chamada a ferramenta externa passa pela trait [`Executor`]. O `--dry-run`
//! usa [`DryRunExecutor`], que roda as consultas e só registra o que escreveria.

use std::fmt;
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde::Serialize;

/// Sinal de cancelamento cooperativo compartilhado entre quem chama e o [`Executor`].
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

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
    /// Texto enviado ao stdin (ex.: comandos do `wimlib-imagex update`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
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
            stdin: None,
        }
    }

    pub fn with_stdin(mut self, stdin: impl Into<String>) -> Self {
        self.stdin = Some(stdin.into());
        self
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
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
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Output {
    pub fn ok(stdout: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 0,
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }

    pub fn failed(status: i32, stderr: impl Into<String>) -> Self {
        Self {
            status,
            stdout: Vec::new(),
            stderr: stderr.into(),
        }
    }

    pub fn success(&self) -> bool {
        self.status == 0
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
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
    #[error("falha ao ler a saída de `{cmd}`: {source}")]
    Stream { cmd: String, source: io::Error },
    #[error("operação cancelada pelo usuário")]
    Cancelled,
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
        check(cmd, &out)?;
        Ok(out.text())
    }

    /// Roda o comando e devolve `Err(ExecError::Cancelled)` se `cancel` for acionado.
    fn run_cancelable(&self, cmd: &Cmd, cancel: &CancelToken) -> Result<Output, ExecError> {
        if cancel.is_cancelled() {
            return Err(ExecError::Cancelled);
        }
        self.run(cmd)
    }

    /// Roda e devolve o stdout, respeitando `cancel` e tratando código diferente de zero como erro.
    fn run_ok_cancelable(&self, cmd: &Cmd, cancel: &CancelToken) -> Result<String, ExecError> {
        let out = self.run_cancelable(cmd, cancel)?;
        check(cmd, &out)?;
        Ok(out.text())
    }

    /// Entrega o stdout a `consume` enquanto o comando roda, sem guardar tudo na
    /// memória. Se `consume` termina antes do fim da saída, o comando é encerrado
    /// e isso conta como sucesso.
    fn stream(
        &self,
        cmd: &Cmd,
        consume: &mut dyn FnMut(&mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ExecError> {
        let out = self.run(cmd)?;
        check(cmd, &out)?;
        consume(&mut out.stdout.as_slice()).map_err(|source| ExecError::Stream {
            cmd: cmd.to_string(),
            source,
        })
    }

    /// Igual a [`Self::stream`], mas interrompe o processo se `cancel` for acionado.
    fn stream_cancelable(
        &self,
        cmd: &Cmd,
        cancel: &CancelToken,
        consume: &mut dyn FnMut(&mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ExecError> {
        if cancel.is_cancelled() {
            return Err(ExecError::Cancelled);
        }
        self.stream(cmd, consume)
    }
}

fn check(cmd: &Cmd, out: &Output) -> Result<(), ExecError> {
    if out.success() {
        Ok(())
    } else {
        Err(ExecError::Failed {
            cmd: cmd.to_string(),
            status: out.status,
            stderr: out.stderr.trim().to_string(),
        })
    }
}

fn command(cmd: &Cmd) -> Command {
    let mut c = Command::new(&cmd.program);
    c.args(&cmd.args).env("LC_ALL", "C").env("LANG", "C");
    c
}

fn spawn_error(cmd: &Cmd) -> impl FnOnce(io::Error) -> ExecError + '_ {
    move |source| ExecError::Spawn {
        program: cmd.program.clone(),
        source,
    }
}

struct ChannelReader {
    rx: mpsc::Receiver<io::Result<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
    cancel: CancelToken,
}

impl Read for ChannelReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos < self.buf.len() {
            let n = (self.buf.len() - self.pos).min(out.len());
            out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
            self.pos += n;
            return Ok(n);
        }
        loop {
            if self.cancel.is_cancelled() {
                // Não usar ErrorKind::Interrupted: `read_to_end` e `BufRead::lines`
                // tentam de novo automaticamente quando recebem EINTR.
                return Err(io::Error::other("cancelled"));
            }
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(chunk)) => {
                    if chunk.is_empty() {
                        return Ok(0);
                    }
                    let n = chunk.len().min(out.len());
                    out[..n].copy_from_slice(&chunk[..n]);
                    self.buf = chunk;
                    self.pos = n;
                    return Ok(n);
                }
                Ok(Err(e)) => return Err(e),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
    }
}

/// Roda os comandos de verdade, sempre com `LC_ALL=C` para a saída não vir traduzida.
pub struct SystemExecutor;

impl Executor for SystemExecutor {
    fn run(&self, cmd: &Cmd) -> Result<Output, ExecError> {
        let mut c = command(cmd);
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        c.stdin(if cmd.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        let mut child = c.spawn().map_err(spawn_error(cmd))?;
        if let (Some(input), Some(mut pipe)) = (&cmd.stdin, child.stdin.take()) {
            // Erro de escrita aparece no código de saída do comando.
            let _ = pipe.write_all(input.as_bytes());
        }
        let out = child.wait_with_output().map_err(spawn_error(cmd))?;
        Ok(Output {
            status: out.status.code().unwrap_or(-1),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }

    fn run_cancelable(&self, cmd: &Cmd, cancel: &CancelToken) -> Result<Output, ExecError> {
        if cancel.is_cancelled() {
            return Err(ExecError::Cancelled);
        }
        let mut c = command(cmd);
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        c.stdin(if cmd.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        let mut child = c.spawn().map_err(spawn_error(cmd))?;
        if let (Some(input), Some(mut pipe)) = (&cmd.stdin, child.stdin.take()) {
            let _ = pipe.write_all(input.as_bytes());
        }
        let stdout_handle = child.stdout.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = pipe.read_to_end(&mut buf);
                buf
            })
        });
        let stderr_handle = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = pipe.read_to_end(&mut buf);
                buf
            })
        });
        let status = loop {
            if cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return Err(ExecError::Cancelled);
            }
            match child.try_wait().map_err(spawn_error(cmd))? {
                Some(status) => break status,
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let stdout = stdout_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr_bytes = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        Ok(Output {
            status: status.code().unwrap_or(-1),
            stdout,
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        })
    }

    fn stream(
        &self,
        cmd: &Cmd,
        consume: &mut dyn FnMut(&mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ExecError> {
        let mut c = command(cmd);
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().map_err(spawn_error(cmd))?;
        let mut stdout = child.stdout.take().ok_or_else(|| ExecError::Stream {
            cmd: cmd.to_string(),
            source: io::Error::other("sem stdout"),
        })?;
        let result = consume(&mut stdout);
        drop(stdout);
        if result.is_ok() {
            // Terminou de ler antes do fim: não precisa do resto da saída.
            let _ = child.kill();
        }
        let out = child.wait_with_output().map_err(spawn_error(cmd))?;
        match result {
            Ok(()) => Ok(()),
            Err(source) if out.status.success() || out.status.code().is_none() => {
                Err(ExecError::Stream {
                    cmd: cmd.to_string(),
                    source,
                })
            }
            Err(_) => Err(ExecError::Failed {
                cmd: cmd.to_string(),
                status: out.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
        }
    }

    fn stream_cancelable(
        &self,
        cmd: &Cmd,
        cancel: &CancelToken,
        consume: &mut dyn FnMut(&mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ExecError> {
        if cancel.is_cancelled() {
            return Err(ExecError::Cancelled);
        }
        let mut c = command(cmd);
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().map_err(spawn_error(cmd))?;
        let mut stdout = child.stdout.take().ok_or_else(|| ExecError::Stream {
            cmd: cmd.to_string(),
            source: io::Error::other("sem stdout"),
        })?;
        let (tx, rx) = mpsc::sync_channel::<io::Result<Vec<u8>>>(16);
        let reader_thread = std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send(Ok(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        break;
                    }
                }
            }
        });
        let mut reader = ChannelReader {
            rx,
            buf: Vec::new(),
            pos: 0,
            cancel: cancel.clone(),
        };
        let result = consume(&mut reader);
        drop(reader);
        let cancelled = cancel.is_cancelled();
        if result.is_ok() || cancelled {
            let _ = child.kill();
        }
        let out = child.wait_with_output().map_err(spawn_error(cmd))?;
        let _ = reader_thread.join();
        if cancelled {
            return Err(ExecError::Cancelled);
        }
        match result {
            Ok(()) => Ok(()),
            Err(source) if out.status.success() || out.status.code().is_none() => {
                Err(ExecError::Stream {
                    cmd: cmd.to_string(),
                    source,
                })
            }
            Err(_) => Err(ExecError::Failed {
                cmd: cmd.to_string(),
                status: out.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
        }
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
    fn stream(
        &self,
        cmd: &Cmd,
        consume: &mut dyn FnMut(&mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ExecError> {
        match cmd.effect {
            Effect::Probe => self.inner.stream(cmd, consume),
            Effect::Mutate => {
                if let Ok(mut log) = self.recorded.lock() {
                    log.push(cmd.clone());
                }
                Ok(())
            }
        }
    }

    fn stream_cancelable(
        &self,
        cmd: &Cmd,
        cancel: &CancelToken,
        consume: &mut dyn FnMut(&mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ExecError> {
        if cancel.is_cancelled() {
            return Err(ExecError::Cancelled);
        }
        match cmd.effect {
            Effect::Probe => self.inner.stream_cancelable(cmd, cancel, consume),
            Effect::Mutate => {
                if let Ok(mut log) = self.recorded.lock() {
                    log.push(cmd.clone());
                }
                Ok(())
            }
        }
    }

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

    fn run_cancelable(&self, cmd: &Cmd, cancel: &CancelToken) -> Result<Output, ExecError> {
        if cancel.is_cancelled() {
            return Err(ExecError::Cancelled);
        }
        match cmd.effect {
            Effect::Probe => self.inner.run_cancelable(cmd, cancel),
            Effect::Mutate => {
                if let Ok(mut log) = self.recorded.lock() {
                    log.push(cmd.clone());
                }
                Ok(Output::default())
            }
        }
    }
}

/// Responde com saídas programadas e registra todo comando recebido.
#[derive(Default)]
pub struct ScriptedExecutor {
    rules: Vec<(String, Option<Vec<String>>, Output)>,
    log: Mutex<Vec<Cmd>>,
}

impl ScriptedExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Programa uma resposta. Com `args: None`, vale para qualquer argumento.
    /// A primeira regra que casa é usada.
    pub fn respond(mut self, program: &str, args: Option<&[&str]>, output: Output) -> Self {
        self.rules.push((
            program.to_string(),
            args.map(|a| a.iter().map(|s| s.to_string()).collect()),
            output,
        ));
        self
    }

    pub fn log(&self) -> Vec<Cmd> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

impl Executor for ScriptedExecutor {
    fn run(&self, cmd: &Cmd) -> Result<Output, ExecError> {
        if let Ok(mut log) = self.log.lock() {
            log.push(cmd.clone());
        }
        self.rules
            .iter()
            .find(|(program, args, _)| {
                *program == cmd.program && args.as_ref().is_none_or(|a| *a == cmd.args)
            })
            .map(|(_, _, out)| out.clone())
            .ok_or_else(|| ExecError::Unscripted(cmd.to_string()))
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn cancel_token_kills_running_command() {
        let cancel = CancelToken::new();
        let trigger = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            trigger.cancel();
        });
        let err = SystemExecutor
            .run_cancelable(&Cmd::probe("sleep", ["10"]), &cancel)
            .unwrap_err();
        assert!(matches!(err, ExecError::Cancelled), "{err:?}");
    }

    #[test]
    fn cancel_token_kills_streaming_command() {
        let cancel = CancelToken::new();
        let trigger = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            trigger.cancel();
        });
        let err = SystemExecutor
            .stream_cancelable(&Cmd::probe("sleep", ["10"]), &cancel, &mut |r| {
                let mut buf = Vec::new();
                r.read_to_end(&mut buf)?;
                Ok(())
            })
            .unwrap_err();
        assert!(matches!(err, ExecError::Cancelled), "{err:?}");
    }
}
