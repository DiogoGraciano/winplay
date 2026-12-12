//! `winplay sync`: baixa jogos pela Steam no Linux, na biblioteca compartilhada
//! (spec, seção 10).
//!
//! O steamcmd baixa a versão Windows direto em
//! `<GAMES>/SteamLibrary/steamapps/common/<installdir>`. Como o `force_install_dir`
//! aponta para a pasta do jogo, ele grava o manifesto dentro dela; o `sync` move o
//! manifesto para `SteamLibrary/steamapps/`, onde a Steam do Windows procura.
//! **(a validar no M4: se isso basta para a Steam reconhecer o jogo sem baixar de novo)**

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use crate::exec::{CancelToken, Cmd, ExecError, Executor};

/// Valor de um arquivo VDF (KeyValues da Valve).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Vdf {
    Str(String),
    Map(BTreeMap<String, Vdf>),
}

impl Vdf {
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Map(m) => m
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            Vdf::Str(_) => None,
        }
    }

    pub fn path(&self, keys: &[&str]) -> Option<&Vdf> {
        keys.iter().try_fold(self, |v, k| v.get(k))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Vdf::Str(s) => Some(s),
            Vdf::Map(_) => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Str(String),
    Open,
    Close,
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '"' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        other => s.push(other),
                    }
                }
                tokens.push(Token::Str(s));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            other => {
                // Chave ou valor sem aspas.
                let mut s = String::from(other);
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                        break;
                    }
                    s.push(c);
                    chars.next();
                }
                tokens.push(Token::Str(s));
            }
        }
    }
    tokens
}

fn parse_map(tokens: &[Token], pos: &mut usize) -> BTreeMap<String, Vdf> {
    let mut map = BTreeMap::new();
    while *pos < tokens.len() {
        match &tokens[*pos] {
            Token::Close => {
                *pos += 1;
                break;
            }
            Token::Open => *pos += 1,
            Token::Str(key) => {
                *pos += 1;
                match tokens.get(*pos) {
                    Some(Token::Open) => {
                        *pos += 1;
                        map.insert(key.clone(), Vdf::Map(parse_map(tokens, pos)));
                    }
                    Some(Token::Str(v)) => {
                        *pos += 1;
                        map.insert(key.clone(), Vdf::Str(v.clone()));
                    }
                    _ => break,
                }
            }
        }
    }
    map
}

pub fn parse_vdf(text: &str) -> Vdf {
    let tokens = tokenize(text);
    let mut pos = 0;
    Vdf::Map(parse_map(&tokens, &mut pos))
}

/// Pasta do jogo (`installdir`) a partir da saída do `app_info_print`.
pub fn installdir_from_app_info(out: &str, appid: u32) -> Option<String> {
    let start = out.find(&format!("\"{appid}\""))?;
    let vdf = parse_vdf(&out[start..]);
    vdf.path(&[&appid.to_string(), "config", "installdir"])?
        .as_str()
        .map(str::to_string)
        .filter(|s| !s.is_empty() && !s.contains(['/', '\\']) && s != ".." && s != ".")
}

pub fn app_info_command(appid: u32) -> Cmd {
    Cmd::probe(
        "steamcmd",
        [
            "+login".to_string(),
            "anonymous".into(),
            "+app_info_update".into(),
            "1".into(),
            "+app_info_print".into(),
            appid.to_string(),
            "+quit".into(),
        ],
    )
}

/// O `force_install_dir` precisa vir antes do `+login` (spec, seção 10).
pub fn download_command(appid: u32, game_dir: &Path, user: &str) -> Cmd {
    Cmd::mutate(
        "steamcmd",
        [
            "+@sSteamCmdForcePlatformType".to_string(),
            "windows".into(),
            "+force_install_dir".into(),
            game_dir.to_string_lossy().into_owned(),
            "+login".into(),
            user.into(),
            "+app_update".into(),
            appid.to_string(),
            "validate".into(),
            "+quit".into(),
        ],
    )
}

#[derive(Debug, thiserror::Error)]
pub enum SteamError {
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error("o steamcmd não informou a pasta do jogo {0} (o app existe e é público?)")]
    NoInstallDir(u32),
    #[error("o steamcmd não gravou o manifesto do jogo {0}; o download terminou?")]
    NoManifest(u32),
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
}

