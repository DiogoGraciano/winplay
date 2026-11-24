# winplay: especificação

Versão da spec: 0.5. Status: marcos M0 a M6 implementados; falta validar em hardware real o que depende de anti-cheat, Steam e firmware (ver Apêndice D).

Implementação em **Rust**, com interface gráfica em **GPUI** (o framework de UI do editor Zed). As mudanças em relação à 0.1 estão no [Apêndice A](#apêndice-a-mudanças-da-v01-para-a-v02), e as da 0.2 para a 0.3 (troca de Go por Rust e entrada da GUI) no [Apêndice B](#apêndice-b-mudanças-da-v02-para-a-v03), e as da 0.3 para a 0.4 (correções de revisão) no [Apêndice C](#apêndice-c-mudanças-da-v03-para-a-v04). O que mudou durante a implementação e o que os testes reais mostraram está no [Apêndice D](#apêndice-d-implementação-e-testes-reais-v05). Os trechos marcados **(a validar no Mx)** são hipóteses que só um teste em VM ou em hardware real confirma.

---

## 1. Visão geral

O winplay é uma ferramenta para Linux, com interface gráfica e CLI. Ele instala, a partir do próprio Linux, um Windows enxuto dedicado a jogos numa partição escolhida pelo usuário e, depois disso, abre um jogo nesse Windows com um clique. O fluxo de uso é:

1. O usuário configura a partição alvo, a ISO, os apps e os jogos no assistente da GUI (`winplay-gui`) ou escreve o `winplay.yaml` à mão. Os dois caminhos produzem o mesmo arquivo.
2. Inicia a instalação pela GUI ou com `winplay install`. O PC reinicia, o Windows se instala e se configura sozinho, instala os apps e volta para o Linux.
3. Daí em diante, o botão "Jogar" na GUI, `winplay play pubg` ou um atalho `.desktop` reinicia no Windows e abre o jogo. Quando o jogo fecha, o PC volta para o Linux.

Motivação: jogos com anti-cheat de kernel que não liberam o Proton (ex.: PUBG com BattlEye) e que bloqueiam VMs. A única forma confiável de jogá-los é rodar Windows nativo, e o winplay reduz o atrito disso ao mínimo.

### 1.1 Objetivos

- Toda a preparação acontece no Linux. Nenhuma etapa exige um Windows já rodando.
- A instalação é 100% desassistida depois do `winplay install`, exceto logins em apps (Steam Guard etc.).
- A configuração é declarativa e reproduzível: apagar e reinstalar o Windows gera o mesmo resultado.
- Nunca apagar dados fora da partição alvo. Segurança de disco é requisito, não feature.
- Ir e voltar entre Linux e Windows com um comando, com opção de hibernar o Linux e voltar com a sessão intacta.
- Biblioteca de jogos compartilhada, com download e atualização de jogos a partir do Linux.

### 1.2 Não objetivos

- Rodar Windows em VM, container ou via Wine/Proton.
- Burlar anti-cheat, licenciamento do Windows ou requisitos de jogos **ou do próprio Windows 11** (TPM 2.0, Secure Boot, CPU). Como a imagem é aplicada com DISM, o Windows Setup não checa esses requisitos. O winplay checa por conta própria (seção 4) e não serve como atalho para contorná-los.
- Distribuir ISOs ou imagens modificadas do Windows. O usuário fornece a ISO oficial.
- Suportar BIOS legado/MBR. Apenas UEFI + GPT.
- Suportar Windows 10 na v1 (pode entrar depois).

## 2. Arquitetura

```
 Linux (host)                                  Windows (alvo)
 ┌────────────────────────────┐
 │ winplay-gui (GPUI)         │
 │ winplay     (CLI, clap)    │
 └─────────────┬──────────────┘
               │ chamadas de biblioteca
 ┌─────────────▼──────────────┐                ┌──────────────────────────────┐
 │ winplay-core (Rust)        │   gera e       │ WinPE customizado            │
 │  config  ─ valida YAML     │   copia        │  deploy.cmd                  │
 │  disk    ─ lsblk/sgdisk    │ ─────────────▶ │   acha volumes por marcador  │
 │  stage   ─ ISO, wimlib     │                │   dism /Apply-Image          │
 │  render  ─ templates       │                │   edição offline do registro │
 │  boot    ─ efibootmgr      │                │   bcdboot                    │
 │  steam   ─ steamcmd        │                ├──────────────────────────────┤
 │  state   ─ estado/retomada │ ◀───────────── │ unattend.xml (specialize,    │
 │  play    ─ bootnext+hiber. │  status/logs   │   oobeSystem)                │
 └────────────────────────────┘  em WPSETUP    │ provision.ps1 (1º logon)     │
                                 (instalação)  │ launcher.ps1 (todo logon)    │
                                 e GAMES (uso) └──────────────────────────────┘
```

Componentes:

- **`winplay-core` (crate de biblioteca Rust)**: toda a lógica — config, planner, preparação, renderização, boot, estado, Steam, sessão. Não depende de GPUI nem de clap. É síncrono: as operações longas (export do wimlib, cópias, steamcmd) recebem um canal de progresso e cancelamento, e quem chama decide em que thread rodar. Assim o core não impõe um runtime async aos frontends.
- **Frontends**: dois binários finos sobre o mesmo core, sem lógica própria de disco ou boot.
  - `winplay-gui` (GPUI): assistente de instalação, status, biblioteca de jogos e botão "Jogar" (seção 5.1).
  - `winplay` (CLI, clap): os mesmos comandos para scripts, atalhos `.desktop`, testes e uso sem sessão gráfica.
  - A GUI chama o core diretamente, nunca o CLI por subprocesso. Os dois rodam sem privilégios.
- **Helpers privilegiados** (`winplay-helper` e `winplay-helper-session`): binários Rust pequenos que fazem as operações de root (seção 11). Não dependem do `winplay-core` nem da GPUI, só do `winplay-proto` (tipos e validação compartilhados), para que o código que roda como root seja pequeno e auditável. O core monta o plano; o helper recebe o plano e revalida tudo por conta própria.
- **Payload Windows**: arquivos de `templates/windows/`, embutidos no binário e gravados no `boot.wim` da partição de setup. Rodam sozinhos no WinPE, no specialize/OOBE e no primeiro logon. Os scripts (`deploy.cmd`, `provision.ps1`, `launcher.ps1`, `update-guard.ps1`) são estáticos: nenhum valor do YAML é interpolado neles, o que elimina injeção de comando. Eles leem `winplay.json`, `install_id.txt` e `tem_games.txt`, que o Linux gera. Só o `unattend.xml` e o `wifi.xml` são templates (minijinja, com escape de XML).
- **Canal de comunicação**: um volume que os dois sistemas leem e escrevem, com a pasta `winplay/` contendo status, logs e o arquivo de sessão.
  - Durante a instalação (fases 5 a 7) o canal é a **WPSETUP** (FAT32). Ela sempre existe nessa fase, e o Linux a lê sem driver NTFS e sem risco de volume sujo.
  - Depois do finalize, o canal é a pasta `winplay/` da **GAMES** (NTFS) ou, se não existir GAMES, a pasta `C:\winplay\` da GAMEWIN (seção 17, questão 3).
  - Os dois lados leem o local do canal da configuração renderizada: o Linux, do `state.json`; o Windows, do campo `canal` em `C:\winplay\winplay.json` (`G:\winplay\` ou `C:\winplay\`). Nenhum script assume `G:` fixo.

## 3. Layout de disco

| Label | FS | Tipo GPT | Tamanho | Ciclo de vida | Conteúdo |
|---|---|---|---|---|---|
| ESP existente ou nova | FAT32 | `EF00` | 260 a 300 MB (nova) | permanente | `\EFI\Microsoft\Boot` (bootmgr do Windows) |
| MSR | nenhum | `0C01` | 16 MB | permanente, só com `esp: nova` | reservada do Windows |
| `WPSETUP` | FAT32 | `0700` | WinPE + imagem + 512 MB (calculado no plano) | temporária, apagada no finalize | `EFI\`, `boot\`, `sources\boot.wim`, `install.swm`, payload, `winplay/` |
| `GAMEWIN` | NTFS | `0700` | `alvo.tamanho`, mín. 64 GB | permanente | sistema Windows; `winplay\` (canal, se não houver GAMES) |
| `GAMES` | NTFS | `0700` | config | permanente, opcional | `SteamLibrary/`, `winplay/` |

Labels FAT32 têm no máximo 11 caracteres. Por isso a partição de setup se chama `WPSETUP`, e não `WINPLAY-SETUP` (13 caracteres, que o `mkfs.fat -n` rejeita).

A WPSETUP não recebe a árvore inteira da ISO, porque o Windows Setup nunca roda. Ela recebe só o necessário para dar boot no WinPE (`EFI\`, `boot\`, `sources\boot.wim`) mais a imagem exportada (seção 7.1). O tamanho exato da imagem exportada só se conhece depois do export, então o `winplay plan` usa um limite superior: arquivos de boot + `install.wim` inteiro (ou 1,5× o `install.esd`, que cresce ao virar LZX) + 512 MB, arredondado para cima em GiB.

Recomendações:

- Windows num SSD separado do Linux, com ESP própria (`alvo.esp: nova`). Assim as atualizações do Windows não tocam na ESP do Linux, e o `uninstall` pode apagar `\EFI\Microsoft` sem medo.
- No mesmo disco, use `alvo.esp: existente`. Nesse caso, o Windows fica em primeiro na ordem de boot só durante a instalação, e a ordem é devolvida ao Linux no fim (seção 7.3).
- Com `alvo.esp: existente`, se a ESP já tiver `\EFI\Microsoft\Boot\BCD` (outro Windows instalado), o plano é **rejeitado**, salvo com `--share-esp-with-windows`. O bcdboot mesclaria as entradas no BCD do outro Windows, e o `uninstall` não teria como desfazer isso com segurança a partir do Linux.
- Com `alvo.esp: existente`, o `bcdboot` sobrescreve o caminho de fallback `\EFI\Boot\bootx64.efi`, que muitas distros usam (GRUB, systemd-boot) e que o firmware procura quando a NVRAM é apagada. Por isso, na fase 4, o helper copia esse arquivo (se existir) para `/var/lib/winplay/<install_id>/esp-fallback/`, junto com o SHA-256, e o finalize o restaura. O `doctor` confere o hash depois, porque o Windows Update também pode regravar o arquivo. Na ESP do Linux, o winplay só toca em `\EFI\Microsoft\`, `\EFI\Boot\bootx64.efi` e `winplay.marker` (seção 12, regra 10).
- Ao ser apagada no finalize, a WPSETUP vira espaço não alocado. A v1 não redimensiona partições. Para facilitar uma expansão manual da GAMEWIN depois, o planner posiciona a WPSETUP imediatamente após ela sempre que há espaço livre ali (sempre nos modos `espaco-livre` e `disco-inteiro`). No modo `particao-existente`, a WPSETUP vai para o maior trecho livre de `alvo.disco`, e o plano avisa que ela não ficará ao lado da GAMEWIN.

**Identificação das partições.** No plano, o Linux gera um PARTUUID para cada partição a criar e o passa ao `sgdisk --partition-guid`. Também define o nome GPT (`sgdisk -c`) igual ao label. Assim, cada partição é conhecida antes de existir, e a resolução depois do particionamento não depende da ordem de enumeração do kernel.

**Marcadores.** O Linux grava em cada partição criada (e na ESP existente, se usada) um arquivo `winplay.marker`:

```json
{ "install_id": "<uuid>", "role": "target|games|setup|esp", "partuuid": "<guid>", "criado_por_winplay": true }
```

Numa ESP existente, `criado_por_winplay` é `false`: o `uninstall` apaga o marcador mas nunca a partição. O WinPE só opera em volumes cujo marcador tenha o `install_id` da instalação atual.

## 4. Configuração (`winplay.yaml`)

Local padrão: `~/.config/winplay/winplay.yaml`. Exemplo completo em `examples/winplay.yaml`.

O YAML é a única fonte de verdade, e a GUI só lê e escreve esse arquivo. Ela regrava o arquivo inteiro, então comentários feitos à mão se perdem. Se o arquivo mudou fora da GUI desde a última gravação (hash salvo no estado), a GUI avisa antes de sobrescrever. O parser YAML é o `serde-saphyr` (o `serde_yaml` foi descontinuado em 2024): é escrito só em Rust, aponta a linha e a coluna nos erros e também serializa, o que a GUI precisa para regravar o arquivo. Campos desconhecidos são rejeitados, para que um erro de digitação não passe em silêncio.

| Campo | Tipo | Obrigatório | Descrição |
|---|---|---|---|
| `alvo.disco` | string | sim | caminho estável `/dev/disk/by-id/...`. Nomes como `/dev/nvme1n1` são rejeitados. |
| `alvo.modo` | `espaco-livre` \| `particao-existente` \| `disco-inteiro` | sim | de onde vem a partição GAMEWIN |
| `alvo.particao` | string | se `particao-existente` | `/dev/disk/by-partuuid/...` |
| `alvo.tamanho` | tamanho (`120G`) | se `espaco-livre` | |
| `alvo.esp` | `nova` \| `existente` | sim | |
| `windows.iso` | caminho | sim | ISO oficial do Windows 11 |
| `windows.edicao` | string | sim | nome exato do índice no `install.wim` (ex.: `Windows 11 Pro`) |
| `windows.idioma` / `windows.teclado` / `windows.fuso` | string | não | padrão: `pt-BR`, `pt-BR` (ABNT2), `E. South America Standard Time`. O idioma precisa existir na imagem. |
| `windows.chave` | string | não | chave do produto. Sem ela, instala sem ativar, ou ativa sozinho se a placa-mãe tiver licença digital/OEM **da mesma edição** (uma licença Home na placa não ativa uma instalação Pro). O plano avisa quando a placa tem licença OEM (tabela ACPI `MSDM`). |
| `windows.usuario` | string | sim | conta local |
| `windows.senha` | `prompt` \| `vazia` | não | padrão `prompt`. A senha nunca é salva no YAML nem no `state.json`. |
| `windows.computador` | string | não | hostname |
| `windows.rede.wifi` | objeto `{ssid, senha: prompt}` | não | perfil WLAN aplicado com `netsh` (seção 8.1) |
| `windows.drivers` | diretório | não | `.inf` carregados no WinPE com `drvload` e injetados no sistema aplicado (ex.: Intel VMD/RST, placa de rede) |
| `debloat.perfil` | `minimo` \| `gamer` \| `agressivo` | não | padrão `gamer` |
| `debloat.manter` / `debloat.remover` | lista | não | ajustes finos sobre o perfil |
| `apps` | lista de `{winget: id}` ou `{url, sha256, args}` | não | instalados no 1º logon |
| `jogos` | lista de `{nome, steam_id, processo, autostart}` | não | |
| `biblioteca.particao` | `criar` \| `/dev/disk/by-partuuid/...` | não | padrão: sem biblioteca. Referência por label foi removida (labels podem colidir). |
| `biblioteca.tamanho` | tamanho | se `criar` | |
| `sessao.retorno` | `reboot` \| `hibernate` | não | padrão `reboot` |
| `sessao.shell` | `desktop` \| `steam-bigpicture` | não | padrão `desktop` |
| `sessao.validade` | duração | não | padrão `30m`. Idade máxima do `session.json` para o launcher aceitá-lo (seção 8.3). |

Regras de validação, executadas em `winplay plan` e antes de qualquer escrita:

1. `alvo.disco` existe, é um disco inteiro (não uma partição) e não é removível nem USB (`RM=1` ou `TRAN=usb`), a menos que se passe `--allow-removable`.
2. Se `alvo.disco` tem qualquer partição montada, swap ativo, PV de LVM, contêiner LUKS, membro de RAID ou dispositivo de um btrfs montado, `disco-inteiro` é proibido, sem flag de escape. Só `espaco-livre` e `particao-existente` são aceitos.
3. Se `alvo.disco` não está vazio (tem qualquer partição com sistema de arquivos reconhecível), `disco-inteiro` exige confirmação extra listando cada partição que será perdida.
4. `windows.edicao` existe na ISO (lido com `wiminfo`), e `windows.idioma` está entre os idiomas da imagem.
5. Há espaço livre suficiente para as partições a criar. Em `espaco-livre`: GAMEWIN + WPSETUP (+ GAMES, se for criada), contíguas. Em `particao-existente`: só a WPSETUP (+ GAMES); a partição indicada precisa estar em `alvo.disco` e ter pelo menos 64 GB.
6. `alvo.esp: existente` com outro Windows na ESP é rejeitado (seção 3).
7. O firmware está em modo UEFI (`/sys/firmware/efi` existe), e a entrada de boot do Linux é a primeira da `BootOrder`.
8. O hardware atende aos requisitos do Windows 11. Se não atender, o plano é rejeitado:
   - TPM 2.0 (`/sys/class/tpm/tpm0/tpm_version_major` igual a 2);
   - CPU com `popcnt` e `sse4_2` em `/proc/cpuinfo` (sem elas, o Windows 11 24H2 nem dá boot) e presente na lista de processadores suportados publicada pela Microsoft, embutida no binário (`crates/winplay-core/data/win11-cpus.txt`) e atualizada a cada versão do winplay. No M0, essa lista é uma aproximação por geração (Intel Core de 8ª geração em diante, AMD Zen+ em diante) e precisa virar a lista exata antes da primeira versão pública;
   - firmware com suporte a Secure Boot (a variável `SecureBoot` existe em efivars). Se ele está ligado ou desligado é só informado (ver seção 14).
9. Se o Linux enxerga um controlador Intel VMD (`lspci`), o plano avisa que o WinPE não verá o NVMe sem o driver em `windows.drivers`.
10. Os ids do winget são texto livre e não são validados no Linux. Falhas viram aviso no status.

## 5. Comandos

| Comando | Faz |
|---|---|
| `winplay init` | abre o assistente da GUI (`winplay-gui --assistente`). Sem sessão gráfica, copia `examples/winplay.yaml` para o local padrão e mostra os campos a preencher. |
| `winplay plan` | valida e imprime exatamente o que será feito (partições com PARTUUID, comandos, arquivos). Nunca escreve nada. |
| `winplay install` | executa o plano. Retomável: lê o estado e o status do Windows e continua da fase onde parou. |
| `winplay status` | fase atual, mais logs e status escritos pelo Windows |
| `winplay play <jogo>` | grava a sessão, agenda o boot no Windows e reinicia ou hiberna |
| `winplay windows` | igual ao `play`, sem jogo (abre só o shell configurado) |
| `winplay sync [jogo]` | baixa ou atualiza jogos via steamcmd na biblioteca compartilhada |
| `winplay shortcuts` | (re)cria os `.desktop` dos jogos |
| `winplay doctor` | checa dependências, ordem de boot, entradas UEFI, Fast Startup, hibernação, Secure Boot, TPM, relógio, montagens e a regra polkit |
| `winplay uninstall` | remove a entrada de boot e `\EFI\Microsoft`, restaura o `\EFI\Boot\bootx64.efi` do backup (ESP existente) e, com confirmação, apaga as partições marcadas. Numa ESP existente, só apaga o que o registro do helper diz que o winplay criou; a regra 6 da seção 4 garante que `\EFI\Microsoft` não era de outro Windows. |

Flags globais: `--config`; `--dry-run`, em todos os comandos que escrevem (o `plan` já nunca escreve e não precisa dela); `--yes`, que só pula confirmações que não envolvem formatação.

### 5.1 Interface gráfica (`winplay-gui`)

Feita com GPUI. A GPUI é baixo nível (layout, texto, eventos), então os widgets de formulário vêm de uma biblioteca sobre ela (ex.: `gpui-component`) ou são escritos no próprio crate. A escolha é feita no início do M6. A versão da `gpui` (crates.io ou git do repositório do Zed) fica fixada no `Cargo.lock`, e o toolchain, no `rust-toolchain.toml`, porque a API da GPUI muda com frequência.

Telas:

| Tela | Conteúdo | Core por trás |
|---|---|---|
| Início | estado da instalação (fase atual), alertas do `doctor`, atalhos para as outras telas | `state`, `doctor` |
| Assistente | passos: disco e modo → ESP → ISO e edição → conta e rede → debloat e apps → jogos → revisão do plano → confirmação | `config`, `disk`, `plan` |
| Instalação | fases da seção 6 com progresso, log ao vivo, botão de cancelar (só nas fases do Linux) e, depois da fase 4, "Reiniciar agora" | `install` |
| Jogos | lista de jogos com botão "Jogar", estado do `sync` (baixado, desatualizado, baixando) e botão "Abrir só o Windows" | `session`, `steam` |
| Diagnóstico | saída completa do `doctor`, com botão "Corrigir" para o que o `doctor --fix` resolve | `doctor` |

Regras da GUI:

- **Mesmas garantias do CLI.** A GUI mostra o plano completo antes de qualquer escrita. A formatação exige que o usuário digite o label e o tamanho da partição num campo de texto; não basta clicar num botão "OK". A regra é imposta pelo core (seção 12, regra 1) e não pela tela, então nenhum frontend consegue pulá-la.
- **Nada bloqueia a thread de UI.** As chamadas ao core rodam no executor de background da GPUI, e o progresso chega por canal e atualiza a view.
- **Privilégios.** A GUI nunca roda como root (e o Wayland nem permite isso de forma limpa). Quando precisa do helper, chama via `pkexec`, e o agente polkit do ambiente gráfico mostra o pedido de senha. A senha é pedida uma vez por operação, não uma vez por comando (seção 11).
- **Senhas** (Windows, Wi-Fi) ficam em campos mascarados, só na memória, e são zeradas depois de renderizar o payload (crate `zeroize`). Nunca vão para o YAML, o estado ou o log.
- **Jogar.** O botão segue o mesmo fluxo da seção 9. Antes de reiniciar, a GUI mostra um diálogo de confirmação com contagem regressiva ("Reiniciando no Windows em 5 s"), e o fluxo aborta se outro aplicativo bloquear a desmontagem da GAMES.
- **Idioma.** Textos em pt-BR desde o início, mas todos passam por uma camada de tradução (ex.: `fluent`) para que outro idioma possa entrar depois sem mexer nas views.
- **Requisitos.** A GPUI usa Vulkan no Linux e suporta Wayland e X11. O `doctor` checa o suporte a Vulkan; sem ele, a GUI não abre e o CLI continua funcionando.

## 6. Fluxo de instalação

Estado em `~/.local/state/winplay/state.json`:

```json
{ "install_id": "uuid", "fase": "armado", "atualizado_em": "...", "disco": {"by_id": "...", "modelo": "...", "serial": "..."}, "particoes": {...} }
```

O helper mantém uma cópia própria, de root, em `/var/lib/winplay/<install_id>.json` (seção 11).

**Exclusão mútua.** Só um `install`, `uninstall`, `play` ou `sync` roda por vez. Antes de qualquer escrita, o core pega um `flock` exclusivo em `~/.local/state/winplay/lock`, e a GUI e o CLI usam o mesmo lock. Se ele estiver ocupado, o comando informa quem o detém (PID e comando) e sai sem escrever nada. O helper pega um lock próprio em `/var/lib/winplay/lock`, porque não confia no do usuário.

As fases vêm em ordem. Cada uma é idempotente e verificável.

| # | Fase | Onde | Ação | Concluída quando |
|---|---|---|---|---|
| 1 | validado | Linux | validação da seção 4 | sem erros |
| 2 | particionado | Linux | `sgdisk` cria as partições com PARTUUIDs pré-definidos, `partx --add` + `udevadm settle`, `mkfs.ntfs -Q -L` / `mkfs.fat -F32 -n`, grava os marcadores | marcadores legíveis pelo PARTUUID esperado |
| 3 | preparado | Linux | extrai da ISO o necessário para a WPSETUP, exporta e divide o `install.wim` (seção 7.1), modifica o `boot.wim` (seção 7.2), renderiza o payload | checksums batem |
| 4 | armado | Linux | salva a `BootOrder` atual no estado e, com ESP existente, faz o backup do `\EFI\Boot\bootx64.efi` (seção 3); cria a entrada UEFI para `WPSETUP\EFI\BOOT\BOOTX64.EFI` com `efibootmgr --create-only` e define `--bootnext` | `efibootmgr -v` mostra o `BootNext` e a `BootOrder` intacta; hash do backup conferido |
| 5 | aplicado | WinPE | `deploy.cmd` (seção 7.3) | `WPSETUP\winplay\status.json` com `fase: aplicado` |
| 6 | configurado | Windows | specialize + oobeSystem pelo `unattend.xml` | 1º logon acontece |
| 7 | provisionado | Windows | `provision.ps1` (seção 8) | `status.json` com `fase: provisionado` e a lista de falhas |
| 8 | finalizado | Linux | lê o status, copia os logs para `~/.local/state/winplay/logs/`, remove a entrada UEFI e a WPSETUP, apaga `GAMES\winplay\image\` (se usada; seção 7.1), restaura o `\EFI\Boot\bootx64.efi` (ESP existente), confere a `BootOrder` e cria os atalhos | `winplay status` verde |

Detalhes da fase 2: o kernel não relê a tabela de partições de um disco em uso (`BLKRRPART` falha), então as partições novas são registradas com `partx --add`, que usa `BLKPG`. Depois, cada uma é resolvida pelo PARTUUID gerado no plano, nunca pelo número.

Detalhes da fase 3: a ISO é lida sem root com o `7z`, que entende UDF, porque o `install.wim` costuma passar de 4 GB e só existe na parte UDF da ISO. O `udisksctl loop-setup` foi descartado: fora de uma sessão gráfica com agente polkit (SSH, serviço), ele pede autorização e falha. No `plan`, o cabeçalho e o XML de metadados do WIM são lidos direto do fluxo do `7z e -so`, sem gravar nada. Na fase 3, o `7z x` extrai para o cache (`~/.cache/winplay/<install_id>`) só `efi/`, `boot/`, `sources/boot.wim` e a imagem; o cache, que também tem o payload com a senha, é apagado no fim. A WPSETUP é montada pelo helper, com o usuário como dono. Medido com uma ISO real (build 26300, pt-BR): cerca de 10 minutos, quase todos no export, e 7,6 GiB na WPSETUP.

Detalhes da fase 4: o `efibootmgr --create` sem `--create-only` coloca a nova entrada **no início** da `BootOrder`. Isso faria o PC voltar para o WinPE em todo boot, então o uso de `--create-only` é obrigatório e coberto por teste.

Depois da fase 4, o usuário só precisa reiniciar (ou o `install` reinicia, com `--reboot`). As fases 5 a 7 rodam sem interação. No fim, a ordem de boot é restaurada para o Linux ficar em primeiro e o PC reinicia (seção 7.3). Na próxima execução, `winplay install` detecta `provisionado` e roda o finalize.

Se algo falhar no Windows, os scripts gravam `fase: erro` com a mensagem e o log em `WPSETUP\winplay\logs\`, restauram a ordem de boot e reiniciam para o Linux. Lá, `winplay status` mostra o problema.

**Retomada.** Se o Linux subir no meio das fases 5 a 7 sem `erro` no status (firmware ignorou o `BootNext`, usuário escolheu o Linux no menu etc.), o `winplay install` informa a última fase registrada e oferece reagendar o Windows (`--bootnext` na entrada certa) em vez de recomeçar.

## 7. Payload do WinPE

### 7.1 Imagem de instalação

O `install.wim` costuma passar de 4 GB, o limite de arquivo do FAT32. Opções, em ordem de preferência:

1. `wimlib-imagex export install.wim <indice> install-1.wim`, que mantém só a edição escolhida, seguido de `wimlib-imagex split install-1.wim install.swm 3800`. É aplicado com:
   `dism /Apply-Image /ImageFile:<setup>:\sources\install.swm /SWMFile:<setup>:\sources\install*.swm /Index:1 /ApplyDir:W:\`
2. Se existir a GAMES, copiar o `.wim` exportado inteiro para `GAMES\winplay\image\` e aplicar de lá, sem split. O finalize apaga essa pasta.

Se a ISO trouxer `install.esd`, ele é convertido com `wimlib-imagex export install.esd <indice> install-1.wim --compress=LZX`. A conversão é lenta (a ESD usa compressão sólida LZMS), e o plano avisa disso.

Alternativa a avaliar no M1: o wimlib aplica uma imagem direto num volume NTFS a partir do Linux (modo NTFS-3G: `wimlib-imagex apply install.wim <idx> /dev/...`). Isso dispensaria o split e encolheria a WPSETUP. Mesmo assim, o WinPE continuaria necessário para o `bcdboot`, os drivers e a edição offline do registro, então a ideia só entra se o ganho compensar uma segunda forma de aplicar a imagem.

### 7.2 WinPE customizado

O `boot.wim` da ISO tem dois índices: 1 (WinPE puro) e 2 (Setup). O winplay usa o índice 1, sem passar pelo Windows Setup:

- `wimlib-imagex update boot.wim 1` (comandos pelo stdin) adiciona `\Windows\System32\startnet.cmd` e `\winplay\*`. O `startnet.cmd` chama `wpeinit` e depois `X:\winplay\deploy.cmd`.
- O que vai em `\winplay\`: `deploy.cmd`, `provision.ps1`, `launcher.ps1`, `update-guard.ps1`, as listas de debloat, `install_id.txt`, `tem_games.txt`, `winplay.json`, `unattend.xml`, `secret\` (`autologon.secret`, `wifi.xml`) e `drivers\`. Os `.ps1` vão byte a byte, com BOM UTF-8 (sem ele, o PowerShell 5.1 lê os acentos como ANSI) e CRLF.
- `wimlib-imagex info boot.wim 1 --boot` marca o índice 1 como bootável.
- Os drivers de `windows.drivers` vão para `\winplay\drivers\`. O `deploy.cmd` os carrega no próprio WinPE com `drvload` antes de procurar volumes (sem o driver de VMD/RST, o WinPE nem enxerga o NVMe). Depois, os injeta no sistema aplicado.

O WinPE do índice 1 inclui `dism`, `bcdboot`, `bcdedit`, `mountvol`, `reg` e `diskpart`, mas não PowerShell nem WMI.

Motivo para dispensar o Setup: ele identifica discos por número (DiskID), e essa numeração não corresponde à do Linux. Errar o número apaga o disco errado. Aplicando a imagem manualmente, o WinPE só escreve num volume que já existe e tem o marcador certo. Nada é particionado ou formatado no lado Windows.

### 7.3 `deploy.cmd`

É cmd puro, sem PowerShell. Regra: o script **nunca interpreta a saída localizada de ferramentas** (`diskpart`, `bcdedit /enum`), porque o WinPE vem no idioma da ISO e o texto muda. Ele só usa códigos de saída, existência de arquivos e o conteúdo do próprio marcador. O WinPE do `boot.wim` também não tem `findstr.exe` nem `where.exe` (só `find.exe`): a checagem do marcador lê o JSON para uma variável e testa "contém" por substituição de texto do próprio cmd. Isso foi visto no teste em VM (`test/vm/run.sh`), em que o `deploy.cmd` morria em silêncio no primeiro pipe para o `findstr`.

Passos:

1. `wpeinit` já rodou. Carrega os drivers: `for %%i in (X:\winplay\drivers\*.inf) do drvload "%%i"`.
2. **Enumera os volumes de forma independente de idioma.** `mountvol` sem argumentos lista todos os volumes como `\\?\Volume{GUID}\`, inclusive os que não têm letra (ESP, por exemplo). O script percorre essas linhas com `for /f`. O WinPE já dá letra aos volumes FAT e NTFS ao subir, e o Windows só permite uma letra por volume: para esses, o script acha a letra existente com `mountvol <letra>:\ /L`, que imprime só o nome do volume. Os volumes sem letra (a ESP, por exemplo) são montados temporariamente com `mountvol <letra-livre>: \\?\Volume{...}\` e desmontados depois se não forem nossos. O script procura `winplay.marker` com o `install_id` esperado, lido de `install_id.txt`.
3. Precisa achar exatamente um `target`, um `setup`, um `esp` e, se configurado, um `games`. Qualquer divergência (zero ou mais de um de algum papel) faz o script abortar: grava o erro e reinicia.
4. Confere que o volume `target` está vazio, ignorando só o `winplay.marker` e as pastas que o próprio Windows cria ao montar um NTFS (`System Volume Information`, `$RECYCLE.BIN`). Qualquer outro conteúdo aborta.
5. Aplica a imagem: `dism /Apply-Image ... /ApplyDir:W:\`, com `/ScratchDir:W:\$winplay-scratch` (o scratch padrão do WinPE é pequeno). Apaga o scratch no fim.
6. Se houver drivers: `dism /Image:W:\ /Add-Driver /Driver:X:\winplay\drivers /Recurse`.
7. **Edição offline do registro**, garantida antes do primeiro boot. O script carrega o hive com `reg load HKLM\WPSYS W:\Windows\System32\config\SYSTEM`. Num hive offline não existe `CurrentControlSet`: essa chave é um link que o Windows só cria ao dar boot. Uma imagem recém-aplicada tem só o `ControlSet001`, e o script confere isso pelo código de saída de `reg query HKLM\WPSYS\ControlSet001\Control` (aborta se falhar). Valores, todos `REG_DWORD`:
   - `HKLM\WPSYS\ControlSet001\Control\BitLocker\PreventDeviceEncryption = 1`;
   - `HKLM\WPSYS\ControlSet001\Control\TimeZoneInformation\RealTimeIsUniversal = 1` (relógio da placa em UTC, como no Linux; ver seção 8.3);
   - `reg unload HKLM\WPSYS`.
8. Copia o `unattend.xml` para `W:\Windows\Panther\unattend.xml` e o `provision.ps1`, o `launcher.ps1`, o `update-guard.ps1` e o `winplay.json` para `W:\winplay\`. Os arquivos com segredo (`autologon.secret` e, se houver Wi-Fi, `wifi.xml`; seção 8.1) vão para `W:\winplay\secret\`, sem herança de permissões e com acesso só para SYSTEM e Administradores: `icacls W:\winplay\secret /inheritance:r /grant:r *S-1-5-18:(OI)(CI)F *S-1-5-32-544:(OI)(CI)F`. O script usa os SIDs porque os nomes dos grupos mudam com o idioma.
9. Roda `bcdboot W:\Windows /s <letra-da-esp> /f UEFI` **sem `/addlast`**. Com isso, durante a instalação, o Windows Boot Manager fica em primeiro na ordem de boot (ver a regra abaixo). O `bcdboot` também grava `\EFI\Boot\bootx64.efi` na ESP; com ESP existente, o Linux já guardou o original na fase 4 e o restaura no finalize.
10. Grava `status.json` (`fase: aplicado`) na WPSETUP e roda `wpeutil reboot`.

**Regra da ordem de boot durante a instalação.** A 0.1 deixava o Linux em primeiro e reagendava o Windows com `bcdedit /set {fwbootmgr} bootsequence {bootmgr}` antes de cada reinício intermediário. Isso falha em qualquer reinício que o winplay não controla: o que o próprio Windows faz entre specialize e OOBE, uma atualização na OOBE, um driver que pede reinício. Em todos esses casos a instalação para no Linux no meio do caminho. A 0.2 inverte a lógica:

- Durante as fases 5 a 7, o Windows fica em primeiro. Qualquer número de reinícios cai no Windows.
- O último passo do `provision.ps1`, e também o tratador de erro de todos os scripts, devolve a ordem: `bcdedit /set {fwbootmgr} displayorder {bootmgr} /addlast`. Só então o PC reinicia e volta ao Linux.
- Rede de segurança no Linux: se o PC ficar preso no Windows (script travado), o usuário escolhe o Linux no menu de boot do firmware, e o `winplay install`/`doctor` corrige a ordem com `efibootmgr --bootorder` a partir do valor salvo no `state.json` na fase 4.
- **(a validar no M1)** Se o `{bootmgr}` do `bcdedit` resolve para a entrada de firmware criada pelo `bcdboot`. Fallback: o Linux identifica a entrada pelo PARTUUID da ESP + caminho `\EFI\Microsoft\Boot\bootmgfw.efi` e ajusta a ordem no finalize.

Com `alvo.esp: existente` (mesmo disco do Linux), essa troca temporária de ordem e a troca temporária do `\EFI\Boot\bootx64.efi` (seção 3) são as únicas alterações no boot do Linux. O plano mostra as duas de forma explícita.

## 8. Configuração e provisionamento no Windows

### 8.1 `unattend.xml`

Gerado a partir de um template. Passes usados:

- **specialize**: hostname, fuso. O perfil Wi-Fi é aplicado com `netsh wlan add profile filename=C:\winplay\secret\wifi.xml user=all` num `RunSynchronous` (o unattend não tem configuração nativa para perfil WLAN). O arquivo **não** é apagado aqui: se o driver Wi-Fi ou o serviço WLAN ainda não estiverem prontos, o `provision.ps1` repete o comando com o mesmo arquivo e só o apaga depois de confirmar a rede (seção 8.2, passo 3).
- **oobeSystem**: idioma, teclado, pular as telas da OOBE (`HideOnlineAccountScreens`, `HideWirelessSetupInOOBE`, `ProtectYourPC = 3`, `HideEULAPage`), criar a conta local por `UserAccounts/LocalAccounts` (caminho oficial que dispensa conta Microsoft; não depende de truques como `BypassNRO`, que a Microsoft vem removendo), `AutoLogon` com `LogonCount = 1` e `FirstLogonCommands` chamando `powershell -ExecutionPolicy Bypass -File C:\winplay\provision.ps1`.

`PreventDeviceEncryption` e `RealTimeIsUniversal` saíram do specialize e foram para a edição offline do registro (seção 7.3, passo 7), que garante que valham antes do primeiro boot.

**Senha.** Ela entra no XML só porque a OOBE exige, e no unattend aparece apenas ofuscada (Base64), o que não é proteção. O `provision.ps1` também precisa dela para o autologon permanente, mas **não pode lê-la do unattend**: depois de aplicar as configurações, o Windows troca as senhas da cópia em `Panther\unattend.xml` por `*SENSITIVE*DATA*DELETED*`. Por isso:

- a senha também vai num arquivo próprio, `C:\winplay\secret\autologon.secret`, protegido por ACL (seção 7.3, passo 8). O `provision.ps1` lê esse arquivo no início, grava o segredo LSA (seção 8.2, passo 2) e apaga o arquivo na mesma etapa;
- ao terminar, o `provision.ps1` apaga `C:\Windows\Panther\unattend.xml`, as cópias que o Windows deixa (`C:\Windows\Panther\unattend*.xml`, `C:\Windows\Panther\UnattendGC\`, `C:\Windows\System32\Sysprep\unattend.xml`, se existirem) e a pasta `C:\winplay\secret\`;
- nenhum log do winplay registra o conteúdo do unattend nem dos arquivos de segredo;
- a WPSETUP, que tem o payload com a senha, é apagada no finalize. Até lá, o `winplay status` avisa que ela guarda uma credencial.

Visto no teste em VM (Windows 11 pt-BR, build 26300): depois da limpeza não sobra nenhum `unattend*.xml` no Panther. A pasta `Panther\UnattendGC` só tem logs do Setup ("Decoded password", "Password set for ..."), sem a senha, e é protegida pelo sistema; por isso ela não entra na limpeza. O grupo `Administrators` do `LocalAccount` funciona mesmo no Windows traduzido, onde o grupo se chama "Administradores".

### 8.2 `provision.ps1`

Roda como o usuário criado, elevado (`FirstLogonCommands` roda com o token completo). Cada etapa registra sucesso ou falha no `status.json`. Uma falha numa etapa não interrompe as outras, exceto a de rede.

**Retomável.** Se uma etapa pedir reinício (VC++, drivers, recurso do Windows), o script grava o progresso em `C:\winplay\provision-state.json`, garante que o autologon está ativo (passo 2) e registra a tarefa `winplay-provision-resume` no logon para continuar dali. A ordem de boot já aponta para o Windows (seção 7.3), então o reinício não precisa de nada além disso.

1. Ajustes do PowerShell 5.1: `$ProgressPreference = 'SilentlyContinue'` (o `Invoke-WebRequest` fica muito lento com a barra de progresso) e TLS 1.2+.
2. Login automático permanente, configurado já no início para cobrir reinícios intermediários. A senha vem de `C:\winplay\secret\autologon.secret` (seção 8.1) e é guardada como segredo LSA (`DefaultPassword`) via `LsaStorePrivateData` (P/Invoke a partir do PowerShell), sem baixar o Sysinternals Autologon. Em `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon`, o script define `AutoAdminLogon = 1` e `DefaultUserName` e **apaga `AutoLogonCount`**, que o `LogonCount = 1` do unattend deixou ali. Sem isso, o Windows desliga o autologon e apaga o `DefaultPassword` quando a contagem zera. Com `windows.senha: vazia`, basta o registro. Trade-off documentado: num PC dedicado a jogos, o autologon permanente é o objetivo, mas quem tiver acesso físico entra no Windows.
3. Espera a rede (até 5 min). Se o Wi-Fi do specialize falhou, reaplica o perfil com o mesmo `wifi.xml`. Com a rede confirmada, apaga o `wifi.xml`.
4. Debloat conforme o perfil (cada chave de política que o Windows bloquear vira aviso, sem derrubar a etapa: no 24H2, o driver UCPD protege chaves como `TaskbarDa` contra o PowerShell; os Widgets saem pela política `AllowNewsAndInterests`): `Remove-AppxProvisionedPackage` / `Remove-AppxPackage` para a lista, OneDrive, Copilot, Widgets, sugestões, telemetria via política. Nunca remove (lista branca explícita em `templates/windows/debloat-keep.txt`, com teste): `Microsoft.DesktopAppInstaller` (winget), Defender, Windows Update, VC++ runtimes, .NET, Xbox Identity/Gaming Services (exigidos por alguns jogos e anti-cheats), serviços de que o BattlEye depende.
5. Garante o winget: `Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.DesktopAppInstaller_8wekyb3d8bbwe`, depois `winget source update --name winget`. Tenta de novo com backoff (até 10 min).
6. Instala os apps com `winget install --id <id> -e --source winget --silent --accept-package-agreements --accept-source-agreements`. Fixar `--source winget` evita prompts e falhas da fonte `msstore`. Os itens com `url` são baixados, conferidos por SHA-256 e executados com `args`. Os códigos de saída de "reinício necessário" (`3010`, `1641`) acionam a retomada.
7. Energia e boot: `powercfg /h off` (desliga a hibernação e o Fast Startup; obrigatório para o NTFS ficar limpo para o Linux) e o plano de alto desempenho.
8. Biblioteca Steam: atribui a letra fixa `G:` à GAMES, identificando a partição pelo marcador (`Get-Partition | Set-Partition -NewDriveLetter G`; se `G:` estiver ocupada, a outra partição perde a letra). O registro de `G:\SteamLibrary` na Steam fica para o M4 (seção 10).
9. Registra a tarefa agendada `winplay-launcher`: no logon do usuário, **sem elevação** (`RunLevel Limited`), chamando o `launcher.ps1`. Rodar o launcher elevado faria a Steam e os jogos herdarem o token de admin, o que a Steam não recomenda e não traz nenhum ganho, já que ler `G:` e chamar `shutdown` não exigem admin.
10. Registra a tarefa `winplay-update-guard` (`update-guard.ps1`), que roda como SYSTEM em todo boot e a cada 15 min. Se houver reinício pendente de atualização (existência das chaves `RebootRequired` do Windows Update ou `RebootPending` do Component Based Servicing, sem ler texto), ela roda `bcdedit /set {fwbootmgr} bootsequence {bootmgr}`, o equivalente a um `BootNext`, e grava `C:\winplay\update-reboot`, com permissão de escrita para o usuário, para que o launcher, que roda sem elevação, possa apagá-lo. Assim, o próximo reinício volta ao Windows e a atualização termina, em vez de parar no Linux no meio. A volta ao Linux depois disso está na seção 8.3. **(a validar no M3)**
11. Se `sessao.shell: steam-bigpicture`, troca o shell do usuário para a Steam em modo Big Picture.
12. Apaga o unattend, as cópias e `C:\winplay\secret\` (seção 8.1) e remove a tarefa de retomada.
13. Grava `fase: provisionado`, devolve a ordem de boot (`bcdedit /set {fwbootmgr} displayorder {bootmgr} /addlast`) e reinicia.

### 8.3 `launcher.ps1`

Roda a cada logon:

1. Lê o `session.json` na pasta do canal, indicada pelo campo `canal` do `C:\winplay\winplay.json` (seção 2). Formato: `{"jogo": "pubg", "steam_id": 578080, "processo": "TslGame", "criado_em": "2026-11-23T20:00:00Z"}`, sempre em UTC. Se o arquivo não existir ou for mais velho que `sessao.validade` (padrão 30 min), não faz nada: é uma sessão manual.
   - A comparação depende do relógio. Linux e Windows precisam concordar que o RTC está em UTC (`RealTimeIsUniversal`, seção 7.3). Sem isso, no Brasil, o Windows sobe 3 h adiantado ou atrasado até o NTP sincronizar, e toda sessão seria descartada. O `doctor` checa `timedatectl` (RTC em UTC no Linux).
   - A validade padrão subiu de 10 para 30 min porque atualizações pendentes do Windows rodam antes do logon e podem levar mais de 10 min.
2. Apaga o arquivo de sessão, o que evita loop se o PC reiniciar sozinho.
3. `Start-Process steam://rungameid/<steam_id>`.
4. Espera o processo aparecer (timeout de 10 min, que cobre update e BattlEye) e então roda `Wait-Process`.
5. Espera 10 s (às vezes o jogo relança no lobby) e confere de novo.
6. Mostra um aviso "Voltando ao Linux em 30 s" com botão de cancelar e, no fim da contagem, roda `shutdown /r /t 0`. Assim, quem quiser ficar no Windows não precisa correr. A contagem é do próprio aviso: com `shutdown /r /t 30`, o Windows mostra o aviso dele por cima e esconde o botão de cancelar (visto no teste em VM). Se o aviso não puder ser mostrado, o launcher cai no `shutdown /r /t 30`. Antes do `shutdown`, grava `C:\winplay\return-pending`; o cancelamento apaga o arquivo.

**Volta depois de atualização (a validar no M3).** No início de todo logon, antes do passo 1, o launcher olha dois arquivos. Se `return-pending` e `update-reboot` existirem, este boot veio de um reinício de atualização agendado pela `winplay-update-guard` (seção 8.2, passo 10), e não de uma sessão nova: o launcher apaga os dois e vai direto ao passo 6. Se só um deles existir, ele é apagado e o fluxo segue normalmente.

## 9. Sessão de jogo (`winplay play`)

1. Valida que o Windows está finalizado e que a entrada UEFI do Windows existe. A entrada é identificada pelo PARTUUID da ESP + caminho `\EFI\Microsoft\Boot\bootmgfw.efi`, nunca pelo nome "Windows Boot Manager", que pode se repetir se houver outro Windows.
2. Escreve `session.json` na pasta do canal (`winplay/` da GAMES ou, sem GAMES, `winplay/` da GAMEWIN; seção 2): monta, escreve, `sync` e desmonta. Quem faz isso é a operação `write-session` do `winplay-helper-session`, sem senha: montar uma partição interna pelo udisks pede senha de administrador por padrão. A operação só aceita um `session.json` validado (nome do jogo, `steam_id`, processo e data) e não monta nada para o usuário. Se o NTFS estiver sujo (Windows caiu ou hibernou), o `ntfs3` recusa montar em leitura e escrita. O `play` então para e manda rodar o `doctor`, sem forçar `ntfsfix`.
3. Desmonta toda partição NTFS do Windows/GAMES. Falha se alguma estiver em uso, mostrando quem usa.
4. `efibootmgr --bootnext <entrada do Windows>`, via `winplay-helper-session`, que só aceita a entrada registrada do Windows (seção 11).
5. `systemctl reboot` ou, se `sessao.retorno: hibernate`, `systemctl hibernate`.

Para `hibernate`, o `doctor` checa:

- `disk` presente em `/sys/power/state`. Kernels em modo lockdown (comum com Secure Boot ativo) desabilitam a hibernação;
- swap >= RAM e `resume=` configurado;
- nenhum NTFS compartilhado montado;
- **ESP compartilhada não montada**: com `alvo.esp: existente`, o Windows pode escrever na ESP enquanto o Linux está hibernado com ela montada (`/boot` ou `/efi`), e ao retomar o cache de FAT do Linux estaria desatualizado, corrompendo a ESP. Exige `esp: nova` ou ESP com automount (`x-systemd.automount,x-systemd.idle-timeout`) desmontada no momento;
- hibernação do Windows desligada.

Se algo falhar, o `play` cai para `reboot` e avisa.

O `winplay shortcuts` gera um `.desktop` por jogo em `~/.local/share/applications/` com `Exec=winplay play <nome>`.

## 10. Jogos e biblioteca compartilhada (`winplay sync`)

- O nome da pasta do jogo (`installdir`) vem de `steamcmd +app_info_print <id>`, e não é inventado (para o PUBG, `PUBG`).
- Download: `steamcmd +@sSteamCmdForcePlatformType windows +force_install_dir <GAMES>/SteamLibrary/steamapps/common/<installdir> +login <user> +app_update <id> validate +quit`. O `force_install_dir` tem que vir antes do `+login`.
- O steamcmd grava o manifesto em `<force_install_dir>/steamapps/appmanifest_<id>.acf`, ou seja, dentro da pasta do jogo. O `sync` move esse arquivo para `SteamLibrary/steamapps/` e ajusta `installdir` para o formato que a Steam do Windows espera **(a validar no M4: se só isso basta para a Steam reconhecer o jogo sem baixar de novo)**.
- Login: o usuário faz uma vez, interativamente (`winplay sync --login`), para resolver o Steam Guard. O steamcmd guarda o token.
- No Windows, a biblioteca `G:\SteamLibrary` precisa estar registrada em `libraryfolders.vdf` da Steam e ter `steamapps\libraryfolder.vdf` próprio. O `sync` pode gerar o segundo arquivo pelo Linux; o primeiro é ajustado pelo `launcher.ps1` com a Steam fechada **(a validar no M4)**.
- No Linux, a GAMES é montada com o driver `ntfs3` do kernel, como usuário (`uid`/`gid` do usuário), e desmontada antes de qualquer `play`. Se possível, a montagem é feita via udisks, sem helper.

## 11. Privilégios

- O `winplay` e o `winplay-gui` rodam como usuário comum. Os dois se recusam a iniciar como root.
- O `winplay-helper` é um binário Rust separado e pequeno (sem GPUI, sem `winplay-core` e com o mínimo de dependências, para facilitar a auditoria), instalado como root em `/usr/lib/winplay/winplay-helper` (nunca em `~/.cargo/bin` ou em outro caminho gravável pelo usuário). Tem subcomandos fechados:

  | Subcomando | Usado em | Faz |
  |---|---|---|
  | `partition` | fase 2 | recebe o plano confirmado, relê a tabela de partições e as assinaturas (`wipefs -n`) direto do dispositivo e confere com o plano (seção 12, regras 3 e 5), roda `sgdisk`, `partx --add` e `mkfs`, grava os marcadores e o registro em `/var/lib/winplay`. Tudo numa chamada só. O `plan` roda sem root e usa só o `lsblk -J`, que lê do udev; a conferência definitiva é esta. |
  | `mount` / `umount` | fases 3 e 8, `uninstall` | monta e desmonta partições registradas e a ESP |
  | `esp-backup` / `esp-restore` | fases 4 e 8, `uninstall` | backup e restauração do `\EFI\Boot\bootx64.efi` da ESP existente |
  | `efi-entry` / `remove-entry` / `bootnext` / `bootorder` | fases 4 e 8, `doctor --fix` | entradas UEFI, `BootNext` e restauração da `BootOrder` salva |
  | `delete-partition` | fase 8 (WPSETUP), `uninstall` | apaga uma partição registrada com `sgdisk -d` + `partx -d` |
  | `remove-esp-dir` | `uninstall` | apaga `\EFI\Microsoft` e o marcador, se o registro diz que foi o winplay que os criou |
  | `install-polkit-rule` | `doctor --fix` | grava a regra polkit do `winplay-helper-session` para o usuário atual |
  | `write-session` | `play` (helper de sessão) | grava o `session.json` validado no canal e desmonta |
  | `forget` | `uninstall` | apaga o registro, depois que todas as partições foram removidas |

  A `partition` também marca e registra uma biblioteca existente (`biblioteca.particao` por PARTUUID), com `criado_por_winplay: false`; o `uninstall` nunca a apaga. Se ela estiver noutro disco, o registro guarda o modelo e o serial desse disco. A `remove-entry` do `uninstall` também apaga a entrada do Windows desta instalação.
- **O helper não confia em arquivos graváveis pelo usuário.** O `state.json` em `~/.local/state` pode ser editado por qualquer processo do usuário. Por isso, ao particionar, o helper grava o próprio registro da instalação em `/var/lib/winplay/<install_id>.json` (root, 0600): disco by-id, modelo, serial e PARTUUIDs criados. Todo subcomando revalida os argumentos contra esse registro **e** contra o marcador na partição. Um marcador sozinho não basta, porque qualquer pendrive que o usuário monta poderia ter um forjado.
- O `install` e o `uninstall` chamam o helper via `pkexec`. A ação polkit `org.winplay.helper` usa `auth_admin_keep`: a senha é pedida uma vez e vale por alguns minutos (5 min, no padrão do polkit) para as chamadas seguintes do mesmo processo. O `partition` faz a fase 2 inteira numa chamada, para que a formatação nunca dependa dessa janela. Se ela expirar numa fase longa (o export do wimlib, por exemplo), a senha é pedida de novo.
- O `play` precisa funcionar sem senha. Para isso, o `winplay doctor --fix` instala uma regra polkit que libera só `bootnext`, `umount` e `write-session` de partições registradas, e só para o usuário atual, numa sessão local ativa. Como regras polkit sobre o `pkexec` só enxergam o programa e a linha de comando, os subcomandos sem senha (`bootnext` para o Windows, `umount` e `write-session`) ficam num binário separado, `/usr/lib/winplay/winplay-helper-session`, com ação polkit própria (`org.winplay.session`). Isso evita casar a regra por texto da linha de comando. O `bootnext` do `winplay-helper-session` não recebe número de entrada: ele procura no registro do helper a entrada do Windows (PARTUUID da ESP + caminho) e só agenda essa.
- A 0.1 citava "sudoers" no `doctor`. O mecanismo é **só polkit**, e o `doctor` checa a regra polkit.
- `systemctl reboot`/`hibernate` não precisam do helper numa sessão local ativa.

## 12. Regras de segurança de disco

Invioláveis. Cada uma tem teste.

As regras são impostas no `winplay-core` com tipos, não em cada frontend. A função que executa o plano só aceita um `ConfirmedPlan`, e esse tipo só pode ser construído por `plan::confirm(plano, Confirmation { label, size, accept_data_loss })`, que recusa plano com erro, confere o label e o tamanho digitados contra o plano e, quando o plano apaga dados (`disco-inteiro`, `--wipe`), exige o aceite da perda. Toda execução de comando externo passa por uma trait `Executor`; o `--dry-run` usa uma implementação que só registra os comandos, e os testes usam o mesmo registro.

1. Nenhum comando destrutivo sem que o plano tenha sido exibido na mesma execução (no terminal ou na tela de revisão da GUI) e o usuário digite o label e o tamanho da partição a formatar.
2. Discos referenciados só por `/dev/disk/by-id` ou `by-partuuid`, resolvidos imediatamente antes do uso e conferidos contra o modelo e o serial salvos no plano.
3. Imediatamente antes do `sgdisk`, a tabela de partições atual é comparada com a do plano (GUID do disco + lista de partições). Se mudou, o processo aborta.
4. `disco-inteiro` é proibido em disco com qualquer partição montada, swap ativo, PV, LUKS ou membro de RAID.
5. `particao-existente` só formata se a partição estiver vazia (sem assinatura de sistema de arquivos, segundo o `wipefs -n`) ou se o usuário passar `--wipe` e confirmar.
6. O lado Windows nunca particiona nem formata. Só aplica imagem em volume com o marcador certo e vazio.
7. O `uninstall` só apaga partições cujo marcador **e** registro do helper tenham o `install_id`, e nunca a ESP existente. Dentro dela, só apaga o que o registro diz que o winplay criou.
8. `--dry-run` existe em tudo que escreve e é coberto por testes que garantem zero chamadas ao helper.
9. A entrada UEFI criada pelo Linux usa `--create-only`. Um teste garante que a `BootOrder` não muda na fase 4.
10. Numa ESP existente, o winplay só altera `\EFI\Microsoft\`, `winplay.marker` e `\EFI\Boot\bootx64.efi`. Este último só depois de um backup com hash, restaurado no finalize e no `uninstall`. Um teste compara a ESP antes da instalação e depois do `uninstall`.

## 13. Testes

- **Unitários** (`cargo test`): validação de config, resolução de tamanhos, planner (dado um `lsblk -J` fixo, gera o plano esperado), renderização de templates com snapshots (`insta`, em `testdata/golden/`), limite de 11 caracteres nos labels FAT, lista branca do debloat. Os testes do planner e da segurança de disco rodam com o `Executor` de registro e conferem a lista exata de comandos.
- **GUI**: testes de view com o `TestAppContext` da GPUI (`#[gpui::test]`), cobrindo o fluxo do assistente e, principalmente, que a confirmação de formatação não avança sem o label e o tamanho corretos.
- **Qualidade**: `cargo clippy -D warnings`, `cargo fmt --check` e `cargo deny` (licenças e avisos de segurança das dependências) no CI.
- **Integração** (root, CI): discos em arquivo esparso com `losetup`. O teste particiona, formata, grava os marcadores, roda o `uninstall` e confere que nada fora das partições marcadas mudou (hash do disco antes e depois, nas regiões não tocadas). Inclui casos negativos: marcador forjado sem registro do helper, `state.json` adulterado, tabela de partições alterada entre o plano e a execução. Também cobre o backup e a restauração do `\EFI\Boot\bootx64.efi` numa ESP existente e dois `install` concorrentes (o segundo tem que sair sem escrever nada).
- **E2E em VM**: `test/vm/run.sh` sobe QEMU/KVM com OVMF (com e sem Secure Boot), swtpm (TPM 2.0 para o Windows 11) e dois discos virtuais, um com Linux e outro vazio. Roda o `winplay install` dentro do Linux convidado e espera `finalizado`. Cenários: ESP nova, ESP existente, duas ESPs. A ISO do Windows é fornecida pelo desenvolvedor (`WINPLAY_TEST_ISO`) e nunca é commitada. O jogo não roda na VM por causa do anti-cheat. O objetivo é validar a instalação, o provisionamento e a ida e volta de boot.
- **Lint dos scripts Windows**: PSScriptAnalyzer via `pwsh` no Linux.

## 14. Riscos e pontos a validar

| Item | Risco | Como validar ou mitigar | Marco |
|---|---|---|---|
| Achar a ESP certa no WinPE | montar a ESP errada | enumeração via `mountvol` + marcador `esp` (seção 7.3). `mountvol S: /S` não é usado. VM com duas ESPs. | M1 |
| `{bootmgr}` no `bcdedit` do WinPE | ajustar a entrada de firmware errada | VM; fallback pelo PARTUUID no Linux (seção 7.3) | M1 |
| PC preso no Windows durante a instalação | script trava com o Windows em primeiro | tratador de erro devolve a ordem; `doctor` corrige pelo Linux | M1 |
| WinPE não enxerga o NVMe (Intel VMD/RST) | deploy aborta sem achar volumes | detectar VMD no plano; `drvload` de `windows.drivers` | M1 |
| Secure Boot exigido por anti-cheat | vários anti-cheats já exigem Secure Boot (ex.: Vanguard, Javelin); se o Linux não for assinado, ligar o Secure Boot impede o boot do Linux | `doctor` informa o estado e orienta (shim/`sbctl`); documentação dedicada | M1 (doc), M5 |
| Bootmgr da ISO e revogações do Secure Boot | ISO antiga com bootmgr assinado pela "Windows Production PCA 2011" não dá boot em máquina com a revogação aplicada (mitigações do BlackLotus) | usar ISO recente; o `plan` informa o certificado do `bootx64.efi` | M1 |
| `bcdboot` sobrescreve o fallback da ESP | o Linux deixa de dar boot pelo caminho `\EFI\Boot\bootx64.efi` (NVRAM apagada, firmware que só usa o fallback) | backup na fase 4, restauração no finalize, `doctor` confere o hash (seção 3) | M1 |
| Ordem de boot alterada pelo Windows Update | PC passa a iniciar no Windows | `doctor` detecta e corrige com `efibootmgr --bootorder` | M5 |
| Atualização do Windows com vários reinícios | um reinício intermediário cai no Linux e a atualização fica pela metade | `winplay-update-guard` agenda o Windows; o launcher volta ao Linux depois (seções 8.2 e 8.3) | M3 |
| winget indisponível logo após instalar | apps não instalam | retry com backoff + fallback por URL; `--source winget` | M2 |
| Debloat quebrar o BattlEye | jogo não abre | perfis conservadores, lista branca testada; teste manual do PUBG em hardware real a cada mudança de perfil | M2 |
| Relógio Linux/Windows | sessão descartada por diferença de fuso; logs com horário errado | `RealTimeIsUniversal` offline; `doctor` checa RTC em UTC | M3 |
| Atualização pendente no boot do Windows | sessão expira antes do logon | validade de 30 min configurável; status mostra que a sessão expirou | M3 |
| Hibernação com ESP compartilhada | corrupção da ESP | `doctor` bloqueia (seção 9) | M3 |
| Steam não reconhecer arquivos do steamcmd | download duplicado | mover/gerar manifesto; teste em hardware real | M4 |
| BitLocker/criptografia automática do dispositivo | Linux não consegue ler as partições | `PreventDeviceEncryption` offline, antes do 1º boot | M1 |
| Senha recuperável ou indisponível | unattend/payload vazam a senha; o `provision.ps1` não acha a senha porque o Windows a apaga do unattend | arquivo próprio com ACL (seção 8.1); limpeza das cópias; WPSETUP apagada no finalize | M2 |
| Licença | Windows sem ativar tem restrições de personalização; licença OEM da placa só ativa a mesma edição | documentar; chave opcional no config; plano avisa sobre a tabela `MSDM` | M0 |

## 15. Estrutura do repositório

Workspace Cargo:

```
Cargo.toml                   workspace
rust-toolchain.toml          toolchain fixado (a GPUI acompanha o Rust estável recente)
crates/
  winplay-core/              biblioteca, sem GPUI nem clap
    src/config/              schema (serde), validação, defaults
    src/disk/                lsblk, planner, sgdisk, mkfs, marcadores
    src/stage/               ISO, wimlib, cópia
    src/boot/                efibootmgr
    src/render/              templates -> payload (minijinja)
    src/state/               state.json, fases
    src/install/             orquestração das fases, retomada, lock
    src/steam/               steamcmd, manifestos
    src/session/             play, hibernate, shortcuts
    src/exec/                trait Executor (real, registro/dry-run) e trait Host (arquivos e sysfs)
    src/plan/                plano completo, relatório e confirmação (`ConfirmedPlan`)
    src/doctor/              checagens
  winplay-cli/               binário `winplay` (clap)
  winplay-gui/               binário `winplay-gui` (GPUI)
    src/views/               início, assistente, instalação, jogos, diagnóstico
  winplay-helper/            helper privilegiado (install/uninstall)
  winplay-helper-session/    helper sem senha (bootnext, umount)
  winplay-proto/             tipos e validação compartilhados entre core e helpers
templates/windows/           startnet.cmd, deploy.cmd, unattend.xml.j2,
                             provision.ps1, launcher.ps1, update-guard.ps1,
                             debloat-keep.txt
                             (embutidos no binário com include_str!/rust-embed)
packaging/                   polkit, .desktop e ícone da GUI, PKGBUILD/.deb/.rpm
examples/                    winplay.yaml
test/vm/                     scripts da VM de teste
testdata/                    fixtures e snapshots
docs/                        guias de uso e esta spec
```

Crates principais: `serde` + `serde_json` + `serde-saphyr`, `clap`, `gpui` (+ biblioteca de widgets), `minijinja`, `uuid`, `sha2`, `thiserror`/`anyhow`, `tracing`, `zeroize`, `zbus` (D-Bus para udisks2, pela API `blocking`, que roda um executor interno próprio e não exige tokio), `insta` (testes).

Os helpers não dependem de `winplay-core` nem da GPUI, só de `winplay-proto`, para o binário que roda como root ser pequeno e auditável.

Dependências externas no Linux: util-linux (`lsblk`, `partx`, `wipefs`), gptfdisk (`sgdisk`), ntfs-3g (`mkfs.ntfs`), dosfstools, wimlib, efibootmgr, polkit, udisks2, p7zip (ou outro leitor de UDF); opcional: steamcmd. Para a GUI: driver Vulkan, `libxkbcommon`, Wayland ou X11 e fontconfig. O `doctor` checa todas.

**Distribuição.** Só pacotes nativos (PKGBUILD/AUR, `.deb`, `.rpm`). Os helpers precisam estar em `/usr/lib/winplay/` como root e as ações polkit em `/usr/share/polkit-1/`, e um Flatpak não instala nenhum dos dois. Por isso, Flatpak não é suportado.

## 16. Marcos

| Marco | Entrega | Critério de pronto |
|---|---|---|
| M0 | workspace Cargo, `winplay-core` (config, planner, `Executor`), CLI com `plan` e `doctor` (dependências, UEFI, TPM, Secure Boot, RTC, Vulkan) | plano correto para fixtures de `lsblk`; CI com clippy, fmt e deny |
| M1 | fases 3 e 4 do `install` com partições criadas à mão: módulos `stage` (ISO, wimlib), `render` (payload do WinPE) e `boot` (efibootmgr, backup do fallback da ESP); WinPE customizado + `deploy.cmd` com enumeração por `mountvol`, registro offline e ordem de boot da seção 7.3 | Windows dá boot na VM (com ESP nova e com ESP existente) e chega à OOBE; o `bootx64.efi` da ESP existente é restaurado |
| M2 | `unattend.xml` + `provision.ps1` retomável + fase 8 (finalize) | VM termina em `finalizado`, com apps instalados, sem interação e com um reinício forçado no meio |
| M3 | `play`, `launcher.ps1`, `winplay-update-guard`, atalhos, hibernate, `winplay-helper-session` e sua regra polkit (a parte do `doctor --fix` que a instala) | ida e volta na VM com sessão de teste (processo fictício no lugar do jogo), sem pedir senha |
| M4 | `sync` com steamcmd | PUBG baixado no Linux abre no Windows sem re-download, em hardware real |
| M5 | particionamento automático, `install` retomável, `uninstall`, o restante do `doctor --fix` | testes de integração com loop devices passando |
| M6 | `winplay-gui` (GPUI): assistente, instalação, jogos, diagnóstico | instalação do zero e uma sessão de jogo feitas só pela GUI, sem abrir o terminal |

A GUI só chama o core, então pode começar em paralelo a partir do M3, com as telas de Jogos e Diagnóstico, que são as mais simples e já têm core pronto. O assistente de instalação depende do M5 (particionamento automático).

## 17. Questões em aberto

Cada uma tem a recomendação da revisão, que ainda depende de decisão.

1. **Nome definitivo do projeto e licença.** O repositório se chama `linuxtowin` e a spec, `winplay`; vale unificar antes do M0. Para a licença, GPL-3.0 ou Apache-2.0. A GPUI é Apache-2.0 e combina com as duas; o wimlib é usado como binário externo, o que não contamina o código. O `cargo deny` checa a compatibilidade das dependências.
2. **Mais de um Windows (perfis) no mesmo config?** Não na v1. Deixar o `install_id` e o `state.json` já indexados por instalação para não travar isso depois.
3. **GAMES obrigatória?** Não. Durante a instalação, o canal é a WPSETUP (seção 2). Depois, sem GAMES, o canal é `C:\winplay\` na GAMEWIN: o Linux escreve um único arquivo pequeno num NTFS que está limpo por causa do `powercfg /h off`. O local do canal fica no `winplay.json` e no `state.json`, e nenhum script assume `G:` (decidido na 0.4).
4. **Lojas além da Steam (Epic via Legendary)?** Depois do M4, e só se o mecanismo de manifesto da Steam der certo. A Epic tem o mesmo problema de reconhecimento de arquivos.
5. **`winplay reinstall`?** Sim, como comando próprio: reformata só a GAMEWIN (com o marcador certo), mantém GAMES e reaproveita as fases 3 a 8. Barato de fazer depois do M5 e alinhado com o objetivo de reprodutibilidade.

---

## Apêndice A. Mudanças da v0.1 para a v0.2

### A.1 Erros que quebrariam a implementação

| # | Seção | Problema na 0.1 | Correção |
|---|---|---|---|
| 1 | 3 | O label `WINPLAY-SETUP` tem 13 caracteres, e labels FAT32 aceitam no máximo 11. O `mkfs.fat -n` rejeita. | Label `WPSETUP`; teste de limite de label. |
| 2 | 6 (fase 4) | O `efibootmgr --create` coloca a nova entrada no início da `BootOrder`. O PC voltaria para o WinPE em todo boot, mesmo depois do `BootNext` consumido. | `--create-only`; teste de `BootOrder` inalterada. |
| 3 | 7.3 / 8 | Reagendar o Windows com `bootsequence` antes de cada reinício não cobre os reinícios que o winplay não controla (entre specialize e OOBE, atualizações na OOBE, drivers, VC++). A instalação parava no Linux no meio do caminho. | Windows em primeiro durante as fases 5 a 7; ordem devolvida no fim e no tratador de erro. |
| 4 | 8.3 | Linux grava o RTC em UTC e o Windows em hora local. O `criado_em` com janela de 10 min falharia sempre no Brasil (diferença de 3 h). | `RealTimeIsUniversal = 1` offline, `criado_em` em UTC, `doctor` checa o RTC. |
| 5 | 7.3 | Checar volume "vazio" falharia: o Windows cria `System Volume Information` ao montar um NTFS. | Ignorar as pastas que o sistema cria. |
| 6 | 7.3 | Procurar marcador só em `C:` a `Z:` não acha volumes sem letra (a ESP não recebe letra no WinPE). E `mountvol S: /S` com duas ESPs é ambíguo. | Enumerar tudo com `mountvol` (independente de idioma) e achar a ESP por marcador. |
| 7 | 10 | O steamcmd com `force_install_dir` na pasta do jogo grava o `appmanifest` dentro dela, onde a Steam do Windows não procura. | O `sync` move/ajusta o manifesto; `installdir` vem do `app_info_print`. |
| 8 | 8.2 | O `AutoLogon` com `LogonCount = 1` se esgota no primeiro reinício pedido durante o provisionamento, e a retomada não estava definida. | Autologon permanente no início, mais tarefa de retomada. |
| 9 | 8.2 | O provisionamento precisa da senha para o autologon permanente, mas a 0.1 não dizia de onde ela viria depois de apagar o unattend. | Lê do unattend no início, apaga no fim. |

### A.2 Segurança

| # | Seção | Problema | Correção |
|---|---|---|---|
| 10 | 11 | O helper (root) validava contra o `state.json`, gravável pelo usuário. Junto com um marcador forjado num pendrive, isso permitiria apontar o helper para outra partição. | Registro do helper em `/var/lib/winplay` (root) e validação dupla (registro + marcador). |
| 11 | 11 | Regra polkit por subcomando do mesmo binário depende de casar a linha de comando como texto. | Binário separado `winplay-helper-session`, com ação polkit própria. |
| 12 | 11 / 5 | A spec citava polkit e sudoers ao mesmo tempo. | Só polkit. |
| 13 | 9 | Hibernar o Linux com a ESP compartilhada montada e deixar o Windows escrever nela corrompe a ESP ao retomar. | `doctor` bloqueia; exige ESP própria ou automount. |
| 14 | 3 | Com `esp: existente` e outro Windows na ESP, o `bcdboot` mesclaria entradas no BCD dele. | O plano rejeita, salvo com flag explícita. |
| 15 | 8.1 | A senha no unattend é só Base64, e o Windows deixa cópias além de `Panther\unattend.xml`. | Limpeza das cópias; nenhum log com o conteúdo; aviso enquanto a WPSETUP existir. |
| 16 | 8.2 | Launcher elevado faria a Steam e os jogos rodarem como admin. | Tarefa sem elevação. |
| 17 | 12 | Não havia checagem de mudança na tabela de partições entre o plano e a escrita. | Regra 3 da seção 12. |

### A.3 Lacunas e robustez

- **VMD/RST** (7.2, 4): o WinPE não vê o NVMe sem o driver. O plano detecta o caso e o `drvload` carrega o driver no WinPE (a 0.1 só injetava drivers no sistema aplicado).
- **Saída localizada** (7.3): o WinPE vem no idioma da ISO. Proibido interpretar a saída de `diskpart`/`bcdedit`.
- **Registro offline** (7.3): `PreventDeviceEncryption` sai do specialize para antes do primeiro boot.
- **Wi-Fi** (8.1): o unattend não tem configuração nativa de WLAN. Usar `netsh`, com nova tentativa no provisionamento.
- **Conta local** (8.1): depender de `LocalAccounts` do unattend, não de `BypassNRO`.
- **winget** (8.2): `--source winget`; códigos 3010/1641 acionam a retomada.
- **Autologon** (8.2): segredo LSA via P/Invoke, sem baixar o Sysinternals.
- **Particionamento num disco em uso** (6): `partx --add` + PARTUUID pré-definido.
- **Leitura da ISO sem root** (6): o leitor precisa suportar UDF.
- **WPSETUP menor** (3): só boot + imagem, não a ISO inteira.
- **Requisitos do Windows 11** (1.2, 4): o DISM não checa TPM nem Secure Boot; o winplay checa, para não virar contorno de requisito.
- **Secure Boot** (14): subiu de "doctor só informa" para risco central, porque anti-cheats já o exigem e isso afeta o boot do Linux.
- **Revogação do PCA 2011** (14): ISOs antigas podem não dar boot com Secure Boot.
- **Biblioteca por label** (4): removida; referência por PARTUUID ou `criar`.
- **Idioma** (4): precisa existir na imagem; não há instalação de language pack.
- **Escolha da entrada UEFI do Windows** (9): pelo PARTUUID + caminho, não pelo nome.
- **NTFS sujo** (9): o `play` para e manda rodar o `doctor`, sem forçar `ntfsfix`.
- **Retomada após boot inesperado no Linux** (6).
- **Cancelar a volta ao Linux** (8.3).
- **Validade da sessão** (8.3): de 10 para 30 min, configurável.

### A.4 Ajustes menores

- `wimlib-imagex info boot.wim 1 --boot` (ordem canônica dos argumentos).
- Comando do `dism /Apply-Image` completo, com `/ApplyDir` e caminhos absolutos no `/SWMFile`.
- `/ScratchDir` no volume alvo.
- `--dry-run` não se aplica ao `plan`, que já não escreve.
- MSR de 16 MB com ESP nova; ESP nova de 260 a 300 MB (260 MB é o mínimo recomendado para discos 4Kn).
- Logs do Windows copiados para `~/.local/state/winplay/logs/` no finalize, antes de apagar a WPSETUP.
- Recomendação para cada questão em aberto (seção 17).

## Apêndice B. Mudanças da v0.2 para a v0.3

| Seção | Mudança | Motivo |
|---|---|---|
| 1, 2 | Go → Rust. A lógica sai de um binário único e vai para o crate `winplay-core`, com dois frontends finos (`winplay` e `winplay-gui`). | Decisão do projeto: Rust com GPUI para a interface gráfica. Separar o core garante que a GUI e o CLI tenham o mesmo comportamento e as mesmas garantias de segurança. |
| 2 | Core síncrono, com progresso e cancelamento por canal. | Os helpers reaproveitam o core sem trazer um runtime async, e a GUI roda as chamadas no executor de background da GPUI. |
| 4 | O YAML continua sendo a única fonte de verdade. A GUI avisa antes de sobrescrever um arquivo editado à mão. | Mantém a configuração declarativa e reproduzível (objetivo 1.1). |
| 4 | Parser YAML a definir. | O `serde_yaml` foi descontinuado em 2024. |
| 5 | `winplay init` abre o assistente gráfico. | O assistente TUI do M6 foi substituído pela GUI. |
| 5.1 (nova) | Telas, regras e requisitos da GUI. | Nova interface gráfica. |
| 11 | GUI e CLI se recusam a rodar como root; helpers sem GPUI. | Mantém pequeno e auditável o código que roda como root. |
| 12 | Regras de segurança impostas por tipos no core (`PlanoConfirmado`, trait `Executor`). | Nenhum frontend consegue pular a confirmação de formatação nem o `--dry-run`. |
| 13 | `cargo test` + `insta`, testes de view com `#[gpui::test]`, clippy, fmt e `cargo deny`. | Ferramentas equivalentes no ecossistema Rust, mais cobertura da GUI. |
| 15 | Estrutura em workspace Cargo, crates principais, dependências da GUI. Flatpak não é suportado. | Os helpers precisam ficar em `/usr/lib/winplay` como root, e as ações polkit também precisam ser instaladas no sistema. |
| 16 | M0 inclui o workspace e o CI. O M6 passa a ser a GUI e pode começar em paralelo a partir do M3. | Nova entrega. |
| 17 | Nota de licença da GPUI (Apache-2.0). | Compatibilidade de licença. |

## Apêndice C. Mudanças da v0.3 para a v0.4

### C.1 Erros que quebrariam a implementação

| # | Seção | Problema na 0.3 | Correção |
|---|---|---|---|
| 1 | 8.1, 8.2 | O `provision.ps1` lia a senha do unattend, mas o Windows troca as senhas da cópia no Panther por `*SENSITIVE*DATA*DELETED*`. | A senha vai num arquivo próprio com ACL, apagado depois de virar segredo LSA. |
| 2 | 8.2 | O `LogonCount = 1` deixa `AutoLogonCount` no Winlogon, e o Windows desliga o autologon permanente quando a contagem zera. | O passo 2 apaga `AutoLogonCount`. |
| 3 | 7.3 | A edição offline usava `CurrentControlSet`, que não existe num hive carregado com `reg load`. | `ControlSet001`, conferido por código de saída. O hive `SOFTWARE`, que não tinha uso, deixou de ser carregado. |
| 4 | 3, 7.3 | O `bcdboot` sobrescreve `\EFI\Boot\bootx64.efi`, o fallback do Linux numa ESP existente. | Backup na fase 4, restauração no finalize e no `uninstall`, regra 10 da seção 12. |
| 5 | 8.1 | O perfil Wi-Fi era apagado no specialize, mas o `provision.ps1` precisava dele para repetir o comando. | O arquivo fica até o provisionamento confirmar a rede. |
| 6 | 2, 8.3, 9 | Sem GAMES, o canal era `C:\winplay\`, mas o launcher lia `G:\` fixo e o `play` só escrevia na GAMES. | O local do canal fica no `winplay.json` e no `state.json`. |
| 7 | 3 | A recomendação para ESP existente dizia que o `bcdboot` roda com `/addlast`, ao contrário da seção 7.3. | Texto alinhado com a 7.3. |

### C.2 Arquitetura e privilégios

| # | Seção | Problema na 0.3 | Correção |
|---|---|---|---|
| 8 | 2, 15 | A seção 2 e o Apêndice B diziam que os helpers reaproveitam o core; a seção 15 dizia que eles dependem só de `winplay-proto`. | Só `winplay-proto`. O core monta o plano e o helper revalida. |
| 9 | 11 | Faltavam subcomandos para ler a tabela e as assinaturas, apagar partições, fazer o backup da ESP, apagar `\EFI\Microsoft` e instalar a regra polkit. | Tabela fechada de subcomandos. |
| 10 | 11, 5.1 | Cada chamada ao helper pedia senha, de 5 a 10 vezes por instalação. | `auth_admin_keep` e a fase 2 inteira numa chamada. |
| 11 | 11 | O `bootnext` sem senha aceitava qualquer entrada. | Só a entrada registrada do Windows. |
| 12 | 5, 12 | O `uninstall` não apagava `\EFI\Microsoft` de uma ESP existente, embora a seção 3 rejeitasse ESP com outro Windows justamente para permitir isso. | Apaga o que o registro diz que o winplay criou e restaura o fallback. |
| 13 | 6 | Nada impedia dois `install` ao mesmo tempo (GUI e CLI). | `flock` no core e no helper. |

### C.3 Lacunas e robustez

- **CPU** (1.2, 4): a seção 1.2 prometia checar a CPU, mas a validação só checava o TPM. Agora checa `popcnt`/`sse4_2` e a lista da Microsoft, e confirma que o firmware suporta Secure Boot.
- **Windows Update** (8.2, 8.3, 14): reinícios de atualização caíam no Linux no meio do processo. Nova tarefa `winplay-update-guard` e volta ao Linux depois da atualização.
- **`particao-existente`** (3, 4): a regra de espaço e o posicionamento da WPSETUP não tratavam esse modo.
- **Licença OEM** (4, 14): só ativa a mesma edição.
- **Imagem na GAMES** (7.1, 6): o finalize apaga `GAMES\winplay\image\`.
- **Marcos** (16): o M1 inclui `stage`, `render`, `boot` e as fases 3 e 4; o finalize entra no M2; o `winplay-helper-session` e sua regra polkit vão para o M3, que dependia deles.
- **Crates** (15): novo módulo `src/install/`; `zbus` pela API `blocking`.

## Apêndice D. Implementação e testes reais (v0.5)

### D.1 Decisões tomadas na implementação

| Seção | Decisão | Motivo |
|---|---|---|
| 2, 7.2 | Scripts do Windows estáticos, lendo `winplay.json`, `install_id.txt` e `tem_games.txt`; só o `unattend.xml` e o `wifi.xml` são templates. | Nenhum valor do YAML é interpolado em script: elimina injeção de comando. |
| 4 | Parser YAML `serde-saphyr`; campos desconhecidos são recusados. | Mantido, com mensagens de erro com posição. |
| 6 | ISO lida com o `7z` (listagem e XML do WIM direto do fluxo), em vez do udisks. | O `udisksctl loop-setup` pede autorização ao polkit fora de uma sessão gráfica com agente, e falhava. |
| 9, 11 | Operação `write-session` no `winplay-helper-session`. | Montar a GAMES pelo udisks pede senha; a operação estreita mantém o `play` sem senha sem dar montagem ao usuário. |
| 11 | O helper registra e marca uma biblioteca existente (`criado_por_winplay: false`), inclusive noutro disco. | Sem marcador, o `deploy.cmd` abortaria por não achar o volume `games`. |
| 13 | Discos de loop aceitos como alvo só com `--allow-removable`, por `/dev/disk/by-loop-inode/`. | Permite o teste de integração com particionamento real. |

### D.2 Achados dos testes reais

| Onde | Achado | Correção |
|---|---|---|
| Fase 3, ISO real (build 26300, pt-BR) | Exportar e dividir leva ~10 min e gera 7,6 GiB; a estimativa do `plan` (9 GiB) cobre. | Nenhuma. |
| Disco de loop, como root | Num disco livre, o `sgdisk` já faz o kernel reler a tabela, e o `partx --add`/`--delete` falha. | O helper tolera a falha do `partx` e espera cada `/dev/disk/by-partuuid` antes de formatar. |
| Disco de loop | Logo depois de mexer na tabela, o `lsblk` vem sem PARTUUIDs enquanto o udev reprocessa. | `udevadm settle` antes de cada leitura do `lsblk` no helper. |
| WinPE (VM) | Não há `findstr.exe` nem `where.exe`; num pipe, o cmd aborta o script em silêncio. | Checagens por substituição de texto do próprio cmd. |
| WinPE (VM) | O WinPE já dá letra aos volumes FAT e NTFS, e o Windows só aceita uma letra por volume. | O `deploy.cmd` acha a letra existente com `mountvol X:\ /L`. |
| WinPE (VM) | Reaplicar o `icacls` com `/T` deixava o arquivo de segredo sem nenhuma permissão, nem para administrador. | A pasta é restringida antes da cópia e os arquivos herdam. |
| Windows (VM) | O driver UCPD do 24H2 bloqueia o PowerShell de gravar `TaskbarDa`, e a exceção derrubava o debloat inteiro. | Cada chave de política que falhar vira aviso; os Widgets saem pela política oficial. |
| Windows (VM) | Com `shutdown /r /t 30`, o aviso do próprio Windows cobria o botão Cancelar do launcher. | O launcher faz a contagem e só então roda `shutdown /r /t 0`. |
| Windows (VM) | O grupo `Administrators` do unattend funciona no Windows pt-BR; o `RealTimeIsUniversal` offline deixa a hora certa; nenhuma cópia do unattend sobra no Panther. | Nenhuma. |
| GUI | O painel de conteúdo crescia até a largura do texto. | `min_w_0` no painel. |

### D.3 O que ainda depende de hardware real

- Sessão de jogo com anti-cheat (BattlEye) e a lista branca do debloat.
- Se a Steam do Windows reconhece um jogo baixado pelo `winplay sync` sem baixar de novo, e o registro da biblioteca no `libraryfolders.vdf`.
- `BootNext` e `--create-only` em firmwares de placas-mãe reais; `{bootmgr}` do `bcdedit` apontando para a entrada certa.
- Retorno ao Windows depois de atualização (`winplay-update-guard`).
- A lista de CPUs suportadas continua aproximada por geração.
