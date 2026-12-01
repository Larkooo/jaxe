# jaxe Launcher v1 (.NET 8 WPF)

Portable Windows 10/11 GUI launcher implementing `docs/GUI-LAUNCHER-SPEC.md`:

- **First-Run Setup Wizard**: validates the runtime folder (`jaxe.exe`, `D3D12\D3D12Core.dll`, `fidelityfx`), validates the unpacked console title folder (`MicrosoftGame.config`, refuses selecting the runtime as the title), detects GPU/VRAM/RAM/pagefile/Smart App Control, and writes `config.bat` + `launcher_prefs.bat` in **UTF-8 without BOM**.
- **Home & Wave Badge**: displays the current Wave from `WAVE.json` + SHA-256 verification against `SHA256SUMS.txt`, official profiles (`Balanced`, `Low-Commit NVMe`, `Max FPS CBV`, `Safe Mode`, `Wave 13 FPS`), independent Frame Generation checkbox (explicitly noting that displayed frames double while native FPS is unchanged), and opt-in `JAXE_SKIP_INTRO=1`.
- **Settings & Customizer**: exposes only verified runtime switches with a live description panel, JSON preset save/load, `.bat` export, and locked safety invariants (`JAXE_COMPUTE_WAIT_MS=5000`, `JAXE_SCALAR_SPLITS=0`, `JAXE_SKIP_PIPELINES`).
- **Tools**: live `warm --used --jobs 6` runner, save backup/restore, confirmed UAC 16 GB pagefile helper, logs folder shortcut, and on-click GitHub Wave check (no auto-download).
- **Offline Sanitized Bug Report**: collects Wave/SHA/hardware/logs, strips personal paths/username/PC name/IP/MAC/emails/tokens, shows a full preview before saving a local `.zip`, with zero background telemetry.

## Build from source

Install the [.NET 8 SDK](https://dotnet.microsoft.com/download/dotnet/8.0) on Windows and run:

```powershell
dotnet publish tools/launcher/JaxeLauncher.csproj -c Release -r win-x64 -o dist/launcher
```

This outputs a single portable executable: `dist/launcher/jaxe Launcher.exe`. Place it next to `jaxe.exe` in your release folder. Existing `.bat` scripts and `jaxe.bat --no-gui` stay fully compatible.
