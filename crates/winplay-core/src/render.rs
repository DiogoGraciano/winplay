//! Payload do Windows: o que vai para `X:\winplay\` no WinPE (spec, seções 7 e 8).
//!
//! Nenhum valor do YAML é interpolado em script. Os scripts (`deploy.cmd`,
//! `provision.ps1`, ...) são estáticos e leem `winplay.json` e `install_id.txt`.
//! Só o `unattend.xml` e o `wifi.xml` são templates, com escape de XML.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use minijinja::{AutoEscape, Environment, context};
use serde::Serialize;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::config::{App, Config, Perfil, Shell};

macro_rules! template {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../../templates/windows/", $name)).as_slice(),
        )
    };
}

/// Scripts e listas copiados como estão (BOM e CRLF preservados).
const STATIC_FILES: &[(&str, &[u8])] = &[
    template!("deploy.cmd"),
    template!("provision.ps1"),
    template!("launcher.ps1"),
    template!("update-guard.ps1"),
    template!("debloat-minimo.txt"),
    template!("debloat-gamer.txt"),
    template!("debloat-agressivo.txt"),
    template!("debloat-keep.txt"),
];
const STARTNET: &[u8] = include_bytes!("../../../templates/windows/startnet.cmd");
const UNATTEND: &str = include_str!("../../../templates/windows/unattend.xml.j2");
const WIFI: &str = include_str!("../../../templates/windows/wifi.xml.j2");
const DEBLOAT_KEEP: &str = include_str!("../../../templates/windows/debloat-keep.txt");
const DEBLOAT_MINIMO: &str = include_str!("../../../templates/windows/debloat-minimo.txt");
const DEBLOAT_GAMER: &str = include_str!("../../../templates/windows/debloat-gamer.txt");
const DEBLOAT_AGRESSIVO: &str = include_str!("../../../templates/windows/debloat-agressivo.txt");

/// Resultado efetivo do debloat para exibição na interface (mesmas regras do `provision.ps1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebloatPreview {
    /// Pacotes que serão efetivamente removidos (perfil + `remover`, sem `manter` nem lista branca).
    pub removed: Vec<String>,
    /// Pacotes salvos explicitamente pelo usuário em `manter`.
    pub kept_user: Vec<String>,
    /// Lista branca protegida (`debloat-keep.txt`) — nunca removida.
    pub kept_protected: Vec<String>,
}

fn parse_debloat_list(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// Matching estilo PowerShell `-like` (curinga `*`, sem distinção de maiúsculas).
fn wildcard_matches(pattern: &str, text: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let t = text.to_ascii_lowercase();
    if !p.contains('*') {
        return p == t;
    }
    let parts: Vec<&str> = p.split('*').collect();
    let mut rest = t.as_str();
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 {
            let Some(after) = rest.strip_prefix(part) else {
                return false;
            };
            rest = after;
        } else if idx == parts.len() - 1 {
            return rest.ends_with(part);
        } else if let Some(pos) = rest.find(part) {
            rest = &rest[pos + part.len()..];
        } else {
            return false;
        }
    }
    true
}

/// Pacotes que o perfil selecionado remove por padrão (cumulativo: gamer inclui mínimo; agressivo inclui todos).
pub fn debloat_profile_packages(perfil: Perfil) -> Vec<String> {
    let mut out = parse_debloat_list(DEBLOAT_MINIMO);
    if matches!(perfil, Perfil::Gamer | Perfil::Agressivo) {
        out.extend(parse_debloat_list(DEBLOAT_GAMER));
    }
    if matches!(perfil, Perfil::Agressivo) {
        out.extend(parse_debloat_list(DEBLOAT_AGRESSIVO));
    }
    out
}

/// Pacotes opcionais removíveis que ainda não fazem parte do perfil escolhido.
pub fn debloat_extra_removable(perfil: Perfil) -> Vec<String> {
    let current = debloat_profile_packages(perfil);
    debloat_profile_packages(Perfil::Agressivo)
        .into_iter()
        .filter(|pkg| !current.iter().any(|c| c.eq_ignore_ascii_case(pkg)))
        .collect()
}

