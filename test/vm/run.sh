#!/usr/bin/env bash
# Teste em VM do lado Windows do winplay (marcos M1 e M2), sem root e sem Linux
# convidado.
#
# Monta um disco virtual (arquivo esparso) com o layout que o winplay cria, com os
# marcadores e o payload de verdade, e dá boot no QEMU com OVMF (UEFI) e swtpm
# (TPM 2.0). O que roda na VM é o caminho real: WinPE -> deploy.cmd -> bcdboot ->
# specialize/OOBE pelo unattend -> provision.ps1.
#
# A VM roda com -no-reboot: a cada reinício o QEMU sai, o script lê o status.json
# da WPSETUP direto da imagem (mtools) e dá boot de novo, até `provisionado` ou
# `erro`. O lado Linux (helper, particionamento, finalize) é coberto pelos testes
# do winplay-helper.
#
# Uso:
#   WINPLAY_TEST_ISO=~/Downloads/Win11.iso test/vm/run.sh [diretório]
#
# Variáveis opcionais: WINPLAY_VM_PASSWORD (padrão: winplay), WINPLAY_VM_EDITION
# (padrão: Windows 11 Pro), WINPLAY_VM_MEM (MiB, padrão 4096), WINPLAY_VM_BOOTS
# (padrão 12), WINPLAY_VM_REUSE=1 (reaproveita a WPSETUP já preparada).
# Tela: o monitor do QEMU fica em <diretório>/monitor.sock; test/vm/shot.sh tira
# um print.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
DIR=${1:-$HOME/.cache/winplay-vm}
ISO=${WINPLAY_TEST_ISO:?defina WINPLAY_TEST_ISO com o caminho da ISO do Windows 11}
EDITION=${WINPLAY_VM_EDITION:-Windows 11 Pro}
export WINPLAY_VM_PASSWORD=${WINPLAY_VM_PASSWORD:-winplay}
MEM=${WINPLAY_VM_MEM:-4096}
BOOTS=${WINPLAY_VM_BOOTS:-12}
OVMF_CODE=${OVMF_CODE:-/usr/share/edk2/x64/OVMF_CODE.4m.fd}
OVMF_VARS=${OVMF_VARS:-/usr/share/edk2/x64/OVMF_VARS.4m.fd}

for tool in qemu-system-x86_64 swtpm sgdisk mkfs.fat mkfs.ntfs mcopy mmd ntfscp wimlib-imagex 7z; do
    command -v "$tool" >/dev/null || { echo "falta $tool" >&2; exit 1; }
done
mkdir -p "$DIR"
log() { printf '[%(%H:%M:%S)T] %s\n' -1 "$*"; }

# --- Layout (MiB). A WPSETUP vem primeiro: com a NVRAM vazia, o OVMF dá boot no
# primeiro sistema de arquivos com \EFI\BOOT\BOOTX64.EFI.
SETUP_MB=9216; ESP_MB=300; MSR_MB=16; TARGET_MB=49152; GAMES_MB=4096
ID=$(cat /proc/sys/kernel/random/uuid)
U_SETUP=$(cat /proc/sys/kernel/random/uuid); U_ESP=$(cat /proc/sys/kernel/random/uuid)
U_MSR=$(cat /proc/sys/kernel/random/uuid); U_TARGET=$(cat /proc/sys/kernel/random/uuid)
U_GAMES=$(cat /proc/sys/kernel/random/uuid)

S_SETUP=2048
S_ESP=$((S_SETUP + SETUP_MB * 2048))
S_MSR=$((S_ESP + ESP_MB * 2048))
S_TARGET=$((S_MSR + MSR_MB * 2048))
S_GAMES=$((S_TARGET + TARGET_MB * 2048))
DISK_MB=$((1 + SETUP_MB + ESP_MB + MSR_MB + TARGET_MB + GAMES_MB + 2))

