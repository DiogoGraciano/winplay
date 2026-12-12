//! Particionamento (fase 2) e remoção de partições registradas.
//!
//! O helper não confia no plano que recebe: relê o disco, confere que nada mudou
//! (spec, seção 12, regra 3) e que cada partição nova cai em espaço livre, e só
//! então roda os mesmos comandos que o `plan` mostrou.

use std::fs;
use std::io::Write;
use std::path::Path;

use uuid::Uuid;
use winplay_proto::exec::Cmd;
use winplay_proto::helper::{
    DiskRecord, EspRecord, PartitionCheck, PartitionRequest, PartitionResult, RegisteredPartition,
    Registry,
};
use winplay_proto::layout::{self, ALIGN, Extent};
use winplay_proto::lsblk::{BlockDevice, Listing};
use winplay_proto::partition::{ESP_TYPE, MSR_TYPE};
use winplay_proto::phase2::{self, DiskLayout};
use winplay_proto::{MARKER_FILE, Marker, Role, paths, usage};

use crate::mount::{self, listing, locate, mount_device, umount_path};
use crate::{Ctx, IoContext, RegistryStore, Result, refuse};

pub(crate) fn partition(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    req: &PartitionRequest,
) -> Result<PartitionResult> {
    if store.exists(req.install_id) {
        return refuse(format!(
            "a instalação {} já foi particionada",
            req.install_id
        ));
    }
    if !(ctx.allow_loop_devices && paths::is_loop_path(&req.disk.by_id)) {
        paths::check_disk_path(&req.disk.by_id)
            .map_err(|e| crate::HelperError::Refused(e.to_string()))?;
    }
    let listing = listing(ctx)?;
    let device = (ctx.resolve)(Path::new(&req.disk.by_id))
        .ctx(|| format!("{} não existe", req.disk.by_id))?;
    let Some(disk) = listing.find_path(&device.to_string_lossy()) else {
        return refuse(format!("{} não aparece no lsblk", device.display()));
    };
    verify_disk(disk, req)?;
    let unmount_mounts = verify_layout(ctx, disk, &listing, &req.layout, req.unmount_disk)?;

    // A ESP existente é conferida antes de qualquer escrita.
    let existing_esp = match req.existing_esp {
        Some(partuuid) => Some(inspect_existing_esp(ctx, disk, &listing, partuuid, req)?),
        None => None,
    };

    let existing_games = match req.existing_games {
        Some(partuuid) => Some(inspect_existing_games(&listing, partuuid)?),
        None => None,
    };

    let mut partitions: Vec<RegisteredPartition> = req
        .layout
        .new_partitions
        .iter()
        .map(|p| RegisteredPartition {
            role: p.role,
            partuuid: p.partuuid,
            number: p.number,
            created: true,
            other_disk: None,
        })
        .collect();
    if let Some(g) = &existing_games {
        partitions.push(g.clone());
    }
    if let Some(r) = &req.layout.reused_target {
        partitions.push(RegisteredPartition {
            role: Role::Target,
            partuuid: r.partuuid,
            number: r.number,
            created: true,
            other_disk: None,
        });
    }
    let esp = match (req.layout.partition(Role::Esp), &existing_esp) {
        (Some(p), _) => Some(EspRecord {
            partuuid: p.partuuid,
            existing: false,
            microsoft_dir_created: true,
            fallback_sha256: None,
            fallback_backed_up: false,
        }),
        (None, Some(e)) => Some(e.record.clone()),
        (None, None) => None,
    };
    let reg = Registry {
        install_id: req.install_id,
        disk: DiskRecord {
            by_id: req.disk.by_id.clone(),
            model: disk.model.clone(),
            serial: disk.serial.clone(),
        },
        partitions,
        esp,
        setup_entry: None,
        saved_boot_order: None,
    };
    // Se o usuário pediu explicitamente para desmontar partições de dados em `disco-inteiro`,
    // desmonta primeiro (do caminho mais fundo para o mais raso) e reconfere antes de mexer no disco.
    if !unmount_mounts.is_empty() {
        let mut mounts = unmount_mounts;
        mounts.sort_by_key(|m| std::cmp::Reverse(m.len()));
        mounts.dedup();
        for mp in &mounts {
            ctx.exec
                .run_ok(&Cmd::mutate("umount", [mp.as_str()]))
                .map_err(|e| {
                    crate::HelperError::Refused(format!(
                        "não foi possível desmontar {mp} antes de formatar o disco inteiro ({e}); feche o que estiver usando essa partição"
                    ))
                })?;
        }
        let after = mount::listing(ctx)?;
        if let Some(d) = after.find_path(&device.to_string_lossy()) {
            let still = usage::in_use(d, &after);
            if let Some(u) = still.first() {
                return refuse(format!(
                    "o disco continuou em uso após desmontar ({}: {}); disco-inteiro recusado",
                    u.device, u.reason
                ));
            }
        }
    }

    // Gravado antes dos comandos: se algo falhar no meio, o uninstall sabe o que limpar.
    store.save(&reg)?;

    for cmd in phase2::phase2(&req.disk.by_id, &req.layout) {
        if cmd.program == "partx" {
            // Num disco livre, o próprio sgdisk faz o kernel reler a tabela, e o
            // partx --add falha porque a partição já existe. Num disco em uso, o
            // partx é o que registra. Em qualquer caso, a espera pelo
            // /dev/disk/by-partuuid logo abaixo confere que cada partição existe.
            let _ = ctx.exec.run(&cmd);
            continue;
        }
        ctx.exec.run_ok(&cmd)?;
        if cmd.program == "udevadm" {
            // Antes de formatar: toda partição nova precisa estar no kernel.
            for p in &req.layout.new_partitions {
                wait_for(ctx, &p.partuuid)?;
            }
        }
    }

    for p in reg
        .partitions
        .iter()
        .filter(|p| p.role.has_marker() && p.created)
    {
        wait_for(ctx, &p.partuuid)?;
        let target = mount::mountpoint(ctx, req.install_id, p.role);
        let device = paths::partuuid_path(&p.partuuid);
        mount_device(ctx, &device, p.role, &target, None, false)?;
        let written = write_marker(&target, req.install_id, p.role, p.partuuid, true);
        umount_path(ctx, &target)?;
        written?;
    }
    if let Some(e) = existing_esp {
        e.write_marker(ctx, req.install_id)?;
    }
    if let Some(g) = existing_games {
        let target = mount::mountpoint(ctx, req.install_id, Role::Games);
        let device = paths::partuuid_path(&g.partuuid);
        mount_device(ctx, &device, Role::Games, &target, None, false)?;
        let written = write_marker(&target, req.install_id, Role::Games, g.partuuid, false);
        umount_path(ctx, &target)?;
        written?;
    }
    Ok(PartitionResult {
        created: reg.partitions.clone(),
    })
}