fn io_ctx(context: impl Into<String>) -> impl FnOnce(io::Error) -> SteamError {
    let context = context.into();
    move |source| SteamError::Io { context, source }
}

/// `SteamLibrary` dentro da GAMES montada.
pub fn library_dir(games_root: &Path) -> PathBuf {
    games_root.join("SteamLibrary")
}

/// Baixa ou atualiza um jogo. `games_root` é a GAMES montada para o usuário.
pub fn sync_game(
    exec: &dyn Executor,
    games_root: &Path,
    appid: u32,
    user: &str,
    progress: &dyn Fn(&str),
) -> Result<PathBuf, SteamError> {
    sync_game_cancelable(exec, games_root, appid, user, &CancelToken::new(), progress)
}

/// Igual a [`sync_game`], mas interrompe o `steamcmd` se `cancel` for acionado.
pub fn sync_game_cancelable(
    exec: &dyn Executor,
    games_root: &Path,
    appid: u32,
    user: &str,
    cancel: &CancelToken,
    progress: &dyn Fn(&str),
) -> Result<PathBuf, SteamError> {
    progress(&format!("descobrindo a pasta do jogo {appid}"));
    let info = exec.run_ok_cancelable(&app_info_command(appid), cancel)?;
    let installdir =
        installdir_from_app_info(&info, appid).ok_or(SteamError::NoInstallDir(appid))?;
    let library = library_dir(games_root);
    let steamapps = library.join("steamapps");
    let game_dir = steamapps.join("common").join(&installdir);
    fs::create_dir_all(&game_dir).map_err(io_ctx(format!("criando {}", game_dir.display())))?;
    ensure_library_file(&library)?;

    progress(&format!(
        "baixando {installdir} com o steamcmd (pode demorar)"
    ));
    exec.stream_cancelable(
        &download_command(appid, &game_dir, user),
        cancel,
        &mut |out| {
            for line in BufReader::new(out).lines() {
                let line = line?;
                let line = line.trim();
                if !line.is_empty() {
                    progress(line);
                }
            }
            Ok(())
        },
    )?;

    move_manifest(&game_dir, &steamapps, appid, &installdir)
}

/// Tira o manifesto de dentro da pasta do jogo e acerta o `installdir`.
pub fn move_manifest(
    game_dir: &Path,
    steamapps: &Path,
    appid: u32,
    installdir: &str,
) -> Result<PathBuf, SteamError> {
    let name = format!("appmanifest_{appid}.acf");
    let src = game_dir.join("steamapps").join(&name);
    let dst = steamapps.join(&name);
    let text = match fs::read_to_string(&src) {
        Ok(t) => t,
        Err(_) if dst.exists() => return Ok(dst),
        Err(_) => return Err(SteamError::NoManifest(appid)),
    };
    let fixed = set_value(&text, "installdir", installdir);
    fs::write(&dst, fixed).map_err(io_ctx(format!("gravando {}", dst.display())))?;
    fs::remove_file(&src).map_err(io_ctx(format!("apagando {}", src.display())))?;
    // O resto de steamapps/ dentro da pasta do jogo (downloading/, temp/) não serve à Steam do Windows.
    let _ = fs::remove_dir_all(game_dir.join("steamapps"));
    Ok(dst)
}

