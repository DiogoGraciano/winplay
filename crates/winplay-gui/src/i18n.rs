//! Camada de tradução: toda string visível passa por [`t`] ou [`tf`]. Hoje só existe o
//! pt-BR; outro idioma entra com outra tabela, sem mexer nas views.
//!
//! Os textos com `{nome}` são preenchidos por [`tf`].

use std::collections::HashMap;
use std::sync::OnceLock;

/// Tabela pt-BR: chave e texto.
const PT_BR: &[(&str, &str)] = &[
    // app
    ("app.name", "Winplay"),
    ("app.title", "Winplay"),
    ("app.tagline", "Linux → Windows"),
    ("theme.light", "Tema claro"),
    ("theme.dark", "Tema escuro"),
    ("nav.home", "Início"),
    ("nav.wizard", "Assistente"),
    ("nav.install", "Instalação"),
    ("nav.games", "Jogos"),
    ("nav.doctor", "Diagnóstico"),
    ("common.cancel", "Cancelar"),
    ("common.remove", "Remover"),
    // linha de comando e erros de inicialização
    (
        "root.refuse",
        "winplay-gui: não rode como root. As operações privilegiadas passam pelo winplay-helper, via pkexec.",
    ),
    (
        "window.failed",
        "winplay-gui: não foi possível abrir a janela. A interface gráfica precisa de Vulkan e de uma sessão Wayland ou X11 (veja `winplay doctor`). O CLI continua funcionando: use `winplay plan` e `winplay install`.",
    ),
    (
        "cli.usage",
        "uso: winplay-gui [--assistente] [--config <winplay.yaml>]",
    ),
    ("cli.config_missing", "--config precisa de um caminho"),
    ("cli.unknown_arg", "argumento desconhecido"),
    // status do doctor e severidades do plano
    ("status.ok", "ok"),
    ("status.info", "info"),
    ("status.aviso", "aviso"),
    ("status.erro", "ERRO"),
    ("severity.error", "Erro"),
    ("severity.warning", "Aviso"),
    ("severity.info", "Info"),
    // início
    ("home.title", "Início"),
    (
        "home.subtitle",
        "Instale um Windows enxuto para jogos e alterne entre sistemas com um clique.",
    ),
    ("home.loading", "Carregando..."),
    ("home.install", "Instalação"),
    (
        "home.no_install",
        "Nenhuma instalação. Comece pelo Assistente.",
    ),
    ("home.phase", "Fase {n}: {name}"),
    ("home.state_error", "Não foi possível ler o estado: {error}"),
    ("home.config", "Configuração: {path}"),
    ("home.alerts", "Alertas do diagnóstico"),
    ("home.all_ok", "Nenhum aviso nem erro."),
    // diagnóstico
    ("doctor.title", "Diagnóstico"),
    (
        "doctor.subtitle",
        "Confere dependências, firmware UEFI, TPM 2.0, Secure Boot, CPU, relógio e Vulkan.",
    ),
    ("doctor.reload", "Verificar de novo"),
    ("doctor.fix", "Corrigir"),
    ("doctor.loading", "Verificando..."),
    ("doctor.hint", "Dica: {hint}"),
    (
        "doctor.fix.helpers",
        "instalando helpers privilegiados em /usr/lib/winplay",
    ),
    (
        "doctor.fix.polkit",
        "instalando a regra polkit para `{user}` (jogar sem senha)",
    ),
    (
        "doctor.fix.bootorder",
        "devolvendo a ordem de boot salva (Linux em primeiro)",
    ),
    ("doctor.fix.order", "BootOrder: {order}"),
    ("doctor.fix.done", "Correção aplicada."),
    ("doctor.fix.failed", "A correção falhou: {error}"),
    // instalação
    ("install.title", "Instalação"),
    (
        "install.subtitle",
        "Acompanhe cada fase entre Linux, WinPE e Windows.",
    ),
    ("install.none", "Nenhuma instalação em andamento."),
    ("install.current", "Fase atual: {n} ({name})"),
    ("install.no_install", "nenhuma instalação"),
    ("install.log", "Log"),
    (
        "install.config_changed",
        "Aviso: o winplay.yaml mudou desde o início da instalação; a instalação continua com o plano original.",
    ),
    ("install.check", "Verificar e finalizar"),
    ("install.reschedule", "Reagendar o boot"),
    ("install.reboot", "Reiniciar agora"),
    ("install.reboot.confirm", "Confirmar: reiniciar agora"),
    (
        "install.busy.start",
        "Instalando as fases 2 a 4 (o agente polkit pede a senha de administrador)...",
    ),
    (
        "install.cancelling",
        "Cancelando a instalação e limpando arquivos temporários...",
    ),
    ("install.busy.check", "Verificando a instalação..."),
    ("install.busy.reschedule", "Reagendando o boot..."),
    ("install.busy.reboot", "Reiniciando..."),
    (
        "install.armed",
        "Pronto para instalar o Windows. Reinicie: o PC entra no WinPE, instala e configura o Windows sozinho e volta para o Linux. Depois use \"Verificar e finalizar\".",
    ),
    ("install.failed", "Falhou: {error}"),
    (
        "install.finished",
        "Instalação finalizada. Logs do Windows em {logs}. Atalhos criados: {shortcuts}.",
    ),
    (
        "install.still_armed",
        "O WinPE ainda não rodou (o firmware pode ter ignorado o BootNext).",
    ),
    (
        "install.pending",
        "O Windows ainda não terminou: última fase registrada `{fase}`.",
    ),
    (
        "install.windows_failed",
        "O Windows registrou um erro: {error}",
    ),
    (
        "install.rescheduled.windows",
        "Próximo boot agendado no Windows.",
    ),
    (
        "install.rescheduled.winpe",
        "Próximo boot agendado no WinPE.",
    ),
    ("phase.1", "validado (Linux)"),
    ("phase.2", "particionado (Linux)"),
    ("phase.3", "preparado: imagem e payload (Linux)"),
    ("phase.4", "armado: entrada de boot (Linux)"),
    ("phase.5", "aplicado (WinPE)"),
    ("phase.6", "configurado (Windows)"),
    ("phase.7", "provisionado (Windows)"),
    ("phase.8", "finalizado (Linux)"),
    ("phase.mark.done", "concluída"),
    ("phase.mark.current", "em andamento"),
    ("phase.mark.pending", "pendente"),
    // jogos
    ("games.title", "Jogos"),
    (
        "games.subtitle",
        "Inicie jogos diretamente no Windows ou sincronize a biblioteca pela Steam.",
    ),
    (
        "games.not_installed",
        "O Windows ainda não foi instalado e finalizado. Os botões de jogar ficam disponíveis depois da fase 8.",
    ),
    (
        "games.none",
        "Nenhum jogo em `jogos` no winplay.yaml. Adicione pelo Assistente.",
    ),
    ("games.info", "Steam {id}, processo {process}"),
    ("games.play", "Jogar"),
    ("games.windows_only", "Abrir só o Windows"),
    ("games.countdown", "Reiniciando no Windows em {n} s"),
    ("games.countdown.what", "Para abrir: {what}"),
    (
        "games.preparing",
        "Preparando a sessão (desmontando as partições do Windows)...",
    ),
    ("games.rebooting", "Sessão preparada. Reiniciando..."),
    ("games.warnings", "Reiniciando. Aviso: {warnings}"),
    (
        "games.failed",
        "Não foi possível reiniciar no Windows: {error}",
    ),
    (
        "games.no_install",
        "nenhuma instalação; use o Assistente primeiro",
    ),
    (
        "games.not_finished",
        "o Windows ainda não foi instalado (fase {fase})",
    ),
    ("games.sync", "Baixar ou atualizar"),
    ("games.sync.running", "baixando..."),
    ("games.sync.done", "pronto: {path}"),
    ("games.sync.failed", "falhou: {error}"),
    (
        "games.sync.no_library",
        "esta instalação não tem a partição GAMES (`biblioteca` no winplay.yaml)",
    ),
    (
        "games.sync.no_login",
        "faça o login uma vez com `winplay sync --login <usuario>`",
    ),
    // assistente
    ("wizard.title", "Assistente de instalação"),
    (
        "wizard.subtitle",
        "Configure o disco, a ISO oficial do Windows 11, conta, debloat e jogos.",
    ),
    ("picker.iso", "Selecionar ISO do Windows 11"),
    ("picker.drivers", "Selecionar pasta de drivers"),
    ("wizard.iso.browse", "Procurar ISO..."),
    (
        "wizard.iso.scanning",
        "Lendo as edições e idiomas disponíveis na ISO...",
    ),
    (
        "wizard.iso.detected",
        "ISO lida: {editions} edição(ões) carregada(s) no seletor abaixo.",
    ),
    ("wizard.drivers.browse", "Procurar pasta..."),
    ("select.custom", "Outro (digitar manualmente)..."),
    ("select.pick_tamanho", "Escolha o tamanho da partição"),
    ("select.pick_particao", "Escolha uma partição do disco"),
    ("select.pick_edicao", "Escolha a edição do Windows 11"),
    ("select.pick_idioma", "Escolha o idioma"),
    ("select.pick_teclado", "Escolha o layout do teclado"),
    ("select.pick_fuso", "Escolha o fuso horário"),
    ("select.pick_app", "Adicionar app popular (winget)..."),
    ("select.pick_game", "Adicionar jogo popular (Steam)..."),
    ("select.pick_lib_tamanho", "Escolha o tamanho da biblioteca"),
    (
        "select.pick_lib_particao",
        "Escolha uma partição NTFS existente",
    ),
    (
        "select.pick_keep",
        "Escolher pacote do perfil para manter...",
    ),
    (
        "select.pick_remove",
        "Escolher pacote extra para remover...",
    ),
    ("field.apps_preset", "Adicionar app rapidamente"),
    ("field.jogos_preset", "Adicionar jogo popular"),
    ("debloat.preview.title", "Resumo do que o debloat vai fazer"),
    ("debloat.preview.removed", "Será removido ({n})"),
    (
        "debloat.preview.kept",
        "Será mantido ({n} protegidos + {user} exceções)",
    ),
    ("debloat.preview.kept_user", "Mantido por você"),
    (
        "debloat.preview.kept_protected",
        "Protegido pelo Winplay (nunca removido)",
    ),
    ("debloat.preview.none", "Nenhum pacote."),
    (
        "opt.unmount_disk",
        "Desmontar partições de dados do disco para formatar o disco inteiro",
    ),
    (
        "disk.system_blocked",
        "Este disco está em uso pelo sistema Linux (/, /boot, /home, swap, LVM ou LUKS) e não pode ser formatado com \"Disco inteiro\".",
    ),
    (
        "disk.unmount_help",
        "Este disco tem partições de dados montadas. Marque abaixo se quiser que o Winplay desmonte e apague o disco inteiro automaticamente.",
    ),
    ("wizard.back", "Voltar"),
    ("wizard.next", "Próximo"),
    ("wizard.to_confirm", "Ir para a confirmação"),
    (
        "wizard.started",
        "Instalação iniciada. Acompanhe na tela Instalação.",
    ),
    (
        "wizard.load_failed",
        "O winplay.yaml existente não pôde ser lido ({error}). O assistente começou do exemplo; ele só será sobrescrito com a sua confirmação.",
    ),
    (
        "wizard.existing_install",
        "Já existe uma instalação do Winplay. Acompanhe-a na tela Instalação ou remova-a com `winplay uninstall` antes de instalar de novo.",
    ),
    ("step.disco", "Disco e modo"),
    ("step.esp", "ESP"),
    ("step.iso", "ISO e edição"),
    ("step.conta", "Conta e rede"),
    ("step.debloat", "Debloat e apps"),
    ("step.jogos", "Jogos"),
    ("step.revisao", "Revisão do plano"),
    ("step.confirmacao", "Confirmação"),
    (
        "wizard.disco.help",
        "Escolha o disco que vai receber o Windows. Discos montados (em uso pelo Linux) só servem para o modo \"espaço livre\" ou \"partição existente\".",
    ),
    ("wizard.disks.loading", "Lendo os discos..."),
    (
        "wizard.disks.none",
        "Nenhum disco com link estável em /dev/disk/by-id foi encontrado.",
    ),
    ("wizard.disks.reload", "Atualizar a lista de discos"),
    ("disk.mounted", "em uso, montado em: {mounts}"),
    ("disk.removable", "disco removível"),
    ("field.disco", "Disco (caminho em /dev/disk/by-id)"),
    ("field.modo", "Modo"),
    (
        "field.particao",
        "Partição existente (/dev/disk/by-partuuid/...)",
    ),
    (
        "field.tamanho",
        "Tamanho da partição do Windows (ex.: 200G)",
    ),
    ("modo.espaco_livre", "Espaço livre"),
    ("modo.particao_existente", "Partição existente"),
    ("modo.disco_inteiro", "Disco inteiro"),
    (
        "modo.espaco_livre.help",
        "Cria as partições no espaço livre do disco, sem tocar no que já existe.",
    ),
    (
        "modo.particao_existente.help",
        "Usa uma partição que já existe. Ela só é formatada se estiver vazia ou se você marcar \"apagar assinatura\" na revisão.",
    ),
    (
        "modo.disco_inteiro.help",
        "APAGA o disco inteiro e cria uma tabela nova. Proibido em disco com partição montada, swap, LUKS ou RAID.",
    ),
    ("wizard.esp.help", "A ESP é a partição de boot UEFI."),
    ("esp.nova", "Nova (recomendado)"),
    ("esp.existente", "Existente (do Linux)"),
    (
        "esp.nova.help",
        "Cria uma ESP própria no disco do Windows. É o mais seguro, principalmente num SSD só para o Windows.",
    ),
    (
        "esp.existente.help",
        "Reaproveita a ESP do Linux no mesmo disco. O Winplay só mexe em \\EFI\\Microsoft e faz backup do \\EFI\\Boot\\bootx64.efi.",
    ),
    (
        "wizard.iso.help",
        "A ISO oficial do Windows 11 fica com você; o Winplay só lê. O nome da edição precisa existir na ISO (ex.: Windows 11 Pro).",
    ),
    ("field.iso", "Caminho da ISO"),
    ("field.edicao", "Edição"),
    ("field.idioma", "Idioma"),
    ("field.teclado", "Teclado"),
    ("field.fuso", "Fuso horário (nome do Windows)"),
    ("field.chave", "Chave do Windows (opcional)"),
    ("field.usuario", "Usuário do Windows"),
    ("field.senha_modo", "Senha do Windows"),
    ("senha.prompt", "Definir agora"),
    ("senha.vazia", "Sem senha"),
    (
        "wizard.senha.help",
        "A senha só fica na memória, vai direto para o payload da instalação e nunca é gravada no winplay.yaml, no estado nem no log.",
    ),
    ("field.senha", "Senha"),
    ("field.senha2", "Senha de novo"),
    ("field.computador", "Nome do computador (opcional)"),
    ("field.wifi_ssid", "Rede Wi-Fi (SSID, opcional)"),
    ("field.wifi_aberta", "Rede aberta (sem senha)"),
    ("field.wifi_senha", "Senha do Wi-Fi"),
    (
        "field.drivers",
        "Pasta de drivers (opcional, ex.: Intel VMD/RST)",
    ),
    ("field.perfil", "Perfil de debloat"),
    ("perfil.minimo", "Mínimo"),
    ("perfil.gamer", "Gamer"),
    ("perfil.agressivo", "Agressivo"),
    ("perfil.minimo.help", "Remove só o que é claramente inútil."),
    (
        "perfil.gamer.help",
        "Remove apps e telemetria que atrapalham jogos.",
    ),
    (
        "perfil.agressivo.help",
        "Remove o máximo possível; pode quebrar recursos do Windows.",
    ),
    ("field.manter", "Manter (lista separada por vírgulas)"),
    (
        "field.remover",
        "Remover também (lista separada por vírgulas)",
    ),
    (
        "field.apps",
        "Apps do winget (ex.: Valve.Steam, Discord.Discord)",
    ),
    (
        "wizard.apps.help",
        "Apps por URL com SHA-256 continuam sendo lidos e gravados, mas só se editam no winplay.yaml.",
    ),
    ("wizard.jogos.title", "Jogos"),
    ("wizard.jogos.none", "Nenhum jogo ainda."),
    ("wizard.jogos.add", "Adicionar jogo"),
    ("err.game_id", "O Steam ID do jogo precisa ser um número."),
    ("err.game_fields", "Preencha o nome e o processo do jogo."),
    ("wizard.lib.title", "Biblioteca compartilhada (GAMES)"),
    (
        "wizard.lib.help",
        "Uma partição NTFS que o Linux e o Windows usam para os jogos.",
    ),
    ("lib.nenhuma", "Sem biblioteca"),
    ("lib.criar", "Criar"),
    ("lib.existente", "Usar uma existente"),
    ("field.lib_tamanho", "Tamanho da biblioteca (ex.: 300G)"),
    (
        "field.lib_partuuid",
        "Partição existente (/dev/disk/by-partuuid/...)",
    ),
    ("wizard.sessao.title", "Sessão de jogo"),
    ("field.retorno", "Ao fechar o jogo"),
    ("retorno.reboot", "Reiniciar no Linux"),
    ("retorno.hibernate", "Hibernar o Linux"),
    ("field.shell", "Shell do Windows"),
    ("shell.desktop", "Área de trabalho"),
    ("shell.bigpicture", "Steam Big Picture"),
    ("ph.disco", "/dev/disk/by-id/nvme-..."),
    ("ph.particao", "/dev/disk/by-partuuid/..."),
    ("ph.tamanho", "200G"),
    ("ph.iso", "~/Downloads/Win11.iso"),
    ("ph.edicao", "Windows 11 Pro"),
    ("ph.idioma", "pt-BR"),
    ("ph.teclado", "pt-BR"),
    ("ph.fuso", "E. South America Standard Time"),
    ("ph.chave", "XXXXX-XXXXX-XXXXX-XXXXX-XXXXX"),
    ("ph.usuario", "jogador"),
    ("ph.senha", "senha"),
    ("ph.senha2", "repita a senha"),
    ("ph.computador", "GAMEPC"),
    ("ph.wifi_ssid", "MinhaRede"),
    ("ph.wifi_senha", "senha do Wi-Fi"),
    ("ph.drivers", "~/winplay-drivers"),
    ("ph.manter", "ex.: Microsoft.XboxApp"),
    ("ph.remover", "ex.: Microsoft.BingNews"),
    ("ph.apps", "Valve.Steam, Discord.Discord"),
    ("ph.game_nome", "nome (ex.: pubg)"),
    ("ph.game_id", "Steam ID (ex.: 578080)"),
    ("ph.game_processo", "processo (ex.: TslGame)"),
    ("ph.biblioteca", "300G"),
    ("err.disco", "Escolha o disco."),
    ("err.particao", "Informe a partição existente."),
    ("err.iso", "Informe a ISO e a edição do Windows."),
    ("err.usuario", "Informe o usuário do Windows."),
    (
        "err.senha_vazia",
        "Digite a senha do Windows, ou escolha \"Sem senha\".",
    ),
    ("err.senha_diferente", "As senhas não conferem."),
    (
        "err.wifi_senha",
        "Digite a senha do Wi-Fi, ou marque \"Rede aberta\".",
    ),
    (
        "err.save",
        "Não foi possível gravar o winplay.yaml: {error}",
    ),
    (
        "err.config_changed",
        "O winplay.yaml mudou depois de salvo pelo assistente. Volte um passo para revisar de novo.",
    ),
    // revisão
    ("wizard.plan.idle", "O plano ainda não foi gerado."),
    (
        "wizard.plan.building",
        "Lendo os discos e a ISO para montar o plano (pode levar alguns segundos)...",
    ),
    (
        "wizard.overwrite.title",
        "O winplay.yaml mudou fora da interface",
    ),
    (
        "wizard.overwrite.body",
        "{path} foi alterado depois que o assistente o leu (ou foi criado por outro programa). Sobrescrever apaga essas alterações.",
    ),
    ("wizard.overwrite.yes", "Sobrescrever"),
    ("review.summary", "{errors} erro(s), {warnings} aviso(s)"),
    ("review.hint", "Dica: {hint}"),
    ("review.options", "Opções do plano"),
    ("opt.allow_removable", "Aceitar disco removível ou USB"),
    ("opt.share_esp", "Aceitar ESP que já tem outro Windows"),
    ("opt.wipe", "Apagar a assinatura da partição existente"),
    ("review.rebuild", "Gerar o plano de novo"),
    ("review.plan", "Plano completo"),
    // confirmação
    ("confirm.title", "Confirmação da formatação"),
    (
        "confirm.explain",
        "Nada foi escrito ainda. Confira abaixo o disco e as partições que serão criadas ou formatadas:",
    ),
    ("confirm.disk", "Disco alvo"),
    ("confirm.target", "Modo: {modo} · Windows: {label} ({size})"),
    ("confirm.library", "Biblioteca de jogos: GAMES ({size})"),
    (
        "confirm.destroys",
        "Atenção: este plano APAGA dados existentes no disco:",
    ),
    (
        "confirm.wipe_target",
        "A assinatura da partição existente será apagada antes de formatar.",
    ),
    (
        "confirm.will_unmount",
        "As partições de dados montadas neste disco serão desmontadas automaticamente antes da formatação.",
    ),
    (
        "confirm.apagar",
        "Digite {word} para confirmar a formatação e aceitar a perda de dados",
    ),
    (
        "confirm.checkbox",
        "Confirmo criar e formatar a partição {label} ({size}) no disco acima",
    ),
    (
        "confirm.cancelled",
        "Não confirmado: {error}. Nada foi escrito.",
    ),
    ("confirm.go", "Iniciar instalação"),
];

