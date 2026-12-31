<#
.SYNOPSIS
    提交前自动升版本号：改到源码/资源时把 patch 位 +1（1.2.0 -> 1.2.1）。

.DESCRIPTION
    由 .githooks/pre-commit 自动调用，也可以手动跑：

        pwsh tools/bump-version.ps1            # 按暂存区判断要不要升
        pwsh tools/bump-version.ps1 -Force     # 强制升一级

    规则：
      - 暂存区里有 src/、assets/、installer/、tools/、build.rs、Cargo.toml 之一 -> patch +1
      - 只动 README/docs/.gitignore/.github 这类文档与配置 -> 版本号保持不变
      - major 与 minor 位永远不动，由人工在 Cargo.toml 里改（1.2.1 -> 1.3.0 / 2.0.0）

    三个地方要一起改，否则安装包名、exe 版本信息会和 tag 对不上：
      Cargo.toml（package.version）、Cargo.lock（本项目条目）、installer/xiudo.iss（AppVersion）

    读写一律走 .NET 的 UTF-8 接口：钩子由 powershell.exe（5.1）执行，而 5.1 的
    Get-Content / Set-Content 默认按本地代码页处理，会把文件里的中文写成乱码。
#>
param([switch]$Force)

$ErrorActionPreference = "Stop"

$root = git rev-parse --show-toplevel
if (-not $root) { throw "当前目录不在 git 仓库里" }
Set-Location $root

$cargoPath = Join-Path $root "Cargo.toml"
$lockPath = Join-Path $root "Cargo.lock"
$issPath = Join-Path $root "installer\xiudo.iss"

$utf8 = [System.Text.Encoding]::UTF8
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Read-Utf8([string]$path) {
    return [System.IO.File]::ReadAllText($path, $utf8)
}

function Write-Utf8NoBom([string]$path, [string]$text) {
    [System.IO.File]::WriteAllText($path, $text, $utf8NoBom)
}

if (-not $Force) {
    $staged = @(git diff --cached --name-only)
    $touchesSource = $staged | Where-Object {
        $_ -match '^src/' -or
            $_ -match '^assets/' -or
            $_ -match '^installer/' -or
            $_ -match '^tools/' -or
            $_ -eq 'build.rs' -or
            $_ -eq 'Cargo.toml'
    }
    if (-not $touchesSource) {
        Write-Host "bump-version：本次只改到文档/配置，版本号保持不变"
        exit 0
    }
}

$cargo = Read-Utf8 $cargoPath
$match = [regex]::Match($cargo, '(?m)^version = "(\d+)\.(\d+)\.(\d+)"')
if (-not $match.Success) { throw "Cargo.toml 里没找到 package.version" }

$major = [int]$match.Groups[1].Value
$minor = [int]$match.Groups[2].Value
$patch = [int]$match.Groups[3].Value
$oldVersion = "$major.$minor.$patch"
$newVersion = "$major.$minor.$($patch + 1)"

# Cargo.toml：只替换 [package] 段里那一处
$reCargo = New-Object regex '(?m)^version = "\d+\.\d+\.\d+"'
$cargo = $reCargo.Replace($cargo, "version = `"$newVersion`"", 1)
Write-Utf8NoBom $cargoPath $cargo

# Cargo.lock：只改本项目那一条（name = "rust-pdf-reader" 后面紧跟的 version）
if (Test-Path $lockPath) {
    $lock = Read-Utf8 $lockPath
    $reLock = New-Object regex '(?m)(name = "rust-pdf-reader"\s*\r?\nversion = ")\d+\.\d+\.\d+'
    if ($reLock.IsMatch($lock)) {
        $lock = $reLock.Replace($lock, '${1}' + $newVersion, 1)
        Write-Utf8NoBom $lockPath $lock
    }
}

# 安装包脚本：AppVersion 跟着走
if (Test-Path $issPath) {
    $iss = Read-Utf8 $issPath
    $reIss = New-Object regex '(#define AppVersion ")\d+\.\d+\.\d+"'
    if ($reIss.IsMatch($iss)) {
        $iss = $reIss.Replace($iss, '${1}' + $newVersion + '"', 1)
        Write-Utf8NoBom $issPath $iss
    }
}

git add -- $cargoPath
if (Test-Path $lockPath) { git add -- $lockPath }
if (Test-Path $issPath) { git add -- $issPath }

Write-Host "bump-version：$oldVersion -> $newVersion（patch +1）"
