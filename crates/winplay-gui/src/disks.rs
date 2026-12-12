//! Lista de discos para o assistente: `lsblk` mais os links de `/dev/disk/by-id`.

use std::path::{Path, PathBuf};

use winplay_core::disk::lsblk::{self, Listing};
use winplay_core::exec::Executor;
use winplay_proto::ByteSize;

pub const BY_ID_DIR: &str = "/dev/disk/by-id";
pub const BY_PARTUUID_DIR: &str = "/dev/disk/by-partuuid";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionEntry {
    pub partuuid: String,
    pub by_partuuid: String,
    pub device: String,
    pub size: ByteSize,
    pub fstype: Option<String>,
    pub label: Option<String>,
    pub mounted: bool,
}

impl PartitionEntry {
    pub fn summary(&self) -> String {
        let mut parts = vec![self.device.clone(), self.size.human()];
        match &self.fstype {
            Some(fs) => parts.push(fs.clone()),
            None => parts.push("vazia".into()),
        }
        if let Some(label) = &self.label
            && !label.is_empty()
        {
            parts.push(label.clone());
        }
        if self.mounted {
            parts.push("montada".into());
        }
        parts.join(" · ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskEntry {
    /// `/dev/disk/by-id/...`, o que vai para o `winplay.yaml`.
    pub by_id: String,
    pub device: String,
    pub model: Option<String>,
    pub size: ByteSize,
    pub transport: Option<String>,
    pub removable: bool,
    /// Alguma partição (ou o próprio disco) está montada ou é swap.
    pub mounted: bool,
    /// Verdadeiro quando o disco tem uso crítico do sistema Linux (`/`, `/boot`, `/home`, swap, LVM, LUKS, RAID).
    pub system_in_use: bool,
    pub mounts: Vec<String>,
    pub partitions: usize,
    pub partition_list: Vec<PartitionEntry>,
}

/// Remove sufixos de partição e o que não identifica o disco inteiro.
fn is_disk_link(name: &str) -> bool {
    if name.starts_with("wwn-") {
        return false;
    }
    match name.rsplit_once("-part") {
        Some((_, n)) => n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()),
        None => true,
    }
}

/// Entre vários links do mesmo disco, prefere o que tem modelo e serial no nome.
fn link_rank(name: &str) -> (u8, usize) {
    let generic = name.contains("eui.") || name.contains("uuid.") || name.starts_with("lvm-");
    (u8::from(generic), name.len())
}

/// `links`: (nome do link em by-id, dispositivo para onde ele aponta, já resolvido).
pub fn build_disks(listing: &Listing, links: &[(String, PathBuf)]) -> Vec<DiskEntry> {
    let mut out = Vec::new();
    for disk in listing.blockdevices.iter().filter(|d| d.kind == "disk") {
        let best = links
            .iter()
            .filter(|(name, target)| is_disk_link(name) && target == Path::new(&disk.path))
            .min_by_key(|(name, _)| link_rank(name));
        // Sem link estável o winplay não consegue referenciar o disco (spec, seção 12).
        let Some((name, _)) = best else { continue };
        let mut mounts: Vec<String> = Vec::new();
        for dev in disk.subtree() {
            mounts.extend(dev.mounts().into_iter().map(str::to_string));
        }
        let partition_list: Vec<PartitionEntry> = disk
            .partitions()
            .filter_map(|p| {
                let partuuid = p.partuuid.clone()?;
                Some(PartitionEntry {
                    by_partuuid: format!("{BY_PARTUUID_DIR}/{partuuid}"),
                    partuuid,
                    device: p.path.clone(),
                    size: ByteSize(p.size),
                    fstype: p.fstype.clone(),
                    label: p.label.clone(),
                    mounted: p.is_mounted(),
                })
            })
            .collect();
        let uses = winplay_proto::usage::in_use(disk, listing);
        let system_in_use = !uses.is_empty() && !winplay_proto::usage::can_unmount_all(&uses);
        out.push(DiskEntry {
            by_id: format!("{BY_ID_DIR}/{name}"),
            device: disk.path.clone(),
            model: disk.model.clone(),
            size: ByteSize(disk.size),
            transport: disk.tran.clone(),
            removable: disk.rm,
            mounted: !mounts.is_empty(),
            system_in_use,
            mounts,
            partitions: disk.partitions().count(),
            partition_list,
        });
    }
    out.sort_by(|a, b| a.device.cmp(&b.device));
    out
}

pub fn load_disks(exec: &dyn Executor) -> Result<Vec<DiskEntry>, String> {
    let json = exec
        .run_ok(&lsblk::command())
        .map_err(|e| format!("lsblk: {e}"))?;
    let listing = Listing::parse(&json).map_err(|e| format!("lsblk: {e}"))?;
    let mut links = Vec::new();
    if let Ok(entries) = std::fs::read_dir(BY_ID_DIR) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Ok(target) = std::fs::canonicalize(entry.path()) {
                links.push((name, target));
            }
        }
    }
    Ok(build_disks(&listing, &links))
}

