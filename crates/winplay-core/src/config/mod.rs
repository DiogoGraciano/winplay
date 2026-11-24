//! `winplay.yaml`: schema, carregamento e validação estática (spec, seção 4).
//!
//! O YAML é a única fonte de verdade. Os nomes dos campos seguem a spec, em português.

mod duration;
mod validate;

pub use duration::Duration;
pub use validate::{MIN_TARGET, validate};

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winplay_proto::ByteSize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub alvo: Alvo,
    pub windows: Windows,
    #[serde(default)]
    pub debloat: Debloat,
    #[serde(default)]
    pub apps: Vec<App>,
    #[serde(default)]
    pub jogos: Vec<Jogo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biblioteca: Option<Biblioteca>,
    #[serde(default)]
    pub sessao: Sessao,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alvo {
    pub disco: String,
    pub modo: Modo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub particao: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamanho: Option<ByteSize>,
    pub esp: EspMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Modo {
    EspacoLivre,
    ParticaoExistente,
    DiscoInteiro,
}

impl Modo {
    pub const fn as_str(self) -> &'static str {
        match self {
            Modo::EspacoLivre => "espaco-livre",
            Modo::ParticaoExistente => "particao-existente",
            Modo::DiscoInteiro => "disco-inteiro",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EspMode {
    Nova,
    Existente,
}

impl EspMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            EspMode::Nova => "nova",
            EspMode::Existente => "existente",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Windows {
    pub iso: PathBuf,
    pub edicao: String,
    #[serde(default = "default_idioma")]
    pub idioma: String,
    #[serde(default = "default_idioma")]
    pub teclado: String,
    #[serde(default = "default_fuso")]
    pub fuso: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chave: Option<String>,
    pub usuario: String,
    #[serde(default)]
    pub senha: Senha,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computador: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rede: Option<Rede>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drivers: Option<PathBuf>,
}

fn default_idioma() -> String {
    "pt-BR".into()
}

fn default_fuso() -> String {
    "E. South America Standard Time".into()
}

/// A senha nunca fica no YAML: ou é pedida na hora, ou é vazia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Senha {
    #[default]
    Prompt,
    Vazia,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rede {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi: Option<Wifi>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wifi {
    pub ssid: String,
    #[serde(default)]
    pub senha: Senha,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Debloat {
    #[serde(default)]
    pub perfil: Perfil,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manter: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remover: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Perfil {
    Minimo,
    #[default]
    Gamer,
    Agressivo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum App {
    Winget(WingetApp),
    Url(UrlApp),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WingetApp {
    pub winget: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UrlApp {
    pub url: String,
    pub sha256: String,
    /// Linha de argumentos do instalador, repassada como está.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Jogo {
    pub nome: String,
    pub steam_id: u32,
    pub processo: String,
    #[serde(default)]
    pub autostart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Biblioteca {
    /// `criar` ou `/dev/disk/by-partuuid/...`.
    pub particao: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamanho: Option<ByteSize>,
}

impl Biblioteca {
    pub fn criar(&self) -> bool {
        self.particao == "criar"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sessao {
    #[serde(default)]
    pub retorno: Retorno,
    #[serde(default)]
    pub shell: Shell,
    #[serde(default = "default_validade")]
    pub validade: Duration,
}

impl Default for Sessao {
    fn default() -> Self {
        Self {
            retorno: Retorno::default(),
            shell: Shell::default(),
            validade: default_validade(),
        }
    }
}

fn default_validade() -> Duration {
    Duration::from_secs(30 * 60)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Retorno {
    #[default]
    Reboot,
    Hibernate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shell {
    #[default]
    Desktop,
    SteamBigpicture,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("não foi possível ler {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} é inválido: {message}")]
    Parse { path: PathBuf, message: String },
}

impl Config {
    /// Lê o YAML sem validar regras além do schema.
    pub fn parse(yaml: &str) -> Result<Self, String> {
        serde_saphyr::from_str(yaml).map_err(|e| e.to_string())
    }

    /// Lê o arquivo e resolve `~/` e caminhos relativos ao diretório do arquivo.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let mut config = Self::parse(&text).map_err(|message| ConfigError::Parse {
            path: path.to_path_buf(),
            message,
        })?;
        let base = path.parent().unwrap_or(Path::new("."));
        let home = std::env::var_os("HOME").map(PathBuf::from);
        config.resolve_paths(base, home.as_deref());
        Ok(config)
    }

    pub fn resolve_paths(&mut self, base: &Path, home: Option<&Path>) {
        let resolve = |p: &Path| -> PathBuf {
            if let (Ok(rest), Some(home)) = (p.strip_prefix("~"), home) {
                home.join(rest)
            } else if p.is_relative() {
                base.join(p)
            } else {
                p.to_path_buf()
            }
        };
        self.windows.iso = resolve(&self.windows.iso);
        if let Some(drivers) = &self.windows.drivers {
            self.windows.drivers = Some(resolve(drivers));
        }
    }
}

/// `~/.config/winplay/winplay.yaml`, respeitando `XDG_CONFIG_HOME`.
pub fn default_config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("winplay").join("winplay.yaml")
}

/// Exemplo completo, o mesmo de `examples/winplay.yaml`.
pub const EXAMPLE: &str = include_str!("../../../../examples/winplay.yaml");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_parses_and_is_valid() {
        let config = Config::parse(EXAMPLE).expect("exemplo precisa ser lido");
        assert_eq!(config.alvo.modo, Modo::EspacoLivre);
        assert_eq!(config.sessao.validade, Duration::from_secs(1800));
        let issues = validate(&config);
        assert!(issues.is_empty(), "{issues:#?}");
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let yaml = EXAMPLE.replace("  esp: nova", "  esp: nova\n  espp: nova");
        assert!(Config::parse(&yaml).is_err());
    }

    #[test]
    fn defaults_apply() {
        let yaml = r#"
alvo: { disco: /dev/disk/by-id/x, modo: disco-inteiro, esp: nova }
windows: { iso: w.iso, edicao: Windows 11 Pro, usuario: jogador }
"#;
        let config = Config::parse(yaml).unwrap();
        assert_eq!(config.windows.idioma, "pt-BR");
        assert_eq!(config.windows.senha, Senha::Prompt);
        assert_eq!(config.debloat.perfil, Perfil::Gamer);
        assert_eq!(config.sessao.retorno, Retorno::Reboot);
    }

    #[test]
    fn apps_accept_both_forms() {
        let url_app = format!(
            "apps:\n  - url: https://example.com/x.exe\n    sha256: {}\n    args: /S\n",
            "a".repeat(64)
        );
        let yaml = EXAMPLE.replace("apps:\n", &url_app);
        let config = Config::parse(&yaml).unwrap();
        assert!(config.apps.iter().any(|a| matches!(a, App::Url(_))));
        assert!(config.apps.iter().any(|a| matches!(a, App::Winget(_))));
    }

    #[test]
    fn resolves_paths() {
        let mut config = Config::parse(EXAMPLE).unwrap();
        config.windows.iso = "~/w.iso".into();
        config.windows.drivers = Some("drivers".into());
        config.resolve_paths(Path::new("/cfg"), Some(Path::new("/home/u")));
        assert_eq!(config.windows.iso, Path::new("/home/u/w.iso"));
        assert_eq!(
            config.windows.drivers.as_deref(),
            Some(Path::new("/cfg/drivers"))
        );
    }
}
