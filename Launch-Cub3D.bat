@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
pushd "%~dp0" || goto failed
echo Opening Cub3D in your browser...
echo Keep this window open while viewing. Press Ctrl+C to stop.
echo.
if exist "%~dp0cub3d.exe" (
    "%~dp0cub3d.exe" view
) else if exist "%USERPROFILE%\.cargo\bin\cub3d.exe" (
    "%USERPROFILE%\.cargo\bin\cub3d.exe" view
) else if exist "target\release\cub3d.exe" (
    "target\release\cub3d.exe" view
) else if exist "target\debug\cub3d.exe" (
    "target\debug\cub3d.exe" view
) else (
    cargo run -- view
)
if errorlevel 1 goto failed
popd
exit /b 0

:failed
echo.
echo Cub3D could not keep the viewer running. See the message above.
pause
exit /b 1