impl DiskEntry {
    /// Texto de uma linha da lista: modelo, tamanho, transporte e estado.
    pub fn summary(&self) -> String {
        let mut parts = vec![
            self.model.clone().unwrap_or_else(|| "?".into()),
            self.size.human(),
        ];
        if let Some(t) = &self.transport {
            parts.push(t.clone());
        }
        parts.push(self.device.clone());
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"blockdevices":[
      {"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","size":"1000204886016","model":"Samsung SSD 980","tran":"nvme","rm":false,
       "children":[
         {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","size":"314572800","mountpoints":["/boot"]},
         {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","size":"999000000000","mountpoints":["/"]}]},
      {"name":"nvme1n1","path":"/dev/nvme1n1","type":"disk","size":"2000398934016","model":"WD BLACK","tran":"nvme","rm":false,
       "children":[{"name":"nvme1n1p1","path":"/dev/nvme1n1p1","type":"part","size":"2000000000000","mountpoints":[null]}]},
      {"name":"zram0","path":"/dev/zram0","type":"disk","size":"1000","mountpoints":["[SWAP]"]},
      {"name":"sda","path":"/dev/sda","type":"disk","size":"16000000000","model":"Flash","tran":"usb","rm":true}
    ]}"#;

    fn links() -> Vec<(String, PathBuf)> {
        let l = |n: &str, t: &str| (n.to_string(), PathBuf::from(t));
        vec![
            l("nvme-Samsung_SSD_980_S1", "/dev/nvme0n1"),
            l("nvme-eui.0025", "/dev/nvme0n1"),
            l("nvme-Samsung_SSD_980_S1-part1", "/dev/nvme0n1p1"),
            l("nvme-WD_BLACK_S2", "/dev/nvme1n1"),
            l("nvme-WD_BLACK_S2-part1", "/dev/nvme1n1p1"),
            l("wwn-0x5000", "/dev/sda"),
            l("usb-Generic_Flash-0:0", "/dev/sda"),
        ]
    }

    #[test]
    fn disk_links_skip_partitions_and_wwn() {
        assert!(is_disk_link("nvme-X_S1"));
        assert!(is_disk_link("usb-Generic_Flash-0:0"));
        assert!(!is_disk_link("nvme-X_S1-part2"));
        assert!(!is_disk_link("wwn-0x5000"));
    }

    #[test]
    fn builds_disks_with_mount_state() {
        let listing = Listing::parse(JSON).expect("json de teste");
        let disks = build_disks(&listing, &links());
        let devices: Vec<_> = disks.iter().map(|d| d.device.as_str()).collect();
        assert_eq!(devices, ["/dev/nvme0n1", "/dev/nvme1n1", "/dev/sda"]);

        let linux = &disks[0];
        assert_eq!(linux.by_id, "/dev/disk/by-id/nvme-Samsung_SSD_980_S1");
        assert!(linux.mounted);
        assert_eq!(linux.mounts, ["/boot", "/"]);
        assert_eq!(linux.partitions, 2);

        let second = &disks[1];
        assert!(!second.mounted);
        assert_eq!(second.model.as_deref(), Some("WD BLACK"));
        assert_eq!(second.size, ByteSize(2_000_398_934_016));

        let usb = &disks[2];
        assert!(usb.removable);
        assert_eq!(usb.by_id, "/dev/disk/by-id/usb-Generic_Flash-0:0");
        assert!(usb.summary().contains("usb"));
    }

    #[test]
    fn disks_without_stable_link_are_hidden() {
        let listing = Listing::parse(JSON).expect("json de teste");
        let disks = build_disks(&listing, &[]);
        assert!(disks.is_empty());
    }
}
