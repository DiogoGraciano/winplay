//! Detecção de disco em uso (spec, seção 4, regra 2, e seção 12, regra 4).

use serde::Serialize;

use crate::lsblk::{BlockDevice, Listing};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InUse {
    pub device: String,
    pub reason: String,
    /// Ponto de montagem, quando o uso é apenas um sistema de arquivos montado.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mountpoint: Option<String>,
}

/// Pontos de montagem críticos do sistema operacional Linux que nunca podem ser
/// desmontados automaticamente para `disco-inteiro`.
pub fn is_system_mount(mount: &str) -> bool {
    if mount == "/" || mount == "[SWAP]" {
        return true;
    }
    const CRITICAL: &[&str] = &[
        "/boot",
        "/efi",
        "/home",
        "/usr",
        "/var",
        "/etc",
        "/opt",
        "/srv",
        "/root",
        "/nix",
        "/snap",
        "/sys",
        "/proc",
        "/dev",
        "/run/systemd",
    ];
    CRITICAL
        .iter()
        .any(|prefix| mount == *prefix || mount.starts_with(&format!("{prefix}/")))
}

impl InUse {
    /// Verdadeiro apenas quando o uso é uma montagem comum de dados (ex.: `/mnt/...`,
    /// `/media/...`), fora de pontos críticos do Linux e sem LVM/LUKS/RAID/swap.
    pub fn is_safely_unmountable(&self) -> bool {
        self.mountpoint
            .as_deref()
            .is_some_and(|m| !is_system_mount(m))
    }
}

/// Verdadeiro quando o disco está em uso **apenas** por montagens de dados não críticas
/// que podem ser desmontadas se o usuário pedir explicitamente (`--unmount-disk`).
pub fn can_unmount_all(uses: &[InUse]) -> bool {
    !uses.is_empty() && uses.iter().all(InUse::is_safely_unmountable)
}

/// Motivos pelos quais o dispositivo, ou algo dentro dele, está em uso.
pub fn in_use(device: &BlockDevice, listing: &Listing) -> Vec<InUse> {
    let mut out = Vec::new();
    for dev in device.subtree() {
        let mut push = |reason: String, mountpoint: Option<String>| {
            out.push(InUse {
                device: dev.path.clone(),
                reason,
                mountpoint,
            })
        };
        for mount in dev.mounts() {
            if mount == "[SWAP]" {
                push("swap ativo".into(), None);
            } else {
                push(format!("montado em {mount}"), Some(mount.to_string()));
            }
        }
        match dev.fstype.as_deref() {
            Some("LVM2_member") => push("PV de LVM".into(), None),
            Some("crypto_LUKS") => push("contêiner LUKS".into(), None),
            Some("linux_raid_member" | "isw_raid_member" | "ddf_raid_member") => {
                push("membro de RAID".into(), None)
            }
            Some("btrfs") if !dev.is_mounted() => {
                // Um btrfs de vários dispositivos aparece montado só num deles.
                let mounted_elsewhere = dev.uuid.as_deref().is_some_and(|uuid| {
                    listing
                        .all()
                        .iter()
                        .any(|o| o.uuid.as_deref() == Some(uuid) && o.is_mounted())
                });
                if mounted_elsewhere {
                    push("dispositivo de um btrfs montado".into(), None);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_every_kind_of_use() {
        let json = r#"{"blockdevices":[
          {"name":"a","path":"/dev/a","type":"disk","size":1,"children":[
            {"name":"a1","path":"/dev/a1","type":"part","size":1,"mountpoints":["[SWAP]"]},
            {"name":"a2","path":"/dev/a2","type":"part","size":1,"fstype":"crypto_LUKS"},
            {"name":"a3","path":"/dev/a3","type":"part","size":1,"fstype":"btrfs","uuid":"U"}
          ]},
          {"name":"b","path":"/dev/b","type":"disk","size":1,"fstype":"btrfs","uuid":"U","mountpoints":["/"]},
          {"name":"c","path":"/dev/c","type":"disk","size":1,"children":[
            {"name":"c1","path":"/dev/c1","type":"part","size":1,"fstype":"btrfs","mountpoints":["/mnt/Dados-SSD2"]}
          ]}
        ]}"#;
        let listing = Listing::parse(json).unwrap();
        let a_uses = in_use(&listing.blockdevices[0], &listing);
        let reasons: Vec<_> = a_uses.iter().map(|u| u.reason.as_str()).collect();
        assert_eq!(
            reasons,
            [
                "swap ativo",
                "contêiner LUKS",
                "dispositivo de um btrfs montado"
            ]
        );
        assert!(!can_unmount_all(&a_uses));
        assert!(!can_unmount_all(&in_use(
            &listing.blockdevices[1],
            &listing
        )));
        let c_uses = in_use(&listing.blockdevices[2], &listing);
        assert!(can_unmount_all(&c_uses));
        assert!(is_system_mount("/"));
        assert!(is_system_mount("/boot"));
        assert!(is_system_mount("/home"));
        assert!(is_system_mount("/var/log"));
        assert!(!is_system_mount("/mnt/Dados-SSD2"));
        assert!(!is_system_mount("/run/media/diogo/SSD"));
    }
}
