//! Leitura da ISO do Windows sem root (spec, seção 6, fase 3).
//!
//! O `install.wim` costuma passar de 4 GB e só existe na parte UDF da ISO, então a
//! ISO é montada em modo leitura via udisks, e o `wimlib-imagex info` lê os índices.

use std::path::{Path, PathBuf};

use serde::Serialize;
use winplay_proto::ByteSize;

use crate::Env;
use crate::disk::lsblk::Listing;
use crate::exec::{Cmd, ExecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageKind {
    Wim,
    /// Compressão sólida LZMS; precisa ser convertida para WIM (lenta).
    Esd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WimImage {
    pub index: u32,
    pub name: String,
    pub architecture: Option<String>,
    pub languages: Vec<String>,
    pub default_language: Option<String>,
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IsoInfo {
    /// Caminho dentro da ISO (`sources/install.wim`).
    pub install_path: String,
    pub kind: ImageKind,
    pub install_size: ByteSize,
    /// `EFI/`, `boot/` e `sources/boot.wim`: o que a WPSETUP recebe além da imagem.
    pub boot_files_size: ByteSize,
    pub images: Vec<WimImage>,
}

#[derive(Debug, thiserror::Error)]
pub enum IsoError {
    #[error("a ISO {0} não existe")]
    Missing(PathBuf),
    #[error(
        "a ISO não tem sources/install.wim nem sources/install.esd; é uma ISO oficial do Windows?"
    )]
    NoInstallImage,
    #[error("a ISO não tem sources/boot.wim")]
    NoBootWim,
    #[error("o udisks não devolveu o dispositivo de loop: {0}")]
    LoopSetup(String),
    #[error("não foi possível montar a ISO via udisks")]
    NotMounted,
    #[error("falha ao ler a ISO: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error("o wimlib-imagex não listou nenhuma imagem")]
    NoImages,
}

pub trait IsoInspector {
    fn inspect(&self, iso: &Path) -> Result<IsoInfo, IsoError>;
}

/// Monta a ISO em modo leitura com o `udisksctl` (sem root) e lê com o `wimlib-imagex`.
pub struct UdisksIso<'a> {
    pub env: Env<'a>,
}

const UDISKS_FLAGS: &str = "--no-user-interaction";

impl IsoInspector for UdisksIso<'_> {
    fn inspect(&self, iso: &Path) -> Result<IsoInfo, IsoError> {
        let Env { exec, host } = self.env;
        if !host.try_exists(iso)? {
            return Err(IsoError::Missing(iso.to_path_buf()));
        }
        let iso_arg = iso.to_string_lossy().into_owned();
        let out = exec.run_ok(&Cmd::probe(
            "udisksctl",
            [
                "loop-setup",
                "--read-only",
                UDISKS_FLAGS,
                "--file",
                &iso_arg,
            ],
        ))?;
        let loop_dev =
            parse_loop_device(&out).ok_or(IsoError::LoopSetup(out.trim().to_string()))?;
        let guard = LoopGuard {
            env: self.env,
            device: loop_dev.clone(),
        };
        let mountpoint = guard.mount()?;
        read_iso(self.env, &mountpoint)
        // `guard` desmonta e remove o loop aqui, mesmo em caso de erro.
    }
}

struct LoopGuard<'a> {
    env: Env<'a>,
    device: String,
}

impl LoopGuard<'_> {
    fn mountpoint(&self) -> Option<PathBuf> {
        let mut cmd = crate::disk::lsblk::command();
        cmd.args.push(self.device.clone());
        let out = self.env.exec.run_ok(&cmd).ok()?;
        let listing = Listing::parse(&out).ok()?;
        listing
            .all()
            .iter()
            .find_map(|d| d.mounts().first().map(PathBuf::from))
    }

    fn mount(&self) -> Result<PathBuf, IsoError> {
        // O ambiente gráfico pode já ter montado o loop sozinho.
        let _ = self.env.exec.run(&Cmd::probe("udevadm", ["settle"]));
        if let Some(mp) = self.mountpoint() {
            return Ok(mp);
        }
        self.env.exec.run_ok(&Cmd::probe(
            "udisksctl",
            ["mount", UDISKS_FLAGS, "--block-device", &self.device],
        ))?;
        self.mountpoint().ok_or(IsoError::NotMounted)
    }
}

impl Drop for LoopGuard<'_> {
    fn drop(&mut self) {
        let exec = self.env.exec;
        let _ = exec.run(&Cmd::probe(
            "udisksctl",
            ["unmount", UDISKS_FLAGS, "--block-device", &self.device],
        ));
        let _ = exec.run(&Cmd::probe(
            "udisksctl",
            ["loop-delete", UDISKS_FLAGS, "--block-device", &self.device],
        ));
    }
}

