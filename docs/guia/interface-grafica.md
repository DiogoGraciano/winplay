# Interface gráfica (Tela a tela)

A interface gráfica (`winplay-gui`) reúne todo o ciclo de vida do **Winplay** em um aplicativo nativo desenvolvido em **GPUI** (acelerado por Vulkan), com tema escuro (**Winplay Obsidian**) e opção de **Tema claro** no rodapé da barra lateral.

Você pode abri-la pelo menu de aplicativos do sistema ou via terminal:

```sh
winplay-gui
# Abrir diretamente no Passo 1 do Assistente:
winplay-gui --assistente
# Usar outro arquivo de configuração YAML:
winplay-gui --config ~/configs/meu-winplay.yaml
```

## Estrutura da janela e navegação

À esquerda fica a barra lateral fixa com a identidade visual do **Winplay**, o resumo `Linux → Windows`, as **5 telas principais** (**Início**, **Assistente**, **Instalação**, **Jogos** e **Diagnóstico**), o botão de alternância entre tema escuro/claro e a versão instalada.

---

## 1. Tela Início

![Tela Início do Winplay](/screenshots/01-inicio.png)

A tela **Início** funciona como painel de status geral sempre que você abre o Winplay:

- **Cartão principal:** exibe a logo, o resumo do aplicativo e botões de atalho direto para as outras quatro áreas (**Assistente**, **Instalação**, **Jogos** e **Diagnóstico**).
- **Cartão Instalação:** mostra o crachá com a fase atual (`Fase 1` a `Fase 8`) e o caminho exato do arquivo `winplay.yaml` ativo (por exemplo, `/home/jogador/.config/winplay/winplay.yaml`). Quando ainda não há instalação, orienta começar pelo Assistente.
- **Alertas do diagnóstico:** destaca apenas avisos ou erros vindos do `winplay doctor`. Se estiver tudo certo, exibe a confirmação verde **"Nenhum aviso nem erro."**.

---

## 2. Assistente de instalação (8 passos)

O **Assistente** lê seu `winplay.yaml` existente (ou inicia a partir do modelo padrão embutido), valida cada etapa antes de permitir avançar e mantém no topo pílulas clicáveis para voltar a qualquer passo concluído.

### Passo 1 — Disco e modo

![Passo 1 do Assistente: Disco e modo](/screenshots/assistente-01-disco.png)

Aqui você escolhe em qual disco físico o Windows será instalado e como a tabela de partições será tratada:

- **Lista de discos detectados:** o Winplay consulta o `lsblk` e exibe apenas discos com link estável em `/dev/disk/by-id/`. Cada cartão mostra modelo, capacidade, barramento (`nvme`, `sata`), caminho `/dev/disk/...` e crachás amarelos quando há partições montadas ou mídia removível. O botão **Atualizar a lista de discos** reescaneia novos SSDs ou partições liberadas sem fechar o aplicativo.
- **Campo Disco:** preenchido automaticamente ao clicar em um cartão (mas aceita ajuste manual).
- **Modo (`Espaço livre`, `Partição existente` ou `Disco inteiro`):**
  - **Espaço livre:** cria as partições em espaço não alocado, sem tocar em nada existente; libera o seletor de tamanho (`64 GB` a `500 GB` ou valor personalizado).
  - **Partição existente:** permite selecionar uma partição pré-existente (`/dev/disk/by-partuuid/...`) para receber o Windows (`GAMEWIN`).
  - **Disco inteiro:** apaga toda a tabela GPT e recria tudo do zero.
- **Proteção de discos montados no modo `Disco inteiro`:**
  - Se você selecionar um disco de **dados secundário** montado (como `/dev/sda` em `/mnt/Dados-SSD2` no exemplo acima), aparece um cartão amarelo com a caixa **Desmontar partições de dados do disco para formatar o disco inteiro**. Marcando-a, o `winplay-helper` desmontará as partições com segurança antes de particionar.
  - Se o disco contiver montagens do **sistema Linux** (`/`, `/boot`, `/home`, swap, LVM, LUKS ou RAID), o Winplay bloqueia o modo `Disco inteiro` com um aviso em vermelho e impede prosseguir.

