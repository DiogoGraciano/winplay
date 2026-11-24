//! Arquivo `winplay.marker`, gravado em cada partição da instalação (spec, seção 3).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::partition::Role;

pub const MARKER_FILE: &str = "winplay.marker";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub install_id: Uuid,
    pub role: Role,
    pub partuuid: Uuid,
    /// `false` numa ESP existente: o `uninstall` apaga o marcador, nunca a partição.
    pub criado_por_winplay: bool,
}

impl Marker {
    pub fn to_json(&self) -> String {
        // Serializar uma struct só com strings e bool não falha.
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape_matches_spec() {
        let marker = Marker {
            install_id: Uuid::from_u128(1),
            role: Role::Setup,
            partuuid: Uuid::from_u128(2),
            criado_por_winplay: true,
        };
        assert_eq!(
            marker.to_json(),
            r#"{"install_id":"00000000-0000-0000-0000-000000000001","role":"setup","partuuid":"00000000-0000-0000-0000-000000000002","criado_por_winplay":true}"#
        );
        let back: Marker = serde_json::from_str(&marker.to_json()).unwrap();
        assert_eq!(back, marker);
    }
}
