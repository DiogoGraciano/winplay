<#
  winplay - provision.ps1 (spec 8.2)

  Roda no primeiro logon (FirstLogonCommands), como o usuario criado, elevado,
  e de novo pela tarefa `winplay-provision-resume` depois de reinicios.
  Windows PowerShell 5.1. Este arquivo e UTF-8 COM BOM (o 5.1 le UTF-8 sem BOM
  como ANSI e estraga os acentos). Nao remova o BOM.

  Dados de entrada: C:\winplay\winplay.json (nenhum valor e interpolado aqui).
  Status/logs durante a instalacao: <WPSETUP>\winplay\status.json e \logs\.
  Nunca registra senhas nem o conteudo do unattend ou dos arquivos de segredo.
#>
Set-StrictMode -Version Latest
# O 'Stop' vale dentro do try de cada etapa (Invoke-Etapa); fora dela, o script
# trata os erros explicitamente.
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

$script:Raiz        = 'C:\winplay'
$script:DirLogs     = Join-Path $script:Raiz 'logs'
$script:ArqLog      = Join-Path $script:DirLogs 'provision.log'
$script:ArqEstado   = Join-Path $script:Raiz 'provision-state.json'
$script:ArqConfig   = Join-Path $script:Raiz 'winplay.json'
$script:DirSegredos = Join-Path $script:Raiz 'secret'
$script:Utf8SemBom  = New-Object System.Text.UTF8Encoding($false)
$script:Cfg         = $null
$script:IdInstalacao = ''
$script:DirSetup    = $null
$script:UltimaBuscaSetup = [datetime]::MinValue
$script:Resultados  = [ordered]@{}
$script:Estado      = @{ concluidas = @(); reinicios = 0; appsFeitos = @(); appsFalhas = @() }
$script:FalhaParcial = $null
$script:LsaCarregado = $false

# ---------------------------------------------------------------------------
# Utilitarios
# ---------------------------------------------------------------------------

function Write-Log {
    param([string]$Mensagem)
    try {
        if (-not (Test-Path -LiteralPath $script:DirLogs)) {
            New-Item -ItemType Directory -Path $script:DirLogs -Force | Out-Null
        }
        $linha = '{0} {1}' -f (Get-Date).ToString('yyyy-MM-dd HH:mm:ss'), $Mensagem
        [System.IO.File]::AppendAllText($script:ArqLog, $linha + [Environment]::NewLine, $script:Utf8SemBom)
    }
    catch { $null = $_ }
}

function Write-ArquivoUtf8 {
    # UTF-8 SEM BOM, via arquivo temporario + Move-Item (o Linux nunca le um arquivo pela metade).
    param([string]$Caminho, [string]$Texto)
    $tmp = $Caminho + '.tmp'
    [System.IO.File]::WriteAllText($tmp, $Texto, $script:Utf8SemBom)
    Move-Item -LiteralPath $tmp -Destination $Caminho -Force
}

function Get-Opt {
    # Le uma propriedade opcional de um objeto do ConvertFrom-Json (compativel com StrictMode).
    param($Objeto, [string]$Nome, $Padrao = $null)
    if ($null -eq $Objeto) { return $Padrao }
    $p = $Objeto.PSObject.Properties[$Nome]
    if ($null -eq $p -or $null -eq $p.Value) { return $Padrao }
    return $p.Value
}

