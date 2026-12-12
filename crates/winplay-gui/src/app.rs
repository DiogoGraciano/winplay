//! Janela principal: barra lateral com identidade visual e área de conteúdo centralizada.

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div, prelude::*, px,
};
use gpui_component::ActiveTheme;
use gpui_component::Icon;
use gpui_component::StyledExt as _;
use gpui_component::button::Button;
use gpui_kit_assets::IconName;

use crate::doctor_view::DoctorView;
use crate::games_view::GamesView;
use crate::home_view::{HomeEvent, HomeView};
use crate::i18n::t;
use crate::install_view::InstallView;
use crate::theme;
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

fn screen_icon(screen: Screen) -> IconName {
    match screen {
        Screen::Home => IconName::House,
        Screen::Wizard => IconName::Sparkles,
        Screen::Install => IconName::HardDrive,
        Screen::Games => IconName::Gamepad2,
        Screen::Doctor => IconName::Stethoscope,
    }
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

    #[cfg(test)]
    pub fn new_demo(
        start: Screen,
        home: Entity<HomeView>,
        wizard: Entity<Wizard>,
        install: Entity<InstallView>,
        games: Entity<GamesView>,
        doctor: Entity<DoctorView>,
    ) -> Self {
        Self {
            screen: start,
            home,
            wizard,
            install,
            games,
            doctor,
            _subs: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn set_screen_static(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.screen = screen;
        cx.notify();
    }

    #[cfg(test)]
    pub fn wizard(&self) -> &Entity<Wizard> {
        &self.wizard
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
        let is_dark = cx.theme().mode.is_dark();
        let nav = SCREENS.iter().map(|(screen, id, key)| {
            let screen = *screen;
            let active = self.screen == screen;
            let text_color = if active {
                cx.theme().primary_foreground
            } else {
                cx.theme().sidebar_foreground
            };
            let bg = if active {
                cx.theme().primary
            } else {
                gpui::transparent_black()
            };
            let hover_bg = if active {
                cx.theme().primary_hover
            } else {
                cx.theme().sidebar_accent
            };
            div()
                .id(*id)
                .w_full()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(bg)
                .hover(move |s| s.bg(hover_bg))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .text_sm()
                .font_medium()
                .text_color(text_color)
                .on_click(cx.listener(move |this, _, _, cx| this.go(screen, cx)))
                .child(Icon::new(screen_icon(screen)).w(px(16.)).h(px(16.)))
                .child(t(key))
        });

        let content = match self.screen {
            Screen::Home => div().w_full().min_w_0().child(self.home.clone()),
            Screen::Wizard => div().w_full().min_w_0().child(self.wizard.clone()),
            Screen::Install => div().w_full().min_w_0().child(self.install.clone()),
            Screen::Games => div().w_full().min_w_0().child(self.games.clone()),
            Screen::Doctor => div().w_full().min_w_0().child(self.doctor.clone()),
        };

        let theme_icon = if is_dark {
            IconName::Sun
        } else {
            IconName::Moon
        };
        let theme_label = if is_dark {
            t("theme.light")
        } else {
            t("theme.dark")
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
                    .justify_between()
                    .p_3()
                    .bg(cx.theme().sidebar)
                    .border_r_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                // Cabeçalho da marca com logo oficial + subtítulo
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .px_2()
                                    .py_2()
                                    .child(ui::logo(38.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_lg()
                                                    .font_bold()
                                                    .text_color(cx.theme().foreground)
                                                    .child(t("app.name")),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(t("app.tagline")),
                                            ),
                                    ),
                            )
                            .child(div().h(px(1.)).bg(cx.theme().sidebar_border))
                            .child(div().flex().flex_col().gap_1().children(nav)),
                    )
                    .child(
                        // Rodapé da sidebar: alternador de tema e versão
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().sidebar_border)
                            .child(
                                Button::new("toggle-theme")
                                    .icon(Icon::new(theme_icon))
                                    .label(theme_label)
                                    .outline()
                                    .w_full()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        theme::toggle(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                            ),
                    ),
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
                    .px_8()
                    .py_6()
                    .child(ui::content_container().child(content)),
            )
    }
}
