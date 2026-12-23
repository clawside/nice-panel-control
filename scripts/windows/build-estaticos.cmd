@echo off
rem Compila los ejecutables que se instalan en PCs cliente (servidor, agente y
rem puesto) con CRT estatico: no requieren VCRUNTIME/VC++ Redistributable en
rem un Windows 10 limpio. El panel Tauri se compila aparte (usa WebView2).
setlocal
set RUSTUP_HOME=C:\Users\enyer\.rustup
set CARGO_HOME=C:\Users\enyer\.cargo
set PATH=C:\Users\enyer\.cargo\bin;%PATH%
set RUSTFLAGS=-C target-feature=+crt-static
cd /d C:\NicePanel\src
cargo build --release --target x86_64-pc-windows-msvc -p ciber-servidor -p ciber-agente -p nice-panel-puesto
echo ESTATICOS_EXIT=%ERRORLEVEL%
endlocal