function Get-AgoraUtc {
    return (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
}

function Invoke-Native {
    # Executa um programa e devolve o codigo de saida e o texto (apenas para log).
    # Nao usa redirecionamento 2>&1 do PowerShell: no 5.1, com ErrorActionPreference
    # 'Stop', o stderr de programas nativos vira excecao.
    param([string]$Arquivo, [string]$Argumentos = '', [int]$TimeoutSegundos = 600)
    $id = [guid]::NewGuid().ToString('N')
    $arqOut = Join-Path $env:TEMP ('winplay-out-' + $id + '.txt')
    $arqErr = Join-Path $env:TEMP ('winplay-err-' + $id + '.txt')
    try {
        $param = @{
            FilePath               = $Arquivo
            PassThru               = $true
            WindowStyle            = 'Hidden'
            RedirectStandardOutput = $arqOut
            RedirectStandardError  = $arqErr
        }
        if ($Argumentos) { $param['ArgumentList'] = $Argumentos }
        $proc = Start-Process @param
        $null = $proc.Handle   # garante que o ExitCode fique disponivel
        if (-not $proc.WaitForExit($TimeoutSegundos * 1000)) {
            try { $proc.Kill() } catch { $null = $_ }
            return [pscustomobject]@{ Codigo = -1; Saida = 'tempo esgotado'; TempoEsgotado = $true }
        }
        $proc.WaitForExit()
        $texto = ''
        foreach ($f in @($arqOut, $arqErr)) {
            if (Test-Path -LiteralPath $f) { $texto += [System.IO.File]::ReadAllText($f) }
        }
        return [pscustomobject]@{ Codigo = [int]$proc.ExitCode; Saida = $texto; TempoEsgotado = $false }
    }
    finally {
        Remove-Item -LiteralPath $arqOut, $arqErr -Force -ErrorAction SilentlyContinue
    }
}

function Get-FimDoTexto {
    param([string]$Texto, [int]$Max = 600)
    if ($null -eq $Texto) { return '' }
    $t = $Texto.Trim()
    if ($t.Length -gt $Max) { $t = $t.Substring($t.Length - $Max) }
    return ($t -replace '\s+', ' ')
}

function ConvertTo-CodigoSemSinal {
    param([int64]$Codigo)
    return [uint32]($Codigo -band 0xFFFFFFFFL)
}

function Set-FalhaParcial {
    # Uma etapa que termina sem excecao, mas com algo que falhou, chama isto.
    param([string]$Mensagem)
    $script:FalhaParcial = $Mensagem
}

# Chaves que o Windows bloqueou (ex.: o driver UCPD do 24H2 protege algumas chaves do
# Explorer contra o PowerShell). Uma chave bloqueada nao derruba a etapa inteira.
$script:PoliticasBloqueadas = New-Object System.Collections.Generic.List[string]

function Set-PoliticaDword {
    param([string]$Caminho, [string]$Nome, [int]$Valor)
    try {
        if (-not (Test-Path -LiteralPath $Caminho)) { New-Item -Path $Caminho -Force -ErrorAction Stop | Out-Null }
        New-ItemProperty -LiteralPath $Caminho -Name $Nome -PropertyType DWord -Value $Valor -Force -ErrorAction Stop | Out-Null
    }
    catch {
        Write-Log ('Aviso: nao foi possivel gravar ' + $Caminho + '\' + $Nome + ': ' + $_.Exception.Message)
        $script:PoliticasBloqueadas.Add($Nome)
    }
}

# ---------------------------------------------------------------------------
# Marcadores e volumes (por conteudo do winplay.marker, nunca por letra fixa)
# ---------------------------------------------------------------------------

function Test-Marcador {
    param([string]$Raiz, [string]$Papel)
    try {
        $arq = Join-Path $Raiz 'winplay.marker'
        if (-not (Test-Path -LiteralPath $arq -PathType Leaf)) { return $false }
        $txt = [System.IO.File]::ReadAllText($arq)
        $temId = $txt.IndexOf('"install_id":"' + $script:IdInstalacao + '"', [System.StringComparison]::Ordinal) -ge 0
        $temPapel = $txt.IndexOf('"role":"' + $Papel + '"', [System.StringComparison]::Ordinal) -ge 0
        return ($temId -and $temPapel)
    }
    catch { return $false }
}

function Find-VolumePorPapel {
    # Devolve a letra (ex.: 'D') do volume com marcador desta instalacao e o papel dado, ou $null.
    param([string]$Papel)
    foreach ($d in @(Get-PSDrive -PSProvider FileSystem -ErrorAction SilentlyContinue)) {
        $raiz = [string](Get-Opt $d 'Root' '')
        if ($raiz.Length -ge 2 -and (Test-Marcador -Raiz $raiz -Papel $Papel)) {
            return $raiz.Substring(0, 1)
        }
    }
    # Plano B: particoes basicas sem letra recebem uma letra so para ler o marcador.
    try {
        $semLetra = @(Get-Partition -ErrorAction Stop | Where-Object { $_.Type -eq 'Basic' -and [int]$_.DriveLetter -eq 0 })
        foreach ($p in $semLetra) {
            try {
                Add-PartitionAccessPath -DiskNumber $p.DiskNumber -PartitionNumber $p.PartitionNumber -AssignDriveLetter -ErrorAction Stop
                Start-Sleep -Seconds 1
                $p2 = Get-Partition -DiskNumber $p.DiskNumber -PartitionNumber $p.PartitionNumber -ErrorAction Stop
                if ([int]$p2.DriveLetter -ne 0) {
                    $letra = [string]$p2.DriveLetter
                    if (Test-Marcador -Raiz ($letra + ':\') -Papel $Papel) { return $letra }
                    Remove-PartitionAccessPath -DiskNumber $p.DiskNumber -PartitionNumber $p.PartitionNumber -AccessPath ($letra + ':\') -ErrorAction SilentlyContinue
                }
            }
            catch { Write-Log ('Plano B de volumes: ' + $_.Exception.Message) }
        }
    }
    catch { Write-Log ('Plano B de volumes indisponivel: ' + $_.Exception.Message) }
    return $null
}

function Get-DirSetup {
    # Pasta \winplay da WPSETUP (canal durante a instalacao), ou $null se nao achou.
    if ($script:DirSetup -and (Test-Path -LiteralPath $script:DirSetup)) { return $script:DirSetup }
    if (((Get-Date) - $script:UltimaBuscaSetup).TotalSeconds -lt 20) { return $null }
    $script:UltimaBuscaSetup = Get-Date
    $letra = Find-VolumePorPapel -Papel 'setup'
    if (-not $letra) { return $null }
    $dir = $letra + ':\winplay'
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
    $script:DirSetup = $dir
    Write-Log ('WPSETUP encontrada em ' + $letra + ':')
    return $dir
}

# ---------------------------------------------------------------------------
# Status e estado
# ---------------------------------------------------------------------------

function Copy-LogsParaSetup {
    try {
        $dir = Get-DirSetup
        if (-not $dir) { return }
        $dest = Join-Path $dir 'logs'
        if (-not (Test-Path -LiteralPath $dest)) { New-Item -ItemType Directory -Path $dest -Force | Out-Null }
        if (Test-Path -LiteralPath $script:ArqLog) {
            Copy-Item -LiteralPath $script:ArqLog -Destination (Join-Path $dest 'provision.log') -Force
        }
    }
    catch { $null = $_ }
}

function Save-Status {
    param([string]$Fase = 'aplicado', $Erro = $null)
    try {
        $etapas = @($script:Resultados.Values | ForEach-Object {
                [ordered]@{ nome = [string]$_.nome; ok = [bool]$_.ok; detalhe = [string]$_.detalhe }
            })
        $obj = [ordered]@{
            fase          = $Fase
            atualizado_em = (Get-AgoraUtc)
            erro          = $Erro
            etapas        = $etapas
        }
        $json = ConvertTo-Json -InputObject $obj -Depth 6
        Write-ArquivoUtf8 -Caminho (Join-Path $script:DirLogs 'status.json') -Texto $json
        $dir = Get-DirSetup
        if ($dir) { Write-ArquivoUtf8 -Caminho (Join-Path $dir 'status.json') -Texto $json }
        Copy-LogsParaSetup
    }
    catch { Write-Log ('Falha ao gravar o status: ' + $_.Exception.Message) }
}

function Save-Estado {
    try {
        $lista = @($script:Resultados.GetEnumerator() | ForEach-Object {
                [ordered]@{ id = [string]$_.Key; nome = [string]$_.Value.nome; ok = [bool]$_.Value.ok; detalhe = [string]$_.Value.detalhe }
            })
        $obj = [ordered]@{
            concluidas = @($script:Estado['concluidas'])
            reinicios  = [int]$script:Estado['reinicios']
            appsFeitos = @($script:Estado['appsFeitos'])
            appsFalhas = @($script:Estado['appsFalhas'])
            etapas     = $lista
        }
        Write-ArquivoUtf8 -Caminho $script:ArqEstado -Texto (ConvertTo-Json -InputObject $obj -Depth 6)
    }
    catch { Write-Log ('Falha ao gravar o estado: ' + $_.Exception.Message) }
}

function Import-Estado {
    if (-not (Test-Path -LiteralPath $script:ArqEstado)) { return }
    try {
        $o = Get-Content -LiteralPath $script:ArqEstado -Raw -Encoding UTF8 | ConvertFrom-Json
        $script:Estado['concluidas'] = @(Get-Opt $o 'concluidas' @())
        $script:Estado['reinicios'] = [int](Get-Opt $o 'reinicios' 0)
        $script:Estado['appsFeitos'] = @(Get-Opt $o 'appsFeitos' @())
        $script:Estado['appsFalhas'] = @(Get-Opt $o 'appsFalhas' @())
        foreach ($e in @(Get-Opt $o 'etapas' @())) {
            $script:Resultados[[string]$e.id] = @{ nome = [string]$e.nome; ok = [bool]$e.ok; detalhe = [string]$e.detalhe }
        }
        Write-Log ('Estado anterior carregado: ' + (@($script:Estado['concluidas']).Count) + ' etapa(s) concluida(s).')
    }
    catch { Write-Log ('Estado anterior ilegivel, recomecando: ' + $_.Exception.Message) }
}

function Add-Resultado {
    param([string]$Id, [string]$Nome, [bool]$Ok, [string]$Detalhe)
    $script:Resultados[$Id] = @{ nome = $Nome; ok = $Ok; detalhe = $Detalhe }
}

# ---------------------------------------------------------------------------
# Tarefas agendadas, reinicio e falha global
# ---------------------------------------------------------------------------

function Register-TarefaRetomada {
    $usuario = $env:COMPUTERNAME + '\' + [string]$script:Cfg.usuario
    $acao = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument ('-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "' + (Join-Path $script:Raiz 'provision.ps1') + '"')
    $gatilho = New-ScheduledTaskTrigger -AtLogOn -User $usuario
    $principal = New-ScheduledTaskPrincipal -UserId $usuario -LogonType Interactive -RunLevel Highest
    $cfgTarefa = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit (New-TimeSpan -Hours 6)
    Register-ScheduledTask -TaskName 'winplay-provision-resume' -Action $acao -Trigger $gatilho -Principal $principal -Settings $cfgTarefa -Force | Out-Null
}

function Unregister-TarefaRetomada {
    try {
        if (Get-ScheduledTask -TaskName 'winplay-provision-resume' -ErrorAction SilentlyContinue) {
            Unregister-ScheduledTask -TaskName 'winplay-provision-resume' -Confirm:$false -ErrorAction SilentlyContinue
        }
    }
    catch { $null = $_ }
}

function Request-Reinicio {
    # Salva o progresso, registra a tarefa de retomada e reinicia. Nao retorna.
    param([string]$Motivo)
    $script:Estado['reinicios'] = [int]$script:Estado['reinicios'] + 1
    if ([int]$script:Estado['reinicios'] -gt 8) {
        Invoke-Falha 'Reinicios demais durante o provisionamento (mais de 8).'
    }
    Write-Log ('Reinicio necessario (' + $Motivo + '). Reinicio numero ' + $script:Estado['reinicios'] + '.')
    Save-Estado
    try { Register-TarefaRetomada } catch { Write-Log ('Falha ao registrar a tarefa de retomada: ' + $_.Exception.Message) }
    Save-Status
    & shutdown.exe /r /t 15 /c 'winplay: reiniciando para continuar o provisionamento'
    exit 0
}

function Restore-OrdemDeBoot {
    # bcdedit /set {fwbootmgr} displayorder {bootmgr} /addlast  (spec 7.3).
    $r = Invoke-Native -Arquivo 'bcdedit.exe' -Argumentos '/set {fwbootmgr} displayorder {bootmgr} /addlast' -TimeoutSegundos 60
    Write-Log ('bcdedit displayorder: codigo ' + $r.Codigo)
    return ($r.Codigo -eq 0)
}

function Remove-ArquivosSensiveis {
    # Spec 8.1: copias do unattend e C:\winplay\secret. Devolve a lista do que nao foi possivel apagar.
    $sobrou = New-Object System.Collections.Generic.List[string]
    $win = $env:SystemRoot
    try {
        Get-ChildItem -LiteralPath (Join-Path $win 'Panther') -Filter 'unattend*.xml' -File -Force -ErrorAction SilentlyContinue |
            Remove-Item -Force -ErrorAction SilentlyContinue
    }
    catch { $null = $_ }
    # Panther\UnattendGC so tem logs do Setup, sem a senha (visto no teste em VM), e e
    # protegido pelo sistema: nao entra na limpeza.
    foreach ($d in @((Join-Path $win 'Panther\Unattend'), $script:DirSegredos)) {
        if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    foreach ($f in @((Join-Path $win 'Sysprep\unattend.xml'), (Join-Path $win 'System32\Sysprep\unattend.xml'), (Join-Path $win 'System32\Sysprep\Unattend.xml'))) {
        if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f -Force -ErrorAction SilentlyContinue }
    }
    foreach ($c in @((Join-Path $win 'Panther\unattend.xml'), (Join-Path $win 'Panther\Unattend'),
            (Join-Path $win 'System32\Sysprep\unattend.xml'), $script:DirSegredos)) {
        if (Test-Path -LiteralPath $c) { $sobrou.Add($c) }
    }
    $sobrou.ToArray()
}

function Invoke-Falha {
    # Tratador global: status 'erro', limpa segredos, devolve a ordem de boot e reinicia. Nao retorna.
    param([string]$Mensagem)
    Write-Log ('ERRO FATAL: ' + $Mensagem)
    try { $null = Remove-ArquivosSensiveis } catch { $null = $_ }
    Unregister-TarefaRetomada
    try { Add-Resultado -Id 'erro' -Nome 'erro' -Ok $false -Detalhe $Mensagem } catch { $null = $_ }
    Save-Status -Fase 'erro' -Erro $Mensagem
    $okBoot = Restore-OrdemDeBoot
    if (-not $okBoot) { Write-Log 'Aviso: nao foi possivel devolver a ordem de boot; o Linux corrige no proximo winplay install/doctor.' }
    Copy-LogsParaSetup
    & shutdown.exe /r /t 10 /c 'winplay: erro no provisionamento, voltando ao Linux'
    exit 1
}

function Invoke-Etapa {
    param([string]$Id, [string]$Nome, [scriptblock]$Corpo)
    if (@($script:Estado['concluidas']) -contains $Id) {
        Write-Log ("Etapa '" + $Id + "' ja concluida; pulando.")
        $r = $script:Resultados[$Id]
        if ($null -eq $r) { return $true }
        return [bool]$r.ok
    }
    Write-Log ('>>> Etapa: ' + $Nome)
    $ok = $true
    $detalhe = ''
    $reiniciar = $false
    $script:FalhaParcial = $null
    $anterior = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Stop'
        $saida = @(& $Corpo)
        if ($saida.Count -gt 0) { $detalhe = [string]$saida[-1] }
        if ($script:FalhaParcial) {
            $ok = $false
            $detalhe = $script:FalhaParcial
        }
    }
    catch {
        if ($_.Exception.Message -eq 'WINPLAY_REBOOT') { $reiniciar = $true }
        else {
            $ok = $false
            $detalhe = $_.Exception.Message
            Write-Log ('FALHA na etapa ' + $Id + ': ' + $_.Exception.Message)
        }
    }
    finally { $ErrorActionPreference = $anterior }

    if ($reiniciar) { Request-Reinicio -Motivo ('etapa ' + $Id) }

    Add-Resultado -Id $Id -Nome $Nome -Ok $ok -Detalhe $detalhe
    $script:Estado['concluidas'] = @($script:Estado['concluidas']) + $Id
    Write-Log ('<<< Etapa ' + $Id + ': ' + $(if ($ok) { 'ok' } else { 'FALHOU' }) + '. ' + $detalhe)
    Save-Estado
    Save-Status
    return $ok
}

# ---------------------------------------------------------------------------
# Etapa 1: ajustes do PowerShell 5.1 (rodam em TODA execucao, tambem na retomada)
# ---------------------------------------------------------------------------

function Set-AjustesPowerShell {
    $ProgressPreference = 'SilentlyContinue'
    $script:ProgressPreference = 'SilentlyContinue'
    $proto = [System.Net.SecurityProtocolType]::Tls12
    [System.Net.ServicePointManager]::SecurityProtocol = $proto
    try {
        # TLS 1.3 so existe em .NET 4.8+ com suporte do sistema.
        [System.Net.ServicePointManager]::SecurityProtocol = $proto -bor ([System.Net.SecurityProtocolType]12288)
    }
    catch { $null = $_ }
}

# ---------------------------------------------------------------------------
# Etapa 2: login automatico permanente (segredo LSA)
# ---------------------------------------------------------------------------

$script:CodigoLsa = @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class WinplayLsa
{
    [StructLayout(LayoutKind.Sequential)]
    private struct LSA_UNICODE_STRING
    {
        public ushort Length;
        public ushort MaximumLength;
        public IntPtr Buffer;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct LSA_OBJECT_ATTRIBUTES
    {
        public int Length;
        public IntPtr RootDirectory;
        public IntPtr ObjectName;
        public uint Attributes;
        public IntPtr SecurityDescriptor;
        public IntPtr SecurityQualityOfService;
    }

    [DllImport("advapi32.dll")]
    private static extern uint LsaOpenPolicy(IntPtr systemName, ref LSA_OBJECT_ATTRIBUTES objectAttributes, uint desiredAccess, out IntPtr policyHandle);

    [DllImport("advapi32.dll", EntryPoint = "LsaStorePrivateData")]
    private static extern uint LsaStorePrivateData(IntPtr policyHandle, ref LSA_UNICODE_STRING keyName, ref LSA_UNICODE_STRING privateData);

    [DllImport("advapi32.dll", EntryPoint = "LsaStorePrivateData")]
    private static extern uint LsaDeletePrivateData(IntPtr policyHandle, ref LSA_UNICODE_STRING keyName, IntPtr privateData);

    [DllImport("advapi32.dll")]
    private static extern uint LsaClose(IntPtr objectHandle);

    [DllImport("advapi32.dll")]
    private static extern int LsaNtStatusToWinError(uint status);

    private const uint POLICY_CREATE_SECRET = 0x00000020;

    private static LSA_UNICODE_STRING ToLsa(string s, out IntPtr buffer)
    {
        LSA_UNICODE_STRING r = new LSA_UNICODE_STRING();
        buffer = Marshal.StringToHGlobalUni(s);
        r.Buffer = buffer;
        r.Length = (ushort)(s.Length * 2);
        r.MaximumLength = (ushort)(r.Length + 2);
        return r;
    }

    private static void Check(uint status)
    {
        if (status != 0)
        {
            throw new Win32Exception(LsaNtStatusToWinError(status));
        }
    }

    private static void WipeAndFree(IntPtr buffer, int chars)
    {
        if (buffer == IntPtr.Zero) { return; }
        for (int i = 0; i < chars; i++) { Marshal.WriteInt16(buffer, i * 2, 0); }
        Marshal.FreeHGlobal(buffer);
    }

    // value == null apaga o segredo.
    public static void Store(string name, string value)
    {
        LSA_OBJECT_ATTRIBUTES attrs = new LSA_OBJECT_ATTRIBUTES();
        attrs.Length = Marshal.SizeOf(typeof(LSA_OBJECT_ATTRIBUTES));
        IntPtr policy = IntPtr.Zero;
        IntPtr nameBuf = IntPtr.Zero;
        IntPtr valueBuf = IntPtr.Zero;
        Check(LsaOpenPolicy(IntPtr.Zero, ref attrs, POLICY_CREATE_SECRET, out policy));
        try
        {
            LSA_UNICODE_STRING key = ToLsa(name, out nameBuf);
            if (value == null)
            {
                Check(LsaDeletePrivateData(policy, ref key, IntPtr.Zero));
            }
            else
            {
                LSA_UNICODE_STRING data = ToLsa(value, out valueBuf);
                Check(LsaStorePrivateData(policy, ref key, ref data));
            }
        }
        finally
        {
            WipeAndFree(valueBuf, value == null ? 0 : value.Length);
            WipeAndFree(nameBuf, name.Length);
            LsaClose(policy);
        }
    }
}
'@

function Import-TipoLsa {
    if ($script:LsaCarregado) { return }
    if (-not ('WinplayLsa' -as [type])) {
        Add-Type -TypeDefinition $script:CodigoLsa -Language CSharp
    }
    $script:LsaCarregado = $true
}

function Invoke-PassoAutologon {
    $usuario = [string]$script:Cfg.usuario
    $senhaVazia = [bool](Get-Opt $script:Cfg 'senha_vazia' $false)

    # O grupo Administradores muda de nome com o idioma: resolve pelo SID. (O unattend pede
    # "Administrators"; aqui garantimos a participacao independente do idioma.)
    $sidAdmin = New-Object System.Security.Principal.SecurityIdentifier('S-1-5-32-544')
    $grupoAdmin = $sidAdmin.Translate([System.Security.Principal.NTAccount]).Value.Split('\')[-1]
    try { Add-LocalGroupMember -Group $grupoAdmin -Member $usuario -ErrorAction Stop }
    catch {
        if ($_.FullyQualifiedErrorId -notlike 'MemberExists*') { throw }
    }

    $wl = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    $arqSegredo = Join-Path $script:DirSegredos 'autologon.secret'
    $detalhe = ''

    $senha = $null
    if (-not $senhaVazia) {
        if (-not (Test-Path -LiteralPath $arqSegredo)) {
            throw 'autologon.secret ausente (a senha nao esta mais disponivel).'
        }
        $senha = [System.IO.File]::ReadAllText($arqSegredo, $script:Utf8SemBom).TrimEnd("`r", "`n")
        if ($senha.Length -eq 0) { $senha = $null }
    }

    if ($null -ne $senha) {
        Import-TipoLsa
        [WinplayLsa]::Store('DefaultPassword', $senha)
        $senha = $null
        $detalhe = 'autologon permanente com segredo LSA.'
    }
    else {
        Import-TipoLsa
        try { [WinplayLsa]::Store('DefaultPassword', $null) }
        catch { Write-Log 'Nenhum segredo LSA DefaultPassword para apagar (ou ja inexistente).' }
        $detalhe = 'autologon permanente sem senha.'
    }

    Set-ItemProperty -LiteralPath $wl -Name 'AutoAdminLogon' -Value '1' -Type String
    Set-ItemProperty -LiteralPath $wl -Name 'DefaultUserName' -Value $usuario -Type String
    Set-ItemProperty -LiteralPath $wl -Name 'DefaultDomainName' -Value $env:COMPUTERNAME -Type String
    $nomes = @((Get-Item -LiteralPath $wl).GetValueNames())
    # AutoLogonCount (do LogonCount=1 do unattend) desligaria o autologon; DefaultPassword em texto
    # puro no registro nao pode ficar.
    foreach ($n in @('AutoLogonCount', 'DefaultPassword')) {
        if ($nomes -contains $n) { Remove-ItemProperty -LiteralPath $wl -Name $n -Force }
    }

    if (Test-Path -LiteralPath $arqSegredo) {
        # Sobrescreve antes de apagar (melhor esforco; o arquivo e pequeno).
        try {
            $tam = (Get-Item -LiteralPath $arqSegredo).Length
            [System.IO.File]::WriteAllBytes($arqSegredo, (New-Object byte[] ([int]$tam)))
        }
        catch { $null = $_ }
        Remove-Item -LiteralPath $arqSegredo -Force
    }
    return $detalhe
}

# ---------------------------------------------------------------------------
# Etapa 3: rede
# ---------------------------------------------------------------------------

function Test-Rede {
    foreach ($url in @('http://www.msftconnecttest.com/connecttest.txt')) {
        try {
            $r = Invoke-WebRequest -Uri $url -UseBasicParsing -TimeoutSec 10
            if ($r.StatusCode -eq 200 -and ([string]$r.Content) -like '*Microsoft Connect Test*') { return $true }
        }
        catch { $null = $_ }
    }
    return $false
}

function Invoke-PassoRede {
    $arqWifi = Join-Path $script:DirSegredos 'wifi.xml'
    $temWifi = [bool](Get-Opt $script:Cfg 'wifi' $false)
    $limite = (Get-Date).AddMinutes(5)
    $reaplicadoEm = [datetime]::MinValue
    $conectado = $false
    while ((Get-Date) -lt $limite) {
        if ($temWifi -and (Test-Path -LiteralPath $arqWifi) -and (((Get-Date) - $reaplicadoEm).TotalSeconds -gt 120)) {
            # Idempotente: reaplica o perfil que o specialize pode nao ter conseguido adicionar.
            $r = Invoke-Native -Arquivo 'netsh.exe' -Argumentos ('wlan add profile filename="' + $arqWifi + '" user=all') -TimeoutSegundos 60
            Write-Log ('netsh wlan add profile: codigo ' + $r.Codigo)
            $reaplicadoEm = Get-Date
        }
        if (Test-Rede) { $conectado = $true; break }
        Start-Sleep -Seconds 10
    }
    if (-not $conectado) { throw 'Sem rede apos 5 minutos.' }
    if (Test-Path -LiteralPath $arqWifi) { Remove-Item -LiteralPath $arqWifi -Force -ErrorAction SilentlyContinue }
    return 'rede ok.'
}

# ---------------------------------------------------------------------------
# Etapa 4: debloat
# ---------------------------------------------------------------------------

function Read-ListaPadroes {
    param([string]$Caminho)
    if (-not (Test-Path -LiteralPath $Caminho)) { return }
    foreach ($linha in [System.IO.File]::ReadAllLines($Caminho, [System.Text.Encoding]::UTF8)) {
        $t = ($linha -replace '\s+#.*$', '').Trim()
        if ($t.Length -eq 0 -or $t.StartsWith('#')) { continue }
        $t
    }
}

function Test-CorrespondeAlgum {
    param([string]$Nome, [string[]]$Padroes)
    foreach ($p in $Padroes) {
        if ($Nome -like $p) { return $true }
    }
    return $false
}

function Invoke-PassoDebloat {
    $deb = Get-Opt $script:Cfg 'debloat' $null
    $perfil = [string](Get-Opt $deb 'perfil' 'gamer')
    $ordem = @('minimo', 'gamer', 'agressivo')
    $idx = [array]::IndexOf($ordem, $perfil)
    if ($idx -lt 0) { Write-Log ("Perfil desconhecido '" + $perfil + "'; usando gamer."); $perfil = 'gamer'; $idx = 1 }

    # Os perfis sao cumulativos: le a lista de cada nivel ate o escolhido.
    $alvo = New-Object System.Collections.Generic.List[string]
    for ($i = 0; $i -le $idx; $i++) {
        foreach ($p in @(Read-ListaPadroes (Join-Path $script:Raiz ('debloat-' + $ordem[$i] + '.txt')))) { $alvo.Add($p) }
    }
    foreach ($p in @(Get-Opt $deb 'remover' @())) { $alvo.Add([string]$p) }
    $manter = @(Get-Opt $deb 'manter' @() | ForEach-Object { [string]$_ })
    $keep = @(Read-ListaPadroes (Join-Path $script:Raiz 'debloat-keep.txt'))
    if ($keep.Count -eq 0) { throw 'debloat-keep.txt ausente ou vazio: debloat cancelado por seguranca.' }
    $alvoArr = $alvo.ToArray()

    $removidos = 0
    $falhas = 0
    $pulados = 0

    # Pacotes provisionados (valem para novos usuarios)
    foreach ($pp in @(Get-AppxProvisionedPackage -Online)) {
        $nome = [string]$pp.DisplayName
        if (-not (Test-CorrespondeAlgum $nome $alvoArr)) { continue }
        if ((Test-CorrespondeAlgum $nome $keep) -or (Test-CorrespondeAlgum $nome $manter)) { $pulados++; continue }
        try { Remove-AppxProvisionedPackage -Online -PackageName $pp.PackageName | Out-Null; $removidos++ }
        catch { $falhas++; Write-Log ('Debloat (provisionado) ' + $nome + ': ' + $_.Exception.Message) }
    }
    # Pacotes instalados para os usuarios existentes
    foreach ($ap in @(Get-AppxPackage -AllUsers)) {
        $nome = [string]$ap.Name
        if (-not (Test-CorrespondeAlgum $nome $alvoArr)) { continue }
        if ((Test-CorrespondeAlgum $nome $keep) -or (Test-CorrespondeAlgum $nome $manter)) { $pulados++; continue }
        if ([bool](Get-Opt $ap 'NonRemovable' $false)) { $pulados++; continue }
        try { Remove-AppxPackage -Package $ap.PackageFullName -AllUsers -ErrorAction Stop; $removidos++ }
        catch { $falhas++; Write-Log ('Debloat (instalado) ' + $nome + ': ' + $_.Exception.Message) }
    }

    # Politicas (valem para todos os perfis; nao removem nada)
    # Telemetria no minimo (no Pro, 0 e tratado como 'necessario'; so Enterprise/Education chegam a 0).
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection' 'AllowTelemetry' 0
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection' 'DoNotShowFeedbackNotifications' 1
    # Copilot e Recall
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot' 'TurnOffWindowsCopilot' 1
    Set-PoliticaDword 'HKCU:\Software\Policies\Microsoft\Windows\WindowsCopilot' 'TurnOffWindowsCopilot' 1
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsAI' 'DisableAIDataAnalysis' 1
    # Widgets
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Dsh' 'AllowNewsAndInterests' 0
    # TaskbarDa (botao de Widgets) e protegido pelo UCPD no 24H2; a politica acima ja
    # desliga os Widgets pelo caminho oficial.
    # Sugestoes, anuncios e apps promovidos
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent' 'DisableWindowsConsumerFeatures' 1
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent' 'DisableSoftLanding' 1
    Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent' 'DisableCloudOptimizedContent' 1
    $cdm = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager'
    foreach ($n in @('ContentDeliveryAllowed', 'OemPreInstalledAppsEnabled', 'PreInstalledAppsEnabled', 'SilentInstalledAppsEnabled',
            'SystemPaneSuggestionsEnabled', 'SoftLandingEnabled', 'SubscribedContent-310093Enabled', 'SubscribedContent-338387Enabled',
            'SubscribedContent-338388Enabled', 'SubscribedContent-338389Enabled', 'SubscribedContent-338393Enabled',
            'SubscribedContent-353694Enabled', 'SubscribedContent-353696Enabled', 'SubscribedContent-353698Enabled')) {
        Set-PoliticaDword $cdm $n 0
    }
    Set-PoliticaDword 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced' 'Start_IrisRecommendations' 0
    Set-PoliticaDword 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced' 'ShowSyncProviderNotifications' 0

    $extra = ''
    if ($idx -ge 1) {
        # OneDrive: so em gamer e agressivo.
        Set-PoliticaDword 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OneDrive' 'DisableFileSyncNGSC' 1
        Stop-Process -Name 'OneDrive' -Force -ErrorAction SilentlyContinue
        $setupOd = $null
        foreach ($c in @((Join-Path $env:SystemRoot 'SysWOW64\OneDriveSetup.exe'), (Join-Path $env:SystemRoot 'System32\OneDriveSetup.exe'))) {
            if (Test-Path -LiteralPath $c) { $setupOd = $c; break }
        }
        if ($setupOd) {
            $r = Invoke-Native -Arquivo $setupOd -Argumentos '/uninstall' -TimeoutSegundos 300
            Write-Log ('OneDriveSetup /uninstall: codigo ' + $r.Codigo)
            $extra = ' OneDrive: codigo ' + $r.Codigo + '.'
        }
        else { $extra = ' OneDrive ja ausente.' }
    }
    if ($script:PoliticasBloqueadas.Count -gt 0) {
        $extra += ' Chaves bloqueadas pelo Windows: ' + ($script:PoliticasBloqueadas -join ', ') + '.'
    }
    return ('perfil ' + $perfil + ': ' + $removidos + ' removido(s), ' + $pulados + ' preservado(s), ' + $falhas + ' falha(s) ignorada(s).' + $extra)
}

# ---------------------------------------------------------------------------
# Etapa 5: winget
# ---------------------------------------------------------------------------

function Get-CaminhoWinget {
    $c = Get-Command -Name 'winget.exe' -ErrorAction SilentlyContinue
    if ($c) { return [string]$c.Source }
    $alias = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\winget.exe'
    if (Test-Path -LiteralPath $alias) { return $alias }
    return $null
}

function Invoke-PassoWinget {
    $limite = (Get-Date).AddMinutes(10)
    $espera = 5
    $ultimo = 'winget indisponivel'
    while ((Get-Date) -lt $limite) {
        try {
            Add-AppxPackage -RegisterByFamilyName -MainPackage 'Microsoft.DesktopAppInstaller_8wekyb3d8bbwe' -ErrorAction Stop
        }
        catch { $ultimo = 'registro do App Installer: ' + $_.Exception.Message; Write-Log $ultimo }
        $w = Get-CaminhoWinget
        if ($w) {
            $r = Invoke-Native -Arquivo $w -Argumentos 'source update --name winget' -TimeoutSegundos 180
            Write-Log ('winget source update: codigo ' + $r.Codigo + '. ' + (Get-FimDoTexto $r.Saida 300))
            if ($r.Codigo -eq 0) { return 'winget pronto.' }
            $ultimo = 'winget source update retornou ' + $r.Codigo
        }
        Start-Sleep -Seconds $espera
        $espera = [Math]::Min($espera * 2, 60)
    }
    throw ('winget nao ficou disponivel em 10 minutos. ' + $ultimo)
}

# ---------------------------------------------------------------------------
# Etapa 6: apps
# ---------------------------------------------------------------------------

function Install-AppWinget {
    param([string]$IdPacote)
    if ($IdPacote -notmatch '^[A-Za-z0-9][A-Za-z0-9._+-]*$') { return [pscustomobject]@{ Codigo = -2; Saida = 'id do winget invalido' } }
    $w = Get-CaminhoWinget
    if (-not $w) { return [pscustomobject]@{ Codigo = -3; Saida = 'winget indisponivel' } }
    return Invoke-Native -Arquivo $w -Argumentos ('install --id ' + $IdPacote + ' -e --source winget --silent --accept-package-agreements --accept-source-agreements') -TimeoutSegundos 3600
}

function Install-AppUrl {
    param($App, [int]$Indice)
    $url = [string](Get-Opt $App 'url' '')
    $sha = ([string](Get-Opt $App 'sha256' '')).Trim().ToLowerInvariant()
    $args0 = [string](Get-Opt $App 'args' '')
    if ($url -notmatch '^https://') { return [pscustomobject]@{ Codigo = -2; Saida = 'a url precisa ser https' } }
    if ($sha -notmatch '^[0-9a-f]{64}$') { return [pscustomobject]@{ Codigo = -2; Saida = 'sha256 invalido' } }
    $dir = Join-Path $env:TEMP 'winplay-dl'
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
    $nome = ''
    try { $nome = [System.IO.Path]::GetFileName(([uri]$url).AbsolutePath) } catch { $nome = '' }
    if ([string]::IsNullOrWhiteSpace($nome)) { $nome = 'app-' + $Indice + '.exe' }
    $arq = Join-Path $dir ($Indice.ToString() + '-' + $nome)
    try {
        Invoke-WebRequest -Uri $url -OutFile $arq -UseBasicParsing -TimeoutSec 1800
        $hash = (Get-FileHash -LiteralPath $arq -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -ne $sha) {
            return [pscustomobject]@{ Codigo = -4; Saida = 'SHA-256 diferente do esperado (download descartado)' }
        }
        if ($arq -like '*.msi') {
            $argMsi = '/i "' + $arq + '" ' + $(if ($args0) { $args0 } else { '/qn /norestart' })
            return Invoke-Native -Arquivo 'msiexec.exe' -Argumentos $argMsi -TimeoutSegundos 3600
        }
        return Invoke-Native -Arquivo $arq -Argumentos $args0 -TimeoutSegundos 3600
    }
    finally { Remove-Item -LiteralPath $arq -Force -ErrorAction SilentlyContinue }
}

function Invoke-PassoApps {
    $apps = @(Get-Opt $script:Cfg 'apps' @())
    if ($apps.Count -eq 0) { return 'nenhum app configurado.' }
    $precisaReiniciar = $false
    for ($i = 0; $i -lt $apps.Count; $i++) {
        if (@($script:Estado['appsFeitos']) -contains $i) { continue }
        $app = $apps[$i]
        $idWinget = [string](Get-Opt $app 'winget' '')
        if ($idWinget) { $rotulo = $idWinget; $r = Install-AppWinget -IdPacote $idWinget }
        else {
            $rotulo = [string](Get-Opt $app 'url' 'app sem identificacao')
            try { $r = Install-AppUrl -App $app -Indice $i }
            catch { $r = [pscustomobject]@{ Codigo = -5; Saida = $_.Exception.Message } }
        }
        $cod = ConvertTo-CodigoSemSinal ([int64]$r.Codigo)
        $reboot = ($cod -eq 3010 -or $cod -eq 1641)
        # 0x8A150061 e 0x8A15002B: o winget informa "ja instalado"/"sem atualizacao aplicavel".
        $sucesso = ($cod -eq 0 -or $reboot -or $cod -eq 2316632161 -or $cod -eq 2316632107)
        $nomeEtapa = 'app: ' + $rotulo
        if ($sucesso) {
            Add-Resultado -Id ('app-' + $i) -Nome $nomeEtapa -Ok $true -Detalhe ('codigo ' + $cod + $(if ($reboot) { ' (reinicio necessario)' } else { '' }))
            Write-Log ('App ok: ' + $rotulo + ' (codigo ' + $cod + ')')
        }
        else {
            $texto = Get-FimDoTexto ([string]$r.Saida) 300
            Add-Resultado -Id ('app-' + $i) -Nome $nomeEtapa -Ok $false -Detalhe ('codigo ' + $cod + '. ' + $texto)
            Write-Log ('App FALHOU: ' + $rotulo + ' (codigo ' + $cod + '). ' + $texto)
            $script:Estado['appsFalhas'] = @($script:Estado['appsFalhas']) + $rotulo
        }
        $script:Estado['appsFeitos'] = @($script:Estado['appsFeitos']) + $i
        Save-Estado
        Save-Status
        if ($reboot) { $precisaReiniciar = $true; break }
    }
    if ($precisaReiniciar) { throw 'WINPLAY_REBOOT' }
    $falhas = @($script:Estado['appsFalhas'])
    if ($falhas.Count -gt 0) {
        Set-FalhaParcial ('falharam ' + $falhas.Count + ' de ' + $apps.Count + ': ' + ($falhas -join ', '))
        return ''
    }
    return ($apps.Count.ToString() + ' app(s) instalado(s).')
}

# ---------------------------------------------------------------------------
# Etapas 7 a 11
# ---------------------------------------------------------------------------

function Invoke-PassoEnergia {
    $r = Invoke-Native -Arquivo 'powercfg.exe' -Argumentos '/h off' -TimeoutSegundos 60
    if ($r.Codigo -ne 0) { throw ('powercfg /h off falhou (codigo ' + $r.Codigo + ').') }
    # Garantia extra de que o Fast Startup esta desligado (NTFS limpo para o Linux).
    Set-PoliticaDword 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' 'HiberbootEnabled' 0
    $r2 = Invoke-Native -Arquivo 'powercfg.exe' -Argumentos '/setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c' -TimeoutSegundos 60
    Write-Log ('powercfg /setactive (alto desempenho): codigo ' + $r2.Codigo)
    return ('hibernacao e Fast Startup desligados; alto desempenho: codigo ' + $r2.Codigo + '.')
}

function Invoke-PassoGames {
    if (-not [bool](Get-Opt $script:Cfg 'tem_games' $false)) { return 'sem particao GAMES.' }
    $letra = Find-VolumePorPapel -Papel 'games'
    if (-not $letra) { throw 'particao GAMES (marcador role=games) nao encontrada.' }
    if ($letra -ne 'G') {
        # Se G: pertence a outro volume, ele perde a letra.
        if (Test-Path -LiteralPath 'G:\') {
            $removido = $false
            try {
                Get-Partition -DriveLetter 'G' -ErrorAction Stop | Remove-PartitionAccessPath -AccessPath 'G:\' -ErrorAction Stop
                $removido = $true
            }
            catch { Write-Log ('Remove-PartitionAccessPath em G: falhou: ' + $_.Exception.Message) }
            if (-not $removido) {
                # Volumes que nao sao particoes (ex.: leitor optico): mountvol so usa codigos de saida.
                $m = Invoke-Native -Arquivo 'mountvol.exe' -Argumentos 'G: /D' -TimeoutSegundos 30
                if ($m.Codigo -ne 0) { throw 'nao foi possivel liberar a letra G:.' }
            }
        }
        Get-Partition -DriveLetter $letra -ErrorAction Stop | Set-Partition -NewDriveLetter 'G'
    }
    Start-Sleep -Seconds 2
    if (-not (Test-Marcador -Raiz 'G:\' -Papel 'games')) { throw 'G: nao aponta para a particao GAMES apos a troca de letra.' }
    # Pasta do canal: o launcher (sem elevacao) precisa apagar o session.json.
    $canal = 'G:\winplay'
    if (-not (Test-Path -LiteralPath $canal)) { New-Item -ItemType Directory -Path $canal -Force | Out-Null }
    $a = Invoke-Native -Arquivo 'icacls.exe' -Argumentos ('"' + $canal + '" /grant "*S-1-5-32-545:(OI)(CI)M"') -TimeoutSegundos 120
    Write-Log ('icacls em G:\winplay: codigo ' + $a.Codigo)
    return 'GAMES agora em G:.'
}

function Invoke-PassoTarefaLauncher {
    $usuario = $env:COMPUTERNAME + '\' + [string]$script:Cfg.usuario
    $acao = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument ('-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "' + (Join-Path $script:Raiz 'launcher.ps1') + '"')
    $gatilho = New-ScheduledTaskTrigger -AtLogOn -User $usuario
    # Limited: a Steam e os jogos nao devem herdar o token de administrador (spec 8.2, passo 9).
    $principal = New-ScheduledTaskPrincipal -UserId $usuario -LogonType Interactive -RunLevel Limited
    $cfgTarefa = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero)
    Register-ScheduledTask -TaskName 'winplay-launcher' -Action $acao -Trigger $gatilho -Principal $principal -Settings $cfgTarefa -Force | Out-Null
    return 'tarefa winplay-launcher registrada (logon, sem elevacao).'
}

function Invoke-PassoUpdateGuard {
    $script1 = Join-Path $script:Raiz 'update-guard.ps1'
    $acao = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument ('-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "' + $script1 + '"')
    $g1 = New-ScheduledTaskTrigger -AtStartup
    $g2 = New-ScheduledTaskTrigger -Once -At (Get-Date).AddMinutes(1) -RepetitionInterval (New-TimeSpan -Minutes 15)
    $principal = New-ScheduledTaskPrincipal -UserId 'NT AUTHORITY\SYSTEM' -LogonType ServiceAccount -RunLevel Highest
    $cfgTarefa = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -MultipleInstances IgnoreNew -ExecutionTimeLimit (New-TimeSpan -Minutes 5)
    Register-ScheduledTask -TaskName 'winplay-update-guard' -Action $acao -Trigger @($g1, $g2) -Principal $principal -Settings $cfgTarefa -Force | Out-Null

    # Usuarios comuns podem criar/alterar/apagar arquivos em C:\winplay (return-pending, update-reboot,
    # logs), mas nao C:\winplay\secret (sem heranca desde o WinPE).
    $a = Invoke-Native -Arquivo 'icacls.exe' -Argumentos ('"' + $script:Raiz + '" /grant "*S-1-5-32-545:(OI)(CI)M"') -TimeoutSegundos 120
    if ($a.Codigo -ne 0) { throw ('icacls em C:\winplay falhou (codigo ' + $a.Codigo + ').') }
    # O update-guard roda como SYSTEM: usuarios comuns NAO podem alterar esse script (escalada de privilegio).
    $b = Invoke-Native -Arquivo 'icacls.exe' -Argumentos ('"' + $script1 + '" /inheritance:r /grant:r "*S-1-5-18:F" "*S-1-5-32-544:F" "*S-1-5-32-545:RX"') -TimeoutSegundos 60
    if ($b.Codigo -ne 0) { throw ('icacls em update-guard.ps1 falhou (codigo ' + $b.Codigo + ').') }
    return 'tarefa winplay-update-guard registrada (SYSTEM, boot + a cada 15 min); ACL de C:\winplay ajustado.'
}

function Invoke-PassoShell {
    $shell = [string](Get-Opt (Get-Opt $script:Cfg 'sessao' $null) 'shell' 'desktop')
    if ($shell -ne 'steam-bigpicture') { return 'shell padrao (desktop).' }
    $pasta = $null
    try { $pasta = [string](Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\WOW6432Node\Valve\Steam' -Name 'InstallPath' -ErrorAction Stop).InstallPath }
    catch { $pasta = $null }
    $exe = $null
    if ($pasta) { $exe = Join-Path $pasta 'steam.exe' }
    if (-not $exe -or -not (Test-Path -LiteralPath $exe)) {
        Set-FalhaParcial 'Steam nao encontrada; o shell nao foi alterado.'
        return ''
    }
    $chave = 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon'
    if (-not (Test-Path -LiteralPath $chave)) { New-Item -Path $chave -Force | Out-Null }
    Set-ItemProperty -LiteralPath $chave -Name 'Shell' -Value ('"' + $exe + '" -bigpicture') -Type String
    return 'shell do usuario trocado para a Steam em Big Picture.'
}

function Invoke-PassoLimpeza {
    $sobrou = @(Remove-ArquivosSensiveis)
    Unregister-TarefaRetomada
    if ($sobrou.Count -gt 0) {
        Set-FalhaParcial ('nao foi possivel apagar: ' + ($sobrou -join '; '))
        return ''
    }
    return 'unattend, copias e secret apagados; tarefa de retomada removida.'
}

# ---------------------------------------------------------------------------
# Principal
# ---------------------------------------------------------------------------

$script:Mutex = New-Object System.Threading.Mutex($false, 'Global\winplay-provision')
$temMutex = $false
try { $temMutex = $script:Mutex.WaitOne(0) }
catch [System.Threading.AbandonedMutexException] { $temMutex = $true }
if (-not $temMutex) {
    Write-Log 'Outra instancia do provision.ps1 esta rodando; saindo.'
    exit 0
}

try {
    Write-Log '=== provision.ps1 iniciado ==='
    Set-AjustesPowerShell

    if (-not (Test-Path -LiteralPath $script:ArqConfig)) { Invoke-Falha 'C:\winplay\winplay.json ausente.' }
    try { $script:Cfg = Get-Content -LiteralPath $script:ArqConfig -Raw -Encoding UTF8 | ConvertFrom-Json }
    catch { Invoke-Falha ('winplay.json ilegivel: ' + $_.Exception.Message) }
    $script:IdInstalacao = [string](Get-Opt $script:Cfg 'install_id' '')
    if ($script:IdInstalacao -notmatch '^[0-9a-f-]{36}$') { Invoke-Falha 'install_id invalido no winplay.json.' }
    if ([string]::IsNullOrWhiteSpace([string](Get-Opt $script:Cfg 'usuario' ''))) { Invoke-Falha 'usuario ausente no winplay.json.' }

    Import-Estado
    $null = Get-DirSetup
    Add-Resultado -Id 'ajustes' -Nome 'Ajustes do PowerShell (progresso, TLS)' -Ok $true -Detalhe 'ok.'
    Save-Status

    # Se o reinicio deixou a etapa 'apps' pela metade, o mesmo caminho abaixo a retoma.
    $null = Invoke-Etapa 'autologon' 'Login automatico permanente' { Invoke-PassoAutologon }

    $redeOk = Invoke-Etapa 'rede' 'Rede' { Invoke-PassoRede }
    if (-not $redeOk) { Invoke-Falha 'Sem rede: o provisionamento nao pode continuar.' }

    $null = Invoke-Etapa 'debloat' 'Debloat e politicas' { Invoke-PassoDebloat }
    $null = Invoke-Etapa 'winget' 'winget' { Invoke-PassoWinget }
    $null = Invoke-Etapa 'apps' 'Apps' { Invoke-PassoApps }
    $null = Invoke-Etapa 'energia' 'Energia e hibernacao' { Invoke-PassoEnergia }
    $null = Invoke-Etapa 'games' 'Biblioteca de jogos (G:)' { Invoke-PassoGames }
    $null = Invoke-Etapa 'tarefa-launcher' 'Tarefa winplay-launcher' { Invoke-PassoTarefaLauncher }
    $null = Invoke-Etapa 'tarefa-update-guard' 'Tarefa winplay-update-guard' { Invoke-PassoUpdateGuard }
    $null = Invoke-Etapa 'shell' 'Shell da sessao' { Invoke-PassoShell }
    $null = Invoke-Etapa 'limpeza' 'Limpeza de segredos e unattend' { Invoke-PassoLimpeza }

    # Etapa 13: ordem de boot de volta ao Linux, status final e reinicio.
    $okBoot = Restore-OrdemDeBoot
    Add-Resultado -Id 'ordem-de-boot' -Nome 'Devolver a ordem de boot' -Ok $okBoot -Detalhe $(if ($okBoot) { 'displayorder ajustado.' } else { 'bcdedit falhou; o Linux corrige a ordem.' })
    Save-Estado
    Save-Status -Fase 'provisionado'
    Write-Log '=== provisionamento concluido; reiniciando ==='
    Copy-LogsParaSetup
    & shutdown.exe /r /t 10 /c 'winplay: provisionamento concluido, voltando ao Linux'
}
catch {
    Invoke-Falha ('Erro inesperado: ' + $_.Exception.Message)
}
finally {
    try { $script:Mutex.ReleaseMutex() } catch { $null = $_ }
}
