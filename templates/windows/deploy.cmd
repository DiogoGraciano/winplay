@echo off
rem ===========================================================================
rem winplay - deploy.cmd (roda no WinPE, spec 7.3)
rem
rem Regras:
rem   - cmd puro (o WinPE nao tem PowerShell);
rem   - NUNCA interpreta a saida localizada de ferramentas (diskpart, bcdedit):
rem     usa apenas codigos de saida, existencia de arquivos e o conteudo dos
rem     marcadores winplay.marker;
rem   - so escreve no volume com marcador role=target da instalacao atual;
rem   - nada de acentos neste arquivo: o cmd do WinPE usa a code page OEM e as
rem     mensagens vao parar em status.json (que deve ser ASCII/UTF-8 valido).
rem
rem Entradas em X:\winplay\ : install_id.txt, tem_games.txt, winplay.json,
rem unattend.xml, secret\ (opcional), drivers\ (opcional), scripts e listas.
rem ===========================================================================
setlocal EnableExtensions DisableDelayedExpansion

set "WP=X:\winplay"
set "LOG=X:\winplay-deploy.log"
set "DISMLOG=X:\winplay-dism.log"
set "TMPD=X:\winplay-tmp"
set "BCDBOOT_DONE=0"
set "REGLOADED="
set "SETUPL="
set "ESPL="
set "ROLE="
set "TMPL="
set "HASDRV="
set "CNT_target=0"
set "CNT_setup=0"
set "CNT_esp=0"
set "CNT_games=0"

>"%LOG%" echo winplay deploy.cmd iniciado
call :log "inicio do deploy"

rem --- Entradas ---------------------------------------------------------------
if not exist "%WP%\install_id.txt" call :die "install_id.txt ausente no WinPE"
if not exist "%WP%\tem_games.txt" call :die "tem_games.txt ausente no WinPE"

set "ID="
set /p ID=<"%WP%\install_id.txt"
if not defined ID call :die "install_id.txt vazio"
for /f "tokens=1" %%a in ("%ID%") do set "ID=%%a"
if "%ID:~35,1%"=="" call :die "install_id invalido, curto demais"
if not "%ID:~36,1%"=="" call :die "install_id invalido, longo demais"
rem O WinPE nao tem findstr: remove os caracteres validos e ve se sobra algo.
set "CHK=%ID%"
for %%c in (0 1 2 3 4 5 6 7 8 9 a b c d e f -) do call set "CHK=%%CHK:%%c=%%"
if defined CHK call :die "install_id com caracteres invalidos"

set "TEMGAMES="
set /p TEMGAMES=<"%WP%\tem_games.txt"
if not defined TEMGAMES call :die "tem_games.txt vazio"
for /f "tokens=1" %%a in ("%TEMGAMES%") do set "TEMGAMES=%%a"
if not "%TEMGAMES%"=="0" if not "%TEMGAMES%"=="1" call :die "tem_games.txt invalido"
call :log "install_id lido; tem_games=%TEMGAMES%"

if not exist "%TMPD%" mkdir "%TMPD%" >nul 2>&1

rem --- Passo 1: drivers no proprio WinPE --------------------------------------
if exist "%WP%\drivers\" for /r "%WP%\drivers" %%i in (*.inf) do call :load_driver "%%i"
if defined HASDRV (
    call :log "aguardando o PnP depois do drvload"
    ping -n 6 127.0.0.1 >nul 2>&1
)

rem --- Passos 2 e 3: enumera volumes e acha os marcadores ---------------------
call :log "enumerando volumes com mountvol"
ping -n 3 127.0.0.1 >nul 2>&1
mountvol >"%TMPD%\vols.txt" 2>nul
for /f "usebackq tokens=1" %%v in ("%TMPD%\vols.txt") do call :scan_line "%%v"

call :log "marcadores: target=%CNT_target% setup=%CNT_setup% esp=%CNT_esp% games=%CNT_games%"

rem A WPSETUP primeiro: sem ela nao ha onde gravar o status de erro.
if not "%CNT_setup%"=="1" call :die "esperado exatamente 1 volume setup com o marcador desta instalacao"
call :mount_temp "%VOL_setup%"
if not defined TMPL call :die "nao foi possivel montar a particao WPSETUP"
set "SETUPL=%TMPL%"
call :expect_role %SETUPL% setup "marcador da WPSETUP nao confere"
call :log "WPSETUP em %SETUPL%:"

