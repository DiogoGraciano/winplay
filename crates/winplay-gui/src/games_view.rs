//! Tela Jogos: lista do `winplay.yaml`, "Jogar" com contagem regressiva, "Abrir só o
//! Windows" e o `sync` pela Steam.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, px};
use gpui_component::Icon;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable};
use gpui_kit_assets::IconName;
use winplay_core::config::Config;
use winplay_core::helper::Helper;
use winplay_core::session::{self, SessionError};
use winplay_core::state::{Fase, State};
use winplay_core::steam;
use winplay_proto::Role;

use crate::env::{EXEC, config_path, env, store};
use crate::i18n::{t, tf};
use crate::tasks::spawn_job;
use crate::ui;

pub const COUNTDOWN_SECONDS: u8 = 5;

/// Faz o `play` de verdade. Fica atrás de uma função para os testes não reiniciarem nada.
pub type Launcher = Arc<dyn Fn(Option<String>) -> Result<String, String> + Send + Sync>;

/// O mesmo fluxo do `winplay play` / `winplay windows` (spec, seção 9).
pub fn real_launcher() -> Launcher {
    Arc::new(|game: Option<String>| {
        let config = Config::load(&config_path()).map_err(|e| e.to_string())?;
        let st = store();
        let helper = Helper::new(&EXEC);
        let lock_label = if game.is_some() {
            "winplay-gui play"
        } else {
            "winplay-gui windows"
        };
        let prepared = session::launch(env(), &helper, &st, &config, game.as_deref(), lock_label)
            .map_err(|e| match e {
            SessionError::NoInstall => t("games.no_install").to_string(),
            SessionError::NotInstalled(fase) => tf("games.not_finished", &[("fase", fase)]),
            other => other.to_string(),
        })?;
        Ok(prepared.warnings.join("; "))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Countdown {
    /// `None` abre só o Windows.
    pub game: Option<String>,
    pub remaining: u8,
}

type Loaded = (Result<Config, String>, Result<Option<State>, String>);

pub struct GamesView {
    config: Option<Result<Config, String>>,
    state: Option<State>,
    state_error: Option<String>,
    countdown: Option<Countdown>,
    play_gen: u64,
    launching: bool,
    message: Option<(bool, String)>,
    sync_busy: Option<String>,
    sync_status: BTreeMap<String, String>,
    launcher: Launcher,
}

impl GamesView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self::with_data(None, None, real_launcher());
        view.reload(cx);
        view
    }

    pub fn with_data(
        config: Option<Result<Config, String>>,
        state: Option<State>,
        launcher: Launcher,
    ) -> Self {
        Self {
            config,
            state,
            state_error: None,
            countdown: None,
            play_gen: 0,
            launching: false,
            message: None,
            sync_busy: None,
            sync_status: BTreeMap::new(),
            launcher,
        }
    }

    #[cfg(test)]
    pub fn countdown(&self) -> Option<&Countdown> {
        self.countdown.as_ref()
    }

    #[cfg(test)]
    pub fn is_launching(&self) -> bool {
        self.launching
    }

    #[cfg(test)]
    pub fn set_sync_status(&mut self, game: impl Into<String>, status: impl Into<String>) {
        self.sync_status.insert(game.into(), status.into());
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        spawn_job(
            cx,
            |_| -> Loaded {
                (
                    Config::load(&config_path()).map_err(|e| e.to_string()),
                    store().load().map_err(|e| e.to_string()),
                )
            },
            |_, _, _| {},
            |this, (config, state), _| {
                this.config = Some(config);
                match state {
                    Ok(s) => {
                        this.state = s;
                        this.state_error = None;
                    }
                    Err(e) => this.state_error = Some(e),
                }
            },
        );
    }

    fn installed(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|s| s.fase == Fase::Finalizado)
    }

    /// Abre o diálogo de contagem regressiva. O reinício só acontece quando ela chega a zero.
    pub fn begin_countdown(&mut self, game: Option<String>, cx: &mut Context<Self>) {
        if self.countdown.is_some() || self.launching || !self.installed() {
            return;
        }
        self.play_gen += 1;
        let gen_id = self.play_gen;
        self.message = None;
        self.countdown = Some(Countdown {
            game,
            remaining: COUNTDOWN_SECONDS,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this.update(cx, |this, cx| {
                    if this.play_gen != gen_id {
                        return false;
                    }
                    let Some(c) = this.countdown.as_mut() else {
                        return false;
                    };
                    c.remaining = c.remaining.saturating_sub(1);
                    let done = c.remaining == 0;
                    cx.notify();
                    if done {
                        this.fire(cx);
                    }
                    !done
                });
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn cancel_countdown(&mut self, cx: &mut Context<Self>) {
        self.play_gen += 1;
        self.countdown = None;
        cx.notify();
    }

    /// Fim da contagem: agora sim `prepare` + `systemctl`, fora da thread de UI.
    fn fire(&mut self, cx: &mut Context<Self>) {
        let Some(countdown) = self.countdown.take() else {
            return;
        };
        self.launching = true;
        let launcher = self.launcher.clone();
        spawn_job(
            cx,
            move |_| launcher(countdown.game),
            |_, _, _| {},
            |this, result, _| {
                this.launching = false;
                this.message = Some(match result {
                    Ok(warnings) if warnings.is_empty() => (true, t("games.rebooting").to_string()),
                    Ok(warnings) => (true, tf("games.warnings", &[("warnings", &warnings)])),
                    Err(e) => (false, tf("games.failed", &[("error", &e)])),
                });
            },
        );
    }

    fn sync(&mut self, name: String, appid: u32, cx: &mut Context<Self>) {
        if self.sync_busy.is_some() {
            return;
        }
        self.sync_busy = Some(name.clone());
        self.sync_status
            .insert(name.clone(), t("games.sync.running").to_string());
        let key = name.clone();
        let key_line = name;
        spawn_job(
            cx,
            move |progress| sync_game(appid, progress),
            move |this, line, _| {
                this.sync_status.insert(key_line.clone(), line);
            },
            move |this, result, _| {
                this.sync_busy = None;
                this.sync_status.insert(
                    key,
                    match result {
                        Ok(path) => tf("games.sync.done", &[("path", &path.display().to_string())]),
                        Err(e) => tf("games.sync.failed", &[("error", &e)]),
                    },
                );
            },
        );
    }
}

/// O mesmo que `winplay sync <jogo>`: monta a GAMES, baixa pelo steamcmd e desmonta.
fn sync_game(appid: u32, progress: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let st = store();
    let _lock = st.lock("winplay-gui sync").map_err(|e| e.to_string())?;
    let state = st
        .load()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| t("games.no_install").to_string())?;
    if !state.tem_games || state.partuuid(Role::Games).is_none() {
        return Err(t("games.sync.no_library").to_string());
    }
    let user = std::fs::read_to_string(st.dir().join("steam-usuario"))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| t("games.sync.no_login").to_string())?;
    let helper = Helper::new(&EXEC);
    let mounted = helper
        .mount(state.install_id, Role::Games, false)
        .map_err(|e| e.to_string())?;
    let result = steam::sync_game(&EXEC, &PathBuf::from(&mounted.path), appid, &user, progress)
        .map_err(|e| e.to_string());
    let umount = helper
        .umount(state.install_id, Role::Games)
        .map_err(|e| e.to_string());
    let path = result?;
    umount?;
    Ok(path)
}

impl Render for GamesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let installed = self.installed();
        let idle = self.countdown.is_none() && !self.launching;
        let mut col = div().flex().flex_col().gap_4().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(ui::page_header(cx, t("games.title"), t("games.subtitle")))
                .child(
                    Button::new("games-windows")
                        .icon(Icon::new(IconName::Power))
                        .label(t("games.windows_only"))
                        .outline()
                        .disabled(!installed || !idle)
                        .on_click(cx.listener(|this, _, _, cx| this.begin_countdown(None, cx))),
                ),
        );

        if let Some(e) = &self.state_error {
            col = col.child(ui::colored(cx.theme().danger, e.clone()));
        } else if !installed {
            col = col.child(ui::card(cx).child(ui::muted(cx, t("games.not_installed"))));
        }
        if let Some(c) = &self.countdown {
            let what = c
                .game
                .clone()
                .unwrap_or_else(|| t("games.windows_only").to_string());
            col = col.child(
                ui::card(cx)
                    .border_color(cx.theme().warning)
                    .child(ui::heading(tf(
                        "games.countdown",
                        &[("n", &c.remaining.to_string())],
                    )))
                    .child(ui::muted(
                        cx,
                        tf("games.countdown.what", &[("what", &what)]),
                    ))
                    .child(
                        div().child(
                            Button::new("games-cancel")
                                .label(t("common.cancel"))
                                .danger()
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_countdown(cx))),
                        ),
                    ),
            );
        }
        if self.launching {
            col = col.child(ui::muted(cx, t("games.preparing")));
        }
        if let Some((ok, text)) = &self.message {
            let color = if *ok {
                cx.theme().success
            } else {
                cx.theme().danger
            };
            col = col.child(
                ui::card(cx)
                    .border_color(color)
                    .child(ui::colored(color, text.clone())),
            );
        }

        match &self.config {
            None => col = col.child(ui::muted(cx, t("home.loading"))),
            Some(Err(e)) => col = col.child(ui::colored(cx.theme().danger, e.clone())),
            Some(Ok(config)) if config.jogos.is_empty() => {
                col = col.child(ui::card(cx).child(ui::muted(cx, t("games.none"))));
            }
            Some(Ok(config)) => {
                for (i, jogo) in config.jogos.iter().enumerate() {
                    let name = jogo.nome.clone();
                    let name_sync = jogo.nome.clone();
                    let appid = jogo.steam_id;
                    let mut card = ui::card(cx).child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(40.))
                                            .h(px(40.))
                                            .rounded_lg()
                                            .bg(cx.theme().primary.opacity(0.14))
                                            .border_1()
                                            .border_color(cx.theme().primary.opacity(0.35))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                Icon::new(IconName::Gamepad2)
                                                    .w(px(20.))
                                                    .h(px(20.))
                                                    .text_color(cx.theme().primary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(ui::heading(jogo.nome.clone()))
                                            .child(ui::muted(
                                                cx,
                                                tf(
                                                    "games.info",
                                                    &[
                                                        ("id", &jogo.steam_id.to_string()),
                                                        ("process", &jogo.processo),
                                                    ],
                                                ),
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .child(
                                        Button::new(("play", i))
                                            .icon(Icon::new(IconName::Play))
                                            .label(t("games.play"))
                                            .primary()
                                            .disabled(!installed || !idle)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.begin_countdown(Some(name.clone()), cx)
                                            })),
                                    )
                                    .child(
                                        Button::new(("sync", i))
                                            .icon(Icon::new(IconName::Download))
                                            .label(t("games.sync"))
                                            .outline()
                                            .disabled(self.sync_busy.is_some())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.sync(name_sync.clone(), appid, cx)
                                            })),
                                    ),
                            ),
                    );
                    if let Some(status) = self.sync_status.get(&jogo.nome) {
                        card = card.child(ui::muted(cx, status.clone()));
                    }
                    col = col.child(card);
                }
            }
        }
        col
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui::TestAppContext;
    use winplay_core::config::EXAMPLE;
    use winplay_core::state::{DiscoState, ImagemState};

    use super::*;

    fn finished_state() -> State {
        State {
            versao: 1,
            install_id: uuid_nil(),
            fase: Fase::Finalizado,
            atualizado_em: String::new(),
            config_hash: String::new(),
            disco: DiscoState {
                by_id: "x".into(),
                modelo: None,
                serial: None,
            },
            particoes: Default::default(),
            esp_existente: false,
            tem_games: false,
            games_existente: false,
            imagem: ImagemState {
                iso: PathBuf::new(),
                install_path: String::new(),
                indice: 1,
                nome: String::new(),
                esd: false,
            },
            boot_order_salva: None,
            setup_entry: None,
            checksums: Default::default(),
            erro: None,
        }
    }

    fn uuid_nil() -> uuid::Uuid {
        uuid::Uuid::nil()
    }

    fn view(count: Arc<AtomicUsize>, installed: bool) -> GamesView {
        let launcher: Launcher = Arc::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(String::new())
        });
        let mut state = finished_state();
        if !installed {
            state.fase = Fase::Armado;
        }
        GamesView::with_data(Some(Config::parse(EXAMPLE)), Some(state), launcher)
    }

    #[gpui::test]
    fn restarts_only_after_the_countdown(cx: &mut TestAppContext) {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        cx.update(gpui_component::init);
        let (games, cx) = cx.add_window_view(move |_, _| view(c, true));
        games.update(cx, |g, cx| g.begin_countdown(Some("pubg".into()), cx));
        cx.run_until_parked();
        assert_eq!(
            games.read_with(cx, |g, _| g.countdown().map(|c| c.remaining)),
            Some(COUNTDOWN_SECONDS)
        );
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        assert_eq!(count.load(Ordering::SeqCst), 0, "ainda contando");
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        assert_eq!(count.load(Ordering::SeqCst), 1, "reinicia ao chegar a zero");
        assert!(games.read_with(cx, |g, _| g.countdown().is_none()));
    }

    #[gpui::test]
    fn cancel_stops_the_restart(cx: &mut TestAppContext) {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        cx.update(gpui_component::init);
        let (games, cx) = cx.add_window_view(move |_, _| view(c, true));
        games.update(cx, |g, cx| g.begin_countdown(None, cx));
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        games.update(cx, |g, cx| g.cancel_countdown(cx));
        cx.executor().advance_clock(Duration::from_secs(20));
        cx.run_until_parked();
        assert_eq!(count.load(Ordering::SeqCst), 0);
        assert!(games.read_with(cx, |g, _| g.countdown().is_none() && !g.is_launching()));
    }

    #[gpui::test]
    fn no_countdown_before_windows_is_installed(cx: &mut TestAppContext) {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        cx.update(gpui_component::init);
        let (games, cx) = cx.add_window_view(move |_, _| view(c, false));
        games.update(cx, |g, cx| g.begin_countdown(None, cx));
        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        assert_eq!(count.load(Ordering::SeqCst), 0);
        assert!(games.read_with(cx, |g, _| g.countdown().is_none()));
    }
}
