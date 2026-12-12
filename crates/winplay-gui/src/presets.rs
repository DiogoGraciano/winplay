//! Opções pré-definidas para os `Select` do assistente de instalação.

use gpui::SharedString;
use gpui_component::select::SelectItem;
use winplay_core::config::{Jogo, Perfil};
use winplay_core::render;

/// Valor sentinela usado quando o usuário quer digitar um valor personalizado.
pub const CUSTOM_VALUE: &str = "__custom__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionItem {
    pub title: SharedString,
    pub value: String,
}

impl OptionItem {
    pub fn new(title: impl Into<SharedString>, value: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            value: value.into(),
        }
    }

    pub fn custom(label: &'static str) -> Self {
        Self::new(label, CUSTOM_VALUE)
    }
}

impl SelectItem for OptionItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

/// Encontra o índice de um valor numa lista de opções (ou do item personalizado se existir).
pub fn find_index(items: &[OptionItem], value: &str) -> Option<usize> {
    let trimmed = value.trim();
    if let Some(pos) = items
        .iter()
        .position(|i| i.value != CUSTOM_VALUE && i.value.eq_ignore_ascii_case(trimmed))
    {
        return Some(pos);
    }
    if !trimmed.is_empty() {
        return items.iter().position(|i| i.value == CUSTOM_VALUE);
    }
    None
}

/// Tamanhos comuns para a partição do Windows (`alvo.tamanho`).
pub fn windows_sizes(custom_label: &'static str) -> Vec<OptionItem> {
    vec![
        OptionItem::new("64 GB (mínimo)", "64G"),
        OptionItem::new("80 GB", "80G"),
        OptionItem::new("100 GB", "100G"),
        OptionItem::new("120 GB (recomendado)", "120G"),
        OptionItem::new("150 GB", "150G"),
        OptionItem::new("200 GB", "200G"),
        OptionItem::new("250 GB", "250G"),
        OptionItem::new("500 GB", "500G"),
        OptionItem::custom(custom_label),
    ]
}

/// Tamanhos comuns para uma nova biblioteca Steam (`biblioteca.tamanho`).
pub fn library_sizes(custom_label: &'static str) -> Vec<OptionItem> {
    vec![
        OptionItem::new("100 GB", "100G"),
        OptionItem::new("200 GB", "200G"),
        OptionItem::new("300 GB", "300G"),
        OptionItem::new("500 GB", "500G"),
        OptionItem::new("1 TB", "1T"),
        OptionItem::custom(custom_label),
    ]
}

/// Edições padrão do Windows 11 (usadas antes de escanear a ISO, ou combinadas com ela).
pub fn editions(detected: &[String], custom_label: &'static str) -> Vec<OptionItem> {
    let mut items: Vec<OptionItem> = if detected.is_empty() {
        [
            "Windows 11 Home",
            "Windows 11 Home Single Language",
            "Windows 11 Pro",
            "Windows 11 Education",
            "Windows 11 Enterprise",
        ]
        .into_iter()
        .map(|e| OptionItem::new(e, e))
        .collect()
    } else {
        detected
            .iter()
            .map(|e| OptionItem::new(e.clone(), e.clone()))
            .collect()
    };
    items.push(OptionItem::custom(custom_label));
    items
}

const KNOWN_LANGUAGES: &[(&str, &str)] = &[
    ("pt-BR", "pt-BR — Português (Brasil)"),
    ("en-US", "en-US — English (United States)"),
    ("pt-PT", "pt-PT — Português (Portugal)"),
    ("es-ES", "es-ES — Español (España)"),
    ("es-MX", "es-MX — Español (México)"),
    ("en-GB", "en-GB — English (United Kingdom)"),
    ("fr-FR", "fr-FR — Français (France)"),
    ("de-DE", "de-DE — Deutsch (Deutschland)"),
    ("it-IT", "it-IT — Italiano (Italia)"),
    ("ja-JP", "ja-JP — 日本語"),
];

pub fn languages(detected: &[String], custom_label: &'static str) -> Vec<OptionItem> {
    let mut items = Vec::new();
    if detected.is_empty() {
        for &(code, label) in KNOWN_LANGUAGES {
            items.push(OptionItem::new(label, code));
        }
    } else {
        for code in detected {
            let label = KNOWN_LANGUAGES
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(code))
                .map(|(_, l)| (*l).to_string())
                .unwrap_or_else(|| code.clone());
            items.push(OptionItem::new(label, code.clone()));
        }
    }
    items.push(OptionItem::custom(custom_label));
    items
}

