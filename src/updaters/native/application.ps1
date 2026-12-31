# Этот файл встраивается в EXE. Путь передаётся в окружении дочернего процесса.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8

function Test-Publisher([string]$File, [string]$Publisher) {
    if (-not [IO.File]::Exists($File)) { return $false }
    $signature = Get-AuthenticodeSignature -LiteralPath $File
    return ($signature.Status -eq 'Valid' -and $signature.SignatureType -eq 'Authenticode' -and
        $signature.SignerCertificate.GetNameInfo('SimpleName', $false) -eq $Publisher)
}

function Test-Registered([string]$Key, [string]$Folder) {
    $record = Get-ItemProperty -LiteralPath $Key -ErrorAction SilentlyContinue
    return ($record -and $record.InstallLocation -and
        $record.InstallLocation.TrimEnd('\') -eq $Folder -and $record.WindowsInstaller -ne 1)
}

# Проверяем системную регистрацию NSIS и публичные настройки поставки
# в каталоге программы. Профиль пользователя и данные приложения не нужны.
function Test-ElectronRegistration([string]$Id, [string]$Name, [string[]]$Channel) {
    $item = Get-ItemProperty -LiteralPath "$machine\$Id" -ErrorAction SilentlyContinue
    $uninstaller = "$base\Uninstall $Name.exe"
    $feed = "$base\resources\app-update.yml"
    if (-not $item -or $item.WindowsInstaller -eq 1 -or
        $item.UninstallString -ne ('"' + $uninstaller + '" /allusers') -or
        -not [IO.File]::Exists($uninstaller) -or -not [IO.File]::Exists($feed) -or
        (Test-Path -LiteralPath "$user\$Id")) { return $false }
    $lines = [IO.File]::ReadAllLines($feed)
    foreach ($entry in $Channel) { if ($lines -cnotcontains $entry) { return $false } }
    return -not ($lines -match '^channel:')
}

$path = [IO.Path]::GetFullPath($env:UAM_FILE)
$base = [IO.Path]::GetDirectoryName($path)
$info = [Diagnostics.FileVersionInfo]::GetVersionInfo($path)
$machine = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
$user = 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
$registered = $false
$trusted = $false
$processes = @()
switch ([IO.Path]::GetFileName($path)) {
    'git.exe' {
        $trusted = Test-Publisher $path 'Johannes Schindelin'
        $registered = Test-Registered "$machine\Git_is1" ([IO.Path]::GetDirectoryName($base))
        $processes = @('git-bash','git-gui','git','mintty','bash','sh')
    }
    'Code.exe' {
        $trusted = Test-Publisher $path 'Microsoft Corporation'
        $registered = ((Test-Registered "$machine\{EA457B21-F73E-494C-ACAB-524FDE069978}_is1" $base) -or
            (Test-Registered "$user\{771FD6B0-FA20-440A-A002-3B3BAC16DC50}_is1" $base)) -and
            -not [IO.Directory]::Exists("$base\data")
        $processes = @('Code')
    }
    'Telegram.exe' {
        $trusted = Test-Publisher $path 'Telegram FZ-LLC'
        $registered = Test-Registered "$user\{53F49750-6209-4FBF-9CA8-7A333C87D1ED}_is1" $base
        $processes = @('Telegram')
    }
    'vlc.exe' {
        $trusted = Test-Publisher $path 'VideoLAN'
        # Не допускаем удаления установленной рядом копии x86 инсталлятором x64.
        $x86 = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\VLC media player'
        $registered = (Test-Registered "$machine\VLC media player" $base) -and -not (Test-Path -LiteralPath $x86)
        $processes = @('vlc')
    }
    'Wireshark.exe' {
        $trusted = Test-Publisher $path 'Wireshark Foundation'
        $key = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Wireshark'
        $registered = (Test-Registered $key $base) -and [IO.File]::Exists("$base\uninstall-wireshark.exe")
        $processes = @('Wireshark','tshark','dumpcap','editcap','mergecap','capinfos','rawshark','sharkd','text2pcap','reordercap','randpkt')
    }
    'Bruno.exe' {
        $trusted = Test-Publisher $path 'Bruno Software Inc'
        $registered = Test-ElectronRegistration '35fe443c-39df-5cca-9e6d-73ca33a1ce77' 'Bruno' @(
            'provider: github','owner: usebruno','repo: bruno','  - Bruno Software Inc')
        $processes = @('Bruno')
    }
    'Bitwarden.exe' {
        $trusted = Test-Publisher $path 'Bitwarden Inc.'
        $registered = Test-ElectronRegistration '173a9bac-6f0d-50c4-8202-4744c69d091a' 'Bitwarden' @(
            'provider: generic','url: https://artifacts.bitwarden.com/desktop','  - Bitwarden Inc.')
        $processes = @('Bitwarden','Bitwarden-BrowserMessagingHost')
    }
    'wsl.exe' {
        $trusted = Test-Publisher $path 'Microsoft Corporation'
        $registered = [IO.File]::Exists("$base\wslservice.exe")
        $processes = @('wslhost','vmmemWSL')
    }
    'Docker Desktop.exe' {
        $trusted = (Test-Publisher $path 'Docker Inc') -and
            (Test-Publisher "$base\resources\cli-plugins\docker-desktop.exe" 'Docker Inc') -and
            (Test-Publisher "$base\resources\bin\docker.exe" 'Docker Inc')
        $registered = Test-Registered "$machine\Docker Desktop" $base
    }
    'vswhere.exe' {
        $trusted = (Test-Publisher $path 'Microsoft Corporation') -and
            (Test-Publisher "$base\setup.exe" 'Microsoft Corporation') -and
            [Diagnostics.FileVersionInfo]::GetVersionInfo("$base\setup.exe").ProductName -eq 'Visual Studio'
        $registered = $true
        $processes = @('devenv','MSBuild','VSIXInstaller','VSInstaller')
    }
}
$busy = $false
foreach ($name in $processes) {
    if ([Diagnostics.Process]::GetProcessesByName($name).Length -gt 0) {
        $busy = $true
        break
    }
}
[pscustomobject]@{
    trusted = [bool]$trusted
    registered = [bool]($registered -and -not $info.IsPreRelease)
    product = [string]$info.ProductName
    version = [string]$info.ProductVersion
    busy = $busy
} | ConvertTo-Json -Compress
