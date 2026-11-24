//! Detecção de disco em uso (spec, seção 4, regra 2, e seção 12, regra 4).

use serde::Serialize;

use crate::lsblk::{BlockDevice, Listing};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InUse {
    pub device: String,
    pub reason: String,
}

/// Motivos pelos quais o dispositivo, ou algo dentro dele, está em uso.
pub fn in_use(device: &BlockDevice, listing: &Listing) -> Vec<InUse> {
    let mut out = Vec::new();
    for dev in device.subtree() {
        let mut push = |reason: String| {
            out.push(InUse {
                device: dev.path.clone(),
                reason,
            })
        };
        for mount in dev.mounts() {
            if mount == "[SWAP]" {
                push("swap ativo".into());
            } else {
                push(format!("montado em {mount}"));
            }
        }
        match dev.fstype.as_deref() {
            Some("LVM2_member") => push("PV de LVM".into()),
            Some("crypto_LUKS") => push("contêiner LUKS".into()),
            Some("linux_raid_member" | "isw_raid_member" | "ddf_raid_member") => {
                push("membro de RAID".into())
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
                    push("dispositivo de um btrfs montado".into());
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
          {"name":"b","path":"/dev/b","type":"disk","size":1,"fstype":"btrfs","uuid":"U","mountpoints":["/"]}
        ]}"#;
        let listing = Listing::parse(json).unwrap();
        let reasons: Vec<_> = in_use(&listing.blockdevices[0], &listing)
            .into_iter()
            .map(|u| u.reason)
            .collect();
        assert_eq!(
            reasons,
            [
                "swap ativo",
                "contêiner LUKS",
                "dispositivo de um btrfs montado"
            ]
        );
    }
}
