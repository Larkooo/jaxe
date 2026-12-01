using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.Intrinsics.X86;
using System.Text.RegularExpressions;
using Microsoft.Win32;

namespace JaxeLauncher.Services;

public sealed record HardwareReport(
    string OsCaption,
    string CpuName,
    int LogicalCores,
    bool HasAvx2,
    string PrimaryGpu,
    double VramGb,
    string GpuDriver,
    bool HasAmd,
    bool HasNvidiaOnly,
    bool HasRdna1OrOlder,
    double RamGb,
    double FreeVirtualGb,
    int PagefileAllocatedMb,
    int PagefilePeakMb,
    string SmartAppControlState,
    string SuggestedProfile,
    bool SuggestedFrameGen,
    bool LaunchBlocked,
    string BannerSeverity,
    string BannerHeadline,
    string BannerDetail,
    string? ExternalLinkUrl,
    string? ExternalLinkLabel
);

public static class HardwareDetector
{
    public const string NvidiaForkUrl = "upstream";

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
    private struct MemoryStatusEx
    {
        public uint dwLength;
        public uint dwMemoryLoad;
        public ulong ullTotalPhys;
        public ulong ullAvailPhys;
        public ulong ullTotalPageFile;
        public ulong ullAvailPageFile;
        public ulong ullTotalVirtual;
        public ulong ullAvailVirtual;
        public ulong ullAvailExtendedVirtual;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Auto, SetLastError = true)]
    private static extern bool GlobalMemoryStatusEx(ref MemoryStatusEx lpBuffer);

    public static HardwareReport Detect()
    {
        var osCaption = ReadOsCaption();
        var cpuName = ReadCpuName();
        var logicalCores = Environment.ProcessorCount;
        var hasAvx2 = Avx2.IsSupported;

        var (primaryGpu, vramGb, driver, hasAmd, hasNvidia, hasRdna1OrOlder) = ReadGpus();
        var (ramGb, freeVirtualGb, pagefileAllocMb, pagefilePeakMb) = ReadMemory();
        var sacState = ReadSmartAppControl();

        bool hasNvidiaOnly = !hasAmd && hasNvidia;
        bool isVeryLowVram = vramGb > 0 && vramGb < 5.5;
        bool is6GbVram = vramGb >= 5.5 && vramGb <= 6.5;
        bool is8GbVram = vramGb > 6.5 && vramGb <= 8.5;

        string suggestedProfile = (is8GbVram || is6GbVram || isVeryLowVram)
            ? "safe"
            : (ramGb > 0 && ramGb <= 16.5 && freeVirtualGb < 14.0 ? "low_commit" : "balanced");
        bool suggestedFg = !(is8GbVram || is6GbVram || isVeryLowVram);

        bool blocked = false;
        string severity = "ok";
        string headline = $"AMD GPU ready ({primaryGpu}, {vramGb:0.#} GB VRAM) | {ramGb:0.#} GB RAM";
        string detail = $"Free virtual memory: {freeVirtualGb:0.#} GB. Recommended profile: {suggestedProfile}.";
        string? extUrl = null;
        string? extLabel = null;

        if (!hasAvx2)
        {
            blocked = true;
            severity = "error";
            headline = "CPU does not support AVX2";
            detail = "Xbox Series binaries require AVX2 instructions. This CPU cannot run the title.";
        }
        else if (hasNvidiaOnly)
        {
            blocked = true;
            severity = "error";
            headline = $"NVIDIA GPU detected ({primaryGpu}) — AMD RDNA2+ only";
            detail = "This jaxe build targets AMD RDNA2+ GPUs. An NVIDIA version is planned later with no release date. For NVIDIA GPUs today, use the community fork.";
            extUrl = NvidiaForkUrl;
            extLabel = "Open community NVIDIA fork";
        }
        else if (!hasAmd && !string.IsNullOrWhiteSpace(primaryGpu))
        {
            blocked = true;
            severity = "error";
            headline = $"Unsupported GPU detected ({primaryGpu})";
            detail = "This build requires an AMD RDNA2 or newer GPU (RX 6000 / 7000 / 9000 series) with DX12 Ultimate Mesh Shaders.";
        }
        else if (hasRdna1OrOlder)
        {
            blocked = true;
            severity = "error";
            headline = $"Older AMD GPU detected ({primaryGpu})";
            detail = "DX12 Ultimate Mesh Shaders (RDNA2 RX 6000+ or newer) are required. RDNA1 (RX 5000) and older cards are not supported.";
        }
        else if (isVeryLowVram)
        {
            blocked = true;
            severity = "error";
            headline = $"Insufficient VRAM ({vramGb:0.#} GB detected)";
            detail = "At least 8 GB VRAM is required (6 GB is rough/experimental). 4 GB and smaller GPUs run out of memory or show a black screen.";
        }
        else if (is6GbVram)
        {
            severity = "warn";
            headline = $"6 GB VRAM detected ({primaryGpu}) — experimental";
            detail = "Use Safe Mode with Frame Generation OFF to reduce VRAM pressure.";
        }
        else if (is8GbVram)
        {
            severity = "info";
            headline = $"8 GB VRAM detected ({primaryGpu}) — Safe Mode suggested";
            detail = "Safe Mode (65% texture room / 2048 MB targets / 768 MB buffers) is pre-selected for smooth 8 GB play.";
        }
        else if (sacState == "enforced")
        {
            severity = "warn";
            headline = "Windows Smart App Control is Enforced";
            detail = "Windows may silently block unsigned DLLs (B12) and stop launch with an empty log. See Tools or Windows Security if launch fails immediately.";
        }
        else if (ramGb > 0 && ramGb <= 16.5 && freeVirtualGb < 14.0)
        {
            severity = "warn";
            headline = $"16 GB RAM with low free virtual memory ({freeVirtualGb:0.#} GB)";
            detail = "Close browsers before launching, use Low-Commit NVMe, or run the 16–32 GB Pagefile helper in Tools.";
        }

        return new HardwareReport(
            OsCaption: osCaption,
            CpuName: cpuName,
            LogicalCores: logicalCores,
            HasAvx2: hasAvx2,
            PrimaryGpu: primaryGpu,
            VramGb: vramGb,
            GpuDriver: driver,
            HasAmd: hasAmd,
            HasNvidiaOnly: hasNvidiaOnly,
            HasRdna1OrOlder: hasRdna1OrOlder,
            RamGb: ramGb,
            FreeVirtualGb: freeVirtualGb,
            PagefileAllocatedMb: pagefileAllocMb,
            PagefilePeakMb: pagefilePeakMb,
            SmartAppControlState: sacState,
            SuggestedProfile: suggestedProfile,
            SuggestedFrameGen: suggestedFg,
            LaunchBlocked: blocked,
            BannerSeverity: severity,
            BannerHeadline: headline,
            BannerDetail: detail,
            ExternalLinkUrl: extUrl,
            ExternalLinkLabel: extLabel
        );
    }

    private static string ReadOsCaption()
    {
        try
        {
            using var key = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
            var product = key?.GetValue("ProductName")?.ToString() ?? "Windows";
            var build = key?.GetValue("CurrentBuildNumber")?.ToString() ?? "";
            var ubr = key?.GetValue("UBR")?.ToString() ?? "";
            if (int.TryParse(build, out int b) && b >= 22000 && product.Contains("Windows 10"))
                product = product.Replace("Windows 10", "Windows 11");
            return string.IsNullOrEmpty(build) ? product : $"{product} (Build {build}{(string.IsNullOrEmpty(ubr) ? "" : "." + ubr)})";
        }
        catch
        {
            return RuntimeInformation.OSDescription;
        }
    }

    private static string ReadCpuName()
    {
        try
        {
            using var key = Registry.LocalMachine.OpenSubKey(@"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
            var name = key?.GetValue("ProcessorNameString")?.ToString()?.Trim();
            if (!string.IsNullOrWhiteSpace(name))
                return Regex.Replace(name, @"\s+", " ");
        }
        catch { }
        return "Unknown CPU";
    }

    private static (string Name, double VramGb, string Driver, bool HasAmd, bool HasNvidia, bool HasRdna1OrOlder) ReadGpus()
    {
        string bestName = "Unknown GPU";
        string bestDriver = "Unknown";
        ulong bestVram = 0;
        bool hasAmd = false;
        bool hasNvidia = false;
        bool hasRdna1OrOlder = false;
        bool hasRdna2OrNewer = false;

        try
        {
            const string classPath = @"SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
            using var root = Registry.LocalMachine.OpenSubKey(classPath);
            if (root != null)
            {
                foreach (var sub in root.GetSubKeyNames())
                {
                    if (!Regex.IsMatch(sub, @"^\d{4}$")) continue;
                    using var adapter = root.OpenSubKey(sub);
                    if (adapter == null) continue;
                    var desc = adapter.GetValue("DriverDesc")?.ToString()?.Trim();
                    if (string.IsNullOrWhiteSpace(desc)) continue;
                    if (desc.Contains("Microsoft Basic", StringComparison.OrdinalIgnoreCase)) continue;

                    ulong vram = ReadVramBytes(adapter);
                    var driver = adapter.GetValue("DriverVersion")?.ToString()?.Trim() ?? "Unknown";

                    bool isAmd = desc.Contains("AMD", StringComparison.OrdinalIgnoreCase) ||
                                 desc.Contains("Radeon", StringComparison.OrdinalIgnoreCase);
                    bool isNvidia = desc.Contains("NVIDIA", StringComparison.OrdinalIgnoreCase) ||
                                    desc.Contains("GeForce", StringComparison.OrdinalIgnoreCase) ||
                                    desc.Contains("RTX ", StringComparison.OrdinalIgnoreCase) ||
                                    desc.Contains("GTX ", StringComparison.OrdinalIgnoreCase);

                    if (isAmd)
                    {
                        hasAmd = true;
                        bool old = Regex.IsMatch(desc, @"RX\s*5[0-9]{3}|RX\s*[45][0-9]{2}|Vega|R9\s|R7\s", RegexOptions.IgnoreCase);
                        if (old) hasRdna1OrOlder = true;
                        else hasRdna2OrNewer = true;
                    }
                    if (isNvidia) hasNvidia = true;

                    // Prefer AMD discrete adapter with largest VRAM.
                    bool prefer = vram > bestVram || (isAmd && vram == bestVram && !bestName.Contains("Radeon", StringComparison.OrdinalIgnoreCase));
                    if (prefer || bestName == "Unknown GPU")
                    {
                        bestName = desc;
                        bestVram = vram;
                        bestDriver = driver;
                    }
                }
            }
        }
        catch { }

        if (hasRdna2OrNewer) hasRdna1OrOlder = false;
        double vramGb = bestVram > 0 ? Math.Round(bestVram / (1024.0 * 1024.0 * 1024.0), 1) : 0.0;
        return (bestName, vramGb, bestDriver, hasAmd, hasNvidia, hasRdna1OrOlder);
    }

    private static ulong ReadVramBytes(RegistryKey adapter)
    {
        var raw = adapter.GetValue("HardwareInformation.qwMemorySize")
                  ?? adapter.GetValue("HardwareInformation.MemorySize");
        return raw switch
        {
            long l when l > 0 => (ulong)l,
            ulong u => u,
            int i when i > 0 => (ulong)i,
            uint u32 => u32,
            byte[] b when b.Length >= 8 => BitConverter.ToUInt64(b, 0),
            byte[] b when b.Length >= 4 => BitConverter.ToUInt32(b, 0),
            _ => 0
        };
    }

    private static (double RamGb, double FreeVirtualGb, int PagefileAllocMb, int PagefilePeakMb) ReadMemory()
    {
        var st = new MemoryStatusEx { dwLength = (uint)Marshal.SizeOf<MemoryStatusEx>() };
        if (!GlobalMemoryStatusEx(ref st))
            return (0, 0, 0, 0);

        double ramGb = Math.Round(st.ullTotalPhys / (1024.0 * 1024.0 * 1024.0), 1);
        double freeVirtGb = Math.Round(st.ullAvailPageFile / (1024.0 * 1024.0 * 1024.0), 1);
        int pfAllocMb = (int)Math.Max(0, (st.ullTotalPageFile - st.ullTotalPhys) / (1024 * 1024));
        int pfUsedMb = (int)Math.Max(0, (st.ullTotalPageFile - st.ullAvailPageFile) / (1024 * 1024));
        return (ramGb, freeVirtGb, pfAllocMb, pfUsedMb);
    }

    private static string ReadSmartAppControl()
    {
        try
        {
            using var key = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\CI\Policy");
            var val = key?.GetValue("VerifiedAndReputablePolicyState");
            if (val is int i)
            {
                return i switch
                {
                    0 => "off",
                    1 => "enforced",
                    2 => "evaluation",
                    _ => $"unknown({i})"
                };
            }
        }
        catch { }
        return "not-present";
    }
}
