//! Valores do formulário do assistente e a conversão de e para `Config`.
//!
//! Tudo aqui é puro (sem GPUI), para ser testado sem janela.

use std::path::{Path, PathBuf};

use winplay_core::config::{
    Alvo, App, Biblioteca, Config, Debloat, EspMode, Jogo, Modo, Perfil, Rede, Retorno, Senha,
    Sessao, Shell, Wifi, Windows, WingetApp,
};
use winplay_proto::ByteSize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryChoice {
    Nenhuma,
    /// Tamanho digitado (`300G`); vazio usa o padrão do core.
    Criar(String),
    /// `/dev/disk/by-partuuid/...`
    Existente(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormValues {
    pub disco: String,
    pub modo: Modo,
    pub particao: String,
    pub tamanho: String,
    pub esp: EspMode,
    pub iso: String,
    pub edicao: String,
    pub idioma: String,
    pub teclado: String,
    pub fuso: String,
    pub chave: String,
    pub usuario: String,
    pub senha: Senha,
    pub computador: String,
    pub wifi_ssid: String,
    pub wifi_aberta: bool,
    pub drivers: String,
    pub perfil: Perfil,
    pub manter: String,
    pub remover: String,
    pub apps_winget: String,
    pub jogos: Vec<Jogo>,
    pub biblioteca: LibraryChoice,
    pub retorno: Retorno,
    pub shell: Shell,
}

/// Lista separada por vírgulas ou quebras de linha, sem itens vazios.
pub fn split_list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn opt(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_string())
}

impl FormValues {
    pub fn from_config(config: &Config) -> Self {
        let apps_winget = config
            .apps
            .iter()
            .filter_map(|a| match a {
                App::Winget(w) => Some(w.winget.clone()),
                App::Url(_) => None,
            })
            .collect::<Vec<_>>()
            .join(", ");
        let wifi = config.windows.rede.as_ref().and_then(|r| r.wifi.as_ref());
        Self {
            disco: config.alvo.disco.clone(),
            modo: config.alvo.modo,
            particao: config.alvo.particao.clone().unwrap_or_default(),
            tamanho: config
                .alvo
                .tamanho
                .map(|s| s.to_string())
                .unwrap_or_default(),
            esp: config.alvo.esp,
            iso: config.windows.iso.display().to_string(),
            edicao: config.windows.edicao.clone(),
            idioma: config.windows.idioma.clone(),
            teclado: config.windows.teclado.clone(),
            fuso: config.windows.fuso.clone(),
            chave: config.windows.chave.clone().unwrap_or_default(),
            usuario: config.windows.usuario.clone(),
            senha: config.windows.senha,
            computador: config.windows.computador.clone().unwrap_or_default(),
            wifi_ssid: wifi.map(|w| w.ssid.clone()).unwrap_or_default(),
            wifi_aberta: wifi.is_some_and(|w| w.senha == Senha::Vazia),
            drivers: config
                .windows
                .drivers
                .as_ref()
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
            perfil: config.debloat.perfil,
            manter: config.debloat.manter.join(", "),
            remover: config.debloat.remover.join(", "),
            apps_winget,
            jogos: config.jogos.clone(),
            biblioteca: match &config.biblioteca {
                None => LibraryChoice::Nenhuma,
                Some(b) if b.criar() => {
                    LibraryChoice::Criar(b.tamanho.map(|s| s.to_string()).unwrap_or_default())
                }
                Some(b) => LibraryChoice::Existente(b.particao.clone()),
            },
            retorno: config.sessao.retorno,
            shell: config.sessao.shell,
        }
    }

    /// `base` fornece o que o assistente não edita (apps por URL, validade da sessão).
    pub fn to_config(&self, base: &Config) -> Result<Config, String> {
        let tamanho = match opt(&self.tamanho) {
            Some(t) => Some(
                t.parse::<ByteSize>()
                    .map_err(|e| format!("tamanho `{t}` inválido: {e}"))?,
            ),
            None => None,
        };
        let biblioteca = match &self.biblioteca {
            LibraryChoice::Nenhuma => None,
            LibraryChoice::Criar(size) => Some(Biblioteca {
                particao: "criar".into(),
                tamanho: match opt(size) {
                    Some(s) => Some(
                        s.parse::<ByteSize>()
                            .map_err(|e| format!("tamanho da biblioteca `{s}` inválido: {e}"))?,
                    ),
                    None => None,
                },
            }),
            LibraryChoice::Existente(path) => Some(Biblioteca {
                particao: path.trim().to_string(),
                tamanho: None,
            }),
        };
        let mut apps: Vec<App> = split_list(&self.apps_winget)
            .into_iter()
            .map(|winget| App::Winget(WingetApp { winget }))
            .collect();
        apps.extend(
            base.apps
                .iter()
                .filter(|a| matches!(a, App::Url(_)))
                .cloned(),
        );
        let rede = opt(&self.wifi_ssid).map(|ssid| Rede {
            wifi: Some(Wifi {
                ssid,
                senha: if self.wifi_aberta {
                    Senha::Vazia
                } else {
                    Senha::Prompt
                },
            }),
        });
        Ok(Config {
            alvo: Alvo {
                disco: self.disco.trim().to_string(),
                modo: self.modo,
                particao: opt(&self.particao),
                tamanho,
                esp: self.esp,
            },
            windows: Windows {
                iso: PathBuf::from(self.iso.trim()),
                edicao: self.edicao.trim().to_string(),
                idioma: self.idioma.trim().to_string(),
                teclado: self.teclado.trim().to_string(),
                fuso: self.fuso.trim().to_string(),
                chave: opt(&self.chave),
                usuario: self.usuario.trim().to_string(),
                senha: self.senha,
                computador: opt(&self.computador),
                rede,
                drivers: opt(&self.drivers).map(PathBuf::from),
            },
            debloat: Debloat {
                perfil: self.perfil,
                manter: split_list(&self.manter),
                remover: split_list(&self.remover),
            },
            apps,
            jogos: self.jogos.clone(),
            biblioteca,
            sessao: Sessao {
                retorno: self.retorno,
                shell: self.shell,
                validade: base.sessao.validade,
            },
        })
    }
}

/// Aviso antes de sobrescrever: o arquivo existe e mudou desde que a GUI o leu.
pub fn needs_overwrite_warning(loaded: Option<&str>, current: Option<&str>) -> bool {
    match (loaded, current) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(a), Some(b)) => a != b,
    }
}

