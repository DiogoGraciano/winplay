//! Fase 3: prepara a WPSETUP a partir da ISO (spec, seções 6, 7.1 e 7.2).
//!
//! 1. extrai da ISO só `efi/`, `boot/`, `sources/boot.wim` e a imagem, com o 7z;
//! 2. copia `efi/` e `boot/` para a raiz da WPSETUP;
//! 3. exporta só a edição escolhida e divide em pedaços de 3800 MB (limite do FAT32);
//! 4. grava o payload no índice 1 do `boot.wim` e o marca como bootável;
//! 5. calcula os SHA-256 do que foi gravado.
//!
//! O diretório de trabalho (cache) é apagado no fim, inclusive o payload, que tem a
//! senha.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::iso::{ImageKind, extract_command};
use crate::exec::{CancelToken, Cmd, ExecError, Executor};

/// Tamanho de cada pedaço do `install.swm`, abaixo do limite de 4 GiB do FAT32.
pub const SPLIT_MB: u32 = 3800;

pub struct PrepareInput<'a> {
    pub iso: &'a Path,
    /// Caminho da imagem dentro da ISO (`sources/install.wim`).
    pub install_path: &'a str,
    pub kind: ImageKind,
    pub index: u32,
    /// Raiz da WPSETUP montada.
    pub setup_root: &'a Path,
    /// Diretório de trabalho; é apagado no fim.
    pub work_dir: &'a Path,
    /// Payload renderizado: `startnet.cmd` e a pasta `winplay/`.
    pub payload_dir: &'a Path,
}

#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
    #[error("a extração da ISO não trouxe {0}")]
    Missing(String),
}

fn io_ctx(context: impl Into<String>) -> impl FnOnce(io::Error) -> PrepareError {
    let context = context.into();
    move |source| PrepareError::Io { context, source }
}

/// Os comandos externos da fase 3, na ordem, sem rodar nada. Para o `--dry-run`.
pub fn commands(input: &PrepareInput<'_>) -> Vec<Cmd> {
    let extracted = input.work_dir.join("iso");
    let exported = input.work_dir.join("install-1.wim");
    let boot_wim = input.setup_root.join("sources/boot.wim");
    let mut export = Cmd::mutate("wimlib-imagex", ["export"])
        .arg(extracted.join(input.install_path).to_string_lossy())
        .arg(input.index.to_string())
        .arg(exported.to_string_lossy());
    if input.kind == ImageKind::Esd {
        // ESD usa LZMS sólido; o DISM do WinPE aplica melhor um WIM em LZX.
        export = export.arg("--compress=LZX");
    }
    vec![
        extract_command(input.iso, &extracted, input.install_path),
        export,
        Cmd::mutate("wimlib-imagex", ["split"])
            .arg(exported.to_string_lossy())
            .arg(
                input
                    .setup_root
                    .join("sources/install.swm")
                    .to_string_lossy(),
            )
            .arg(SPLIT_MB.to_string()),
        Cmd::mutate("wimlib-imagex", ["update"])
            .arg(boot_wim.to_string_lossy())
            .arg("1")
            .with_stdin(update_script(input.payload_dir)),
        Cmd::mutate("wimlib-imagex", ["info"])
            .arg(boot_wim.to_string_lossy())
            .arg("1")
            .arg("--boot"),
    ]
}

/// Comandos do `wimlib-imagex update` para o índice 1 do boot.wim.
pub fn update_script(payload: &Path) -> String {
    let q = |p: PathBuf| format!("\"{}\"", p.display());
    format!(
        "add {} /Windows/System32/startnet.cmd\nadd {} /winplay\n",
        q(payload.join("startnet.cmd")),
        q(payload.join("winplay"))
    )
}

pub fn prepare(
    exec: &dyn Executor,
    input: &PrepareInput<'_>,
    progress: &dyn Fn(&str),
) -> Result<BTreeMap<String, String>, PrepareError> {
    prepare_cancelable(exec, input, &CancelToken::new(), progress)
}

/// Igual a [`prepare`], mas interrompe comandos longos e limpa o cache se `cancel` for acionado.
pub fn prepare_cancelable(
    exec: &dyn Executor,
    input: &PrepareInput<'_>,
    cancel: &CancelToken,
    progress: &dyn Fn(&str),
) -> Result<BTreeMap<String, String>, PrepareError> {
    let result = run(exec, input, cancel, progress);
    // O trabalho tem a imagem (GBs) e o payload com a senha: some de qualquer jeito.
    let _ = fs::remove_dir_all(input.work_dir);
    result
}

fn check_cancel(cancel: &CancelToken) -> Result<(), PrepareError> {
    if cancel.is_cancelled() {
        Err(PrepareError::Exec(ExecError::Cancelled))
    } else {
        Ok(())
    }
}