fn verify_disk(disk: &BlockDevice, req: &PartitionRequest) -> Result<()> {
    if !matches!(disk.kind.as_str(), "disk" | "loop") {
        return refuse(format!("{} não é um disco inteiro", disk.path));
    }
    let expected = &req.disk;
    let mut found: Vec<PartitionCheck> = disk
        .partitions()
        .map(|p| PartitionCheck {
            number: p.partn.unwrap_or(0),
            partuuid: p.partuuid.clone(),
            start: p.start,
            size: p.size,
        })
        .collect();
    let mut wanted = expected.partitions.clone();
    found.sort_by_key(|p| p.number);
    wanted.sort_by_key(|p| p.number);
    let same = disk.model == expected.model
        && disk.serial == expected.serial
        && disk.size == expected.size
        && disk.ptuuid == expected.ptuuid
        && found == wanted;
    if !same {
        return refuse(format!(
            "o disco {} mudou desde o plano (modelo, serial, tamanho ou tabela de partições); rode o `winplay plan` de novo",
            expected.by_id
        ));
    }
    Ok(())
}

fn verify_layout(
    ctx: &Ctx<'_>,
    disk: &BlockDevice,
    listing: &Listing,
    layout: &DiskLayout,
    unmount_disk: bool,
) -> Result<Vec<String>> {
    let lss = disk.logical_sector_size();
    let used: Vec<Extent> = disk
        .partitions()
        .filter_map(|p| {
            p.start_bytes().map(|s| Extent {
                start: s,
                end: s + p.size,
            })
        })
        .collect();
    let mut unmount_mounts = Vec::new();
    let free = if layout.new_table {
        let in_use = usage::in_use(disk, listing);
        if !in_use.is_empty() {
            if unmount_disk && usage::can_unmount_all(&in_use) {
                unmount_mounts = in_use.into_iter().filter_map(|u| u.mountpoint).collect();
            } else if let Some(u) = in_use.first() {
                return refuse(format!(
                    "o disco está em uso ({}: {}); disco-inteiro recusado",
                    u.device, u.reason
                ));
            }
        }
        vec![layout::usable(disk.size, lss)]
    } else {
        if disk.pttype.as_deref() != Some("gpt") {
            return refuse("o disco não usa GPT");
        }
        layout::free_extents(disk.size, lss, &used)
    };
    let taken: Vec<u64> = if layout.new_table {
        Vec::new()
    } else {
        disk.partitions().filter_map(|p| p.partn).collect()
    };
    for (i, p) in layout.new_partitions.iter().enumerate() {
        let inside = free
            .iter()
            .any(|f| p.extent.start >= f.start && p.extent.end <= f.end);
        let aligned =
            p.extent.start % ALIGN == 0 && p.extent.len() % ALIGN == 0 && !p.extent.is_empty();
        let sectors_ok = p.extent.sectors(lss) == (p.first_sector, p.last_sector);
        let overlaps = layout.new_partitions[..i]
            .iter()
            .any(|q| p.extent.start < q.extent.end && q.extent.start < p.extent.end);
        let number_free = !taken.contains(&p.number) && (1..=128).contains(&p.number);
        if !(inside && aligned && sectors_ok && !overlaps && number_free) {
            return refuse(format!(
                "a partição nova #{} ({}) não cabe no espaço livre atual do disco",
                p.number,
                p.role.label()
            ));
        }
    }
    if let Some(r) = &layout.reused_target {
        let Some(part) = disk.partitions().find(|p| p.partn == Some(r.number)) else {
            return refuse(format!("a partição #{} não existe", r.number));
        };
        if part.partuuid.as_deref() != Some(r.partuuid.to_string().as_str()) || part.size != r.size
        {
            return refuse(format!("a partição #{} mudou desde o plano", r.number));
        }
        if let Some(u) = usage::in_use(part, listing).first() {
            return refuse(format!("{} está em uso ({})", part.path, u.reason));
        }
        if part.is_type(ESP_TYPE.guid) || part.is_type(MSR_TYPE.guid) {
            return refuse(format!("{} é uma ESP ou MSR", part.path));
        }
        if !r.wipe {
            if part.fstype.is_some() {
                return refuse(format!(
                    "{} tem um sistema de arquivos; sem `--wipe` o winplay não formata",
                    part.path
                ));
            }
            // Conferência direta no dispositivo (spec, seções 11 e 12.5): o lsblk lê do udev.
            let sigs = ctx
                .exec
                .run_ok(&Cmd::probe("wipefs", ["-n", "--noheadings", &part.path]))?;
            if !sigs.trim().is_empty() {
                return refuse(format!(
                    "{} tem assinaturas de dados (wipefs -n); sem `--wipe` o winplay não formata",
                    part.path
                ));
            }
        }
    }
    Ok(unmount_mounts)
}

