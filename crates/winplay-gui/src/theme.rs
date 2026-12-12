//! Identidade visual, tema (escuro/claro) e assets embutidos do winplay.

use std::borrow::Cow;
use std::rc::Rc;

use gpui::{App, AssetSource, Result, SharedString};
use gpui_component::theme::{Theme, ThemeConfig, ThemeMode};

pub const LOGO_ASSET_PATH: &str = "brand/winplay-logo.svg";
const LOGO_SVG: &[u8] = include_bytes!("../../../assets/icon.svg");

gpui_kit_assets::icon_assets!(
    ExtraIcons,
    [
        House,
        Gamepad2,
        Stethoscope,
        Wrench,
        Download,
        Power,
        Sparkles,
        ShieldCheck,
    ]
);

/// Combina os ícones padrão do `gpui-component`, os ícones extras do winplay e a logo da marca.
#[derive(Clone, Copy, Debug, Default)]
pub struct WinplayAssets;

impl AssetSource for WinplayAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO_ASSET_PATH {
            return Ok(Some(Cow::Borrowed(LOGO_SVG)));
        }
        if let Ok(Some(bytes)) = ExtraIcons.load(path) {
            return Ok(Some(bytes));
        }
        gpui_kit_assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = gpui_kit_assets::Assets.list(path)?;
        items.extend(ExtraIcons.list(path)?);
        if LOGO_ASSET_PATH.starts_with(path) {
            items.push(LOGO_ASSET_PATH.into());
        }
        Ok(items)
    }
}

/// Tema escuro oficial ("Winplay Obsidian"): grafite profundo + azul elétrico/índigo.
pub fn dark_theme() -> ThemeConfig {
    let mut t = ThemeConfig::default();
    t.is_default = true;
    t.name = "Winplay Dark".into();
    t.mode = ThemeMode::Dark;
    t.radius = Some(8);
    t.radius_lg = Some(12);
    t.shadow = Some(true);

    let c = &mut t.colors;
    c.background = Some("#0B101B".into());
    c.foreground = Some("#EDF2F7".into());
    c.muted = Some("#131B2E".into());
    c.muted_foreground = Some("#94A3B8".into());
    c.border = Some("#22304A".into());
    c.input = Some("#283755".into());
    c.ring = Some("#38BDF8".into());
    c.caret = Some("#38BDF8".into());
    c.selection = Some("#1D4ED866".into());

    c.sidebar = Some("#0F1626".into());
    c.sidebar_foreground = Some("#E2E8F0".into());
    c.sidebar_border = Some("#1D2A42".into());
    c.sidebar_accent = Some("#1A2742".into());
    c.sidebar_accent_foreground = Some("#F8FAFC".into());
    c.sidebar_primary = Some("#2563EB".into());
    c.sidebar_primary_foreground = Some("#FFFFFF".into());

    c.group_box = Some("#11192B".into());
    c.group_box_foreground = Some("#EDF2F7".into());
    c.popover = Some("#131D33".into());
    c.popover_foreground = Some("#EDF2F7".into());

    c.primary = Some("#2563EB".into());
    c.primary_hover = Some("#3B82F6".into());
    c.primary_active = Some("#1D4ED8".into());
    c.primary_foreground = Some("#FFFFFF".into());

    c.secondary = Some("#172238".into());
    c.secondary_hover = Some("#1F2E4B".into());
    c.secondary_active = Some("#273A5C".into());
    c.secondary_foreground = Some("#E2E8F0".into());

    c.accent = Some("#1B2A48".into());
    c.accent_foreground = Some("#F8FAFC".into());

    c.button = Some("#141E33".into());
    c.button_hover = Some("#1C2A45".into());
    c.button_active = Some("#243657".into());
    c.button_foreground = Some("#E2E8F0".into());

    c.success = Some("#22C55E".into());
    c.success_hover = Some("#16A34A".into());
    c.success_foreground = Some("#052E16".into());
    c.warning = Some("#F59E0B".into());
    c.warning_hover = Some("#D97706".into());
    c.warning_foreground = Some("#451A03".into());
    c.danger = Some("#EF4444".into());
    c.danger_hover = Some("#DC2626".into());
    c.danger_foreground = Some("#FFFFFF".into());
    c.info = Some("#38BDF8".into());
    c.info_hover = Some("#0EA5E9".into());
    c.info_foreground = Some("#082F49".into());

    c.link = Some("#38BDF8".into());
    c.link_hover = Some("#7DD3FC".into());
    c.scrollbar = Some("#0F1626".into());
    c.scrollbar_thumb = Some("#283755".into());
    c.scrollbar_thumb_hover = Some("#3B507A".into());
    t
}

