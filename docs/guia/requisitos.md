# Requisitos e diagnóstico

Antes de preparar qualquer disco, rode o diagnóstico embutido pelo terminal ou pela tela **Diagnóstico** da interface gráfica:

```sh
winplay doctor
```

Para uma saída estruturada em JSON:

```sh
winplay doctor --json
```

![Tela Diagnóstico do Winplay](/screenshots/04-diagnostico.png)

## Checagens de hardware e firmware

O `winplay doctor` (e o planejador do `winplay plan`) verificam automaticamente os seguintes pontos:

| Checagem | Exigência | Observação |
|---|---|---|
| **Firmware UEFI** | Linux inicializado em modo UEFI (`/sys/firmware/efi`) | BIOS legado / CSM e discos MBR não são suportados. |
| **Ordem de boot (`BootOrder`)** | A entrada que iniciou o Linux deve ser a primeira da `BootOrder` | Garante que o PC sempre volte para o Linux após o `BootNext` único no WinPE ou no Windows. |
| **TPM 2.0** | `/sys/class/tpm/tpm0` com versão `2` | Ative **fTPM** (AMD) ou **PTT** (Intel) no firmware UEFI. |
| **Secure Boot** | Firmware deve expor suporte a Secure Boot | Ligado ou desligado é aceito como `info`, mas vários anti-cheats (ex.: Vanguard, EA Javelin) exigem Secure Boot ligado. |
| **Processador (CPU)** | Instruções `popcnt` e `sse4_2` + modelo na lista de compatibilidade do Windows 11 | Sem `popcnt`/`sse4_2`, o Windows 11 24H2 não inicializa. |
| **Intel VMD** | Verifica controlador ativo em `/sys/bus/pci/drivers/vmd` | Se houver VMD ativo, exibe aviso recomendando colocar os drivers Intel RST/VMD em `windows.drivers` para o WinPE enxergar o NVMe. |
| **Relógio da placa (RTC)** | Relógio em UTC (`LocalRTC=no`) | Se estiver em hora local, rode `timedatectl set-local-rtc 0` para evitar diferença de horário entre Linux e Windows. |
| **Vulkan** | Driver ICD encontrado em `/usr/share/vulkan/icd.d` ou `/etc/vulkan/icd.d` | Necessário apenas para a interface gráfica (`winplay-gui`). Sem Vulkan, o CLI continua funcionando normalmente. |
| **Jogar sem senha** | Regra polkit para a ação `org.winplay.session` | Exibida após a instalação finalizada; corrigível com `winplay doctor --fix`. |

## ISO oficial do Windows 11

Você precisa de uma imagem **ISO oficial do Windows 11 (x64)** — por exemplo, baixada diretamente do site da Microsoft (`Win11_24H2_BrazilianPortuguese_x64.iso` ou equivalente contendo `sources/install.wim` ou `sources/install.esd`).

- A ISO permanece intacta no seu Linux; o Winplay apenas a lê em espaço de usuário usando `7z` e `wimlib-imagex`.
- No [Assistente gráfico](/guia/interface-grafica#_3-iso-e-edicao), assim que você escolhe a ISO, as edições e idiomas contidos nela são detectados automaticamente.

## Dependências de pacotes no Linux

Se você instalar o pacote `.deb` oficial ou construir via `PKGBUILD` no Arch Linux, as dependências obrigatórias são instaladas automaticamente. Para `.AppImage`, `.tar.gz` ou instalação manual, garanta que os pacotes abaixo estejam presentes:

### Utilitários obrigatórios de disco, imagem e sistema

| Binário | Debian / Ubuntu | Arch Linux | Fedora | Função |
|---|---|---|---|---|
| `lsblk`, `partx`, `wipefs` | `util-linux` | `util-linux` | `util-linux` | Inspeção e registro de partições |
| `udevadm` | `systemd` / `udev` | `systemd` | `systemd-udev` | Aguardar links estáveis em `/dev/disk/by-id` |
| `sgdisk` | `gdisk` | `gptfdisk` | `gdisk` | Particionamento GPT e marcadores |
| `mkfs.ntfs` | `ntfs-3g` | `ntfs-3g` | `ntfsprogs` | Formatar partições `GAMEWIN` e `GAMES` |
| `mkfs.fat` | `dosfstools` | `dosfstools` | `dosfstools` | Formatar `WPSETUP` e nova `ESP` |
| `wimlib-imagex` | `wimtools` | `wimlib` | `wimlib-utils` | Ler índice e exportar `install.wim`/`install.esd` |
| `efibootmgr` | `efibootmgr` | `efibootmgr` | `efibootmgr` | Gerenciar entradas UEFI e `BootNext` |
| `pkexec` | `pkexec` (ou `policykit-1`) | `polkit` | `polkit` | Executar os helpers privilegiados |
| `udisksctl` | `udisks2` | `udisks2` | `udisks2` | Montar partições no Linux sem root |
| `7z` | `7zip` (ou `p7zip-full`) | `7zip` | `p7zip-plugins` | Ler e extrair arquivos da ISO sem root |

::: tip Comandos prontos por distro
- **Debian / Ubuntu:**
  ```sh
  sudo apt install util-linux gdisk ntfs-3g dosfstools wimtools efibootmgr pkexec udisks2 7zip
  ```
- **Arch Linux:**
  ```sh
  sudo pacman -S util-linux gptfdisk ntfs-3g dosfstools wimlib efibootmgr polkit udisks2 7zip
  ```
- **Fedora:**
  ```sh
  sudo dnf install util-linux gdisk ntfsprogs dosfstools wimlib-utils efibootmgr polkit udisks2 p7zip-plugins
  ```
:::

### Dependências opcionais

- **`steamcmd`**: necessário apenas se você quiser baixar ou atualizar jogos pelo Linux usando `winplay sync`.
- **Driver Vulkan** (`vulkan-radeon`, `vulkan-intel`, `nvidia-utils` no Arch; `mesa-vulkan-drivers` no Debian/Ubuntu/Fedora): necessário para abrir a janela da `winplay-gui`.

## Correção automática (`doctor --fix`)

O subcomando:

```sh
winplay doctor --fix
```

ou o botão **Corrigir** na tela **Diagnóstico** da GUI faz duas correções seguras quando aplicável:

1. Instala a regra polkit que permite ao seu usuário executar a ação `org.winplay.session` (para `winplay play` e `winplay windows`) **sem pedir senha** a cada partida.
2. Caso exista um estado de instalação com `boot_order_salva`, restaura a `BootOrder` com a entrada do Linux em primeiro lugar.
