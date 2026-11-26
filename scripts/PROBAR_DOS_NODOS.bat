@echo off
setlocal
cd /d "%~dp0"

if not exist "laneco.exe" (
    echo [ERROR] No se encontro laneco.exe junto a este script.
    pause
    exit /b 1
)

echo Iniciando LanEco - Nodo 1 (Perfil: nodo1, Puerto QUIC: 45555)...
start "LanEco Nodo 1" "%~dp0laneco.exe" --portable --profile nodo1 --port 45555 --nick Nodo1 --console

timeout /t 1 /nobreak >nul

echo Iniciando LanEco - Nodo 2 (Perfil: nodo2, Puerto QUIC: 45556 -> 127.0.0.1:45555)...
start "LanEco Nodo 2" "%~dp0laneco.exe" --portable --profile nodo2 --port 45556 --nick Nodo2 --connect 127.0.0.1:45555 --console

echo Listo: ambas instancias lanzadas en modo portable aislado.