fn table() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| PT_BR.iter().copied().collect())
}

/// Texto traduzido. Chave desconhecida volta como a própria chave (e o teste de
/// completude impede que isso chegue à tela).
pub fn t(key: &'static str) -> &'static str {
    table().get(key).copied().unwrap_or(key)
}

/// Como [`t`], trocando `{nome}` pelos valores de `args`.
pub fn tf(key: &'static str, args: &[(&str, &str)]) -> String {
    let mut text = t(key).to_string();
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use super::*;

    /// Todos os literais entre aspas dos outros arquivos do crate.
    fn source_literals() -> BTreeSet<String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = BTreeSet::new();
        for entry in std::fs::read_dir(dir).expect("src") {
            let path = entry.expect("entrada").path();
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("i18n.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("fonte");
            for (i, part) in text.split('"').enumerate() {
                if i % 2 == 1 {
                    out.insert(part.to_string());
                }
            }
        }
        out
    }

    fn prefixes() -> HashSet<&'static str> {
        PT_BR
            .iter()
            .filter_map(|(k, _)| k.split_once('.').map(|(p, _)| p))
            .collect()
    }

    #[test]
    fn no_duplicate_or_empty_entries() {
        let mut seen = HashSet::new();
        for (key, text) in PT_BR {
            assert!(seen.insert(*key), "chave repetida: {key}");
            assert!(!text.trim().is_empty(), "texto vazio: {key}");
        }
    }

    #[test]
    fn every_key_used_in_the_code_exists() {
        let prefixes = prefixes();
        for lit in source_literals() {
            let looks_like_key = lit.split_once('.').is_some_and(|(p, rest)| {
                prefixes.contains(p)
                    && !rest.is_empty()
                    && lit.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_'
                    })
            });
            if looks_like_key {
                assert!(
                    table().contains_key(lit.as_str()),
                    "chave sem tradução: {lit}"
                );
            }
        }
    }

    #[test]
    fn every_translation_is_used() {
        let used = source_literals();
        for (key, _) in PT_BR {
            assert!(used.contains(*key), "tradução sem uso: {key}");
        }
    }

    #[test]
    fn placeholders_are_filled() {
        assert_eq!(
            tf("games.countdown", &[("n", "5")]),
            "Reiniciando no Windows em 5 s"
        );
        assert_eq!(t("chave.inexistente"), "chave.inexistente");
        for (key, text) in PT_BR {
            // Todo `{nome}` é um identificador simples.
            let mut rest = *text;
            while let Some(start) = rest.find('{') {
                let end = rest[start..]
                    .find('}')
                    .unwrap_or_else(|| panic!("{key}: chave aberta"));
                let name = &rest[start + 1..start + end];
                assert!(
                    !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                    "{key}: placeholder inválido {name}"
                );
                rest = &rest[start + end + 1..];
            }
        }
    }
}
