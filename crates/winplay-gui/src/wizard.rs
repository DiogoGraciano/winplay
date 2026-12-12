//! Tela Assistente (spec, seção 5.1): disco e modo, ESP, ISO e edição, conta e rede,
//! debloat e apps, jogos, revisão do plano e confirmação.

use std::path::PathBuf;

use gpui::{
    AppContext as _, Context, ElementId, Entity, EventEmitter, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::Icon;
use gpui_component::StyledExt as _;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Disableable};
use gpui_kit_assets::IconName;
use winplay_core::config::{Config, EXAMPLE, EspMode, Jogo, Modo, Perfil, Retorno, Senha, Shell};
use winplay_core::plan::{self, Plan, PlanOptions, RandomIds};
use winplay_core::render::Secrets;
use winplay_core::stage::iso::{IsoInspector, SevenZipIso};
use zeroize::Zeroizing;

use crate::confirm::{ConfirmEvent, ConfirmView};
use crate::disks::{DiskEntry, load_disks};
use crate::env::{EXEC, config_path, env, file_hash, store};
use crate::form::{FormValues, LibraryChoice, needs_overwrite_warning, save_yaml};
use crate::i18n::{t, tf};
use crate::install_view::StartRequest;
use crate::picker::{PickKind, pick_path};
use crate::tasks::spawn_job;
use crate::ui;

pub enum WizardEvent {
    /// O core aceitou a confirmação; pegue o pedido com [`Wizard::take_request`].
    Ready,
}

impl EventEmitter<WizardEvent> for Wizard {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Disco,
    Esp,
    Iso,
    Conta,
    Debloat,
    Jogos,
    Revisao,
    Confirmacao,
}

const STEPS: [(Step, &str); 8] = [
    (Step::Disco, "step.disco"),
    (Step::Esp, "step.esp"),
    (Step::Iso, "step.iso"),
    (Step::Conta, "step.conta"),
    (Step::Debloat, "step.debloat"),
    (Step::Jogos, "step.jogos"),
    (Step::Revisao, "step.revisao"),
    (Step::Confirmacao, "step.confirmacao"),
];

impl Step {
    fn index(self) -> usize {
        STEPS.iter().position(|(s, _)| *s == self).unwrap_or(0)
    }

    fn at(index: usize) -> Step {
        STEPS[index.min(STEPS.len() - 1)].0
    }
}

enum PlanState {
    Idle,
    Building,
    Ready { plan: Box<Plan>, text: String },
}

struct Inputs {
    disco: Entity<InputState>,
    particao: Entity<InputState>,
    tamanho: Entity<InputState>,
    iso: Entity<InputState>,
    edicao: Entity<InputState>,
    idioma: Entity<InputState>,
    teclado: Entity<InputState>,
    fuso: Entity<InputState>,
    chave: Entity<InputState>,
    usuario: Entity<InputState>,
    senha1: Entity<InputState>,
    senha2: Entity<InputState>,
    computador: Entity<InputState>,
    wifi_ssid: Entity<InputState>,
    wifi_senha: Entity<InputState>,
    drivers: Entity<InputState>,
    manter: Entity<InputState>,
    remover: Entity<InputState>,
    apps: Entity<InputState>,
    game_nome: Entity<InputState>,
    game_id: Entity<InputState>,
    game_processo: Entity<InputState>,
    biblioteca: Entity<InputState>,
}

fn input(
    window: &mut Window,
    cx: &mut Context<Wizard>,
    placeholder: &'static str,
    value: &str,
    masked: bool,
) -> Entity<InputState> {
    let value = value.to_string();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
            .masked(masked)
    })
}

fn choice(id: impl Into<ElementId>, label: &'static str, selected: bool) -> Button {
    let button = Button::new(id).label(label);
    if selected {
        button.primary()
    } else {
        button.outline()
    }
}

fn row() -> gpui::Div {
    div().flex().flex_row().flex_wrap().gap_2()
}

fn text_of(state: &Entity<InputState>, cx: &gpui::App) -> String {
    state.read(cx).value().to_string()
}

fn clear(state: &Entity<InputState>, window: &mut Window, cx: &mut gpui::App) {
    state.update(cx, |s, cx| s.set_value("", window, cx));
}

pub struct Wizard {
    step: Step,
    form: FormValues,
    base: Config,
    inputs: Inputs,
    disks: Vec<DiskEntry>,
    disks_loading: bool,
    disks_error: Option<String>,
    iso_editions: Vec<String>,
    iso_scanning: bool,
    existing_install: bool,
    loaded_hash: Option<String>,
    saved_hash: Option<String>,
    config: Option<Config>,
    options: PlanOptions,
    plan: PlanState,
    overwrite_pending: bool,
    error: Option<String>,
    confirm: Option<Entity<ConfirmView>>,
    _confirm_sub: Option<Subscription>,
    request: Option<StartRequest>,
    started: bool,
}