/// Layouts de teclado suportados por `winplay_core::render::input_locale`.
pub fn keyboards(custom_label: &'static str) -> Vec<OptionItem> {
    vec![
        OptionItem::new("pt-BR — Português Brasil (ABNT2)", "pt-BR"),
        OptionItem::new("en-US — Inglês (EUA)", "en-US"),
        OptionItem::new("en-US Internacional (teclas mortas)", "0409:00020409"),
        OptionItem::new("pt-PT — Português (Portugal)", "pt-PT"),
        OptionItem::new("es-ES — Espanhol (Espanha)", "es-ES"),
        OptionItem::new("es-MX — Espanhol (América Latina)", "es-MX"),
        OptionItem::new("en-GB — Inglês (Reino Unido)", "en-GB"),
        OptionItem::new("fr-FR — Francês (AZERTY)", "fr-FR"),
        OptionItem::new("de-DE — Alemão (QWERTZ)", "de-DE"),
        OptionItem::new("it-IT — Italiano", "it-IT"),
        OptionItem::custom(custom_label),
    ]
}

/// Fusos horários oficiais do Windows (`TimeZone` do `unattend.xml`).
pub fn timezones(custom_label: &'static str) -> Vec<OptionItem> {
    vec![
        OptionItem::new(
            "Brasília / São Paulo / Rio (UTC-03:00)",
            "E. South America Standard Time",
        ),
        OptionItem::new(
            "Manaus / Cuiabá / Campo Grande (UTC-04:00)",
            "SA Western Standard Time",
        ),
        OptionItem::new("Rio Branco / Acre (UTC-05:00)", "SA Pacific Standard Time"),
        OptionItem::new("Fernando de Noronha (UTC-02:00)", "UTC-02"),
        OptionItem::new("Lisboa / Londres (UTC+00:00)", "GMT Standard Time"),
        OptionItem::new("Nova York / Miami (UTC-05:00)", "Eastern Standard Time"),
        OptionItem::new(
            "Chicago / Cidade do México (UTC-06:00)",
            "Central Standard Time",
        ),
        OptionItem::new("Los Angeles (UTC-08:00)", "Pacific Standard Time"),
        OptionItem::new(
            "Madri / Paris / Berlim (UTC+01:00)",
            "W. Europe Standard Time",
        ),
        OptionItem::new("Buenos Aires (UTC-03:00)", "Argentina Standard Time"),
        OptionItem::new("UTC (Tempo Universal)", "UTC"),
        OptionItem::custom(custom_label),
    ]
}

/// Apps populares instaláveis pelo `winget`.
pub fn popular_apps() -> Vec<OptionItem> {
    vec![
        OptionItem::new("Steam (Valve.Steam)", "Valve.Steam"),
        OptionItem::new("Discord (Discord.Discord)", "Discord.Discord"),
        OptionItem::new(
            "Visual C++ 2015–2022 x64 (Microsoft.VCRedist.2015+.x64)",
            "Microsoft.VCRedist.2015+.x64",
        ),
        OptionItem::new(
            "Epic Games Launcher (EpicGames.EpicGamesLauncher)",
            "EpicGames.EpicGamesLauncher",
        ),
        OptionItem::new(
            "EA App (ElectronicArts.EADesktop)",
            "ElectronicArts.EADesktop",
        ),
        OptionItem::new("Ubisoft Connect (Ubisoft.Connect)", "Ubisoft.Connect"),
        OptionItem::new("7-Zip (7zip.7zip)", "7zip.7zip"),
        OptionItem::new("OBS Studio (OBSProject.OBSStudio)", "OBSProject.OBSStudio"),
        OptionItem::new("MSI Afterburner (Guru3D.Afterburner)", "Guru3D.Afterburner"),
        OptionItem::new("Mozilla Firefox (Mozilla.Firefox)", "Mozilla.Firefox"),
        OptionItem::new("Google Chrome (Google.Chrome)", "Google.Chrome"),
        OptionItem::new(
            "NVIDIA App (Nvidia.GeForceExperience)",
            "Nvidia.GeForceExperience",
        ),
    ]
}

pub struct GamePreset {
    pub label: &'static str,
    pub nome: &'static str,
    pub steam_id: u32,
    pub processo: &'static str,
}

