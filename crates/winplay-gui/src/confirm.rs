//! Confirmação da formatação (spec, seção 12, regra 1).
//!
//! O modelo só guarda a confirmação simples do usuário (checkbox para planos não
//! destrutivos ou `APAGAR` quando há perda de dados) e repassa os valores do
//! plano para `plan::confirm`, que é quem constrói [`ConfirmedPlan`].

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Disableable, StyledExt as _};
use winplay_core::Severity;
use winplay_core::config::Modo;
use winplay_core::plan::{ConfirmError, Confirmation, ConfirmedPlan, LibraryPlan, Plan, confirm};

use crate::i18n::{t, tf};
use crate::ui;

/// A palavra que o usuário digita para aceitar a perda de dados.
pub const ACCEPT_WORD: &str = "APAGAR";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ConfirmModel {
    /// Checkbox de confirmação quando o plano não apaga dados existentes.
    pub acknowledged: bool,
    /// Palavra digitada quando o plano apaga dados existentes (`APAGAR`).
    pub apagar: String,
}

impl ConfirmModel {
    /// Tenta confirmar o plano com a confirmação fornecida pelo usuário.
    pub fn attempt(&self, plan: &Plan) -> Result<ConfirmedPlan, ConfirmError> {
        if plan.count(Severity::Error) > 0 {
            return confirm(
                plan.clone(),
                Confirmation {
                    label: "",
                    size: "",
                    accept_data_loss: false,
                },
            );
        }
        let (label, size) = plan.format_target().ok_or(ConfirmError::NothingToFormat)?;
        let size_str = size.to_string();
        if plan.destroys_data() {
            let accepted = self.apagar.trim().eq_ignore_ascii_case(ACCEPT_WORD);
            confirm(
                plan.clone(),
                Confirmation {
                    label,
                    size: &size_str,
                    accept_data_loss: accepted,
                },
            )
        } else if self.acknowledged {
            confirm(
                plan.clone(),
                Confirmation {
                    label,
                    size: &size_str,
                    accept_data_loss: false,
                },
            )
        } else {
            confirm(
                plan.clone(),
                Confirmation {
                    label: "",
                    size: "",
                    accept_data_loss: false,
                },
            )
        }
    }

    /// Só para habilitar o botão: pergunta ao core se a confirmação passaria.
    pub fn would_pass(&self, plan: &Plan) -> bool {
        self.attempt(plan).is_ok()
    }
}

pub enum ConfirmEvent {
    /// O core aceitou; pegue o plano com [`ConfirmView::take_confirmed`].
    Accepted,
}

pub struct ConfirmView {
    plan: Plan,
    apagar_in: Entity<InputState>,
    _subs: Vec<Subscription>,
    model: ConfirmModel,
    error: Option<String>,
    confirmed: Option<ConfirmedPlan>,
}

impl EventEmitter<ConfirmEvent> for ConfirmView {}

impl ConfirmView {
    pub fn new(plan: Plan, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let apagar_in = cx.new(|cx| InputState::new(window, cx).placeholder(ACCEPT_WORD));
        let sub = cx.subscribe(&apagar_in, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.sync_model(cx);
                if this.model.would_pass(&this.plan) {
                    this.attempt(cx);
                }
            }
            _ => {}
        });
        Self {
            plan,
            apagar_in,
            _subs: vec![sub],
            model: ConfirmModel::default(),
            error: None,
            confirmed: None,
        }
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[cfg(test)]
    pub fn is_confirmed(&self) -> bool {
        self.confirmed.is_some()
    }

    pub fn take_confirmed(&mut self) -> Option<ConfirmedPlan> {
        self.confirmed.take()
    }

    fn sync_model(&mut self, cx: &gpui::App) {
        self.model.apagar = self.apagar_in.read(cx).value().to_string();
    }

    /// Clique em "Iniciar instalação": só avança se o core aceitar.
    pub fn attempt(&mut self, cx: &mut Context<Self>) {
        self.sync_model(cx);
        match self.model.attempt(&self.plan) {
            Ok(confirmed) => {
                self.error = None;
                self.confirmed = Some(confirmed);
                cx.emit(ConfirmEvent::Accepted);
            }
            Err(e) => {
                self.confirmed = None;
                self.error = Some(e.to_string());
            }
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn set_acknowledged(&mut self, acknowledged: bool, cx: &mut Context<Self>) {
        self.model.acknowledged = acknowledged;
        cx.notify();
    }

    /// Preenche a palavra de confirmação como se o usuário tivesse digitado (testes).
    #[cfg(test)]
    pub fn type_apagar(&mut self, apagar: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.apagar_in
            .update(cx, |state, cx| state.set_value(apagar, window, cx));
    }
}

fn modo_label(modo: Modo) -> &'static str {
    match modo {
        Modo::EspacoLivre => t("modo.espaco_livre"),
        Modo::ParticaoExistente => t("modo.particao_existente"),
        Modo::DiscoInteiro => t("modo.disco_inteiro"),
    }
}