/// Calcula exatamente o que será removido e mantido com as regras de `debloat-keep.txt`.
pub fn debloat_preview(perfil: Perfil, manter: &[String], remover: &[String]) -> DebloatPreview {
    let protected = parse_debloat_list(DEBLOAT_KEEP);
    let mut candidates = debloat_profile_packages(perfil);
    for r in remover {
        let r = r.trim();
        if !r.is_empty() && !candidates.iter().any(|c| c.eq_ignore_ascii_case(r)) {
            candidates.push(r.to_string());
        }
    }
    let kept_user: Vec<String> = manter
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let removed = candidates
        .into_iter()
        .filter(|pkg| {
            let is_protected = protected.iter().any(|pat| wildcard_matches(pat, pkg));
            let is_kept = kept_user.iter().any(|pat| wildcard_matches(pat, pkg));
            !is_protected && !is_kept
        })
        .collect();
    DebloatPreview {
        removed,
        kept_user,
        kept_protected: protected,
    }
}

/// Senhas digitadas na hora. Somem da memória quando saem de escopo (`zeroize`).
#[derive(Default)]
pub struct Secrets {
    pub senha: Option<Zeroizing<String>>,
    pub wifi_senha: Option<Zeroizing<String>>,
}

pub struct RenderInput<'a> {
    pub config: &'a Config,
    pub install_id: Uuid,
    pub tem_games: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
    #[error("falha ao renderizar {0}: {1}")]
    Template(&'static str, String),
    #[error("a senha do Wi-Fi não foi informada")]
    WifiPasswordMissing,
    #[error("a senha do Windows não foi informada")]
    PasswordMissing,
}

fn io_ctx(context: impl Into<String>) -> impl FnOnce(io::Error) -> RenderError {
    let context = context.into();
    move |source| RenderError::Io { context, source }
}

/// `winplay.json`, versão 1. Formato combinado com os scripts do Windows.
#[derive(Debug, Serialize)]
pub struct WinplayJson<'a> {
    pub versao: u32,
    pub install_id: String,
    pub canal: &'static str,
    pub tem_games: bool,
    pub usuario: &'a str,
    pub senha_vazia: bool,
    pub wifi: bool,
    pub debloat: DebloatJson<'a>,
    pub apps: Vec<serde_json::Value>,
    pub jogos: Vec<serde_json::Value>,
    pub sessao: SessaoJson,
}

#[derive(Debug, Serialize)]
pub struct DebloatJson<'a> {
    pub perfil: &'static str,
    pub manter: &'a [String],
    pub remover: &'a [String],
}

#[derive(Debug, Serialize)]
pub struct SessaoJson {
    pub shell: &'static str,
    pub validade_segundos: u64,
}

pub fn canal(tem_games: bool) -> &'static str {
    if tem_games {
        "G:\\winplay\\"
    } else {
        "C:\\winplay\\"
    }
}

pub fn winplay_json<'a>(input: &RenderInput<'a>) -> WinplayJson<'a> {
    let c = input.config;
    WinplayJson {
        versao: 1,
        install_id: input.install_id.to_string(),
        canal: canal(input.tem_games),
        tem_games: input.tem_games,
        usuario: &c.windows.usuario,
        senha_vazia: c.windows.senha == crate::config::Senha::Vazia,
        wifi: wifi_ssid(c).is_some(),
        debloat: DebloatJson {
            perfil: match c.debloat.perfil {
                Perfil::Minimo => "minimo",
                Perfil::Gamer => "gamer",
                Perfil::Agressivo => "agressivo",
            },
            manter: &c.debloat.manter,
            remover: &c.debloat.remover,
        },
        apps: c
            .apps
            .iter()
            .map(|a| match a {
                App::Winget(w) => serde_json::json!({ "winget": w.winget }),
                App::Url(u) => serde_json::json!({ "url": u.url, "sha256": u.sha256.to_lowercase(), "args": u.args }),
            })
            .collect(),
        jogos: c
            .jogos
            .iter()
            .map(|j| {
                serde_json::json!({ "nome": j.nome, "steam_id": j.steam_id, "processo": j.processo, "autostart": j.autostart })
            })
            .collect(),
        sessao: SessaoJson {
            shell: match c.sessao.shell {
                Shell::Desktop => "desktop",
                Shell::SteamBigpicture => "steam-bigpicture",
            },
            validade_segundos: c.sessao.validade.as_secs(),
        },
    }
}

