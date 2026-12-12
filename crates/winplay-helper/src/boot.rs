//! Entradas UEFI, ordem de boot e o fallback da ESP (spec, seções 3, 6 e 7.3).

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use uuid::Uuid;
use winplay_proto::Role;
use winplay_proto::efi::{self, BootState, FALLBACK_LOADER, WINDOWS_LOADER};
use winplay_proto::exec::Cmd;
use winplay_proto::helper::{
    BootTarget, EntryResult, EspBackupResult, Registry, SETUP_ENTRY_LABEL,
};

use crate::mount::{locate, with_esp};
use crate::{Ctx, IoContext, RegistryStore, Result, refuse};

fn boot_state(ctx: &Ctx<'_>, verbose: bool) -> Result<BootState> {
    let cmd = if verbose {
        efi::verbose_command()
    } else {
        efi::command()
    };
    Ok(efi::parse(&ctx.exec.run_ok(&cmd)?))
}

fn hex4(n: u16) -> String {
    format!("{n:04X}")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn fallback_path(root: &Path) -> PathBuf {
    // O vfat do Linux procura nomes sem diferenciar maiúsculas.
    root.join("EFI/BOOT/BOOTX64.EFI")
}

fn backup_file(store: &RegistryStore, id: Uuid) -> PathBuf {
    store.data_dir(id).join("esp-fallback").join("bootx64.efi")
}

/// Cria a entrada da WPSETUP com `--create-only`, que não mexe na `BootOrder`.
pub(crate) fn efi_entry(ctx: &Ctx<'_>, store: &RegistryStore, id: Uuid) -> Result<EntryResult> {
    let mut reg = store.load(id)?;
    let before = boot_state(ctx, true)?;
    if let Some(entry) = reg.setup_entry
        && before.entry(entry).is_some()
    {
        return Ok(EntryResult {
            entry,
            saved_boot_order: reg.saved_boot_order.clone().unwrap_or_default(),
        });
    }
    let setup = reg
        .partition(Role::Setup)
        .cloned()
        .ok_or_else(|| crate::HelperError::Refused("a instalação não tem WPSETUP".into()))?;
    let located = locate(ctx, &reg, Role::Setup)?;
    let disk = (ctx.resolve)(Path::new(&reg.disk.by_id)).ctx(|| "resolvendo o disco".into())?;
    let _ = located;
    ctx.exec.run_ok(
        &Cmd::mutate("efibootmgr", ["--create-only", "--disk"])
            .arg(disk.to_string_lossy())
            .arg("--part")
            .arg(setup.number.to_string())
            .arg("--label")
            .arg(SETUP_ENTRY_LABEL)
            .arg("--loader")
            .arg(FALLBACK_LOADER),
    )?;
    let after = boot_state(ctx, true)?;
    let created: Vec<u16> = after
        .entries
        .iter()
        .map(|e| e.number)
        .filter(|n| before.entry(*n).is_none())
        .collect();
    let [entry] = created.as_slice() else {
        return refuse(format!(
            "esperava 1 entrada UEFI nova, apareceram {}",
            created.len()
        ));
    };
    if after.order != before.order {
        // Não deveria acontecer com --create-only (spec, seção 12, regra 9).
        let order: Vec<String> = before.order.iter().map(|n| hex4(*n)).collect();
        let _ = ctx.exec.run(&Cmd::mutate(
            "efibootmgr",
            ["--bootorder".to_string(), order.join(",")],
        ));
        return refuse(
            "o firmware mudou a BootOrder ao criar a entrada; a ordem anterior foi restaurada",
        );
    }
    reg.setup_entry = Some(*entry);
    if reg.saved_boot_order.is_none() {
        reg.saved_boot_order = Some(before.order.clone());
    }
    store.save(&reg)?;
    Ok(EntryResult {
        entry: *entry,
        saved_boot_order: before.order,
    })
}

fn is_setup_entry(entry: &efi::BootEntry, reg: &Registry) -> bool {
    entry.label == SETUP_ENTRY_LABEL
        || reg
            .partition(Role::Setup)
            .is_some_and(|p| entry.points_to(&p.partuuid.to_string(), FALLBACK_LOADER))
}

pub(crate) fn remove_entry(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
    windows: bool,
) -> Result<()> {
    let mut reg = store.load(id)?;
    if windows {
        let state = boot_state(ctx, true)?;
        if let Ok(n) = windows_entry(&reg, &state) {
            ctx.exec.run_ok(&Cmd::mutate(
                "efibootmgr",
                ["--delete-bootnum".to_string(), "--bootnum".into(), hex4(n)],
            ))?;
        }
    }
    if reg.setup_entry.is_none() && reg.partition(Role::Setup).is_none() {
        return Ok(());
    }
    let state = boot_state(ctx, true)?;
    let mut deleted = Vec::new();
    if let Some(entry) = reg.setup_entry
        && let Some(e) = state.entry(entry)
    {
        // Alguns firmwares renomeiam a entrada do fallback loader para "UEFI OS":
        // aceita também se o PARTUUID ainda aponta para a nossa WPSETUP.
        if !is_setup_entry(e, &reg) {
            return refuse(format!(
                "a entrada Boot{} não é mais a da WPSETUP",
                hex4(entry)
            ));
        }
        ctx.exec.run_ok(&Cmd::mutate(
            "efibootmgr",
            [
                "--delete-bootnum".to_string(),
                "--bootnum".into(),
                hex4(entry),
            ],
        ))?;
        deleted.push(entry);
    }
    if let Some(setup) = reg.partition(Role::Setup) {
        let setup_uuid = setup.partuuid.to_string();
        for e in &state.entries {
            if !deleted.contains(&e.number) && e.points_to(&setup_uuid, FALLBACK_LOADER) {
                ctx.exec.run_ok(&Cmd::mutate(
                    "efibootmgr",
                    [
                        "--delete-bootnum".to_string(),
                        "--bootnum".into(),
                        hex4(e.number),
                    ],
                ))?;
                deleted.push(e.number);
            }
        }
    }
    reg.setup_entry = None;
    store.save(&reg)
}

/// Entrada do Windows da instalação: PARTUUID da ESP + `bootmgfw.efi`, nunca o nome
/// "Windows Boot Manager", que se repete se houver outro Windows (spec, seção 9).
pub(crate) fn windows_entry(reg: &Registry, state: &BootState) -> Result<u16> {
    let esp = reg
        .esp
        .as_ref()
        .ok_or_else(|| crate::HelperError::Refused("a instalação não tem ESP registrada".into()))?;
    let found: Vec<u16> = state
        .entries
        .iter()
        .filter(|e| e.points_to(&esp.partuuid.to_string(), WINDOWS_LOADER))
        .map(|e| e.number)
        .collect();
    match found.as_slice() {
        [n] => Ok(*n),
        [] => refuse("não há entrada UEFI do Windows desta instalação; rode o `winplay doctor`"),
        many => Ok(many[0]),
    }
}

pub(crate) fn bootnext(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
    target: BootTarget,
) -> Result<u16> {
    let reg = store.load(id)?;
    let state = boot_state(ctx, true)?;
    let entry = match target {
        BootTarget::Setup => {
            let Some(entry) = reg.setup_entry.filter(|e| state.entry(*e).is_some()) else {
                return refuse(
                    "a entrada UEFI da WPSETUP não existe; rode o `winplay install` de novo",
                );
            };
            entry
        }
        BootTarget::Windows => windows_entry(&reg, &state)?,
    };
    ctx.exec.run_ok(&Cmd::mutate(
        "efibootmgr",
        ["--bootnext".to_string(), hex4(entry)],
    ))?;
    Ok(entry)
}

/// Devolve a `BootOrder` salva na fase 4, mantendo no fim as entradas novas.
pub(crate) fn restore_boot_order(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
) -> Result<Vec<u16>> {
    let reg = store.load(id)?;
    let Some(saved) = &reg.saved_boot_order else {
        return refuse("não há BootOrder salva para esta instalação");
    };
    let state = boot_state(ctx, false)?;
    let mut order: Vec<u16> = saved
        .iter()
        .copied()
        .filter(|n| state.entry(*n).is_some())
        .collect();
    order.extend(state.order.iter().copied().filter(|n| !saved.contains(n)));
    if order != state.order {
        let list: Vec<String> = order.iter().map(|n| hex4(*n)).collect();
        ctx.exec.run_ok(&Cmd::mutate(
            "efibootmgr",
            ["--bootorder".to_string(), list.join(",")],
        ))?;
    }
    Ok(order)
}

/// Guarda o `\EFI\Boot\bootx64.efi` da ESP do Linux antes do `bcdboot` (spec, seção 3).
/// Só faz isso uma vez: um segundo backup copiaria o arquivo que o Windows gravou.
pub(crate) fn esp_backup(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
) -> Result<EspBackupResult> {
    let mut reg = store.load(id)?;
    let Some(esp) = reg.esp.clone() else {
        return refuse("a instalação não tem ESP registrada");
    };
    if !esp.existing || esp.fallback_backed_up {
        return Ok(EspBackupResult {
            sha256: esp.fallback_sha256,
        });
    }
    let target = backup_file(store, id);
    let sha = with_esp(ctx, &reg, |root| {
        let src = fallback_path(root);
        if !src.exists() {
            return Ok(None);
        }
        let bytes = fs::read(&src).ctx(|| format!("lendo {}", src.display()))?;
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).ctx(|| format!("criando {}", dir.display()))?;
        }
        fs::write(&target, &bytes).ctx(|| format!("gravando {}", target.display()))?;
        Ok(Some(sha256_hex(&bytes)))
    })?;
    if let Some(e) = reg.esp.as_mut() {
        e.fallback_sha256 = sha.clone();
        e.fallback_backed_up = true;
    }
    store.save(&reg)?;
    Ok(EspBackupResult { sha256: sha })
}

