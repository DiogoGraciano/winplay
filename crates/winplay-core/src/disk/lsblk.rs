//! Saída do `lsblk --json` (spec, seção 13: o planner é testado com fixtures dela).

use serde::{Deserialize, Deserializer, Serialize};

use crate::exec::Cmd;

pub const COLUMNS: &str = "NAME,PATH,TYPE,SIZE,START,LOG-SEC,MODEL,SERIAL,TRAN,RM,RO,PTTYPE,PTUUID,PARTTYPE,PARTUUID,PARTLABEL,PARTN,FSTYPE,LABEL,UUID,FSAVAIL,MOUNTPOINTS";

/// Lista todos os dispositivos de bloco, em árvore, com tamanhos em bytes.
pub fn command() -> Cmd {
    Cmd::probe(
        "lsblk",
        ["--json", "--bytes", "--tree", "--output", COLUMNS],
    )
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Listing {
    pub blockdevices: Vec<BlockDevice>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BlockDevice {
    pub name: String,
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(deserialize_with = "num")]
    pub size: u64,
    /// Em setores de 512 bytes, como no sysfs, qualquer que seja o tamanho do setor lógico.
    #[serde(default, deserialize_with = "opt_num")]
    pub start: Option<u64>,
    #[serde(rename = "log-sec", default, deserialize_with = "opt_num")]
    pub log_sec: Option<u64>,
    #[serde(default, deserialize_with = "opt_trim")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "opt_trim")]
    pub serial: Option<String>,
    #[serde(default)]
    pub tran: Option<String>,
    #[serde(default, deserialize_with = "flag")]
    pub rm: bool,
    #[serde(default, deserialize_with = "flag")]
    pub ro: bool,
    #[serde(default)]
    pub pttype: Option<String>,
    #[serde(default)]
    pub ptuuid: Option<String>,
    #[serde(default)]
    pub parttype: Option<String>,
    #[serde(default)]
    pub partuuid: Option<String>,
    #[serde(default)]
    pub partlabel: Option<String>,
    #[serde(default, deserialize_with = "opt_num")]
    pub partn: Option<u64>,
    #[serde(default)]
    pub fstype: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default, deserialize_with = "opt_num")]
    pub fsavail: Option<u64>,
    #[serde(default)]
    pub mountpoints: Vec<Option<String>>,
    #[serde(default)]
    pub children: Vec<BlockDevice>,
}

impl Listing {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Todos os dispositivos, em profundidade.
    pub fn all(&self) -> Vec<&BlockDevice> {
        self.blockdevices
            .iter()
            .flat_map(BlockDevice::subtree)
            .collect()
    }

    pub fn find_path(&self, path: &str) -> Option<&BlockDevice> {
        self.all().into_iter().find(|d| d.path == path)
    }

    pub fn find_partuuid(&self, partuuid: &str) -> Option<&BlockDevice> {
        self.all().into_iter().find(|d| {
            d.partuuid
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(partuuid))
        })
    }

    /// Disco que contém o dispositivo.
    pub fn parent_disk(&self, path: &str) -> Option<&BlockDevice> {
        self.blockdevices
            .iter()
            .find(|disk| disk.subtree().iter().any(|d| d.path == path))
    }
}

impl BlockDevice {
    /// O próprio dispositivo e todos os descendentes.
    pub fn subtree(&self) -> Vec<&BlockDevice> {
        let mut out = vec![self];
        for child in &self.children {
            out.extend(child.subtree());
        }
        out
    }

    /// Partições diretas (filhos do tipo `part`).
    pub fn partitions(&self) -> impl Iterator<Item = &BlockDevice> {
        self.children.iter().filter(|c| c.kind == "part")
    }

    pub fn mounts(&self) -> Vec<&str> {
        self.mountpoints
            .iter()
            .flatten()
            .map(String::as_str)
            .collect()
    }

    pub fn is_mounted(&self) -> bool {
        !self.mounts().is_empty()
    }

    pub fn logical_sector_size(&self) -> u64 {
        self.log_sec.unwrap_or(512)
    }

    /// Início em bytes.
    pub fn start_bytes(&self) -> Option<u64> {
        self.start.map(|s| s * 512)
    }

    pub fn is_type(&self, guid: &str) -> bool {
        self.parttype
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case(guid))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NumOrStr {
    N(u64),
    S(String),
}

fn num<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    match NumOrStr::deserialize(d)? {
        NumOrStr::N(n) => Ok(n),
        NumOrStr::S(s) => s.trim().parse().map_err(serde::de::Error::custom),
    }
}

fn opt_num<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    match Option::<NumOrStr>::deserialize(d)? {
        None => Ok(None),
        Some(NumOrStr::N(n)) => Ok(Some(n)),
        Some(NumOrStr::S(s)) if s.trim().is_empty() => Ok(None),
        Some(NumOrStr::S(s)) => s.trim().parse().map(Some).map_err(serde::de::Error::custom),
    }
}

/// Versões antigas do `lsblk` escrevem `"0"`/`"1"` em vez de `false`/`true`.
fn flag<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flag {
        B(bool),
        N(u64),
        S(String),
    }
    Ok(match Option::<Flag>::deserialize(d)? {
        None => false,
        Some(Flag::B(b)) => b,
        Some(Flag::N(n)) => n != 0,
        Some(Flag::S(s)) => matches!(s.trim(), "1" | "true"),
    })
}

fn opt_trim<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_old_and_new_formats() {
        let json = r#"{"blockdevices":[{"name":"sda","path":"/dev/sda","type":"disk","size":"1000","rm":"1","ro":false,
            "model":"  Disk  ","mountpoints":[null],"children":[{"name":"sda1","path":"/dev/sda1","type":"part","size":500,
            "start":2048,"partn":1,"mountpoints":["/mnt"]}]}]}"#;
        let listing = Listing::parse(json).unwrap();
        let disk = &listing.blockdevices[0];
        assert_eq!(disk.size, 1000);
        assert!(disk.rm);
        assert_eq!(disk.model.as_deref(), Some("Disk"));
        assert!(!disk.is_mounted());
        let part = listing.find_path("/dev/sda1").unwrap();
        assert_eq!(part.start_bytes(), Some(2048 * 512));
        assert_eq!(part.mounts(), ["/mnt"]);
        assert_eq!(listing.parent_disk("/dev/sda1").unwrap().name, "sda");
    }
}
