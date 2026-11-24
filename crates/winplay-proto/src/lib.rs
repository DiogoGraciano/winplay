//! Tipos compartilhados entre o `winplay-core` e os helpers privilegiados.
//!
//! Este crate é pequeno de propósito: os helpers que rodam como root dependem só
//! dele (spec, seções 2 e 11), então tudo aqui precisa ser fácil de auditar.

pub mod efi;
pub mod exec;
pub mod helper;
pub mod layout;
pub mod lsblk;
pub mod marker;
pub mod partition;
pub mod paths;
pub mod phase2;
pub mod size;
pub mod usage;

pub use marker::{MARKER_FILE, Marker};
pub use partition::{FsKind, GptType, Role};
pub use size::ByteSize;