/// Biblioteca existente: precisa ser NTFS, livre e não pode ser ESP/MSR.
fn inspect_existing_games(listing: &Listing, partuuid: Uuid) -> Result<RegisteredPartition> {
    let Some(part) = listing.find_partuuid(&partuuid.to_string()) else {
        return refuse(format!("a biblioteca {partuuid} não existe"));
    };
    if part.fstype.as_deref() != Some("ntfs") {
        return refuse(format!("a biblioteca {} não é NTFS", part.path));
    }
    if let Some(u) = usage::in_use(part, listing).first() {
        return refuse(format!(
            "a biblioteca {} está em uso ({}); desmonte antes",
            part.path, u.reason
        ));
    }
    if part.is_type(ESP_TYPE.guid) || part.is_type(MSR_TYPE.guid) {
        return refuse(format!("{} é uma ESP ou MSR", part.path));
    }
    let Some(number) = part.partn else {
        return refuse(format!("{} não tem número de partição", part.path));
    };
    let disk = listing.parent_disk(&part.path);
    Ok(RegisteredPartition {
        role: Role::Games,
        partuuid,
        number,
        created: false,
        other_disk: disk.map(|d| DiskRecord {
            by_id: d.path.clone(),
            model: d.model.clone(),
            serial: d.serial.clone(),
        }),
    })
}

struct ExistingEsp {
    device: String,
    mounted_at: Option<String>,
    record: EspRecord,
}

fn inspect_existing_esp(
    ctx: &Ctx<'_>,
    disk: &BlockDevice,
    listing: &Listing,
    partuuid: Uuid,
    req: &PartitionRequest,
) -> Result<ExistingEsp> {
    let Some(part) = listing.find_partuuid(&partuuid.to_string()) else {
        return refuse(format!("a ESP {partuuid} não existe"));
    };
    if !disk.partitions().any(|p| p.path == part.path) || !part.is_type(ESP_TYPE.guid) {
        return refuse(format!("{} não é uma ESP do disco alvo", part.path));
    }
    let esp = ExistingEsp {
        device: part.path.clone(),
        mounted_at: part.mounts().first().map(|m| m.to_string()),
        record: EspRecord {
            partuuid,
            existing: true,
            microsoft_dir_created: false,
            fallback_sha256: None,
            fallback_backed_up: false,
        },
    };
    let (microsoft, bcd) = esp.with_root(ctx, req.install_id, |root| {
        Ok((
            root.join("EFI/Microsoft").exists(),
            root.join("EFI/Microsoft/Boot/BCD").exists(),
        ))
    })?;
    if bcd && !req.share_esp_with_windows {
        return refuse("a ESP já tem \\EFI\\Microsoft\\Boot\\BCD de outro Windows");
    }
    Ok(ExistingEsp {
        record: EspRecord {
            microsoft_dir_created: !microsoft,
            ..esp.record
        },
        ..esp
    })
}

