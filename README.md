<img src="assets/icon.svg" width="64" height="64" alt="">

# LinuxToWin (winplay)

Ferramenta para Linux que instala, a partir do próprio Linux, um Windows enxuto dedicado a jogos e depois abre um jogo nesse Windows com um comando. Feita para jogos com anti-cheat de kernel que não rodam no Proton nem em VM.

A especificação completa está em [docs/spec.md](docs/spec.md).

## Estado

Marco **M0** (spec, seção 16): workspace Cargo, `winplay-core` (configuração, planner, `Executor`) e o CLI com `plan` e `doctor`. Nada ainda escreve em disco.

| Comando | Faz |
|---|---|
| `winplay init` | cria `~/.config/winplay/winplay.yaml` a partir de [examples/winplay.yaml](examples/winplay.yaml) |
| `winplay plan` | valida a configuração, o disco, a ISO e o hardware, e mostra as partições e os comandos exatos. Nunca escreve nada. |
| `winplay doctor` | confere dependências, UEFI, ordem de boot, TPM 2.0, Secure Boot, CPU, Intel VMD, relógio e Vulkan |

## Desenvolvimento

```sh
cargo run -p winplay-cli -- doctor
cargo run -p winplay-cli -- --config examples/winplay.yaml plan
cargo test
cargo clippy --all-targets -- -D warnings
cargo deny check
```

O toolchain fica fixado em `rust-toolchain.toml`. Os snapshots dos testes do planner ficam em `testdata/golden/` (`insta`).

Estrutura:

- `crates/winplay-proto`: tipos compartilhados com os futuros helpers privilegiados (tamanhos, papéis das partições, marcador, caminhos estáveis).
- `crates/winplay-core`: toda a lógica. Comandos externos passam pela trait `Executor` e arquivos pela trait `Host`, para os testes e o `--dry-run`.
- `crates/winplay-cli`: o binário `winplay`.
