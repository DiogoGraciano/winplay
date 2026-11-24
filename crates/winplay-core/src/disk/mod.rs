//! Discos: leitura do `lsblk`, espaço livre, uso e layout das partições.
//!
//! `lsblk`, `layout` e `commands` moram no `winplay-proto`, porque o helper confere a
//! tabela e gera os mesmos comandos antes de escrever.

pub use winplay_proto::layout;
pub use winplay_proto::lsblk;
pub use winplay_proto::phase2 as commands;

pub use winplay_proto::usage;
