<img src="assets/icon.svg" width="64" height="64" alt="">

# LinuxToWin (winplay)

Ferramenta para Linux que instala, a partir do próprio Linux, um Windows enxuto dedicado a jogos e depois abre um jogo nesse Windows com um comando. Feita para jogos com anti-cheat de kernel que não rodam no Proton nem em VM.

A especificação completa está em [docs/spec.md](docs/spec.md).

## Comandos

| Comando | Faz |
|---|---|
| `winplay init` | cria `~/.config/winplay/winplay.yaml` a partir de [examples/winplay.yaml](examples/winplay.yaml) |
| `winplay plan` | valida a configuração, o disco, a ISO e o hardware, e mostra as partições e os comandos exatos. Nunca escreve nada. |
| `winplay install` | particiona, prepara a partição de instalação a partir da ISO e agenda o WinPE. Depois do Windows instalado, a mesma chamada finaliza. Retomável (`--reagendar`, `--reboot`, `--dry-run`). |
| `winplay status` | fase da instalação (`--windows` lê também o status gravado pelo Windows) |
| `winplay play <jogo>` / `winplay windows` | reinicia (ou hiberna) no Windows e abre o jogo; o Windows volta para o Linux quando o jogo fecha |
| `winplay sync [jogo]` | baixa jogos pela Steam no Linux, na biblioteca compartilhada (`--login <usuario>` uma vez) |
| `winplay shortcuts` | cria os atalhos `.desktop` dos jogos |
| `winplay uninstall` | remove as entradas de boot e só as partições que o winplay criou |
| `winplay doctor` | confere dependências, UEFI, ordem de boot, TPM 2.0, Secure Boot, CPU, Intel VMD, relógio e Vulkan (`--fix` instala a regra polkit do play sem senha) |
| `winplay-gui` | as mesmas operações numa interface gráfica (GPUI) |

As operações de root passam por dois helpers instalados em `/usr/lib/winplay`, chamados via `pkexec`, que só aceitam operações fechadas e conferem cada pedido contra o próprio registro e os marcadores das partições.

## Estado

Os marcos M0 a M6 da spec estão implementados. O que já foi validado de verdade:

- leitura da ISO e preparação da partição de instalação com uma ISO real do Windows 11;
- particionamento, marcadores e uninstall num disco de loop, como root, sem mudar nenhum byte fora das partições do winplay;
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
- `packaging`: ações polkit, script de instalação e PKGBUILD.