pub fn render_yaml(config: &Config) -> Result<String, String> {
    serde_saphyr::to_string(config).map_err(|e| e.to_string())
}

/// Grava o YAML (criando a pasta) e devolve o hash do que ficou no disco.
pub fn save_yaml(path: &Path, config: &Config) -> Result<String, String> {
    let text = render_yaml(config)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(crate::env::hash_bytes(text.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use winplay_core::config::{EXAMPLE, validate};

    fn example() -> Config {
        Config::parse(EXAMPLE).expect("exemplo")
    }

    #[test]
    fn form_roundtrips_the_example() {
        let config = example();
        let form = FormValues::from_config(&config);
        let back = form.to_config(&config).expect("conversão");
        assert_eq!(back, config);
        assert!(validate(&back).is_empty());
    }

    #[test]
    fn yaml_roundtrips() {
        let config = example();
        let yaml = render_yaml(&config).expect("yaml");
        assert_eq!(Config::parse(&yaml).expect("relê"), config);
    }

    #[test]
    fn wifi_and_library_are_mapped() {
        let base = example();
        let mut form = FormValues::from_config(&base);
        form.wifi_ssid = "MinhaRede".into();
        form.biblioteca = LibraryChoice::Existente("/dev/disk/by-partuuid/abc".into());
        form.tamanho = "150G".into();
        let c = form.to_config(&base).expect("conversão");
        let wifi = c.windows.rede.and_then(|r| r.wifi).expect("wifi");
        assert_eq!(
            (wifi.ssid.as_str(), wifi.senha),
            ("MinhaRede", Senha::Prompt)
        );
        assert_eq!(c.alvo.tamanho, Some(ByteSize::gib(150)));
        assert!(!c.biblioteca.expect("biblioteca").criar());
    }

    #[test]
    fn bad_size_is_reported() {
        let base = example();
        let mut form = FormValues::from_config(&base);
        form.tamanho = "muito".into();
        assert!(form.to_config(&base).is_err());
    }

    #[test]
    fn url_apps_survive_editing() {
        let url_app = format!(
            "apps:\n  - url: https://example.com/x.exe\n    sha256: {}\n",
            "a".repeat(64)
        );
        let base = Config::parse(&EXAMPLE.replace("apps:\n", &url_app)).expect("config");
        let mut form = FormValues::from_config(&base);
        form.apps_winget = "Valve.Steam".into();
        let c = form.to_config(&base).expect("conversão");
        assert_eq!(c.apps.len(), 2);
        assert!(c.apps.iter().any(|a| matches!(a, App::Url(_))));
    }

    #[test]
    fn list_splitting() {
        assert_eq!(split_list(" a, b\n\nc ,"), ["a", "b", "c"]);
        assert!(split_list("  ").is_empty());
    }

    #[test]
    fn overwrite_warning_rules() {
        assert!(!needs_overwrite_warning(None, None), "arquivo novo");
        assert!(!needs_overwrite_warning(Some("a"), Some("a")), "igual");
        assert!(needs_overwrite_warning(Some("a"), Some("b")), "mudou fora");
        assert!(needs_overwrite_warning(None, Some("b")), "apareceu fora");
        assert!(!needs_overwrite_warning(Some("a"), None), "foi apagado");
    }

    #[test]
    fn save_writes_and_returns_the_hash_of_the_file() {
        let dir = std::env::temp_dir().join(format!("winplay-gui-test-{}", std::process::id()));
        let path = dir.join("sub").join("winplay.yaml");
        let hash = save_yaml(&path, &example()).expect("salvar");
        assert_eq!(crate::env::file_hash(&path), Some(hash));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
