# Arquitetura e segurança

Esta página resume como o **Winplay** separa responsabilidades entre espaço de usuário, helpers privilegiados e scripts de provisionamento no Windows. Para a especificação técnica detalhada de projeto, consulte [docs/spec.md](https://github.com/DiogoGraciano/winplay/blob/main/docs/spec.md) no repositório.

## Visão geral dos módulos

```text
 Linux (espaço de usuário)                         Windows (bare metal)
 ┌──────────────────────────────┐
 │ winplay-gui  (GPUI + Vulkan) │
 │ winplay      (CLI / clap)    │
 └──────────────┬───────────────┘
                ▼
 ┌──────────────────────────────┐                  ┌───────────────────────────┐
 │ winplay-core                 │  prepara WPSETUP │ WinPE (deploy.cmd)        │
 │  config · plan · stage ·     │ ───────────────▶ │  acha volumes por marker  │
 │  render · steam · session ·  │                  │  dism /Apply-Image        │
 │  doctor · state              │                  │  bcdboot · registro       │
 └──────────────┬───────────────┘                  ├───────────────────────────┤
                │ stdin JSON via pkexec            │ unattend.xml +            │
 ┌──────────────▼───────────────┐                  │ provision.ps1 (1º logon)  │
 │ winplay-helper               │ ◀─────────────── │ launcher.ps1 (sessões)    │
 │ winplay-helper-session       │  status e logs   └───────────────────────────┘
 │ (únicos binários como root)  │
 └──────────────────────────────┘
```

### Crates do workspace Rust

| Crate | Papel |
|---|---|
| `winplay-proto` | Tipos compartilhados, parser de tamanhos (`ByteSize`), modelo `lsblk`, validação de paths/partições, detecção de uso do disco (`usage`), marcadores JSON, protocolo fechado dos helpers e controle de cancelamento. |
| `winplay-core` | Toda a lógica de negócio: leitura/validação do `winplay.yaml`, planejador determinístico com `ConfirmedPlan`, leitura de ISO via `7z` + `wimlib-imagex`, renderização dos templates Windows, máquina de fases em `state.json`, `steamcmd`, sessão e `doctor`. |
| `winplay-helper` | Dois binários root (`/usr/lib/winplay/winplay-helper` e `winplay-helper-session`) que nunca são expostos no `PATH` e executam apenas operações fechadas em JSON. |
| `winplay-cli` | Interface de linha de comando (`winplay`). |
| `winplay-gui` | Interface gráfica nativa em GPUI (`winplay-gui`). |

## Modelo de privilégios e segurança

### 1. Helpers isolados via `pkexec`
Os binários `winplay` e `winplay-gui` recusam rodar como root. Toda ação que mexe em partições, monta partições com permissão de sistema ou altera variáveis UEFI passa pelo `pkexec` executando um dos dois helpers instalados fora do `PATH`:

- `org.winplay.helper` (`/usr/lib/winplay/winplay-helper`): particionamento GPT, criação de sistemas de arquivos, backup/restauração da ESP, montagem administrativa de `WPSETUP`/`GAMES` e desinstalação.
- `org.winplay.session` (`/usr/lib/winplay/winplay-helper-session`): aceita **exclusivamente** operações restritas de sessão (montar/desmontar `Target`/`Games` marcados, agendar `BootNext` para o Windows já instalado e instalar a regra polkit via `doctor --fix`).

### 2. Revalidação independente no root
O `winplay-helper` não confia em arquivos gravados no `$HOME` do usuário (`state.json` ou `winplay.yaml`):

- Em `Partition`, exige que a operação recebida no `argv` coincida com a tag JSON do `stdin`, verifica que a tabela GPT do disco não mudou entre o `plan` e a execução (`ptuuid`, setores e partições), recusa discos de sistema e só desmonta pontos de montagem não críticos de dados se `unmount_disk` tiver sido explicitamente autorizado.
- Em `Mount`, `Umount`, `BootNext` e `DeletePartition`, confere o registro próprio e os marcadores `.winplay-marker.json` gravados nas partições do Winplay.

### 3. Proteção à inicialização do Linux
- Antes de armar o WinPE ou o Windows, o Winplay salva a `BootOrder` original em `state.json`.
- A alternância usa `BootNext` (entrada de **uso único** para o próximo boot), mantendo o Linux em primeiro lugar na `BootOrder`. Se o Windows cair ou for desligado à força, o próximo boot volta automaticamente para o Linux.
- No modo `esp: existente`, apenas `\EFI\Microsoft` é tocado e `\EFI\Boot\bootx64.efi` recebe backup único para ser restaurado no `uninstall`.

## Fases da instalação e retomada

O progresso fica persistido em `~/.local/state/winplay/state.json`:

1. `validado` (Linux): plano confirmado.
2. `particionado` (Linux): partições GPT criadas e marcadas.
3. `preparado` (Linux): WinPE + imagem Windows + payload renderizado copiados para `WPSETUP` com checksums SHA-256.
4. `armado` (Linux): `BootNext` apontando para a entrada `winplay setup` na `WPSETUP`.
5. `aplicado` (WinPE): `deploy.cmd` aplicou o Windows em `GAMEWIN`, injetou drivers offline e criou a entrada EFI via `bcdboot`.
6. `configurado` (Windows): `unattend.xml` concluiu `specialize` e OOBE automática.
7. `provisionado` (Windows): `provision.ps1` aplicou debloat, instalou apps, ajustou RTC UTC e limpou segredos da `WPSETUP`.
8. `finalizado` (Linux): Linux conferiu os logs, limpou a preparação e gerou atalhos.

Se qualquer etapa interromper no meio, rodar `winplay install` novamente (ou usar a tela **Instalação** na GUI) lê a fase atual e retoma de onde parou; `--reagendar` reescreve o `BootNext` caso o firmware tenha ignorado na primeira tentativa.
