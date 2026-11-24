//! Leitura de arquivos e do sysfs, atrás de uma trait para os testes.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub trait Host: Send + Sync {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        String::from_utf8(self.read(path)?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// `Ok(false)` quando não existe; `Err` quando não dá para saber (ex.: permissão).
    fn try_exists(&self, path: &Path) -> io::Result<bool>;

    /// Nomes das entradas de um diretório, em ordem alfabética.
    fn read_dir(&self, path: &Path) -> io::Result<Vec<String>>;

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;

    fn file_len(&self, path: &Path) -> io::Result<u64>;

    /// Soma do tamanho dos arquivos de uma árvore, sem seguir links simbólicos.
    fn dir_size(&self, path: &Path) -> io::Result<u64>;

    /// Procura um executável no `PATH` e também em `/usr/sbin` e `/sbin`, onde
    /// ferramentas como o `sgdisk` ficam em algumas distros.
    fn which(&self, program: &str) -> Option<PathBuf>;
}

pub struct RealHost;

impl Host for RealHost {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn try_exists(&self, path: &Path) -> io::Result<bool> {
        path.try_exists()
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        let mut names = fs::read_dir(path)?
            .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        fs::canonicalize(path)
    }

    fn file_len(&self, path: &Path) -> io::Result<u64> {
        Ok(fs::metadata(path)?.len())
    }

    fn dir_size(&self, path: &Path) -> io::Result<u64> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() {
            return Ok(if meta.is_file() { meta.len() } else { 0 });
        }
        let mut total = 0;
        for entry in fs::read_dir(path)? {
            total += self.dir_size(&entry?.path())?;
        }
        Ok(total)
    }

    fn which(&self, program: &str) -> Option<PathBuf> {
        let path_var = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path_var)
            .chain(["/usr/sbin", "/sbin", "/usr/bin", "/bin"].map(PathBuf::from))
            .map(|dir| dir.join(program))
            .find(|candidate| {
                fs::metadata(candidate)
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
    }
}