fn wifi_ssid(c: &Config) -> Option<&str> {
    c.windows
        .rede
        .as_ref()?
        .wifi
        .as_ref()
        .map(|w| w.ssid.as_str())
}

/// Layout de teclado no formato do `InputLocale`. Códigos já em hex passam direto.
pub fn input_locale(teclado: &str) -> String {
    let known = [
        ("pt-BR", "0416:00010416"), // ABNT2
        ("pt-PT", "0816:00000816"),
        ("en-US", "0409:00000409"),
        ("en-GB", "0809:00000809"),
        ("es-ES", "0c0a:0000040a"),
        ("es-MX", "080a:0000080a"),
        ("fr-FR", "040c:0000040c"),
        ("de-DE", "0407:00000407"),
        ("it-IT", "0410:00000410"),
    ];
    known
        .iter()
        .find(|(tag, _)| tag.eq_ignore_ascii_case(teclado))
        .map(|(_, code)| (*code).to_string())
        .unwrap_or_else(|| teclado.to_string())
}

/// Senha no formato do unattend com `PlainText=false`: Base64 de UTF-16LE(senha + "Password").
pub fn unattend_password(senha: &str) -> Zeroizing<String> {
    let mut bytes = Zeroizing::new(Vec::new());
    for unit in senha.encode_utf16().chain("Password".encode_utf16()) {
        bytes.extend(unit.to_le_bytes());
    }
    Zeroizing::new(base64(&bytes))
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn env() -> Environment<'static> {
    let mut env = Environment::new();
    // Os templates terminam em .j2; o escape de XML é forçado em vez de inferido.
    env.set_auto_escape_callback(|_| AutoEscape::Html);
    env.set_undefined_behavior(minijinja::UndefinedBehavior::Strict);
    env
}

pub fn render_unattend(
    config: &Config,
    secrets: &Secrets,
) -> Result<Zeroizing<String>, RenderError> {
    let w = &config.windows;
    let senha_b64 = match (w.senha, &secrets.senha) {
        (crate::config::Senha::Vazia, _) => Zeroizing::new(String::new()),
        (crate::config::Senha::Prompt, Some(s)) => unattend_password(s),
        (crate::config::Senha::Prompt, None) => return Err(RenderError::PasswordMissing),
    };
    let ctx = context! {
        computador => w.computador.clone().unwrap_or_default(),
        chave => w.chave.clone().unwrap_or_default(),
        fuso => &w.fuso,
        idioma => &w.idioma,
        teclado => input_locale(&w.teclado),
        usuario => &w.usuario,
        senha_b64 => senha_b64.as_str(),
        wifi => wifi_ssid(config).is_some(),
    };
    env()
        .render_named_str("unattend.xml.j2", UNATTEND, ctx)
        .map(Zeroizing::new)
        .map_err(|e| RenderError::Template("unattend.xml", e.to_string()))
}

pub fn render_wifi(ssid: &str, senha: &str) -> Result<Zeroizing<String>, RenderError> {
    env()
        .render_named_str(
            "wifi.xml.j2",
            WIFI,
            context! { ssid => ssid, senha => senha },
        )
        .map(Zeroizing::new)
        .map_err(|e| RenderError::Template("wifi.xml", e.to_string()))
}

fn mkdir_private(path: &Path) -> Result<(), RenderError> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(io_ctx(format!("criando {}", path.display())))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), RenderError> {
    let mut f = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(io_ctx(format!("gravando {}", path.display())))?;
    f.write_all(bytes)
        .map_err(io_ctx(format!("gravando {}", path.display())))
}

