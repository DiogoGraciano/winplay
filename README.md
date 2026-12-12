<img src="assets/icon.svg" width="64" height="64" alt="Logo do Winplay">

# Winplay

[![CI](https://github.com/DiogoGraciano/winplay/actions/workflows/ci.yml/badge.svg)](https://github.com/DiogoGraciano/winplay/actions/workflows/ci.yml)
[![Docs](https://github.com/DiogoGraciano/winplay/actions/workflows/docs.yml/badge.svg)](https://diogograciano.github.io/winplay/)
[![Releases](https://img.shields.io/github/v/release/DiogoGraciano/winplay?include_prereleases&label=release)](https://github.com/DiogoGraciano/winplay/releases)
[![Licença: MIT](https://img.shields.io/badge/licen%C3%A7a-MIT-blue.svg)](LICENSE)

Ferramenta para Linux (CLI e interface gráfica em GPUI) que instala, a partir do próprio Linux, um Windows 11 enxuto dedicado a jogos em **bare metal** e abre um jogo nesse Windows com um comando ou um clique. Feita para jogos com anti-cheat de kernel que não rodam no Proton nem em máquina virtual.

📖 **Documentação completa online:** **[https://diogograciano.github.io/winplay/](https://diogograciano.github.io/winplay/)** · Veja o **[tour tela a tela da interface gráfica](https://diogograciano.github.io/winplay/guia/interface-grafica)**.

![Tela Início do Winplay](docs/public/screenshots/01-inicio.png)

## Destaques

- **100% preparado no Linux:** sem pen drive de boot nem instalação manual. Lê sua ISO oficial do Windows 11, aplica via WinPE/DISM e configura OOBE + debloat + apps sozinho.
- **Interface gráfica moderna (`winplay-gui`):** assistente guiado de 8 passos em GPUI (Vulkan), seletor nativo de ISO e pastas, selects pesquisáveis (edição, idioma, teclado, fuso, apps, jogos e exceções de debloat) e prévia em tempo real do que será mantido ou removido.
- **Segurança estrutural de disco:** nunca rode como root; toda ação privilegiada passa por dois helpers isolados em `/usr/lib/winplay` via `pkexec`, com marcadores por partição e bloqueio incondicional do disco do sistema Linux (`/`, `/boot`, `/home`, swap, LVM, LUKS, RAID). Suporta desmontar automaticamente apenas partições de dados secundárias quando solicitado explicitamente (`--unmount-disk` ou checkbox na GUI).
- **Biblioteca compartilhada e ida e volta automática:** baixe jogos no Linux com `winplay sync` (`steamcmd`) na partição `GAMES` e jogue com `winplay play <jogo>` (reiniciando ou hibernando). Quando o jogo fecha, o Windows volta ao Linux sozinho.

## Instalação

Baixe os pacotes pré-compilados para Linux `x86_64` na página de [Releases](https://github.com/DiogoGraciano/winplay/releases):

- **Debian / Ubuntu / derivados (`.deb`):**
  ```sh
  sudo apt install ./winplay_*_amd64.deb
  ```
- **AppImage portátil (`.AppImage`):**
  ```sh
  chmod +x winplay-*-x86_64.AppImage
  ./winplay-*-x86_64.AppImage --install-helpers   # instala helpers em /usr/lib/winplay e ação polkit (uma vez)
  ./winplay-*-x86_64.AppImage                     # abre a GUI (use --cli <comando> para o CLI)
  ```
- **Arch Linux / compilação manual:** veja o [guia de instalação completo](https://diogograciano.github.io/winplay/guia/instalacao) e [packaging/arch/PKGBUILD](packaging/arch/PKGBUILD).

## Início rápido

```sh
winplay doctor               # confere UEFI, TPM 2.0, Secure Boot, CPU, RTC, Vulkan e dependências
winplay-gui --assistente     # configura pelo assistente gráfico (ou use `winplay init` + $EDITOR)
winplay plan                 # valida disco, ISO e hardware sem escrever nada
winplay install              # particiona, prepara a WPSETUP e agenda o WinPE; rode de novo após voltar do Windows
winplay doctor --fix         # libera `winplay play` sem senha (regra polkit) e protege a BootOrder
winplay play pubg            # reinicia/hiberna no Windows, abre o jogo e retorna ao Linux ao fechar
```

## Comandos

| Comando | Faz |
|---|---|
| `winplay init [--force]` | cria `~/.config/winplay/winplay.yaml` a partir de [examples/winplay.yaml](examples/winplay.yaml) |
| `winplay plan` | valida a configuração, o disco, a ISO e o hardware, e mostra as partições e os comandos exatos (`--json`, `--allow-removable`, `--share-esp-with-windows`, `--wipe`, `--unmount-disk`). Nunca escreve nada. |
| `winplay install` | particiona, prepara a partição de instalação a partir da ISO e agenda o WinPE. Depois do Windows instalado, a mesma chamada finaliza. Retomável (`--reagendar`, `--reboot`, `--dry-run`). |
| `winplay status` | fase da instalação (`--windows` lê também o status gravado pelo Windows) |
| `winplay play <jogo>` / `winplay windows` | reinicia (ou hiberna) no Windows e abre o jogo (ou só o Windows); o Windows volta para o Linux quando o jogo fecha (`--agora` pula a contagem de 5 s) |
| `winplay sync [jogo]` | baixa jogos pela Steam no Linux, na biblioteca compartilhada (`--login <usuario>` uma vez) |
| `winplay shortcuts` | cria os atalhos `.desktop` dos jogos |
| `winplay uninstall` | remove as entradas de boot e só as partições que o Winplay criou |
| `winplay doctor` | confere dependências, UEFI, ordem de boot, TPM 2.0, Secure Boot, CPU, Intel VMD, relógio e Vulkan (`--fix` instala a regra polkit do play sem senha; `--json` sai em JSON) |
| `winplay-gui` | as mesmas operações numa interface gráfica GPUI (`--assistente`, `--config <arquivo>`) |

As operações de root passam por dois helpers instalados em `/usr/lib/winplay`, chamados via `pkexec`, que só aceitam operações fechadas e conferem cada pedido contra o próprio registro e os marcadores das partições.

## Documentação

- Site oficial (GitHub Pages): [https://diogograciano.github.io/winplay/](https://diogograciano.github.io/winplay/)
  - [Instalação no Linux](https://diogograciano.github.io/winplay/guia/instalacao) · [Início rápido](https://diogograciano.github.io/winplay/guia/inicio-rapido)
  - [Interface gráfica (Tela a tela)](https://diogograciano.github.io/winplay/guia/interface-grafica) · [Discos e segurança](https://diogograciano.github.io/winplay/guia/discos-e-seguranca) · [Debloat e apps](https://diogograciano.github.io/winplay/guia/debloat-e-apps)
  - [Comandos](https://diogograciano.github.io/winplay/referencia/comandos) · [Configuração `winplay.yaml`](https://diogograciano.github.io/winplay/referencia/configuracao) · [Solução de problemas](https://diogograciano.github.io/winplay/referencia/solucao-de-problemas)
- Especificação técnica completa: [docs/spec.md](docs/spec.md)
- Para rodar o site VitePress localmente:
  ```sh
  cd docs && npm install && npm run dev
  ```

## Estado

Os marcos M0 a M6 da spec estão implementados. O que já foi validado de verdade:

- leitura da ISO e preparação da partição de instalação com uma ISO real do Windows 11;
- particionamento, marcadores e uninstall num disco de loop, como root, sem mudar nenhum byte fora das partições do Winplay;
- numa VM QEMU com UEFI e TPM 2.0, sem nenhuma interação: WinPE, `deploy.cmd`, aplicação da imagem, `bcdboot`, specialize, OOBE e as 14 etapas do `provision.ps1` (login automático, debloat, winget e apps, tarefas, limpeza dos segredos);
- na mesma VM, a sessão de jogo do lado Windows: o launcher lê a sessão, espera o "jogo" fechar, mostra o aviso de 30 s e reinicia.

Ainda depende de hardware real: a sessão de jogo com anti-cheat, o reconhecimento pela Steam de um jogo baixado pelo Linux e o comportamento de firmwares reais com `BootNext`.

## Desenvolvimento

```sh
cargo test                                   # unitários, planner com fixtures, helper simulado, GUI
cargo clippy --all-targets -- -D warnings
cargo deny check

# Fase 3 com uma ISO real, sem tocar em disco (~10 min, ~20 GB livres)
WINPLAY_TEST_ISO=~/Downloads/Win11.iso WINPLAY_TEST_DIR=~/.cache/winplay-test \
    cargo test -p winplay-core --test real_iso -- --ignored --nocapture

# Particionamento real num disco de loop (root)
cargo test -p winplay-helper --test loop_devices --no-run
sudo target/debug/deps/loop_devices-<hash> --ignored --nocapture

# Instalação do Windows numa VM (QEMU + OVMF + swtpm), sem root
WINPLAY_TEST_ISO=~/Downloads/Win11.iso test/vm/run.sh

# Sessão de jogo na VM instalada (root só para gravar a sessão na GAMES)
test/vm/session.sh
```

O toolchain fica fixado em `rust-toolchain.toml`. Os snapshots do planner ficam em `testdata/golden/` (`insta`).

Estrutura:

- `crates/winplay-proto`: tipos e validação compartilhados com os helpers (tamanhos, papéis das partições, marcador, `lsblk`, layout, comandos da fase 2, protocolo do helper).
- `crates/winplay-core`: toda a lógica (config, plano, ISO, payload, instalação, sessão, Steam, doctor).
- `crates/winplay-helper`: `winplay-helper` e `winplay-helper-session`, os únicos que rodam como root.
- `crates/winplay-cli`: o binário `winplay`.
- `crates/winplay-gui`: o binário `winplay-gui`.
- `templates/windows`: os scripts do WinPE e do Windows (`deploy.cmd`, `unattend.xml.j2`, `provision.ps1`, `launcher.ps1`...).
- `packaging`: scripts de empacotamento (`.deb`, `.AppImage`), ações polkit, script de instalação e PKGBUILD.
- `docs`: documentação em VitePress publicada no GitHub Pages e especificação técnica (`docs/spec.md`).

## Licença

Distribuído sob a [Licença MIT](LICENSE).