if not "%CNT_target%"=="1" call :die "esperado exatamente 1 volume target com o marcador desta instalacao"
if not "%CNT_esp%"=="1" call :die "esperado exatamente 1 volume esp com o marcador desta instalacao"
if "%TEMGAMES%"=="1" if not "%CNT_games%"=="1" call :die "esperado exatamente 1 volume games com o marcador desta instalacao"
if "%TEMGAMES%"=="0" if not "%CNT_games%"=="0" call :die "volume games encontrado, mas a configuracao nao o preve"

call :mount_temp "%VOL_esp%"
if not defined TMPL call :die "nao foi possivel montar a ESP"
set "ESPL=%TMPL%"
call :expect_role %ESPL% esp "marcador da ESP nao confere"
call :log "ESP em %ESPL%:"

call :mount_target
call :log "alvo em W:"

rem --- Passo 4: o alvo precisa estar vazio ------------------------------------
set "NONEMPTY="
for /f "delims=" %%f in ('dir /a /b "W:\" 2^>nul') do call :check_entry "%%f"
if defined NONEMPTY call :die "o volume alvo nao esta vazio"
call :log "alvo vazio"

rem --- Passo 5: aplica a imagem -----------------------------------------------
if not exist "%SETUPL%:\sources\install.swm" call :die "install.swm ausente na WPSETUP"
set "SCR=W:\$winplay-scratch"
mkdir "%SCR%" >nul 2>&1
call :log "dism /Apply-Image (pode demorar varios minutos)"
dism /Apply-Image /ImageFile:%SETUPL%:\sources\install.swm /SWMFile:%SETUPL%:\sources\install*.swm /Index:1 /ApplyDir:W:\ /ScratchDir:%SCR% /LogPath:%DISMLOG%
if not "%ERRORLEVEL%"=="0" call :die "dism /Apply-Image falhou"
if not exist "W:\Windows\System32\config\SYSTEM" call :die "imagem aplicada sem o hive SYSTEM"
call :log "imagem aplicada"

rem --- Passo 6: drivers no sistema aplicado -----------------------------------
if not defined HASDRV goto :sem_drivers
call :log "dism /Add-Driver"
dism /Image:W:\ /Add-Driver /Driver:X:\winplay\drivers /Recurse /ScratchDir:%SCR% /LogPath:%DISMLOG%
if not "%ERRORLEVEL%"=="0" call :die "dism /Add-Driver falhou"
:sem_drivers
rd /s /q "%SCR%" >nul 2>&1

rem --- Passo 7: registro offline ----------------------------------------------
call :log "carregando o hive SYSTEM"
reg load HKLM\WPSYS "W:\Windows\System32\config\SYSTEM" >>"%LOG%" 2>&1
if not "%ERRORLEVEL%"=="0" call :die "falha ao carregar o hive SYSTEM"
set "REGLOADED=1"
reg query HKLM\WPSYS\ControlSet001\Control >nul 2>&1
if not "%ERRORLEVEL%"=="0" call :die "ControlSet001 nao encontrado no hive SYSTEM"
reg add "HKLM\WPSYS\ControlSet001\Control\BitLocker" /v PreventDeviceEncryption /t REG_DWORD /d 1 /f >>"%LOG%" 2>&1
if not "%ERRORLEVEL%"=="0" call :die "falha ao gravar PreventDeviceEncryption"
reg add "HKLM\WPSYS\ControlSet001\Control\TimeZoneInformation" /v RealTimeIsUniversal /t REG_DWORD /d 1 /f >>"%LOG%" 2>&1
if not "%ERRORLEVEL%"=="0" call :die "falha ao gravar RealTimeIsUniversal"
call :unload_hive
if not "%HIVE_OK%"=="1" call :die "falha ao descarregar o hive SYSTEM"
call :log "registro offline ok"

rem --- Passo 8: copia o payload -----------------------------------------------
if not exist "W:\Windows\Panther" mkdir "W:\Windows\Panther" >nul 2>&1
call :copy_req "%WP%\unattend.xml" "W:\Windows\Panther\unattend.xml"
if not exist "W:\winplay" mkdir "W:\winplay" >nul 2>&1
if not exist "W:\winplay\logs" mkdir "W:\winplay\logs" >nul 2>&1
for %%f in (provision.ps1 launcher.ps1 update-guard.ps1 winplay.json install_id.txt debloat-minimo.txt debloat-gamer.txt debloat-agressivo.txt debloat-keep.txt) do call :copy_req "%WP%\%%f" "W:\winplay\%%f"

