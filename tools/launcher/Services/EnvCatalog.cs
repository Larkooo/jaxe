using System.IO;
using System.Text;
using System.Text.Json;

namespace JaxeLauncher.Services;

public sealed record SettingMeta(
    string Key,
    string Label,
    string Category,
    string Summary,
    string Impact,
    string DefaultValue,
    string[] AllowedValues
);

public sealed class CustomOverrides
{
    public bool VSync { get; set; }
    public bool AllowTearing { get; set; } = true;
    public bool HudlessFg { get; set; } = true;
    public bool OverlayEnabled { get; set; } = true;
    public string OverlayCorner { get; set; } = "top-right";
    public string FilePhysical { get; set; } = "auto";
    public bool ExperimentalCbv { get; set; }
    public int PipelineWorkers { get; set; } = 4;
    public int SubmitFrames { get; set; } = 2;
    public int JoinParts { get; set; } = 16;
    public bool HelperPriority { get; set; } = true;
    public bool PortDescriptors { get; set; } = true;
    public int ThinThreads { get; set; } = 4;
    public bool HeapRecheck { get; set; } = true;
    public int? PipelineWaitMs { get; set; }
    public bool LaneCore { get; set; }
    public bool Customized { get; set; }
}

public static class EnvCatalog
{
    public static readonly (string Key, string Title, string Blurb)[] Profiles =
    {
        ("balanced", "Balanced (Default, 12-16+ GB VRAM)", "Official 16 GB RAM / Auto-VRAM profile. Full safety shields, 4 pipeline workers, 4 thin threads."),
        ("low_commit", "Low-Commit NVMe (16 GB RAM / Small Pagefile)", "Forces JAXE_FILE_PHYSICAL=1 to keep commit low. Recommended on NVMe SSDs only."),
        ("cbv_exp", "Max FPS Experimental (PORT_CBV)", "Enables experimental constant-buffer port (PORT_CBV=1, PLACE=1, SHADOW=2). Revert if graphical glitches occur."),
        ("safe", "Safe Mode (8-12 GB VRAM / Live-Budget Fit)", "Verified 8 GB VRAM budgets (65% texture room, 2048 MB targets, 768 MB buffers). Pair with FG OFF when troubleshooting."),
        ("wave13_fps", "Wave 13 FPS Experimental (Opt-In)", "Balanced plus HEAP_RECHECK=0, PIPELINE_WAIT_MS=16, LANE_CORE=1. Run Warm Shaders first so pipelines are ready.")
    };

