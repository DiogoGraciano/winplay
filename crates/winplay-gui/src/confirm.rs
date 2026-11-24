//! Confirmação da formatação (spec, seção 12, regra 1).
//!
//! O modelo só guarda o que o usuário digitou e repassa para `plan::confirm`, que é quem
//! decide. Nada aqui constrói um `ConfirmedPlan` por outro caminho.

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled,
    Window, div,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Disableable};
use winplay_core::plan::{ConfirmError, Confirmation, ConfirmedPlan, Plan, confirm};

use crate::i18n::{t, tf};
use crate::ui;

/// A palavra que o usuário digita para aceitar a perda de dados.
pub const ACCEPT_WORD: &str = "APAGAR";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ConfirmModel {
    pub label: String,
    pub size: String,
    pub apagar: String,
}

impl ConfirmModel {
    /// Tenta confirmar o plano com o que foi digitado.
    pub fn attempt(&self, plan: &Plan) -> Result<ConfirmedPlan, ConfirmError> {
        confirm(
            plan.clone(),
            Confirmation {
                label: &self.label,
                size: &self.size,
                accept_data_loss: self.apagar.trim() == ACCEPT_WORD,
            },
        )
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
    label_in: Entity<InputState>,
    size_in: Entity<InputState>,
    apagar_in: Entity<InputState>,
    model: ConfirmModel,
    error: Option<String>,
    confirmed: Option<ConfirmedPlan>,
}

impl EventEmitter<ConfirmEvent> for ConfirmView {}

impl ConfirmView {
    pub fn new(plan: Plan, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let label_in = cx.new(|cx| InputState::new(window, cx));
        let size_in = cx.new(|cx| InputState::new(window, cx));
        let apagar_in = cx.new(|cx| InputState::new(window, cx));
        Self {
            plan,
            label_in,
            size_in,
            apagar_in,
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
        self.model = ConfirmModel {
            label: self.label_in.read(cx).value().to_string(),
            size: self.size_in.read(cx).value().to_string(),
            apagar: self.apagar_in.read(cx).value().to_string(),
        };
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

    /// Preenche os campos como se o usuário tivesse digitado (testes).
    #[cfg(test)]
    pub fn type_values(
        &mut self,
        label: &str,
        size: &str,
        apagar: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (input, text) in [
            (&self.label_in, label),
            (&self.size_in, size),
            (&self.apagar_in, apagar),
        ] {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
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

        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::heading(t("confirm.title")))
            .child(ui::muted(
                cx,
                tf(
                    "confirm.explain",
                    &[("label", label), ("size", &size.to_string())],
                ),
            ))
            .child(ui::field(
                cx,
                tf("confirm.label", &[("label", label)]),
                Input::new(&self.label_in),
            ))
            .child(ui::field(
                cx,
                tf("confirm.size", &[("size", &size.to_string())]),
                Input::new(&self.size_in),
            ));
        if destroys {
            col = col
                .child(ui::colored(cx.theme().danger, t("confirm.destroys")))
                .child(ui::field(
                    cx,
                    tf("confirm.apagar", &[("word", ACCEPT_WORD)]),
                    Input::new(&self.apagar_in),
                ));
        }
        if let Some(error) = &self.error {
            col = col.child(ui::colored(
                cx.theme().danger,
                tf("confirm.cancelled", &[("error", error)]),
            ));
        }
        col.child(
            div().child(
                Button::new("confirm-go")
                    .label(t("confirm.go"))
                    .danger()
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.attempt(cx))),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use winplay_core::plan::ConfirmError;

    use super::*;
    use crate::test_plans::{forbidden_plan, free_space_plan, whole_disk_plan};

    fn typed(plan: &Plan, apagar: &str) -> ConfirmModel {
        let (label, size) = plan.format_target().expect("alvo");
        ConfirmModel {
            label: label.into(),
            size: size.to_string(),
            apagar: apagar.into(),
        }
    }

    #[test]
    fn model_needs_the_right_label_and_size() {
        let plan = free_space_plan();
        assert!(typed(&plan, "").attempt(&plan).is_ok());

        let mut m = typed(&plan, "");
        m.label = "gamewin2".into();
        assert!(matches!(
            m.attempt(&plan),
            Err(ConfirmError::LabelMismatch { .. })
        ));

        let mut m = typed(&plan, "");
        m.size = "1G".into();
        assert!(matches!(
            m.attempt(&plan),
            Err(ConfirmError::SizeMismatch { .. })
        ));
        assert!(!ConfirmModel::default().would_pass(&plan));
    }

    #[test]
    fn model_needs_apagar_when_data_is_destroyed() {
        let plan = whole_disk_plan();
        for wrong in ["", "apagar", "SIM", "APAGAR!"] {
            assert!(
                matches!(
                    typed(&plan, wrong).attempt(&plan),
                    Err(ConfirmError::DataLossNotAccepted)
                ),
                "{wrong:?}"
            );
        }
        assert!(typed(&plan, "APAGAR").attempt(&plan).is_ok());
        assert!(typed(&plan, "  APAGAR ").attempt(&plan).is_ok());
    }

    #[test]
    fn model_never_confirms_a_plan_with_errors() {
        let plan = forbidden_plan();
        assert!(matches!(
            typed(&plan, "APAGAR").attempt(&plan),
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
    fn view_does_not_advance_without_label_and_size(cx: &mut TestAppContext) {
        let plan = free_space_plan();
        let (label, size) = plan.format_target().expect("alvo");
        let size = size.to_string();
        let (view, cx) = view(plan, cx);

        // Nada digitado.
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(!view.read_with(cx, |v, _| v.is_confirmed()));
        assert!(view.read_with(cx, |v, _| v.error().is_some()));

        // Label certo, tamanho errado.
        cx.update(|window, cx| view.update(cx, |v, cx| v.type_values(label, "1G", "", window, cx)));
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(!view.read_with(cx, |v, _| v.is_confirmed()));

        // Tamanho certo, label errado.
        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.type_values("OUTRO", &size, "", window, cx))
        });
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(!view.read_with(cx, |v, _| v.is_confirmed()));
        assert!(view.update(cx, |v, _| v.take_confirmed()).is_none());

        // Os dois certos.
        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.type_values(label, &size, "", window, cx))
        });
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(view.read_with(cx, |v, _| v.is_confirmed()));
        assert!(view.read_with(cx, |v, _| v.error().is_none()));
        assert!(view.update(cx, |v, _| v.take_confirmed()).is_some());
    }

