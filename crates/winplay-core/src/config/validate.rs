//! Validações que só dependem do YAML. As que dependem do sistema (disco, ISO,
//! hardware) ficam no planner.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use winplay_proto::{ByteSize, paths};

use super::{App, Config, EspMode, Modo};
use crate::issue::Issue;

/// Tamanho mínimo da GAMEWIN (spec, seção 3).
pub const MIN_TARGET: ByteSize = ByteSize::gib(64);

#[allow(clippy::unwrap_used)] // expressões fixas, cobertas pelos testes
static RE_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Z0-9]{5}-){4}[A-Z0-9]{5}$").unwrap());
#[allow(clippy::unwrap_used)]
static RE_LOCALE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z]{2,3}(-[A-Za-z]{2,4})?(-[A-Z]{2})?$").unwrap());
#[allow(clippy::unwrap_used)]
static RE_KEYBOARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-z]{2,3}(-[A-Za-z]{2,4})?(-[A-Z]{2})?|[0-9A-Fa-f]{4}:[0-9A-Fa-f]{8})$")
        .unwrap()
});
#[allow(clippy::unwrap_used)]
static RE_GAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9_-]*$").unwrap());
#[allow(clippy::unwrap_used)]
static RE_HOST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9]([A-Za-z0-9-]{0,13}[A-Za-z0-9])?$").unwrap());
#[allow(clippy::unwrap_used)]
static RE_SHA256: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-fA-F]{64}$").unwrap());

/// Nomes que o Windows não aceita para conta local.
const RESERVED_USERS: &[&str] = &[
    "administrator",
    "administrador",
    "guest",
    "convidado",
    "defaultaccount",
    "wdagutilityaccount",
    "system",
    "none",
];

pub fn validate(config: &Config) -> Vec<Issue> {
    let mut issues = Vec::new();
    alvo(config, &mut issues);
    windows(config, &mut issues);
    lists(config, &mut issues);
    biblioteca(config, &mut issues);
    sessao(config, &mut issues);
    issues
}

fn alvo(config: &Config, issues: &mut Vec<Issue>) {
    let alvo = &config.alvo;
    if paths::is_loop_path(&alvo.disco) {
        issues.push(
            Issue::warning(
                "config.disco_loop",
                "`alvo.disco` é um disco de loop: só serve para testes e exige `--allow-removable`",
            )
            .field("alvo.disco"),
        );
    } else if let Err(e) = paths::check_disk_path(&alvo.disco) {
        issues.push(Issue::error("config.disco", e.to_string()).field("alvo.disco"));
    }
    match (alvo.modo, &alvo.particao) {
        (Modo::ParticaoExistente, None) => issues.push(
            Issue::error(
                "config.particao_ausente",
                "o modo `particao-existente` exige `alvo.particao`",
            )
            .field("alvo.particao"),
        ),
        (Modo::ParticaoExistente, Some(p)) => {
            if let Err(e) = paths::parse_partuuid_path(p) {
                issues.push(Issue::error("config.particao", e.to_string()).field("alvo.particao"));
            }
        }
        (_, Some(_)) => issues.push(
            Issue::error(
                "config.particao_sobrando",
                format!(
                    "`alvo.particao` só vale no modo `particao-existente`, não em `{}`",
                    alvo.modo.as_str()
                ),
            )
            .field("alvo.particao"),
        ),
        _ => {}
    }
    match (alvo.modo, alvo.tamanho) {
        (Modo::EspacoLivre, None) => issues.push(
            Issue::error(
                "config.tamanho_ausente",
                "o modo `espaco-livre` exige `alvo.tamanho`",
            )
            .field("alvo.tamanho"),
        ),
        (Modo::ParticaoExistente, Some(_)) => issues.push(
            Issue::warning(
                "config.tamanho_ignorado",
                "`alvo.tamanho` é ignorado no modo `particao-existente`: vale o tamanho da partição",
            )
            .field("alvo.tamanho"),
        ),
        _ => {}
    }
    if let Some(size) = alvo.tamanho
        && size < MIN_TARGET
    {
        issues.push(
            Issue::error(
                "config.tamanho_minimo",
                format!("`alvo.tamanho` é {size}; o mínimo é {MIN_TARGET}"),
            )
            .field("alvo.tamanho"),
        );
    }
    if alvo.modo == Modo::DiscoInteiro && alvo.esp == EspMode::Existente {
        issues.push(
            Issue::error(
                "config.esp_disco_inteiro",
                "`disco-inteiro` apaga a ESP do disco; use `alvo.esp: nova`",
            )
            .field("alvo.esp"),
        );
    }
}

