# Installs the program with the installer given, checks what it left, and removes it.
# Meant for the machines of GitHub: it changes the programs of the current user.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'only for GitHub Actions' }

function Assert($ok, $what) { if (-not $ok) { throw "failed: $what" } else { "ok: $what" } }
function Invoke-Waiting($file, $arguments) {
    $process = Start-Process -FilePath $file -ArgumentList $arguments -PassThru -Wait
    Assert ($process.ExitCode -eq 0) "$(Split-Path $file -Leaf) $arguments ends with 0"
}

$folder = "$env:LOCALAPPDATA\Programs\Apple Music Rust"
$program = "$folder\apple-music-rust.exe"
$menu = [Environment]::GetFolderPath('Programs') + '\Apple Music Rust.lnk'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{7C0E5B0B-3F0A-4B55-9E1C-5B8A2F6D41A7}_is1'
$class = 'HKCU:\Software\Classes\AppleMusicRust.Link'
$links = 'HKCU:\Software\AppleMusicRust\Capabilities'
$apps = 'HKCU:\Software\RegisteredApplications'
$silent = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER'

# What `register` in link_handler.rs writes.
function Register-Links($path) {
    New-Item "$class\shell\open\command" -Force | Out-Null
    Set-Item "$class\shell\open\command" "`"$path`" --open `"%1`""
    New-Item "$links\URLAssociations" -Force | Out-Null
    if (-not (Test-Path $apps)) { New-Item $apps -Force | Out-Null }
    Set-ItemProperty $apps 'Apple Music Rust' 'Software\AppleMusicRust\Capabilities'
}

Invoke-Waiting (Resolve-Path $Setup).Path $silent
Assert (Test-Path $program) 'the program is there'
Assert (Test-Path $menu) 'the Start menu shortcut is there'
$shown = Get-ItemProperty $entry
Assert ($shown.DisplayName -eq 'Apple Music Rust') 'the name in Installed apps'
Assert ((Get-Content Cargo.toml -Raw).Contains("`nversion = `"$($shown.DisplayVersion)`"")) "the version $($shown.DisplayVersion)"
Assert ($shown.InstallLocation.TrimEnd('\') -eq $folder) 'the folder in Installed apps'
Invoke-Waiting $program '--version'

# Links that open in another copy are left alone.
Register-Links 'C:\elsewhere\apple-music-rust.exe'
Set-Content "$program.old" 'old'
Set-Content "$folder\mine.txt" 'not of the program'
Invoke-Waiting "$folder\unins000.exe" $silent
# The uninstaller goes on for a moment in a copy of itself.
foreach ($i in 1..60) { if (-not (Test-Path $entry)) { break }; Start-Sleep -Milliseconds 500 }
Assert (-not (Test-Path $entry)) 'no entry in Installed apps'
Assert (-not (Test-Path $program)) 'no program'
Assert (-not (Test-Path "$program.old")) 'nothing left by updates'
Assert (-not (Test-Path $menu)) 'no shortcut'
Assert (Test-Path "$folder\mine.txt") 'files of the user stay'
Assert (Test-Path $class) 'links of another copy stay'

Invoke-Waiting (Resolve-Path $Setup).Path $silent
Register-Links $program
Invoke-Waiting "$folder\unins000.exe" $silent
foreach ($i in 1..60) { if (-not (Test-Path $entry)) { break }; Start-Sleep -Milliseconds 500 }
Assert (-not (Test-Path $class)) 'no class of links'
Assert (-not (Test-Path 'HKCU:\Software\AppleMusicRust')) 'no capabilities of links'
Assert ($null -eq (Get-Item $apps).GetValue('Apple Music Rust')) 'not among the apps Windows offers'
