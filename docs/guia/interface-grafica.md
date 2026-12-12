# Interface gráfica (Assistente)

O binário `winplay-gui` oferece todas as operações do winplay em uma interface escrita em **GPUI** (acelerada por Vulkan), com tema escuro (**Winplay Obsidian**) e tema claro alternável no rodapé da barra lateral.

Você pode abri-la pelo menu de aplicativos do seu ambiente Linux ou pelo terminal:

```sh
winplay-gui
# Ou diretamente no passo 1 do assistente:
winplay-gui --assistente
# Ou apontando outro arquivo YAML:
winplay-gui --config ~/configs/meu-winplay.yaml
```

## As 5 telas principais

| Tela | Para que serve |
|---|---|
| **Início** | Resumo da instalação atual (fase 1 a 8), caminho do `winplay.yaml`, alertas do `winplay doctor` e atalhos rápidos. |
| **Assistente** | Configura do zero (ou edita o `winplay.yaml` existente) em 8 passos guiados, valida o plano e dispara a instalação. |
| **Instalação** | Acompanha o progresso entre Linux, WinPE e Windows, exibe logs em tempo real, cancela fases preparatórias com segurança e traz os botões **Verificar e finalizar**, **Reagendar o boot** e **Reiniciar agora**. |
| **Jogos** | Lista os jogos configurados, inicia uma partida com contagem regressiva cancelável, abre só o Windows ou dispara `winplay sync` pela Steam na partição `GAMES`. |
| **Diagnóstico** | Mostra todas as checagens do `winplay doctor` (dependências, UEFI, TPM 2.0, Secure Boot, CPU, Intel VMD, RTC, Vulkan) e o botão **Corrigir** (`doctor --fix`). |

## Os 8 passos do Assistente

O Assistente só avança quando o passo atual está consistente e mantém um histórico clicável nos passos já concluídos.

### 1. Disco e modo
- Lista todos os discos físicos detectados com links estáveis em `/dev/disk/by-id/`, tamanho, barramento (`nvme`, `sata`, etc.) e tags visuais indicando pontos de montagem ativos ou se o disco é removível.
- Permite alternar entre **Espaço livre**, **Partição existente** e **Disco inteiro**, com selects pesquisáveis para tamanho (`64 GB` até `500 GB` ou personalizado) ou partição (`/dev/disk/by-partuuid/...`).
- Se **Disco inteiro** for escolhido num disco secundário de dados montado (como `/mnt/Dados-SSD2`), aparece a caixa **Desmontar partições de dados do disco para formatar o disco inteiro**. Discos do sistema Linux exibem bloqueio em vermelho.

### 2. ESP
- Permite escolher entre **Nova (recomendado)** — ideal para SSD exclusivo — ou **Existente (do Linux)** no mesmo disco.

### 3. ISO e edição
- Traz o botão **Procurar ISO...**, que abre o gerenciador de arquivos nativo do seu desktop para escolher a ISO `.iso` do Windows 11.
- Ao escolher a ISO, o winplay lê o índice `install.wim` / `install.esd` em segundo plano e popula automaticamente os selects pesquisáveis de **Edição** e **Idioma**, além de selects para **Teclado**, **Fuso horário** e campo opcional de chave do Windows (`XXXXX-...`).

### 4. Conta e rede
- Define usuário local do Windows, modo de senha (**Perguntar ao instalar** ou **Sem senha**), nome do computador (`GAMEPC` etc.), Wi-Fi opcional (SSID + escolha de senha) e o botão **Procurar pasta...** para selecionar uma pasta opcional de drivers (como Intel VMD/RST ou rede).

### 5. Debloat e apps
- Alterna o perfil (**Mínimo**, **Gamer** ou **Agressivo**).
- Os campos **Manter** e **Remover também** possuem **selects pesquisáveis** preenchidos com os pacotes correspondentes ao perfil selecionado (com nomes amigáveis ao lado do ID Appx), além de continuarem editáveis manualmente.
- Logo abaixo, o cartão **Resumo do que o debloat vai fazer** mostra em duas colunas exatamente quantos e quais pacotes **serão removidos** e quais **serão mantidos** (exceções do usuário + lista protegida do sistema/jogos).
- Permite adicionar aplicativos populares pelo select pesquisável do **winget** ou editar a lista livremente (apps por `url` + `sha256` continuam preservados do `winplay.yaml`).

### 6. Jogos
- Oferece presets prontos para jogos populares (PUBG, Apex Legends, Rainbow Six Siege, Destiny 2, Rust, DayZ, GTA V, Call of Duty, EA SPORTS FC 25) ou cadastro manual (`nome`, `steam_id`, `processo`).
- Configura a **Biblioteca compartilhada (`GAMES`)** (`Não criar`, `Criar partição GAMES` ou `Usar partição existente`) e as preferências de sessão (**Retorno ao Linux**: `Reiniciar` ou `Hibernar`; **Interface ao abrir**: `Área de trabalho` ou `Steam Big Picture`).

### 7. Revisão do plano
- Grava o `winplay.yaml` (pedindo confirmação caso já exista um arquivo modificado) e executa o planejador sem tocar em disco.
- Exibe todos os **Erros**, **Avisos** e **Infos**, as opções avançadas do plano (**Aceitar disco removível ou USB**, **Aceitar ESP que já tem outro Windows**, **Apagar a assinatura da partição existente**, **Desmontar partições de dados do disco**) e o plano textual completo com comandos e tabela GPT prevista.

### 8. Confirmação
- Exibe um resumo direto do disco alvo, do modo escolhido, das partições que serão criadas (`GAMEWIN`, `GAMES` quando houver) e, em modo destrutivo, das partições que serão apagadas.
- **Confirmação em um único passo:** basta marcar a caixa de confirmação (quando o plano usa `espaco-livre` ou partição vazia) ou digitar `APAGAR` (quando o plano destrói dados existentes, como `disco-inteiro` ou `particao-existente` com apagamento de assinatura) e clicar em **Iniciar instalação**.
