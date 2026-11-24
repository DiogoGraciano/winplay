//! Caminhos estáveis de disco e partição (spec, seção 12, regra 2).

use uuid::Uuid;

pub const BY_ID: &str = "/dev/disk/by-id/";
pub const BY_PARTUUID: &str = "/dev/disk/by-partuuid/";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error(
        "`{0}` não é um caminho estável; use /dev/disk/by-id/... (nomes como /dev/nvme1n1 mudam entre boots)"
    )]
    NotById(String),
    #[error("`{0}` aponta para uma partição; `alvo.disco` precisa ser o disco inteiro")]
    PartitionLink(String),
    #[error("`{0}` não é um caminho /dev/disk/by-partuuid/<uuid>")]
    NotByPartuuid(String),
}

/// Confere que o caminho é `/dev/disk/by-id/<nome>` de um disco, não de uma partição.
pub fn check_disk_path(path: &str) -> Result<(), PathError> {
    let name = path
        .strip_prefix(BY_ID)
        .filter(|n| !n.is_empty() && !n.contains('/') && *n != "." && *n != "..")
        .ok_or_else(|| PathError::NotById(path.to_string()))?;
    let is_partition = name
        .rsplit_once("-part")
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if is_partition {
        return Err(PathError::PartitionLink(path.to_string()));
    }
    Ok(())
}

/// Links estáveis que o udev cria para discos de loop. Só valem para testes, com
/// `--allow-removable` (spec, seção 13: testes de integração com loop devices).
pub const LOOP_LINKS: [&str; 2] = ["/dev/disk/by-loop-inode/", "/dev/disk/by-loop-ref/"];

pub fn is_loop_path(path: &str) -> bool {
    LOOP_LINKS.iter().any(|p| {
        path.strip_prefix(p)
            .is_some_and(|n| !n.is_empty() && !n.contains('/') && n != "..")
    })
}

pub fn parse_partuuid_path(path: &str) -> Result<Uuid, PathError> {
    path.strip_prefix(BY_PARTUUID)
        .and_then(|u| Uuid::parse_str(u).ok())
        .ok_or_else(|| PathError::NotByPartuuid(path.to_string()))
}

pub fn partuuid_path(partuuid: &Uuid) -> String {
    format!("{BY_PARTUUID}{partuuid}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_paths() {
        assert!(check_disk_path("/dev/disk/by-id/nvme-Samsung_SSD_980_1TB_S64A").is_ok());
        assert!(matches!(
            check_disk_path("/dev/nvme1n1"),
            Err(PathError::NotById(_))
        ));
        assert!(matches!(
            check_disk_path("/dev/disk/by-id/nvme-X-part2"),
            Err(PathError::PartitionLink(_))
        ));
        assert!(check_disk_path("/dev/disk/by-id/../nvme0n1").is_err());
        assert!(check_disk_path("/dev/disk/by-id/").is_err());
    }

    #[test]
    fn partuuid_paths() {
        let u = Uuid::from_u128(7);
        assert_eq!(parse_partuuid_path(&partuuid_path(&u)), Ok(u));
        assert!(parse_partuuid_path("/dev/sda1").is_err());
        assert!(parse_partuuid_path("/dev/disk/by-partuuid/nope").is_err());
    }
}