impl ExistingEsp {
    fn with_root<T>(
        &self,
        ctx: &Ctx<'_>,
        id: Uuid,
        f: impl FnOnce(&Path) -> Result<T>,
    ) -> Result<T> {
        if let Some(mp) = &self.mounted_at {
            return f(Path::new(mp));
        }
        let target = mount::mountpoint(ctx, id, Role::Esp);
        mount_device(ctx, &self.device, Role::Esp, &target, None, false)?;
        let result = f(&target);
        umount_path(ctx, &target)?;
        result
    }

    fn write_marker(&self, ctx: &Ctx<'_>, id: Uuid) -> Result<()> {
        let partuuid = self.record.partuuid;
        self.with_root(ctx, id, |root| {
            write_marker(root, id, Role::Esp, partuuid, false)
        })
    }
}

fn write_marker(root: &Path, id: Uuid, role: Role, partuuid: Uuid, created: bool) -> Result<()> {
    let marker = Marker {
        install_id: id,
        role,
        partuuid,
        criado_por_winplay: created,
    };
    let path = root.join(MARKER_FILE);
    let mut f = fs::File::create(&path).ctx(|| format!("gravando {}", path.display()))?;
    f.write_all(marker.to_json().as_bytes())
        .and_then(|()| f.sync_all())
        .ctx(|| format!("gravando {}", path.display()))
}

/// Espera o udev criar `/dev/disk/by-partuuid/<uuid>`.
fn wait_for(ctx: &Ctx<'_>, partuuid: &Uuid) -> Result<()> {
    let path = paths::partuuid_path(partuuid);
    for _ in 0..50 {
        if (ctx.resolve)(Path::new(&path)).is_ok() {
            return Ok(());
        }
        let _ = ctx.exec.run(&Cmd::probe("udevadm", ["settle"]));
        (ctx.sleep)(200);
    }
    refuse(format!("{path} não apareceu depois do particionamento"))
}

pub(crate) fn delete_partition(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
    role: Role,
) -> Result<()> {
    let mut reg = store.load(id)?;
    let Some(part) = reg.partition(role).cloned() else {
        return refuse(format!("a instalação não tem partição `{}`", role.label()));
    };
    if !part.created {
        return refuse(format!("`{}` não foi criada pelo winplay", role.label()));
    }
    // Se a partição já não existe (ex.: falha parcial na fase 2), só limpa o registro
    // depois de confirmar que o disco registrado continua presente e que o PARTUUID não
    // apareceu em outro disco.
    let located = match locate(ctx, &reg, role) {
        Ok(loc) => Some(loc),
        Err(err) => {
            let list = listing(ctx)?;
            let expected = (ctx.resolve)(Path::new(&reg.disk.by_id))
                .ctx(|| format!("o disco {} sumiu", reg.disk.by_id))?;
            let Some(disk) = list.find_path(&expected.to_string_lossy()) else {
                return Err(err);
            };
            if disk.model != reg.disk.model || disk.serial != reg.disk.serial {
                return Err(err);
            }
            if list.find_partuuid(&part.partuuid.to_string()).is_some() {
                return Err(err);
            }
            None
        }
    };
    if let Some(located) = located {
        let ours = mount::mountpoint(ctx, id, role);
        for mp in &located.mountpoints {
            if Path::new(mp) == ours {
                umount_path(ctx, &ours)?;
            } else {
                return refuse(format!(
                    "{} está montada em {mp}; desmonte antes",
                    located.device
                ));
            }
        }
        if role.has_marker() {
            mount_device(ctx, &located.device, role, &ours, None, true)?;
            let checked = mount::check_marker(&ours, id, role, part.partuuid);
            umount_path(ctx, &ours)?;
            checked?;
        }
        let n = part.number.to_string();
        ctx.exec.run_ok(&Cmd::mutate(
            "sgdisk",
            [format!("--delete={n}"), reg.disk.by_id.clone()],
        ))?;
        // Num disco livre o sgdisk já fez o kernel reler a tabela e o partx falha.
        let _ = ctx.exec.run(&Cmd::mutate(
            "partx",
            [
                "--delete".to_string(),
                "--nr".into(),
                n,
                reg.disk.by_id.clone(),
            ],
        ));
    }
    reg.partitions.retain(|p| p.role != role);
    if role == Role::Esp {
        reg.esp = None;
    }
    store.save(&reg)
}
