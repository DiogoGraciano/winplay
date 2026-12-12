# O que é o Winplay

O **Winplay** é uma ferramenta para Linux (com interface gráfica em GPUI e CLI `winplay`) que instala um **Windows 11 enxuto em bare metal** a partir do próprio Linux e permite abrir jogos nele com um comando ou um clique.

Ele foi criado principalmente para **jogos com anti-cheat de kernel** que bloqueiam Proton/Wine e máquinas virtuais (por exemplo: BattlEye, Easy Anti-Cheat, Ricochet, EA AntiCheat ou Vanguard).

## Como o fluxo funciona

1. **Configurar:** Você escolhe o disco, a ISO oficial do Windows 11, a conta local, o perfil de debloat, os apps e os jogos no [Assistente da GUI](/guia/interface-grafica) ou editando `~/.config/winplay/winplay.yaml`.
2. **Instalar de forma desassistida:** O `winplay install` (ou o botão na GUI) particiona o alvo, extrai a imagem da ISO para a partição temporária `WPSETUP` e agenda um único boot no WinPE via `BootNext`. O PC entra no WinPE, aplica a imagem, roda a OOBE via `unattend.xml`, executa o provisionamento (`provision.ps1` com debloat, apps `winget` e tarefas) e volta automaticamente para o Linux.
3. **Jogar e voltar:** Daí em diante, basta usar `winplay play <jogo>`, um atalho `.desktop` ou a tela **Jogos** da interface gráfica. O Linux reinicia (ou hiberna) direto no Windows já abrindo o jogo. Quando você fecha o jogo, um aviso de 30 segundos é exibido no Windows e o PC retorna ao Linux.

## Todos os jogos usam o mesmo Windows

Ao adicionar vários jogos no `winplay.yaml` ou no Assistente, **não é criada uma instalação nova do Windows para cada jogo**:

- O Windows fica instalado **uma única vez** na partição `GAMEWIN`.
- A lista `jogos` apenas registra os apelidos usados em `winplay play <jogo>`, nos atalhos `.desktop` e na tela **Jogos**.
- Quando você muda ou adiciona novos jogos no `winplay.yaml`, não precisa reinstalar o Windows — basta rodar `winplay shortcuts` (e `winplay sync` se usar a biblioteca compartilhada `GAMES`).

::: info Sessão única na hora de jogar
Cada jogo cadastrado é passado para o launcher do Windows na sessão daquela partida (armazenada em `GAMES` ou `WPSETUP`) usando o `steam_id`, o nome do executável (`processo`) e o comportamento de retorno configurados em `sessao`.
:::

## O que o Winplay NÃO faz

Para manter previsibilidade, segurança e legalidade, estão explicitamente fora do escopo:

- **Não usa VM, container, Wine ou Proton:** o objetivo é Windows nativo em hardware real (bare metal).
- **Não distribui ISO do Windows nem imagens modificadas:** você fornece sua própria ISO oficial x64 da Microsoft.
- **Não burla requisitos do Windows 11 ou anti-cheats:** como a aplicação usa DISM/wimlib, o Winplay valida por conta própria TPM 2.0, suporte a Secure Boot e CPU suportada antes de liberar o plano.
- **Não suporta BIOS legado / MBR nem Windows 10:** apenas firmware **UEFI** com tabela **GPT** e Windows 11 x64.
- **Não instala via Flatpak:** os helpers privilegiados precisam morar em `/usr/lib/winplay` fora de caminhos graváveis pelo usuário e registrar ações no polkit do sistema.