impl Wizard {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let path = config_path();
        let loaded_hash = file_hash(&path);
        let (base, mut load_note) = match Config::load(&path) {
            Ok(c) => (c, None),
            Err(winplay_core::config::ConfigError::Read { .. }) => (example_config(), None),
            Err(e) => (example_config(), Some(e.to_string())),
        };
        let mut form = FormValues::from_config(&base);
        if loaded_hash.is_none() {
            // Sem arquivo: parte do exemplo, mas sem o disco e a ISO de mentira.
            form.disco.clear();
            form.iso.clear();
        }
        if let Some(note) = load_note.take() {
            // Arquivo ilegível: o assistente recomeça do exemplo e avisa antes de gravar.
            form.disco.clear();
            form.iso.clear();
            load_note = Some(tf("wizard.load_failed", &[("error", &note)]));
        }
        let inputs = Inputs {
            disco: input(window, cx, t("ph.disco"), &form.disco, false),
            particao: input(window, cx, t("ph.particao"), &form.particao, false),
            tamanho: input(window, cx, t("ph.tamanho"), &form.tamanho, false),
            iso: input(window, cx, t("ph.iso"), &form.iso, false),
            edicao: input(window, cx, t("ph.edicao"), &form.edicao, false),
            idioma: input(window, cx, t("ph.idioma"), &form.idioma, false),
            teclado: input(window, cx, t("ph.teclado"), &form.teclado, false),
            fuso: input(window, cx, t("ph.fuso"), &form.fuso, false),
            chave: input(window, cx, t("ph.chave"), &form.chave, false),
            usuario: input(window, cx, t("ph.usuario"), &form.usuario, false),
            senha1: input(window, cx, t("ph.senha"), "", true),
            senha2: input(window, cx, t("ph.senha2"), "", true),
            computador: input(window, cx, t("ph.computador"), &form.computador, false),
            wifi_ssid: input(window, cx, t("ph.wifi_ssid"), &form.wifi_ssid, false),
            wifi_senha: input(window, cx, t("ph.wifi_senha"), "", true),
            drivers: input(window, cx, t("ph.drivers"), &form.drivers, false),
            manter: input(window, cx, t("ph.manter"), &form.manter, false),
            remover: input(window, cx, t("ph.remover"), &form.remover, false),
            apps: input(window, cx, t("ph.apps"), &form.apps_winget, false),
            game_nome: input(window, cx, t("ph.game_nome"), "", false),
            game_id: input(window, cx, t("ph.game_id"), "", false),
            game_processo: input(window, cx, t("ph.game_processo"), "", false),
            biblioteca: input(
                window,
                cx,
                t("ph.biblioteca"),
                match &form.biblioteca {
                    LibraryChoice::Criar(s) | LibraryChoice::Existente(s) => s,
                    LibraryChoice::Nenhuma => "",
                },
                false,
            ),
        };
        let mut wizard = Self {
            step: Step::Disco,
            form,
            base,
            inputs,
            disks: Vec::new(),
            disks_loading: false,
            disks_error: None,
            iso_editions: Vec::new(),
            iso_scanning: false,
            existing_install: false,
            loaded_hash,
            saved_hash: None,
            config: None,
            options: PlanOptions::default(),
            plan: PlanState::Idle,
            overwrite_pending: false,
            error: load_note,
            confirm: None,
            _confirm_sub: None,
            request: None,
            started: false,
        };
        wizard.refresh_system(cx);
        wizard
    }

    pub fn take_request(&mut self) -> Option<StartRequest> {
        self.request.take()
    }

    /// Lê os discos e confere se já existe uma instalação (o assistente só serve para a primeira).
    fn refresh_system(&mut self, cx: &mut Context<Self>) {
        if self.disks_loading {
            return;
        }
        self.disks_loading = true;
        cx.notify();
        spawn_job(
            cx,
            |_| {
                (
                    load_disks(&EXEC),
                    store().load().map(|s| s.is_some()).unwrap_or(false),
                )
            },
            |_, _, _| {},
            |this, (disks, existing), _| {
                this.disks_loading = false;
                this.existing_install = existing;
                match disks {
                    Ok(d) => {
                        this.disks = d;
                        this.disks_error = None;
                    }
                    Err(e) => this.disks_error = Some(e),
                }
            },
        );
    }

    /// Copia o texto dos campos para o formulário.
    fn sync_form(&mut self, cx: &gpui::App) {
        let i = &self.inputs;
        let f = &mut self.form;
        f.disco = text_of(&i.disco, cx);
        f.particao = text_of(&i.particao, cx);
        f.tamanho = text_of(&i.tamanho, cx);
        f.iso = text_of(&i.iso, cx);
        f.edicao = text_of(&i.edicao, cx);
        f.idioma = text_of(&i.idioma, cx);
        f.teclado = text_of(&i.teclado, cx);
        f.fuso = text_of(&i.fuso, cx);
        f.chave = text_of(&i.chave, cx);
        f.usuario = text_of(&i.usuario, cx);
        f.computador = text_of(&i.computador, cx);
        f.wifi_ssid = text_of(&i.wifi_ssid, cx);
        f.drivers = text_of(&i.drivers, cx);
        f.manter = text_of(&i.manter, cx);
        f.remover = text_of(&i.remover, cx);
        f.apps_winget = text_of(&i.apps, cx);
        let lib = text_of(&i.biblioteca, cx);
        f.biblioteca = match &f.biblioteca {
            LibraryChoice::Nenhuma => LibraryChoice::Nenhuma,
            LibraryChoice::Criar(_) => LibraryChoice::Criar(lib),
            LibraryChoice::Existente(_) => LibraryChoice::Existente(lib),
        };
    }

    fn validate_step(&self, cx: &gpui::App) -> Result<(), String> {
        let f = &self.form;
        match self.step {
            Step::Disco => {
                if f.disco.trim().is_empty() {
                    return Err(t("err.disco").to_string());
                }
                if f.modo == Modo::ParticaoExistente && f.particao.trim().is_empty() {
                    return Err(t("err.particao").to_string());
                }
            }
            Step::Iso => {
                if f.iso.trim().is_empty() || f.edicao.trim().is_empty() {
                    return Err(t("err.iso").to_string());
                }
            }
            Step::Conta => {
                if f.usuario.trim().is_empty() {
                    return Err(t("err.usuario").to_string());
                }
                if f.senha == Senha::Prompt {
                    let a = self.inputs.senha1.read(cx).value();
                    let b = self.inputs.senha2.read(cx).value();
                    if a.is_empty() {
                        return Err(t("err.senha_vazia").to_string());
                    }
                    if a != b {
                        return Err(t("err.senha_diferente").to_string());
                    }
                }
                if !f.wifi_ssid.trim().is_empty()
                    && !f.wifi_aberta
                    && self.inputs.wifi_senha.read(cx).value().is_empty()
                {
                    return Err(t("err.wifi_senha").to_string());
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn go_next(&mut self, cx: &mut Context<Self>, window: &mut Window) {
        self.sync_form(cx);
        if let Err(e) = self.validate_step(cx) {
            self.error = Some(e);
            cx.notify();
            return;
        }
        self.error = None;
        match self.step {
            Step::Jogos => {
                self.step = Step::Revisao;
                self.start_review(false, cx);
            }
            Step::Revisao => {
                let PlanState::Ready { plan, .. } = &self.plan else {
                    return;
                };
                if !plan.is_executable() || self.existing_install {
                    return;
                }
                let plan = (**plan).clone();
                let view = cx.new(|cx| ConfirmView::new(plan, window, cx));
                self._confirm_sub = Some(cx.subscribe_in(
                    &view,
                    window,
                    |this, view, event: &ConfirmEvent, window, cx| match event {
                        ConfirmEvent::Accepted => this.on_confirmed(view, window, cx),
                    },
                ));
                self.confirm = Some(view);
                self.step = Step::Confirmacao;
            }
            Step::Confirmacao => {}
            other => self.step = Step::at(other.index() + 1),
        }
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.overwrite_pending = false;
        if self.step == Step::Confirmacao {
            self.confirm = None;
            self._confirm_sub = None;
        }
        if self.step.index() > 0 {
            self.step = Step::at(self.step.index() - 1);
        }
        cx.notify();
    }

    /// Passo da revisão: grava o YAML (avisando se mudou fora da GUI) e monta o plano.
    fn start_review(&mut self, overwrite: bool, cx: &mut Context<Self>) {
        let config = match self.form.to_config(&self.base) {
            Ok(c) => c,
            Err(e) => {
                self.error = Some(e);
                self.step = Step::Jogos;
                cx.notify();
                return;
            }
        };
        let path = config_path();
        if !overwrite
            && needs_overwrite_warning(self.loaded_hash.as_deref(), file_hash(&path).as_deref())
        {
            self.overwrite_pending = true;
            self.plan = PlanState::Idle;
            cx.notify();
            return;
        }
        self.overwrite_pending = false;
        match save_yaml(&path, &config) {
            Ok(hash) => {
                self.loaded_hash = Some(hash.clone());
                self.saved_hash = Some(hash);
            }
            Err(e) => {
                self.error = Some(tf("err.save", &[("error", &e)]));
                self.step = Step::Jogos;
                cx.notify();
                return;
            }
        }
        self.config = Some(config);
        self.build_plan(cx);
    }

    fn build_plan(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.config.clone() else {
            return;
        };
        let options = self.options;
        self.plan = PlanState::Building;
        cx.notify();
        spawn_job(
            cx,
            move |_| {
                let e = env();
                let plan =
                    plan::build(e, &SevenZipIso { env: e }, &config, options, &mut RandomIds);
                let text = plan::render_text(&plan);
                (plan, text)
            },
            |_, _, _| {},
            |this, (plan, text), _| {
                this.plan = PlanState::Ready {
                    plan: Box::new(plan),
                    text,
                };
            },
        );
    }

    /// O core aceitou a confirmação: monta o pedido de instalação e some com as senhas dos campos.
    fn on_confirmed(
        &mut self,
        view: &Entity<ConfirmView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(confirmed) = view.update(cx, |v, _| v.take_confirmed()) else {
            return;
        };
        let Some(config) = self.config.clone() else {
            return;
        };
        let path = config_path();
        let current = file_hash(&path);
        if current.is_none() || current != self.saved_hash {
            self.error = Some(t("err.config_changed").to_string());
            cx.notify();
            return;
        }
        let secret = |state: &Entity<InputState>, cx: &gpui::App| {
            Zeroizing::new(state.read(cx).value().to_string())
        };
        let mut secrets = Secrets::default();
        if config.windows.senha == Senha::Prompt {
            secrets.senha = Some(secret(&self.inputs.senha1, cx));
        }
        if config
            .windows
            .rede
            .as_ref()
            .and_then(|r| r.wifi.as_ref())
            .is_some_and(|w| w.senha == Senha::Prompt)
        {
            secrets.wifi_senha = Some(secret(&self.inputs.wifi_senha, cx));
        }
        for state in [
            &self.inputs.senha1,
            &self.inputs.senha2,
            &self.inputs.wifi_senha,
        ] {
            clear(state, window, cx);
        }
        self.request = Some(StartRequest {
            confirmed,
            config,
            hash: current.unwrap_or_default(),
            secrets,
        });
        self.started = true;
        self.confirm = None;
        self._confirm_sub = None;
        cx.emit(WizardEvent::Ready);
        cx.notify();
    }

    /// Abre o gerenciador de arquivos nativo para escolher a ISO do Windows.
    fn browse_iso(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        pick_path(
            window,
            cx,
            PickKind::IsoFile,
            t("picker.iso"),
            |this, path, window, cx| {
                let text = path.display().to_string();
                this.form.iso = text.clone();
                this.inputs
                    .iso
                    .update(cx, |s, cx| s.set_value(text, window, cx));
                this.inspect_iso(path, cx);
            },
            |this, err, _| {
                this.error = Some(err);
            },
        );
    }

    /// Lê as edições disponíveis na ISO escolhida para oferecer seleção por clique.
    fn inspect_iso(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.iso_scanning = true;
        self.iso_editions.clear();
        cx.notify();
        spawn_job(
            cx,
            move |_| {
                let e = env();
                SevenZipIso { env: e }
                    .inspect(&path)
                    .map(|info| {
                        info.images
                            .into_iter()
                            .map(|img| img.name)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            },
            |_, _, _| {},
            |this, editions, _| {
                this.iso_scanning = false;
                this.iso_editions = editions;
            },
        );
    }

    /// Abre o gerenciador de arquivos nativo para escolher a pasta opcional de drivers.
    fn browse_drivers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        pick_path(
            window,
            cx,
            PickKind::Directory,
            t("picker.drivers"),
            |this, path, window, cx| {
                let text = path.display().to_string();
                this.form.drivers = text.clone();
                this.inputs
                    .drivers
                    .update(cx, |s, cx| s.set_value(text, window, cx));
            },
            |this, err, _| {
                this.error = Some(err);
            },
        );
    }

    // ---- passos ----

    fn step_disco(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let mut list = div().flex().flex_col().gap_2();
        for (i, d) in self.disks.iter().enumerate() {
            let selected = d.by_id == self.form.disco.trim();
            let by_id = d.by_id.clone();
            let mut item = div()
                .id(("disk", i))
                .cursor_pointer()
                .p_3()
                .rounded_lg()
                .bg(if selected {
                    cx.theme().primary.opacity(0.12)
                } else {
                    cx.theme().muted
                })
                .border_1()
                .border_color(if selected {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .hover(|s| s.border_color(cx.theme().primary))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.form.disco = by_id.clone();
                    this.inputs
                        .disco
                        .update(cx, |s, cx| s.set_value(by_id.clone(), window, cx));
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::HardDrive)
                                .w(px(16.))
                                .h(px(16.))
                                .text_color(if selected {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                }),
                        )
                        .child(div().font_semibold().child(d.summary())),
                )
                .child(ui::muted(cx, d.by_id.clone()));
            let mut tags = row();
            if d.mounted {
                tags = tags.child(ui::badge(
                    cx.theme().warning,
                    tf("disk.mounted", &[("mounts", &d.mounts.join(", "))]),
                ));
            }
            if d.removable {
                tags = tags.child(ui::badge(cx.theme().warning, t("disk.removable")));
            }
            if d.mounted || d.removable {
                item = item.child(tags);
            }
            list = list.child(item);
        }
        let disks_block = if self.disks_loading {
            div().child(ui::muted(cx, t("wizard.disks.loading")))
        } else if let Some(e) = &self.disks_error {
            div().child(ui::colored(cx.theme().danger, e.clone()))
        } else if self.disks.is_empty() {
            div().child(ui::muted(cx, t("wizard.disks.none")))
        } else {
            list
        };
        let modo = self.form.modo;
        let modos = [
            ("modo-livre", "modo.espaco_livre", Modo::EspacoLivre),
            (
                "modo-part",
                "modo.particao_existente",
                Modo::ParticaoExistente,
            ),
            ("modo-disco", "modo.disco_inteiro", Modo::DiscoInteiro),
        ];
        let mut mode_card = ui::section_card(cx, t("field.modo"))
            .child(row().children(modos.into_iter().map(|(id, key, m)| {
                choice(id, t(key), modo == m).on_click(cx.listener(move |this, _, _, cx| {
                    this.form.modo = m;
                    cx.notify();
                }))
            })))
            .child(ui::muted(
                cx,
                t(match modo {
                    Modo::EspacoLivre => "modo.espaco_livre.help",
                    Modo::ParticaoExistente => "modo.particao_existente.help",
                    Modo::DiscoInteiro => "modo.disco_inteiro.help",
                }),
            ));
        if modo == Modo::ParticaoExistente {
            mode_card = mode_card.child(ui::field(
                cx,
                t("field.particao"),
                Input::new(&self.inputs.particao),
            ));
        }
        if modo == Modo::EspacoLivre {
            mode_card = mode_card.child(ui::field(
                cx,
                t("field.tamanho"),
                Input::new(&self.inputs.tamanho),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                ui::card(cx)
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(ui::muted(cx, t("wizard.disco.help")))
                            .child(
                                Button::new("disks-reload")
                                    .icon(Icon::new(IconName::RefreshCw))
                                    .label(t("wizard.disks.reload"))
                                    .outline()
                                    .disabled(self.disks_loading)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.refresh_system(cx)),
                                    ),
                            ),
                    )
                    .child(disks_block)
                    .child(ui::field(
                        cx,
                        t("field.disco"),
                        Input::new(&self.inputs.disco),
                    )),
            )
            .child(mode_card)
    }

    fn step_esp(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let esp = self.form.esp;
        ui::card(cx)
            .gap_3()
            .child(ui::muted(cx, t("wizard.esp.help")))
            .child(
                row().children([
                    choice("esp-nova", t("esp.nova"), esp == EspMode::Nova).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.form.esp = EspMode::Nova;
                            cx.notify();
                        },
                    )),
                    choice(
                        "esp-existente",
                        t("esp.existente"),
                        esp == EspMode::Existente,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.form.esp = EspMode::Existente;
                        cx.notify();
                    })),
                ]),
            )
            .child(ui::muted(
                cx,
                t(match esp {
                    EspMode::Nova => "esp.nova.help",
                    EspMode::Existente => "esp.existente.help",
                }),
            ))
    }

    fn step_iso(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let i = &self.inputs;
        let current_edition = text_of(&i.edicao, cx);
        let iso_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(&i.iso)))
            .child(
                Button::new("browse-iso")
                    .icon(Icon::new(IconName::FolderOpen))
                    .label(t("wizard.iso.browse"))
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.browse_iso(window, cx))),
            );
        let mut iso_card = ui::card(cx)
            .gap_3()
            .child(ui::muted(cx, t("wizard.iso.help")))
            .child(ui::field(cx, t("field.iso"), iso_row));
        if self.iso_scanning {
            iso_card = iso_card.child(ui::muted(cx, t("wizard.iso.scanning")));
        } else if !self.iso_editions.is_empty() {
            let edition_buttons = self.iso_editions.iter().enumerate().map(|(idx, name)| {
                let selected = current_edition.trim() == name;
                let value = name.clone();
                let btn = Button::new(("iso-ed", idx)).label(name.clone());
                let btn = if selected {
                    btn.primary()
                } else {
                    btn.outline()
                };
                btn.on_click(cx.listener(move |this, _, window, cx| {
                    this.form.edicao = value.clone();
                    this.inputs
                        .edicao
                        .update(cx, |s, cx| s.set_value(value.clone(), window, cx));
                    cx.notify();
                }))
            });
            iso_card = iso_card.child(ui::field(
                cx,
                t("wizard.iso.editions"),
                row().children(edition_buttons),
            ));
        }
        iso_card = iso_card
            .child(ui::field(cx, t("field.edicao"), Input::new(&i.edicao)))
            .child(ui::two_col(
                ui::field(cx, t("field.idioma"), Input::new(&i.idioma)),
                ui::field(cx, t("field.teclado"), Input::new(&i.teclado)),
            ))
            .child(ui::two_col(
                ui::field(cx, t("field.fuso"), Input::new(&i.fuso)),
                ui::field(cx, t("field.chave"), Input::new(&i.chave)),
            ));
        iso_card
    }

    fn step_conta(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let senha = self.form.senha;
        let i = &self.inputs;
        let mut account_card = ui::card(cx)
            .gap_3()
            .child(ui::two_col(
                ui::field(cx, t("field.usuario"), Input::new(&i.usuario)),
                ui::field(cx, t("field.computador"), Input::new(&i.computador)),
            ))
            .child(ui::field(
                cx,
                t("field.senha_modo"),
                row().children([
                    choice("senha-prompt", t("senha.prompt"), senha == Senha::Prompt).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.form.senha = Senha::Prompt;
                            cx.notify();
                        }),
                    ),
                    choice("senha-vazia", t("senha.vazia"), senha == Senha::Vazia).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.form.senha = Senha::Vazia;
                            cx.notify();
                        }),
                    ),
                ]),
            ));
        if senha == Senha::Prompt {
            account_card = account_card
                .child(ui::muted(cx, t("wizard.senha.help")))
                .child(ui::two_col(
                    ui::field(cx, t("field.senha"), Input::new(&i.senha1)),
                    ui::field(cx, t("field.senha2"), Input::new(&i.senha2)),
                ));
        }
        let mut net_card = ui::card(cx).gap_3().child(ui::field(
            cx,
            t("field.wifi_ssid"),
            Input::new(&i.wifi_ssid),
        ));
        let has_ssid = !text_of(&i.wifi_ssid, cx).trim().is_empty();
        if has_ssid {
            let aberta = self.form.wifi_aberta;
            net_card = net_card
                .child(
                    Checkbox::new("wifi-aberta")
                        .label(t("field.wifi_aberta"))
                        .checked(aberta)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.form.wifi_aberta = *checked;
                            cx.notify();
                        })),
                )
                .when(!aberta, |c| {
                    c.child(ui::field(
                        cx,
                        t("field.wifi_senha"),
                        Input::new(&i.wifi_senha),
                    ))
                });
        }
        let drivers_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(&i.drivers)))
            .child(
                Button::new("browse-drivers")
                    .icon(Icon::new(IconName::FolderOpen))
                    .label(t("wizard.drivers.browse"))
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| this.browse_drivers(window, cx))),
            );
        net_card = net_card.child(ui::field(cx, t("field.drivers"), drivers_row));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(account_card)
            .child(net_card)
    }

    fn step_debloat(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let perfil = self.form.perfil;
        let i = &self.inputs;
        let perfis = [
            ("perfil-min", "perfil.minimo", Perfil::Minimo),
            ("perfil-gamer", "perfil.gamer", Perfil::Gamer),
            ("perfil-agr", "perfil.agressivo", Perfil::Agressivo),
        ];
        ui::card(cx)
            .gap_3()
            .child(ui::field(
                cx,
                t("field.perfil"),
                row().children(perfis.into_iter().map(|(id, key, p)| {
                    choice(id, t(key), perfil == p).on_click(cx.listener(move |this, _, _, cx| {
                        this.form.perfil = p;
                        cx.notify();
                    }))
                })),
            ))
            .child(ui::muted(
                cx,
                t(match perfil {
                    Perfil::Minimo => "perfil.minimo.help",
                    Perfil::Gamer => "perfil.gamer.help",
                    Perfil::Agressivo => "perfil.agressivo.help",
                }),
            ))
            .child(ui::two_col(
                ui::field(cx, t("field.manter"), Input::new(&i.manter)),
                ui::field(cx, t("field.remover"), Input::new(&i.remover)),
            ))
            .child(ui::field(cx, t("field.apps"), Input::new(&i.apps)))
            .child(ui::muted(cx, t("wizard.apps.help")))
    }

    fn add_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let nome = text_of(&self.inputs.game_nome, cx).trim().to_string();
        let id = text_of(&self.inputs.game_id, cx);
        let processo = text_of(&self.inputs.game_processo, cx).trim().to_string();
        let Ok(steam_id) = id.trim().parse::<u32>() else {
            self.error = Some(t("err.game_id").to_string());
            cx.notify();
            return;
        };
        if nome.is_empty() || processo.is_empty() {
            self.error = Some(t("err.game_fields").to_string());
            cx.notify();
            return;
        }
        self.error = None;
        self.form.jogos.push(Jogo {
            nome,
            steam_id,
            processo,
            autostart: false,
        });
        for state in [
            &self.inputs.game_nome,
            &self.inputs.game_id,
            &self.inputs.game_processo,
        ] {
            clear(state, window, cx);
        }
        cx.notify();
    }

    fn step_jogos(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let mut games = div().flex().flex_col().gap_1();
        for (i, j) in self.form.jogos.iter().enumerate() {
            games = games.child(
                row()
                    .items_center()
                    .child(
                        div()
                            .w(px(260.))
                            .child(format!("{} (Steam {}, {})", j.nome, j.steam_id, j.processo)),
                    )
                    .child(
                        Button::new(("game-rm", i))
                            .label(t("common.remove"))
                            .outline()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if i < this.form.jogos.len() {
                                    this.form.jogos.remove(i);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        let lib = self.form.biblioteca.clone();
        let (retorno, shell) = (self.form.retorno, self.form.shell);
        let n = &self.inputs;
        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::heading(t("wizard.jogos.title")))
            .child(if self.form.jogos.is_empty() {
                div().child(ui::muted(cx, t("wizard.jogos.none")))
            } else {
                games
            })
            .child(
                row()
                    .child(Input::new(&n.game_nome))
                    .child(Input::new(&n.game_id))
                    .child(Input::new(&n.game_processo)),
            )
            .child(
                div().child(
                    Button::new("game-add")
                        .label(t("wizard.jogos.add"))
                        .outline()
                        .on_click(cx.listener(|this, _, window, cx| this.add_game(window, cx))),
                ),
            )
            .child(ui::heading(t("wizard.lib.title")))
            .child(ui::muted(cx, t("wizard.lib.help")))
            .child(
                row().children([
                    choice("lib-none", t("lib.nenhuma"), lib == LibraryChoice::Nenhuma).on_click(
                        cx.listener(|this, _, window, cx| {
                            clear(&this.inputs.biblioteca, window, cx);
                            this.form.biblioteca = LibraryChoice::Nenhuma;
                            cx.notify();
                        }),
                    ),
                    choice(
                        "lib-criar",
                        t("lib.criar"),
                        matches!(lib, LibraryChoice::Criar(_)),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        clear(&this.inputs.biblioteca, window, cx);
                        this.form.biblioteca = LibraryChoice::Criar(String::new());
                        cx.notify();
                    })),
                    choice(
                        "lib-existente",
                        t("lib.existente"),
                        matches!(lib, LibraryChoice::Existente(_)),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        clear(&this.inputs.biblioteca, window, cx);
                        this.form.biblioteca = LibraryChoice::Existente(String::new());
                        cx.notify();
                    })),
                ]),
            );
        match lib {
            LibraryChoice::Nenhuma => {}
            LibraryChoice::Criar(_) => {
                col = col.child(ui::field(
                    cx,
                    t("field.lib_tamanho"),
                    Input::new(&n.biblioteca),
                ));
            }
            LibraryChoice::Existente(_) => {
                col = col.child(ui::field(
                    cx,
                    t("field.lib_partuuid"),
                    Input::new(&n.biblioteca),
                ));
            }
        }
        col.child(ui::heading(t("wizard.sessao.title")))
            .child(ui::field(
                cx,
                t("field.retorno"),
                row().children([
                    choice(
                        "ret-reboot",
                        t("retorno.reboot"),
                        retorno == Retorno::Reboot,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.form.retorno = Retorno::Reboot;
                        cx.notify();
                    })),
                    choice(
                        "ret-hib",
                        t("retorno.hibernate"),
                        retorno == Retorno::Hibernate,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.form.retorno = Retorno::Hibernate;
                        cx.notify();
                    })),
                ]),
            ))
            .child(ui::field(
                cx,
                t("field.shell"),
                row().children([
                    choice("shell-desktop", t("shell.desktop"), shell == Shell::Desktop).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.form.shell = Shell::Desktop;
                            cx.notify();
                        }),
                    ),
                    choice(
                        "shell-bigpicture",
                        t("shell.bigpicture"),
                        shell == Shell::SteamBigpicture,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.form.shell = Shell::SteamBigpicture;
                        cx.notify();
                    })),
                ]),
            ))
    }

    fn step_revisao(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div().flex().flex_col().gap_3();
        if self.existing_install {
            col = col.child(ui::colored(cx.theme().danger, t("wizard.existing_install")));
        }
        if self.overwrite_pending {
            return col.child(
                ui::card(cx)
                    .border_color(cx.theme().warning)
                    .child(ui::colored(cx.theme().warning, t("wizard.overwrite.title")))
                    .child(ui::muted(
                        cx,
                        tf(
                            "wizard.overwrite.body",
                            &[("path", &config_path().display().to_string())],
                        ),
                    ))
                    .child(
                        row().children([
                            Button::new("overwrite-yes")
                                .label(t("wizard.overwrite.yes"))
                                .danger()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.start_review(true, cx)),
                                ),
                            Button::new("overwrite-no")
                                .label(t("common.cancel"))
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                        ]),
                    ),
            );
        }
        match &self.plan {
            PlanState::Idle => col.child(ui::muted(cx, t("wizard.plan.idle"))),
            PlanState::Building => col.child(ui::muted(cx, t("wizard.plan.building"))),
            PlanState::Ready { plan, text } => {
                let errors = plan.count(winplay_core::Severity::Error);
                let warnings = plan.count(winplay_core::Severity::Warning);
                let summary_color = if errors > 0 {
                    cx.theme().danger
                } else if warnings > 0 {
                    cx.theme().warning
                } else {
                    cx.theme().success
                };
                col = col
                    .child(ui::colored(
                        summary_color,
                        tf(
                            "review.summary",
                            &[
                                ("errors", &errors.to_string()),
                                ("warnings", &warnings.to_string()),
                            ],
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(plan.issues.iter().map(|issue| {
                                let color = ui::severity_color(cx, issue.severity);
                                let label = match issue.severity {
                                    winplay_core::Severity::Error => t("severity.error"),
                                    winplay_core::Severity::Warning => t("severity.warning"),
                                    winplay_core::Severity::Info => t("severity.info"),
                                };
                                let mut item = ui::card(cx).border_color(color).child(
                                    row()
                                        .child(ui::colored(color, label))
                                        .child(div().child(issue.message.clone())),
                                );
                                if let Some(hint) = &issue.hint {
                                    item = item
                                        .child(ui::muted(cx, tf("review.hint", &[("hint", hint)])));
                                }
                                item
                            })),
                    )
                    .child(ui::heading(t("review.options")))
                    .child(
                        row().children([
                            Checkbox::new("opt-removable")
                                .label(t("opt.allow_removable"))
                                .checked(self.options.allow_removable)
                                .on_click(cx.listener(|this, c: &bool, _, cx| {
                                    this.options.allow_removable = *c;
                                    cx.notify();
                                })),
                            Checkbox::new("opt-share-esp")
                                .label(t("opt.share_esp"))
                                .checked(self.options.share_esp_with_windows)
                                .on_click(cx.listener(|this, c: &bool, _, cx| {
                                    this.options.share_esp_with_windows = *c;
                                    cx.notify();
                                })),
                            Checkbox::new("opt-wipe")
                                .label(t("opt.wipe"))
                                .checked(self.options.wipe)
                                .on_click(cx.listener(|this, c: &bool, _, cx| {
                                    this.options.wipe = *c;
                                    cx.notify();
                                })),
                        ]),
                    )
                    .child(
                        div().child(
                            Button::new("plan-rebuild")
                                .label(t("review.rebuild"))
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.build_plan(cx))),
                        ),
                    )
                    .child(ui::heading(t("review.plan")))
                    .child(
                        div()
                            .id("plan-text")
                            .max_h(px(420.))
                            .overflow_y_scroll()
                            .child(ui::mono_box(cx, text.clone())),
                    );
                col
            }
        }
    }
}