fn run(
    exec: &dyn Executor,
    input: &PrepareInput<'_>,
    cancel: &CancelToken,
    progress: &dyn Fn(&str),
) -> Result<BTreeMap<String, String>, PrepareError> {
    check_cancel(cancel)?;
    let [extract, export, split, update, mark_boot] = <[Cmd; 5]>::try_from(commands(input))
        .map_err(|_| PrepareError::Missing("lista de comandos".into()))?;
    let extracted = input.work_dir.join("iso");
    fs::create_dir_all(&extracted).map_err(io_ctx(format!("criando {}", extracted.display())))?;

    progress("extraindo os arquivos de boot e a imagem da ISO");
    exec.run_ok_cancelable(&extract, cancel)?;
    for needed in ["efi", "boot", "sources/boot.wim", input.install_path] {
        if !extracted.join(needed).exists() {
            return Err(PrepareError::Missing(needed.into()));
        }
    }

    progress("copiando os arquivos de boot para a WPSETUP");
    for dir in ["efi", "boot"] {
        copy_tree(&extracted.join(dir), &input.setup_root.join(dir), cancel)?;
    }
    let sources = input.setup_root.join("sources");
    fs::create_dir_all(&sources).map_err(io_ctx(format!("criando {}", sources.display())))?;
    fs::create_dir_all(input.setup_root.join("winplay/logs"))
        .map_err(io_ctx("criando winplay/logs na WPSETUP"))?;

    progress(&format!("exportando a edição (índice {})", input.index));
    exec.run_ok_cancelable(&export, cancel)?;
    progress("dividindo a imagem em pedaços de 3800 MB");
    exec.run_ok_cancelable(&split, cancel)?;

    check_cancel(cancel)?;
    progress("gravando o payload no boot.wim (WinPE)");
    let boot_wim = sources.join("boot.wim");
    fs::copy(extracted.join("sources/boot.wim"), &boot_wim)
        .map_err(io_ctx(format!("copiando para {}", boot_wim.display())))?;
    exec.run_ok_cancelable(&update, cancel)?;
    exec.run_ok_cancelable(&mark_boot, cancel)?;

    progress("calculando os checksums");
    checksums_cancelable(input.setup_root, cancel)
}

fn copy_tree(from: &Path, to: &Path, cancel: &CancelToken) -> Result<(), PrepareError> {
    check_cancel(cancel)?;
    fs::create_dir_all(to).map_err(io_ctx(format!("criando {}", to.display())))?;
    for entry in fs::read_dir(from).map_err(io_ctx(format!("lendo {}", from.display())))? {
        check_cancel(cancel)?;
        let entry = entry.map_err(io_ctx(format!("lendo {}", from.display())))?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(io_ctx(format!("lendo {}", src.display())))?;
        if kind.is_dir() {
            copy_tree(&src, &dst, cancel)?;
        } else if kind.is_file() {
            fs::copy(&src, &dst).map_err(io_ctx(format!("copiando {}", src.display())))?;
        }
    }
    Ok(())
}

/// SHA-256 dos arquivos que o WinPE usa: boot.wim, os pedaços da imagem e o loader.
pub fn checksums(setup_root: &Path) -> Result<BTreeMap<String, String>, PrepareError> {
    checksums_cancelable(setup_root, &CancelToken::new())
}

fn checksums_cancelable(
    setup_root: &Path,
    cancel: &CancelToken,
) -> Result<BTreeMap<String, String>, PrepareError> {
    let mut files = vec![
        PathBuf::from("sources/boot.wim"),
        PathBuf::from("efi/boot/bootx64.efi"),
    ];
    let sources = setup_root.join("sources");
    let mut swm: Vec<PathBuf> = fs::read_dir(&sources)
        .map_err(io_ctx(format!("lendo {}", sources.display())))?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("install") && n.ends_with(".swm"))
        .map(|n| PathBuf::from("sources").join(n))
        .collect();
    if swm.is_empty() {
        return Err(PrepareError::Missing("sources/install.swm".into()));
    }
    swm.sort();
    files.extend(swm);
    let mut out = BTreeMap::new();
    for rel in files {
        check_cancel(cancel)?;
        let path = setup_root.join(&rel);
        if !path.exists() {
            return Err(PrepareError::Missing(rel.display().to_string()));
        }
        out.insert(
            rel.display().to_string(),
            sha256_file_cancelable(&path, cancel)?,
        );
    }
    Ok(out)
}

pub fn sha256_file(path: &Path) -> Result<String, PrepareError> {
    sha256_file_cancelable(path, &CancelToken::new())
}

fn sha256_file_cancelable(path: &Path, cancel: &CancelToken) -> Result<String, PrepareError> {
    let mut file = fs::File::open(path).map_err(io_ctx(format!("abrindo {}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        check_cancel(cancel)?;
        let n = file
            .read(&mut buf)
            .map_err(io_ctx(format!("lendo {}", path.display())))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Confere de novo os checksums gravados (ex.: antes de armar o boot).
pub fn verify(
    setup_root: &Path,
    expected: &BTreeMap<String, String>,
) -> Result<Vec<String>, PrepareError> {
    let mut bad = Vec::new();
    for (rel, sha) in expected {
        let path = setup_root.join(rel);
        if !path.exists() || sha256_file(&path)? != *sha {
            bad.push(rel.clone());
        }
    }
    Ok(bad)
}