pub(crate) fn esp_restore(ctx: &Ctx<'_>, store: &RegistryStore, id: Uuid) -> Result<()> {
    let reg = store.load(id)?;
    let Some(esp) = reg.esp.clone() else {
        return Ok(());
    };
    if !esp.existing {
        return Ok(());
    }
    if !esp.fallback_backed_up {
        // A instalação parou antes da fase 4: o bcdboot nunca rodou.
        return Ok(());
    }
    let backup = backup_file(store, id);
    with_esp(ctx, &reg, |root| {
        let dst = fallback_path(root);
        match &esp.fallback_sha256 {
            Some(sha) => {
                let bytes = fs::read(&backup).ctx(|| format!("lendo {}", backup.display()))?;
                if sha256_hex(&bytes) != *sha {
                    return refuse("o backup do fallback da ESP não confere com o hash registrado");
                }
                fs::write(&dst, &bytes).ctx(|| format!("gravando {}", dst.display()))?;
                let written = fs::read(&dst).ctx(|| format!("lendo {}", dst.display()))?;
                if sha256_hex(&written) != *sha {
                    return refuse("o fallback restaurado não confere com o hash registrado");
                }
            }
            None => {
                // Não havia fallback antes: o que está lá foi gravado pelo bcdboot.
                if dst.exists() {
                    fs::remove_file(&dst).ctx(|| format!("apagando {}", dst.display()))?;
                }
            }
        }
        Ok(())
    })
}

/// Apaga da ESP do Linux só o que o winplay criou (spec, seção 12, regra 10).
pub(crate) fn remove_esp_dir(ctx: &Ctx<'_>, store: &RegistryStore, id: Uuid) -> Result<()> {
    let mut reg = store.load(id)?;
    let Some(esp) = reg.esp.clone() else {
        return Ok(());
    };
    if !esp.existing {
        return Ok(()); // ESP nova: some junto com a partição.
    }
    with_esp(ctx, &reg, |root| {
        if esp.microsoft_dir_created {
            let dir = root.join("EFI/Microsoft");
            if dir.exists() {
                fs::remove_dir_all(&dir).ctx(|| format!("apagando {}", dir.display()))?;
            }
        }
        let marker = root.join(winplay_proto::MARKER_FILE);
        if marker.exists() {
            fs::remove_file(&marker).ctx(|| format!("apagando {}", marker.display()))?;
        }
        Ok(())
    })?;
    reg.esp = None;
    store.save(&reg)
}
