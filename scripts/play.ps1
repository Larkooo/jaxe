# Starts the title with the settings this fork is played with (README.md, "How to run it").
#   scripts\play.ps1 -Exe <path of your own copy's executable>
# -Safe         without the newer, faster ways (the first thing to try when something is wrong)
# -RayTracing   the title's own ray-traced indirect light: lit interiors, about a third slower
# -Build        target\diag (the default, the build all measurements are of) or target\release
# -More         other settings: -More @{JAXE_PANEL='1'}
# Run it from a normal window, not as administrator: the driver then keeps its shader cache elsewhere.
param(
    [Parameter(Mandatory)][string]$Exe,
    [switch]$Safe,
    [switch]$RayTracing,
    [ValidateSet('diag', 'release')][string]$Build = 'diag',
    [hashtable]$More = @{}
)
$settings = @{
    JAXE_TEXTURE_NO_WAIT = '1'; JAXE_RELAY = '2'; JAXE_WIDE_BACK = '1'; JAXE_CARD_REHASH_RUNS = '1'
    JAXE_JOIN_COPIES = '1'; JAXE_INDIRECT_WINDOW = '1'; JAXE_RELAY_COPY = '1'; JAXE_CARD_STEPS = '2'
    JAXE_INDIRECT_BATCH = '2'; JAXE_MAP_THREADS = '1'; JAXE_TITLE_PRIORITIES = '0'; JAXE_CARD_AWAKE = '1'
    JAXE_SHOW_AFTER = '1'; JAXE_AMBIENT = '0.8'; JAXE_D3D12_DRED = 'light'
}
if ($Safe) {
    $settings.JAXE_UNDER_WIDE = '0'; $settings.JAXE_LAND_ECHO = '0'
} else {
    $settings.JAXE_THIN = '1'; $settings.JAXE_JOIN_PARTS = '8'; $settings.JAXE_UPLOAD_AHEAD = '1'
}
if ($RayTracing) { $settings.JAXE_BVH_BUILDER = '1' }
foreach ($k in $More.Keys) { $settings[$k] = $More[$k] }

$jaxe = Join-Path $PSScriptRoot "..\target\$Build\jaxe.exe"
if (-not (Test-Path $jaxe)) { Write-Host "No $jaxe. Build it first (README.md)."; exit 1 }
if (-not (Test-Path $Exe)) { Write-Host "No $Exe."; exit 1 }
# (Other settings left over in this window go; where your files are stays.)
$paths = 'JAXE_CONFIG', 'JAXE_GAME_DIR', 'JAXE_CACHE_DIR', 'JAXE_DATA_DIR', 'JAXE_FIDELITYFX_DIR'
$inherited = @(Get-ChildItem Env:JAXE_* | Where-Object { $_.Name -notin $paths })
foreach ($entry in $inherited) { Remove-Item "Env:$($entry.Name)" }
foreach ($k in $settings.Keys) { Set-Item "Env:$k" $settings[$k] }
$discarded = $inherited | Where-Object {
    $_.Name -notin $More.Keys -and -not $_.Value.Equals([Environment]::GetEnvironmentVariable($_.Name))
} | Sort-Object Name
if ($discarded) {
    Write-Host "Discarded inherited values for $($discarded.Name -join ', '). Use -More to pass them explicitly."
}
$Exe = (Resolve-Path $Exe).Path
Push-Location (Join-Path $PSScriptRoot '..')   # jaxe.toml is looked for here
try { & $jaxe run $Exe --execute } finally { Pop-Location }