    public static readonly SettingMeta[] Metadata =
    {
        new("JAXE_FIDELITYFX_FRAMEGEN", "AMD FidelityFX Frame Generation", "Display",
            "Interpolates one displayed frame between each native frame. Doubles displayed FPS while native FPS stays unchanged.",
            "Smoother motion; adds ~1 frame latency and ~300-400 MB VRAM. Turn OFF for pure native benchmarking or 8 GB VRAM troubleshooting.",
            "1", new[] { "0", "1" }),
        new("JAXE_SKIP_INTRO", "Skip startup intro videos", "Startup",
            "Fast-forwards pre-roll Bink boot clips right to their last frame before 3D world rendering begins.",
            "Faster startup without touching game files. Automatically disables itself once the 3D world loads, leaving in-game videos untouched.",
            "0", new[] { "0", "1" }),
        new("JAXE_VSYNC", "VSync", "Display",
            "Synchronizes presentation to monitor refresh rate.",
            "Reduces screen tearing at the cost of extra input latency; Safe Mode defaults VSync ON.",
            "0", new[] { "0", "1" }),
        new("JAXE_ALLOW_TEARING", "Allow Tearing", "Display",
            "Permits DXGI_PRESENT_ALLOW_TEARING when VSync is off (lowest latency, VRR/FreeSync friendly).",
            "Minimal latency on FreeSync/VRR monitors.",
            "1", new[] { "0", "1" }),
        new("JAXE_FRAMEGEN_HUDLESS", "HUD-less Frame Generation", "Display",
            "Passes the HUD-less backbuffer to FidelityFX Frame Generation to prevent UI ghosting.",
            "Sharper minimap and HUD text when Frame Generation is ON.",
            "1", new[] { "0", "1" }),
        new("JAXE_PANEL", "F3 Performance Overlay", "Overlay",
            "Shows the built-in jaxe telemetry HUD (native/FG FPS, frame-time graph, GPU/VRAM/RAM/CPU). Toggle anytime with F3.",
            "Negligible overhead. The automatic shader-compilation banner appears whenever shaders compile even if F3 is hidden.",
            "1", new[] { "0", "1" }),
        new("JAXE_PANEL_POS", "Overlay Corner", "Overlay",
            "Selects which screen corner holds the F3 overlay.",
            "Defaults to top-right so top-left quest text stays clear.",
            "top-right", new[] { "top-right", "top-left", "bottom-right", "bottom-left" }),
        new("JAXE_FILE_PHYSICAL", "File-backed Physical Memory", "Memory",
            "Controls whether console physical memory backs onto a disk file instead of RAM commit (auto, 1=on, 0=off).",
            "Setting 1 (Low-Commit NVMe) cuts Windows commit usage dramatically on 16 GB RAM PCs. Avoid 1 on slow SATA/HDD drives.",
            "auto", new[] { "auto", "1", "0" }),
        new("JAXE_PIPELINE_WORKERS", "Shader Pipeline Workers", "CPU",
            "Number of background worker threads compiling host D3D12 pipelines.",
            "4 is balanced on 6-core CPUs. Lowering to 2 slows shader compilation noticeably; pre-warm with Warm Shaders instead.",
            "4", new[] { "2", "4", "6" }),
        new("JAXE_THIN_THREADS", "Command-List Translation Threads", "CPU",
            "Worker threads translating console draw lists in parallel.",
            "4 is default on 6-core CPUs; 6 may raise native FPS on 6C/12T or 8C+ CPUs.",
            "4", new[] { "4", "6", "8" }),
        new("JAXE_JOIN_PARTS", "Joined List Parts", "CPU",
            "Controls how command list translation splits work across threads.",
            "16 is default; 12 is used in Safe Mode.",
            "16", new[] { "8", "12", "16" }),
        new("JAXE_SUBMIT_FRAMES", "Max In-Flight Submit Frames", "CPU",
            "How many frames may be submitted ahead of the GPU.",
            "2 gives higher throughput; 1 reduces VRAM/latency in Safe Mode.",
            "2", new[] { "1", "2" }),
        new("JAXE_HELPER_PRIORITY", "Below-Normal Helper Priority", "CPU",
            "Runs background workers at below-normal OS priority so main render threads stay responsive.",
            "Recommended ON on 6-core CPUs.",
            "1", new[] { "0", "1" }),
        new("JAXE_PORT_DESCRIPTORS", "Descriptor Write Hooks (Port #2)", "CPU",
            "Intercepts console descriptor stores directly to avoid scanning full heaps.",
            "Major CPU win in dense city scenes. Disabled only in Safe Mode troubleshooting.",
            "1", new[] { "0", "1" }),
        new("JAXE_HEAP_RECHECK", "Heap Recheck", "Experimental",
            "Re-checks descriptor heap entries for changes. Turning OFF (0) saves CPU in Wave 13 FPS profile.",
            "Part of Wave 13 FPS experimental profile.",
            "1", new[] { "1", "0" }),
        new("JAXE_PIPELINE_WAIT_MS", "Per-Frame Pipeline Wait Budget (ms)", "Experimental",
            "How long a frame waits for an uncompiled pipeline before skipping the draw. Leave blank for default (500 ms), or 16 in Wave 13 FPS after warming shaders.",
            "Always run Warm Shaders first when using 16 ms so lighting shaders are already cached. Does NOT lower JAXE_COMPUTE_WAIT_MS (stays 5000).",
            "", new[] { "", "16", "24", "100" }),
        new("JAXE_LANE_CORE", "Pin Presenting Lane Core", "Experimental",
            "Pins the presenting/submitting lane thread to its own CPU core.",
            "Part of Wave 13 FPS experimental profile.",
            "0", new[] { "0", "1" }),
        new("JAXE_PORT_CBV", "Experimental CBV Port", "Experimental",
            "Enables JAXE_PORT_CBV=1, JAXE_PORT_CBV_PLACE=1, JAXE_PORT_CBV_SHADOW=2.",
            "Can increase FPS on some scenes; disable if you see missing geometry or crashes.",
            "0", new[] { "0", "1" })
    };