if exist "%WP%\secret\" (
    call :log "copiando secret\ e restringindo o ACL"
    mkdir "W:\winplay\secret" >nul 2>&1
    rem Restringe a pasta ANTES de copiar: os arquivos herdam a permissao dela. Nao
    rem reaplicar com /T: nos arquivos, o icacls tira a heranca e recusa as flags
    rem (OI)(CI), e o arquivo fica sem nenhuma permissao, nem para administrador
    rem (visto no teste em VM).
    call :lock_secret
    xcopy "%WP%\secret\*" "W:\winplay\secret\" /e /i /y /h /r /q >>"%LOG%" 2>&1
    if not "%ERRORLEVEL%"=="0" call :die "falha ao copiar secret"
)

rem --- Passo 9: bcdboot (sem /addlast) ----------------------------------------
call :log "bcdboot"
set "BCDBOOT_DONE=1"
bcdboot W:\Windows /s %ESPL%: /f UEFI >>"%LOG%" 2>&1
if not "%ERRORLEVEL%"=="0" call :die "bcdboot falhou"
call :log "bcdboot ok"

rem --- Passo 10: status e reinicio --------------------------------------------
call :write_status aplicado -
call :log "deploy concluido; reiniciando"
call :copy_logs
wpeutil reboot
ping -n 90 127.0.0.1 >nul 2>&1
exit /b 0

rem ===========================================================================
rem Subrotinas
rem ===========================================================================

:log
echo [%time%] %~1
>>"%LOG%" echo [%date% %time%] %~1
goto :eof

:load_driver
set "HASDRV=1"
call :log "drvload %~nx1"
drvload "%~1" >>"%LOG%" 2>&1
if not "%ERRORLEVEL%"=="0" call :log "aviso: drvload falhou para %~nx1"
goto :eof

