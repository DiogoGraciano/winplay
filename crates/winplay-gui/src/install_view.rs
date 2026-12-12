//! Tela Instalação: fases da seção 6, log ao vivo, verificar/finalizar e reiniciar.

use std::path::PathBuf;

use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use gpui_component::Icon;
use gpui_component::StyledExt as _;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable};
use gpui_kit_assets::IconName;
use winplay_core::config::Config;
use winplay_core::exec::{CancelToken, Cmd, Executor};
use winplay_core::helper::Helper;
use winplay_core::install::{Installer, Progress, default_cache_dir};
use winplay_core::plan::ConfirmedPlan;
use winplay_core::render::Secrets;
use winplay_core::state::{Fase, State};
use winplay_proto::helper::BootTarget;

use crate::env::{EXEC, config_path, env, file_hash, store};
use crate::i18n::{t, tf};
use crate::tasks::{spawn_job, spawn_job_events};
use crate::ui;

/// Tudo o que `Installer::start` precisa. Só existe depois de o core aceitar a confirmação.
pub struct StartRequest {
    pub confirmed: ConfirmedPlan,
    pub config: Config,
    pub hash: String,
    pub secrets: Secrets,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Finished { logs: PathBuf, shortcuts: usize },
    Armed,
    Pending { fase: String },
    Failed { erro: String, etapas: Vec<String> },
}

const PHASES: [(u8, &str); 8] = [
    (1, "phase.1"),
    (2, "phase.2"),
    (3, "phase.3"),
    (4, "phase.4"),
    (5, "phase.5"),
    (6, "phase.6"),
    (7, "phase.7"),
    (8, "phase.8"),
];

/// Depois da fase 4 e antes do fim, o PC precisa reiniciar para o Windows continuar.
pub fn can_reboot_now(fase: Fase) -> bool {
    (Fase::Armado..Fase::Finalizado).contains(&fase)
}

pub struct InstallView {
    state: Option<State>,
    state_error: Option<String>,
    lines: Vec<String>,
    busy: Option<&'static str>,
    cancel: Option<CancelToken>,
    message: Option<(bool, String)>,
    can_reschedule: bool,
    confirm_reboot: bool,
    /// O `winplay.yaml` mudou desde o início da instalação (a instalação segue o plano original).
    config_changed: bool,
}