### Passo 2 — ESP

![Passo 2 do Assistente: Partição de boot EFI (ESP)](/screenshots/assistente-02-esp.png)

Define onde ficarão os arquivos de inicialização UEFI do Windows:

- **Nova (recomendado):** cria uma ESP dedicada de 300 MiB no próprio disco escolhido para o Windows. Não encosta na partição EFI do Linux.
- **Existente (do Linux):** reaproveita a ESP do Linux quando você está instalando o Windows em espaço livre do mesmo SSD. O Winplay escreve apenas dentro de `\EFI\Microsoft` e faz backup único de `\EFI\Boot\bootx64.efi`.

### Passo 3 — ISO e edição

![Passo 3 do Assistente: Seleção de ISO e edição do Windows 11](/screenshots/assistente-03-iso.png)

Seleciona a imagem oficial do Windows 11 e configura idioma/região do `unattend.xml`:

- **Procurar ISO...:** abre o gerenciador de arquivos nativo do seu desktop para localizar o arquivo `.iso` (a ISO fica no seu Linux; o Winplay apenas a lê em modo somente leitura).
- **Detecção automática:** assim que a ISO é selecionada, o Winplay inspeciona `sources/install.wim` ou `sources/install.esd` em segundo plano e carrega as edições e idiomas encontrados diretamente nos selects abaixo.
- **Selects pesquisáveis:** escolha **Edição** (ex.: `Windows 11 Pro`), **Idioma** (ex.: `pt-BR`), **Teclado** (ex.: `ABNT2`, `en-US`) e **Fuso horário** (mapeado para os identificadores oficiais do Windows), todos com opção **"Outro (digitar manualmente)..."**.
- **Chave do Windows (opcional):** aceita chave de ativação no formato `XXXXX-XXXXX-XXXXX-XXXXX-XXXXX`, caso queira já preencher na OOBE.

### Passo 4 — Conta e rede

![Passo 4 do Assistente: Conta local, Wi-Fi e drivers](/screenshots/assistente-04-conta.png)

Configura a conta local do Windows, conexão inicial e drivers para o WinPE/Windows:

- **Usuário do Windows e Nome do computador:** cria uma conta local (sem exigir conta Microsoft na instalação) e define o nome do PC na rede.
- **Senha do Windows (`Definir agora` ou `Sem senha`):** quando definida na instalação, os dois campos ficam apenas em memória, vão exclusivamente para o payload temporário e **nunca são gravados no `winplay.yaml`, no `state.json` nem nos logs** (o próprio script no Windows remove os segredos após concluir).
- **Rede Wi-Fi (opcional):** caso o PC não esteja no cabo Ethernet durante a instalação, informe o SSID e a senha (ou marque rede aberta) para o Windows se conectar e baixar apps pelo `winget`.
- **Pasta de drivers (opcional) com `Procurar pasta...`:** útil principalmente para controladores **Intel VMD/RST** ou placas de rede sem driver nativo no WinPE. Os arquivos `.inf` dessa pasta são carregados já no WinPE e injetados no Windows instalado.

### Passo 5 — Debloat e apps

![Passo 5 do Assistente: Perfis de debloat, selects e prévia ao vivo](/screenshots/assistente-05-debloat.png)

Personaliza quais pacotes UWP/Appx serão removidos e quais programas serão instalados no primeiro boot:

- **Perfil de debloat (`Mínimo`, `Gamer` ou `Agressivo`):** alterna os presets cumulativos oficiais e atualiza os dois selects logo abaixo.
- **Manter e Remover também:** ambos possuem **selects pesquisáveis** mostrando nomes amigáveis ao lado do identificador Appx (por exemplo, `Vincular ao Celular (Phone Link) (Microsoft.YourPhone)` ou `Paint (Microsoft.Paint)`) além dos campos editáveis por vírgula.
- **Adicionar app rapidamente (`winget`):** select pesquisável para adicionar com um clique programas populares como `Valve.Steam`, `Discord.Discord`, `Microsoft.VCRedist.2015+.x64`, `EpicGames.EpicGamesLauncher`, `OBSProject.OBSStudio` e outros.
- **Resumo do que o debloat vai fazer:** painel em duas colunas atualizado em tempo real a cada edição:
  - Coluna esquerda (**Será removido**): contagem e lista exata dos pacotes que o `provision.ps1` vai desinstalar.
  - Coluna direita (**Será mantido**): mostra separadamente suas exceções em verde (**Mantido por você**) e a lista imutável (**Protegido pelo Winplay**), garantindo que Store, `winget`, Windows Security, runtimes (`VCLibs`, `.NET`, `UI.Xaml`), codecs e serviços Xbox exigidos por anti-cheats (`XboxIdentityProvider`, `GamingServices`, `Xbox.TCUI`) nunca sejam removidos.

### Passo 6 — Jogos

![Passo 6 do Assistente: Jogos, biblioteca compartilhada e sessão](/screenshots/assistente-06-jogos.png)

Cadastra seus jogos e define como funciona o retorno automático para o Linux:

- **Jogos cadastrados:** lista os jogos já configurados (nome, Steam AppID e processo monitorado) com botão **Remover**.
- **Adicionar jogo popular:** select pesquisável com presets prontos para títulos comuns com anti-cheat de kernel (PUBG, Apex Legends, Rainbow Six Siege, Destiny 2, Rust, DayZ, GTA V, Call of Duty, EA SPORTS FC 25), além dos campos manuais para qualquer outro jogo da Steam.
- **Biblioteca compartilhada (`GAMES`):** escolha entre `Sem biblioteca`, `Criar` (definindo o tamanho via select, ex.: `300 GB`) ou `Usar uma existente` (selecionando uma partição NTFS por `by-partuuid`).
- **Sessão de jogo:** escolhe o comportamento ao sair do jogo no Windows (**Ao fechar o jogo**: `Reiniciar no Linux` ou `Hibernar o Linux`) e a interface aberta no Windows (**Shell**: `Área de trabalho` ou `Steam Big Picture`).

### Passo 7 — Revisão do plano

![Passo 7 do Assistente: Revisão do plano e opções avançadas](/screenshots/assistente-07-revisao.png)

Antes de gravar ou formatar qualquer disco, o Assistente salva o `winplay.yaml` (pedindo confirmação caso detecte alterações externas no arquivo) e roda o mesmo planejador do `winplay plan`:

- **Resumo de problemas:** contabiliza `erro(s)` e `aviso(s)` e exibe cartões coloridos para cada verificação de disco, hardware e ISO (quando há erros, o avanço para a confirmação fica bloqueado).
- **Opções do plano:** caixas explícitas para liberar exceções conscientes:
  - **Aceitar disco removível ou USB** (`--allow-removable`)
  - **Aceitar ESP que já tem outro Windows** (`--share-esp-with-windows`)
  - **Apagar a assinatura da partição existente** (`--wipe`)
  - **Desmontar partições de dados do disco para formatar o disco inteiro** (`--unmount-disk`)
- **Gerar o plano de novo:** recalcula o plano imediatamente após marcar qualquer opção acima.
- **Plano completo:** área rolável em fonte monoespaçada mostrando a identidade completa do disco, partições que serão apagadas (se houver), nova tabela GPT e marcadores que serão gravados.

### Passo 8 — Confirmação

![Passo 8 do Assistente: Resumo final e confirmação única](/screenshots/assistente-08-confirmacao.png)

A tela final de segurança foi desenhada para deixar claro **exatamente onde** e **o quê** será gravado, com uma única ação de confirmação:

