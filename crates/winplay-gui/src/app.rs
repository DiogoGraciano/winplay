//! Janela principal: barra lateral e a tela ativa.

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div, prelude::*,
};
use gpui_component::ActiveTheme;
use gpui_component::StyledExt as _;
use gpui_component::button::{Button, ButtonVariants};

use crate::doctor_view::DoctorView;
use crate::games_view::GamesView;
use crate::home_view::{HomeEvent, HomeView};
use crate::i18n::t;
use crate::install_view::InstallView;
use crate::ui;
use crate::wizard::{Wizard, WizardEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Wizard,
    Install,
    Games,
    Doctor,
}

const SCREENS: [(Screen, &str, &str); 5] = [
    (Screen::Home, "nav-home", "nav.home"),
    (Screen::Wizard, "nav-wizard", "nav.wizard"),
    (Screen::Install, "nav-install", "nav.install"),
    (Screen::Games, "nav-games", "nav.games"),
    (Screen::Doctor, "nav-doctor", "nav.doctor"),
];

pub struct AppView {
    screen: Screen,
    home: Entity<HomeView>,
    wizard: Entity<Wizard>,
    install: Entity<InstallView>,
    games: Entity<GamesView>,
    doctor: Entity<DoctorView>,
    _subs: Vec<Subscription>,
}

impl AppView {
    pub fn new(start: Screen, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let home = cx.new(HomeView::new);
        let wizard = cx.new(|cx| Wizard::new(window, cx));
        let install = cx.new(InstallView::new);
        let games = cx.new(GamesView::new);
        let doctor = cx.new(DoctorView::new);
        let subs = vec![
            cx.subscribe(&home, |this, _, event: &HomeEvent, cx| match event {
                HomeEvent::Go(screen) => this.go(*screen, cx),
            }),
            cx.subscribe(
                &wizard,
                |this, wizard, event: &WizardEvent, cx| match event {
                    WizardEvent::Ready => {
                        let Some(request) = wizard.update(cx, |w, _| w.take_request()) else {
                            return;
                        };
                        this.install.update(cx, |i, cx| i.start(request, cx));
                        this.go(Screen::Install, cx);
                    }
                },
            ),
        ];
        Self {
            screen: start,
            home,
            wizard,
            install,
            games,
            doctor,
            _subs: subs,
        }
    }

    pub fn go(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.screen = screen;
        match screen {
            Screen::Home => self.home.update(cx, |v, cx| v.reload(cx)),
            Screen::Install => self.install.update(cx, |v, cx| v.reload(cx)),
            Screen::Games => self.games.update(cx, |v, cx| v.reload(cx)),
            Screen::Doctor => self.doctor.update(cx, |v, cx| v.reload(cx)),
            Screen::Wizard => {}
        }
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = SCREENS.iter().map(|(screen, id, key)| {
            let screen = *screen;
            let button = Button::new(*id)
                .label(t(key))
                .on_click(cx.listener(move |this, _, _, cx| this.go(screen, cx)));
            div().w_full().child(if self.screen == screen {
                button.primary()
            } else {
                button.ghost()
            })
        });
        let content = match self.screen {
            Screen::Home => div().child(self.home.clone()),
            Screen::Wizard => div().child(self.wizard.clone()),
            Screen::Install => div().child(self.install.clone()),
            Screen::Games => div().child(self.games.clone()),
            Screen::Doctor => div().child(self.doctor.clone()),
        };
        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .w(ui::sidebar_width())
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .bg(cx.theme().sidebar)
                    .child(div().p_2().text_lg().font_bold().child(t("app.name")))
                    .children(nav),
            )
            .child(
                div()
                    .id("content")
                    .flex_1()
                    // Sem isto, o painel cresce até a largura do conteúdo e o
                    // texto passa da borda em vez de quebrar a linha.
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_4()
                    .child(content),
            )
    }
}
