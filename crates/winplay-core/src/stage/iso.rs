//! Leitura da ISO do Windows sem root e sem montar nada (spec, seção 6, fase 3).
//!
//! O `install.wim` costuma passar de 4 GB e só existe na parte UDF da ISO. O 7z lê
//! UDF sem privilégio. Para o `plan`, o cabeçalho e o XML do WIM são lidos direto
//! do fluxo do `7z e -so`, sem gravar nada em disco; a extração de verdade fica
//! para a fase 3 (ver [`extract_command`]).

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use winplay_proto::ByteSize;

use crate::Env;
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
    /// `efi/`, `boot/` e `sources/boot.wim`: o que a WPSETUP recebe além da imagem.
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
    #[error("{0} não é um arquivo WIM válido")]
    NotWim(String),
    #[error("falha ao ler a ISO: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error("o WIM não lista nenhuma imagem")]
    NoImages,
}

pub trait IsoInspector {
    fn inspect(&self, iso: &Path) -> Result<IsoInfo, IsoError>;
}

/// Lê a ISO com o `7z`.
pub struct SevenZipIso<'a> {
    pub env: Env<'a>,
}

/// Entrada da listagem `7z l -slt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

pub fn list_command(iso: &Path) -> Cmd {
    Cmd::probe("7z", ["l", "-slt", "-ba"]).arg(iso.to_string_lossy())
}

/// Extrai da ISO só o que a WPSETUP precisa (fase 3).
pub fn extract_command(iso: &Path, out_dir: &Path, install_path: &str) -> Cmd {
    Cmd::mutate("7z", ["x", "-y", "-bd"])
        .arg(format!("-o{}", out_dir.display()))
        .arg(iso.to_string_lossy())
        .arg("efi")
        .arg("boot")
        .arg("sources/boot.wim")
        .arg(install_path)
}

impl IsoInspector for SevenZipIso<'_> {
    fn inspect(&self, iso: &Path) -> Result<IsoInfo, IsoError> {
        let Env { exec, host } = self.env;
        if !host.try_exists(iso)? {
            return Err(IsoError::Missing(iso.to_path_buf()));
        }
        let entries = parse_listing(&exec.run_ok(&list_command(iso))?);
        let find = |p: &str| {
            entries
                .iter()
                .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(p))
        };
        let (install, kind) = [
            ("sources/install.wim", ImageKind::Wim),
            ("sources/install.esd", ImageKind::Esd),
        ]
        .into_iter()
        .find_map(|(p, k)| find(p).map(|e| (e, k)))
        .ok_or(IsoError::NoInstallImage)?;
        let boot_wim = find("sources/boot.wim").ok_or(IsoError::NoBootWim)?;
        let boot_dirs: u64 = entries
            .iter()
            .filter(|e| !e.is_dir)
            .filter(|e| {
                let p = e.path.to_ascii_lowercase();
                p.starts_with("efi/") || p.starts_with("boot/")
            })
            .map(|e| e.size)
            .sum();

        let stream = Cmd::probe("7z", ["e", "-so", "-bd"])
            .arg(iso.to_string_lossy())
            .arg(install.path.clone());
        let mut xml = None;
        exec.stream(&stream, &mut |r| {
            xml = Some(read_wim_xml(r)?);
            Ok(())
        })?;
        let xml = xml.ok_or_else(|| IsoError::NotWim(install.path.clone()))?;
        let images = parse_wim_xml(&xml);
        if images.is_empty() {
            return Err(IsoError::NoImages);
        }
        Ok(IsoInfo {
            install_path: install.path.clone(),
            kind,
            install_size: ByteSize(install.size),
            boot_files_size: ByteSize(boot_wim.size + boot_dirs),
            images,
        })
    }
}

/// Lê os blocos `Path = ...` da saída do `7z l -slt -ba`.
pub fn parse_listing(out: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut current: Option<Entry> = None;
    for line in out.lines() {
        let Some((key, value)) = line.split_once(" = ") else {
            continue;
        };
        match key.trim() {
            "Path" => {
                entries.extend(current.take());
                current = Some(Entry {
                    path: value.trim().replace('\\', "/"),
                    is_dir: false,
                    size: 0,
                });
            }
            "Folder" => {
                if let Some(e) = current.as_mut() {
                    e.is_dir = value.trim() == "+";
                }
            }
            "Size" => {
                if let Some(e) = current.as_mut() {
                    e.size = value.trim().parse().unwrap_or(0);
                }
            }
            _ => {}
        }
    }
    entries.extend(current);
    entries
}

const WIM_MAGIC: &[u8; 8] = b"MSWIM\0\0\0";
const WIM_HEADER_SIZE: usize = 208;
/// `rhXmlData` no cabeçalho: tamanho (7 bytes) + flags (1 byte), depois o offset.
const XML_RESHDR: usize = 72;
/// O XML do install.wim tem poucas centenas de KB; isto é só uma trava.
const XML_MAX: u64 = 64 * 1024 * 1024;

