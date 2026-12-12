//! Texto do `winplay plan`, em pt-BR.

use std::fmt::Write;

use winplay_proto::{ByteSize, Role};

use super::{EspPlan, LibraryPlan, Plan};
use crate::Severity;
use crate::doctor::Status;
use crate::exec::Cmd;
use crate::stage::iso::ImageKind;

fn opt(v: &Option<String>) -> &str {
    v.as_deref().unwrap_or("-")
}

pub fn render_text(plan: &Plan) -> String {
    let mut s = String::new();
    // Escrever numa String não falha.
    let _ = render(plan, &mut s);
    s
}

fn render(plan: &Plan, s: &mut String) -> std::fmt::Result {
    writeln!(s, "Plano do Winplay (nada foi escrito)")?;
    writeln!(s, "install_id: {}", plan.install_id)?;
    writeln!(
        s,
        "modo: {}, ESP: {}",
        plan.modo.as_str(),
        plan.esp_mode.as_str()
    )?;

    if let Some(d) = &plan.disk {
        writeln!(s, "\nDisco alvo")?;
        writeln!(s, "  {} -> {}", d.by_id, d.device)?;
        writeln!(
            s,
            "  modelo: {}, serial: {}, {} ({} bytes), setor lógico de {} bytes",
            opt(&d.model),
            opt(&d.serial),
            d.size.human(),
            d.size.bytes(),
            d.logical_sector_size
        )?;
        writeln!(
            s,
            "  tabela: {}, PTUUID: {}",
            opt(&d.pttype),
            opt(&d.ptuuid)
        )?;
        if !d.partitions.is_empty() {
            writeln!(s, "  partições atuais:")?;
            for p in &d.partitions {
                writeln!(
                    s,
                    "    #{} {} {} {} label={} PARTUUID={}",
                    p.number
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "?".into()),
                    p.device,
                    p.size.human(),
                    opt(&p.fstype),
                    opt(&p.label),
                    opt(&p.partuuid)
                )?;
            }
        }
    }

    if !plan.lost_partitions.is_empty() {
        writeln!(s, "\nPartições que serão APAGADAS (disco-inteiro)")?;
        for p in &plan.lost_partitions {
            writeln!(
                s,
                "  {} {} {} label={}",
                p.device,
                p.size.human(),
                opt(&p.fstype),
                opt(&p.label)
            )?;
        }
    }

    if let Some(layout) = &plan.layout {
        writeln!(s, "\nPartições")?;
        if layout.new_table {
            writeln!(s, "  tabela GPT nova")?;
        }
        if let Some(r) = &layout.reused_target {
            writeln!(
                s,
                "  #{:<3} {:<8} NTFS   {:>10}  partição existente {}{}  PARTUUID={}",
                r.number,
                Role::Target.label(),
                ByteSize(r.size).human(),
                r.device,
                if r.wipe {
                    ", conteúdo apagado (--wipe)"
                } else {
                    ""
                },
                r.partuuid
            )?;
        }
        for p in &layout.new_partitions {
            let fs = match p.role.fs() {
                winplay_proto::FsKind::Ntfs => "NTFS",
                winplay_proto::FsKind::Fat32 => "FAT32",
                winplay_proto::FsKind::None => "-",
            };
            writeln!(
                s,
                "  #{:<3} {:<8} {:<5}  {:>10}  setores {}-{} tipo {}  PARTUUID={}",
                p.number,
                p.role.label(),
                fs,
                ByteSize(p.extent.len()).human(),
                p.first_sector,
                p.last_sector,
                p.role.gpt_type().code,
                p.partuuid
            )?;
        }
    }

    match &plan.esp {
        Some(EspPlan::Nova { .. }) => {}
        Some(EspPlan::Existente {
            device,
            mountpoint,
            outro_windows,
            livre,
            ..
        }) => {
            writeln!(s, "\nESP existente")?;
            writeln!(
                s,
                "  {device}, montada em {}, livre: {}",
                mountpoint.as_deref().unwrap_or("(não montada)"),
                livre.map(|l| l.human()).unwrap_or_else(|| "?".into())
            )?;
            let windows = match outro_windows {
                Some(true) => "sim",
                Some(false) => "não",
                None => "não verificado",
            };
            writeln!(s, "  outro Windows nela: {windows}")?;
        }
        None => {}
    }

    match &plan.library {
        Some(LibraryPlan::Criar { size, .. }) => {
            writeln!(s, "\nBiblioteca: partição GAMES nova de {}", size.human())?
        }
        Some(LibraryPlan::Existente { device, partuuid }) => writeln!(
            s,
            "\nBiblioteca: partição existente {device} (PARTUUID={partuuid})"
        )?,
        None => writeln!(s, "\nBiblioteca: nenhuma")?,
    }

    writeln!(s, "\nImagem do Windows")?;
    match &plan.image {
        Some(img) => {
            writeln!(s, "  ISO: {}", img.iso.display())?;
            let kind = match img.kind {
                ImageKind::Wim => "WIM",
                ImageKind::Esd => "ESD, será convertido para WIM",
            };
            writeln!(
                s,
                "  {} (índice {} de {}, {kind}), idiomas: {}",
                img.name,
                img.index,
                img.install_path,
                img.languages.join(", ")
            )?;
        }
        None => writeln!(s, "  não foi possível ler a ISO")?,
    }
    writeln!(
        s,
        "  WPSETUP: {}{}",
        plan.setup_size.human(),
        if plan.setup_size_from_iso {
            " (WinPE + imagem + 512 MiB, arredondado)"
        } else {
            " (estimativa, a ISO não foi lida)"
        }
    )?;

    writeln!(s, "\nHardware e firmware")?;
    for c in &plan.hardware {
        let mark = match c.status {
            Status::Ok => "ok  ",
            Status::Info => "info",
            Status::Aviso => "aviso",
            Status::Erro => "ERRO",
        };
        writeln!(s, "  [{mark}] {}: {}", c.title, c.detail)?;
    }

    if !plan.commands.is_empty() {
        writeln!(s, "\nComandos da fase 2 (rodados pelo winplay-helper)")?;
        for cmd in &plan.commands {
            writeln!(s, "  $ {}", Cmd::to_string(cmd))?;
        }
    }
    if !plan.markers.is_empty() {
        writeln!(s, "\nArquivos winplay.marker")?;
        for m in &plan.markers {
            writeln!(s, "  {}: {}", m.role.label(), m.content)?;
        }
    }

    let errors = plan.count(Severity::Error);
    let warnings = plan.count(Severity::Warning);
    if !plan.issues.is_empty() {
        writeln!(s, "\nProblemas")?;
        for i in &plan.issues {
            let mark = match i.severity {
                Severity::Error => "ERRO ",
                Severity::Warning => "aviso",
                Severity::Info => "info ",
            };
            match &i.field {
                Some(f) => writeln!(s, "  [{mark}] {} ({f})", i.message)?,
                None => writeln!(s, "  [{mark}] {}", i.message)?,
            }
            if let Some(h) = &i.hint {
                writeln!(s, "          dica: {h}")?;
            }
        }
    }

    writeln!(s)?;
    if plan.is_executable() {
        write!(s, "Plano válido")?;
        if warnings > 0 {
            write!(s, ", com {warnings} aviso(s)")?;
        }
        writeln!(s, ".")?;
        if let Some((label, size)) = plan.format_target() {
            writeln!(
                s,
                "Para executar, a confirmação vai pedir o label `{label}` e o tamanho `{size}` da partição a formatar."
            )?;
        }
    } else {
        writeln!(s, "Plano REJEITADO: {errors} erro(s), {warnings} aviso(s).")?;
    }
    Ok(())
}
