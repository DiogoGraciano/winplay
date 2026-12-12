//! Tela Diagnóstico: saída do `doctor` com o botão "Corrigir" (o `doctor --fix` do CLI).

use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use gpui_component::Icon;
use gpui_component::StyledExt as _;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable};
use gpui_kit_assets::IconName;
use winplay_core::doctor::{self, Check, FixEvent, Status};
use winplay_core::helper::Helper;

use crate::env::{EXEC, env, store};
use crate::i18n::{t, tf};
use crate::tasks::spawn_job;
use crate::ui;

/// O mesmo que o CLI faz no `doctor` (com as checagens da instalação, se finalizada).
pub fn run_checks() -> Vec<Check> {
    doctor::run_all(env(), &store())
}

/// `doctor --fix`: regra polkit do `play` e ordem de boot (mesmo código do CLI).
pub fn apply_fix(progress: &dyn Fn(&str)) -> Result<(), String> {
    let helper = Helper::new(&EXEC);
    let st = store();
    let user = std::env::var("USER").unwrap_or_default();
    doctor::fix(env(), &helper, &st, &user, &|event| match event {
        FixEvent::InstallingHelpers => {
            progress(t("doctor.fix.helpers"));
        }
        FixEvent::InstallingPolkitRule { user } => {
            progress(&tf("doctor.fix.polkit", &[("user", &user)]));
        }
        FixEvent::RestoringBootOrder => {
            progress(t("doctor.fix.bootorder"));
        }
        FixEvent::BootOrderRestored { order } => {
            let order = order
                .iter()
                .map(|n| format!("{n:04X}"))
                .collect::<Vec<_>>()
                .join(",");
            progress(&tf("doctor.fix.order", &[("order", &order)]));
        }
    })
    .map_err(|e| e.to_string())
}

/// Checagens que o `--fix` resolve.
pub fn is_fixable(check: &Check) -> bool {
    check.status != Status::Ok && matches!(check.id, "helpers" | "polkit" | "boot_order")
}

pub struct DoctorView {
    checks: Vec<Check>,
    loading: bool,
    fixing: bool,
    log: Vec<String>,
}

impl DoctorView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            checks: Vec::new(),
            loading: false,
            fixing: false,
            log: Vec::new(),
        };
        view.reload(cx);
        view
    }

    #[cfg(test)]
    pub fn new_demo(checks: Vec<Check>) -> Self {
        Self {
            checks,
            loading: false,
            fixing: false,
            log: Vec::new(),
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
            |_| run_checks(),
            |_, _, _| {},
            |this, checks, _| {
                this.checks = checks;
                this.loading = false;
            },
        );
    }

    fn fix(&mut self, cx: &mut Context<Self>) {
        if self.fixing {
            return;
        }
        self.fixing = true;
        self.log.clear();
        cx.notify();
        spawn_job(
            cx,
            |progress| apply_fix(progress),
            |this, line, _| this.log.push(line),
            |this, result, cx| {
                this.fixing = false;
                match result {
                    Ok(()) => this.log.push(t("doctor.fix.done").to_string()),
                    Err(e) => this.log.push(tf("doctor.fix.failed", &[("error", &e)])),
                }
                this.loading = false;
                this.reload(cx);
            },
        );
    }
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Ok => t("status.ok"),
        Status::Info => t("status.info"),
        Status::Aviso => t("status.aviso"),
        Status::Erro => t("status.erro"),
    }
}

impl Render for DoctorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let any_fixable = self.checks.iter().any(is_fixable);
        let rows: Vec<_> = self
            .checks
            .iter()
            .map(|c| {
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_semibold().child(c.title.clone()))
                    .child(ui::muted(cx, c.detail.clone()));
                if let Some(hint) = c.hint.as_ref().filter(|_| c.status != Status::Ok) {
                    body = body.child(ui::muted(cx, tf("doctor.hint", &[("hint", hint)])));
                }
                ui::card(cx).child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_3()
                        .child(div().w(px(72.)).flex_shrink_0().flex().child(ui::badge(
                            ui::status_color(cx, c.status),
                            status_label(c.status),
                        )))
                        .child(div().flex_1().min_w_0().child(body)),
                )
            })
            .collect();
        let log: Vec<_> = self
            .log
            .iter()
            .map(|l| div().text_sm().child(format!("- {l}")))
            .collect();
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(ui::page_header(
                        cx,
                        t("doctor.title"),
                        t("doctor.subtitle"),
                    )))
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                Button::new("doctor-reload")
                                    .icon(Icon::new(IconName::RefreshCw))
                                    .label(t("doctor.reload"))
                                    .outline()
                                    .disabled(self.loading)
                                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                            )
                            .child(
                                Button::new("doctor-fix")
                                    .icon(Icon::new(IconName::Wrench))
                                    .label(t("doctor.fix"))
                                    .primary()
                                    .disabled(self.fixing || !any_fixable)
                                    .on_click(cx.listener(|this, _, _, cx| this.fix(cx))),
                            ),
                    ),
            )
            .when(self.loading, |d| {
                d.child(ui::muted(cx, t("doctor.loading")))
            })
            .children(rows)
            .children(log)
            .text_color(cx.theme().foreground)
    }
}
