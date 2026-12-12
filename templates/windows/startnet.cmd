@echo off
title Winplay - Instalacao do Windows
rem Winplay - startnet.cmd (instalado em X:\Windows\System32\startnet.cmd do WinPE)
rem Inicializa a rede/PnP do WinPE e entrega o controle ao deploy.cmd.
echo ============================================================
echo   Winplay - Iniciando ambiente WinPE (wpeinit)...
echo   Aguarde alguns minutos e nao desligue o computador.
echo ============================================================
wpeinit
echo [Winplay] WinPE pronto. Iniciando deploy.cmd...
call X:\winplay\deploy.cmd
echo [Winplay] Finalizando e reiniciando...
wpeutil reboot
ping -n 60 127.0.0.1 >nul 2>&1
