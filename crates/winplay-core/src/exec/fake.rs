//! Implementações de [`Executor`] e [`Host`] para testes e para o modo de registro.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::{Cmd, ExecError, Executor, Host, Output};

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

/// Sistema de arquivos em memória. Diretórios existem quando há arquivos dentro deles.
#[derive(Default)]
pub struct FakeHost {
    files: BTreeMap<PathBuf, Vec<u8>>,
    sizes: BTreeMap<PathBuf, u64>,
    links: BTreeMap<PathBuf, PathBuf>,
    denied: BTreeSet<PathBuf>,
    bins: BTreeSet<String>,
}

impl FakeHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn file(mut self, path: impl Into<PathBuf>, content: impl Into<Vec<u8>>) -> Self {
        self.files.insert(path.into(), content.into());
        self
    }

    /// Arquivo grande, só com o tamanho (ex.: `install.wim`).
    pub fn sized_file(mut self, path: impl Into<PathBuf>, len: u64) -> Self {
        self.sizes.insert(path.into(), len);
        self
    }

    pub fn link(mut self, from: impl Into<PathBuf>, to: impl Into<PathBuf>) -> Self {
        self.links.insert(from.into(), to.into());
        self
    }

    /// Qualquer acesso a este caminho, ou abaixo dele, falha com permissão negada.
    pub fn deny(mut self, path: impl Into<PathBuf>) -> Self {
        self.denied.insert(path.into());
        self
    }

    pub fn bin(mut self, name: &str) -> Self {
        self.bins.insert(name.to_string());
        self
    }

    pub fn bins<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        self.bins.extend(names.into_iter().map(str::to_string));
        self
    }

    fn check(&self, path: &Path) -> io::Result<()> {
        if self.denied.iter().any(|d| path.starts_with(d)) {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        } else {
            Ok(())
        }
    }

    fn all_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.keys().chain(self.sizes.keys())
    }
}

impl Host for FakeHost {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.check(path)?;
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn try_exists(&self, path: &Path) -> io::Result<bool> {
        self.check(path)?;
        Ok(self.links.contains_key(path) || self.all_paths().any(|p| p.starts_with(path)))
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        self.check(path)?;
        let names: BTreeSet<String> = self
            .all_paths()
            .filter_map(|p| p.strip_prefix(path).ok())
            .filter_map(|rest| rest.components().next())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .collect();
        if names.is_empty() {
            Err(io::Error::from(io::ErrorKind::NotFound))
        } else {
            Ok(names.into_iter().collect())
        }
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.check(path)?;
        if let Some(target) = self.links.get(path) {
            return Ok(target.clone());
        }
        if self.try_exists(path)? {
            Ok(path.to_path_buf())
        } else {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }

    fn file_len(&self, path: &Path) -> io::Result<u64> {
        self.check(path)?;
        self.sizes
            .get(path)
            .copied()
            .or_else(|| self.files.get(path).map(|c| c.len() as u64))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn dir_size(&self, path: &Path) -> io::Result<u64> {
        self.check(path)?;
        if !self.try_exists(path)? {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let sized: u64 = self
            .sizes
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(_, n)| n)
            .sum();
        let files: u64 = self
            .files
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(_, c)| c.len() as u64)
            .sum();
        Ok(sized + files)
    }

    fn which(&self, program: &str) -> Option<PathBuf> {
        self.bins
            .contains(program)
            .then(|| PathBuf::from("/usr/bin").join(program))
    }
}