    public static Dictionary<string, string> BuildLaunchEnv(
        string rootDir,
        string gameDir,
        LauncherPrefs prefs,
        CustomOverrides? custom)
    {
        var env = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            ["JAXE_GAME_DIR"] = gameDir,
            ["JAXE_CACHE_DIR"] = Path.Combine(rootDir, "cache"),
            ["JAXE_DATA_DIR"] = Path.Combine(rootDir, "data"),
            ["JAXE_FIDELITYFX_DIR"] = Path.Combine(rootDir, "fidelityfx"),
            ["JAXE_LOG"] = "info",
            ["JAXE_LOG_FILE"] = Path.Combine(rootDir, "logs", "last_run.log"),

            // Solved invariants — never quietly broken
            ["JAXE_FSR_PC"] = "1",
            ["JAXE_AMBIENT"] = "0.75",
            ["JAXE_AMBIENT_AIR"] = "1.5",
            ["JAXE_AMBIENT_REFLECT"] = "1.0",
            ["JAXE_SCALAR_SPLITS"] = "0",
            ["JAXE_COMPUTE_WAIT_MS"] = "5000",
            ["JAXE_COMPUTE_LATE_WAIT_MS"] = "400",
            ["JAXE_SKIP_PIPELINES"] = "240cb516c1af0bc3",

            // Frame Generation (independent checkbox)
            ["JAXE_FIDELITYFX_FRAMEGEN"] = prefs.FrameGen ? "1" : "0",
            ["JAXE_FRAMEGEN_AHEAD"] = "1",
            ["JAXE_FRAMEGEN_HUDLESS"] = "1",
            ["JAXE_ALLOW_TEARING"] = "1",
            ["JAXE_VSYNC"] = "0",
            ["JAXE_FRAME_INTERVAL_MS"] = "16.667",

            // Official Balanced 16 GB block (exact parity with jaxe.bat)
            ["JAXE_HELPER_PRIORITY"] = "1",
            ["JAXE_SUBMIT_FRAMES"] = "2",
            ["JAXE_CARD_STEPS"] = "2",
            ["JAXE_PLACED_ORDER"] = "1",
            ["JAXE_FETCH_CHECK"] = "1",
            ["JAXE_TEXTURE_NO_WAIT"] = "1",
            ["JAXE_TEXTURE_LOOK_MS"] = "350",
            ["JAXE_RELAY"] = "2",
            ["JAXE_WIDE_BACK"] = "1",
            ["JAXE_WIDE_SPIN"] = "100",
            ["JAXE_CARD_REHASH_RUNS"] = "1",
            ["JAXE_JOIN_COPIES"] = "1",
            ["JAXE_JOIN_BARRIERS"] = "1",
            ["JAXE_UP_QUEUE"] = "1",
            ["JAXE_INDIRECT_WINDOW"] = "0",
            ["JAXE_RELAY_COPY"] = "1",
            ["JAXE_INDIRECT_BATCH"] = "1",
            ["JAXE_MAP_THREADS"] = "1",
            ["JAXE_CARD_AWAKE"] = "1",
            ["JAXE_SHOW_AFTER"] = "1",
            ["JAXE_KEEP_SHOWN"] = "2",
            ["JAXE_TEXTURE_AWAY_MS"] = "10000",
            ["JAXE_THIN"] = "1",
            ["JAXE_THIN_THREADS"] = Environment.ProcessorCount >= 16 ? "8" : "4",
            ["JAXE_LAND_THREADS"] = Environment.ProcessorCount >= 16 ? "4" : "3",
            ["JAXE_LAND_SKIP"] = "1",
            ["JAXE_JOIN_PARTS"] = "16",
            ["JAXE_UPLOAD_AHEAD"] = "1",
            ["JAXE_HOLES_ONCE"] = "30",
            ["JAXE_FILE_CACHE"] = "1",
            ["JAXE_WC_NO_BACK"] = "1",
            ["JAXE_WC_KEEP_STORES"] = "1",
            ["JAXE_CLOSED_PLAN"] = "1",
            ["JAXE_PORT_JOURNAL"] = "1",
            ["JAXE_PORT_GUARD"] = "1",
            ["JAXE_PORT_DESCRIPTORS"] = "1",
            ["JAXE_SWEEP_ASYNC"] = "1",
            ["JAXE_LIBRARY"] = "1",
            ["JAXE_LIBRARY_STORE_LATER"] = "1",
            ["JAXE_LIBRARY_SAVE_S"] = "60",
            ["JAXE_PIPELINE_BOOK"] = "1",
            ["JAXE_PIPELINE_WORKERS"] = Environment.ProcessorCount >= 16 ? "8" : "4",
            ["JAXE_LANE_CORE"] = Environment.ProcessorCount >= 12 ? "1" : "0",
            ["JAXE_ECORE_OFFLOAD"] = "1",
            ["JAXE_BUFFERS_AHEAD"] = "4096",
            ["JAXE_UP_QUEUE_KEEP_MB"] = "256",
            ["JAXE_GPU_DETILE"] = "1",
            ["JAXE_LEGACY_MUL"] = "data",
            ["JAXE_CARD_AWAKE"] = "1",
            ["JAXE_JOIN_BORROW"] = "1",
            ["JAXE_JOIN_SEND"] = "1",
            ["JAXE_INDIRECT_BATCH_WIDE"] = "1",
            ["JAXE_TITLE_CBV_ALIGN"] = "all",
            ["JAXE_TITLE_RING_PAGES"] = "64",
            ["JAXE_TITLE_PUMP_RETIRE"] = "1",
            ["JAXE_DSTORAGE_STAGING_MB"] = "256",
            ["JAXE_RESIDENCY"] = "1",
            ["JAXE_SEGMENT_TIGHT"] = "92",
            ["JAXE_STAGING_IDLE_MS"] = "1500",
            ["JAXE_WINDOW_IDLE_MS"] = "2500",
            ["JAXE_SCRATCH_SPARE_MB"] = "128",
            ["JAXE_SEND_SPARE_MB"] = "128",
            ["JAXE_READ_KEEP_MB"] = "16",
            ["JAXE_WAIT_RESIDENT"] = "textures",
            ["JAXE_KEEP_FREED"] = "0",
            ["JAXE_LIST_IDLE_MOST"] = "1024",
            ["JAXE_LIST_IDLE_TRIM_S"] = "60",
            ["JAXE_LATE_WAIT_LISTS"] = "160",
            ["JAXE_BURY_LAG"] = "4",
            ["JAXE_SNAPSHOT_POOL"] = "32",
            ["JAXE_MEMORY_MAP"] = "0",
            ["JAXE_FILE_PHYSICAL"] = "auto",
            ["JAXE_STAGING_BAR"] = "0",
            ["JAXE_SEND_BAR"] = "0",
            ["JAXE_KBM_PC"] = "1",
            ["JAXE_PANEL"] = "1",
            ["JAXE_PANEL_POS"] = "top-right"
        };