fn windows(config: &Config, issues: &mut Vec<Issue>) {
    let w = &config.windows;
    if w.edicao.trim().is_empty() {
        issues.push(
            Issue::error("config.edicao", "`windows.edicao` está vazio").field("windows.edicao"),
        );
    }
    if !RE_LOCALE.is_match(&w.idioma) {
        issues.push(
            Issue::error(
                "config.idioma",
                format!("`{}` não é um código de idioma (ex.: pt-BR)", w.idioma),
            )
            .field("windows.idioma"),
        );
    }
    if !RE_KEYBOARD.is_match(&w.teclado) {
        issues.push(
            Issue::error(
                "config.teclado",
                format!(
                    "`{}` não é um layout de teclado (ex.: pt-BR ou 0416:00010416)",
                    w.teclado
                ),
            )
            .field("windows.teclado"),
        );
    }
    if w.fuso.trim().is_empty() {
        issues.push(Issue::error("config.fuso", "`windows.fuso` está vazio").field("windows.fuso"));
    }
    if let Some(key) = &w.chave
        && !RE_KEY.is_match(key)
    {
        issues.push(
            Issue::error(
                "config.chave",
                "`windows.chave` precisa ter o formato XXXXX-XXXXX-XXXXX-XXXXX-XXXXX, em maiúsculas",
            )
            .field("windows.chave"),
        );
    }
    if let Some(problem) = username_problem(&w.usuario) {
        issues.push(Issue::error("config.usuario", problem).field("windows.usuario"));
    }
    if let Some(host) = &w.computador
        && (!RE_HOST.is_match(host) || host.bytes().all(|b| b.is_ascii_digit()))
    {
        issues.push(
            Issue::error(
                "config.computador",
                format!(
                    "`{host}` não serve de nome de computador: até 15 letras, números e hífens, sem ser só números"
                ),
            )
            .field("windows.computador"),
        );
    }
    if let Some(wifi) = w.rede.as_ref().and_then(|r| r.wifi.as_ref())
        && (wifi.ssid.is_empty() || wifi.ssid.len() > 32)
    {
        issues.push(
            Issue::error("config.ssid", "o SSID precisa ter de 1 a 32 bytes")
                .field("windows.rede.wifi.ssid"),
        );
    }
}

fn username_problem(user: &str) -> Option<String> {
    if user.is_empty() {
        return Some("`windows.usuario` está vazio".into());
    }
    if user.chars().count() > 20 {
        return Some(format!(
            "`{user}` passa de 20 caracteres, o limite do Windows"
        ));
    }
    if user
        .chars()
        .any(|c| "\"/\\[]:;|=,+*?<>@".contains(c) || c.is_control())
    {
        return Some(format!(
            "`{user}` tem caracteres que o Windows não aceita em nome de conta"
        ));
    }
    if user.chars().all(|c| c == '.' || c == ' ') || user.ends_with('.') {
        return Some(format!(
            "`{user}` não pode terminar em ponto nem ser só pontos e espaços"
        ));
    }
    if RESERVED_USERS.contains(&user.to_lowercase().as_str()) {
        return Some(format!("`{user}` é um nome reservado do Windows"));
    }
    None
}

