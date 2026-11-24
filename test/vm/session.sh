#!/usr/bin/env bash
# Teste em VM da sessão de jogo (marco M3), do lado Windows. Roda depois do
# test/vm/run.sh, sobre o Windows que ele instalou.
#
# 1. Grava winplay/session.json na GAMES dentro da imagem, como o `winplay play`
#    faria (o "jogo" é o Bloco de Notas). Precisa de root só para montar a GAMES.
# 2. Dá boot. O autologon entra, o launcher.ps1 lê a sessão e espera o processo.
# 3. O script abre e fecha o Bloco de Notas pelo teclado virtual.
# 4. O launcher mostra o aviso de 30 s e reinicia. Com -no-reboot, o QEMU sai:
#    esse é o sinal de que o Windows voltaria para o Linux.
#
# Uso: test/vm/session.sh [diretório]   (o sudo pede a senha para o losetup/mount)
set -euo pipefail
DIR=${1:-$HOME/.cache/winplay-vm}
MEM=${WINPLAY_VM_MEM:-4096}
OVMF_CODE=${OVMF_CODE:-/usr/share/edk2/x64/OVMF_CODE.4m.fd}
HERE=$(cd "$(dirname "$0")" && pwd)
SUDO=${SUDO:-sudo}
log() { printf '[%(%H:%M:%S)T] %s\n' -1 "$*"; }

[ -f "$DIR/disk.img" ] || { echo "rode o test/vm/run.sh antes" >&2; exit 1; }
part() { # número -> "início tamanho" em setores
    sgdisk -i "$1" "$DIR/disk.img" | awk '/First sector/{f=$3} /Last sector/{l=$3} END{print f, l-f+1}'
}
with_ntfs() { # número da partição, comando a rodar com a raiz montada em $MNT
    local start size loop
    read -r start size < <(part "$1")
    loop=$($SUDO losetup --find --show --offset $((start * 512)) --sizelimit $((size * 512)) "$DIR/disk.img")
    MNT=$(mktemp -d)
    $SUDO mount -t ntfs3 "$loop" "$MNT"
    "${@:2}"
    $SUDO umount "$MNT"
    $SUDO losetup -d "$loop"
    rmdir "$MNT"
}

# O launcher.ps1 do repositório vai para C:\winplay (a VM pode ter sido gerada antes).
log "atualizando o launcher.ps1 na GAMEWIN (partição 4)"
update_launcher() { $SUDO cp "$HERE/../../templates/windows/launcher.ps1" "$MNT/winplay/launcher.ps1"; }
with_ntfs 4 update_launcher

log "gravando a sessão na GAMES (partição 5)"
write_session() {
    $SUDO mkdir -p "$MNT/winplay"
    printf '{"jogo":"teste","steam_id":480,"processo":"notepad","criado_em":"%s"}' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" |
        $SUDO tee "$MNT/winplay/session.json" >/dev/null
}
with_ntfs 5 write_session

swtpm socket --tpmstate dir="$DIR/tpm" --ctrl type=unixio,path="$DIR/tpm/sock" --tpm2 --daemon
log "boot no Windows instalado"
qemu-system-x86_64 -enable-kvm -machine q35,smm=on -cpu host -smp 4 -m "$MEM" \
    -drive if=pflash,format=raw,unit=0,readonly=on,file="$OVMF_CODE" \
    -drive if=pflash,format=raw,unit=1,file="$DIR/vars.fd" \
    -chardev socket,id=chrtpm,path="$DIR/tpm/sock" -tpmdev emulator,id=tpm0,chardev=chrtpm \
    -device tpm-tis,tpmdev=tpm0 \
    -drive file="$DIR/disk.img",format=raw,if=none,id=d0,cache=unsafe \
    -device nvme,drive=d0,serial=WINPLAYVM0001 \
    -nic user,model=e1000e -rtc base=utc \
    -display none -monitor unix:"$DIR/monitor.sock",server,nowait \
    -no-reboot &
QEMU=$!

keys() { # envia teclas pelo monitor do QEMU
    python3 -I - "$DIR/monitor.sock" "$@" <<'EOF'
import socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.settimeout(0.3)
for k in sys.argv[2:]:
    s.sendall(f"sendkey {k}\n".encode()); time.sleep(0.15)
    try: s.recv(65536)
    except OSError: pass
EOF
}

log "esperando o autologon e o launcher (90 s)"
sleep 90
"$HERE/shot.sh" "$DIR" "$DIR/shots/sessao-1-logon.png" >/dev/null
log "abrindo o Bloco de Notas (o \"jogo\")"
keys meta_l-r; sleep 2; keys n o t e p a d ret
sleep 20
"$HERE/shot.sh" "$DIR" "$DIR/shots/sessao-2-jogo.png" >/dev/null
log "fechando o \"jogo\""
keys alt-f4
log "esperando o aviso de volta e o reinício (até 3 min)"
for i in $(seq 1 36); do
    sleep 5
    if ! kill -0 "$QEMU" 2>/dev/null; then
        pkill -f "swtpm socket --tpmstate dir=$DIR/tpm" || true
        log "OK: o Windows reiniciou sozinho depois que o jogo fechou (voltaria ao Linux)"
        exit 0
    fi
    [ "$i" = 6 ] && "$HERE/shot.sh" "$DIR" "$DIR/shots/sessao-3-aviso.png" >/dev/null
done
"$HERE/shot.sh" "$DIR" "$DIR/shots/sessao-falha.png" >/dev/null
kill "$QEMU" || true
pkill -f "swtpm socket --tpmstate dir=$DIR/tpm" || true
log "FALHA: o Windows não reiniciou em 3 minutos; veja $DIR/shots"
exit 1