        switch (prefs.Profile.ToLowerInvariant())
        {
            case "low_commit":
                env["JAXE_FILE_PHYSICAL"] = "1";
                break;
            case "cbv_exp":
                env["JAXE_PORT_CBV"] = "1";
                env["JAXE_PORT_CBV_PLACE"] = "1";
                env["JAXE_PORT_CBV_SHADOW"] = "2";
                break;
            case "safe":
                env["JAXE_ALLOW_TEARING"] = "0";
                env["JAXE_VSYNC"] = "1";
                env["JAXE_HELPER_PRIORITY"] = "0";
                env["JAXE_SUBMIT_FRAMES"] = "1";
                env["JAXE_JOIN_PARTS"] = "12";
                env["JAXE_PORT_DESCRIPTORS"] = "0";
                env["JAXE_PIPELINE_WORKERS"] = "2";
                env["JAXE_SEGMENT_TIGHT"] = "85";
                env["JAXE_TEXTURE_KEEP_PERCENT"] = "40";
                env["JAXE_TEXTURE_ROOM_PERCENT"] = "65";
                env["JAXE_TEXTURE_STAGE_MB"] = "64";
                env["JAXE_STAGING_MAX_MB"] = "96";
                env["JAXE_STAGING_IDLE_MS"] = "1000";
                env["JAXE_WINDOW_BUDGET_MB"] = "96";
                env["JAXE_WINDOW_IDLE_MS"] = "2000";
                env["JAXE_SEND_SPARE_MB"] = "24";
                env["JAXE_CARD_BUFFERS_MIN_KB"] = "128";
                env["JAXE_CARD_BUFFERS_MB"] = "768";
                env["JAXE_CARD_ROOM_FOR_TARGETS_MB"] = "2048";
                env["JAXE_LIST_IDLE_MOST"] = "128";
                env["JAXE_LIST_IDLE_TRIM_S"] = "30";
                env["JAXE_LATE_WAIT_LISTS"] = "128";
                env["JAXE_SNAPSHOT_POOL"] = "24";
                env["JAXE_FILE_PHYSICAL"] = "1";
                break;
            case "wave13_fps":
                env["JAXE_HEAP_RECHECK"] = "0";
                env["JAXE_PIPELINE_WAIT_MS"] = "16";
                env["JAXE_LANE_CORE"] = "1";
                env["JAXE_THIN_THREADS"] = "6";
                env["JAXE_WC_KEEP_STORES"] = "1";
                break;
        }