impl InstallView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            state: None,
            state_error: None,
            lines: Vec::new(),
            busy: None,
            cancel: None,
            message: None,
            can_reschedule: false,
            confirm_reboot: false,
            config_changed: false,
        };
        view.reload(cx);
        view
    }

    #[cfg(test)]
    pub fn new_demo(
        state: Option<State>,
        lines: Vec<String>,
        message: Option<(bool, String)>,
        can_reschedule: bool,
    ) -> Self {
        Self {
            state,
            state_error: None,
            lines,
            busy: None,
            cancel: None,
            message,
            can_reschedule,
            confirm_reboot: false,
            config_changed: false,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        spawn_job(
            cx,
            |_| {
                (
                    store().load().map_err(|e| e.to_string()),
                    file_hash(&config_path()),
                )
            },
            |_, _, _| {},
            |this, (result, hash), _| match result {
                Ok(state) => {
                    this.config_changed = state
                        .as_ref()
                        .is_some_and(|s| hash.as_ref().is_some_and(|h| *h != s.config_hash));
                    this.state = state;
                    this.state_error = None;
                }
                Err(e) => this.state_error = Some(e),
            },
        );
    }

    /// Fases 2 a 4, a partir de um plano que o core já confirmou.
    pub fn start(&mut self, request: StartRequest, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let cancel = CancelToken::new();
        self.busy = Some("install.busy.start");
        self.cancel = Some(cancel.clone());
        self.lines.clear();
        self.message = None;
        spawn_job_events(
            cx,
            move |emit| -> Result<(), String> {
                let st = store();
                let _lock = st.lock("winplay-gui install").map_err(|e| e.to_string())?;
                let helper = Helper::new(&EXEC);
                let progress = |line: &str| {
                    // Lê o estado na thread de background para não fazer I/O na thread de UI.
                    let snapshot = st.load().ok().flatten();
                    emit((line.to_string(), snapshot));
                };
                winplay_core::helper::ensure_installed(env(), &progress)
                    .map_err(|e| e.to_string())?;
                let installer = Installer {
                    env: env(),
                    helper: &helper,
                    store: &st,
                    cache_dir: default_cache_dir(),
                    progress: &progress,
                    cancel,
                };
                installer
                    .start(
                        &request.confirmed,
                        &request.config,
                        request.hash.clone(),
                        &request.secrets,
                    )
                    .map(drop)
                    .map_err(|e| e.to_string())
                // `request` (e as senhas) é descartado ao sair daqui; `Secrets` zera a memória.
            },
            |this, (line, state), _| {
                this.lines.push(line);
                if state.is_some() {
                    this.state = state;
                }
            },
            |this, result, cx| {
                this.busy = None;
                this.cancel = None;
                this.message = Some(match result {
                    Ok(()) => (true, t("install.armed").to_string()),
                    Err(e) => (false, tf("install.failed", &[("error", &e)])),
                });
                this.reload(cx);
            },
        );
    }

    fn cancel_install(&mut self, cx: &mut Context<Self>) {
        if let Some(token) = &self.cancel {
            token.cancel();
            self.busy = Some("install.cancelling");
            cx.notify();
        }
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some("install.busy.check");
        self.message = None;
        spawn_job(
            cx,
            |progress| -> Result<Outcome, String> {
                let st = store();
                let _lock = st.lock("winplay-gui status").map_err(|e| e.to_string())?;
                let mut state = st
                    .load()
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| t("install.no_install").to_string())?;
                let helper = Helper::new(&EXEC);
                winplay_core::helper::ensure_installed(env(), progress)
                    .map_err(|e| e.to_string())?;
                let installer = Installer {
                    env: env(),
                    helper: &helper,
                    store: &st,
                    cache_dir: default_cache_dir(),
                    progress,
                    cancel: CancelToken::new(),
                };
                let progress = installer.check(&mut state).map_err(|e| e.to_string())?;
                Ok(match progress {
                    Progress::Finished => {
                        let shortcuts = Config::load(&config_path())
                            .ok()
                            .and_then(|c| {
                                winplay_core::session::write_shortcuts(
                                    &c,
                                    &winplay_core::session::applications_dir(),
                                )
                                .ok()
                            })
                            .map_or(0, |p| p.len());
                        Outcome::Finished {
                            logs: st.logs_dir(),
                            shortcuts,
                        }
                    }
                    Progress::Armed => Outcome::Armed,
                    Progress::WindowsPending { status } => Outcome::Pending {
                        fase: status
                            .as_ref()
                            .map(|s| s.fase.clone())
                            .unwrap_or_else(|| state.fase.as_str().to_string()),
                    },
                    Progress::WindowsFailed { status } => Outcome::Failed {
                        erro: status.erro.clone().unwrap_or_default(),
                        etapas: status
                            .etapas
                            .iter()
                            .filter(|e| !e.ok)
                            .map(|e| format!("{}: {}", e.nome, e.detalhe.as_deref().unwrap_or("")))
                            .collect(),
                    },
                })
            },
            |this, line, _| this.lines.push(line),
            |this, result, cx| {
                this.busy = None;
                this.can_reschedule = false;
                this.message = Some(match result {
                    Err(e) => (false, tf("install.failed", &[("error", &e)])),
                    Ok(Outcome::Finished { logs, shortcuts }) => (
                        true,
                        tf(
                            "install.finished",
                            &[
                                ("logs", &logs.display().to_string()),
                                ("shortcuts", &shortcuts.to_string()),
                            ],
                        ),
                    ),
                    Ok(Outcome::Armed) => {
                        this.can_reschedule = true;
                        (false, t("install.still_armed").to_string())
                    }
                    Ok(Outcome::Pending { fase }) => {
                        this.can_reschedule = true;
                        (false, tf("install.pending", &[("fase", &fase)]))
                    }
                    Ok(Outcome::Failed { erro, etapas }) => {
                        let mut text = tf("install.windows_failed", &[("error", &erro)]);
                        for e in etapas {
                            text.push_str(&format!("\n- {e}"));
                        }
                        (false, text)
                    }
                });
                this.reload(cx);
            },
        );
    }

    fn reschedule(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some("install.busy.reschedule");
        self.message = None;
        spawn_job(
            cx,
            |progress| -> Result<BootTarget, String> {
                let st = store();
                let _lock = st
                    .lock("winplay-gui reschedule")
                    .map_err(|e| e.to_string())?;
                let state = st
                    .load()
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| t("install.no_install").to_string())?;
                let helper = Helper::new(&EXEC);
                winplay_core::helper::ensure_installed(env(), progress)
                    .map_err(|e| e.to_string())?;
                let installer = Installer {
                    env: env(),
                    helper: &helper,
                    store: &st,
                    cache_dir: default_cache_dir(),
                    progress,
                    cancel: CancelToken::new(),
                };
                installer.reschedule(&state).map_err(|e| e.to_string())
            },
            |this, line, _| this.lines.push(line),
            |this, result, _| {
                this.busy = None;
                this.message = Some(match result {
                    Ok(BootTarget::Windows) => (true, t("install.rescheduled.windows").to_string()),
                    Ok(_) => (true, t("install.rescheduled.winpe").to_string()),
                    Err(e) => (false, tf("install.failed", &[("error", &e)])),
                });
            },
        );
    }

    fn reboot(&mut self, cx: &mut Context<Self>) {
        self.confirm_reboot = false;
        if self.busy.is_some() {
            return;
        }
        self.busy = Some("install.busy.reboot");
        spawn_job(
            cx,
            |_| {
                EXEC.run_ok(&Cmd::mutate("systemctl", ["reboot"]))
                    .map(drop)
                    .map_err(|e| e.to_string())
            },
            |_, _, _| {},
            |this, result: Result<(), String>, _| {
                this.busy = None;
                if let Err(e) = result {
                    this.message = Some((false, tf("install.failed", &[("error", &e)])));
                }
            },
        );
    }
}