fn lists(config: &Config, issues: &mut Vec<Issue>) {
    for (i, app) in config.apps.iter().enumerate() {
        let field = format!("apps[{i}]");
        match app {
            App::Winget(a) => {
                if a.winget.trim().is_empty() || a.winget.contains(char::is_whitespace) {
                    issues.push(
                        Issue::error(
                            "config.winget",
                            format!("id do winget inválido: `{}`", a.winget),
                        )
                        .field(field),
                    );
                }
            }
            App::Url(a) => {
                if !a.url.starts_with("https://") {
                    issues.push(
                        Issue::error(
                            "config.app_url",
                            format!("`{}` precisa ser https://", a.url),
                        )
                        .field(field.clone()),
                    );
                }
                if !RE_SHA256.is_match(&a.sha256) {
                    issues.push(
                        Issue::error(
                            "config.app_sha256",
                            "o `sha256` precisa ter 64 dígitos hexadecimais",
                        )
                        .field(field),
                    );
                }
            }
        }
    }

    let mut names = HashSet::new();
    for (i, jogo) in config.jogos.iter().enumerate() {
        let field = format!("jogos[{i}]");
        if !RE_GAME.is_match(&jogo.nome) {
            issues.push(
                Issue::error(
                    "config.jogo_nome",
                    format!(
                        "`{}` não serve de nome de jogo: use minúsculas, números, `-` e `_` (é o argumento de `winplay play`)",
                        jogo.nome
                    ),
                )
                .field(format!("{field}.nome")),
            );
        }
        if !names.insert(jogo.nome.as_str()) {
            issues.push(
                Issue::error(
                    "config.jogo_repetido",
                    format!("o jogo `{}` aparece duas vezes", jogo.nome),
                )
                .field(format!("{field}.nome")),
            );
        }
        if jogo.steam_id == 0 {
            issues.push(
                Issue::error("config.steam_id", "`steam_id` não pode ser 0")
                    .field(format!("{field}.steam_id")),
            );
        }
        if jogo.processo.trim().is_empty() || jogo.processo.contains(['/', '\\']) {
            issues.push(
                Issue::error(
                    "config.processo",
                    "`processo` é só o nome do executável, sem caminho",
                )
                .field(format!("{field}.processo")),
            );
        } else if jogo.processo.to_lowercase().ends_with(".exe") {
            issues.push(
                Issue::warning(
                    "config.processo_exe",
                    format!(
                        "`{}`: escreva o processo sem `.exe` (o `Wait-Process` usa o nome sem extensão)",
                        jogo.processo
                    ),
                )
                .field(format!("{field}.processo")),
            );
        }
    }

    let manter: HashSet<_> = config.debloat.manter.iter().collect();
    for item in config.debloat.remover.iter().filter(|r| manter.contains(r)) {
        issues.push(
            Issue::warning(
                "config.debloat_conflito",
                format!(
                    "`{item}` está em `debloat.manter` e em `debloat.remover`; vale o `manter`"
                ),
            )
            .field("debloat"),
        );
    }
}

fn biblioteca(config: &Config, issues: &mut Vec<Issue>) {
    let Some(b) = &config.biblioteca else { return };
    if b.criar() {
        match b.tamanho {
            None => issues.push(
                Issue::error(
                    "config.biblioteca_tamanho",
                    "`biblioteca.particao: criar` exige `biblioteca.tamanho`",
                )
                .field("biblioteca.tamanho"),
            ),
            Some(size) if size < ByteSize::gib(1) => issues.push(
                Issue::error(
                    "config.biblioteca_tamanho",
                    format!("`biblioteca.tamanho` é {size}; o mínimo é 1G"),
                )
                .field("biblioteca.tamanho"),
            ),
            Some(_) => {}
        }
    } else {
        if let Err(e) = paths::parse_partuuid_path(&b.particao) {
            issues.push(
                Issue::error(
                    "config.biblioteca_particao",
                    format!("{e}. Use `criar` ou /dev/disk/by-partuuid/...; label não é aceito porque pode colidir"),
                )
                .field("biblioteca.particao"),
            );
        }
        if b.tamanho.is_some() {
            issues.push(
                Issue::warning(
                    "config.biblioteca_tamanho_ignorado",
                    "`biblioteca.tamanho` só vale com `particao: criar`",
                )
                .field("biblioteca.tamanho"),
            );
        }
    }
}

