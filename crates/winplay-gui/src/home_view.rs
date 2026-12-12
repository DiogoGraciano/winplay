//! Tela Início: fase da instalação, alertas do `doctor` e atalhos.

use gpui::{Context, EventEmitter, IntoElement, ParentElement, Render, Styled, Window, div, px};
use gpui_component::ActiveTheme;
use gpui_component::Icon;
use gpui_component::button::{Button, ButtonVariants};
use gpui_kit_assets::IconName;
use winplay_core::doctor::{Check, Status};
use winplay_core::state::{Fase, State};

use crate::app::Screen;
use crate::doctor_view::run_checks;
use crate::env::{config_path, store};
use crate::i18n::{t, tf};
use crate::tasks::spawn_job;
use crate::ui;

pub enum HomeEvent {
    Go(Screen),
}

impl EventEmitter<HomeEvent> for HomeView {}

type Loaded = (Result<Option<State>, String>, Vec<Check>);

pub struct HomeView {
    state: Option<Result<Option<State>, String>>,
    checks: Option<Vec<Check>>,
    loading: bool,
}

impl HomeView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            state: None,
            checks: None,
            loading: false,
        };
        view.reload(cx);
        view
    }

    #[cfg(test)]
    pub fn new_demo(state: Option<State>, checks: Vec<Check>) -> Self {
        Self {
            state: Some(Ok(state)),
            checks: Some(checks),
            loading: false,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        cx.notify();
        spawn_job(
            cx,
            |_| -> Loaded { (store().load().map_err(|e| e.to_string()), run_checks()) },
            |_, _, _| {},
            |this, (state, checks), _| {
                this.state = Some(state);
                this.checks = Some(checks);
                this.loading = false;
            },
        );
    }
}

impl Render for HomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phase = match &self.state {
            None => ui::muted(cx, t("home.loading")),
            Some(Err(e)) => ui::colored(cx.theme().danger, tf("home.state_error", &[("error", e)])),
            Some(Ok(None)) => ui::muted(cx, t("home.no_install")),
            Some(Ok(Some(s))) => {
                let color = if s.fase == Fase::Finalizado {
                    cx.theme().success
                } else if s.fase == Fase::Erro {
                    cx.theme().danger
                } else {
                    cx.theme().primary
                };
                let mut c = div().flex().flex_col().gap_2().child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(ui::badge(
                            color,
                            tf(
                                "home.phase",
                                &[
                                    ("n", &s.fase.number().to_string()),
                                    ("name", s.fase.as_str()),
                                ],
                            ),
                        )),
                );
                if let Some(e) = &s.erro {
                    c = c.child(ui::colored(cx.theme().danger, e.clone()));
                }
                c
            }
        };
        let alerts: Vec<_> = self
            .checks
            .iter()
            .flatten()
            .filter(|c| matches!(c.status, Status::Aviso | Status::Erro))
            .map(|c| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(ui::badge(ui::status_color(cx, c.status), c.title.clone()))
                    .child(ui::muted(cx, c.detail.clone()))
            })
            .collect();
        let alerts_block = match &self.checks {
            None => div(),
            Some(_) if alerts.is_empty() => div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(IconName::ShieldCheck)
                        .w(px(16.))
                        .h(px(16.))
                        .text_color(cx.theme().success),
                )
                .child(ui::muted(cx, t("home.all_ok"))),
            Some(_) => div().flex().flex_col().gap_2().children(alerts),
        };
        let go = |id: &'static str,
                  icon: IconName,
                  label: &'static str,
                  screen: Screen,
                  cx: &mut Context<Self>| {
            Button::new(id)
                .icon(Icon::new(icon))
                .label(label)
                .outline()
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Go(screen))))
        };
        let hero = ui::card(cx)
            .p_5()
            .border_color(cx.theme().primary.opacity(0.4))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    .child(ui::logo(56.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(ui::page_title(t("home.title")))
                            .child(ui::muted(cx, t("home.subtitle"))),
                    ),
            )
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        go(
                            "go-wizard",
                            IconName::Sparkles,
                            t("nav.wizard"),
                            Screen::Wizard,
                            cx,
                        )
                        .primary(),
                    )
                    .child(go(
                        "go-install",
                        IconName::HardDrive,
                        t("nav.install"),
                        Screen::Install,
                        cx,
                    ))
                    .child(go(
                        "go-games",
                        IconName::Gamepad2,
                        t("nav.games"),
                        Screen::Games,
                        cx,
                    ))
                    .child(go(
                        "go-doctor",
                        IconName::Stethoscope,
                        t("nav.doctor"),
                        Screen::Doctor,
                        cx,
                    )),
            );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(hero)
            .child(
                ui::section_card(cx, t("home.install"))
                    .child(phase)
                    .child(ui::muted(
                        cx,
                        tf(
                            "home.config",
                            &[("path", &config_path().display().to_string())],
                        ),
                    )),
            )
            .child(ui::section_card(cx, t("home.alerts")).child(alerts_block))
    }
}