impl Render for InstallView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.state.as_ref().map_or(0, |s| s.fase.number());
        let installing =
            self.busy == Some("install.busy.start") || self.busy == Some("install.cancelling");
        let progress_pct = (current as f32) / (PHASES.len() as f32);
        let phases: Vec<_> = PHASES
            .iter()
            .map(|(n, key)| {
                let (mark, color) = if current > *n || (current == *n && *n == 8) {
                    (t("phase.mark.done"), cx.theme().success)
                } else if current == *n || (installing && *n == 2 && current < 2) {
                    (t("phase.mark.current"), cx.theme().primary)
                } else {
                    (t("phase.mark.pending"), cx.theme().muted_foreground)
                };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_full()
                                    .bg(color.opacity(0.16))
                                    .border_1()
                                    .border_color(color.opacity(0.45))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(color)
                                    .child(n.to_string()),
                            )
                            .child(div().text_sm().child(t(key))),
                    )
                    .child(ui::badge(color, mark))
            })
            .collect();

        let state_block = match (&self.state, &self.state_error) {
            (_, Some(e)) => ui::colored(cx.theme().danger, e.clone()),
            (None, None) => ui::muted(cx, t("install.none")),
            (Some(s), None) => {
                let mut c = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().child(tf(
                        "install.current",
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

        let show_check = self
            .state
            .as_ref()
            .is_some_and(|s| s.fase >= Fase::Armado && s.fase != Fase::Finalizado);
        let show_reboot = self.state.as_ref().is_some_and(|s| can_reboot_now(s.fase));
        let idle = self.busy.is_none();

        let mut actions = div().flex().flex_row().flex_wrap().gap_2();
        if let Some(token) = &self.cancel {
            actions = actions.child(
                Button::new("install-cancel")
                    .label(t("common.cancel"))
                    .danger()
                    .disabled(token.is_cancelled())
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_install(cx))),
            );
        }
        if show_check {
            actions = actions.child(
                Button::new("install-check")
                    .icon(Icon::new(IconName::RefreshCw))
                    .label(t("install.check"))
                    .primary()
                    .disabled(!idle)
                    .on_click(cx.listener(|this, _, _, cx| this.check(cx))),
            );
        }
        if self.can_reschedule {
            actions = actions.child(
                Button::new("install-reschedule")
                    .label(t("install.reschedule"))
                    .outline()
                    .disabled(!idle)
                    .on_click(cx.listener(|this, _, _, cx| this.reschedule(cx))),
            );
        }
        if show_reboot {
            actions = if self.confirm_reboot {
                actions
                    .child(
                        Button::new("install-reboot-yes")
                            .icon(Icon::new(IconName::Power))
                            .label(t("install.reboot.confirm"))
                            .danger()
                            .disabled(!idle)
                            .on_click(cx.listener(|this, _, _, cx| this.reboot(cx))),
                    )
                    .child(
                        Button::new("install-reboot-no")
                            .label(t("common.cancel"))
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_reboot = false;
                                cx.notify();
                            })),
                    )
            } else {
                actions.child(
                    Button::new("install-reboot")
                        .icon(Icon::new(IconName::Power))
                        .label(t("install.reboot"))
                        .outline()
                        .disabled(!idle)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.confirm_reboot = true;
                            cx.notify();
                        })),
                )
            };
        }

        let log: Vec<_> = self
            .lines
            .iter()
            .map(|l| div().child(format!("- {l}")))
            .collect();

        let mut col = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(ui::page_header(
                cx,
                t("install.title"),
                t("install.subtitle"),
            ))
            .child(
                ui::card(cx)
                    .gap_3()
                    .child(state_block)
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(cx.theme().muted)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(progress_pct))
                                    .rounded_full()
                                    .bg(cx.theme().primary),
                            ),
                    )
                    .children(phases),
            );
        if self.config_changed {
            col = col.child(ui::colored(cx.theme().warning, t("install.config_changed")));
        }
        if let Some(busy) = self.busy {
            col = col.child(ui::muted(cx, t(busy)));
        }
        if let Some((ok, text)) = &self.message {
            let color = if *ok {
                cx.theme().success
            } else {
                cx.theme().danger
            };
            col = col.child(ui::colored(color, text.clone()));
        }
        col = col.child(actions);
        if !log.is_empty() {
            col = col.child(ui::heading(t("install.log"))).child(
                div()
                    .id("install-log")
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .child(ui::mono_box(cx, "").children(log)),
            );
        }
        col
    }
}
