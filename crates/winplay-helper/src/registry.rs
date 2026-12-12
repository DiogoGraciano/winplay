//! Registro de root das instalações, em `/var/lib/winplay` (spec, seção 11).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use uuid::Uuid;
use winplay_proto::helper::Registry;

use crate::{IoContext, Result, refuse};

pub struct RegistryStore {
    dir: PathBuf,
}

/// Lock exclusivo, solto quando sai de escopo.
pub struct Lock {
    _file: File,
}

impl RegistryStore {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Diretório de dados da instalação (ex.: backup do fallback da ESP).
    pub fn data_dir(&self, id: Uuid) -> PathBuf {
        self.dir.join(id.to_string())
    }

    pub fn lock(&self) -> Result<Lock> {
        let path = self.dir.join("lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .ctx(|| format!("abrindo {}", path.display()))?;
        match rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Lock { _file: file }),
            Err(_) => {
                refuse("outro winplay-helper está rodando; tente de novo quando ele terminar")
            }
        }
    }

    pub fn exists(&self, id: Uuid) -> bool {
        self.path(id).exists()
    }

    pub fn load(&self, id: Uuid) -> Result<Registry> {
        let path = self.path(id);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return refuse(format!(
                    "não há registro da instalação {id}; o helper só mexe em partições que ele mesmo criou"
                ));
            }
            Err(e) => return Err(e).ctx(|| format!("lendo {}", path.display())),
        };
        let reg: Registry = serde_json::from_str(&text).map_err(|e| {
            crate::HelperError::Refused(format!("registro {} corrompido: {e}", path.display()))
        })?;
        if reg.install_id != id {
            return refuse(format!(
                "o registro {} é de outra instalação",
                path.display()
            ));
        }
        Ok(reg)
    }

    /// Grava de forma atômica (arquivo temporário + rename), com permissão 0600.
    pub fn save(&self, reg: &Registry) -> Result<()> {
        let path = self.path(reg.install_id);
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(reg).unwrap_or_default();
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .ctx(|| format!("gravando {}", tmp.display()))?;
        f.write_all(json.as_bytes())
            .and_then(|()| f.sync_all())
            .ctx(|| format!("gravando {}", tmp.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
            .ctx(|| "permissões do registro".into())?;
        fs::rename(&tmp, &path).ctx(|| format!("gravando {}", path.display()))
    }

    pub fn forget(&self, id: Uuid) -> Result<()> {
        let reg = self.load(id)?;
        if reg.partitions.iter().any(|p| p.created) {
            return refuse(
                "o registro ainda tem partições criadas pelo winplay; rode o uninstall até o fim antes",
            );
        }
        let _ = fs::remove_dir_all(self.data_dir(id));
        fs::remove_file(self.path(id)).ctx(|| "apagando o registro".into())
    }
}
