//! Componentes visuais e identidade compartilhados pelas telas do winplay.

use gpui::{App, Div, Hsla, Img, IntoElement, ParentElement, SharedString, Styled, div, img, px};
use gpui_component::ActiveTheme;
use gpui_component::StyledExt as _;
use winplay_core::Severity;
use winplay_core::doctor::Status;

use crate::theme::LOGO_ASSET_PATH;

/// Logo oficial do winplay (SVG embutido no binário).
pub fn logo(size_px: f32) -> Img {
    img(LOGO_ASSET_PATH)
        .w(px(size_px))
        .h(px(size_px))
        .rounded(px(size_px * 0.22))
}

pub fn page_title(text: impl Into<SharedString>) -> Div {
    div().text_2xl().font_bold().child(text.into())
}

pub fn page_header(
    cx: &App,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .pb_2()
        .child(page_title(title))
        .child(muted(cx, subtitle))
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_base().font_semibold().child(text.into())
}

pub fn muted(cx: &App, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Superfície de cartão elevada com fundo próprio, borda suave e cantos arredondados.
pub fn card(cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().group_box)
        .border_1()
        .border_color(cx.theme().border)
}

/// Cartão de seção com título destacado.
pub fn section_card(cx: &App, title: impl Into<SharedString>) -> Div {
    card(cx).gap_3().child(
        div()
            .pb_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(heading(title)),
    )
}

/// Rótulo em cima e o controle embaixo.
pub fn field(cx: &App, label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .min_w_0()
                .text_xs()
                .font_medium()
                .text_color(cx.theme().muted_foreground)
                .child(label.into()),
        )
        .child(control)
}

/// Dois campos lado a lado com largura balanceada.
pub fn two_col(left: impl IntoElement, right: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .gap_3()
        .child(div().flex_1().min_w_0().child(left))
        .child(div().flex_1().min_w_0().child(right))
}

/// Pill translúcida com borda e cor semântica para status e tags.
pub fn badge(color: Hsla, text: impl Into<SharedString>) -> Div {
    div()
        .max_w_full()
        .min_w_0()
        .px_2()
        .py(px(2.))
        .rounded_md()
        .bg(color.opacity(0.16))
        .border_1()
        .border_color(color.opacity(0.45))
        .text_xs()
        .font_semibold()
        .text_color(color)
        .child(text.into())
}

/// Container centralizado com largura máxima agradável em telas largas.
pub fn content_container() -> Div {
    div()
        .w_full()
        .min_w_0()
        .max_w(px(900.))
        .mx_auto()
        .flex()
        .flex_col()
        .gap_4()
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
        Severity::Info => cx.theme().info,
    }
}

/// Texto colorido, para status.
pub fn colored(color: Hsla, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_color(color)
        .font_semibold()
        .child(text.into())
}

pub fn mono_box(cx: &App, text: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .font_family("monospace")
        .text_xs()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().muted)
        .border_1()
        .border_color(cx.theme().border)
        .child(text.into())
}

pub const SIDEBAR_WIDTH: f32 = 232.0;

pub fn sidebar_width() -> gpui::Pixels {
    px(SIDEBAR_WIDTH)
}