pub const POPULAR_GAMES: &[GamePreset] = &[
    GamePreset {
        label: "PUBG: BATTLEGROUNDS (BattlEye · Steam 578080)",
        nome: "pubg",
        steam_id: 578080,
        processo: "TslGame",
    },
    GamePreset {
        label: "Apex Legends (EAC · Steam 1172470)",
        nome: "apex",
        steam_id: 1172470,
        processo: "r5apex",
    },
    GamePreset {
        label: "Rainbow Six Siege (BattlEye · Steam 359550)",
        nome: "r6siege",
        steam_id: 359550,
        processo: "RainbowSix",
    },
    GamePreset {
        label: "Destiny 2 (BattlEye · Steam 1085660)",
        nome: "destiny2",
        steam_id: 1085660,
        processo: "destiny2",
    },
    GamePreset {
        label: "Rust (EAC · Steam 252490)",
        nome: "rust",
        steam_id: 252490,
        processo: "RustClient",
    },
    GamePreset {
        label: "DayZ (BattlEye · Steam 221100)",
        nome: "dayz",
        steam_id: 221100,
        processo: "DayZ_x64",
    },
    GamePreset {
        label: "Grand Theft Auto V (BattlEye · Steam 271590)",
        nome: "gtav",
        steam_id: 271590,
        processo: "GTA5",
    },
    GamePreset {
        label: "Call of Duty (Ricochet · Steam 1938090)",
        nome: "cod",
        steam_id: 1938090,
        processo: "cod",
    },
    GamePreset {
        label: "EA SPORTS FC 25 (EA AntiCheat · Steam 2669320)",
        nome: "fc25",
        steam_id: 2669320,
        processo: "FC25",
    },
];

pub fn popular_games() -> Vec<OptionItem> {
    POPULAR_GAMES
        .iter()
        .map(|g| OptionItem::new(g.label, g.nome))
        .collect()
}

pub fn game_by_slug(slug: &str) -> Option<Jogo> {
    POPULAR_GAMES.iter().find(|g| g.nome == slug).map(|g| Jogo {
        nome: g.nome.into(),
        steam_id: g.steam_id,
        processo: g.processo.into(),
        autostart: false,
    })
}

/// Rótulos amigáveis para pacotes Appx comuns do Windows.
pub fn debloat_label(pkg: &str) -> String {
    const NAMES: &[(&str, &str)] = &[
        ("Microsoft.BingNews", "Notícias (Bing News)"),
        ("Microsoft.BingWeather", "Clima (Bing Weather)"),
        ("Microsoft.BingSearch", "Busca Bing"),
        ("Microsoft.GetHelp", "Obter Ajuda"),
        ("Microsoft.Getstarted", "Dicas / Primeiros Passos"),
        ("Microsoft.MicrosoftOfficeHub", "Microsoft 365 (Hub)"),
        (
            "Microsoft.MicrosoftSolitaireCollection",
            "Paciência (Solitaire)",
        ),
        ("Microsoft.WindowsFeedbackHub", "Hub de Feedback"),
        ("Microsoft.549981C3F5F10", "Cortana"),
        ("Microsoft.People", "Pessoas"),
        ("Microsoft.WindowsMaps", "Mapas"),
        ("Microsoft.PowerAutomateDesktop", "Power Automate Desktop"),
        ("Microsoft.Todos", "Microsoft To Do"),
        ("Microsoft.MicrosoftJournal", "Microsoft Journal"),
        ("Microsoft.OutlookForWindows", "Novo Outlook"),
        ("Microsoft.Windows.DevHome", "Dev Home"),
        ("Microsoft.Copilot", "Copilot"),
        (
            "Microsoft.Windows.Ai.Copilot.Provider",
            "Provedor Copilot AI",
        ),
        ("Clipchamp.Clipchamp", "Clipchamp (Editor de Vídeo)"),
        ("MSTeams", "Microsoft Teams"),
        ("MicrosoftTeams", "Microsoft Teams (legado)"),
        ("MicrosoftCorporationII.MicrosoftFamily", "Microsoft Family"),
        ("Microsoft.YourPhone", "Vincular ao Celular (Phone Link)"),
        (
            "MicrosoftWindows.CrossDevice",
            "Experiência entre Dispositivos",
        ),
        ("MicrosoftCorporationII.QuickAssist", "Assistência Rápida"),
        ("Microsoft.ZuneMusic", "Reprodutor Multimídia (Groove)"),
        ("Microsoft.ZuneVideo", "Filmes e TV"),
        ("Microsoft.SkypeApp", "Skype"),
        (
            "Microsoft.MixedReality.Portal",
            "Portal de Realidade Misturada",
        ),
        ("Microsoft.Microsoft3DViewer", "Visualizador 3D"),
        ("Microsoft.Print3D", "Impressão 3D"),
        ("Microsoft.Wallet", "Carteira"),
        ("Microsoft.Messaging", "Mensagens"),
        ("Microsoft.OneConnect", "Planos de Dados Móveis"),
        (
            "Microsoft.XboxSpeechToTextOverlay",
            "Xbox Speech-to-Text (legado)",
        ),
        ("Microsoft.XboxGameOverlay", "Xbox Game Overlay (legado)"),
        ("Microsoft.XboxGamingOverlay", "Xbox Game Bar (Win+G)"),
        ("Microsoft.GamingApp", "Aplicativo Xbox"),
        ("Microsoft.XboxApp", "Xbox Console Companion"),
        ("Microsoft.WindowsAlarms", "Relógio e Alarmes"),
        ("Microsoft.WindowsSoundRecorder", "Gravador de Som"),
        ("Microsoft.WindowsCamera", "Câmera"),
        ("Microsoft.MicrosoftStickyNotes", "Notas Autoadesivas"),
        ("Microsoft.WindowsCalculator", "Calculadora"),
        ("Microsoft.Windows.Photos", "Fotos"),
        ("Microsoft.WindowsCommunicationsApps", "Email e Calendário"),
        ("Microsoft.ScreenSketch", "Ferramenta de Captura"),
        (
            "MicrosoftWindows.Client.WebExperience",
            "Widgets do Windows",
        ),
        ("Microsoft.Paint", "Paint"),
        ("Microsoft.WindowsNotepad", "Bloco de Notas"),
        ("Microsoft.DesktopAppInstaller", "winget (App Installer)"),
        ("Microsoft.WindowsStore", "Microsoft Store"),
        ("Microsoft.StorePurchaseApp", "Store Purchase"),
        ("Microsoft.SecHealthUI", "Segurança do Windows (Defender)"),
        (
            "Microsoft.XboxIdentityProvider",
            "Xbox Identity (anti-cheat)",
        ),
        ("Microsoft.GamingServices", "Xbox Gaming Services"),
        ("Microsoft.Xbox.TCUI", "Xbox Live UI"),
    ];
    NAMES
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(pkg))
        .map(|(_, label)| format!("{label} ({pkg})"))
        .unwrap_or_else(|| pkg.to_string())
}