    #[gpui::test]
    fn view_asks_for_apagar_when_the_plan_destroys_data(cx: &mut TestAppContext) {
        let plan = whole_disk_plan();
        let (label, size) = plan.format_target().expect("alvo");
        let size = size.to_string();
        let (view, cx) = view(plan, cx);

        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.type_values(label, &size, "", window, cx))
        });
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(
            !view.read_with(cx, |v, _| v.is_confirmed()),
            "label e tamanho não bastam"
        );
        assert!(view.read_with(cx, |v, _| v.error().is_some_and(|e| e.contains("apaga"))));

        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.type_values(label, &size, "apagar", window, cx)
            })
        });
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(!view.read_with(cx, |v, _| v.is_confirmed()), "minúsculas");

        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.type_values(label, &size, ACCEPT_WORD, window, cx)
            })
        });
        view.update(cx, |v, cx| v.attempt(cx));
        assert!(view.read_with(cx, |v, _| v.is_confirmed()));
    }

    #[gpui::test]
    fn view_emits_accepted_only_when_confirmed(cx: &mut TestAppContext) {
        use std::cell::Cell;
        use std::rc::Rc;

        let plan = free_space_plan();
        let (label, size) = plan.format_target().expect("alvo");
        let size = size.to_string();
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
        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.type_values(label, &size, "", window, cx))
        });
        view.update(cx, |v, cx| v.attempt(cx));
        assert_eq!(accepted.get(), 1);
    }
}
