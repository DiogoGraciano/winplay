<#
  winplay - launcher.ps1 (spec 8.3)

  Tarefa agendada `winplay-launcher`: roda a cada logon do usuario, SEM elevacao.
  Windows PowerShell 5.1. UTF-8 COM BOM (nao remova).

  1. Volta depois de atualizacao: return-pending + update-reboot => vai direto ao aviso de retorno.
  2. Le <canal>session.json; sem arquivo ou vencido => sessao manual, nao faz nada.
  3. Apaga o session.json, abre o jogo pela Steam, espera o processo e, ao fechar, avisa
     "Voltando ao Linux em 30 s" com botao Cancelar e executa shutdown /r /t 30.
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$script:Raiz = 'C:\winplay'
$script:ArqLog = Join-Path $script:Raiz 'logs\launcher.log'
$script:ArqRetorno = Join-Path $script:Raiz 'return-pending'
$script:ArqAtualizacao = Join-Path $script:Raiz 'update-reboot'
$script:Utf8SemBom = New-Object System.Text.UTF8Encoding($false)

function Write-Log {
    param([string]$Mensagem)
    try {
        $dir = Split-Path -Parent $script:ArqLog
        if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
        if ((Test-Path -LiteralPath $script:ArqLog) -and ((Get-Item -LiteralPath $script:ArqLog).Length -gt 262144)) {
            Move-Item -LiteralPath $script:ArqLog -Destination ($script:ArqLog + '.1') -Force
        }
        $linha = '{0} {1}' -f (Get-Date).ToString('yyyy-MM-dd HH:mm:ss'), $Mensagem
        [System.IO.File]::AppendAllText($script:ArqLog, $linha + [Environment]::NewLine, $script:Utf8SemBom)
    }
    catch { $null = $_ }
}

function Get-Opt {
    param($Objeto, [string]$Nome, $Padrao = $null)
    if ($null -eq $Objeto) { return $Padrao }
    $p = $Objeto.PSObject.Properties[$Nome]
    if ($null -eq $p -or $null -eq $p.Value) { return $Padrao }
    return $p.Value
}

function Remove-ArquivoSeExiste {
    # Devolve $true se o arquivo nao existe mais ao final.
    param([string]$Caminho)
    try {
        if (Test-Path -LiteralPath $Caminho) { Remove-Item -LiteralPath $Caminho -Force -ErrorAction Stop }
        return $true
    }
    catch {
        Write-Log ('Nao foi possivel apagar ' + $Caminho + ': ' + $_.Exception.Message)
        return -not (Test-Path -LiteralPath $Caminho)
    }
}

function Test-ProcessoAtivo {
    param([string]$Nome)
    return (@(Get-Process -Name $Nome -ErrorAction SilentlyContinue).Count -gt 0)
}

