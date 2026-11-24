//! Montagem de partições registradas, com a dupla checagem registro + marcador.

use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;
use winplay_proto::exec::Cmd;
use winplay_proto::helper::{MountResult, Registry};
use winplay_proto::lsblk::{self, Listing};
use winplay_proto::{MARKER_FILE, Marker, Role, paths};

use crate::{Ctx, IoContext, RegistryStore, Result, refuse};

pub(crate) fn listing(ctx: &Ctx<'_>) -> Result<Listing> {
    // Depois de mexer na tabela, o udev reprocessa o disco; enquanto isso o lsblk
    // mostra partições sem PARTUUID. Espera ele terminar antes de ler.
    let _ = ctx.exec.run(&Cmd::probe("udevadm", ["settle"]));
    let out = ctx.exec.run_ok(&lsblk::command())?;
    Listing::parse(&out)
        .map_err(|e| crate::HelperError::Refused(format!("saída do lsblk inválida: {e}")))
}

/// PARTUUID registrado para o papel (a ESP fica num campo próprio).
pub(crate) fn registered_partuuid(reg: &Registry, role: Role) -> Result<Uuid> {
    if role == Role::Esp {
        return reg.esp.as_ref().map(|e| e.partuuid).ok_or_else(|| {
            crate::HelperError::Refused("a instalação não tem ESP registrada".into())
        });
    }
    reg.partition(role).map(|p| p.partuuid).ok_or_else(|| {
        crate::HelperError::Refused(format!("a instalação não tem partição `{}`", role.label()))
    })
}

/// Partição registrada, conferida no disco: o PARTUUID existe, está no disco do
/// registro e esse disco tem o modelo e o serial do registro.
pub(crate) struct Located {
    pub device: String,
    pub mountpoints: Vec<String>,
}

pub(crate) fn locate(ctx: &Ctx<'_>, reg: &Registry, role: Role) -> Result<Located> {
    let partuuid = registered_partuuid(reg, role)?;
    let listing = listing(ctx)?;
    let Some(part) = listing.find_partuuid(&partuuid.to_string()) else {
        return refuse(format!(
            "a partição {} ({}) não existe mais",
            role.label(),
            paths::partuuid_path(&partuuid)
        ));
    };
    let Some(disk) = listing.parent_disk(&part.path) else {
        return refuse(format!("não achei o disco de {}", part.path));
    };
    let other = reg.partition(role).and_then(|p| p.other_disk.as_ref());
    let same_disk = match other {
        // Biblioteca existente noutro disco: confere modelo e serial desse disco.
        Some(d) => disk.model == d.model && disk.serial == d.serial,
        None => {
            let expected = (ctx.resolve)(Path::new(&reg.disk.by_id))
                .ctx(|| format!("o disco {} sumiu", reg.disk.by_id))?;
            Path::new(&disk.path) == expected
                && disk.model == reg.disk.model
                && disk.serial == reg.disk.serial
        }
    };
    if !same_disk {
        return refuse(format!(
            "{} não está no disco registrado ({}); um PARTUUID igual noutro disco não é aceito",
            part.path, reg.disk.by_id
        ));
    }
    Ok(Located {
        device: part.path.clone(),
        mountpoints: part.mounts().into_iter().map(str::to_string).collect(),
    })
}

fn fstype(role: Role) -> &'static str {
    match role {
        Role::Target | Role::Games => "ntfs3",
        Role::Setup | Role::Esp | Role::Msr => "vfat",
    }
}

pub(crate) fn mountpoint(ctx: &Ctx<'_>, id: Uuid, role: Role) -> PathBuf {
    ctx.mount_base
        .join(id.to_string())
        .join(role.label().to_lowercase())
}

/// Monta `device` em `target`. Com `owner`, os arquivos ficam do usuário.
pub(crate) fn mount_device(
    ctx: &Ctx<'_>,
    device: &str,
    role: Role,
    target: &Path,
    owner: Option<(u32, u32)>,
    read_only: bool,
) -> Result<()> {
    fs::create_dir_all(target).ctx(|| format!("criando {}", target.display()))?;
    let mut opts = Vec::new();
    if let Some((uid, gid)) = owner {
        opts.push(format!("uid={uid}"));
        opts.push(format!("gid={gid}"));
        opts.push(if role == Role::Esp {
            "umask=077".into()
        } else {
            "umask=022".into()
        });
    } else if fstype(role) == "vfat" {
        opts.push("umask=077".into());
    }
    if read_only {
        opts.push("ro".into());
    }
    let mut cmd = Cmd::mutate("mount", ["-t", fstype(role)]);
    if !opts.is_empty() {
        cmd = cmd.arg("-o").arg(opts.join(","));
    }
    ctx.exec
        .run_ok(&cmd.arg(device).arg(target.to_string_lossy()))?;
    Ok(())
}

pub(crate) fn umount_path(ctx: &Ctx<'_>, target: &Path) -> Result<()> {
    ctx.exec
        .run_ok(&Cmd::mutate("umount", Vec::<String>::new()).arg(target.to_string_lossy()))?;
    let _ = fs::remove_dir(target);
    Ok(())
}