/// Gera o payload em `out` (`startnet.cmd` e `winplay/`). O diretório fica 0700 e os
/// arquivos 0600, porque há senha neles; quem chama apaga depois de usar.
pub fn render(input: &RenderInput<'_>, secrets: &Secrets, out: &Path) -> Result<(), RenderError> {
    let config = input.config;
    let wp = out.join("winplay");
    mkdir_private(&wp)?;
    write_file(&out.join("startnet.cmd"), STARTNET)?;
    for (name, bytes) in STATIC_FILES {
        write_file(&wp.join(name), bytes)?;
    }
    write_file(
        &wp.join("install_id.txt"),
        format!("{}\r\n", input.install_id).as_bytes(),
    )?;
    write_file(
        &wp.join("tem_games.txt"),
        if input.tem_games { b"1\r\n" } else { b"0\r\n" },
    )?;
    let json = serde_json::to_string_pretty(&winplay_json(input)).unwrap_or_default();
    write_file(&wp.join("winplay.json"), json.as_bytes())?;
    write_file(
        &wp.join("unattend.xml"),
        render_unattend(config, secrets)?.as_bytes(),
    )?;

    let secret = wp.join("secret");
    if let Some(senha) = secrets.senha.as_ref().filter(|s| !s.is_empty()) {
        mkdir_private(&secret)?;
        write_file(&secret.join("autologon.secret"), senha.as_bytes())?;
    }
    if let Some(ssid) = wifi_ssid(config) {
        let senha = secrets
            .wifi_senha
            .as_ref()
            .ok_or(RenderError::WifiPasswordMissing)?;
        mkdir_private(&secret)?;
        write_file(
            &secret.join("wifi.xml"),
            render_wifi(ssid, senha)?.as_bytes(),
        )?;
    }
    if let Some(drivers) = &config.windows.drivers {
        copy_drivers(drivers, &wp.join("drivers"))?;
    }
    Ok(())
}

