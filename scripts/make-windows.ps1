# Makes the zip that Forb updates itself with, and the setup for players, on Windows.
# The setup needs NSIS, and a signed release needs minisign.
$ErrorActionPreference = "Stop"
Set-Location "$PSScriptRoot\.."

# A parameter with a name would take options like -p for itself.
function Run {
    $program, $options = $args
    & $program @options
    if ($LASTEXITCODE -ne 0) { throw "$program failed" }
}

$target = "x86_64-pc-windows-msvc"
$version = (Select-String -Path forb-gpui\Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
# Without this, Forb needs a runtime of Visual Studio that not every computer has.
$env:RUSTFLAGS = "-C target-feature=+crt-static"
Run cargo build --release --locked -p forb-gpui --target $target

$built = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
$folder = "target\Forb-windows"
if (Test-Path $folder) { Remove-Item -Recurse $folder }
New-Item -ItemType Directory $folder | Out-Null
Copy-Item "$built\$target\release\forb-gpui.exe" "$folder\forb.exe"

$zip = "target\Forb-$version-windows-x86_64.zip"
Compress-Archive -Force -Path "$folder\forb.exe" -DestinationPath $zip
Write-Output "Made $zip"

$nsis = Get-Command makensis -ErrorAction SilentlyContinue
$nsis = if ($nsis) { $nsis.Source } else { "${env:ProgramFiles(x86)}\NSIS\makensis.exe" }
if (Test-Path $nsis) {
    $setup = "$PWD\target\Forb-$version-windows-x86_64-setup.exe"
    Run $nsis /V2 "/DVERSION=$version" "/DNUMBERS=$($version.Split('-')[0])" "/DPROGRAM=$PWD\$folder\forb.exe" "/DOUT=$setup" forb-gpui\assets\windows\Forb.nsi
    Write-Output "Made $setup"
} else {
    Write-Output "Without NSIS, there's no setup"
}

if ((Get-Item forb-core\signing.pub).Length -gt 0 -and -not (Get-Command minisign -ErrorAction SilentlyContinue)) {
    Write-Output "Not signed, because minisign isn't here"
} elseif ((Get-Item forb-core\signing.pub).Length -gt 0) {
    Run minisign -S -x "$zip.minisig" -m $zip -t "Forb $version"
    Write-Output "The release on GitHub needs $zip.minisig too"
} else {
    Write-Output "Without a key in forb-core\signing.pub, Forb only shows that there's an update"
}
