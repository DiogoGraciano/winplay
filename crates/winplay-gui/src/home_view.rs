//! Tela Início: fase da instalação, alertas do `doctor` e atalhos.

use gpui::{Context, EventEmitter, IntoElement, ParentElement, Render, Styled, Window, div};
use gpui_component::ActiveTheme;
use gpui_component::StyledExt as _;
use gpui_component::button::{Button, ButtonVariants};
use winplay_core::doctor::{Check, Status};
use winplay_core::state::State;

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
                let mut c = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_bold().child(tf(
                        "home.phase",
                        &[
                            ("n", &s.fase.number().to_string()),
                            ("name", s.fase.as_str()),
                        ],
                    )));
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
                    .gap_2()
                    .child(ui::colored(ui::status_color(cx, c.status), c.title.clone()))
                    .child(ui::muted(cx, c.detail.clone()))
            })
            .collect();
        let alerts_block = match &self.checks {
            None => div(),
            Some(_) if alerts.is_empty() => div().child(ui::muted(cx, t("home.all_ok"))),
            Some(_) => div().flex().flex_col().gap_1().children(alerts),
        };
        let go = |id: &'static str, label: &'static str, screen: Screen, cx: &mut Context<Self>| {
            Button::new(id)
                .label(label)
                .outline()
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Go(screen))))
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(ui::page_title(t("home.title")))
            .child(
                ui::card(cx)
                    .child(ui::heading(t("home.install")))
                    .child(phase)
                    .child(ui::muted(
                        cx,
                        tf(
                            "home.config",
                            &[("path", &config_path().display().to_string())],
                        ),
                    )),
            )
            .child(
                ui::card(cx)
                    .child(ui::heading(t("home.alerts")))
                    .child(alerts_block),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(go("go-wizard", t("nav.wizard"), Screen::Wizard, cx).primary())
                    .child(go("go-install", t("nav.install"), Screen::Install, cx))
                    .child(go("go-games", t("nav.games"), Screen::Games, cx))
                    .child(go("go-doctor", t("nav.doctor"), Screen::Doctor, cx)),
            )
    }
}