fn copy_drivers(from: &Path, to: &Path) -> Result<(), RenderError> {
    mkdir_private(to)?;
    for entry in fs::read_dir(from).map_err(io_ctx(format!("lendo {}", from.display())))? {
        let entry = entry.map_err(io_ctx(format!("lendo {}", from.display())))?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_drivers(&src, &dst)?;
        } else if src.is_file() {
            fs::copy(&src, &dst).map_err(io_ctx(format!("copiando {}", src.display())))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::config::{Config, EXAMPLE, Rede, Wifi};

    fn secrets(senha: &str) -> Secrets {
        Secrets {
            senha: Some(Zeroizing::new(senha.into())),
            wifi_senha: Some(Zeroizing::new("s3nh&<wifi>".into())),
        }
    }

    #[test]
    fn unattend_password_matches_windows_encoding() {
        // Valor conhecido: o Windows SIM codifica "abc" assim.
        assert_eq!(
            unattend_password("abc").as_str(),
            "YQBiAGMAUABhAHMAcwB3AG8AcgBkAA=="
        );
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
    }

    #[test]
    fn renders_the_payload() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::parse(EXAMPLE).unwrap();
        config.windows.rede = Some(Rede {
            wifi: Some(Wifi {
                ssid: "Casa & <Cia>".into(),
                senha: crate::config::Senha::Prompt,
            }),
        });
        let input = RenderInput {
            config: &config,
            install_id: Uuid::from_u128(1),
            tem_games: true,
        };
        render(&input, &secrets("abc"), dir.path()).unwrap();

        let wp = dir.path().join("winplay");
        for name in [
            "deploy.cmd",
            "provision.ps1",
            "launcher.ps1",
            "update-guard.ps1",
            "unattend.xml",
            "winplay.json",
        ] {
            assert!(wp.join(name).exists(), "{name}");
        }
        assert!(dir.path().join("startnet.cmd").exists());
        assert_eq!(
            fs::read_to_string(wp.join("install_id.txt")).unwrap(),
            "00000000-0000-0000-0000-000000000001\r\n"
        );
        assert_eq!(
            fs::read_to_string(wp.join("tem_games.txt")).unwrap(),
            "1\r\n"
        );

        // Os scripts vão byte a byte: o BOM do .ps1 continua lá.
        assert_eq!(
            &fs::read(wp.join("provision.ps1")).unwrap()[..3],
            b"\xEF\xBB\xBF"
        );

        let unattend = fs::read_to_string(wp.join("unattend.xml")).unwrap();
        assert!(unattend.contains("YQBiAGMAUABhAHMAcwB3AG8AcgBkAA=="));
        assert!(
            !unattend.contains(">abc<"),
            "a senha não aparece em texto puro"
        );
        assert!(unattend.contains("<InputLocale>0416:00010416</InputLocale>"));
        assert!(unattend.contains("netsh wlan add profile"));

        let wifi = fs::read_to_string(wp.join("secret/wifi.xml")).unwrap();
        assert!(wifi.contains("Casa &amp; &lt;Cia&gt;"), "{wifi}");
        assert!(wifi.contains("s3nh&amp;&lt;wifi&gt;"), "{wifi}");
        assert_eq!(
            fs::read_to_string(wp.join("secret/autologon.secret")).unwrap(),
            "abc"
        );
        let mode = fs::metadata(wp.join("secret/autologon.secret"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);

        let json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(wp.join("winplay.json")).unwrap()).unwrap();
        assert_eq!(json["canal"], "G:\\winplay\\");
        assert_eq!(json["apps"][0]["winget"], "Valve.Steam");
        assert_eq!(json["jogos"][0]["steam_id"], 578080);
        assert_eq!(json["sessao"]["validade_segundos"], 1800);
        assert_eq!(json["wifi"], true);
    }

    #[test]
    fn debloat_preview_respects_profiles_keep_and_whitelist() {
        let gamer = debloat_preview(
            Perfil::Gamer,
            &["Microsoft.YourPhone".into()],
            &[
                "Microsoft.DesktopAppInstaller".into(),
                "Microsoft.Paint".into(),
            ],
        );
        assert!(
            !gamer.removed.iter().any(|p| p == "Microsoft.YourPhone"),
            "manter preserva o pacote"
        );
        assert!(
            !gamer
                .removed
                .iter()
                .any(|p| p == "Microsoft.DesktopAppInstaller"),
            "lista branca nunca é removida"
        );
        assert!(
            gamer.removed.iter().any(|p| p == "Microsoft.Paint"),
            "remover extra entra na lista"
        );
        assert!(
            gamer.removed.iter().any(|p| p == "Microsoft.BingNews"),
            "gamer herda o perfil mínimo"
        );
        assert!(
            !gamer.kept_protected.is_empty()
                && gamer
                    .kept_protected
                    .iter()
                    .any(|p| p == "Microsoft.GamingServices")
        );
    }

    #[test]
    fn empty_password_writes_no_secret() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::parse(EXAMPLE).unwrap();
        config.windows.senha = crate::config::Senha::Vazia;
        let input = RenderInput {
            config: &config,
            install_id: Uuid::from_u128(1),
            tem_games: false,
        };
        render(&input, &Secrets::default(), dir.path()).unwrap();
        assert!(!dir.path().join("winplay/secret").exists());
        let unattend = fs::read_to_string(dir.path().join("winplay/unattend.xml")).unwrap();
        assert!(unattend.contains("<PlainText>true</PlainText>"));
        let json: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(dir.path().join("winplay/winplay.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(json["canal"], "C:\\winplay\\");
        assert_eq!(json["senha_vazia"], true);
    }

    #[test]
    fn missing_password_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::parse(EXAMPLE).unwrap();
        let input = RenderInput {
            config: &config,
            install_id: Uuid::from_u128(1),
            tem_games: false,
        };
        assert!(matches!(
            render(&input, &Secrets::default(), dir.path()),
            Err(RenderError::PasswordMissing)
        ));
    }
}