marker() { # role partuuid criado -> arquivo
    local f="$DIR/marker-$1.json"
    printf '{"install_id":"%s","role":"%s","partuuid":"%s","criado_por_winplay":true}' "$ID" "$1" "$2" >"$f"
    echo "$f"
}

# --- Config e payload
cat >"$DIR/winplay.yaml" <<EOF
alvo:
  disco: /dev/disk/by-id/vm-nao-usado
  modo: espaco-livre
  tamanho: 64G
  esp: nova
windows:
  iso: $ISO
  edicao: $EDITION
  usuario: jogador
  senha: prompt
  computador: WINPLAYVM
debloat:
  perfil: gamer
apps:
  - winget: Notepad++.Notepad++
jogos:
  - nome: teste
    steam_id: 480
    processo: notepad
biblioteca:
  particao: criar
  tamanho: 4G
EOF

log "preparando a WPSETUP (a primeira vez exporta a imagem: ~10 min)"
REUSE=()
[ "${WINPLAY_VM_REUSE:-0}" = 1 ] && REUSE=(--reutilizar)
(cd "$ROOT" && cargo run -q -p winplay-core --example vm_payload -- \
    "$DIR/winplay.yaml" "$ID" "$DIR" --tem-games "${REUSE[@]}")

# --- Imagens de cada partição, sem root
log "criando os sistemas de arquivos"
rm -f "$DIR"/part-*.img "$DIR/disk.img"
truncate -s "${SETUP_MB}M" "$DIR/part-setup.img"
mkfs.fat -F 32 -n WPSETUP "$DIR/part-setup.img" >/dev/null
MTOOLS_SKIP_CHECK=1 mcopy -s -i "$DIR/part-setup.img" "$DIR"/wpsetup/* ::/
MTOOLS_SKIP_CHECK=1 mcopy -i "$DIR/part-setup.img" "$(marker setup "$U_SETUP")" ::/winplay.marker

truncate -s "${ESP_MB}M" "$DIR/part-esp.img"
mkfs.fat -F 32 -n ESP "$DIR/part-esp.img" >/dev/null
MTOOLS_SKIP_CHECK=1 mcopy -i "$DIR/part-esp.img" "$(marker esp "$U_ESP")" ::/winplay.marker

truncate -s "${TARGET_MB}M" "$DIR/part-target.img"
mkfs.ntfs -F -Q -L GAMEWIN -p "$S_TARGET" -H 255 -S 63 "$DIR/part-target.img" >/dev/null
ntfscp -q "$DIR/part-target.img" "$(marker target "$U_TARGET")" winplay.marker

truncate -s "${GAMES_MB}M" "$DIR/part-games.img"
mkfs.ntfs -F -Q -L GAMES -p "$S_GAMES" -H 255 -S 63 "$DIR/part-games.img" >/dev/null
ntfscp -q "$DIR/part-games.img" "$(marker games "$U_GAMES")" winplay.marker

# --- Disco GPT com os PARTUUIDs dos marcadores
log "montando o disco virtual ($((DISK_MB / 1024)) GiB, esparso)"
truncate -s "${DISK_MB}M" "$DIR/disk.img"
sgdisk --clear \
    -n 1:$S_SETUP:+${SETUP_MB}M -t 1:0700 -u 1:"$U_SETUP" -c 1:WPSETUP \
    -n 2:$S_ESP:+${ESP_MB}M -t 2:EF00 -u 2:"$U_ESP" -c 2:ESP \
    -n 3:$S_MSR:+${MSR_MB}M -t 3:0C01 -u 3:"$U_MSR" -c 3:MSR \
    -n 4:$S_TARGET:+${TARGET_MB}M -t 4:0700 -u 4:"$U_TARGET" -c 4:GAMEWIN \
    -n 5:$S_GAMES:+${GAMES_MB}M -t 5:0700 -u 5:"$U_GAMES" -c 5:GAMES \
    "$DIR/disk.img" >/dev/null
# O sgdisk já saiu com código 0 sem gravar nada (com -q); confere a tabela.
[ "$(sgdisk -p "$DIR/disk.img" | grep -cE '^ +[0-9]+ ')" = 5 ] || { echo "a tabela GPT não foi gravada" >&2; exit 1; }
for p in setup:$S_SETUP esp:$S_ESP target:$S_TARGET games:$S_GAMES; do
    dd if="$DIR/part-${p%%:*}.img" of="$DIR/disk.img" bs=4M seek=$((${p##*:} * 512)) \
        oflag=seek_bytes conv=notrunc,sparse status=none
done
rm -f "$DIR"/part-*.img

# --- TPM e NVRAM
rm -rf "$DIR/tpm" "$DIR/shots"; mkdir -p "$DIR/tpm" "$DIR/shots"
cp "$OVMF_VARS" "$DIR/vars.fd"

status() { # imprime o status.json da WPSETUP, se houver
    MTOOLS_SKIP_CHECK=1 mcopy -n -i "$DIR/disk.img@@$((S_SETUP * 512))" ::winplay/status.json - 2>/dev/null | tr -d '\r' || true
}
pull_logs() {
    rm -rf "$DIR/logs"; mkdir -p "$DIR/logs"
    MTOOLS_SKIP_CHECK=1 mcopy -n -s -i "$DIR/disk.img@@$((S_SETUP * 512))" ::winplay/logs/ "$DIR/logs/" 2>/dev/null || true
}

# No produto, o WinPE roda uma vez só, pelo BootNext que o Linux agenda. Na VM não
# há Linux: a opção de boot automática do OVMF pega o primeiro \EFI\BOOT\BOOTX64.EFI
# do disco, que é o da WPSETUP. Depois que o deploy grava "aplicado", o loader da
# WPSETUP é renomeado na imagem, e o firmware passa a achar o do Windows na ESP.
disable_setup_loader() {
    MTOOLS_SKIP_CHECK=1 mren -i "$DIR/disk.img@@$((S_SETUP * 512))" ::/efi/boot/bootx64.efi ::/efi/boot/bootx64.off 2>/dev/null || true
}

boot=0
while [ $boot -lt "$BOOTS" ]; do
    boot=$((boot + 1))
    swtpm socket --tpmstate dir="$DIR/tpm" --ctrl type=unixio,path="$DIR/tpm/sock" --tpm2 --daemon
    log "boot $boot"
    qemu-system-x86_64 -enable-kvm -machine q35,smm=on -cpu host -smp 4 -m "$MEM" \
        -drive if=pflash,format=raw,unit=0,readonly=on,file="$OVMF_CODE" \
        -drive if=pflash,format=raw,unit=1,file="$DIR/vars.fd" \
        -chardev socket,id=chrtpm,path="$DIR/tpm/sock" -tpmdev emulator,id=tpm0,chardev=chrtpm \
        -device tpm-tis,tpmdev=tpm0 \
        -drive file="$DIR/disk.img",format=raw,if=none,id=d0,cache=unsafe \
        -device nvme,drive=d0,serial=WINPLAYVM0001 \
        -nic user,model=e1000e -rtc base=utc \
        -display none -monitor unix:"$DIR/monitor.sock",server,nowait \
        -no-reboot || true
    pkill -f "swtpm socket --tpmstate dir=$DIR/tpm" || true
    # O PowerShell grava JSON com espaços e quebras de linha; compara sem eles.
    s=$(status | tr -d ' \t\n\r' | sed 's/^\xef\xbb\xbf//')
    log "status: ${s:-(nenhum)}"
    case "$s" in
        *'"fase":"aplicado"'*) disable_setup_loader ;;
    esac
    case "$s" in
        *'"fase":"provisionado"'*) pull_logs; log "OK: Windows instalado e provisionado. Logs em $DIR/logs"; exit 0 ;;
        *'"fase":"erro"'*) pull_logs; log "FALHA: o Windows gravou erro. Logs em $DIR/logs"; exit 1 ;;
    esac
done
pull_logs
log "FALHA: $BOOTS boots sem terminar. Logs em $DIR/logs"
exit 1