fn sessao(config: &Config, issues: &mut Vec<Issue>) {
    let secs = config.sessao.validade.as_secs();
    if !(60..=24 * 3600).contains(&secs) {
        issues.push(
            Issue::error(
                "config.validade",
                format!(
                    "`sessao.validade` é {}; use entre 1m e 24h",
                    config.sessao.validade
                ),
            )
            .field("sessao.validade"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EXAMPLE;

    fn with(edit: impl FnOnce(&mut Config)) -> Vec<&'static str> {
        let mut config = Config::parse(EXAMPLE).unwrap();
        edit(&mut config);
        validate(&config).iter().map(|i| i.code).collect()
    }

    #[test]
    fn disk_must_be_by_id() {
        assert_eq!(
            with(|c| c.alvo.disco = "/dev/nvme1n1".into()),
            ["config.disco"]
        );
    }

    #[test]
    fn mode_requirements() {
        assert_eq!(with(|c| c.alvo.tamanho = None), ["config.tamanho_ausente"]);
        assert_eq!(
            with(|c| c.alvo.tamanho = Some(ByteSize::gib(32))),
            ["config.tamanho_minimo"]
        );
        assert_eq!(
            with(|c| c.alvo.modo = Modo::ParticaoExistente),
            ["config.particao_ausente", "config.tamanho_ignorado"]
        );
        assert_eq!(
            with(|c| {
                c.alvo.modo = Modo::DiscoInteiro;
                c.alvo.esp = EspMode::Existente;
            }),
            ["config.esp_disco_inteiro"]
        );
    }

    #[test]
    fn windows_fields() {
        assert_eq!(
            with(|c| c.windows.chave = Some("abc".into())),
            ["config.chave"]
        );
        assert!(
            with(|c| c.windows.chave = Some("ABCDE-12345-ABCDE-12345-ABCDE".into())).is_empty()
        );
        assert_eq!(
            with(|c| c.windows.usuario = "Administrator".into()),
            ["config.usuario"]
        );
        assert_eq!(
            with(|c| c.windows.usuario = "a/b".into()),
            ["config.usuario"]
        );
        assert_eq!(
            with(|c| c.windows.computador = Some("NOME-GRANDE-DEMAIS".into())),
            ["config.computador"]
        );
        assert_eq!(
            with(|c| c.windows.computador = Some("1234".into())),
            ["config.computador"]
        );
        assert_eq!(
            with(|c| c.windows.idioma = "portugues".into()),
            ["config.idioma"]
        );
    }

    #[test]
    fn games() {
        assert_eq!(
            with(|c| {
                let first = c.jogos[0].clone();
                c.jogos.push(first);
            }),
            ["config.jogo_repetido"]
        );
        assert_eq!(
            with(|c| c.jogos[0].nome = "PUBG".into()),
            ["config.jogo_nome"]
        );
        assert_eq!(
            with(|c| c.jogos[0].processo = "TslGame.exe".into()),
            ["config.processo_exe"]
        );
    }

    #[test]
    fn library() {
        assert_eq!(
            with(|c| c.biblioteca.as_mut().unwrap().tamanho = None),
            ["config.biblioteca_tamanho"]
        );
        assert_eq!(
            with(|c| c.biblioteca.as_mut().unwrap().particao = "GAMES".into()),
            [
                "config.biblioteca_particao",
                "config.biblioteca_tamanho_ignorado"
            ]
        );
    }
}
