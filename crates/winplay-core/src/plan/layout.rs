//! Onde cada partição nova fica, em cada modo (spec, seção 3).

use uuid::Uuid;
use winplay_proto::{ByteSize, Role};

use super::{ESP_NEW_SIZE, IdSource, MSR_SIZE};
use crate::config::MIN_TARGET;
use crate::config::Modo;
use crate::disk::commands::{DiskLayout, NewPartition, ReusedPartition};
use crate::disk::layout::{self, ALIGN, Extent};
use crate::disk::lsblk::{BlockDevice, Listing};
use crate::disk::usage;
use crate::issue::Issue;

pub(super) struct Request {
    pub modo: Modo,
    pub esp_new: bool,
    pub target_size: Option<ByteSize>,
    pub setup_size: ByteSize,
    pub games_size: Option<ByteSize>,
    pub target_partuuid: Option<Uuid>,
    pub wipe: bool,
}

const MAX_PARTITIONS: u64 = 128;

pub(super) fn plan(
    disk: &BlockDevice,
    listing: &Listing,
    req: &Request,
    ids: &mut dyn IdSource,
    issues: &mut Vec<Issue>,
) -> Option<DiskLayout> {
    let lss = disk.logical_sector_size();
    let new_table = req.modo == Modo::DiscoInteiro;
    let used: Vec<Extent> = if new_table {
        Vec::new()
    } else {
        disk.partitions()
            .filter_map(|p| {
                p.start_bytes().map(|start| Extent {
                    start,
                    end: start + p.size,
                })
            })
            .collect()
    };
    let mut taken: Vec<u64> = if new_table {
        Vec::new()
    } else {
        disk.partitions().filter_map(|p| p.partn).collect()
    };

    let esp: Vec<(Role, u64)> = if req.esp_new {
        vec![
            (Role::Esp, ESP_NEW_SIZE.bytes()),
            (Role::Msr, MSR_SIZE.bytes()),
        ]
    } else {
        Vec::new()
    };
    let setup = (Role::Setup, align(req.setup_size.bytes()));
    let games = req.games_size.map(|g| (Role::Games, align(g.bytes())));

    let (sequence, region, reused) = match req.modo {
        Modo::EspacoLivre => {
            let target = align(req.target_size?.bytes());
            let mut seq = esp.clone();
            seq.push((Role::Target, target));
            seq.push(setup);
            seq.extend(games);
            let free = layout::free_extents(disk.size, lss, &used);
            let region = fit(&free, total(&seq), issues, "GAMEWIN + WPSETUP + GAMES")?;
            (seq, region, None)
        }
        Modo::DiscoInteiro => {
            let area = layout::usable(disk.size, lss);
            let fixed: u64 = total(&esp) + setup.1 + games.map_or(0, |g| g.1);
            let target = match req.target_size {
                Some(size) => align(size.bytes()),
                None => layout::align_down(area.len().saturating_sub(fixed), ALIGN),
            };
            if target < MIN_TARGET.bytes() {
                issues.push(Issue::error(
                    "layout.sem_espaco",
                    format!(
                        "sobram só {} para a GAMEWIN; o mínimo é {}",
                        ByteSize(target).human(),
                        MIN_TARGET.human()
                    ),
                ));
                return None;
            }
            let mut seq = esp.clone();
            seq.push((Role::Target, target));
            seq.push(setup);
            seq.extend(games);
            let region = fit(&[area], total(&seq), issues, "as partições")?;
            (seq, region, None)
        }
        Modo::ParticaoExistente => {
            let partuuid = req.target_partuuid?;
            let reused = existing_target(disk, listing, partuuid, req.wipe, issues)?;
            let target_dev = disk.partitions().find(|p| p.path == reused.device)?;
            let target_end = target_dev.start_bytes().unwrap_or(0) + target_dev.size;
            let mut seq = vec![setup];
            seq.extend(games);
            seq.extend(esp.iter().copied());
            let need = total(&seq);
            let free = layout::free_extents(disk.size, lss, &used);
            let adjacent = free
                .iter()
                .find(|e| e.start == layout::align_up(target_end, ALIGN) && e.len() >= need);
            let region = match adjacent {
                Some(e) => *e,
                None => {
                    let region = free
                        .iter()
                        .filter(|e| e.len() >= need)
                        .max_by_key(|e| e.len())
                        .copied();
                    let Some(region) = region else {
                        fit(&free, need, issues, "WPSETUP + GAMES")?;
                        return None;
                    };
                    issues.push(Issue::warning(
                        "layout.setup_nao_adjacente",
                        "a WPSETUP não cabe logo depois da GAMEWIN; ela vai para o maior trecho livre, e o espaço liberado no finalize não fica ao lado da GAMEWIN",
                    ));
                    region
                }
            };
            taken.push(reused.number);
            (seq, region, Some(reused))
        }
    };

    let mut new_partitions = Vec::new();
    let mut cursor = region.start;
    for (role, size) in sequence {
        let Some(number) = (1..=MAX_PARTITIONS).find(|n| !taken.contains(n)) else {
            issues.push(Issue::error(
                "layout.numeros",
                "a tabela GPT não tem mais entradas livres",
            ));
            return None;
        };
        taken.push(number);
        let extent = Extent {
            start: cursor,
            end: cursor + size,
        };
        let (first_sector, last_sector) = extent.sectors(lss);
        new_partitions.push(NewPartition {
            number,
            role,
            extent,
            first_sector,
            last_sector,
            partuuid: ids.next_id(),
        });
        cursor = extent.end;
    }

    Some(DiskLayout {
        new_table,
        reused_target: reused,
        new_partitions,
    })
}