impl Render for Wizard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.step.index();
        let total = STEPS.len();
        let progress_pct = ((current + 1) as f32) / (total as f32);
        let pills = row().children(STEPS.iter().enumerate().map(|(i, (step, key))| {
            let step = *step;
            let done = i < current;
            let active = i == current;
            let (bg, border, fg) = if active {
                (
                    cx.theme().primary,
                    cx.theme().primary,
                    cx.theme().primary_foreground,
                )
            } else if done {
                (
                    cx.theme().success.opacity(0.14),
                    cx.theme().success.opacity(0.45),
                    cx.theme().success,
                )
            } else {
                (
                    cx.theme().muted,
                    cx.theme().border,
                    cx.theme().muted_foreground,
                )
            };
            let mut chip = div()
                .id(("step-pill", i))
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_xs()
                .font_medium()
                .text_color(fg)
                .flex()
                .flex_row()
                .items_center()
                .gap_1();
            if done {
                chip = chip
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.started {
                            this.error = None;
                            this.overwrite_pending = false;
                            if this.step == Step::Confirmacao {
                                this.confirm = None;
                                this._confirm_sub = None;
                            }
                            this.step = step;
                            cx.notify();
                        }
                    }))
                    .child(Icon::new(IconName::Check).w(px(12.)).h(px(12.)));
            }
            chip.child(format!("{}. {}", i + 1, t(key)))
        }));
        let header = div().flex().flex_col().gap_2().child(pills).child(
            div()
                .w_full()
                .h(px(4.))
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
        );

        let body = if self.started {
            ui::card(cx).child(ui::colored(cx.theme().success, t("wizard.started")))
        } else {
            match self.step {
                Step::Disco => self.step_disco(cx),
                Step::Esp => self.step_esp(cx),
                Step::Iso => self.step_iso(cx),
                Step::Conta => self.step_conta(cx),
                Step::Debloat => self.step_debloat(cx),
                Step::Jogos => self.step_jogos(cx),
                Step::Revisao => self.step_revisao(cx),
                Step::Confirmacao => match &self.confirm {
                    Some(view) => div().child(view.clone()),
                    None => div(),
                },
            }
        };

        let can_next = match (&self.step, &self.plan) {
            (Step::Revisao, PlanState::Ready { plan, .. }) => {
                plan.is_executable() && !self.existing_install && !self.overwrite_pending
            }
            (Step::Revisao, _) => false,
            _ => true,
        };
        let next_label = if self.step == Step::Revisao {
            t("wizard.to_confirm")
        } else {
            t("wizard.next")
        };
        let mut footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border);
        let back_slot = if self.step.index() > 0 && !self.started {
            div().child(
                Button::new("wizard-back")
                    .icon(Icon::new(IconName::ArrowLeft))
                    .label(t("wizard.back"))
                    .outline()
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
            )
        } else {
            div()
        };
        footer = footer.child(back_slot);
        if self.step != Step::Confirmacao && !self.started {
            footer = footer.child(
                Button::new("wizard-next")
                    .icon(Icon::new(IconName::ArrowRight))
                    .label(next_label)
                    .primary()
                    .disabled(!can_next)
                    .on_click(cx.listener(|this, _, window, cx| this.go_next(cx, window))),
            );
        }

        let mut col = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(ui::page_header(cx, t("wizard.title"), t("wizard.subtitle")))
            .child(header);
        if let Some(e) = &self.error {
            col = col.child(
                ui::card(cx)
                    .border_color(cx.theme().danger)
                    .child(ui::colored(cx.theme().danger, e.clone())),
            );
        }
        col.child(body).child(footer)
    }
}

fn example_config() -> Config {
    Config::parse(EXAMPLE).expect("o exemplo embutido é sempre válido")
}