function Show-AvisoDeRetorno {
    # Escreve return-pending, agenda shutdown /r /t 30 e mostra o aviso com o botao Cancelar.
    try { [System.IO.File]::WriteAllText($script:ArqRetorno, (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'), $script:Utf8SemBom) }
    catch { Write-Log ('Falha ao gravar return-pending: ' + $_.Exception.Message) }

    & shutdown.exe /r /t 30 /c 'winplay: voltando ao Linux'
    if ($LASTEXITCODE -ne 0) {
        Write-Log ('shutdown /r /t 30 falhou (codigo ' + $LASTEXITCODE + ').')
        $null = Remove-ArquivoSeExiste $script:ArqRetorno
        return
    }
    Write-Log 'Retorno ao Linux agendado em 30 s.'

    $cancelado = $false
    try {
        Add-Type -AssemblyName System.Windows.Forms
        Add-Type -AssemblyName System.Drawing
        [System.Windows.Forms.Application]::EnableVisualStyles()

        $form = New-Object System.Windows.Forms.Form
        $form.Text = 'winplay'
        $form.StartPosition = 'CenterScreen'
        $form.FormBorderStyle = 'FixedDialog'
        $form.ControlBox = $false
        $form.MaximizeBox = $false
        $form.MinimizeBox = $false
        $form.TopMost = $true
        $form.ShowInTaskbar = $true
        $form.ClientSize = New-Object System.Drawing.Size(360, 120)

        $rotulo = New-Object System.Windows.Forms.Label
        $rotulo.AutoSize = $false
        $rotulo.TextAlign = 'MiddleCenter'
        $rotulo.Font = New-Object System.Drawing.Font('Segoe UI', 12)
        $rotulo.SetBounds(10, 12, 340, 40)
        $form.Controls.Add($rotulo)

        $botao = New-Object System.Windows.Forms.Button
        $botao.Text = 'Cancelar'
        $botao.SetBounds(130, 68, 100, 32)
        $form.Controls.Add($botao)
        $form.CancelButton = $botao

        $estado = [pscustomobject]@{ Restante = 30; Cancelado = $false }
        $rotulo.Text = 'Voltando ao Linux em 30 s'

        $timer = New-Object System.Windows.Forms.Timer
        $timer.Interval = 1000
        $timer.Add_Tick({
                $estado.Restante = $estado.Restante - 1
                if ($estado.Restante -le 0) { $timer.Stop(); $form.Close() }
                else { $rotulo.Text = ('Voltando ao Linux em ' + $estado.Restante + ' s') }
            })
        $botao.Add_Click({ $estado.Cancelado = $true; $timer.Stop(); $form.Close() })

        $timer.Start()
        [void]$form.ShowDialog()
        $timer.Dispose()
        $cancelado = $estado.Cancelado
        $form.Dispose()
    }
    catch {
        # Sem interface (ou falha do WinForms): o shutdown ja esta agendado, segue sem o aviso.
        Write-Log ('Aviso de retorno indisponivel: ' + $_.Exception.Message)
    }

    if ($cancelado) {
        & shutdown.exe /a
        Write-Log ('Retorno cancelado pelo usuario (shutdown /a: codigo ' + $LASTEXITCODE + ').')
        $null = Remove-ArquivoSeExiste $script:ArqRetorno
    }
}

# --- Instancia unica ---------------------------------------------------------
$mutex = New-Object System.Threading.Mutex($false, 'Local\winplay-launcher')
$temMutex = $false
try { $temMutex = $mutex.WaitOne(0) }
catch [System.Threading.AbandonedMutexException] { $temMutex = $true }
if (-not $temMutex) { exit 0 }

try {
    Write-Log '--- launcher iniciado ---'

    # --- Volta depois de atualizacao (spec 8.3) ---
    $temRetorno = Test-Path -LiteralPath $script:ArqRetorno
    $temAtualizacao = Test-Path -LiteralPath $script:ArqAtualizacao
    if ($temRetorno -and $temAtualizacao) {
        Write-Log 'Boot de atualizacao agendado pelo update-guard depois de uma sessao: voltando ao Linux.'
        $null = Remove-ArquivoSeExiste $script:ArqRetorno
        $null = Remove-ArquivoSeExiste $script:ArqAtualizacao
        Show-AvisoDeRetorno
        exit 0
    }
    if ($temRetorno) { $null = Remove-ArquivoSeExiste $script:ArqRetorno }
    if ($temAtualizacao) { $null = Remove-ArquivoSeExiste $script:ArqAtualizacao }

    # --- Configuracao ---
    $cfg = Get-Content -LiteralPath (Join-Path $script:Raiz 'winplay.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $canal = [string](Get-Opt $cfg 'canal' 'C:\winplay\')
    $validade = 1800
    try { $validade = [int](Get-Opt (Get-Opt $cfg 'sessao' $null) 'validade_segundos' 1800) } catch { $validade = 1800 }
    if ($validade -le 0) { $validade = 1800 }

    # --- Passo 1: session.json ---
    $arqSessao = Join-Path $canal 'session.json'
    if (-not (Test-Path -LiteralPath $arqSessao)) {
        Write-Log 'Sem session.json: sessao manual.'
        exit 0
    }
    $sessao = $null
    try { $sessao = Get-Content -LiteralPath $arqSessao -Raw -Encoding UTF8 | ConvertFrom-Json }
    catch {
        Write-Log ('session.json ilegivel: ' + $_.Exception.Message)
        $null = Remove-ArquivoSeExiste $arqSessao
        exit 0
    }
    $criadoEmTexto = [string](Get-Opt $sessao 'criado_em' '')
    $criadoEm = [DateTimeOffset]::MinValue
    $dataOk = [DateTimeOffset]::TryParse($criadoEmTexto, [System.Globalization.CultureInfo]::InvariantCulture,
        [System.Globalization.DateTimeStyles]::AssumeUniversal, [ref]$criadoEm)
    if (-not $dataOk) {
        Write-Log 'session.json sem criado_em valido: ignorado.'
        $null = Remove-ArquivoSeExiste $arqSessao
        exit 0
    }
    $idade = ([DateTimeOffset]::UtcNow - $criadoEm).TotalSeconds
    if ($idade -gt $validade) {
        Write-Log ('Sessao vencida (' + [int]$idade + ' s, validade ' + $validade + ' s): ignorada.')
        exit 0
    }
    if ($idade -lt -600) {
        Write-Log ('Sessao com data no futuro (' + [int]$idade + ' s): relogio fora de sincronia; ignorada.')
        exit 0
    }

    $jogo = [string](Get-Opt $sessao 'jogo' '')
    $processo = ([string](Get-Opt $sessao 'processo' '')).Trim()
    if ($processo -like '*.exe') { $processo = $processo.Substring(0, $processo.Length - 4) }
    $steamId = [uint32]0
    $idOk = [uint32]::TryParse([string](Get-Opt $sessao 'steam_id' ''), [ref]$steamId)
    if (-not $idOk -or $steamId -eq 0 -or $processo -notmatch '^[A-Za-z0-9_. -]+$') {
        Write-Log 'session.json com steam_id ou processo invalido: ignorado.'
        $null = Remove-ArquivoSeExiste $arqSessao
        exit 0
    }
    Write-Log ('Sessao valida: jogo=' + $jogo + ' steam_id=' + $steamId + ' processo=' + $processo)

    # --- Passo 2: apaga o session.json antes de abrir o jogo (evita laco se o PC reiniciar) ---
    if (-not (Remove-ArquivoSeExiste $arqSessao)) {
        Write-Log 'Nao consegui apagar o session.json; abortando para nao entrar em laco.'
        exit 0
    }

    # --- Passo 3: abre o jogo ---
    Start-Process ('steam://rungameid/' + $steamId)

    # --- Passo 4: espera o processo (ate 10 min: atualizacao e BattlEye) e depois o fim dele ---
    $limite = (Get-Date).AddMinutes(10)
    while (-not (Test-ProcessoAtivo $processo) -and (Get-Date) -lt $limite) { Start-Sleep -Seconds 2 }
    if (-not (Test-ProcessoAtivo $processo)) {
        Write-Log ('O processo ' + $processo + ' nao apareceu em 10 minutos; ficando no Windows.')
        exit 0
    }
    Write-Log ('Processo ' + $processo + ' em execucao.')
    do {
        Get-Process -Name $processo -ErrorAction SilentlyContinue | Wait-Process -ErrorAction SilentlyContinue
        # --- Passo 5: espera 10 s (o jogo as vezes relanca no lobby) e confere de novo ---
        Start-Sleep -Seconds 10
    } while (Test-ProcessoAtivo $processo)
    Write-Log ('Processo ' + $processo + ' encerrado.')

    # --- Passo 6 ---
    Show-AvisoDeRetorno
}
catch {
    Write-Log ('ERRO: ' + $_.Exception.Message)
}
finally {
    try { $mutex.ReleaseMutex() } catch { $null = $_ }
}
