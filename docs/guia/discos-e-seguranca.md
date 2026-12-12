# Modos de disco e segurança

Preservar seus dados do Linux é um requisito estrutural do **Winplay**. Tanto o planejador (`winplay-core`) quanto o binário privilegiado (`winplay-helper`) aplicam checagens independentes antes de qualquer escrita.

![Seleção de disco e desmontagem segura no Passo 1](/screenshots/assistente-01-disco.png)

## Caminhos estáveis obrigatórios

- O disco alvo em `alvo.disco` precisa usar um caminho em `/dev/disk/by-id/` (como `nvme-...` ou `ata-...`). Caminhos instáveis como `/dev/nvme0n1` ou `/dev/sdb` são recusados porque mudam entre reinicializações.
- Uma partição existente (`alvo.particao` ou `biblioteca.particao`) precisa apontar para `/dev/disk/by-partuuid/...`.

::: tip Como descobrir seus discos por `/dev/disk/by-id`
Na GUI, o Passo 1 lista os links automaticamente. No terminal, use:
```sh
ls -l /dev/disk/by-id/
lsblk -o NAME,SIZE,MODEL,SERIAL,MOUNTPOINTS
```
:::

## Os 3 modos de particionamento (`alvo.modo`)

### 1. `espaco-livre` (padrão e mais seguro)
Cria as novas partições do Winplay exclusivamente dentro de **espaço não alocado** (sem partição) já existente no disco escolhido, sem tocar em nenhuma partição Linux ou de dados que já esteja lá.

- Exige `alvo.tamanho` (mínimo `64G`).
- Funciona tanto num SSD dedicado quanto no mesmo disco do Linux (neste caso, com `alvo.esp: existente` para compartilhar a ESP do Linux).

### 2. `particao-existente`
Reaproveita uma partição pré-existente informada em `alvo.particao` (`/dev/disk/by-partuuid/...`) para virar a `GAMEWIN` (NTFS) onde o Windows será instalado. As partições auxiliares menores (`WPSETUP`, `MSR` e eventualmente `ESP`/`GAMES`) ainda precisam de espaço livre no disco.

- Por segurança, o Winplay **recusa** formatar a partição se o `wipefs` detectar qualquer assinatura de sistema de arquivos anterior — a menos que você passe explicitamente `--wipe` (ou marque **Apagar a assinatura da partição existente** na revisão da GUI) e confirme digitando `APAGAR`.

### 3. `disco-inteiro`
Apaga toda a tabela GPT do disco alvo (`sgdisk --zap-all`) e recria tudo do zero para o Windows.

- Exige `alvo.esp: nova` (já que o disco inteiro será zerado).
- Exige confirmação explícita digitando `APAGAR`.

![Confirmação da formatação no Passo 8](/screenshots/assistente-08-confirmacao.png)

#### E se o disco secundário tiver partições montadas?

Por padrão, `disco-inteiro` recusa qualquer disco que esteja montado. Porém, se você quiser formatar um **disco secundário de dados** que hoje está montado em algo como `/mnt/Dados-SSD2` ou `/media/...`:

- **Na GUI:** marque **Desmontar partições de dados do disco para formatar o disco inteiro** (no Passo 1 ou em Opções do plano no Passo 7).
- **No CLI:** passe `--unmount-disk` em `winplay plan` e `winplay install`.

O `winplay-helper` revalida como root cada ponto de montagem antes de desmontar e só prossegue se nenhuma partição estiver em pontos críticos do sistema.

::: danger Discos do sistema Linux são SEMPRE bloqueados
Nem `--unmount-disk` nem a caixa da GUI permitem apagar discos que contenham:
- Pontos de montagem críticos: `/`, `/boot`, `/efi`, `/home`, `/usr`, `/var`, `/etc`, `/opt`, `/srv`, `/root`, `/nix`, `/snap`, `/sys`, `/proc`, `/dev` ou `/run/systemd` (e seus subcaminhos)
- Swap ativo (`[SWAP]`)
- `LVM2_member`, `crypto_LUKS`, membros de RAID (`linux_raid_member`, `isw_raid_member`, `ddf_raid_member`)
- Dispositivos de um volume `btrfs` multi-disco montado em outro disco

Essa regra é imposta em código tanto no usuário (`winplay-core`) quanto no root (`winplay-helper`).
:::

## ESP: `nova` vs `existente`

| Opção | Quando usar | O que o Winplay faz |
|---|---|---|
| `esp: nova` | SSD secundário só para o Windows (recomendado) | Cria uma partição EFI FAT32 de **300 MiB** no próprio disco do Windows. Nenhuma alteração é feita no disco do Linux. |
| `esp: existente` | Windows no mesmo disco físico do Linux | Usa a ESP existente do disco (exige pelo menos **64 MiB** livres). Escreve somente em `\EFI\Microsoft` e faz backup único de `\EFI\Boot\bootx64.efi` para evitar que o Windows quebre o fallback de boot do Linux. |

Se a ESP existente já tiver outro Windows (`\EFI\Microsoft\Boot\bootmgfw.efi`), o planejador e o helper recusam prosseguir sem `--share-esp-with-windows` (ou o checkbox equivalente na revisão).

## Partições criadas e marcadores

| Papel | Label | Sistema de arquivos | Tamanho | Função |
|---|---|---|---|---|
| `Esp` | `ESP` | FAT32 (`EF00`) | 300 MiB (se `nova`) | Boot UEFI do Windows |
| `Msr` | `MSR` | Sem sistema de arquivos (`0C01`) | 16 MiB | Partição reservada exigida pelo Windows em GPT |
| `Target` | `GAMEWIN` | NTFS (`0700`) | `alvo.tamanho` (mínimo 64 GiB) | Sistema Windows + programas |
| `Setup` | `WPSETUP` | FAT32 (`0700`) | Tamanho do WinPE + imagem + 512 MiB | Partição temporária de instalação e troca de estado |
| `Games` | `GAMES` | NTFS (`0700`) | `biblioteca.tamanho` (se `criar`) | Biblioteca compartilhada Steam Linux ↔ Windows |

Toda partição criada (exceto a `MSR`) recebe um arquivo marcador oculto `.winplay-marker.json` com o `install_id` da instalação e o papel da partição. Tanto a montagem durante o uso quanto o `winplay uninstall` conferem esse marcador antes de tocar em qualquer partição:

- `winplay uninstall` remove **apenas** as entradas de boot do Winplay/Windows e as partições que exibem o marcador da sua instalação (nunca apaga uma ESP `existente` nem uma partição `biblioteca` pré-existente).