/// Lê o cabeçalho do WIM e o XML de metadados (UTF-16LE, sem compressão).
pub fn read_wim_xml(r: &mut dyn Read) -> io::Result<String> {
    let mut header = [0u8; WIM_HEADER_SIZE];
    r.read_exact(&mut header)?;
    if &header[..8] != WIM_MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "não é um WIM"));
    }
    let word = |at: usize| {
        let mut b = [0u8; 8];
        b.copy_from_slice(&header[at..at + 8]);
        u64::from_le_bytes(b)
    };
    let size = word(XML_RESHDR) & 0x00FF_FFFF_FFFF_FFFF;
    let offset = word(XML_RESHDR + 8);
    if size == 0 || size > XML_MAX || offset < WIM_HEADER_SIZE as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "XML do WIM inválido",
        ));
    }
    let skip = offset - WIM_HEADER_SIZE as u64;
    let skipped = io::copy(&mut r.take(skip), &mut io::sink())?;
    if skipped != skip {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let mut raw = vec![0u8; size as usize];
    r.read_exact(&mut raw)?;
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let text = String::from_utf16_lossy(&units);
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

#[allow(clippy::unwrap_used)] // expressões fixas, cobertas pelos testes
static RE_IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<IMAGE INDEX="(\d+)"[^>]*>(.*?)</IMAGE>"#).unwrap());
#[allow(clippy::unwrap_used)]
static RE_LANGUAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<LANGUAGE>([^<]*)</LANGUAGE>").unwrap());

fn tag<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = body.find(&open)? + open.len();
    let end = body[start..].find(&format!("</{name}>"))? + start;
    Some(body[start..end].trim())
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Lê as imagens do XML de metadados do WIM.
pub fn parse_wim_xml(xml: &str) -> Vec<WimImage> {
    RE_IMAGE
        .captures_iter(xml)
        .filter_map(|c| {
            let index = c[1].parse().ok()?;
            let body = &c[2];
            let architecture = tag(body, "ARCH").map(|a| {
                match a {
                    "0" => "x86",
                    "5" => "arm",
                    "9" => "x86_64",
                    "12" => "arm64",
                    other => other,
                }
                .to_string()
            });
            let default_language = tag(body, "DEFAULT").map(str::to_string);
            let mut languages: Vec<String> = RE_LANGUAGE
                .captures_iter(body)
                .map(|l| l[1].trim().to_string())
                .collect();
            if languages.is_empty() {
                languages.extend(default_language.clone());
            }
            Some(WimImage {
                index,
                name: tag(body, "NAME").map(unescape).unwrap_or_default(),
                architecture,
                languages,
                default_language,
                total_bytes: tag(body, "TOTALBYTES").and_then(|t| t.parse().ok()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<WIM><TOTALBYTES>7826284843</TOTALBYTES><IMAGE INDEX="1"><DIRCOUNT>1</DIRCOUNT><TOTALBYTES>18972136422</TOTALBYTES><WINDOWS><ARCH>9</ARCH><LANGUAGES><LANGUAGE>pt-BR</LANGUAGE><DEFAULT>pt-BR</DEFAULT></LANGUAGES></WINDOWS><NAME>Windows 11 Home</NAME></IMAGE><IMAGE INDEX="2"><TOTALBYTES>1</TOTALBYTES><WINDOWS><ARCH>9</ARCH><LANGUAGES><DEFAULT>pt-BR</DEFAULT></LANGUAGES></WINDOWS><NAME>Windows 11 Pro &amp; N</NAME></IMAGE></WIM>"#;

    pub fn fake_wim(xml: &str) -> Vec<u8> {
        let mut xml_bytes = vec![0xFF, 0xFE];
        for unit in xml.encode_utf16() {
            xml_bytes.extend(unit.to_le_bytes());
        }
        let offset = (WIM_HEADER_SIZE + 1000) as u64;
        let mut wim = vec![0u8; WIM_HEADER_SIZE];
        wim[..8].copy_from_slice(WIM_MAGIC);
        wim[XML_RESHDR..XML_RESHDR + 8].copy_from_slice(&(xml_bytes.len() as u64).to_le_bytes());
        wim[XML_RESHDR + 8..XML_RESHDR + 16].copy_from_slice(&offset.to_le_bytes());
        wim.extend(vec![0xAAu8; 1000]);
        wim.extend(xml_bytes);
        wim.extend(vec![0u8; 50]);
        wim
    }

    #[test]
    fn reads_xml_from_header() {
        let wim = fake_wim(XML);
        assert_eq!(read_wim_xml(&mut wim.as_slice()).unwrap(), XML);
        assert!(read_wim_xml(&mut &b"nope"[..]).is_err());
        let mut bad = wim.clone();
        bad[0] = b'X';
        assert!(read_wim_xml(&mut bad.as_slice()).is_err());
    }

    #[test]
    fn parses_images() {
        let images = parse_wim_xml(XML);
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].name, "Windows 11 Home");
        assert_eq!(images[0].architecture.as_deref(), Some("x86_64"));
        assert_eq!(images[0].languages, ["pt-BR"]);
        assert_eq!(images[0].total_bytes, Some(18_972_136_422));
        assert_eq!(images[1].name, "Windows 11 Pro & N");
        assert_eq!(images[1].languages, ["pt-BR"], "cai para o DEFAULT");
    }

    #[test]
    fn parses_listing() {
        let out = "Path = boot\nFolder = +\nSize = \n\nPath = sources\\boot.wim\nFolder = -\nSize = 622568965\n";
        let entries = parse_listing(out);
        assert_eq!(
            entries,
            [
                Entry {
                    path: "boot".into(),
                    is_dir: true,
                    size: 0
                },
                Entry {
                    path: "sources/boot.wim".into(),
                    is_dir: false,
                    size: 622_568_965
                },
            ]
        );
    }
}