/// Opções para o `Select` de "Manter": pacotes que o perfil escolhido removeria.
pub fn debloat_keep_options(perfil: Perfil) -> Vec<OptionItem> {
    render::debloat_profile_packages(perfil)
        .into_iter()
        .map(|pkg| OptionItem::new(debloat_label(&pkg), pkg))
        .collect()
}

/// Opções para o `Select` de "Remover também": pacotes opcionais fora do perfil atual.
pub fn debloat_remove_options(perfil: Perfil) -> Vec<OptionItem> {
    let mut pkgs = render::debloat_extra_removable(perfil);
    for extra in ["Microsoft.Paint", "Microsoft.WindowsNotepad"] {
        if !pkgs.iter().any(|p| p.eq_ignore_ascii_case(extra)) {
            pkgs.push(extra.to_string());
        }
    }
    pkgs.into_iter()
        .map(|pkg| OptionItem::new(debloat_label(&pkg), pkg))
        .collect()
}

/// Anexa um item à lista separada por vírgulas/linhas sem duplicar.
pub fn append_unique(current: &str, item: &str) -> String {
    let existing: Vec<&str> = current
        .split(['\n', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if existing.iter().any(|s| s.eq_ignore_ascii_case(item)) {
        return current.to_string();
    }
    if existing.is_empty() {
        item.to_string()
    } else {
        format!("{}, {item}", current.trim_end_matches([',', ' ', '\n']))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_exact_or_custom_index() {
        let items = windows_sizes("Personalizado");
        assert_eq!(find_index(&items, "120G"), Some(3));
        assert_eq!(find_index(&items, "120g"), Some(3));
        assert_eq!(find_index(&items, "95G"), Some(items.len() - 1));
        assert_eq!(find_index(&items, ""), None);
    }

    #[test]
    fn appends_apps_without_duplicates() {
        assert_eq!(append_unique("", "Valve.Steam"), "Valve.Steam");
        assert_eq!(
            append_unique("Valve.Steam", "Discord.Discord"),
            "Valve.Steam, Discord.Discord"
        );
        assert_eq!(
            append_unique("Valve.Steam, Discord.Discord", "valve.steam"),
            "Valve.Steam, Discord.Discord"
        );
    }

    #[test]
    fn popular_games_map_to_valid_entries() {
        for g in POPULAR_GAMES {
            let jogo = game_by_slug(g.nome).expect("preset existe");
            assert!(jogo.steam_id > 0);
            assert!(!jogo.processo.is_empty());
        }
    }
}
