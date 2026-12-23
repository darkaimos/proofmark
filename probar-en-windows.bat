@echo off
rem Compila Tinta y la abre. Todo queda anotado en registro-windows.txt
chcp 65001 >nul
cd /d "%~dp0"
set LOG=registro-windows.txt
if exist actualizacion.zip (
  echo Aplicando la actualizacion...
  tar -xf actualizacion.zip && del actualizacion.zip
  del /q templates\*.tex templates\*.bib >nul 2>nul
)
rem Si esta abierta se cierra antes, guardando, para poder sustituirla.
taskkill /im tinta.exe >nul 2>nul && timeout /t 3 >nul
echo Compilando Tinta. La primera vez puede tardar bastante; no cierres esta ventana.
echo Los detalles se guardan en %LOG%
echo === versiones > %LOG%
ver >> %LOG%
where cargo >nul 2>nul || set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
rustc -vV >> %LOG% 2>&1
echo === compilar >> %LOG%
cargo build --release --locked >> %LOG% 2>&1
if errorlevel 1 (
  echo codigo compilar: 1 >> %LOG%
  echo.
  echo No ha compilado. Mira el final de %LOG%.
  pause
  exit /b 1
)
echo codigo compilar: 0 >> %LOG%
echo.
echo Listo. Se abre Tinta.
start "" "target\release\tinta.exe"