- **Cartão de resumo (`Confirmação da formatação`):** exibe modelo, tamanho, dispositivo (`/dev/nvme1n1`) e caminho estável `/dev/disk/by-id/...` do disco alvo, além do modo e das partições previstas (`GAMEWIN` e `GAMES`, se houver).
- **Planos destrutivos (`disco-inteiro` ou `particao-existente` com `--wipe`):** mostra um cartão vermelho listando as partições que deixarão de existir e pede apenas que você digite **`APAGAR`** no campo único para habilitar o botão vermelho **Iniciar instalação** (também aceita confirmar com `Enter`).
- **Planos não destrutivos (`espaco-livre` ou partição vazia):** exibe um único checkbox confirmando a criação/formatação da partição `GAMEWIN` antes de liberar o botão **Iniciar instalação**.

---

## 3. Tela Instalação

![Tela Instalação do Winplay](/screenshots/02-instalacao.png)

Depois que você confirma o Passo 8 no Assistente (ou ao reabrir o app em qualquer fase entre 2 e 8), a tela **Instalação** coordena as 8 fases do processo:

- **Linha do tempo e barra de progresso:** mostra o status individual das fases no **Linux (1 a 4)**, no **WinPE (5)**, no **Windows (6 e 7)** e a conclusão de volta no **Linux (8)**.
- **Log ao vivo:** exibe em tempo real as etapas executadas pela preparação no Linux (particionamento via `winplay-helper`, extração da ISO, renderização de templates, cópia para `WPSETUP` e configuração do `BootNext`). Durante as fases preparatórias longas no Linux, oferece um botão seguro de **Cancelar** que interrompe os processos filhos e limpa arquivos temporários.
- **Ações pós-Fase 4:**
  - **Reiniciar agora** (com confirmação em dois cliques dentro do próprio botão) para entrar no WinPE e rodar a instalação desassistida.
  - **Verificar e finalizar:** usado após voltar do Windows para validar a Fase 7, limpar a preparação temporária e concluir na Fase 8.
  - **Reagendar o boot:** fica disponível se você voltou para o Linux antes da hora ou se o firmware ignorou o `BootNext`, permitindo rearmar o próximo boot para o WinPE ou para o Windows com um clique.

---

## 4. Tela Jogos

![Tela Jogos do Winplay](/screenshots/03-jogos.png)

Quando a instalação atinge a **Fase 8 (`finalizado`)**, a tela **Jogos** libera os controles de uso diário:

- **Cartões de jogos:** cada entrada configurada no `winplay.yaml` exibe nome, `Steam AppID`, nome do processo monitorado e dois botões:
  - **Jogar:** inicia uma contagem regressiva visível de 5 segundos (cancelável a qualquer momento), desmonta partições do Windows abertas no Linux, grava a sessão assinada com o jogo selecionado, agenda o `BootNext` e reinicia/hiberna no Windows já abrindo o jogo.
  - **Baixar ou atualizar:** executa o `winplay sync` para aquele jogo via `steamcmd` diretamente na partição compartilhada `GAMES` sem sair do Linux, exibindo o status e o caminho do manifesto atualizado (`appmanifest_<id>.acf`) logo abaixo do cartão.
- **Abrir só o Windows:** no canto superior direito, permite entrar no Windows para ajustes ou atualizações sem iniciar nenhum jogo automaticamente.

---

## 5. Tela Diagnóstico

![Tela Diagnóstico do Winplay](/screenshots/04-diagnostico.png)

Equivalente visual de `winplay doctor` e `winplay doctor --fix`:

- **Lista completa de verificações:** mostra firmware UEFI, `BootOrder`, TPM 2.0, suporte a Secure Boot, instruções/modelo do processador, controlador Intel VMD, relógio da placa-mãe (RTC em UTC), driver Vulkan, regra polkit de jogar sem senha e todos os binários exigidos no Linux (`lsblk`, `sgdisk`, `wimlib-imagex`, `efibootmgr`, `7z`, etc.), com dicas diretas de correção sempre que algum item não estiver `ok`.
- **Verificar de novo:** reexecuta todas as verificações instantaneamente após você instalar um pacote ou alterar um ajuste do sistema.
- **Corrigir:** aplica automaticamente a regra polkit para permitir `Jogar` sem pedir senha toda vez (`org.winplay.session`) e restaura a ordem de boot salva com o Linux em primeiro lugar, quando aplicável.
