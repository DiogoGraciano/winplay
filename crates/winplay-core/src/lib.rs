//! Núcleo do winplay. Não depende de GPUI nem de clap, e é síncrono (spec, seção 2).
//!
//! Tudo que toca o sistema passa por [`exec::Executor`] (comandos externos) e
//! [`exec::Host`] (arquivos), para que os testes e o `--dry-run` usem implementações
//! que só registram.

pub mod boot;
pub mod config;
pub mod disk;
pub mod doctor;
pub mod exec;
pub mod helper;
pub mod install;
pub mod issue;
pub mod plan;
pub mod render;
pub mod session;
pub mod stage;
pub mod state;
pub mod steam;

pub use issue::{Issue, Severity};

/// O que o core usa para enxergar o sistema.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub exec: &'a dyn exec::Executor,
    pub host: &'a dyn exec::Host,
}
