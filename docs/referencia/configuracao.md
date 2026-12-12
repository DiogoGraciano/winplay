# Arquivo winplay.yaml

Por padrão, o **Winplay** lê `~/.config/winplay/winplay.yaml` (respeitando `$XDG_CONFIG_HOME`). Campos desconhecidos são **rejeitados** para evitar erros silenciosos de digitação.

## Exemplo completo

```yaml
alvo:
  # Caminho estável do disco em /dev/disk/by-id/
  disco: /dev/disk/by-id/nvme-EXEMPLO_SSD_1TB_S000000000000
  # espaco-livre | particao-existente | disco-inteiro
  modo: espaco-livre
  tamanho: 200G
  # nova (SSD dedicado) | existente (mesmo disco do Linux)
  esp: nova

windows:
  iso: ~/Downloads/Win11_BrazilianPortuguese_x64.iso
  edicao: Windows 11 Pro
  idioma: pt-BR
  teclado: pt-BR
  fuso: E. South America Standard Time
  # chave: XXXXX-XXXXX-XXXXX-XXXXX-XXXXX
  usuario: jogador
  # prompt (pergunta na instalação) | vazia. A senha nunca fica neste arquivo.
  senha: prompt
  computador: GAMEPC
  # rede:
  #   wifi:
  #     ssid: MinhaRede
  #     senha: prompt
  # drivers: ~/winplay-drivers

debloat:
  # minimo | gamer | agressivo
  perfil: gamer
  # manter:
  #   - Microsoft.XboxGamingOverlay
  # remover:
  #   - Microsoft.Paint

apps:
  - winget: Valve.Steam
  - winget: Discord.Discord

jogos:
  - nome: pubg
    steam_id: 578080
    processo: TslGame
    autostart: false

biblioteca:
  # criar | /dev/disk/by-partuuid/...
  particao: criar
  tamanho: 300G

sessao:
  # reboot | hibernate
  retorno: reboot
  # desktop | steam-bigpicture
  shell: desktop
  validade: 30m
```

---

## Seção `alvo`

| Chave | Obrigatória | Padrão | Valores / Regras |
|---|---|---|---|
| `disco` | Sim | — | Caminho em `/dev/disk/by-id/...` (não use `/dev/sdX` nem `/dev/nvmeXnY`). |
| `modo` | Sim | — | `espaco-livre`, `particao-existente` ou `disco-inteiro`. |
| `particao` | Somente em `particao-existente` | — | Caminho `/dev/disk/by-partuuid/...`. Proibido nos outros modos. |
| `tamanho` | Somente em `espaco-livre` | — | Tamanho da partição `GAMEWIN` (ex.: `120G`, `200G`). Mínimo: `64G`. |
| `esp` | Sim | — | `nova` ou `existente`. Em `disco-inteiro`, deve ser `nova`. |

## Seção `windows`

| Chave | Obrigatória | Padrão | Valores / Regras |
|---|---|---|---|
| `iso` | Sim | — | Caminho da ISO oficial do Windows 11 (`~/` e relativos ao YAML são resolvidos). |
| `edicao` | Sim | — | Nome exato da edição dentro do `install.wim`/`install.esd` (ex.: `Windows 11 Pro`). |
| `idioma` | Não | `pt-BR` | Tag de idioma BCP-47 existente na ISO (ex.: `pt-BR`, `en-US`). |
| `teclado` | Não | `pt-BR` | Tag (`pt-BR`, `en-US`) ou código de layout do Windows (`0409:00020409`). |
| `fuso` | Não | `E. South America Standard Time` | Nome oficial do fuso no Windows (`TimeZone`). |
| `chave` | Não | — | Chave no formato `XXXXX-XXXXX-XXXXX-XXXXX-XXXXX` em maiúsculas. |
| `usuario` | Sim | — | Nome da conta local (até 20 caracteres; não aceita nomes reservados como `Administrator` ou `Guest`). |
| `senha` | Não | `prompt` | `prompt` (pede na instalação sem gravar no YAML) ou `vazia`. |
| `computador` | Não | — | Nome do PC na rede (até 15 caracteres alfanuméricos/hífen, sem ser apenas números). |
| `rede.wifi.ssid` | Não | — | SSID da rede Wi-Fi (1 a 32 bytes). |
| `rede.wifi.senha` | Não | `prompt` | `prompt` ou `vazia`. |
| `drivers` | Não | — | Diretório contendo arquivos `.inf` de drivers (ex.: Intel VMD/RST, Wi-Fi/Ethernet) carregados no WinPE e injetados no Windows. |

## Seção `debloat`

| Chave | Obrigatória | Padrão | Valores / Regras |
|---|---|---|---|
| `perfil` | Não | `gamer` | `minimo`, `gamer` ou `agressivo`. |
| `manter` | Não | `[]` | Lista de padrões Appx (`-like`) a preservar mesmo se estiverem no perfil. |
| `remover` | Não | `[]` | Lista extra de padrões Appx (`-like`) a remover (sempre respeita a lista branca protegida). |

## Seção `apps`

Lista mista com dois formatos aceitos:

```yaml
apps:
  - winget: Valve.Steam
  - url: https://exemplo.com/setup.exe
    sha256: <64_hex_lowercase_ou_uppercase>
    args: /VERYSILENT
```

- Entradas `url` aceitam **apenas `https://`** e exigem `sha256` válido de 64 dígitos hexadecimais.

## Seção `jogos`

Lista de jogos instalados/gerenciados no Windows:

- `nome`: apenas minúsculas, dígitos, `-` e `_` (`^[a-z0-9][a-z0-9_-]*$`), sem duplicatas.
- `steam_id`: inteiro positivo (`> 0`).
- `processo`: nome do executável sem caminho e sem `.exe`.
- `autostart`: booleano (`false` por padrão).

## Seção `biblioteca` (opcional)

- `particao`: `criar` ou caminho `/dev/disk/by-partuuid/...` de uma partição NTFS existente (labels não são aceitos para evitar colisões).
- `tamanho`: obrigatório quando `particao: criar` (mínimo `1G`).

## Seção `sessao`

| Chave | Obrigatória | Padrão | Valores / Regras |
|---|---|---|---|
| `retorno` | Não | `reboot` | `reboot` ou `hibernate`. |
| `shell` | Não | `desktop` | `desktop` ou `steam-bigpicture`. |
| `validade` | Não | `30m` | Duração usando `h`, `m` e `s` (ex.: `30m`, `1h30m`, `90s`). Tempo máximo para a sessão escrita antes do reboot continuar válida ao iniciar o Windows. |
