# Início rápido

Este guia leva você da verificação inicial até rodar o primeiro jogo no Windows nativo e voltar para o Linux.

## Passo 1: Rode o diagnóstico

Antes de configurar o disco, verifique se o firmware, TPM 2.0, CPU e dependências de sistema estão prontos:

```sh
winplay doctor
```

Corrija qualquer item marcado como `ERRO` seguindo as dicas impressas (por exemplo, ativar UEFI/fTPM na BIOS ou ajustar `timedatectl set-local-rtc 0`). Avisos não bloqueantes como `Intel VMD` indicam se você precisa informar drivers na configuração.

## Passo 2: Crie a configuração

Você pode fazer isso pela **interface gráfica** ou pelo **terminal** — os dois produzem o mesmo arquivo `~/.config/winplay/winplay.yaml`.

::: code-group

```sh [Interface gráfica (recomendado)]
winplay-gui --assistente
```

```sh [Terminal (CLI)]
winplay init
$EDITOR ~/.config/winplay/winplay.yaml
```

:::

No [Assistente](/guia/interface-grafica):
1. Escolha o disco alvo (o ideal é um SSD dedicado, espaço livre ou um disco de dados secundário).
2. Escolha se vai criar uma `ESP nova` (recomendado em disco separado) ou reaproveitar a `ESP existente` (no mesmo disco do Linux).
3. Clique em **Procurar ISO...** para selecionar sua ISO oficial do Windows 11 no gerenciador de arquivos e confira edição/idioma/teclado/fuso.
4. Defina usuário local, opção de senha (pedida na hora da instalação ou vazia) e Wi-Fi opcional.
5. Escolha o perfil de debloat (`Mínimo`, `Gamer` ou `Agressivo`), ajuste exceções e adicione apps (`Valve.Steam`, `Discord.Discord`, etc.).
6. Cadastre seus jogos (há presets populares ou campos manuais), a biblioteca compartilhada (`GAMES`) e o modo de retorno (`Reboot` ou `Hibernate`).
7. Revise o plano no **Passo 7** e avance para a confirmação no **Passo 8**.

## Passo 3: Simule e valide o plano (pelo terminal)

Se configurou pelo CLI, rode sempre `winplay plan` antes de instalar. Esse comando **nunca escreve nada em disco**: ele valida a config, lê o disco real com `lsblk`/`sgdisk`, lê a ISO e imprime exatamente quais partições serão criadas e quais comandos serão executados.

```sh
winplay plan
```

::: tip Quer simular a preparação de arquivos sem particionar?
Você também pode testar a geração de plano/fluxo inicial com:
```sh
winplay install --dry-run
```
:::

## Passo 4: Inicie a instalação (Fases 2 a 4 no Linux)

Pela GUI, confira o resumo do disco e faça a confirmação única (marcando a caixa de confirmação ou digitando `APAGAR`, se houver perda de dados) antes de clicar em **Iniciar instalação**. Pelo terminal:

```sh
winplay install
```

O que acontece agora:
- O Winplay pede as senhas marcadas como `prompt` (conta Windows e Wi-Fi opcional) — elas **nunca são gravadas no `winplay.yaml`**, vão apenas para o payload temporário e são removidas pelo Windows ao final do provisionamento.
- Você confirma no terminal a criação/formatação da partição alvo (digitando `GAMEWIN` em modos não destrutivos ou `APAGAR` quando houver perda de dados).
- O agente `pkexec` solicita sua senha de administrador para particionar o disco via `winplay-helper`.
- O Winplay copia o WinPE e a imagem da ISO para a partição `WPSETUP`, verifica checksums e configura o `BootNext` UEFI para o próximo boot ser o WinPE.

Ao final da Fase 4, reinicie o computador (ou use `winplay install --reboot` / o botão **Reiniciar agora** na tela [Instalação](/guia/interface-grafica#_3-tela-instalacao)).

## Passo 5: Instalação automática (Fases 5 a 7 no WinPE e Windows)

Sem você precisar tocar em nada:

1. O PC entra no **WinPE**, localiza os volumes `GAMEWIN`, `WPSETUP` e `ESP` por arquivo marcador, aplica a imagem do Windows, configura drivers offline e grava a entrada UEFI com `bcdboot`.
2. O Windows reinicia na primeira passagem (`specialize` + `oobeSystem`) usando o `unattend.xml` gerado, cria sua conta local e dispara o script `provision.ps1`.
3. O `provision.ps1` aplica o debloat, instala os apps do `winget`/URL com SHA-256, ajusta o relógio RTC para UTC, registra a tarefa de sessão e apaga todos os arquivos sensíveis da `WPSETUP`.
4. Ao concluir, o Windows agenda de volta o Linux e reinicia.

## Passo 6: Finalize no Linux e jogue

De volta ao Linux, finalize a instalação (o estado passa da Fase 7 para a Fase 8 — `finalizado`):

- Na **GUI**: abra a aba **Instalação** e clique em **Verificar e finalizar**.
- No **terminal**: rode mais uma vez:

```sh
winplay install
```

Esse passo limpa a partição temporária de boot de instalação (`WPSETUP` / entradas provisórias), registra a instalação como finalizada, coleta os logs de provisionamento do Windows e recria os atalhos `.desktop`.

Agora, rode uma vez para liberar `winplay play` sem senha de administrador:

```sh
winplay doctor --fix
```

E abra seu jogo:

```sh
winplay play pubg
```

Se configurada a biblioteca compartilhada (`GAMES`) e você tiver o `steamcmd`, pode baixar ou atualizar o jogo ainda no Linux antes de reiniciar:

```sh
winplay sync --login meu_usuario_steam
winplay sync
```
