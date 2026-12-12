//! Confirmação da formatação (spec, seção 12, regra 1).
//!
//! [`ConfirmedPlan`] não tem construtor público: o único caminho é [`confirm`], que
//! confere o label e o tamanho digitados contra o plano. Assim nenhum frontend
//! consegue pular a confirmação.

use uuid::Uuid;
use winplay_proto::ByteSize;
use winplay_proto::helper::{DiskCheck, PartitionCheck, PartitionRequest};

use super::{EspPlan, LibraryPlan, Plan};
use crate::Severity;

#[derive(Debug)]
pub struct ConfirmedPlan {
    plan: Plan,
}

impl ConfirmedPlan {
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Pedido de particionamento para o helper. Só existe a partir de um plano
    /// confirmado; o helper relê o disco e confere tudo de novo.
    pub fn partition_request(&self) -> Option<PartitionRequest> {
        let plan = &self.plan;
        let disk = plan.disk.as_ref()?;
        let existing_esp = match &plan.esp {
            Some(EspPlan::Existente {
                partuuid: Some(p), ..
            }) => Some(Uuid::parse_str(p).ok()?),
            _ => None,
        };
        Some(PartitionRequest {
            install_id: plan.install_id,
            disk: DiskCheck {
                by_id: disk.by_id.clone(),
                model: disk.model.clone(),
                serial: disk.serial.clone(),
                size: disk.size.bytes(),
                ptuuid: disk.ptuuid.clone(),
                partitions: disk
                    .partitions
                    .iter()
                    .map(|p| PartitionCheck {
                        number: p.number.unwrap_or(0),
                        partuuid: p.partuuid.clone(),
                        start: p.start,
                        size: p.size.bytes(),
                    })
                    .collect(),
            },
            layout: plan.layout.clone()?,
            existing_esp,
            existing_games: match &plan.library {
                Some(LibraryPlan::Existente { partuuid, .. }) => {
                    Some(Uuid::parse_str(partuuid).ok()?)
                }
                _ => None,
            },
            share_esp_with_windows: plan.options.share_esp_with_windows,
            unmount_disk: plan.options.unmount_disk,
        })
    }
}

/// O que o usuário digitou na tela de revisão ou no terminal.
#[derive(Debug, Clone, Copy)]
pub struct Confirmation<'a> {
    pub label: &'a str,
    pub size: &'a str,
    /// Exigido quando o plano apaga partições ou dados (`disco-inteiro`, `--wipe`).
    pub accept_data_loss: bool,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfirmError {
    #[error("o plano tem {0} erro(s) e não pode ser executado")]
    HasErrors(usize),
    #[error("o plano não tem partição para formatar")]
    NothingToFormat,
    #[error("o label digitado (`{got}`) não é o da partição a formatar (`{expected}`)")]
    LabelMismatch { expected: String, got: String },
    #[error("o tamanho digitado (`{got}`) não é o da partição a formatar (`{expected}`)")]
    SizeMismatch { expected: String, got: String },
    #[error("o plano apaga dados existentes, e a perda não foi aceita")]
    DataLossNotAccepted,
}

pub fn confirm(plan: Plan, typed: Confirmation<'_>) -> Result<ConfirmedPlan, ConfirmError> {
    let errors = plan.count(Severity::Error);
    if errors > 0 {
        return Err(ConfirmError::HasErrors(errors));
    }
    let (label, size) = plan.format_target().ok_or(ConfirmError::NothingToFormat)?;
    if typed.label.trim() != label {
        return Err(ConfirmError::LabelMismatch {
            expected: label.into(),
            got: typed.label.into(),
        });
    }
    if typed.size.trim().parse::<ByteSize>().ok() != Some(size) {
        return Err(ConfirmError::SizeMismatch {
            expected: size.to_string(),
            got: typed.size.into(),
        });
    }
    if plan.destroys_data() && !typed.accept_data_loss {
        return Err(ConfirmError::DataLossNotAccepted);
    }
    Ok(ConfirmedPlan { plan })
}