/// Tema claro oficial ("Winplay Daylight"): superfície fria limpa + acento azul elétrico.
pub fn light_theme() -> ThemeConfig {
    let mut t = ThemeConfig::default();
    t.is_default = false;
    t.name = "Winplay Light".into();
    t.mode = ThemeMode::Light;
    t.radius = Some(8);
    t.radius_lg = Some(12);
    t.shadow = Some(true);

    let c = &mut t.colors;
    c.background = Some("#F5F8FC".into());
    c.foreground = Some("#0F172A".into());
    c.muted = Some("#EAF0F8".into());
    c.muted_foreground = Some("#475569".into());
    c.border = Some("#D5DFEE".into());
    c.input = Some("#C5D3E6".into());
    c.ring = Some("#2563EB".into());
    c.caret = Some("#2563EB".into());

    c.sidebar = Some("#EBF1FA".into());
    c.sidebar_foreground = Some("#0F172A".into());
    c.sidebar_border = Some("#D5DFEE".into());
    c.sidebar_accent = Some("#DCE7F7".into());
    c.sidebar_accent_foreground = Some("#0F172A".into());
    c.sidebar_primary = Some("#2563EB".into());
    c.sidebar_primary_foreground = Some("#FFFFFF".into());

    c.group_box = Some("#FFFFFF".into());
    c.group_box_foreground = Some("#0F172A".into());
    c.popover = Some("#FFFFFF".into());
    c.popover_foreground = Some("#0F172A".into());

    c.primary = Some("#2563EB".into());
    c.primary_hover = Some("#1D4ED8".into());
    c.primary_active = Some("#1E40AF".into());
    c.primary_foreground = Some("#FFFFFF".into());

    c.secondary = Some("#E2EBF8".into());
    c.secondary_hover = Some("#D4E1F4".into());
    c.secondary_active = Some("#C4D6F0".into());
    c.secondary_foreground = Some("#0F172A".into());

    c.accent = Some("#DCE7F7".into());
    c.accent_foreground = Some("#0F172A".into());

    c.button = Some("#FFFFFF".into());
    c.button_hover = Some("#EEF4FC".into());
    c.button_active = Some("#E2EBF8".into());
    c.button_foreground = Some("#0F172A".into());

    c.success = Some("#16A34A".into());
    c.success_foreground = Some("#FFFFFF".into());
    c.warning = Some("#D97706".into());
    c.warning_foreground = Some("#FFFFFF".into());
    c.danger = Some("#DC2626".into());
    c.danger_foreground = Some("#FFFFFF".into());
    c.info = Some("#0284C7".into());
    c.info_foreground = Some("#FFFFFF".into());

    c.link = Some("#2563EB".into());
    c.link_hover = Some("#1D4ED8".into());
    t
}

/// Instala a identidade visual do winplay na aplicação (tema escuro por padrão).
pub fn init(cx: &mut App) {
    let dark = Rc::new(dark_theme());
    let light = Rc::new(light_theme());
    Theme::update(cx, |theme| {
        theme.dark_theme = dark;
        theme.light_theme = light;
    });
    Theme::change(ThemeMode::Dark, None, cx);
}

/// Alterna entre o tema escuro e claro do winplay.
pub fn toggle(cx: &mut App) {
    let next = if cx.global::<Theme>().mode.is_dark() {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    Theme::change(next, None, cx);
}

#[cfg(test)]
mod tests {
    use gpui_kit_assets::IconName;

    use super::*;

    #[test]
    fn loads_brand_logo_and_all_ui_icons() {
        let logo = WinplayAssets
            .load(LOGO_ASSET_PATH)
            .expect("logo")
            .expect("bytes");
        assert!(
            std::str::from_utf8(&logo).is_ok_and(|s| s.contains("<svg")),
            "logo precisa ser SVG válido"
        );
        for icon in [
            IconName::House,
            IconName::Sparkles,
            IconName::HardDrive,
            IconName::Gamepad2,
            IconName::Stethoscope,
            IconName::Wrench,
            IconName::Download,
            IconName::Power,
            IconName::ShieldCheck,
            IconName::FolderOpen,
            IconName::Sun,
            IconName::Moon,
            IconName::Play,
            IconName::RefreshCw,
            IconName::Check,
            IconName::ArrowLeft,
            IconName::ArrowRight,
        ] {
            let path = icon.path();
            let data = WinplayAssets
                .load(&path)
                .unwrap_or_else(|e| panic!("falha ao carregar {path}: {e}"));
            assert!(data.is_some(), "ícone ausente: {path}");
        }
    }
}