fn align(bytes: u64) -> u64 {
    layout::align_up(bytes, ALIGN)
}

fn total(seq: &[(Role, u64)]) -> u64 {
    seq.iter().map(|(_, s)| s).sum()
}

/// Primeiro trecho livre, em ordem no disco, onde tudo cabe junto.
fn fit(free: &[Extent], need: u64, issues: &mut Vec<Issue>, what: &str) -> Option<Extent> {
    if let Some(e) = free.iter().find(|e| e.len() >= need) {
        return Some(*e);
    }
    let largest = free.iter().map(|e| e.len()).max().unwrap_or(0);
    issues.push(
        Issue::error(
            "layout.sem_espaco",
            format!(
                "não há espaço livre contíguo para {what}: precisa de {}, o maior trecho livre tem {}",
                ByteSize(need).human(),
                ByteSize(largest).human()
            ),
        )
        .hint("diminua `alvo.tamanho` ou `biblioteca.tamanho`, ou libere espaço no disco"),
    );
    None
}

fn existing_target(
    disk: &BlockDevice,
    listing: &Listing,
    partuuid: Uuid,
    wipe: bool,
    issues: &mut Vec<Issue>,
) -> Option<ReusedPartition> {
    let path = format!("/dev/disk/by-partuuid/{partuuid}");
    let Some(part) = listing.find_partuuid(&partuuid.to_string()) else {
        issues.push(
            Issue::error("particao.inexistente", format!("{path} não existe"))
                .field("alvo.particao"),
        );
        return None;
    };
    if !disk.partitions().any(|p| p.path == part.path) {
        issues.push(
            Issue::error(
                "particao.outro_disco",
                format!("{path} ({}) não está em `alvo.disco`", part.path),
            )
            .field("alvo.particao"),
        );
        return None;
    }
    let mut ok = true;
    let in_use = usage::in_use(part, listing);
    if !in_use.is_empty() {
        let reasons: Vec<_> = in_use
            .iter()
            .map(|u| format!("{}: {}", u.device, u.reason))
            .collect();
        issues.push(
            Issue::error(
                "particao.em_uso",
                format!("a partição está em uso ({})", reasons.join("; ")),
            )
            .field("alvo.particao"),
        );
        ok = false;
    }
    let reserved = [
        winplay_proto::partition::ESP_TYPE.guid,
        winplay_proto::partition::MSR_TYPE.guid,
    ];
    if reserved.iter().any(|t| part.is_type(t)) {
        issues.push(
            Issue::error(
                "particao.reservada",
                format!("{} é uma ESP ou MSR", part.path),
            )
            .field("alvo.particao"),
        );
        ok = false;
    }
    if part.size < MIN_TARGET.bytes() {
        issues.push(
            Issue::error(
                "particao.pequena",
                format!(
                    "a partição tem {}; o mínimo é {}",
                    ByteSize(part.size).human(),
                    MIN_TARGET.human()
                ),
            )
            .field("alvo.particao"),
        );
        ok = false;
    }
    match (&part.fstype, wipe) {
        (Some(fs), false) => {
            issues.push(
                Issue::error(
                    "particao.nao_vazia",
                    format!("{} tem um sistema de arquivos `{fs}`; o winplay só formata partição vazia", part.path),
                )
                .field("alvo.particao")
                .hint("para apagar o conteúdo, rode de novo com `--wipe` (a confirmação vai pedir que você aceite a perda)"),
            );
            ok = false;
        }
        (Some(fs), true) => issues.push(Issue::warning(
            "particao.wipe",
            format!(
                "`--wipe`: o `{fs}` de {} e tudo que está nele serão apagados",
                part.path
            ),
        )),
        (None, _) => {}
    }
    let number = part.partn?;
    ok.then(|| ReusedPartition {
        number,
        partuuid,
        device: part.path.clone(),
        size: part.size,
        current_fstype: part.fstype.clone(),
        wipe: wipe && part.fstype.is_some(),
    })
}
