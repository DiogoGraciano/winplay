//! Papéis das partições, tipos GPT e regras de label.

use serde::{Deserialize, Serialize};

/// Papel de uma partição na instalação (spec, seção 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// `GAMEWIN`, o sistema Windows.
    Target,
    /// `GAMES`, a biblioteca compartilhada.
    Games,
    /// `WPSETUP`, a partição temporária de instalação.
    Setup,
    /// ESP, nova ou existente.
    Esp,
    /// Reservada do Windows. Não tem sistema de arquivos nem marcador.
    Msr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FsKind {
    Ntfs,
    Fat32,
    None,
}

/// Tipo GPT, com o código curto do `sgdisk` e o GUID que o `lsblk` mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GptType {
    pub code: &'static str,
    pub guid: &'static str,
}

pub const ESP_TYPE: GptType = GptType {
    code: "EF00",
    guid: "c12a7328-f81f-11d2-ba4b-00a0c93ec93b",
};
pub const MSR_TYPE: GptType = GptType {
    code: "0C01",
    guid: "e3c9e316-0b5c-4db8-817d-f92df00215ae",
};
pub const BASIC_DATA_TYPE: GptType = GptType {
    code: "0700",
    guid: "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7",
};

impl Role {
    /// Label do sistema de arquivos e nome GPT (`sgdisk -c`).
    pub const fn label(self) -> &'static str {
        match self {
            Role::Target => "GAMEWIN",
            Role::Games => "GAMES",
            Role::Setup => "WPSETUP",
            Role::Esp => "ESP",
            Role::Msr => "MSR",
        }
    }

    pub const fn fs(self) -> FsKind {
        match self {
            Role::Target | Role::Games => FsKind::Ntfs,
            Role::Setup | Role::Esp => FsKind::Fat32,
            Role::Msr => FsKind::None,
        }
    }

    pub const fn gpt_type(self) -> GptType {
        match self {
            Role::Esp => ESP_TYPE,
            Role::Msr => MSR_TYPE,
            Role::Target | Role::Games | Role::Setup => BASIC_DATA_TYPE,
        }
    }

    pub const fn has_marker(self) -> bool {
        !matches!(self, Role::Msr)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LabelError {
    #[error("o label `{label}` tem {len} caracteres; o limite de {fs} é {max}")]
    TooLong {
        label: String,
        len: usize,
        max: usize,
        fs: &'static str,
    },
    #[error("o label `{0}` tem caracteres que o FAT não aceita")]
    InvalidChar(String),
    #[error("label vazio")]
    Empty,
}

/// Labels FAT têm no máximo 11 caracteres; o `mkfs.fat -n` rejeita mais que isso (spec, seção 3).
pub fn validate_fat_label(label: &str) -> Result<(), LabelError> {
    if label.is_empty() {
        return Err(LabelError::Empty);
    }
    if label.len() > 11 {
        return Err(LabelError::TooLong {
            label: label.into(),
            len: label.len(),
            max: 11,
            fs: "FAT32",
        });
    }
    let ok = label
        .chars()
        .all(|c| c.is_ascii() && !c.is_ascii_control() && !"*?.,;:/\\|+=<>[]\"".contains(c));
    if ok {
        Ok(())
    } else {
        Err(LabelError::InvalidChar(label.into()))
    }
}

pub fn validate_ntfs_label(label: &str) -> Result<(), LabelError> {
    let len = label.chars().count();
    if len == 0 {
        return Err(LabelError::Empty);
    }
    if len > 32 {
        return Err(LabelError::TooLong {
            label: label.into(),
            len,
            max: 32,
            fs: "NTFS",
        });
    }
    Ok(())
}

pub fn validate_label(role: Role) -> Result<(), LabelError> {
    match role.fs() {
        FsKind::Fat32 => validate_fat_label(role.label()),
        FsKind::Ntfs => validate_ntfs_label(role.label()),
        FsKind::None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_label_is_valid() {
        for role in [Role::Target, Role::Games, Role::Setup, Role::Esp, Role::Msr] {
            assert_eq!(validate_label(role), Ok(()), "{role:?}");
        }
    }

    #[test]
    fn fat_label_limit_is_eleven() {
        assert!(validate_fat_label("WPSETUP").is_ok());
        assert!(validate_fat_label("ABCDEFGHIJK").is_ok());
        assert!(matches!(
            validate_fat_label("WINPLAY-SETUP"),
            Err(LabelError::TooLong { len: 13, .. })
        ));
        assert!(validate_fat_label("A.B").is_err());
    }
}
