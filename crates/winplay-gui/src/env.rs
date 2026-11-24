//! Ambiente compartilhado: executor e host reais, caminhos e hashes.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};
use winplay_core::Env;
use winplay_core::exec::{RealHost, SystemExecutor};
use winplay_core::state::StateStore;

/// `'static` para poder ir para as tarefas de background.
pub static EXEC: SystemExecutor = SystemExecutor;
pub static HOST: RealHost = RealHost;

pub fn env() -> Env<'static> {
    Env {
        exec: &EXEC,
        host: &HOST,
    }
}

pub fn store() -> StateStore {
    StateStore::new(StateStore::default_dir())
}

static CONFIG_PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn set_config_path(path: PathBuf) {
    let _ = CONFIG_PATH.set(path);
}

pub fn config_path() -> PathBuf {
    CONFIG_PATH
        .get()
        .cloned()
        .unwrap_or_else(winplay_core::config::default_config_path)
}

/// SHA-256 em hexadecimal, o mesmo que o CLI grava no estado (`config_hash`).
pub fn hash_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Hash do arquivo, ou `None` se ele não existe ou não pode ser lido.
pub fn file_hash(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| hash_bytes(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_known_vector() {
        assert_eq!(
            hash_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
