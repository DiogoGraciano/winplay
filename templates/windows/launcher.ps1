<#
  winplay - launcher.ps1 (spec 8.3)

  Tarefa agendada `winplay-launcher`: roda a cada logon do usuario, SEM elevacao.
  Windows PowerShell 5.1. UTF-8 COM BOM (nao remova).

  1. Volta depois de atualizacao: return-pending + update-reboot => vai direto ao aviso de retorno.
  2. Le <canal>session.json; sem arquivo ou vencido => sessao manual, nao faz nada.
  3. Apaga o session.json, abre o jogo pela Steam, espera o processo e, ao fechar, avisa
     "Voltando ao Linux em 30 s" com botao Cancelar e depois reinicia.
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

# Registra <unidade>:\SteamLibrary no libraryfolders.vdf da Steam, com a Steam fechada,
# para ela achar os jogos baixados pelo Linux (spec, secao 10). (a validar no M4)
function Register-BibliotecaSteam {
    param([string]$Canal)
    $raiz = [System.IO.Path]::GetPathRoot($Canal)
    if (-not $raiz) { $raiz = 'G:\' }
    $biblioteca = Join-Path $raiz 'SteamLibrary'
    if (-not (Test-Path -LiteralPath $biblioteca)) { return }
    $steamDir = $null
    foreach ($chave in @('HKCU:\Software\Valve\Steam', 'HKLM:\SOFTWARE\WOW6432Node\Valve\Steam')) {
        try {
            $p = Get-ItemProperty -LiteralPath $chave -ErrorAction Stop
            if ($p.PSObject.Properties['SteamPath']) { $steamDir = [string]$p.SteamPath }
            elseif ($p.PSObject.Properties['InstallPath']) { $steamDir = [string]$p.InstallPath }
        } catch { }
        if ($steamDir) { break }
    }
    if (-not $steamDir) { Write-Log 'Steam nao encontrada; biblioteca nao registrada.'; return }
    $steamDir = $steamDir -replace '/', '\'
    $vdf = Join-Path $steamDir 'steamapps\libraryfolders.vdf'
    if (-not (Test-Path -LiteralPath $vdf)) {
        Write-Log 'libraryfolders.vdf ausente (a Steam nunca abriu); biblioteca nao registrada.'
        return
    }
    $escapado = $biblioteca.Replace('\', '\\')
    $texto = [System.IO.File]::ReadAllText($vdf)
    if ($texto.IndexOf('"' + $escapado + '"', [StringComparison]::OrdinalIgnoreCase) -ge 0) { return }
    # A Steam regrava o arquivo ao sair: precisa estar fechada antes da edicao.
    if (Get-Process -Name steam -ErrorAction SilentlyContinue) {
        Start-Process -FilePath (Join-Path $steamDir 'steam.exe') -ArgumentList '-shutdown'
        $limite = (Get-Date).AddSeconds(60)
        while ((Get-Process -Name steam -ErrorAction SilentlyContinue) -and (Get-Date) -lt $limite) { Start-Sleep -Seconds 2 }
        if (Get-Process -Name steam -ErrorAction SilentlyContinue) {
            Write-Log 'A Steam nao fechou em 60 s; biblioteca nao registrada.'
            return
        }
        $texto = [System.IO.File]::ReadAllText($vdf)
    }
    $proximo = 0
    foreach ($m in [regex]::Matches($texto, '(?m)^\t"(\d+)"\s*$')) {
        $n = [int]$m.Groups[1].Value
        if ($n -ge $proximo) { $proximo = $n + 1 }
    }
    $fim = $texto.LastIndexOf('}')
    if ($fim -lt 0) { Write-Log 'libraryfolders.vdf em formato inesperado; biblioteca nao registrada.'; return }
    $nl = "`n"
    if ($texto.Contains("`r`n")) { $nl = "`r`n" }
    $t = "`t"
    $q = '"'
    $entrada = $t + $q + $proximo + $q + $nl + $t + '{' + $nl +
        $t + $t + '"path"' + $t + $t + $q + $escapado + $q + $nl +
        $t + $t + '"label"' + $t + $t + '""' + $nl +
        $t + $t + '"contentid"' + $t + $t + '"0"' + $nl +
        $t + $t + '"totalsize"' + $t + $t + '"0"' + $nl +
        $t + $t + '"apps"' + $nl + $t + $t + '{' + $nl + $t + $t + '}' + $nl +
        $t + '}' + $nl
    Copy-Item -LiteralPath $vdf -Destination ($vdf + '.winplay.bak') -Force
    [System.IO.File]::WriteAllText($vdf, $texto.Substring(0, $fim) + $entrada + $texto.Substring($fim),
        (New-Object System.Text.UTF8Encoding $false))
    Write-Log ('Biblioteca ' + $biblioteca + ' registrada na Steam (indice ' + $proximo + ').')
}

function Show-AvisoDeRetorno {
    # Escreve return-pending e mostra o aviso de 30 s com o botao Cancelar; no fim, reinicia.
    # A contagem e do proprio aviso: um "shutdown /r /t 30" faria o Windows mostrar o aviso
    # dele por cima e esconder o Cancelar (visto no teste em VM).
    try { [System.IO.File]::WriteAllText($script:ArqRetorno, (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'), $script:Utf8SemBom) }
    catch { Write-Log ('Falha ao gravar return-pending: ' + $_.Exception.Message) }

    $cancelado = $false
    $mostrado = $false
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
        $mostrado = $true
    }
    catch {
        Write-Log ('Aviso de retorno indisponivel: ' + $_.Exception.Message)
    }

    if ($cancelado) {
        Write-Log 'Retorno cancelado pelo usuario.'
        $null = Remove-ArquivoSeExiste $script:ArqRetorno
        return
    }
    # Sem o aviso (falha do WinForms), o PC volta mesmo assim, com o aviso do sistema.
    $espera = 0
    if (-not $mostrado) { $espera = 30 }
    & shutdown.exe /r /t $espera /c 'winplay: voltando ao Linux'
    if ($LASTEXITCODE -ne 0) {
        Write-Log ('shutdown /r falhou (codigo ' + $LASTEXITCODE + ').')
        $null = Remove-ArquivoSeExiste $script:ArqRetorno
        return
    }
    Write-Log ('Voltando ao Linux (shutdown /r /t ' + $espera + ').')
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

    # --- Biblioteca compartilhada: a Steam precisa conhecer <unidade>:\SteamLibrary ---
    if ([bool](Get-Opt $cfg 'tem_games' $false)) {
        try { Register-BibliotecaSteam -Canal $canal }
        catch { Write-Log ('Falha ao registrar a biblioteca: ' + $_.Exception.Message) }
    }

    # --- Passo 3: abre o jogo ---
    # Sem a Steam instalada (ou sem o protocolo steam:// registrado) isto falha; o
    # launcher segue esperando o processo, que pode ser aberto a mao.
    try { Start-Process ('steam://rungameid/' + $steamId) }
    catch { Write-Log ('Nao foi possivel abrir steam://rungameid/' + $steamId + ': ' + $_.Exception.Message) }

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