        if (prefs.SkipIntro)
            env["JAXE_SKIP_INTRO"] = "1";

        if (custom != null && custom.Customized)
        {
            env["JAXE_VSYNC"] = custom.VSync ? "1" : "0";
            env["JAXE_ALLOW_TEARING"] = custom.AllowTearing ? "1" : "0";
            env["JAXE_FRAMEGEN_HUDLESS"] = custom.HudlessFg ? "1" : "0";
            env["JAXE_PANEL"] = custom.OverlayEnabled ? "1" : "0";
            env["JAXE_PANEL_POS"] = custom.OverlayCorner;
            env["JAXE_FILE_PHYSICAL"] = custom.FilePhysical;
            env["JAXE_PIPELINE_WORKERS"] = custom.PipelineWorkers.ToString();
            env["JAXE_SUBMIT_FRAMES"] = custom.SubmitFrames.ToString();
            env["JAXE_JOIN_PARTS"] = custom.JoinParts.ToString();
            env["JAXE_HELPER_PRIORITY"] = custom.HelperPriority ? "1" : "0";
            env["JAXE_PORT_DESCRIPTORS"] = custom.PortDescriptors ? "1" : "0";
            env["JAXE_THIN_THREADS"] = custom.ThinThreads.ToString();
            env["JAXE_HEAP_RECHECK"] = custom.HeapRecheck ? "1" : "0";
            if (custom.PipelineWaitMs.HasValue)
                env["JAXE_PIPELINE_WAIT_MS"] = custom.PipelineWaitMs.Value.ToString();
            else
                env.Remove("JAXE_PIPELINE_WAIT_MS");
            env["JAXE_LANE_CORE"] = custom.LaneCore ? "1" : "0";

            if (custom.ExperimentalCbv)
            {
                env["JAXE_PORT_CBV"] = "1";
                env["JAXE_PORT_CBV_PLACE"] = "1";
                env["JAXE_PORT_CBV_SHADOW"] = "2";
            }
            else
            {
                env.Remove("JAXE_PORT_CBV");
                env.Remove("JAXE_PORT_CBV_PLACE");
                env.Remove("JAXE_PORT_CBV_SHADOW");
            }
        }

