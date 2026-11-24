//! Tipos compartilhados entre o `winplay-core` e os helpers privilegiados.
//!
//! Este crate é pequeno de propósito: os helpers que rodam como root dependem só
//! dele (spec, seções 2 e 11), então tudo aqui precisa ser fácil de auditar.

pub mod marker;
pub mod partition;
pub mod paths;
pub mod size;

pub use marker::{MARKER_FILE, Marker};
pub use partition::{FsKind, GptType, Role};
pub use size::ByteSize;
