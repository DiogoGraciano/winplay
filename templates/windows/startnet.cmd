@echo off
rem winplay - startnet.cmd (instalado em X:\Windows\System32\startnet.cmd do WinPE)
rem Inicializa a rede/PnP do WinPE e entrega o controle ao deploy.cmd.
wpeinit
call X:\winplay\deploy.cmd
rem O deploy.cmd sempre reinicia o PC. Se chegou aqui, algo saiu do previsto:
rem reinicia mesmo assim para nao deixar o PC parado no WinPE.
wpeutil reboot
ping -n 60 127.0.0.1 >nul 2>&1
