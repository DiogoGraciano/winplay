//! Confirmação da formatação (spec, seção 12, regra 1).
//!
//! [`ConfirmedPlan`] não tem construtor público: o único caminho é [`confirm`], que
//! confere o label e o tamanho digitados contra o plano. Assim nenhum frontend
//! consegue pular a confirmação.

use winplay_proto::ByteSize;

use super::Plan;
use crate::Severity;

#[derive(Debug)]
pub struct ConfirmedPlan {
    plan: Plan,
}

impl ConfirmedPlan {
    pub fn plan(&self) -> &Plan {
        &self.plan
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
