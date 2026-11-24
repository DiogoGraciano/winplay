<#
  winplay - update-guard.ps1 (spec 8.2, passo 10)

  Tarefa `winplay-update-guard`: roda como SYSTEM no boot e a cada 15 minutos.
  Se ha reinicio pendente de atualizacao (so por existencia de chaves de registro,
  sem ler texto), agenda o proximo boot no Windows (equivalente a um BootNext) e cria
  C:\winplay\update-reboot, para que o reinicio termine a atualizacao em vez de cair
  no Linux no meio dela. Quem volta ao Linux depois e o launcher.ps1 (secao 8.3).

  Idempotente e silencioso: sem reinicio pendente, nao faz nada e nao escreve no log.
  Windows PowerShell 5.1. UTF-8 COM BOM (nao remova).
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$Raiz = 'C:\winplay'
$ArqLog = Join-Path $Raiz 'logs\update-guard.log'
$ArqMarca = Join-Path $Raiz 'update-reboot'
$Utf8SemBom = New-Object System.Text.UTF8Encoding($false)

function Write-Log {
    param([string]$Mensagem)
    try {
        $dir = Split-Path -Parent $ArqLog
        if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
        # Rotacao simples: passou de 256 KB, o log atual vira .1 (o .1 anterior e descartado).
        if ((Test-Path -LiteralPath $ArqLog) -and ((Get-Item -LiteralPath $ArqLog).Length -gt 262144)) {
            Move-Item -LiteralPath $ArqLog -Destination ($ArqLog + '.1') -Force
        }
        $linha = '{0} {1}' -f (Get-Date).ToString('yyyy-MM-dd HH:mm:ss'), $Mensagem
        [System.IO.File]::AppendAllText($ArqLog, $linha + [Environment]::NewLine, $Utf8SemBom)
    }
    catch { $null = $_ }
}

try {
    $pendente = (Test-Path -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired') -or
    (Test-Path -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending')
    if (-not $pendente) { exit 0 }

    $primeiraVez = -not (Test-Path -LiteralPath $ArqMarca)

    # bcdedit /set {fwbootmgr} bootsequence {bootmgr}: so codigo de saida, sem interpretar texto.
    $proc = Start-Process -FilePath 'bcdedit.exe' -ArgumentList '/set {fwbootmgr} bootsequence {bootmgr}' -WindowStyle Hidden -PassThru -Wait
    $codigo = [int]$proc.ExitCode
    if ($codigo -ne 0) {
        Write-Log ('bcdedit bootsequence falhou (codigo ' + $codigo + ').')
        exit 1
    }

    if ($primeiraVez) {
        [System.IO.File]::WriteAllText($ArqMarca, (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'), $Utf8SemBom)
        # O launcher roda sem elevacao e precisa apagar este arquivo: garante Modify para Users (S-1-5-32-545).
        $acl = Get-Acl -LiteralPath $ArqMarca
        $usuarios = New-Object System.Security.Principal.SecurityIdentifier('S-1-5-32-545')
        $regra = New-Object System.Security.AccessControl.FileSystemAccessRule($usuarios, 'Modify', 'Allow')
        $acl.AddAccessRule($regra)
        Set-Acl -LiteralPath $ArqMarca -AclObject $acl
        Write-Log 'Reinicio de atualizacao pendente: proximo boot agendado no Windows; update-reboot criado.'
    }
    exit 0
}
catch {
    Write-Log ('ERRO: ' + $_.Exception.Message)
    exit 1
}