        // Re-assert hard safety invariants regardless of customizer state.
        env["JAXE_SCALAR_SPLITS"] = "0";
        env["JAXE_SKIP_PIPELINES"] = "240cb516c1af0bc3";
        env["JAXE_COMPUTE_WAIT_MS"] = "5000";
        env["JAXE_FSR_PC"] = "1";

        return env;
    }

    public static string ExportAsBat(Dictionary<string, string> env)
    {
        var sb = new StringBuilder();
        sb.AppendLine("@echo off");
        sb.AppendLine("setlocal");
        sb.AppendLine("REM Exported by jaxe Launcher (UTF-8 no BOM)");
        sb.AppendLine("set \"ROOT=%~dp0\"");
        sb.AppendLine("if \"%ROOT:~-1%\"==\"\\\" set \"ROOT=%ROOT:~0,-1%\"");
        sb.AppendLine("call \"%ROOT%\\config.bat\"");
        sb.AppendLine("for /f \"delims==\" %%V in ('set JAXE_ 2^>nul') do set \"%%V=\"");
        foreach (var kv in env.OrderBy(k => k.Key, StringComparer.OrdinalIgnoreCase))
        {
            if (kv.Key.Equals("JAXE_GAME_DIR", StringComparison.OrdinalIgnoreCase))
                sb.AppendLine("set \"JAXE_GAME_DIR=%GAME_DIR%\"");
            else if (kv.Key.Equals("JAXE_CACHE_DIR", StringComparison.OrdinalIgnoreCase))
                sb.AppendLine("set \"JAXE_CACHE_DIR=%ROOT%\\cache\"");
            else if (kv.Key.Equals("JAXE_DATA_DIR", StringComparison.OrdinalIgnoreCase))
                sb.AppendLine("set \"JAXE_DATA_DIR=%ROOT%\\data\"");
            else if (kv.Key.Equals("JAXE_FIDELITYFX_DIR", StringComparison.OrdinalIgnoreCase))
                sb.AppendLine("set \"JAXE_FIDELITYFX_DIR=%ROOT%\\fidelityfx\"");
            else if (kv.Key.Equals("JAXE_LOG_FILE", StringComparison.OrdinalIgnoreCase))
                sb.AppendLine("set \"JAXE_LOG_FILE=%ROOT%\\logs\\last_run.log\"");
            else
                sb.AppendLine($"set \"{kv.Key}={kv.Value}\"");
        }
        sb.AppendLine("pushd \"%ROOT%\"");
        sb.AppendLine("start \"\" /WAIT /B \"%ROOT%\\jaxe.exe\" run --console series-s \"%GAME_EXE%\" --execute");
        sb.AppendLine("popd");
        sb.AppendLine("pause");
        return sb.ToString();
    }

    public static void SaveCustomJson(string path, CustomOverrides custom)
    {
        var json = JsonSerializer.Serialize(custom, new JsonSerializerOptions { WriteIndented = true });
        File.WriteAllText(path, json, new UTF8Encoding(false));
    }

    public static CustomOverrides? LoadCustomJson(string path)
    {
        var json = File.ReadAllText(path, Encoding.UTF8);
        var loaded = JsonSerializer.Deserialize<CustomOverrides>(json);
        if (loaded != null) loaded.Customized = true;
        return loaded;
    }
}
