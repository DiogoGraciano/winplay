# Comandos (CLI e GUI)

O **Winplay** oferece dois executáveis principais para o usuário: `winplay` (CLI) e `winplay-gui` (interface gráfica em GPUI). Nenhum dos dois deve ser executado com `sudo`.

## CLI: `winplay`

Uso geral:

```sh
winplay [--config <ARQUIVO>] <SUBCOMANDO>
```

A flag global `--config <ARQUIVO>` permite apontar para um arquivo YAML diferente do padrão (`~/.config/winplay/winplay.yaml` ou `$XDG_CONFIG_HOME/winplay/winplay.yaml`).

### Resumo dos subcomandos

| Comando | O que faz | Modifica sistema? |
|---|---|---|
| `winplay init [--force]` | Cria `~/.config/winplay/winplay.yaml` a partir do exemplo embutido (`--force` sobrescreve existente). | Apenas o YAML do usuário |
| `winplay plan [opções]` | Valida o YAML, lê disco/ISO/hardware e mostra as partições e comandos exatos. | Não (somente leitura) |
| `winplay install [opções]` | Executa o plano (particiona, prepara a `WPSETUP`, arma `BootNext`) e, ao voltar do Windows, finaliza a instalação. | Sim (`pkexec`) |
| `winplay status [--windows]` | Mostra a fase atual (`1` a `8`). Com `--windows`, monta a `WPSETUP` para ler também o andamento gravado no Windows. | Somente leitura (ou monta `WPSETUP`) |
| `winplay play <jogo> [--agora]` | Agenda `BootNext` no Windows, cria a sessão para `<jogo>` e reinicia (ou hiberna). | Sim (`winplay-helper-session`) |
| `winplay windows [--agora]` | Entra no Windows sem abrir nenhum jogo específico. | Sim (`winplay-helper-session`) |
| `winplay sync [<jogo> \| --login <usuario>]` | Faz login no `steamcmd` (`--login`) ou baixa/atualiza os jogos cadastrados na partição `GAMES`. | Baixa na partição `GAMES` |
| `winplay shortcuts` | Recria os atalhos `.desktop` dos jogos em `~/.local/share/applications/`. | Apenas arquivos `.desktop` |
| `winplay uninstall` | Remove entradas de boot UEFI e apenas as partições criadas por esta instalação do Winplay. | Sim (`pkexec`) |
| `winplay doctor [--json] [--fix]` | Confere dependências, UEFI, `BootOrder`, TPM 2.0, Secure Boot, CPU, Intel VMD, RTC e Vulkan. | Somente leitura (ou `--fix`) |

### Opções compartilhadas por `plan` e `install`

- `--allow-removable`: aceita instalar em disco removível ou USB (incluindo discos de loop de teste).
- `--share-esp-with-windows`: aceita reutilizar uma ESP existente que já contenha `\EFI\Microsoft\Boot\bootmgfw.efi`.
- `--wipe`: no modo `particao-existente`, autoriza formatar a partição mesmo quando o `wipefs` encontra assinaturas antigas.
- `--unmount-disk`: no modo `disco-inteiro`, desmonta antes partições de dados não críticas (ex.: `/mnt/...`) pertencentes a discos secundários. Continua recusando discos do sistema Linux.

### Opções exclusivas de `plan`, `install`, `play` e `status`

- `winplay plan --json`: imprime o plano inteiro em JSON.
- `winplay install --dry-run`: roda as consultas reais e simula as gravações em memória sem chamar os comandos destrutivos.
- `winplay install --reboot`: reinicia o Linux automaticamente após armar o `BootNext` na Fase 4 (ou ao reagendar).
- `winplay install --reagendar`: reagenda o `BootNext` para o WinPE (ou para o Windows, se o WinPE já tiver aplicado a imagem).
- `winplay play <jogo> --agora` / `winplay windows --agora`: pula a contagem regressiva de 5 segundos antes de reiniciar/hibernar.
- `winplay status --windows`: monta a `WPSETUP` para exibir o log/status mais recente escrito pelo `deploy.cmd` ou `provision.ps1` (pede senha via `pkexec` se necessário).

## Interface gráfica: `winplay-gui`

```sh
winplay-gui [--assistente] [--config <winplay.yaml>]
```

- `--assistente`: abre diretamente na tela do Assistente de instalação em vez da tela Início.
- `--config <winplay.yaml>`: usa o arquivo YAML indicado.
- `-h`, `--help`: mostra a ajuda rápida.

## Atalhos do `.AppImage`

Quando distribuído como `.AppImage`, o mesmo arquivo empacota GUI, CLI e o instalador dos helpers:

```sh
# Instala os helpers em /usr/lib/winplay e org.winplay.policy no sistema (uma vez)
./winplay-*-x86_64.AppImage --install-helpers

# Executa qualquer comando do CLI usando o AppImage
./winplay-*-x86_64.AppImage --cli doctor
./winplay-*-x86_64.AppImage --cli plan
```
