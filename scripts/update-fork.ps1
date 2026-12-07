<#
.SYNOPSIS
  Обновляет форк Spotifast: вливает свежий апстрим в ветку с правками,
  собирает release и, если найдена установленная копия, заменяет её.

.DESCRIPTION
  Приложение обновляется само из релизов этого форка (thirteenbtw/spotifast),
  а не из crmne/spotifast, иначе правки пропали бы. Релиз собирает GitHub
  Actions (.github/workflows/fork-release.yml) при каждом push в ветку форка.
  Этот скрипт подтягивает свежий апстрим: запускай его из папки репозитория:

    powershell -ExecutionPolicy Bypass -File scripts\update-fork.ps1

  Шаги: git pull ветки из форка -> git fetch апстрима -> git merge в текущую
  ветку -> cargo build --release -> копирование spotifast.exe в папку
  установки -> git push в форк, после которого GitHub выпускает релиз для всех.
  При конфликте слияния скрипт останавливается и ничего не собирает.

.PARAMETER InstallDir
  Куда положить собранный spotifast.exe. По умолчанию это папка, из которой
  сейчас запущен spotifast.exe (если это не target\release этого репозитория).
  Если он не запущен, то %LOCALAPPDATA%\Programs\Spotifast, если там уже есть
  spotifast.exe; иначе exe остаётся в target\release.

.PARAMETER Upstream
  Remote апстрима (по умолчанию origin = crmne/spotifast).

.PARAMETER UpstreamBranch
  Ветка апстрима (по умолчанию main).

.PARAMETER NoPush
  Не отправлять результат в remote "fork".
#>
param(
    [string]$InstallDir,
    [string]$Upstream = "origin",
    [string]$UpstreamBranch = "main",
    [switch]$NoPush
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

function Run([string]$what, [scriptblock]$cmd) {
    Write-Host "==> $what" -ForegroundColor Cyan
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "Не удалось: $what (код $LASTEXITCODE)" }
}

if (git status --porcelain --untracked-files=no) {
    throw "В рабочей копии есть незакоммиченные изменения. Закоммить их (это и есть правки форка) и запусти снова."
}

$branch = git rev-parse --abbrev-ref HEAD
if ((git remote) -contains "fork") {
    Run "Подтягиваю $branch из fork" { git pull --ff-only fork $branch }
}
$before = git rev-parse HEAD
Run "Получаю $Upstream/$UpstreamBranch" { git fetch $Upstream $UpstreamBranch }

git merge --no-edit "$Upstream/$UpstreamBranch"
if ($LASTEXITCODE -ne 0) {
    Write-Host ""
    Write-Host "Конфликт слияния с апстримом в файлах:" -ForegroundColor Yellow
    git diff --name-only --diff-filter=U
    Write-Host ""
    Write-Host "Разреши конфликты, сделай 'git commit' и запусти скрипт снова."
    Write-Host "Или отмени слияние: git merge --abort"
    exit 1
}

if ((git rev-parse HEAD) -eq $before) {
    Write-Host "Апстрим не изменился, собираю текущую версию." -ForegroundColor Green
}

Run "Собираю release" { cargo build --release }
$exe = Join-Path (Get-Location) "target\release\spotifast.exe"

if (-not $InstallDir) {
    $running = Get-Process spotifast -ErrorAction SilentlyContinue | Where-Object Path | Select-Object -First 1
    if ($running) {
        $runningDir = Split-Path -Parent $running.Path
        $releaseDir = Split-Path -Parent $exe
        if ($runningDir.TrimEnd('\') -ine $releaseDir.TrimEnd('\')) { $InstallDir = $runningDir }
    }
}
if (-not $InstallDir) {
    $default = Join-Path $env:LOCALAPPDATA "Programs\Spotifast"
    if (Test-Path (Join-Path $default "spotifast.exe")) { $InstallDir = $default }
}

if ($InstallDir) {
    $target = Join-Path $InstallDir "spotifast.exe"
    Get-Process spotifast -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and ((Resolve-Path $_.Path).Path -eq (Resolve-Path $target -ErrorAction SilentlyContinue).Path) } |
        ForEach-Object {
            Write-Host "==> Закрываю запущенный Spotifast (PID $($_.Id))" -ForegroundColor Cyan
            $_ | Stop-Process
            $_.WaitForExit(10000) | Out-Null
        }
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item $exe $target -Force
    # Без этого маркера рядом с exe приложение не обновляется само.
    Copy-Item (Join-Path (Get-Location) "packaging\spotifast-portable.txt") $InstallDir -Force
    Write-Host "Установлено: $target" -ForegroundColor Green
} else {
    Write-Host "Готово: $exe" -ForegroundColor Green
}

if (-not $NoPush -and (git remote) -contains "fork") {
    Run "Отправляю $branch в fork" { git push fork $branch }
}
