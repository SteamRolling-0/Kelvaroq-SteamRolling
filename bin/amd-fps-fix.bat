@echo off
setlocal
title Kelvaroq AMD fps fix (test.46)
set "PS=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
set "LOG=%APPDATA%\Kelvaroq\engine.log"
if /i "%~1"=="on" goto on
if /i "%~1"=="off" goto off
if /i "%~1"=="check" goto check

:menu
cls
echo  Kelvaroq 0.3.1-test.46 - AMD fps fix
echo  ------------------------------------
echo  test.46 turns on a safety feature called the "indirect guard" on AMD
echo  cards only. It can cost a lot of fps. This file switches it off.
echo.
echo  It only saves one Windows setting for your user account:
echo    KELVAROQ_INDIRECT_GUARD=0
echo  It does not change any Kelvaroq or game files.
echo.
echo  RISK: the guard helps prevent graphics card crashes. If the game starts
echo  crashing with the fix on, run this file again and choose 2.
echo.
echo    1 = Turn the fix ON
echo    2 = Turn the fix OFF (back to normal)
echo    3 = Check if it is working
echo    4 = Exit
echo.
choice /c 1234 /n /m "Choose 1, 2, 3 or 4: "
if errorlevel 4 exit /b 0
if errorlevel 3 goto check
if errorlevel 2 goto off
if errorlevel 1 goto on
exit /b 1

:on
"%PS%" -NoProfile -Command "[Environment]::SetEnvironmentVariable('KELVAROQ_INDIRECT_GUARD','0','User'); if ([Environment]::GetEnvironmentVariable('KELVAROQ_INDIRECT_GUARD','User') -ne '0') { exit 1 }"

if errorlevel 1 goto failed
echo.
echo  The fix is ON.
goto restart

:off
"%PS%" -NoProfile -Command "[Environment]::SetEnvironmentVariable('KELVAROQ_INDIRECT_GUARD',$null,'User'); if ([Environment]::GetEnvironmentVariable('KELVAROQ_INDIRECT_GUARD','User')) { exit 1 }"

if errorlevel 1 goto failed
echo.
echo  The fix is OFF. Kelvaroq is back to its normal behaviour.
goto restart

:restart
"%PS%" -NoProfile -Command "if (Get-Process Kelvaroq,kelvaroq-desktop,kelvaroq-engine -ErrorAction SilentlyContinue) { exit 1 }"
if errorlevel 1 (
  echo  Kelvaroq is open now. Save, quit the game and close Kelvaroq completely,
  echo  then open it again. The change only works after that.
) else (
  echo  Open Kelvaroq normally and play.
)
goto done

:check
echo.
"%PS%" -NoProfile -Command "$v=[Environment]::GetEnvironmentVariable('KELVAROQ_INDIRECT_GUARD','User'); if ($v -eq '0') { ' Saved setting: fix ON' } else { ' Saved setting: fix OFF' }; if (-not (Test-Path -LiteralPath $env:LOG)) { ' Last game: no Kelvaroq log found. Play once, then check again.'; exit 0 }; $m=Select-String -LiteralPath $env:LOG -Pattern 'indirect guard: ' | Select-Object -First 1; $t=(Get-Item -LiteralPath $env:LOG).LastWriteTime; if (-not $m) { ' Last game: the log does not mention the guard. Load into the world, then check again.' } elseif ($m.Line -match 'on=false') { ' Last game (' + $t + '): the fix WAS working.' } else { ' Last game (' + $t + '): the fix was NOT working. Close Kelvaroq completely, open it and play again.' }"

goto done

:failed
echo.
echo  Windows did not save the change. Nothing else was touched.

:done
echo.
if "%~1"=="" pause
exit /b 0