rem Trata uma linha da saida do mountvol: so as que comecam com \\?\Volume{
:scan_line
set "VOL=%~1"
if /i not "%VOL:~0,11%"=="\\?\Volume{" goto :eof
call :mount_temp "%VOL%"
if not defined TMPL (
    call :log "aviso: nao foi possivel montar temporariamente um volume"
    goto :eof
)
set "CUR=%TMPL%"
call :check_marker %CUR%
if defined ROLE call :record_role
rem So desmonta o que este script montou; letras que o WinPE deu ficam.
if defined TMPNEW mountvol %CUR%: /D >nul 2>&1
goto :eof

:record_role
set /a CNT_%ROLE%+=1
set "VOL_%ROLE%=%VOL%"
call :log "volume com marcador desta instalacao: papel %ROLE%"
goto :eof

rem Da uma letra ao volume %1. Saida: TMPL (vazio se falhou) e TMPNEW=1 se a
rem letra foi dada aqui. O Windows so permite uma letra por volume: se o WinPE ja
rem deu uma, usa essa.
:mount_temp
set "TMPL="
set "TMPNEW="
call :find_letter "%~1"
if defined TMPL goto :eof
for %%L in (Z Y V U T S R Q P O N M L K J I H) do if not defined TMPL if not exist %%L:\ call :try_mount %%L "%~1"
if defined TMPL set "TMPNEW=1"
goto :eof

rem Procura a letra que o volume %1 ja tem. "mountvol C:\ /L" imprime so o nome do
rem volume (\\?\Volume{...}\), sem texto traduzido. Saida: TMPL.
:find_letter
for %%L in (C D E F G H I J K L M N O P Q R S T U V W Y Z) do if not defined TMPL if exist %%L:\ call :letter_is %%L "%~1"
goto :eof

:letter_is
for /f "usebackq tokens=1" %%v in (`mountvol %1:\ /L 2^>nul`) do if /i "%%v"=="%~2" set "TMPL=%1"
goto :eof

:try_mount
mountvol %1: %~2 >nul 2>&1
if "%ERRORLEVEL%"=="0" set "TMPL=%1"
goto :eof

rem Define ROLE com o papel do marcador do volume %1 (letra), se for desta instalacao.
rem O WinPE nao tem findstr: o marcador (uma linha de JSON) vai para uma variavel e
rem o teste de "contem" e feito por substituicao, com expansao atrasada para as
rem aspas do JSON nao quebrarem o if.
:check_marker
set "ROLE="
set "MK="
if not exist "%~1:\winplay.marker" goto :eof
set /p MK=<"%~1:\winplay.marker"
if not defined MK goto :eof
setlocal EnableDelayedExpansion
set "R="
set "T=!MK:"install_id":"%ID%"=!"
if "!T!"=="!MK!" (
    endlocal
    goto :eof
)
for %%r in (target setup esp games) do (
    set "T=!MK:"role":"%%r"=!"
    if not "!T!"=="!MK!" set "R=%%r"
)
endlocal & set "ROLE=%R%"
goto :eof

rem %1 letra, %2 papel esperado, %3 mensagem de erro
:expect_role
call :check_marker %~1
if /i not "%ROLE%"=="%~2" call :die "%~3"
goto :eof

rem O alvo recebe a letra W:. Se o WinPE ja deu outra letra a ele, essa sai antes.
:mount_target
set "TMPL="
call :find_letter "%VOL_target%"
if /i "%TMPL%"=="W" goto :target_ok
if defined TMPL mountvol %TMPL%: /D >>"%LOG%" 2>&1
if exist W:\ call :die "a letra W: esta em uso por outro volume"
mountvol W: %VOL_target% >>"%LOG%" 2>&1
if not "%ERRORLEVEL%"=="0" call :die "falha ao montar o volume alvo em W:"
:target_ok
call :expect_role W target "marcador do volume alvo nao confere"
goto :eof

:check_entry
if /i "%~1"=="winplay.marker" goto :eof
if /i "%~1"=="System Volume Information" goto :eof
if /i "%~1"=="$RECYCLE.BIN" goto :eof
set "NONEMPTY=%~1"
call :log "item inesperado no alvo: %~1"
goto :eof

rem %1 origem, %2 destino (arquivo completo)
:copy_req
if not exist "%~1" call :die "arquivo ausente no WinPE: %~nx1"
copy /y "%~1" "%~2" >nul 2>&1
if not "%ERRORLEVEL%"=="0" call :die "falha ao copiar %~nx1"
goto :eof

rem Acesso so para SYSTEM e Administradores (por SID: os nomes mudam com o idioma).
:lock_secret
icacls W:\winplay\secret /inheritance:r /grant:r "*S-1-5-18:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F" >>"%LOG%" 2>&1
if not "%ERRORLEVEL%"=="0" call :die "falha ao restringir o ACL de secret"
goto :eof

:unload_hive
set "HIVE_OK=0"
set "TRIES=0"
:unload_retry
reg unload HKLM\WPSYS >>"%LOG%" 2>&1
if "%ERRORLEVEL%"=="0" (
    set "REGLOADED="
    set "HIVE_OK=1"
    goto :eof
)
set /a TRIES+=1
if %TRIES% GEQ 8 goto :eof
ping -n 3 127.0.0.1 >nul 2>&1
goto :unload_retry

rem %1 = fase, %2 = mensagem de erro (ou - para nulo). Mensagens: ASCII, sem aspas.
:write_status
if not defined SETUPL goto :eof
if not exist "%SETUPL%:\winplay" mkdir "%SETUPL%:\winplay" >nul 2>&1
set "ERRJ=null"
if not "%~2"=="-" set "ERRJ="%~2""
>"%SETUPL%:\winplay\status.json" echo {"fase":"%~1","atualizado_em":null,"erro":%ERRJ%,"etapas":[]}
goto :eof

:copy_logs
if not defined SETUPL goto :eof
if not exist "%SETUPL%:\winplay\logs" mkdir "%SETUPL%:\winplay\logs" >nul 2>&1
copy /y "%LOG%" "%SETUPL%:\winplay\logs\deploy.log" >nul 2>&1
if exist "%DISMLOG%" copy /y "%DISMLOG%" "%SETUPL%:\winplay\logs\deploy-dism.log" >nul 2>&1
goto :eof

rem Tratador de erro: nunca retorna. %1 = mensagem curta (ASCII, sem aspas).
:die
set "ERRMSG=%~1"
call :log "ERRO: %ERRMSG%"
echo.
echo ============================================================
echo   ERRO NO WINPLAY: %ERRMSG%
echo   Consulte X:\winplay-deploy.log e WPSETUP\winplay\logs\
echo ============================================================
rem Modo de depuracao (so no teste em VM): mostra o log e nao reinicia.
if exist "%WP%\debug" (
    type "%LOG%"
    echo Winplay: modo de depuracao, sem reiniciar.
    cmd /k
)
if defined REGLOADED reg unload HKLM\WPSYS >nul 2>&1
call :write_status erro "%ERRMSG%"
if "%BCDBOOT_DONE%"=="1" (
    call :log "devolvendo a ordem de boot ao firmware"
    bcdedit /set {fwbootmgr} displayorder {bootmgr} /addlast >>"%LOG%" 2>&1
)
call :log "reiniciando em 15 segundos apos o erro"
call :copy_logs
ping -n 16 127.0.0.1 >nul 2>&1
wpeutil reboot
ping -n 120 127.0.0.1 >nul 2>&1
exit 1
