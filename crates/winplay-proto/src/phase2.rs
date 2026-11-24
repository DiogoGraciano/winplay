//! Comandos da fase 2 (particionar e formatar), gerados a partir do layout.
//!
//! Na v1 quem executa é o `winplay-helper` (subcomando `partition`); o core só os
//! monta para o `plan` mostrar e para os testes conferirem (spec, seções 6 e 11).

use crate::exec::Cmd;
use crate::layout::Extent;
use crate::{FsKind, Role, paths};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Partição que o winplay vai criar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPartition {
    pub number: u64,
    pub role: Role,
    pub extent: Extent,
    pub first_sector: u64,
    pub last_sector: u64,
    pub partuuid: Uuid,
}

/// Partição existente que vira a GAMEWIN (`particao-existente`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReusedPartition {
    pub number: u64,
    pub partuuid: Uuid,
    pub device: String,
    pub size: u64,
    pub current_fstype: Option<String>,
    /// Apagar a assinatura atual antes de formatar (`--wipe`).
    pub wipe: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskLayout {
    /// `disco-inteiro`: cria uma tabela GPT nova.
    pub new_table: bool,
    pub reused_target: Option<ReusedPartition>,
    pub new_partitions: Vec<NewPartition>,
}

impl DiskLayout {
    pub fn partition(&self, role: Role) -> Option<&NewPartition> {
        self.new_partitions.iter().find(|p| p.role == role)
    }

    /// PARTUUID da partição com esse papel, nova ou reaproveitada.
    pub fn partuuid(&self, role: Role) -> Option<Uuid> {
        match (role, &self.reused_target) {
            (Role::Target, Some(r)) => Some(r.partuuid),
            _ => self.partition(role).map(|p| p.partuuid),
        }
    }
}

pub fn phase2(disk_by_id: &str, layout: &DiskLayout) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    if layout.new_table {
        cmds.push(Cmd::mutate("sgdisk", ["--zap-all", disk_by_id]));
    }

    // Uma única chamada ao sgdisk: as alterações são gravadas juntas no fim.
    let mut sgdisk: Vec<String> = Vec::new();
    if layout.new_table {
        sgdisk.push("--clear".into());
    }
    for p in &layout.new_partitions {
        let n = p.number;
        sgdisk.push(format!("--new={n}:{}:{}", p.first_sector, p.last_sector));
        sgdisk.push(format!("--typecode={n}:{}", p.role.gpt_type().code));
        sgdisk.push(format!("--partition-guid={n}:{}", p.partuuid));
        sgdisk.push(format!("--change-name={n}:{}", p.role.label()));
    }
    if let Some(r) = &layout.reused_target {
        sgdisk.push(format!(
            "--typecode={}:{}",
            r.number,
            Role::Target.gpt_type().code
        ));
        sgdisk.push(format!(
            "--change-name={}:{}",
            r.number,
            Role::Target.label()
        ));
    }
    sgdisk.push(disk_by_id.into());
    cmds.push(Cmd::mutate("sgdisk", sgdisk));

    // O kernel não relê a tabela de um disco em uso; o partx usa BLKPG (spec, seção 6).
    if layout.new_table {
        cmds.push(Cmd::mutate("partx", ["--delete", disk_by_id]));
        cmds.push(Cmd::mutate("partx", ["--add", disk_by_id]));
    } else {
        for p in &layout.new_partitions {
            cmds.push(Cmd::mutate(
                "partx",
                [
                    "--add".to_string(),
                    "--nr".into(),
                    p.number.to_string(),
                    disk_by_id.into(),
                ],
            ));
        }
    }
    cmds.push(Cmd::mutate("udevadm", ["settle"]));

    if let Some(r) = &layout.reused_target {
        let dev = paths::partuuid_path(&r.partuuid);
        if r.wipe {
            cmds.push(Cmd::mutate("wipefs", ["--all".to_string(), dev.clone()]));
        }
        cmds.push(mkfs(Role::Target, &dev));
    }
    for p in &layout.new_partitions {
        if p.role.fs() != FsKind::None {
            cmds.push(mkfs(p.role, &paths::partuuid_path(&p.partuuid)));
        }
    }
    cmds
}

fn mkfs(role: Role, dev: &str) -> Cmd {
    match role.fs() {
        FsKind::Ntfs => Cmd::mutate("mkfs.ntfs", ["--quick", "--label", role.label(), dev]),
        FsKind::Fat32 => Cmd::mutate("mkfs.fat", ["-F", "32", "-n", role.label(), dev]),
        FsKind::None => Cmd::mutate("true", Vec::<String>::new()),
    }
}
