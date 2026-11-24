//! Pedaços de layout compartilhados pelas telas.

use gpui::{App, Div, Hsla, IntoElement, ParentElement, SharedString, Styled, div, px};
use gpui_component::ActiveTheme;
use gpui_component::StyledExt as _;
use winplay_core::Severity;
use winplay_core::doctor::Status;

pub fn page_title(text: impl Into<SharedString>) -> Div {
    div().text_xl().font_bold().child(text.into())
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_lg().font_bold().child(text.into())
}

pub fn muted(cx: &App, text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub fn card(cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
}

/// Rótulo em cima e o controle embaixo.
pub fn field(cx: &App, label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(muted(cx, label))
        .child(control)
}

pub fn status_color(cx: &App, status: Status) -> Hsla {
    match status {
        Status::Ok => cx.theme().success,
        Status::Info => cx.theme().info,
        Status::Aviso => cx.theme().warning,
        Status::Erro => cx.theme().danger,
    }
}

pub fn severity_color(cx: &App, severity: Severity) -> Hsla {
    match severity {
        Severity::Error => cx.theme().danger,
        Severity::Warning => cx.theme().warning,
        Severity::Info => cx.theme().muted_foreground,
    }
}

/// Texto colorido, para status.
pub fn colored(color: Hsla, text: impl Into<SharedString>) -> Div {
    div().text_color(color).font_bold().child(text.into())
}

pub fn mono_box(cx: &App, text: impl Into<SharedString>) -> Div {
    div()
        .font_family("monospace")
        .text_sm()
        .p_2()
        .rounded_md()
        .bg(cx.theme().muted)
        .child(text.into())
}

pub const SIDEBAR_WIDTH: f32 = 190.0;

pub fn sidebar_width() -> gpui::Pixels {
    px(SIDEBAR_WIDTH)
}
