//! Tela Assistente (spec, seção 5.1): disco e modo, ESP, ISO e edição, conta e rede,
//! debloat e apps, jogos, revisão do plano e confirmação.

use std::path::PathBuf;

use gpui::{
    AppContext as _, Context, ElementId, Entity, EventEmitter, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::Icon;
use gpui_component::IndexPath;
use gpui_component::StyledExt as _;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_component::{ActiveTheme, Disableable};
use gpui_kit_assets::IconName;
use winplay_core::config::{Config, EXAMPLE, EspMode, Jogo, Modo, Perfil, Retorno, Senha, Shell};
use winplay_core::plan::{self, Plan, PlanOptions, RandomIds};
use winplay_core::render::{self, Secrets};
use winplay_core::stage::iso::{IsoInspector, SevenZipIso};
use zeroize::Zeroizing;

use crate::confirm::{ConfirmEvent, ConfirmView};
use crate::disks::{DiskEntry, load_disks};
use crate::env::{EXEC, config_path, env, file_hash, store};
use crate::form::{FormValues, LibraryChoice, needs_overwrite_warning, save_yaml};
use crate::i18n::{t, tf};
use crate::install_view::StartRequest;
use crate::picker::{PickKind, pick_path};
use crate::presets::{self, CUSTOM_VALUE, OptionItem};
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

type OptSelect = Entity<SelectState<SearchableVec<OptionItem>>>;

struct Selects {
    tamanho: OptSelect,
    particao: OptSelect,
    edicao: OptSelect,
    idioma: OptSelect,
    teclado: OptSelect,
    fuso: OptSelect,
    app_preset: OptSelect,
    debloat_keep: OptSelect,
    debloat_remove: OptSelect,
    game_preset: OptSelect,
    lib_tamanho: OptSelect,
    lib_particao: OptSelect,
}

#[derive(Default)]
struct CustomFlags {
    tamanho: bool,
    particao: bool,
    edicao: bool,
    idioma: bool,
    teclado: bool,
    fuso: bool,
    lib_tamanho: bool,
    lib_particao: bool,
}

fn make_select(
    window: &mut Window,
    cx: &mut Context<Wizard>,
    items: Vec<OptionItem>,
    initial: Option<&str>,
    searchable: bool,
) -> (OptSelect, bool) {
    let idx = initial.and_then(|v| presets::find_index(&items, v));
    let is_custom = idx
        .and_then(|i| items.get(i))
        .is_some_and(|item| item.value == CUSTOM_VALUE);
    let state = cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(items),
            idx.map(IndexPath::new),
            window,
            cx,
        )
        .searchable(searchable)
    });
    (state, is_custom)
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
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_2()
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
    selects: Selects,
    custom: CustomFlags,
    _select_subs: Vec<Subscription>,
    disks: Vec<DiskEntry>,
    disks_loading: bool,
    disks_error: Option<String>,
    iso_editions: Vec<String>,
    iso_languages: Vec<String>,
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
        let mut wizard = Self::build_with_form(base, form, loaded_hash, load_note, window, cx);
        wizard.refresh_system(window, cx);
        wizard
    }

    fn build_with_form(
        base: Config,
        form: FormValues,
        loaded_hash: Option<String>,
        load_note: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
        let custom_label = t("select.custom");
        let (tamanho_sel, tamanho_custom) = make_select(
            window,
            cx,
            presets::windows_sizes(custom_label),
            Some(&form.tamanho),
            false,
        );
        let (particao_sel, particao_custom) = make_select(
            window,
            cx,
            vec![OptionItem::custom(custom_label)],
            Some(&form.particao),
            false,
        );
        let (edicao_sel, edicao_custom) = make_select(
            window,
            cx,
            presets::editions(&[], custom_label),
            Some(&form.edicao),
            false,
        );
        let (idioma_sel, idioma_custom) = make_select(
            window,
            cx,
            presets::languages(&[], custom_label),
            Some(&form.idioma),
            true,
        );
        let (teclado_sel, teclado_custom) = make_select(
            window,
            cx,
            presets::keyboards(custom_label),
            Some(&form.teclado),
            true,
        );
        let (fuso_sel, fuso_custom) = make_select(
            window,
            cx,
            presets::timezones(custom_label),
            Some(&form.fuso),
            true,
        );
        let (app_preset_sel, _) = make_select(window, cx, presets::popular_apps(), None, true);
        let (debloat_keep_sel, _) = make_select(
            window,
            cx,
            presets::debloat_keep_options(form.perfil),
            None,
            true,
        );
        let (debloat_remove_sel, _) = make_select(
            window,
            cx,
            presets::debloat_remove_options(form.perfil),
            None,
            true,
        );
        let (game_preset_sel, _) = make_select(window, cx, presets::popular_games(), None, true);
        let initial_lib_size = match &form.biblioteca {
            LibraryChoice::Criar(s) => Some(s.as_str()),
            _ => None,
        };
        let initial_lib_part = match &form.biblioteca {
            LibraryChoice::Existente(s) => Some(s.as_str()),
            _ => None,
        };
        let (lib_tamanho_sel, lib_tamanho_custom) = make_select(
            window,
            cx,
            presets::library_sizes(custom_label),
            initial_lib_size,
            false,
        );
        let (lib_particao_sel, lib_particao_custom) = make_select(
            window,
            cx,
            vec![OptionItem::custom(custom_label)],
            initial_lib_part,
            false,
        );

        let select_subs = vec![
            cx.subscribe_in(
                &tamanho_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.tamanho = true;
                    } else {
                        this.custom.tamanho = false;
                        this.form.tamanho = val.clone();
                        this.inputs
                            .tamanho
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &particao_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.particao = true;
                    } else {
                        this.custom.particao = false;
                        this.form.particao = val.clone();
                        this.inputs
                            .particao
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &edicao_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.edicao = true;
                    } else {
                        this.custom.edicao = false;
                        this.form.edicao = val.clone();
                        this.inputs
                            .edicao
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &idioma_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.idioma = true;
                    } else {
                        this.custom.idioma = false;
                        this.form.idioma = val.clone();
                        this.inputs
                            .idioma
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &teclado_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.teclado = true;
                    } else {
                        this.custom.teclado = false;
                        this.form.teclado = val.clone();
                        this.inputs
                            .teclado
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &fuso_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.fuso = true;
                    } else {
                        this.custom.fuso = false;
                        this.form.fuso = val.clone();
                        this.inputs
                            .fuso
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &app_preset_sel,
                window,
                |this, sel, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(app_id)) = ev else {
                        return;
                    };
                    let current = text_of(&this.inputs.apps, cx);
                    let updated = presets::append_unique(&current, app_id);
                    this.form.apps_winget = updated.clone();
                    this.inputs
                        .apps
                        .update(cx, |s, cx| s.set_value(updated, window, cx));
                    sel.update(cx, |s, cx| s.set_selected_index(None, window, cx));
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &debloat_keep_sel,
                window,
                |this, sel, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(pkg)) = ev else {
                        return;
                    };
                    let current = text_of(&this.inputs.manter, cx);
                    let updated = presets::append_unique(&current, pkg);
                    this.form.manter = updated.clone();
                    this.inputs
                        .manter
                        .update(cx, |s, cx| s.set_value(updated, window, cx));
                    sel.update(cx, |s, cx| s.set_selected_index(None, window, cx));
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &debloat_remove_sel,
                window,
                |this, sel, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(pkg)) = ev else {
                        return;
                    };
                    let current = text_of(&this.inputs.remover, cx);
                    let updated = presets::append_unique(&current, pkg);
                    this.form.remover = updated.clone();
                    this.inputs
                        .remover
                        .update(cx, |s, cx| s.set_value(updated, window, cx));
                    sel.update(cx, |s, cx| s.set_selected_index(None, window, cx));
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &game_preset_sel,
                window,
                |this, sel, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(slug)) = ev else {
                        return;
                    };
                    if let Some(jogo) = presets::game_by_slug(slug)
                        && !this
                            .form
                            .jogos
                            .iter()
                            .any(|g| g.nome == jogo.nome || g.steam_id == jogo.steam_id)
                    {
                        this.form.jogos.push(jogo);
                    }
                    sel.update(cx, |s, cx| s.set_selected_index(None, window, cx));
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &lib_tamanho_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.lib_tamanho = true;
                    } else {
                        this.custom.lib_tamanho = false;
                        this.form.biblioteca = LibraryChoice::Criar(val.clone());
                        this.inputs
                            .biblioteca
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &lib_particao_sel,
                window,
                |this, _, ev: &SelectEvent<SearchableVec<OptionItem>>, window, cx| {
                    let SelectEvent::Confirm(Some(val)) = ev else {
                        return;
                    };
                    if val == CUSTOM_VALUE {
                        this.custom.lib_particao = true;
                    } else {
                        this.custom.lib_particao = false;
                        this.form.biblioteca = LibraryChoice::Existente(val.clone());
                        this.inputs
                            .biblioteca
                            .update(cx, |s, cx| s.set_value(val.clone(), window, cx));
                    }
                    cx.notify();
                },
            ),
        ];

        let selects = Selects {
            tamanho: tamanho_sel,
            particao: particao_sel,
            edicao: edicao_sel,
            idioma: idioma_sel,
            teclado: teclado_sel,
            fuso: fuso_sel,
            app_preset: app_preset_sel,
            debloat_keep: debloat_keep_sel,
            debloat_remove: debloat_remove_sel,
            game_preset: game_preset_sel,
            lib_tamanho: lib_tamanho_sel,
            lib_particao: lib_particao_sel,
        };
        let custom = CustomFlags {
            tamanho: tamanho_custom,
            particao: particao_custom,
            edicao: edicao_custom,
            idioma: idioma_custom,
            teclado: teclado_custom,
            fuso: fuso_custom,
            lib_tamanho: lib_tamanho_custom,
            lib_particao: lib_particao_custom,
        };

        Self {
            step: Step::Disco,
            form,
            base,
            inputs,
            selects,
            custom,
            _select_subs: select_subs,
            disks: Vec::new(),
            disks_loading: false,
            disks_error: None,
            iso_editions: Vec::new(),
            iso_languages: Vec::new(),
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
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn new_demo(
        base: Config,
        form: FormValues,
        disks: Vec<DiskEntry>,
        iso_editions: Vec<String>,
        iso_languages: Vec<String>,
        plan: Plan,
        plan_text: String,
        options: PlanOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut wizard = Self::build_with_form(base, form, None, None, window, cx);
        wizard.disks = disks;
        wizard.iso_editions = iso_editions;
        wizard.iso_languages = iso_languages;
        wizard.options = options;
        wizard.plan = PlanState::Ready {
            plan: Box::new(plan),
            text: plan_text,
        };
        wizard.refresh_partition_selects(window, cx);
        wizard.apply_iso_selects(window, cx);
        wizard
    }

    #[cfg(test)]
    pub fn set_demo_target(
        &mut self,
        disco: &str,
        modo: Modo,
        unmount_disk: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.disco = disco.to_string();
        self.form.modo = modo;
        self.options.unmount_disk = unmount_disk;
        self.inputs
            .disco
            .update(cx, |s, cx| s.set_value(disco.to_string(), window, cx));
        self.refresh_partition_selects(window, cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn set_demo_step(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.overwrite_pending = false;
        self.step = Step::at(index);
        if self.step == Step::Confirmacao {
            if let PlanState::Ready { plan, .. } = &self.plan {
                let p = (**plan).clone();
                self.confirm = Some(cx.new(|cx| ConfirmView::new(p, window, cx)));
            }
        } else {
            self.confirm = None;
            self._confirm_sub = None;
        }
        cx.notify();
    }

    pub fn take_request(&mut self) -> Option<StartRequest> {
        self.request.take()
    }

    /// Lê os discos e confere se já existe uma instalação (o assistente só serve para a primeira).
    fn refresh_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disks_loading {
            return;
        }
        self.disks_loading = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (disks, existing) = cx
                .background_executor()
                .spawn(async move {
                    (
                        load_disks(&EXEC),
                        store().load().map(|s| s.is_some()).unwrap_or(false),
                    )
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.disks_loading = false;
                this.existing_install = existing;
                match disks {
                    Ok(d) => {
                        this.disks = d;
                        this.disks_error = None;
                        this.refresh_partition_selects(window, cx);
                    }
                    Err(e) => this.disks_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Atualiza os seletores de partição existente (alvo e biblioteca NTFS) com base no `lsblk`.
    fn refresh_partition_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let custom_label = t("select.custom");
        let selected_disk = self.form.disco.trim();
        let mut target_items: Vec<OptionItem> = self
            .disks
            .iter()
            .filter(|d| selected_disk.is_empty() || d.by_id == selected_disk)
            .flat_map(|d| d.partition_list.iter())
            .map(|p| OptionItem::new(p.summary(), p.by_partuuid.clone()))
            .collect();
        target_items.push(OptionItem::custom(custom_label));
        let cur_part = text_of(&self.inputs.particao, cx);
        let target_idx = presets::find_index(&target_items, &cur_part);
        self.custom.particao = target_idx
            .and_then(|i| target_items.get(i))
            .is_some_and(|i| i.value == CUSTOM_VALUE);
        self.selects.particao.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(target_items), window, cx);
            s.set_selected_index(target_idx.map(IndexPath::new), window, cx);
        });

        let mut ntfs_items: Vec<OptionItem> = self
            .disks
            .iter()
            .flat_map(|d| d.partition_list.iter())
            .filter(|p| p.fstype.as_deref() == Some("ntfs"))
            .map(|p| OptionItem::new(p.summary(), p.by_partuuid.clone()))
            .collect();
        ntfs_items.push(OptionItem::custom(custom_label));
        let cur_lib = match &self.form.biblioteca {
            LibraryChoice::Existente(_) => text_of(&self.inputs.biblioteca, cx),
            _ => String::new(),
        };
        let lib_idx = presets::find_index(&ntfs_items, &cur_lib);
        self.custom.lib_particao = lib_idx
            .and_then(|i| ntfs_items.get(i))
            .is_some_and(|i| i.value == CUSTOM_VALUE);
        self.selects.lib_particao.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(ntfs_items), window, cx);
            s.set_selected_index(lib_idx.map(IndexPath::new), window, cx);
        });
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
                this.inspect_iso(path, window, cx);
            },
            |this, err, _| {
                this.error = Some(err);
            },
        );
    }

    /// Lê as edições e idiomas disponíveis na ISO escolhida e atualiza os seletores.
    fn inspect_iso(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.iso_scanning = true;
        self.iso_editions.clear();
        self.iso_languages.clear();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async move {
                    let e = env();
                    SevenZipIso { env: e }.inspect(&path).ok().map(|info| {
                        let mut editions = Vec::new();
                        let mut languages = Vec::new();
                        for img in info.images {
                            if !editions.contains(&img.name) {
                                editions.push(img.name);
                            }
                            for lang in img.languages {
                                if !languages
                                    .iter()
                                    .any(|l: &String| l.eq_ignore_ascii_case(&lang))
                                {
                                    languages.push(lang);
                                }
                            }
                        }
                        (editions, languages)
                    })
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.iso_scanning = false;
                if let Some((editions, languages)) = scanned {
                    this.iso_editions = editions;
                    this.iso_languages = languages;
                    this.apply_iso_selects(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_iso_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let custom_label = t("select.custom");
        if !self.iso_editions.is_empty() {
            let items = presets::editions(&self.iso_editions, custom_label);
            let cur = text_of(&self.inputs.edicao, cx);
            let chosen = if self
                .iso_editions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(cur.trim()))
            {
                cur
            } else {
                let first = self.iso_editions[0].clone();
                self.form.edicao = first.clone();
                self.inputs
                    .edicao
                    .update(cx, |s, cx| s.set_value(first.clone(), window, cx));
                first
            };
            let idx = presets::find_index(&items, &chosen);
            self.custom.edicao = false;
            self.selects.edicao.update(cx, |s, cx| {
                s.set_items(SearchableVec::new(items), window, cx);
                s.set_selected_index(idx.map(IndexPath::new), window, cx);
            });
        }
        if !self.iso_languages.is_empty() {
            let items = presets::languages(&self.iso_languages, custom_label);
            let cur = text_of(&self.inputs.idioma, cx);
            let chosen = if self
                .iso_languages
                .iter()
                .any(|l| l.eq_ignore_ascii_case(cur.trim()))
            {
                cur
            } else {
                let first = self.iso_languages[0].clone();
                self.form.idioma = first.clone();
                self.inputs
                    .idioma
                    .update(cx, |s, cx| s.set_value(first.clone(), window, cx));
                first
            };
            let idx = presets::find_index(&items, &chosen);
            self.custom.idioma = false;
            self.selects.idioma.update(cx, |s, cx| {
                s.set_items(SearchableVec::new(items), window, cx);
                s.set_selected_index(idx.map(IndexPath::new), window, cx);
            });
        }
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
        let mut list = div().w_full().min_w_0().flex().flex_col().gap_2();
        for (i, d) in self.disks.iter().enumerate() {
            let selected = d.by_id == self.form.disco.trim();
            let by_id = d.by_id.clone();
            let mut item = div()
                .id(("disk", i))
                .w_full()
                .min_w_0()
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
                    this.refresh_partition_selects(window, cx);
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::HardDrive)
                                .w(px(16.))
                                .h(px(16.))
                                .flex_shrink_0()
                                .text_color(if selected {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                }),
                        )
                        .child(div().flex_1().min_w_0().font_semibold().child(d.summary())),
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
            let mut control =
                div().flex().flex_col().gap_2().child(
                    Select::new(&self.selects.particao).placeholder(t("select.pick_particao")),
                );
            if self.custom.particao {
                control = control.child(Input::new(&self.inputs.particao));
            }
            mode_card = mode_card.child(ui::field(cx, t("field.particao"), control));
        }
        if modo == Modo::EspacoLivre {
            let mut control =
                div().flex().flex_col().gap_2().child(
                    Select::new(&self.selects.tamanho).placeholder(t("select.pick_tamanho")),
                );
            if self.custom.tamanho {
                control = control.child(Input::new(&self.inputs.tamanho));
            }
            mode_card = mode_card.child(ui::field(cx, t("field.tamanho"), control));
        }
        let selected_disk_entry = self
            .disks
            .iter()
            .find(|d| d.by_id == self.form.disco.trim())
            .cloned();
        if modo == Modo::DiscoInteiro
            && let Some(d) = &selected_disk_entry
            && d.mounted
        {
            if d.system_in_use {
                mode_card = mode_card.child(
                    ui::card(cx)
                        .border_color(cx.theme().danger)
                        .child(ui::colored(cx.theme().danger, t("disk.system_blocked"))),
                );
            } else {
                mode_card = mode_card.child(
                    ui::card(cx)
                        .border_color(cx.theme().warning)
                        .child(ui::muted(cx, t("disk.unmount_help")))
                        .child(
                            Checkbox::new("disco-unmount")
                                .label(t("opt.unmount_disk"))
                                .checked(self.options.unmount_disk)
                                .on_click(cx.listener(|this, c: &bool, _, cx| {
                                    this.options.unmount_disk = *c;
                                    cx.notify();
                                })),
                        ),
                );
            }
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                ui::card(cx)
                    .gap_3()
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(ui::muted(cx, t("wizard.disco.help"))),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("disks-reload")
                                        .icon(Icon::new(IconName::RefreshCw))
                                        .label(t("wizard.disks.reload"))
                                        .outline()
                                        .disabled(self.disks_loading)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.refresh_system(window, cx)
                                        })),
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
        let s = &self.selects;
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
            iso_card = iso_card.child(ui::colored(
                cx.theme().success,
                tf(
                    "wizard.iso.detected",
                    &[("editions", &self.iso_editions.len().to_string())],
                ),
            ));
        }

        let mut edicao_ctrl = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Select::new(&s.edicao).placeholder(t("select.pick_edicao")));
        if self.custom.edicao {
            edicao_ctrl = edicao_ctrl.child(Input::new(&i.edicao));
        }

        let mut idioma_ctrl = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Select::new(&s.idioma).placeholder(t("select.pick_idioma")));
        if self.custom.idioma {
            idioma_ctrl = idioma_ctrl.child(Input::new(&i.idioma));
        }

        let mut teclado_ctrl = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Select::new(&s.teclado).placeholder(t("select.pick_teclado")));
        if self.custom.teclado {
            teclado_ctrl = teclado_ctrl.child(Input::new(&i.teclado));
        }

        let mut fuso_ctrl = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Select::new(&s.fuso).placeholder(t("select.pick_fuso")));
        if self.custom.fuso {
            fuso_ctrl = fuso_ctrl.child(Input::new(&i.fuso));
        }

        iso_card
            .child(ui::field(cx, t("field.edicao"), edicao_ctrl))
            .child(ui::two_col(
                ui::field(cx, t("field.idioma"), idioma_ctrl),
                ui::field(cx, t("field.teclado"), teclado_ctrl),
            ))
            .child(ui::two_col(
                ui::field(cx, t("field.fuso"), fuso_ctrl),
                ui::field(cx, t("field.chave"), Input::new(&i.chave)),
            ))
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

    fn refresh_debloat_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keep_items = presets::debloat_keep_options(self.form.perfil);
        self.selects.debloat_keep.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(keep_items), window, cx);
            s.set_selected_index(None, window, cx);
        });
        let remove_items = presets::debloat_remove_options(self.form.perfil);
        self.selects.debloat_remove.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(remove_items), window, cx);
            s.set_selected_index(None, window, cx);
        });
    }

    fn step_debloat(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let perfil = self.form.perfil;
        let i = &self.inputs;
        let s = &self.selects;
        let perfis = [
            ("perfil-min", "perfil.minimo", Perfil::Minimo),
            ("perfil-gamer", "perfil.gamer", Perfil::Gamer),
            ("perfil-agr", "perfil.agressivo", Perfil::Agressivo),
        ];
        let split_csv = |text: &str| -> Vec<String> {
            text.split(['\n', ','])
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect()
        };
        let manter_list = split_csv(&text_of(&i.manter, cx));
        let remover_list = split_csv(&text_of(&i.remover, cx));
        let preview = render::debloat_preview(perfil, &manter_list, &remover_list);

        let keep_col = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(Select::new(&s.debloat_keep).placeholder(t("select.pick_keep")))
            .child(Input::new(&i.manter));
        let remove_col = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(Select::new(&s.debloat_remove).placeholder(t("select.pick_remove")))
            .child(Input::new(&i.remover));

        let removed_list = if preview.removed.is_empty() {
            div().child(ui::muted(cx, t("debloat.preview.none")))
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(preview.removed.iter().map(|pkg| {
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(format!("− {}", presets::debloat_label(pkg)))
                }))
        };

        let mut kept_list = div().flex().flex_col().gap_2();
        if !preview.kept_user.is_empty() {
            kept_list = kept_list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(ui::colored(
                        cx.theme().success,
                        t("debloat.preview.kept_user"),
                    ))
                    .children(preview.kept_user.iter().map(|pkg| {
                        div()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().success)
                            .child(format!("✓ {}", presets::debloat_label(pkg)))
                    })),
            );
        }
        kept_list = kept_list.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(ui::muted(cx, t("debloat.preview.kept_protected")))
                .children(preview.kept_protected.iter().map(|pkg| {
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("• {}", presets::debloat_label(pkg)))
                })),
        );

        let preview_card = ui::section_card(cx, t("debloat.preview.title")).child(ui::two_col(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(ui::badge(
                    cx.theme().danger,
                    tf(
                        "debloat.preview.removed",
                        &[("n", &preview.removed.len().to_string())],
                    ),
                ))
                .child(
                    div()
                        .id("debloat-removed-scroll")
                        .w_full()
                        .min_w_0()
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded_md()
                        .bg(cx.theme().muted)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(removed_list),
                ),
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(ui::badge(
                    cx.theme().success,
                    tf(
                        "debloat.preview.kept",
                        &[
                            ("n", &preview.kept_protected.len().to_string()),
                            ("user", &preview.kept_user.len().to_string()),
                        ],
                    ),
                ))
                .child(
                    div()
                        .id("debloat-kept-scroll")
                        .w_full()
                        .min_w_0()
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded_md()
                        .bg(cx.theme().muted)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(kept_list),
                ),
        ));

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                ui::card(cx)
                    .gap_3()
                    .child(ui::field(
                        cx,
                        t("field.perfil"),
                        row().children(perfis.into_iter().map(|(id, key, p)| {
                            choice(id, t(key), perfil == p).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.form.perfil = p;
                                    this.refresh_debloat_selects(window, cx);
                                    cx.notify();
                                },
                            ))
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
                        ui::field(cx, t("field.manter"), keep_col),
                        ui::field(cx, t("field.remover"), remove_col),
                    ))
                    .child(ui::field(
                        cx,
                        t("field.apps_preset"),
                        Select::new(&s.app_preset).placeholder(t("select.pick_app")),
                    ))
                    .child(ui::field(cx, t("field.apps"), Input::new(&i.apps)))
                    .child(ui::muted(cx, t("wizard.apps.help"))),
            )
            .child(preview_card)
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
            .child(ui::field(
                cx,
                t("field.jogos_preset"),
                Select::new(&self.selects.game_preset).placeholder(t("select.pick_game")),
            ))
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
                let mut ctrl = div().flex().flex_col().gap_2().child(
                    Select::new(&self.selects.lib_tamanho)
                        .placeholder(t("select.pick_lib_tamanho")),
                );
                if self.custom.lib_tamanho {
                    ctrl = ctrl.child(Input::new(&n.biblioteca));
                }
                col = col.child(ui::field(cx, t("field.lib_tamanho"), ctrl));
            }
            LibraryChoice::Existente(_) => {
                let mut ctrl = div().flex().flex_col().gap_2().child(
                    Select::new(&self.selects.lib_particao)
                        .placeholder(t("select.pick_lib_particao")),
                );
                if self.custom.lib_particao {
                    ctrl = ctrl.child(Input::new(&n.biblioteca));
                }
                col = col.child(ui::field(cx, t("field.lib_partuuid"), ctrl));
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
        let mut col = div().w_full().min_w_0().flex().flex_col().gap_3();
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
                    .child(div().w_full().min_w_0().flex().flex_col().gap_1().children(
                        plan.issues.iter().map(|issue| {
                            let color = ui::severity_color(cx, issue.severity);
                            let label = match issue.severity {
                                winplay_core::Severity::Error => t("severity.error"),
                                winplay_core::Severity::Warning => t("severity.warning"),
                                winplay_core::Severity::Info => t("severity.info"),
                            };
                            let mut item = ui::card(cx).border_color(color).child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .items_start()
                                    .gap_2()
                                    .child(div().flex_shrink_0().child(ui::badge(color, label)))
                                    .child(div().flex_1().min_w_0().child(issue.message.clone())),
                            );
                            if let Some(hint) = &issue.hint {
                                item =
                                    item.child(ui::muted(cx, tf("review.hint", &[("hint", hint)])));
                            }
                            item
                        }),
                    ))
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
                            Checkbox::new("opt-unmount-disk")
                                .label(t("opt.unmount_disk"))
                                .checked(self.options.unmount_disk)
                                .on_click(cx.listener(|this, c: &bool, _, cx| {
                                    this.options.unmount_disk = *c;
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
            .w_full()
            .min_w_0()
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