/// O marcador na raiz montada é desta instalação, deste papel e deste PARTUUID.
pub(crate) fn check_marker(root: &Path, id: Uuid, role: Role, partuuid: Uuid) -> Result<()> {
    let path = root.join(MARKER_FILE);
    let text = fs::read_to_string(&path).ctx(|| format!("lendo {}", path.display()))?;
    let marker: Marker = serde_json::from_str(text.trim()).map_err(|e| {
        crate::HelperError::Refused(format!("marcador inválido em {}: {e}", path.display()))
    })?;
    if marker.install_id != id || marker.role != role || marker.partuuid != partuuid {
        return refuse(format!(
            "o marcador de {} não é desta instalação ou deste papel",
            root.display()
        ));
    }
    Ok(())
}

pub(crate) fn mount_for_user(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
    role: Role,
    read_only: bool,
) -> Result<MountResult> {
    if !matches!(role, Role::Setup | Role::Games | Role::Target) {
        return refuse(format!(
            "`{}` não pode ser montada para o usuário",
            role.label()
        ));
    }
    let reg = store.load(id)?;
    let partuuid = registered_partuuid(&reg, role)?;
    let located = locate(ctx, &reg, role)?;
    let target = mountpoint(ctx, id, role);
    let target_str = target.to_string_lossy().into_owned();
    if located.mountpoints.contains(&target_str) {
        return Ok(MountResult { path: target_str });
    }
    if let Some(other) = located.mountpoints.first() {
        return refuse(format!("{} já está montada em {other}", located.device));
    }
    mount_device(
        ctx,
        &located.device,
        role,
        &target,
        Some((ctx.caller_uid, ctx.caller_gid)),
        read_only,
    )?;
    if let Err(e) = check_marker(&target, id, role, partuuid) {
        let _ = umount_path(ctx, &target);
        return Err(e);
    }
    Ok(MountResult { path: target_str })
}

pub(crate) fn umount_for_user(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
    role: Role,
) -> Result<()> {
    let reg = store.load(id)?;
    let located = locate(ctx, &reg, role)?;
    let target = mountpoint(ctx, id, role);
    let target_str = target.to_string_lossy();
    for mp in &located.mountpoints {
        // Desmonta onde quer que esteja: o `play` precisa da partição livre.
        umount_path(ctx, Path::new(mp))?;
    }
    if located.mountpoints.is_empty()
        && target.exists()
        && target_str.starts_with(&*ctx.mount_base.to_string_lossy())
    {
        let _ = fs::remove_dir(&target);
    }
    Ok(())
}

/// Grava o `session.json` no canal e desmonta (spec, seção 9, passo 2).
pub(crate) fn write_session(
    ctx: &Ctx<'_>,
    store: &RegistryStore,
    id: Uuid,
    session: &winplay_proto::helper::SessionFile,
) -> Result<()> {
    session.validate().map_err(crate::HelperError::Refused)?;
    let reg = store.load(id)?;
    let role = if reg.partition(Role::Games).is_some() {
        Role::Games
    } else {
        Role::Target
    };
    let partuuid = registered_partuuid(&reg, role)?;
    let located = locate(ctx, &reg, role)?;
    if let Some(mp) = located.mountpoints.first() {
        return refuse(format!(
            "{} está montada em {mp}; desmonte antes do play",
            located.device
        ));
    }
    let target = mountpoint(ctx, id, role);
    // Sem dono de usuário: o arquivo é escrito pelo próprio helper.
    mount_device(ctx, &located.device, role, &target, None, false).map_err(|e| {
        crate::HelperError::Refused(format!(
            "não foi possível montar {} para gravar a sessão ({e}). Se o Windows caiu ou hibernou, o NTFS está sujo: rode `winplay doctor`",
            role.label()
        ))
    })?;
    let result = (|| {
        check_marker(&target, id, role, partuuid)?;
        let dir = target.join("winplay");
        fs::create_dir_all(&dir).ctx(|| format!("criando {}", dir.display()))?;
        let json = serde_json::to_string(session).unwrap_or_default();
        let path = dir.join("session.json");
        let mut f = fs::File::create(&path).ctx(|| format!("gravando {}", path.display()))?;
        std::io::Write::write_all(&mut f, json.as_bytes())
            .and_then(|()| f.sync_all())
            .ctx(|| format!("gravando {}", path.display()))
    })();
    let unmounted = umount_path(ctx, &target);
    result?;
    unmounted
}

/// Roda `f` com a ESP montada (só para o helper), conferindo o marcador.
pub(crate) fn with_esp<T>(
    ctx: &Ctx<'_>,
    reg: &Registry,
    f: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    let partuuid = registered_partuuid(reg, Role::Esp)?;
    let located = locate(ctx, reg, Role::Esp)?;
    if let Some(mp) = located.mountpoints.first() {
        let root = PathBuf::from(mp);
        check_marker(&root, reg.install_id, Role::Esp, partuuid)?;
        return f(&root);
    }
    let target = mountpoint(ctx, reg.install_id, Role::Esp);
    mount_device(ctx, &located.device, Role::Esp, &target, None, false)?;
    let result =
        check_marker(&target, reg.install_id, Role::Esp, partuuid).and_then(|()| f(&target));
    let unmounted = umount_path(ctx, &target);
    let value = result?;
    unmounted?;
    Ok(value)
}