/// Lê a árvore da ISO já montada.
pub fn read_iso(env: Env<'_>, root: &Path) -> Result<IsoInfo, IsoError> {
    let host = env.host;
    let (install_path, kind) = [
        ("sources/install.wim", ImageKind::Wim),
        ("sources/install.esd", ImageKind::Esd),
    ]
    .into_iter()
    .find(|(p, _)| host.try_exists(&root.join(p)).unwrap_or(false))
    .ok_or(IsoError::NoInstallImage)?;
    let install = root.join(install_path);
    let boot_wim = root.join("sources/boot.wim");
    if !host.try_exists(&boot_wim)? {
        return Err(IsoError::NoBootWim);
    }
    let mut boot_files = host.file_len(&boot_wim)?;
    for dir in ["efi", "boot"] {
        if host.try_exists(&root.join(dir))? {
            boot_files += host.dir_size(&root.join(dir))?;
        }
    }
    let install_arg = install.to_string_lossy().into_owned();
    let out = env
        .exec
        .run_ok(&Cmd::probe("wimlib-imagex", ["info", &install_arg]))?;
    let images = parse_wiminfo(&out);
    if images.is_empty() {
        return Err(IsoError::NoImages);
    }
    Ok(IsoInfo {
        install_path: install_path.to_string(),
        kind,
        install_size: ByteSize(host.file_len(&install)?),
        boot_files_size: ByteSize(boot_files),
        images,
    })
}

/// `Mapped file X as /dev/loop0.` → `/dev/loop0`. Procura o caminho, não o texto.
pub fn parse_loop_device(out: &str) -> Option<String> {
    out.split_whitespace()
        .map(|w| w.trim_end_matches(['.', ',']))
        .find(|w| {
            w.strip_prefix("/dev/loop")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(str::to_string)
}

/// Lê a saída do `wimlib-imagex info`, que não é traduzida.
pub fn parse_wiminfo(out: &str) -> Vec<WimImage> {
    let mut images = Vec::new();
    let mut current: Option<WimImage> = None;
    for line in out.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if key == "Index" {
            if let Some(img) = current.take() {
                images.push(img);
            }
            if let Ok(index) = value.parse() {
                current = Some(WimImage {
                    index,
                    name: String::new(),
                    architecture: None,
                    languages: Vec::new(),
                    default_language: None,
                    total_bytes: None,
                });
            }
            continue;
        }
        let Some(img) = current.as_mut() else {
            continue;
        };
        match key {
            "Name" => img.name = value.to_string(),
            "Architecture" => img.architecture = Some(value.to_string()),
            "Languages" => img.languages = value.split_whitespace().map(str::to_string).collect(),
            "Default Language" => img.default_language = Some(value.to_string()),
            "Total Bytes" => {
                img.total_bytes = value.split_whitespace().next().and_then(|v| v.parse().ok())
            }
            _ => {}
        }
    }
    images.extend(current);
    for img in &mut images {
        if img.languages.is_empty()
            && let Some(lang) = &img.default_language
        {
            img.languages.push(lang.clone());
        }
    }
    images
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const WIMINFO: &str = "WIM Information:
----------------
Path:           /run/media/u/CCCOMA/sources/install.wim
Image Count:    2
Compression:    LZX
Boot Index:     0
Size:           5823451234 bytes

Available Images:
-----------------
Index:                  1
Name:                   Windows 11 Home
Description:            Windows 11 Home
Total Bytes:            18972136422
Architecture:           x86_64
Edition ID:             Core
Languages:              pt-BR
Default Language:       pt-BR

Index:                  2
Name:                   Windows 11 Pro
Total Bytes:            19100000000
Architecture:           x86_64
Default Language:       pt-BR
";

    #[test]
    fn parses_wiminfo() {
        let images = parse_wiminfo(WIMINFO);
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].name, "Windows 11 Home");
        assert_eq!(images[0].languages, ["pt-BR"]);
        assert_eq!(images[1].index, 2);
        assert_eq!(
            images[1].languages,
            ["pt-BR"],
            "cai para o Default Language"
        );
        assert_eq!(images[1].total_bytes, Some(19_100_000_000));
    }

    #[test]
    fn parses_loop_device() {
        assert_eq!(
            parse_loop_device("Mapped file /home/u/w.iso as /dev/loop12.\n").as_deref(),
            Some("/dev/loop12")
        );
        assert_eq!(
            parse_loop_device("Arquivo mapeado como /dev/loop3."),
            Some("/dev/loop3".into())
        );
        assert_eq!(parse_loop_device("erro"), None);
    }
}
