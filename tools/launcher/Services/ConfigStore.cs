using System.IO;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace JaxeLauncher.Services;

public sealed record WaveInfo(
    int? WaveNumber,
    string Channel,
    string Commit,
    string Date,
    string RuntimeSha256,
    bool? ShaMatchesSums,
    bool WaveJsonPresent
);

public sealed record ValidationResult(bool Ok, string Title, string Detail);

public sealed record LauncherPrefs(
    string Profile,
    bool FrameGen,
    bool SkipIntro
);

public static class ConfigStore
{
    private static readonly UTF8Encoding Utf8NoBom = new(encoderShouldEmitUTF8Identifier: false);

    public static string FindRootDir()
    {
        var dir = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
        if (File.Exists(Path.Combine(dir, "jaxe.exe")))
            return dir;
        // Also support running from tools/launcher/bin during development.
        var cur = new DirectoryInfo(dir);
        for (int i = 0; i < 6 && cur != null; i++, cur = cur.Parent)
        {
            if (File.Exists(Path.Combine(cur.FullName, "jaxe.exe")) ||
                File.Exists(Path.Combine(cur.FullName, "jaxe.bat")))
                return cur.FullName;
        }
        return dir;
    }

    public static ValidationResult ValidateRuntimeFolder(string rootDir)
    {
        var missing = new List<string>();
        if (!File.Exists(Path.Combine(rootDir, "jaxe.exe")))
            missing.Add("jaxe.exe");
        if (!File.Exists(Path.Combine(rootDir, "D3D12", "D3D12Core.dll")))
            missing.Add(@"D3D12\D3D12Core.dll (Windows 10 Agility SDK)");
        if (!File.Exists(Path.Combine(rootDir, "fidelityfx", "amd_fidelityfx_upscaler_dx12.dll")))
            missing.Add(@"fidelityfx\amd_fidelityfx_upscaler_dx12.dll");

        if (missing.Count > 0)
        {
            return new ValidationResult(
                false,
                "Incomplete jaxe runtime folder",
                "Missing required runtime files:\n- " + string.Join("\n- ", missing) +
                "\n\nRe-extract the complete jaxe release zip into one folder."
            );
        }
        return new ValidationResult(true, "Runtime folder valid", rootDir);
    }

    public static ValidationResult ValidateGameExe(string gameExePath, string rootDir)
    {
        if (string.IsNullOrWhiteSpace(gameExePath))
            return new ValidationResult(false, "No executable selected", "Click Browse and pick the unpacked console title executable inside its full game folder.");

        var full = Path.GetFullPath(gameExePath.Trim().Trim('"'));
        var fileName = Path.GetFileName(full);

        if (fileName.Equals("jaxe.exe", StringComparison.OrdinalIgnoreCase) ||
            fileName.Equals("jaxe Launcher.exe", StringComparison.OrdinalIgnoreCase) ||
            fileName.Equals("jaxe.exe", StringComparison.OrdinalIgnoreCase))
        {
            return new ValidationResult(
                false,
                "That is the jaxe runtime, not your title executable",
                "Select the unpacked console title .exe inside your game folder. Do not point the launcher at jaxe.exe or the launcher itself."
            );
        }

        if (!File.Exists(full))
        {
            return new ValidationResult(
                false,
                "Executable not found",
                $"The file does not exist:\n{full}\n\nClick Browse to pick the correct path."
            );
        }

        var dir = Path.GetDirectoryName(full) ?? "";
        if (dir.Equals(Path.GetFullPath(rootDir), StringComparison.OrdinalIgnoreCase))
        {
            return new ValidationResult(
                false,
                "Wrong folder selected (runtime folder)",
                "Your title executable must live in its own complete unpacked folder, not inside the jaxe launcher folder."
            );
        }

        if (!File.Exists(Path.Combine(dir, "MicrosoftGame.config")))
        {
            return new ValidationResult(
                false,
                "Incomplete game folder (MicrosoftGame.config missing)",
                "Copy the entire unpacked game folder, not just the .exe. A complete unpacked folder contains MicrosoftGame.config and the title's DLLs next to the executable."
            );
        }

        return new ValidationResult(true, "Title folder valid", full);
    }

    public static (string GameDir, string GameExe) ReadConfigBat(string rootDir)
    {
        var path = Path.Combine(rootDir, "config.bat");
        if (!File.Exists(path)) return ("", "");

        string gameDir = "";
        string gameExe = "";
        foreach (var line in File.ReadAllLines(path, Encoding.UTF8))
        {
            var mDir = Regex.Match(line, @"^\s*set\s+""GAME_DIR=([^""]*)""", RegexOptions.IgnoreCase);
            if (mDir.Success) gameDir = mDir.Groups[1].Value;
            var mExe = Regex.Match(line, @"^\s*set\s+""GAME_EXE=([^""]*)""", RegexOptions.IgnoreCase);
            if (mExe.Success) gameExe = mExe.Groups[1].Value;
        }
        if (!string.IsNullOrEmpty(gameDir) && !string.IsNullOrEmpty(gameExe))
            gameExe = gameExe.Replace("%GAME_DIR%", gameDir, StringComparison.OrdinalIgnoreCase);

        return (gameDir, gameExe);
    }

