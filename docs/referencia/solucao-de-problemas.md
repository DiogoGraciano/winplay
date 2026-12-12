# Solução de problemas

## A interface gráfica (`winplay-gui`) não abre

**Sintoma:** mensagem informando que a janela não pôde ser aberta por falta de Vulkan ou sessão Wayland/X11.

- Verifique no diagnóstico se existe um driver Vulkan (ICD) ativo:
  ```sh
  winplay doctor
  ```
- Instale o driver Vulkan da sua GPU (`mesa-vulkan-drivers` no Debian/Ubuntu/Fedora; `vulkan-radeon`, `vulkan-intel` ou `nvidia-utils` no Arch Linux).
- Se estiver em ambiente headless ou sem aceleração Vulkan, todos os recursos funcionam normalmente via terminal com `winplay plan` e `winplay install`.

---

## Helpers privilegiados ausentes (`/usr/lib/winplay/winplay-helper`)

**Sintoma:** mensagem informando que os helpers não estão em `/usr/lib/winplay` ou erro ao rodar via AppImage / `cargo run`.

O **Winplay** agora instala os helpers automaticamente via `pkexec` ao iniciar a instalação ou ao clicar em **Corrigir** na tela **Diagnóstico** (equivalente a `winplay doctor --fix`). Se usar o `.AppImage` e preferir instalar manualmente de antemão:

```sh
./winplay-*-x86_64.AppImage --install-helpers
```

Confira também se todas as dependências de sistema (`sgdisk`, `wimlib-imagex`, `7z`, `efibootmgr`, `ntfs-3g`, `dosfstools`, `udisksctl`) estão presentes rodando:

```sh
./winplay-*-x86_64.AppImage --cli doctor
```

---

## Erro `disco-inteiro é proibido num disco em uso`

Depende do que está usando o disco:

- **Disco secundário apenas com partição de dados montada** (ex.: `/mnt/Dados-SSD2` ou `/media/...`):
  - Na GUI, marque **Desmontar partições de dados do disco para formatar o disco inteiro** (no Passo 1 ou em Opções do plano no Passo 7).
  - No CLI, passe `--unmount-disk` em `winplay plan --unmount-disk` e `winplay install --unmount-disk`.
- **Disco com partições do sistema Linux** (`/`, `/boot`, `/efi`, `/home`, `/var`, `[SWAP]`, LVM, LUKS ou RAID):
  - `disco-inteiro` é bloqueado de forma incondicional. Use `espaco-livre` (se houver espaço não alocado) ou escolha outro SSD.

---

## O PC reiniciou na Fase 4, mas voltou direto para o Linux sem entrar no WinPE

Algumas placas-mãe ignoram ou limpam o `BootNext` em certas condições (especialmente com Fast Boot ligado).

1. Confira na tela **Instalação** da GUI ou com `winplay status --windows`.
2. Reagende o boot pela GUI (**Reagendar o boot**) ou pelo terminal:
   ```sh
   winplay install --reagendar --reboot
   ```
3. Se mesmo assim o firmware ignorar `BootNext`, abra o menu de boot único da placa-mãe (`F8`, `F11`, `F12` ou `Esc`, conforme o fabricante) durante a inicialização e selecione a entrada `winplay setup`.

---

## O WinPE abriu, mas não encontrou meu SSD NVMe

Isso normalmente acontece em notebooks e placas Intel com **Intel VMD / RST** habilitado no firmware.

- O `winplay doctor` acusa esse cenário com o aviso **Intel VMD**.
- Baixe e extraia os drivers Intel RST/VMD (arquivos `.inf`, `.sys`, `.cat`), informe a pasta no campo **Drivers** do Assistente (ou `windows.drivers` no `winplay.yaml`) e prepare a instalação novamente para que os drivers sejam carregados no WinPE e injetados no Windows.

---

## A hora fica errada no Windows ou no Linux após alternar sistemas

O **Winplay** configura o Windows para ler o relógio da placa-mãe em **UTC**. Se o seu Linux ainda estiver configurado para hora local:

```sh
sudo timedatectl set-local-rtc 0
```

Você pode confirmar pelo `winplay doctor` (item `relógio da placa (RTC)` deve aparecer como `ok`).

---

## `winplay play` pede senha de administrador toda vez

Execute uma única vez após finalizar a instalação:

```sh
winplay doctor --fix
```

(Ou clique em **Corrigir** na tela **Diagnóstico** da GUI.) Isso instala a regra polkit que libera a ação `org.winplay.session` para o seu usuário sem senha e garante a restauração da `BootOrder` do Linux.

---

## Como inspecionar logs do Windows ou remover a instalação

- **Acompanhar ou depurar o que rodou no Windows:**
  ```sh
  winplay status --windows
  ```
  Após finalizar na Fase 8, os logs coletados também ficam copiados em `~/.local/state/winplay/logs/`.
- **Remover completamente o Windows instalado pelo Winplay:**
  ```sh
  winplay uninstall
  ```
  Ele exige digitar `APAGAR`, remove as entradas UEFI criadas e apaga somente as partições marcadas por aquela instalação (preservando partições Linux, ESP existente e biblioteca `GAMES` pré-existente).
