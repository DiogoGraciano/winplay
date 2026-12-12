# Jogos, Steam e biblioteca compartilhada

Depois que o Windows chega à Fase 8 (`finalizado`), o **Winplay** automatiza todo o ciclo de abrir um jogo no Windows e voltar para o Linux quando você termina de jogar.

![Tela Jogos do Winplay](/screenshots/03-jogos.png)

## Cadastrando jogos (`jogos`)

Cada entrada em `jogos` no `winplay.yaml` (ou no Passo 6 do Assistente) descreve um jogo:

```yaml
jogos:
  - nome: pubg
    steam_id: 578080
    processo: TslGame
    autostart: false
  - nome: apex
    steam_id: 1172470
    processo: r5apex
    autostart: false
```

| Campo | Regra | Para que serve |
|---|---|---|
| `nome` | Minúsculas, números, `-` e `_` | Apelido usado em `winplay play <nome>` e no atalho `.desktop`. |
| `steam_id` | AppID numérico da Steam (> 0) | Usado pelo `winplay sync` (`steamcmd`) e para abrir o jogo via Steam no Windows. |
| `processo` | Nome do executável **sem `.exe`** e sem caminho | O launcher do Windows monitora esse processo; quando ele fecha, inicia o retorno ao Linux. |
| `autostart` | `true` ou `false` | Se configurado para iniciar automaticamente no logon quando aplicável. |

::: warning Escreva `processo` sem `.exe`
O `launcher.ps1` aguarda o encerramento do processo no Windows usando `Wait-Process`. Se você colocar `TslGame.exe` em vez de `TslGame`, o planejador emite aviso — use sempre o nome do processo sem `.exe`.
:::

## Biblioteca compartilhada (`biblioteca` / partição `GAMES`)

O bloco `biblioteca` configura uma partição NTFS compartilhada (`GAMES`) onde os jogos da Steam podem ser mantidos em comum entre Linux e Windows:

```yaml
biblioteca:
  particao: criar        # ou /dev/disk/by-partuuid/...
  tamanho: 300G          # obrigatório se particao: criar (mínimo 1G)
```

- **`criar`**: o Winplay cria e formata uma partição `GAMES` (NTFS) durante o particionamento inicial (`winplay install`).
- **`/dev/disk/by-partuuid/...`**: reaproveita uma partição NTFS já existente (ela **não** é apagada pelo `winplay uninstall`).

### Baixando e atualizando jogos pelo Linux (`winplay sync`)

Com `steamcmd` instalado e a biblioteca `GAMES` configurada:

1. Faça login uma vez na Steam (o token fica salvo no `steamcmd`; o Winplay guarda apenas o nome de usuário):

```sh
winplay sync --login meu_usuario_steam
```

2. Baixe ou atualize todos os jogos de `jogos` (ou apenas um deles):

```sh
winplay sync
# Ou apenas um jogo:
winplay sync pubg
```

Durante o `sync`, o Winplay monta a partição `GAMES` temporariamente via `winplay-helper`, garante a pasta da biblioteca Steam no formato esperado pelo Windows (`appmanifest_<id>.acf` + arquivos do jogo) e desmonta a partição ao terminar.

## Abrindo jogos e voltando para o Linux

Para jogar a partir do terminal:

```sh
winplay play pubg
# Ou sem contagem regressiva de 5 segundos:
winplay play pubg --agora
```

Para abrir o Windows sem iniciar nenhum jogo automaticamente:

```sh
winplay windows
```

Você também pode usar a tela **Jogos** da `winplay-gui` ou os atalhos `.desktop` criados em `~/.local/share/applications/` (regeneráveis a qualquer momento com `winplay shortcuts`).

### Como o retorno ao Linux funciona (`sessao`)

Antes de trocar de sistema, o Winplay grava um token de sessão assinado na partição `GAMES` (ou `WPSETUP`) com validade configurável (`sessao.validade`, padrão `30m`), monta e desmonta as partições do Windows para não corromper o NTFS e configura `BootNext` para o Windows.

Ao iniciar o Windows:
1. O `launcher.ps1` lê a sessão ativa dentro do prazo de validade.
2. Abre o shell configurado em `sessao.shell`:
   - `desktop`: área de trabalho padrão do Windows + o jogo pela Steam.
   - `steam-bigpicture`: inicia a Steam em modo Big Picture (`-gamepadui`) junto com o jogo.
3. Aguarda o processo do jogo (`TslGame`, `r5apex`, etc.) aparecer e depois encerrar.
4. Exibe um aviso na tela com **contagem regressiva de 30 segundos** para permitir cancelar caso queira continuar no Windows; ao zerar, reinicia o computador de volta ao Linux.

### `retorno: reboot` vs `retorno: hibernate`

- **`reboot` (padrão):** encerra a sessão do Linux normalmente e reinicia no Windows. Mais rápido e sem depender de arquivo/partição de swap.
- **`hibernate`:** tenta hibernar o Linux (`systemctl hibernate`) antes de passar pelo bootloader até o Windows, preservando seus aplicativos Linux abertos ao voltar. Se o sistema não tiver suporte válido a hibernação (ou faltar swap configurado), o Winplay avisa e cai com segurança para `reboot`.

::: tip Jogar sem digitar senha
Rode `winplay doctor --fix` uma vez após finalizar a instalação. Isso cria uma regra polkit autorizando apenas o seu usuário a chamar `org.winplay.session` (agendar `BootNext` para o Windows e desmontar partições do winplay) sem precisar de senha todas as vezes.
:::