    public static void WriteConfigBat(string rootDir, string gameExeFullPath)
    {
        var full = Path.GetFullPath(gameExeFullPath.Trim().Trim('"'));
        var dir = Path.GetDirectoryName(full) ?? "";
        var exeName = Path.GetFileName(full);
        var content =
            "@echo off\r\n" +
            "REM Saved automatically by jaxe Launcher (UTF-8 no BOM)\r\n" +
            $"set \"GAME_DIR={dir}\"\r\n" +
            $"set \"GAME_EXE=%GAME_DIR%\\{exeName}\"\r\n";
        File.WriteAllText(Path.Combine(rootDir, "config.bat"), content, Utf8NoBom);
    }

    public static LauncherPrefs ReadPrefs(string rootDir, HardwareReport hw)
    {
        var path = Path.Combine(rootDir, "launcher_prefs.bat");
        string profile = hw.SuggestedProfile;
        bool fg = hw.SuggestedFrameGen;
        bool skipIntro = false;

        if (File.Exists(path))
        {
            foreach (var line in File.ReadAllLines(path, Encoding.UTF8))
            {
                var mFg = Regex.Match(line, @"set\s+""XEN_FRAMEGEN=([01])""", RegexOptions.IgnoreCase);
                if (mFg.Success) fg = mFg.Groups[1].Value == "1";
                var mSi = Regex.Match(line, @"set\s+""XEN_SKIP_INTRO=([01])""", RegexOptions.IgnoreCase);
                if (mSi.Success) skipIntro = mSi.Groups[1].Value == "1";
                var mPr = Regex.Match(line, @"set\s+""XEN_PROFILE=([^""]+)""", RegexOptions.IgnoreCase);
                if (mPr.Success) profile = mPr.Groups[1].Value.Trim().ToLowerInvariant();
            }
        }
        return new LauncherPrefs(profile, fg, skipIntro);
    }

    public static void WritePrefs(string rootDir, LauncherPrefs prefs)
    {
        var content =
            "@echo off\r\n" +
            $"set \"XEN_FRAMEGEN={(prefs.FrameGen ? "1" : "0")}\"\r\n" +
            $"set \"XEN_SKIP_INTRO={(prefs.SkipIntro ? "1" : "0")}\"\r\n" +
            $"set \"XEN_PROFILE={prefs.Profile}\"\r\n";
        File.WriteAllText(Path.Combine(rootDir, "launcher_prefs.bat"), content, Utf8NoBom);
    }

    public static WaveInfo ReadWaveInfo(string rootDir)
    {
        int? waveNum = null;
        string channel = "unknown";
        string commit = "unknown";
        string date = "";
        bool waveJsonPresent = false;

        var waveJsonPath = Path.Combine(rootDir, "WAVE.json");
        if (File.Exists(waveJsonPath))
        {
            try
            {
                using var doc = JsonDocument.Parse(File.ReadAllText(waveJsonPath, Encoding.UTF8));
                var root = doc.RootElement;
                if (root.TryGetProperty("wave", out var w) && w.TryGetInt32(out int wn)) waveNum = wn;
                if (root.TryGetProperty("channel", out var ch)) channel = ch.GetString() ?? "unknown";
                if (root.TryGetProperty("commit", out var cm)) commit = cm.GetString() ?? "unknown";
                if (root.TryGetProperty("date", out var dt)) date = dt.GetString() ?? "";
                waveJsonPresent = true;
            }
            catch { }
        }

        string sha = ComputeSha256(Path.Combine(rootDir, "jaxe.exe"));
        bool? matches = null;
        var sumsPath = Path.Combine(rootDir, "SHA256SUMS.txt");
        if (!string.IsNullOrEmpty(sha) && File.Exists(sumsPath))
        {
            foreach (var line in File.ReadAllLines(sumsPath, Encoding.UTF8))
            {
                if (line.Contains("jaxe.exe", StringComparison.OrdinalIgnoreCase))
                {
                    var token = line.Trim().Split(new[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries).FirstOrDefault();
                    if (!string.IsNullOrEmpty(token))
                        matches = token.Equals(sha, StringComparison.OrdinalIgnoreCase);
                }
            }
        }

        return new WaveInfo(waveNum, channel, commit, date, sha, matches, waveJsonPresent);
    }

    public static string ComputeSha256(string filePath)
    {
        if (!File.Exists(filePath)) return "";
        try
        {
            using var fs = File.OpenRead(filePath);
            var hash = SHA256.HashData(fs);
            return Convert.ToHexString(hash).ToLowerInvariant();
        }
        catch
        {
            return "";
        }
    }
}
