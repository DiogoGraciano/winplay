//! Execução de comandos e acesso a arquivos (spec, seção 12).
//!
//! Os tipos de comando e a trait [`Executor`] moram no `winplay-proto`, porque o
//! helper privilegiado também os usa. Aqui fica a trait [`Host`], só do core.

mod host;

pub mod fake;

pub use host::{Host, RealHost};
pub use winplay_proto::exec::{
    CancelToken, Cmd, DryRunExecutor, Effect, ExecError, Executor, Output, SystemExecutor,
};