impl Render for ConfirmView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_model(cx);
        let (label, size) = self
            .plan
            .format_target()
            .unwrap_or(("?", Default::default()));
        let destroys = self.plan.destroys_data();
        let ready = self.model.would_pass(&self.plan);

        let mut summary =
            ui::section_card(cx, t("confirm.title")).child(ui::muted(cx, t("confirm.explain")));

        if let Some(disk) = &self.plan.disk {
            let disk_title = match &disk.model {
                Some(m) if !m.trim().is_empty() => {
                    format!("{m} · {} · {}", disk.size.human(), disk.device)
                }
                _ => format!("{} · {}", disk.size.human(), disk.device),
            };
            summary = summary.child(ui::field(
                cx,
                t("confirm.disk"),
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().min_w_0().font_semibold().child(disk_title))
                    .child(ui::muted(cx, disk.by_id.clone())),
            ));
        }

        summary = summary.child(div().min_w_0().text_sm().font_medium().child(tf(
            "confirm.target",
            &[
                ("modo", modo_label(self.plan.modo)),
                ("label", label),
                ("size", &size.human()),
            ],
        )));

        if let Some(LibraryPlan::Criar { size: lib_size, .. }) = &self.plan.library {
            summary = summary.child(ui::muted(
                cx,
                tf("confirm.library", &[("size", &lib_size.human())]),
            ));
        }

        let mut col = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(summary);

        if destroys {
            let mut danger = ui::card(cx)
                .border_color(cx.theme().danger)
                .child(ui::colored(cx.theme().danger, t("confirm.destroys")));
            if !self.plan.lost_partitions.is_empty() {
                for p in &self.plan.lost_partitions {
                    let mut parts = vec![p.size.human()];
                    if let Some(fs) = &p.fstype {
                        parts.push(fs.clone());
                    }
                    if let Some(lbl) = &p.label {
                        parts.push(lbl.clone());
                    }
                    danger = danger.child(div().min_w_0().text_sm().child(format!(
                        "• {} — {}",
                        p.device,
                        parts.join(", ")
                    )));
                }
            } else {
                danger = danger.child(ui::muted(cx, t("confirm.wipe_target")));
            }
            if self.plan.options.unmount_disk {
                danger = danger.child(ui::muted(cx, t("confirm.will_unmount")));
            }
            danger = danger.child(ui::field(
                cx,
                tf("confirm.apagar", &[("word", ACCEPT_WORD)]),
                Input::new(&self.apagar_in),
            ));
            col = col.child(danger);
        } else {
            col = col.child(
                ui::card(cx).child(
                    Checkbox::new("confirm-ack")
                        .label(tf(
                            "confirm.checkbox",
                            &[("label", label), ("size", &size.human())],
                        ))
                        .checked(self.model.acknowledged)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.model.acknowledged = *checked;
                            this.error = None;
                            cx.notify();
                        })),
                ),
            );
        }

        if let Some(error) = &self.error {
            col = col.child(
                ui::card(cx)
                    .border_color(cx.theme().danger)
                    .child(ui::colored(
                        cx.theme().danger,
                        tf("confirm.cancelled", &[("error", error)]),
                    )),
            );
        }

        let mut btn = Button::new("confirm-go")
            .label(t("confirm.go"))
            .disabled(!ready)
            .on_click(cx.listener(|this, _, _, cx| this.attempt(cx)));
        btn = if destroys {
            btn.danger()
        } else {
            btn.primary()
        };

        col.child(div().child(btn))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use winplay_core::plan::ConfirmError;

    use super::*;
    use crate::test_plans::{forbidden_plan, free_space_plan, whole_disk_plan};

    #[test]
    fn model_needs_checkbox_when_non_destructive() {
        let plan = free_space_plan();
        let default_model = ConfirmModel::default();
        assert!(!default_model.would_pass(&plan));
        assert!(default_model.attempt(&plan).is_err());

        let ack = ConfirmModel {
            acknowledged: true,
            apagar: String::new(),
        };
        assert!(ack.would_pass(&plan));
        assert!(ack.attempt(&plan).is_ok());
    }

    #[test]
    fn model_needs_apagar_when_data_is_destroyed() {
        let plan = whole_disk_plan();
        for wrong in ["", "SIM", "APAGAR!"] {
            assert!(
                matches!(
                    ConfirmModel {
                        acknowledged: false,
                        apagar: wrong.into(),
                    }
                    .attempt(&plan),
                    Err(ConfirmError::DataLossNotAccepted)
                ),
                "{wrong:?}"
            );
        }
        for ok in ["APAGAR", "apagar", "  APAGAR "] {
            assert!(
                ConfirmModel {
                    acknowledged: false,
                    apagar: ok.into(),
                }
                .attempt(&plan)
                .is_ok(),
                "{ok:?}"
            );
        }
    }

    #[test]
    fn model_never_confirms_a_plan_with_errors() {
        let plan = forbidden_plan();
        assert!(matches!(
            ConfirmModel {
                acknowledged: true,
                apagar: ACCEPT_WORD.into(),
            }
            .attempt(&plan),
            Err(ConfirmError::HasErrors(_) | ConfirmError::NothingToFormat)
        ));
    }

    fn view(
        plan: Plan,
        cx: &mut TestAppContext,
    ) -> (Entity<ConfirmView>, &mut gpui::VisualTestContext) {
        cx.update(gpui_component::init);
        cx.add_window_view(|window, cx| ConfirmView::new(plan, window, cx))
    }

    #[gpui::test]
    fn view_does_not_advance_without_checkbox(cx: &mut TestAppContext) {
        let plan = free_space_plan();
        let (view, cx) = view(plan, cx);

        // Checkbox desmarcado.
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(!view.read_with(cx, |v, _| v.is_confirmed()));
        assert!(view.read_with(cx, |v, _| v.error().is_some()));

        // Checkbox marcado.
        view.update(cx, |v, cx| v.set_acknowledged(true, cx));
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(view.read_with(cx, |v, _| v.is_confirmed()));
        assert!(view.read_with(cx, |v, _| v.error().is_none()));
        assert!(view.update(cx, |v, _| v.take_confirmed()).is_some());
    }

    #[gpui::test]
    fn view_asks_for_apagar_when_the_plan_destroys_data(cx: &mut TestAppContext) {
        let plan = whole_disk_plan();
        let (view, cx) = view(plan, cx);

        view.update(cx, |v, cx| v.attempt(cx));
        assert!(!view.read_with(cx, |v, _| v.is_confirmed()));
        assert!(view.read_with(cx, |v, _| v.error().is_some_and(|e| e.contains("apaga"))));

        cx.update(|window, cx| view.update(cx, |v, cx| v.type_apagar("SIM", window, cx)));
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(!view.read_with(cx, |v, _| v.is_confirmed()));

        cx.update(|window, cx| view.update(cx, |v, cx| v.type_apagar("apagar", window, cx)));
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(view.read_with(cx, |v, _| v.is_confirmed()));
    }

    #[gpui::test]
    fn view_emits_accepted_only_when_confirmed(cx: &mut TestAppContext) {
        use std::cell::Cell;
        use std::rc::Rc;

        let plan = free_space_plan();
        let (view, cx) = view(plan, cx);
        let accepted = Rc::new(Cell::new(0));
        let counter = accepted.clone();
        let _sub = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, _: &ConfirmEvent, _| {
                counter.set(counter.get() + 1)
            })
        });

        view.update(cx, |v, cx| v.attempt(cx));
        assert_eq!(accepted.get(), 0);
        view.update(cx, |v, cx| v.set_acknowledged(true, cx));
        view.update(cx, |v, cx| v.attempt(cx));
        assert_eq!(accepted.get(), 1);
    }
}