/// Troca o valor de uma chave de primeiro nível num `.acf` (`depth == 1`, dentro de `AppState`),
/// preservando chaves com o mesmo nome em sub-blocos mais profundos e mantendo o restante do texto.
fn set_value(text: &str, key: &str, value: &str) -> String {
    let needle = format!("\"{key}\"");
    let mut depth: usize = 0;
    text.lines()
        .map(|line| {
            let trimmed = line.trim_start();
            let replaced = if depth == 1
                && trimmed
                    .to_ascii_lowercase()
                    .starts_with(&needle.to_ascii_lowercase())
            {
                let indent = &line[..line.len() - trimmed.len()];
                format!("{indent}\"{key}\"\t\t\"{}\"", value.replace('\\', "\\\\"))
            } else {
                line.to_string()
            };
            let mut in_quotes = false;
            let mut chars = line.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '\\' if in_quotes => {
                        chars.next();
                    }
                    '"' => in_quotes = !in_quotes,
                    '/' if !in_quotes && chars.peek() == Some(&'/') => break,
                    '{' if !in_quotes => depth = depth.saturating_add(1),
                    '}' if !in_quotes => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            replaced
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// `libraryfolder.vdf` da biblioteca, que a Steam cria numa biblioteca nova.
pub fn ensure_library_file(library: &Path) -> Result<(), SteamError> {
    let path = library.join("libraryfolder.vdf");
    if path.exists() {
        return Ok(());
    }
    fs::create_dir_all(library).map_err(io_ctx(format!("criando {}", library.display())))?;
    fs::write(
        &path,
        "\"libraryfolder\"\n{\n\t\"contentid\"\t\t\"0\"\n\t\"label\"\t\t\"winplay\"\n}\n",
    )
    .map_err(io_ctx(format!("gravando {}", path.display())))
}

/// Jogos já baixados na biblioteca (pelos manifestos).
pub fn downloaded(games_root: &Path) -> Vec<u32> {
    let steamapps = library_dir(games_root).join("steamapps");
    let mut ids: Vec<u32> = fs::read_dir(steamapps)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_prefix("appmanifest_")?
                .strip_suffix(".acf")?
                .parse()
                .ok()
        })
        .collect();
    ids.sort_unstable();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP_INFO: &str = r#"Connecting anonymously to Steam Public...OK
AppID : 578080, change number : 12345/0, last change : Mon Nov 23 2026
"578080"
{
	"common"
	{
		"name"		"PUBG: BATTLEGROUNDS"
		"type"		"Game"
	}
	"config"
	{
		"installdir"		"PUBG"
		"launch"
		{
			"0"
			{
				"executable"		"TslGame.exe"
			}
		}
	}
}
"#;

    #[test]
    fn reads_installdir() {
        assert_eq!(
            installdir_from_app_info(APP_INFO, 578080).as_deref(),
            Some("PUBG")
        );
        assert_eq!(installdir_from_app_info(APP_INFO, 1), None);
        let evil = APP_INFO.replace("\"PUBG\"", "\"..\"");
        assert_eq!(
            installdir_from_app_info(&evil, 578080),
            None,
            "sem sair da biblioteca"
        );
    }

    #[test]
    fn parses_vdf_with_escapes_and_comments() {
        let vdf = parse_vdf("// c\n\"a\" { \"p\" \"C:\\\\Steam\" \"n\" { \"x\" \"1\" } }");
        assert_eq!(
            vdf.path(&["a", "p"]).and_then(Vdf::as_str),
            Some("C:\\Steam")
        );
        assert_eq!(vdf.path(&["a", "n", "x"]).and_then(Vdf::as_str), Some("1"));
    }

    #[test]
    fn download_command_puts_install_dir_before_login() {
        let cmd = download_command(
            578080,
            Path::new("/g/SteamLibrary/steamapps/common/PUBG"),
            "eu",
        );
        let pos = |a: &str| cmd.args.iter().position(|x| x == a).unwrap();
        assert!(pos("+force_install_dir") < pos("+login"));
        assert_eq!(cmd.args[1], "windows");
    }

    #[test]
    fn moves_the_manifest_out_of_the_game_folder() {
        let dir = tempfile::tempdir().unwrap();
        let steamapps = dir.path().join("SteamLibrary/steamapps");
        let game = steamapps.join("common/PUBG");
        fs::create_dir_all(game.join("steamapps/downloading")).unwrap();
        fs::write(
            game.join("steamapps/appmanifest_578080.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"578080\"\n\t\"installdir\"\t\t\"/g/SteamLibrary/steamapps/common/PUBG\"\n\t\"UserConfig\"\n\t{\n\t\t\"installdir\"\t\t\"nao_mudar\"\n\t}\n}\n",
        )
        .unwrap();
        let dst = move_manifest(&game, &steamapps, 578080, "PUBG").unwrap();
        let text = fs::read_to_string(&dst).unwrap();
        assert!(text.contains("\t\"installdir\"\t\t\"PUBG\""), "{text}");
        assert!(
            text.contains("\t\t\"installdir\"\t\t\"nao_mudar\""),
            "sub-bloco não pode ser alterado:\n{text}"
        );
        assert!(text.contains("\"appid\"\t\t\"578080\""));
        assert!(!game.join("steamapps").exists());
        assert_eq!(downloaded(dir.path()), [578080]);
        ensure_library_file(&dir.path().join("SteamLibrary")).unwrap();
        assert!(dir.path().join("SteamLibrary/libraryfolder.vdf").exists());
    }
}
