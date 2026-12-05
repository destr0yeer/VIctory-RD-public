// The launcher: one window for everything a player sets before the title starts.
//
//  - asks once for the folder of the player's own copy of the title (a folder is enough: the
//    executable in it is found);
//  - settings: resolution and console profile, DLSS, frame generation, display mode, the card's
//    memory limit, texture loading, frame-rate target, priority, log, further switches;
//  - before the title starts, behind a loading screen: a bounded batch of used pipelines can be
//    compiled with the run settings. Full preparation is explicit;
//  - starts the title, makes its window what "Display" says, and stays in the background:
//    F1 while playing opens the settings (each marked "at once" or "after restart"), with
//    "Restart the game" and "Quit the game";
//  - makes a desktop shortcut on the first start.
//
// It only starts victory.exe (beside it) with environment switches; nothing of the title is in
// it. Settings: %LOCALAPPDATA%\foxhound\launcher.ini. Logs: %LOCALAPPDATA%\foxhound\logs.
//
// Built by scripts\build-launcher.ps1 with the C# compiler of the .NET Framework that every
// Windows 10/11 has (C# 5: no newer syntax here).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Globalization;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

[assembly: AssemblyTitle("VIctory-RD Launcher")]
[assembly: AssemblyProduct("VIctory-RD")]
[assembly: AssemblyDescription("VIctory-RD profiles, pipeline cache and diagnostics")]
[assembly: AssemblyCompany("VIctory-RD")]
[assembly: AssemblyCopyright("GPL-3.0-or-later")]
[assembly: AssemblyVersion("0.8.0.5")]
[assembly: AssemblyFileVersion("0.8.0.5")]

namespace Foxhound
{
    // The launcher reads no keys, changes no other program's window and starts no system tools: the
    // game's own window tells it of F1 and F2 (VICTORY_LAUNCHER_KEYS) and takes its display mode itself
    // (VICTORY_DISPLAY). Those things, done from outside the game, made antivirus programs flag it.
    static class Native
    {
        [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
        [DllImport("dxgi.dll")] public static extern int CreateDXGIFactory1([In] ref Guid iid, out IDxgiFactory1 factory);
        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr window, int attribute, ref int value, int size);

        public static void DarkCaption(IntPtr window)
        {
            if (SystemInformation.HighContrast) return;
            const int immersiveDarkMode = 20;
            int enabled = 1;
            DwmSetWindowAttribute(window, immersiveDarkMode, ref enabled, sizeof(int));
        }
    }

    // DXGI's list of graphics adapters (only the calls the card choice makes; the others hold their
    // places in the interfaces' tables).
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct DxgiAdapterDesc1
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Description;
        public uint VendorId, DeviceId, SubSysId, Revision;
        public UIntPtr DedicatedVideoMemory, DedicatedSystemMemory, SharedSystemMemory;
        public uint LuidLow;
        public int LuidHigh;
        public uint Flags;
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("29038f61-3839-4626-91fd-086879011a05")]
    interface IDxgiAdapter1
    {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        void EnumOutputs(); void GetDesc(); void CheckInterfaceSupport();
        [PreserveSig] int GetDesc1(out DxgiAdapterDesc1 desc);
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("770aae78-f26f-4dba-a829-253c83d1b387")]
    interface IDxgiFactory1
    {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        void EnumAdapters(); void MakeWindowAssociation(); void GetWindowAssociation(); void CreateSwapChain(); void CreateSoftwareAdapter();
        [PreserveSig] int EnumAdapters1(uint index, out IDxgiAdapter1 adapter);
    }

    [ComImport, Guid("00021401-0000-0000-C000-000000000046")] class ShellLinkObject { }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
    interface IShellLinkW
    {
        void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder file, int max, IntPtr data, uint flags);
        void GetIDList(out IntPtr list);
        void SetIDList(IntPtr list);
        void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder name, int max);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string name);
        void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder dir, int max);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string dir);
        void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder args, int max);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string args);
        void GetHotkey(out short key);
        void SetHotkey(short key);
        void GetShowCmd(out int cmd);
        void SetShowCmd(int cmd);
        void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int max, out int index);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string path, int index);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string path, uint reserved);
        void Resolve(IntPtr window, uint flags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string file);
    }

    // launcher.ini: key=value lines; in a value a line break is written as \n, a backslash as two.
    class Store
    {
        public static readonly string Dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "foxhound");
        public static readonly string LogDir = Path.Combine(Dir, "logs");
        readonly Dictionary<string, string> values = new Dictionary<string, string>();
        static string File_ { get { return Path.Combine(Dir, "launcher.ini"); } }

        public static Store Load()
        {
            Store s = new Store();
            try
            {
                foreach (string line in File.ReadAllLines(File_, Encoding.UTF8))
                {
                    int eq = line.IndexOf('=');
                    if (eq > 0) s.values[line.Substring(0, eq)] = Unescape(line.Substring(eq + 1));
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return s;
        }

        // \\ is a backslash, \n a line break (a path may hold "\n" itself).
        static string Unescape(string v)
        {
            StringBuilder b = new StringBuilder(v.Length);
            for (int i = 0; i < v.Length; i++)
            {
                if (v[i] == '\\' && i + 1 < v.Length) { i++; b.Append(v[i] == 'n' ? '\n' : v[i]); }
                else b.Append(v[i]);
            }
            return b.ToString();
        }

        public string Get(string key, string otherwise)
        {
            string v;
            return values.TryGetValue(key, out v) ? v : otherwise;
        }

        public bool Has(string key) { return values.ContainsKey(key); }

        public void Set(string key, string value) { values[key] = value ?? ""; }

        public void Save()
        {
            try
            {
                Directory.CreateDirectory(Dir);
                List<string> lines = new List<string>();
                foreach (KeyValuePair<string, string> p in values) lines.Add(p.Key + "=" + p.Value.Replace("\r", "").Replace("\\", "\\\\").Replace("\n", "\\n"));
                lines.Sort(StringComparer.Ordinal);
                File.WriteAllLines(File_, lines.ToArray(), new UTF8Encoding(false));
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }

    // Whether Windows can give programs the memory the game needs: RAM and page file together (the
    // commit limit). While the game runs the test PC commits about 48 GB in all (31 GB of RAM, the rest
    // in its page file); past the limit allocations fail and the title stops ("Failed to allocate ...").
    // A page file whose size Windows manages grows as needed: no warning then.
    static class MemoryCheck
    {
        [StructLayout(LayoutKind.Sequential)]
        class Status
        {
            public uint Length = 64;
            public uint Load;
            public ulong TotalPhys, AvailPhys, TotalPageFile, AvailPageFile, TotalVirtual, AvailVirtual, AvailExtended;
        }

        [DllImport("kernel32.dll")] static extern bool GlobalMemoryStatusEx([In, Out] Status s);

        // RAM and page file at least, in GB.
        const double Needed = 52;

        // The PC's RAM in GB (0: not known).
        public static double RamGb()
        {
            Status s = new Status();
            return GlobalMemoryStatusEx(s) ? s.TotalPhys / 1073741824.0 : 0;
        }

        // Null when there is enough, else the warning's text.
        public static string Warning()
        {
            Status s = new Status();
            if (!GlobalMemoryStatusEx(s)) return null;
            double ram = s.TotalPhys / 1073741824.0;
            double most = MostPageFileGb();
            if (most < 0) return ManagedWarning(s, ram);
            if (ram + most >= Needed) return null;
            string file = most == 0 ? "no page file" : string.Format("a page file of at most {0:0} GB", most);
            return string.Format(
                "Windows can give programs at most {0:0} GB of memory on this PC: {1:0} GB of RAM and {2}.\n\n" +
                "While the game runs, the test PC uses about 48 GB of it. When Windows runs out, the game stops, often with \"Failed to allocate\".\n\n" +
                "Fix: Start, type \"View advanced system settings\", then Performance: Settings, Advanced, Virtual memory: Change. Tick \"Automatically manage paging file size for all drives\" (or set a maximum of at least {3:0} MB), then restart Windows.\n\n" +
                "Play anyway?",
                ram + most, ram, file, Math.Ceiling(Needed - ram) * 1024);
        }

        // For a page file whose size Windows manages: null when it can grow far enough, else the
        // warning's text. Windows grows such a file only as far as the drive's free space and its own
        // cap (three times the RAM or 4 GB, at most an eighth of the drive) let it. Issue #9: a PC with
        // 32 GB of RAM stood at a limit of 35 GB, 3.3 GB of it left, when the title stopped with
        // "Failed to allocate upload buffer" as its world loaded.
        static string ManagedWarning(Status s, double ram)
        {
            // (The commit limit less the RAM: the page files' present size.)
            return ManagedWarning(PagingFiles(), ram, Math.Max(0, (s.TotalPageFile - s.TotalPhys) / 1073741824.0), DriveGb);
        }

        // A drive's free space and size in GB, null when they cannot be read.
        static double[] DriveGb(string drive)
        {
            try
            {
                DriveInfo info = new DriveInfo(drive);
                return new double[] { info.AvailableFreeSpace / 1073741824.0, info.TotalSize / 1073741824.0 };
            }
            catch (Exception) { return null; }
        }

        // ManagedWarning for the page file entries `files`, `ram` and `now` GB of RAM and page files,
        // and drives as `readDrive` reads them (free space, size).
        static string ManagedWarning(string[] files, double ram, double now, Func<string, double[]> readDrive)
        {
            if (files == null) return null;
            List<string> drives = new List<string>();
            foreach (string f in files)
            {
                string[] p = f.Trim().Split(new char[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
                if (p.Length == 0) continue;
                long min = 0, max = 0;
                bool managed = p[0].StartsWith("?") || p.Length < 3
                    || (long.TryParse(p[1], out min) && long.TryParse(p[2], out max) && min == 0 && max == 0);
                if (!managed) return null;                                  // fixed and managed together: not judged
                if (!p[0].StartsWith("?") && (p[0].Length < 2 || p[0][1] != ':')) return null;
                string drive = p[0].StartsWith("?") ? (Environment.GetEnvironmentVariable("SystemDrive") ?? "C:") : p[0].Substring(0, 2);
                if (!drives.Contains(drive.ToUpperInvariant())) drives.Add(drive.ToUpperInvariant());
            }
            if (drives.Count == 0) return null;
            double free = 0, cap = 0;
            foreach (string d in drives)
            {
                double[] gb = readDrive(d);
                if (gb == null) return null;
                free += gb[0];
                cap += Math.Min(Math.Max(3 * ram, 4), gb[1] / 8);
            }
            double reach = ram + Math.Min(now + free, cap);
            if (reach >= Needed) return null;
            string where = string.Join(", ", drives.ToArray());
            // (Space freed helps only while Windows' own cap is far enough off.)
            bool byDisk = now + free < cap && ram + cap >= Needed;
            return string.Format(
                "Windows manages the page file's size, but it can grow only so far: Windows can give programs at most about {0:0} GB of memory on this PC ({1:0} GB of RAM, a page file of {2:0} GB now on {3}, {4}).\n\n" +
                "While the game runs, the test PC uses about 48 GB of it. When Windows runs out, the game stops, often with \"Failed to allocate\".\n\n" +
                "Fix: {5}, then restart Windows.\n\n" +
                "Play anyway?",
                reach, ram, now, where,
                byDisk ? string.Format("{0:0} GB free there", free) : string.Format("Windows grows it to at most {0:0} GB there", cap),
                byDisk
                    ? string.Format("free at least {0:0} GB on {1}, or put the page file on a drive with more free space (Start, type \"View advanced system settings\", then Performance: Settings, Advanced, Virtual memory: Change)", Math.Ceiling(Needed - reach), where)
                    : string.Format("set a page file of a fixed size instead (Start, type \"View advanced system settings\", then Performance: Settings, Advanced, Virtual memory: Change; untick \"Automatically manage\", choose \"Custom size\" with a maximum of at least {0:0} MB)", Math.Ceiling(Needed - ram) * 1024));
        }

        // The registry's page file entries ("path min max" in MB), null when they cannot be read.
        static string[] PagingFiles()
        {
            try
            {
                using (RegistryKey k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management"))
                {
                    return k == null ? null : k.GetValue("PagingFiles") as string[];
                }
            }
            catch (Exception) { return null; }
        }

        // The most the page files may grow to, in GB: -1 when Windows manages a size (it grows as
        // needed, ManagedWarning) or the setting cannot be read.
        static double MostPageFileGb()
        {
            string[] files = PagingFiles();
            if (files == null) return -1;
            double sum = 0;
            foreach (string f in files)
            {
                string[] p = f.Trim().Split(new char[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
                if (p.Length == 0) continue;
                if (p[0].StartsWith("?") || p.Length < 3) return -1;    // managed by Windows
                long min, max;
                if (!long.TryParse(p[1], out min) || !long.TryParse(p[2], out max)) return -1;
                if (min == 0 && max == 0) return -1;                    // "System managed size"
                sum += max / 1024.0;
            }
            return sum;                                                 // 0: no page file
        }
    }

    // The graphics card a run uses, by the layer's rule: the first hardware adapter whose name holds
    // VICTORY_ADAPTER (a further switch or the environment), else the one with the most memory of its own.
    // The choice is DXGI's: the registry's figure for an integrated GPU can be larger than a graphics
    // card's (issue #14). The size is the registry's for the chosen card where it has one.
    class Card
    {
        public string Name = "";
        public double Gb;   // 0: not found
        public bool Nvidia { get { return Name.IndexOf("NVIDIA", StringComparison.OrdinalIgnoreCase) >= 0; } }
        // DLSS Multi Frame Generation (3x, 4x): GeForce RTX 50 cards.
        public bool Rtx50 { get { return Nvidia && System.Text.RegularExpressions.Regex.IsMatch(Name, @"RTX\s*50\d\d"); } }
        public bool FrameGenerationCapable { get { return Nvidia && System.Text.RegularExpressions.Regex.IsMatch(Name, @"RTX\s*[45]\d{3}"); } }
        public bool Amd { get { return Name.IndexOf("AMD", StringComparison.OrdinalIgnoreCase) >= 0 || Name.IndexOf("Radeon", StringComparison.OrdinalIgnoreCase) >= 0; } }

        public static Card Detect()
        {
            string named = Environment.GetEnvironmentVariable("VICTORY_ADAPTER") ?? "";
            foreach (string raw in Store.Load().Get("extra", "").Split('\n'))
            {
                string line = raw.Trim();
                int eq = line.IndexOf('=');
                if (eq <= 0 || line.StartsWith("#")) continue;
                string key = line.Substring(0, eq).Trim().ToUpperInvariant();
                if (key == "VICTORY_ADAPTER" || key == "ADAPTER") named = line.Substring(eq + 1).Trim();
            }
            named = named.Trim();
            Card best = new Card();
            try
            {
                Guid iid = typeof(IDxgiFactory1).GUID;
                IDxgiFactory1 factory;
                if (Native.CreateDXGIFactory1(ref iid, out factory) == 0 && factory != null)
                {
                    long most = -1;
                    for (uint i = 0; i < 64; i++)
                    {
                        IDxgiAdapter1 a;
                        if (factory.EnumAdapters1(i, out a) != 0 || a == null) break;
                        DxgiAdapterDesc1 d;
                        int hr = a.GetDesc1(out d);
                        Marshal.ReleaseComObject(a);
                        if (hr != 0 || (d.Flags & 2) != 0) continue;   // 2: the software adapter
                        long own = (long)d.DedicatedVideoMemory.ToUInt64();
                        string name = (d.Description ?? "").Trim();
                        if (named.Length > 0 && name.IndexOf(named, StringComparison.OrdinalIgnoreCase) >= 0) { best.Name = name; best.Gb = own / 1073741824.0; break; }
                        if (own > most) { most = own; best.Name = name; best.Gb = own / 1073741824.0; }
                    }
                    Marshal.ReleaseComObject(factory);
                }
            }
            catch (Exception) { }
            if (best.Name.Length == 0) return FromRegistry(null);
            Card listed = FromRegistry(best.Name);
            if (listed.Gb > 0) best.Gb = listed.Gb;
            return best;
        }

        // The registry's cards: the one named (null: the one with the most memory).
        static Card FromRegistry(string only)
        {
            Card best = new Card();
            try
            {
                using (RegistryKey cls = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"))
                {
                    if (cls == null) return best;
                    foreach (string sub in cls.GetSubKeyNames())
                    {
                        try
                        {
                            using (RegistryKey k = cls.OpenSubKey(sub))
                            {
                                if (k == null) continue;
                                object size = k.GetValue("HardwareInformation.qwMemorySize");
                                object name = k.GetValue("DriverDesc");
                                if (size == null || name == null) continue;
                                if (only != null && !string.Equals(name.ToString().Trim(), only, StringComparison.OrdinalIgnoreCase)) continue;
                                double gb = Convert.ToInt64(size) / 1073741824.0;
                                if (gb > best.Gb) { best.Gb = gb; best.Name = name.ToString(); }
                            }
                        }
                        catch (Exception) { }   // subkeys this user may not open
                    }
                }
            }
            catch (Exception) { }
            return best;
        }
    }

    class Opt
    {
        public string Key, Label, Otherwise, Hint;
        public string[] Values, Names;
        public bool Live;   // takes effect at once, in a running game
        public Opt(string key, string label, bool live, string otherwise, string[] values, string[] names, string hint)
        {
            Key = key; Label = label; Live = live; Otherwise = otherwise; Values = values; Names = names; Hint = hint;
        }
    }

    static class Settings
    {
        public static Opt[] Options(Card card)
        {
            string cardText = card.Gb > 0 ? string.Format("{0}, {1:0.#} GB", card.Name, card.Gb) : "not found";
            return new Opt[] {
                new Opt("resolution", "Resolution", false, "1440",
                    new string[] { "1080", "1440", "4k" },
                    new string[] { "1080p class: Series S profile (lightest)", "1440p: Series X profile (tested)", "4K: Series X profile" },
                    "The console profile the title is told it runs on, and its output size. Series S: the title's own low-resolution scene (1080p output), the lightest on the card's memory; for cards under 12 GB, with DLSS and Frame Generation as on Series X. 1440p on the Series X profile is the tested choice. 4K is the profile's stock output (scene 1440p unless DLSS sets it)."),
                new Opt("dlss", "DLSS", false, "quality",
                    new string[] { "off", "dlaa", "quality", "balanced", "performance" },
                    new string[] { "Off (the title's own upscaling)", "DLAA (Series X only)", "Quality (scene at 67%)", "Balanced (scene at 58%)", "Performance (scene at 50%)" },
                    "NVIDIA RTX cards, both profiles (on Series S it takes the place of the title's own upscaling to 1080p). Needs the folder of NVIDIA's Streamline SDK (set above; NVIDIA's licence does not let it be shipped here). A smaller scene is less work for the card; where the processor is the limit it changes nothing."),
                new Opt("framegen", "Frame Generation", false, "0",
                    card.Rtx50 ? new string[] { "0", "1", "3", "4" } : new string[] { "0", "1" },
                    card.Rtx50
                        ? new string[] { "Off", "2x (needs DLSS)", "3x (Multi Frame Generation, untested)", "4x (Multi Frame Generation, untested)" }
                        : new string[] { "Off", "On (RTX 40 or later, needs DLSS)" },
                    "DLSS Frame Generation: frames between the title's are made by the card (smoother, not more responsive; best from 30 fps up). Needs DLSS on and hardware-accelerated GPU scheduling in Windows. 3x and 4x (RTX 50 only) are DLSS Multi Frame Generation, not tested here. Experimental: reports of the title stopping at its first loading with DLSS on: with the 60 fps frame rate (RTX 4090, RTX 5070 Ti), and with 30 fps on a PC whose memory for programs (RAM and page file) was nearly used up (RTX 5070, issue #9)."),
                new Opt("display", "Display", false, "fullscreen",
                    new string[] { "fullscreen", "borderless", "windowed" },
                    new string[] { "Fullscreen (borderless, fills the monitor)", "Borderless window", "Window with a title bar (shows fps)" },
                    "How the game's window is shown (the game sets it when it starts). Exclusive fullscreen is not available."),
                new Opt("vram", "VRAM limit", false, "auto",
                    new string[] { "auto", "6", "8", "10", "12", "16", "20", "24" },
                    new string[] { "Auto (what Windows gives; card: " + cardText + ")", "6 GB", "8 GB", "10 GB", "12 GB", "16 GB", "20 GB", "24 GB" },
                    "The most of the card's memory the layer plans with. Auto: the budget Windows reports. A lower limit leaves memory to other programs and keeps a small card from overflowing into the PC's memory (which is slow). The tested setup uses 11.6 GB at 1440p; under 12 GB choose the Series S profile."),
                new Opt("textures", "Texture loading", false, "auto",
                    new string[] { "auto", "sharp", "ondemand" },
                    new string[] { "Auto (all detail)", "All detail loaded (sharp)", "Detail on demand (less VRAM, blurry or missing textures)" },
                    "All detail loaded: every texture level is put on the card. On demand: levels are loaded as they are needed; less memory, but on a full card textures stay blurry or missing (Series S test at 6 GB, 2026-11-28). Auto: all detail on every card."),
                new Opt("rt", "Ray tracing", false, "off",
                    new string[] { "off", "experimental" },
                    new string[] { "Off", "Experimental (BVH and resolve passes)" },
                    "Experimental title ray tracing can render incorrectly and severely reduce performance. Keep it off for the reference profile."),
                new Opt("ambient", "Indirect light", false, "0.8",
                    new string[] { "0.6", "0.8", "1.0", "1.3", "1.6" },
                    new string[] { "Darker (0.6)", "As tested (0.8)", "Brighter (1.0)", "Bright (1.3)", "Brightest (1.6)" },
                    "Controls the strength of the indirect-light approximation. A higher value lifts dark rooms and shadows."),
                new Opt("fps", "Title FPS limit", false, "title",
                    new string[] { "title", "40", "60" },
                    new string[] { "30 fps (the title's own)", "40 fps (experimental)", "60 fps (experimental: can stall)" },
                    "Changes the title's frame interval and simulation target. 40 and 60 fps are experimental targets. Frame Generation is configured separately."),
                new Opt("profile", "Profile", false, "1",
                    new string[] { "1", "2", "3", "4" },
                    new string[] { "Profile 1 (the saves so far)", "Profile 2", "Profile 3", "Profile 4" },
                    "Separate players on one PC: each profile has its own saves and game settings (a data folder of its own under %LOCALAPPDATA%\victory), and its own name in the game (Player, Player 2, ...). Profile 1 is the folder every earlier version used."),
                new Opt("priority", "Process priority", true, "normal",
                    new string[] { "normal", "above", "high" },
                    new string[] { "Normal", "Above normal", "High" },
                    "The priority Windows gives the game's process. Changes at once. Higher can steady frame times when other programs are busy."),
                new Opt("build", "Layer build", false, "release",
                    new string[] { "release", "diag" },
                    new string[] { "Release", "Diagnostics (slower; F2 saves the frame)" },
                    "Diagnostics: for finding faults. Needs victory-diag.exe beside the launcher (built from the source with the diagnostics feature; not in the release). While playing, F2 saves the frame being drawn, with everything needed to look at it later, under %LOCALAPPDATA%\\foxhound\\captures (several GB each)."),
                new Opt("log", "Log", false, "full",
                    new string[] { "full", "warn" },
                    new string[] { "Full (for bug reports)", "Warnings only" },
                    "What a run writes to its log file (about 50 MB an hour when full; the last 8 logs are kept)."),
            };
        }

        public sealed class SwitchOpt
        {
            public readonly string Key, Env, Label, Hint;
            public readonly bool DefaultOn;
            public SwitchOpt(string key, string env, bool defaultOn, string label, string hint)
            {
                Key = key; Env = env; DefaultOn = defaultOn; Label = label; Hint = hint;
            }
        }

        public static readonly SwitchOpt[] Switches = new SwitchOpt[] {
            new SwitchOpt("range_lock", "VICTORY_RANGE_LOCK", false, "Range-locked watch",
                "Read watches wait only for writers overlapping that range (VICTORY_RANGE_LOCK=1)."),
            new SwitchOpt("gpu_detile", "VICTORY_GPU_DETILE", false, "GPU texture detile",
                "Detile textures on the GPU instead of CPU (VICTORY_GPU_DETILE=1)."),
            new SwitchOpt("stream_retire", "VICTORY_STREAM_RETIRE", false, "Fenced stream retire",
                "Retire unmapped GPU staging memory behind fences (VICTORY_STREAM_RETIRE=1)."),
            new SwitchOpt("skip_bink", "VICTORY_SKIP_BINK", false, "Skip intro Bink movies",
                "Skip the title's intro Bink videos at startup (VICTORY_SKIP_BINK=1)."),
            new SwitchOpt("skip_start", "VICTORY_SKIP_START", false, "Skip start screen",
                "Automatically press A on the title start screen until the world appears (VICTORY_SKIP_START=1)."),
            new SwitchOpt("movie_gate", "VICTORY_MOVIE_GATE", false, "Gate movie FrameGen",
                "Suppress DLSS Frame Generation on full-screen movie planes (VICTORY_MOVIE_GATE=1)."),
            new SwitchOpt("no_vignette", "VICTORY_NO_VIGNETTE", false, "Disable vignette",
                "Remove edge darkening vignette in post-processing (VICTORY_NO_VIGNETTE=1)."),
            new SwitchOpt("no_aim_vignette", "VICTORY_NO_AIM_VIGNETTE", false, "Disable aim vignette",
                "Remove aiming and high-speed vignette overlays (VICTORY_NO_AIM_VIGNETTE=1)."),
            new SwitchOpt("no_screen_gradient", "VICTORY_NO_SCREEN_GRADIENT", false, "Disable screen gradient",
                "Remove the top/bottom screen gradient pass (VICTORY_NO_SCREEN_GRADIENT=1)."),
            new SwitchOpt("no_screen_overlay", "VICTORY_NO_SCREEN_OVERLAY", false, "Disable screen overlay",
                "Remove full-screen tint and dirt overlays (VICTORY_NO_SCREEN_OVERLAY=1)."),
            new SwitchOpt("no_lens_flare", "VICTORY_NO_LENS_FLARE", false, "Disable lens flare",
                "Disable the camera lens flare pass (VICTORY_NO_LENS_FLARE=1)."),
            new SwitchOpt("no_dof", "VICTORY_NO_DOF", false, "Disable depth of field",
                "Disable post-process depth-of-field blur (VICTORY_NO_DOF=1)."),
            new SwitchOpt("dualsense", "VICTORY_DUALSENSE", true, "DualSense HID (auto)",
                "Expose connected PS5 DualSense controller over HID (uncheck for VICTORY_DUALSENSE=0)."),
            new SwitchOpt("ds_triggers", "VICTORY_DS_TRIGGERS", true, "Adaptive triggers",
                "Forward DualSense adaptive trigger effects and trigger rumble (uncheck for VICTORY_DS_TRIGGERS=0)."),
            new SwitchOpt("ds_haptics", "VICTORY_DS_HAPTICS", true, "DualSense haptics",
                "Route PadHaptics audio to DualSense actuators (uncheck for VICTORY_DS_HAPTICS=0)."),
        };

        // The switch set tested on an RTX 4070 SUPER (see scripts\play-foxhound.ps1 for what each is).
        static readonly string[] Base = {
            "VICTORY_THIN=1", "VICTORY_JOIN_PARTS=8", "VICTORY_RELAY=2", "VICTORY_RELAY_COPY=1", "VICTORY_WIDE_BACK=1",
            "VICTORY_CARD_REHASH_RUNS=1", "VICTORY_JOIN_COPIES=1", "VICTORY_CARD_STEPS=2", "VICTORY_CARD_AWAKE=1",
            "VICTORY_CARD_BUFFERS_MIN_KB=64", "VICTORY_INDIRECT_WINDOW=1", "VICTORY_INDIRECT_BATCH=2", "VICTORY_UPLOAD_AHEAD=1",
            "VICTORY_SHOW_AFTER=1", "VICTORY_MAP_THREADS=1",
            "VICTORY_SOFT_VIEWS=copies", "VICTORY_TEXTURE_POOL=1", "VICTORY_RIPE_BLOCKS=0",
            "VICTORY_TEXTURE_CATCHUP=0", "VICTORY_TEXTURE_STAGE_MS=16", "VICTORY_LEVELS_ON_DEMAND=0", "VICTORY_PRELUDE_UPLOADS=1",
            "VICTORY_SHOW_NEW_LATER=1", "VICTORY_POOL_SMALL=auto", "VICTORY_TABLED_REREAD=1", "VICTORY_QUEUE_HOST_TEXTURES=0",
            // A frame's texture passes within 8 ms together; helpers woken at each submission's start (PR #13).
            "VICTORY_TEXSPK_PASS_MS=8", "VICTORY_PASSES_HOT=1",
            // Write faults open guarded blocks without the guards' lock (issue #8): the title's threads
            // waited 13-17 ms a frame for it; frame time 2-3 % lower (runs mem5/mem6).
            "VICTORY_FAULT_UNLOCKED=1",
            // Stores of the title's into guarded memory done beside the guard, and blocks written again and again
            // left open for 50 ms (session opt1, 2026-11-28, 34 A/B phases: waits for the guards 8.7 -> 2.5 ms a
            // frame, changes of protection 14.3 -> 8.7 ms; on in every short launch after it, no fault seen).
            "VICTORY_STORE_BESIDE=1", "VICTORY_GUARD_HOT=50",
            "VICTORY_HEAP_SYNC_FIRST=1", "VICTORY_SYNC_IN_PLACE=1", "VICTORY_SPANS_QUICK=1", "VICTORY_SYNC_FINE=1",
            "VICTORY_HEAP_SYNC_AT_SUBMIT=1", "VICTORY_HELPER_PRIORITY=1", "VICTORY_AMBIENT=0.8", "VICTORY_AMBIENT_AIR=1.5",
            "VICTORY_AMBIENT_SPECULAR=1", "VICTORY_EARLY_DEPTH=1",
            "VICTORY_PIPELINE_BOOK=1",
        };

        public static void ExportBaseEnvironment(string path)
        {
            File.WriteAllLines(path, Base, new System.Text.UTF8Encoding(false));
        }

        public enum TestProfile { Saved, NativeReference, NativeCombined, QualityReference, QualityCombined }

        public static bool QualityTest(TestProfile profile)
        {
            return profile == TestProfile.QualityReference || profile == TestProfile.QualityCombined;
        }

        public static void ApplyTestProfile(Dictionary<string, string> env, TestProfile profile, string streamline)
        {
            if (profile == TestProfile.Saved) return;
            bool quality = QualityTest(profile);
            bool combined = profile == TestProfile.NativeCombined || profile == TestProfile.QualityCombined;
            env.Remove("VICTORY_FRAME_INTERVAL_MS");
            env["VICTORY_RENDER_1080P"] = "0";
            env["VICTORY_NATIVE_1440P"] = "1";
            env["VICTORY_DLSS"] = quality ? "1" : "0";
            env["VICTORY_DLSS_MODE"] = "quality";
            env["VICTORY_STREAMLINE_DIR"] = streamline;
            env["VICTORY_FRAMEGEN"] = "0";
            env["VICTORY_FSR_FRAMEGEN"] = "0";
            env["VICTORY_FSR_PATH"] = "0";
            env["VICTORY_LEAVE_OUT"] = "";
            env["VICTORY_RD_TELEMETRY"] = "1";
            env["VICTORY_LOG"] = "info";
            foreach (string name in new string[] { "GUARD_BATCH", "CARD_BATCH", "UNDER_EXACT", "ENHANCED_GLOBAL", "KEPT_RAW", "DYNAMIC_BEST_FIT" })
                env["VICTORY_" + name] = combined ? "1" : "0";
        }

        public static bool SeriesS(Store s) { return s.Get("resolution", "1440") == "1080"; }

        public static string EffectiveDlss(Store s)
        {
            string mode = s.Get("dlss", "quality");
            return SeriesS(s) && mode == "dlaa" ? "quality" : mode;
        }

        public static readonly string CaptureDir = Path.Combine(Store.Dir, "captures");

        public static bool DiagThere() { return File.Exists(Path.Combine(Path.GetDirectoryName(Application.ExecutablePath), "victory-diag.exe")); }

        public static bool Diag(Store s) { return s.Get("build", "release") == "diag" && DiagThere(); }

        public static string StreamlineDir(Store s)
        {
            string dir = s.Get("streamline_dir", "");
            return dir.Length > 0 && File.Exists(Path.Combine(dir, "sl.interposer.dll")) ? dir : "";
        }

        // Where the layer keeps its caches unless told otherwise (victory-core's default).
        public static readonly string DefaultCacheDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "victory", "cache");

        // The cache folder chosen in the launcher, if it is still there ("": the default).
        public static string CacheDir(Store s)
        {
            string dir = s.Get("cache_dir", "");
            return dir.Length > 0 && Directory.Exists(dir) ? dir : "";
        }

        public static string BcpackTables(Store s)
        {
            return s.Get("bcpack_tables", Environment.GetEnvironmentVariable("VICTORY_BCPACK_TABLES") ?? "");
        }

        public static bool DlssUsable(Store s, Card card)
        {
            return StreamlineDir(s).Length > 0 && (card.Nvidia || card.Gb == 0);
        }

        public static Dictionary<string, string> Environment_(Store s, Card card)
        {
            Dictionary<string, string> env = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (string kv in Base) { int eq = kv.IndexOf('='); env[kv.Substring(0, eq)] = kv.Substring(eq + 1); }
            string res = s.Get("resolution", "1440");
            if (res == "1440") env["VICTORY_NATIVE_1440P"] = "1";
            string dlss = EffectiveDlss(s);
            if (dlss != "off" && DlssUsable(s, card))
            {
                env["VICTORY_DLSS"] = "1";
                env["VICTORY_DLSS_MODE"] = dlss;
                env["VICTORY_STREAMLINE_DIR"] = StreamlineDir(s);
                string fg = s.Get("framegen", "0");
                if (card.FrameGenerationCapable && (fg == "1" || fg == "3" || fg == "4"))
                {
                    env["VICTORY_FRAMEGEN"] = "1";
                    // 3x and 4x: Multi Frame Generation, RTX 50 only (the layer asks no more than the card can).
                    if (fg != "1" && card.Rtx50) env["VICTORY_FRAMEGEN_FRAMES"] = fg;
                }
            }
            double limit;
            if (double.TryParse(s.Get("vram", "auto"), out limit)) env["VICTORY_VRAM_BUDGET_MB"] = ((int)(limit * 1024)).ToString();
            string textures = s.Get("textures", "auto");
            // (auto was "on demand under 11 GB" until 2026-11-28: on a 6 GB card it left the opening's textures and
            // models missing, ~19,600 waiting; off, as the layer's default, they load)
            if (textures == "ondemand") env["VICTORY_LEVELS_ON_DEMAND"] = "1";
            env["VICTORY_AMBIENT"] = s.Get("ambient", "0.8");
            string rt = s.Get("rt", "off") == "experimental" ? "1" : "0";
            env["VICTORY_BVH_BUILDER"] = rt;
            env["VICTORY_RT_RESOLVE"] = rt;
            env["VICTORY_DISPLAY"] = s.Get("display", "fullscreen");
            env["VICTORY_LAUNCHER_KEYS"] = "1";
            if (!File.Exists(ControlSet.FilePath)) new ControlSet().Save();
            env["VICTORY_CONTROLS_FILE"] = ControlSet.FilePath;
            if (CacheDir(s).Length > 0) env["VICTORY_CACHE_DIR"] = CacheDir(s);
            string fps = s.Get("fps", "title");
            if (fps == "40") env["VICTORY_FRAME_INTERVAL_MS"] = "25";
            else if (fps == "60") env["VICTORY_FRAME_INTERVAL_MS"] = "16.667";
            // Profiles 2-4: saves and settings in a data folder of their own (issue #11).
            string profile = s.Get("profile", "1");
            if (profile == "2" || profile == "3" || profile == "4")
            {
                env["VICTORY_DATA_DIR"] = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "victory", "data-profile" + profile);
                env["VICTORY_GAMERTAG"] = "Player " + profile;
            }
            if (s.Get("log", "full") == "warn") env["VICTORY_LOG"] = "warn";
            if (Diag(s)) env["VICTORY_RECORD"] = CaptureDir;
            string tables = BcpackTables(s);
            if (!string.IsNullOrWhiteSpace(tables)) env["VICTORY_BCPACK_TABLES"] = tables;
            foreach (SwitchOpt sw in Switches)
            {
                bool on = s.Get(sw.Key, sw.DefaultOn ? "1" : "0") != "0";
                if (sw.DefaultOn)
                {
                    if (!on) env[sw.Env] = "0";
                }
                else
                {
                    if (on) env[sw.Env] = "1";
                }
            }
            foreach (string raw in s.Get("extra", "").Split('\n'))
            {
                string line = raw.Trim();
                int eq = line.IndexOf('=');
                if (eq <= 0 || line.StartsWith("#")) continue;
                string name = line.Substring(0, eq).Trim();
                if (!name.StartsWith("VICTORY_", StringComparison.OrdinalIgnoreCase)) name = "VICTORY_" + name;
                env[name.ToUpperInvariant()] = line.Substring(eq + 1).Trim();
            }
            return env;
        }

        // The title's executable in a folder (or one folder below it); null: none or several.
        public static string FindExecutable(string folder)
        {
            try
            {
                string found = OneExecutable(folder);
                if (found != null) return found;
                foreach (string sub in Directory.GetDirectories(folder))
                {
                    found = OneExecutable(sub);
                    if (found != null) return found;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return null;
        }

        static string OneExecutable(string folder)
        {
            string[] exes;
            try { exes = Directory.GetFiles(folder, "*.exe"); }
            catch (IOException) { return null; }
            catch (UnauthorizedAccessException) { return null; }
            if (exes.Length == 1) return exes[0];
            string game = null;
            int games = 0;
            foreach (string e in exes)
                if (Path.GetFileName(e).StartsWith("game", StringComparison.OrdinalIgnoreCase)) { game = e; games++; }
            return games == 1 ? game : null;
        }
    }

    // The "Recommended settings" button: looks at the graphics card (model, memory), the monitor (pixels, refresh
    // rate), the RAM, the processor's threads and Windows' GPU scheduling, and picks the lists' values for the
    // highest frame rate that keeps the picture. Measured on one PC only (RTX 4070 SUPER 12 GB, 1440p, 32 GB,
    // 16 threads): what is chosen for other hardware follows the rules below, not tests, and the window says so.
    static class Recommended
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct DevMode
        {
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
            public short SpecVersion, DriverVersion, Size, DriverExtra;
            public int Fields, PositionX, PositionY, DisplayOrientation, DisplayFixedOutput;
            public short Color, Duplex, YResolution, TTOption, Collate;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FormName;
            public short LogPixels;
            public int BitsPerPel, PelsWidth, PelsHeight, DisplayFlags, DisplayFrequency;
            public int ICMMethod, ICMIntent, MediaType, DitherType, Reserved1, Reserved2, PanningWidth, PanningHeight;
        }

        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettingsW(string device, int mode, ref DevMode dm);

        // The primary monitor's mode in real pixels (whatever Windows' scaling is) and its refresh rate; zeros: not known.
        public static void Monitor(out int width, out int height, out int hz)
        {
            width = height = hz = 0;
            try
            {
                DevMode dm = new DevMode();
                dm.Size = (short)Marshal.SizeOf(typeof(DevMode));
                if (EnumDisplaySettingsW(null, -1, ref dm)) { width = dm.PelsWidth; height = dm.PelsHeight; hz = dm.DisplayFrequency; }
            }
            catch (Exception) { }
        }

        // 20, 30, 40, 50 for a GeForce RTX card of that series; 0: another card.
        static int RtxSeries(Card card)
        {
            if (!card.Nvidia) return 0;
            System.Text.RegularExpressions.Match m = System.Text.RegularExpressions.Regex.Match(card.Name, @"RTX\s*(\d\d)\d\d");
            return m.Success ? int.Parse(m.Groups[1].Value) : 0;
        }

        // Windows' hardware-accelerated GPU scheduling, which DLSS Frame Generation needs: 1 on, 0 off, -1 not known.
        static int GpuScheduling()
        {
            try
            {
                using (RegistryKey k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"))
                {
                    object v = k == null ? null : k.GetValue("HwSchMode");
                    if (v == null) return -1;
                    return Convert.ToInt32(v) == 2 ? 1 : 0;
                }
            }
            catch (Exception) { return -1; }
        }

        // What was found, the values to set (list key, value) in the lists' order, and what the user should know.
        public static List<KeyValuePair<string, string>> For(Store store, Card card, out string found, List<string> notes)
        {
            int width, height, hz;
            Monitor(out width, out height, out hz);
            double ram = MemoryCheck.RamGb();
            int threads = Environment.ProcessorCount;
            found = string.Format("Graphics card: {0}\nMonitor: {1}\nRAM: {2}\nProcessor: {3} threads",
                card.Gb > 0 ? string.Format("{0}, {1:0.#} GB", card.Name, card.Gb) : "not found",
                width > 0 ? string.Format("{0} x {1}{2}", width, height, hz > 1 ? ", " + hz + " Hz" : "") : "not found",
                // (Windows reports a little less than is installed: 31.2 of 32 GB.)
                ram > 0 ? string.Format("{0:0} GB", Math.Ceiling(ram)) : "not found",
                threads);
            List<KeyValuePair<string, string>> picks = new List<KeyValuePair<string, string>>();
            // The console profile and the output: by the card's memory, then by the monitor.
            string res = store.Get("resolution", "1440");
            if (card.Gb <= 0) notes.Add("No graphics card was found: the resolution is left as it is.");
            else if (card.Gb < 11)
            {
                res = "1080";
                notes.Add("Under 11 GB of card memory: the Series S profile (the Series X profile uses about 11.6 GB at 1440p).");
            }
            else if (card.Gb >= 15.5 && height >= 2160)
            {
                res = "4k";
                notes.Add("4K monitor and 16 GB or more of card memory: 4K output with DLSS Performance (scene at 1080p). Not tested on the development PC, which has a 1440p monitor.");
            }
            else
            {
                res = "1440";
                if (height > 0 && height < 1440) notes.Add(string.Format("The monitor is {0} x {1}: the 1440p picture is scaled to it.", width, height));
                else if (height >= 2160) notes.Add("4K monitor, but under 16 GB of card memory: 1440p, scaled to the monitor.");
            }
            picks.Add(new KeyValuePair<string, string>("resolution", res));
            // DLSS: the scene's size. The processor is the limit on the tested PC, so the sharper modes cost little.
            bool usable = Settings.DlssUsable(store, card);
            int series = RtxSeries(card);
            bool generate = false;
            if (usable)
            {
                picks.Add(new KeyValuePair<string, string>("dlss", res == "4k" ? "performance" : card.Gb > 0 && card.Gb < 8 ? "balanced" : "quality"));
                // Frame Generation: RTX 40 and later, with memory to spare and GPU scheduling on.
                if (series >= 40)
                {
                    int scheduling = GpuScheduling();
                    if (card.Gb < 10) notes.Add("Frame Generation is left off under 10 GB of card memory: it needs memory of its own.");
                    else if (scheduling == 0) notes.Add("Frame Generation is left off: turn on \"Hardware-accelerated GPU scheduling\" in Windows (Settings, System, Display, Graphics, Default graphics settings), restart Windows, then press this button again.");
                    else
                    {
                        generate = true;
                        if (hz > 1 && hz < 60) notes.Add(string.Format("The monitor runs at {0} Hz: of Frame Generation's 60 frames a second it shows {0}.", hz));
                    }
                }
                picks.Add(new KeyValuePair<string, string>("framegen", generate ? "1" : "0"));
            }
            else if (card.Nvidia && series >= 20 && Settings.StreamlineDir(store).Length == 0)
                notes.Add("DLSS is not set up: choose the Streamline folder above, then press this button again.");
            // 30 is the rate the layer holds; 40 and 60 are experimental (60 can stall).
            picks.Add(new KeyValuePair<string, string>("fps", "title"));
            picks.Add(new KeyValuePair<string, string>("vram", "auto"));
            picks.Add(new KeyValuePair<string, string>("textures", "auto"));
            picks.Add(new KeyValuePair<string, string>("ambient", "0.8"));
            if (generate) notes.Add("Frame rate 30 with Frame Generation: 60 frames a second are shown.");
            if (ram > 0 && ram < 30) notes.Add(string.Format("{0:0} GB of RAM: the tested PC has 32 GB, and the game uses about 48 GB of memory in all. The page file must cover the rest (Play warns when it cannot).", ram));
            if (threads < 12) notes.Add(string.Format("{0} processor threads (tested: 16): the processor is the limit in busy scenes, expect under 30 fps there.", threads));
            return picks;
        }

        // Shows what was found and what would change, and sets it if the user agrees. Whether anything was set.
        // `quiet`: nothing is shown when the settings are the recommended ones already (the first start's look).
        public static bool Ask(IWin32Window owner, Store store, Card card, bool quiet)
        {
            string found;
            List<string> notes = new List<string>();
            List<KeyValuePair<string, string>> picks = For(store, card, out found, notes);
            Opt[] options = Settings.Options(card);
            StringBuilder text = new StringBuilder();
            text.Append("Found on this PC\n").Append(found).Append("\n\nRecommended\n");
            int changes = 0;
            foreach (KeyValuePair<string, string> pick in picks)
            {
                Opt o = Array.Find(options, delegate(Opt x) { return x.Key == pick.Key; });
                if (o == null) continue;
                int to = Array.IndexOf(o.Values, pick.Value), from = Array.IndexOf(o.Values, store.Get(o.Key, o.Otherwise));
                if (to < 0) continue;
                text.Append(o.Label).Append(": ").Append(o.Names[to]);
                if (from != to) { changes++; text.Append("   (now: ").Append(from < 0 ? "?" : o.Names[from]).Append(")"); }
                text.Append("\n");
            }
            if (notes.Count > 0)
            {
                text.Append("\nNotes\n");
                foreach (string note in notes) text.Append("- ").Append(note).Append("\n");
            }
            text.Append("\nMeasured on one PC (RTX 4070 SUPER 12 GB, 1440p). For other hardware these are rules, not test results.");
            if (changes == 0)
            {
                if (quiet) return false;
                MessageBox.Show(owner, text + "\n\nThe settings are these already.", "Recommended settings", MessageBoxButtons.OK, MessageBoxIcon.Information);
                return false;
            }
            if (MessageBox.Show(owner, text + string.Format("\n\nSet {0}?", changes == 1 ? "this 1 setting" : "these " + changes + " settings"),
                    "Recommended settings", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes)
                return false;
            foreach (KeyValuePair<string, string> pick in picks) store.Set(pick.Key, pick.Value);
            store.Save();
            return true;
        }
    }

    static class Theme
    {
        public static readonly Color Back = Color.FromArgb(16, 21, 29);
        public static readonly Color Panel = Color.FromArgb(25, 33, 44);
        public static readonly Color Text = Color.FromArgb(241, 245, 249);
        public static readonly Color Dim = Color.FromArgb(174, 186, 200);
        public static readonly Color Accent = Color.FromArgb(130, 230, 189);
        public static readonly Color Selected = Color.FromArgb(29, 60, 55);
        public static readonly Color Edge = Color.FromArgb(67, 82, 101);
        public static readonly Color Good = Color.FromArgb(130, 230, 189);
        public static readonly Font Body = new Font("Segoe UI", 9.5f);
        public static readonly Font Small = new Font("Segoe UI", 8.5f);
        public static readonly Font Head = new Font("Segoe UI Semibold", 17f);
        public static readonly Font Title = new Font("Segoe UI Semibold", 26f);

        public static Button Button(string text, bool accent)
        {
            Button b = new SurfaceButton(accent);
            b.Text = text;
            b.FlatStyle = FlatStyle.Flat;
            b.FlatAppearance.BorderColor = accent ? Accent : Edge;
            b.BackColor = accent ? Accent : Panel;
            b.FlatAppearance.MouseOverBackColor = accent ? Color.FromArgb(163, 242, 213) : Color.FromArgb(47, 63, 81);
            b.FlatAppearance.MouseDownBackColor = accent ? Color.FromArgb(104, 209, 168) : Color.FromArgb(39, 51, 66);
            b.ForeColor = accent ? Color.Black : Text;
            b.Font = accent ? new Font("Segoe UI Semibold", 10.5f) : Body;
            b.Height = 34;
            return b;
        }

        public static GraphicsPath Outline(Rectangle bounds, int corner)
        {
            int d = corner * 2;
            GraphicsPath path = new GraphicsPath();
            path.AddArc(bounds.Left, bounds.Top, d, d, 180, 90);
            path.AddArc(bounds.Right - d, bounds.Top, d, d, 270, 90);
            path.AddArc(bounds.Right - d, bounds.Bottom - d, d, d, 0, 90);
            path.AddArc(bounds.Left, bounds.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }

        sealed class SurfaceButton : Button
        {
            readonly bool primary;

            public SurfaceButton(bool primary)
            {
                this.primary = primary;
                DoubleBuffered = true;
            }

            protected override void OnPaint(PaintEventArgs e)
            {
                if (SystemInformation.HighContrast || Width < 20 || Height < 20) { base.OnPaint(e); return; }
                Rectangle bounds = new Rectangle(1, 1, Width - 3, Height - 3);
                bool hover = ClientRectangle.Contains(PointToClient(Cursor.Position));
                Color fill = !Enabled ? Panel : !hover ? BackColor :
                    (MouseButtons & MouseButtons.Left) != 0 ? FlatAppearance.MouseDownBackColor : FlatAppearance.MouseOverBackColor;
                Color border = Enabled && Focused ? Theme.Text : FlatAppearance.BorderColor;
                e.Graphics.Clear(Parent != null ? Parent.BackColor : Back);
                e.Graphics.SmoothingMode = SmoothingMode.AntiAlias;
                using (GraphicsPath path = Outline(bounds, Math.Max(5, (int)(e.Graphics.DpiX / 16))))
                using (SolidBrush brush = new SolidBrush(fill))
                using (Pen pen = new Pen(border))
                {
                    e.Graphics.FillPath(brush, path);
                    if (FlatAppearance.BorderSize != 0 || Focused) e.Graphics.DrawPath(pen, path);
                }
                TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis | TextFormatFlags.SingleLine;
                if (TextAlign != ContentAlignment.MiddleLeft) flags |= TextFormatFlags.HorizontalCenter;
                Rectangle area = Rectangle.Inflate(bounds, -Math.Max(8, Padding.Left), 0);
                TextRenderer.DrawText(e.Graphics, Text, Font, area,
                    !Enabled ? Dim : primary ? Back : ForeColor, flags);
            }
        }

        public static Label Label(string text, Font font, Color color)
        {
            Label l = new Label();
            l.Text = text; l.Font = font; l.ForeColor = color; l.BackColor = Color.Transparent; l.AutoSize = true; l.UseMnemonic = false;
            return l;
        }

        public static void StyleCombo(ComboBox combo)
        {
            combo.DrawMode = DrawMode.OwnerDrawFixed;
            combo.DrawItem += delegate(object sender, DrawItemEventArgs e)
            {
                if (e.Index < 0) return;
                bool selected = (e.State & DrawItemState.Selected) != 0;
                Color back = selected && combo.Enabled ? Color.FromArgb(47, 63, 81) : Panel;
                using (SolidBrush fill = new SolidBrush(back)) e.Graphics.FillRectangle(fill, e.Bounds);
                Rectangle box = e.Bounds;
                box.X += 5;
                box.Width -= 5;
                TextRenderer.DrawText(e.Graphics, combo.GetItemText(combo.Items[e.Index]), e.Font, box,
                    combo.Enabled ? Text : Dim, TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
                e.DrawFocusRectangle();
            };
        }
    }

    // The rows of options: a label, a list, and (in the F1 menu) when a change takes effect.
    class OptionsPanel : Panel
    {
        readonly Store store;
        readonly Card card;
        readonly Opt[] options;
        readonly Dictionary<string, ComboBox> boxes = new Dictionary<string, ComboBox>();
        readonly Dictionary<string, string> atStart = new Dictionary<string, string>();
        bool filling;
        public Label Hint;
        public event Action<Opt> Changed;

        public OptionsPanel(Store store, Card card, bool menu, int width)
        {
            this.store = store; this.card = card;
            options = Settings.Options(card);
            BackColor = Theme.Back;
            Width = width;
            int y = 0, labelWidth = menu ? 130 : 150, tagWidth = menu ? 96 : 0;
            foreach (Opt o in options)
            {
                Label l = Theme.Label(o.Label, Theme.Body, Theme.Text);
                l.Location = new Point(0, y + 5);
                Controls.Add(l);
                ComboBox c = new ComboBox();
                c.DropDownStyle = ComboBoxStyle.DropDownList;
                Theme.StyleCombo(c);
                c.FlatStyle = FlatStyle.Flat;
                c.BackColor = Theme.Panel; c.ForeColor = Theme.Text; c.Font = Theme.Body;
                c.Location = new Point(labelWidth, y);
                c.Width = width - labelWidth - tagWidth - (menu ? 10 : 0);
                c.AccessibleName = o.Label;
                c.Items.AddRange(o.Names);
                c.Tag = o;
                c.SelectedIndexChanged += OnPick;
                c.Enter += delegate(object sender, EventArgs e) { ShowHint((Opt)((ComboBox)sender).Tag); };
                Controls.Add(c);
                boxes[o.Key] = c;
                if (menu)
                {
                    Label tag = Theme.Label(o.Live ? "Immediate" : "On restart", Theme.Small, o.Live ? Theme.Good : Theme.Accent);
                    tag.Location = new Point(width - tagWidth, y + 6);
                    Controls.Add(tag);
                }
                y += 32;
            }
            Hint = new Label();
            Hint.Font = Theme.Small; Hint.ForeColor = Theme.Dim; Hint.BackColor = Theme.Back;
            Hint.Location = new Point(0, y + 4);
            Hint.Size = new Size(width, 64);
            Controls.Add(Hint);
            Height = y + 72;
            Fill();
            foreach (Opt o in options) atStart[o.Key] = store.Get(o.Key, o.Otherwise);
        }

        // Selections from the store; lists that cannot apply are greyed.
        public void Fill()
        {
            filling = true;
            foreach (Opt o in options)
            {
                ComboBox c = boxes[o.Key];
                int at = Array.IndexOf(o.Values, store.Get(o.Key, o.Otherwise));
                c.SelectedIndex = at < 0 ? Array.IndexOf(o.Values, o.Otherwise) : at;
            }
            bool dlss = Settings.DlssUsable(store, card);
            boxes["dlss"].Enabled = dlss;
            boxes["framegen"].Enabled = dlss && card.FrameGenerationCapable && store.Get("dlss", "quality") != "off";
            boxes["build"].Enabled = Settings.DiagThere();
            filling = false;
        }

        // The options changed since this panel was made that need a restart.
        public int WaitingForRestart()
        {
            int n = 0;
            foreach (Opt o in options)
                if (!o.Live && atStart[o.Key] != store.Get(o.Key, o.Otherwise)) n++;
            return n;
        }

        void ShowHint(Opt o)
        {
            string more = "";
            if ((o.Key == "dlss" || o.Key == "framegen") && !Settings.DlssUsable(store, card))
                more = !card.Nvidia && card.Gb > 0 ? " (No NVIDIA card found.)" : " (Set the Streamline folder in the launcher window first.)";
            Hint.Text = o.Hint + more;
        }

        void OnPick(object sender, EventArgs e)
        {
            if (filling) return;
            ComboBox c = (ComboBox)sender;
            Opt o = (Opt)c.Tag;
            if (c.SelectedIndex < 0) return;
            store.Set(o.Key, o.Values[c.SelectedIndex]);
            store.Save();
            Fill();
            ShowHint(o);
            if (Changed != null) Changed(o);
        }
    }

    class LoadingForm : Form
    {
        readonly Label stage, detail;
        readonly ProgressBar bar;
        readonly Button skip;
        public event Action Cancelled, Skipped;

        public LoadingForm()
        {
            Text = "VIctory-RD";
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false; MinimizeBox = false; ControlBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Theme.Back;
            AutoScaleDimensions = new SizeF(96f, 96f); AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(560, 236);
            Label head = Theme.Label("Getting ready", Theme.Head, Theme.Text);
            head.Location = new Point(24, 18);
            stage = Theme.Label("", Theme.Body, Theme.Text);
            stage.Location = new Point(26, 66);
            bar = new ProgressBar();
            bar.Location = new Point(26, 94); bar.Size = new Size(508, 14);
            bar.Style = ProgressBarStyle.Marquee; bar.MarqueeAnimationSpeed = 25;
            detail = new Label();
            detail.Font = Theme.Small; detail.ForeColor = Theme.Dim;
            detail.Location = new Point(26, 114); detail.Size = new Size(508, 66);
            Button cancel = Theme.Button("Cancel", false);
            cancel.Location = new Point(444, 186); cancel.Width = 90;
            cancel.Click += delegate { if (Cancelled != null) Cancelled(); };
            skip = Theme.Button("Skip: compile while playing", false);
            skip.Location = new Point(236, 186); skip.Width = 198;
            skip.Visible = false;
            skip.Click += delegate { skip.Enabled = false; if (Skipped != null) Skipped(); };
            Controls.AddRange(new Control[] { head, stage, bar, detail, skip, cancel });
        }

        // done < 0 or total <= 0: no known end (the bar runs to and fro).
        // The pipelines can be left to the run (it compiles what is missing while playing).
        public void CanSkip(bool can) { skip.Visible = can; skip.Enabled = can; }

        public void Show_(string stageText, string detailText, int done, int total)
        {
            stage.Text = stageText;
            detail.Text = detailText;
            if (total > 0 && done >= 0)
            {
                bar.Style = ProgressBarStyle.Continuous;
                bar.Maximum = total; bar.Value = Math.Min(done, total);
            }
            else bar.Style = ProgressBarStyle.Marquee;
        }
    }

    // The settings while playing (F1).
    // The keyboard and mouse controls: %LOCALAPPDATA%\foxhound\controls.txt. The game reads it
    // (VICTORY_CONTROLS_FILE) when it starts and again within half a second of every change.
    // Lines "<function> <key> <key>" (virtual keys in hex, 0 for none), "mouse 0|1",
    // "sensitivity <x>", "invert_y 0|1", "deadzone <x>". A gamepad works beside them.
    class ControlSet
    {
        public static readonly string FilePath = Path.Combine(Store.Dir, "controls.txt");
        public static readonly string[] Names = {
            "menu", "view", "a", "b", "x", "y", "up", "down", "left", "right", "lb", "rb",
            "ls", "rs", "lt", "rt", "move_up", "move_down", "move_left", "move_right",
            "look_up", "look_down", "look_left", "look_right",
        };
        public static readonly string[] Labels = {
            "Menu (Start)", "View (Back)", "A", "B", "X", "Y", "D-pad up", "D-pad down", "D-pad left", "D-pad right",
            "Left bumper (LB)", "Right bumper (RB)", "Left stick click (LS)", "Right stick click (RS)",
            "Left trigger (LT)", "Right trigger (RT)", "Move forward", "Move back", "Move left", "Move right",
            "Look up", "Look down", "Look left", "Look right",
        };
        // The same as the game's own defaults (gameinput.rs, FUNCTIONS).
        static readonly int[] Defaults = {
            0x1B, 0, 0x09, 0, 0x0D, 0x20, 0x08, 0, 0x58, 0, 0x59, 0, 0x26, 0, 0x28, 0, 0x25, 0, 0x27, 0,
            0x51, 0, 0x45, 0, 0x46, 0x10, 0x48, 0x04, 0x5A, 0x02, 0x43, 0x01,
            0x57, 0, 0x53, 0, 0x41, 0, 0x44, 0, 0x49, 0, 0x4B, 0, 0x4A, 0, 0x4C, 0,
        };
        public readonly int[] Keys = new int[48];
        public bool Mouse = true;
        public double Sensitivity = 1.0;
        public bool InvertY;
        public double Deadzone = 0.2;

        public ControlSet() { Reset(); }

        public void Reset()
        {
            Array.Copy(Defaults, Keys, Keys.Length);
            Mouse = true; Sensitivity = 1.0; InvertY = false; Deadzone = 0.2;
        }

        public static ControlSet Load()
        {
            ControlSet c = new ControlSet();
            if (!File.Exists(FilePath)) return c;
            try
            {
                foreach (string line in File.ReadAllLines(FilePath))
                {
                    string[] w = line.Split(new char[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                    if (w.Length < 2) continue;
                    double v;
                    if (w[0] == "mouse") c.Mouse = w[1] != "0";
                    else if (w[0] == "invert_y") c.InvertY = w[1] == "1";
                    else if (w[0] == "sensitivity" && double.TryParse(w[1], NumberStyles.Float, CultureInfo.InvariantCulture, out v)) c.Sensitivity = v;
                    else if (w[0] == "deadzone" && double.TryParse(w[1], NumberStyles.Float, CultureInfo.InvariantCulture, out v)) c.Deadzone = v;
                    else
                    {
                        int i = Array.IndexOf(Names, w[0]);
                        if (i < 0) continue;
                        for (int k = 0; k < 2; k++)
                        {
                            int key = 0;
                            if (k + 1 < w.Length) int.TryParse(w[k + 1], NumberStyles.HexNumber, CultureInfo.InvariantCulture, out key);
                            c.Keys[2 * i + k] = key & 0xFF;
                        }
                    }
                }
            }
            catch (IOException) { }
            return c;
        }

        public void Save()
        {
            StringBuilder b = new StringBuilder();
            for (int i = 0; i < Names.Length; i++)
                b.AppendFormat(CultureInfo.InvariantCulture, "{0} {1:X2} {2:X2}\n", Names[i], Keys[2 * i], Keys[2 * i + 1]);
            b.AppendFormat(CultureInfo.InvariantCulture, "mouse {0}\nsensitivity {1:0.##}\ninvert_y {2}\ndeadzone {3:0.##}\n",
                Mouse ? 1 : 0, Sensitivity, InvertY ? 1 : 0, Deadzone);
            try { Directory.CreateDirectory(Store.Dir); File.WriteAllText(FilePath, b.ToString()); }
            catch (IOException) { }
        }

        public static string KeyName(int vk)
        {
            switch (vk)
            {
                case 0: return "-";
                case 0x01: return "Mouse left";
                case 0x02: return "Mouse right";
                case 0x04: return "Mouse middle";
                case 0x05: return "Mouse side 1";
                case 0x06: return "Mouse side 2";
                case 0x08: return "Backspace";
                case 0x09: return "Tab";
                case 0x0D: return "Enter";
                case 0x10: return "Shift";
                case 0x11: return "Ctrl";
                case 0x12: return "Alt";
                case 0x14: return "Caps Lock";
                case 0x1B: return "Esc";
                case 0x20: return "Space";
                case 0x21: return "Page Up";
                case 0x22: return "Page Down";
                case 0x23: return "End";
                case 0x24: return "Home";
                case 0x25: return "Left";
                case 0x26: return "Up";
                case 0x27: return "Right";
                case 0x28: return "Down";
                case 0x2D: return "Insert";
                case 0x2E: return "Delete";
            }
            if ((vk >= 0x30 && vk <= 0x39) || (vk >= 0x41 && vk <= 0x5A)) return ((char)vk).ToString();
            if (vk >= 0x60 && vk <= 0x69) return "Num " + (vk - 0x60);
            if (vk >= 0x70 && vk <= 0x87) return "F" + (vk - 0x6F);
            return ((Keys)vk).ToString();
        }
    }

    // Keys and mouse buttons for each pad function, and the mouse's camera settings. Each change
    // is saved at once (a running game takes it within half a second).
    class ControlsForm : Form
    {
        readonly ControlSet set = ControlSet.Load();
        readonly Button[] cells = new Button[48];
        readonly Label hint;
        readonly CheckBox mouse, invert;
        readonly NumericUpDown sensitivity;
        Button listening;
        bool justBound;
        bool filling;   // (setting the boxes saves nothing)

        public ControlsForm(bool overGame)
        {
            Text = "VIctory-RD · Controls";
            FormBorderStyle = FormBorderStyle.FixedDialog; MaximizeBox = false; MinimizeBox = false;
            ShowInTaskbar = false; TopMost = overGame; KeyPreview = true;
            StartPosition = FormStartPosition.CenterParent;
            BackColor = Theme.Back; ForeColor = Theme.Text; Font = Theme.Body;
            AutoScaleDimensions = new SizeF(96f, 96f); AutoScaleMode = AutoScaleMode.Dpi;
            Label head = Theme.Label("Controls: keyboard and mouse", Theme.Head, Theme.Text);
            head.Location = new Point(24, 16);
            hint = Theme.Label("Click a key, then press a key or a mouse button for it. Delete clears it. A gamepad works beside these.", Theme.Small, Theme.Dim);
            hint.Location = new Point(26, 54);
            Controls.AddRange(new Control[] { head, hint });
            for (int i = 0; i < 24; i++)
            {
                int col = i / 12, row = i % 12;
                int x = 24 + col * 440, y = 84 + row * 32;
                Label l = Theme.Label(ControlSet.Labels[i], Theme.Body, Theme.Text);
                l.Location = new Point(x, y + 6);
                Controls.Add(l);
                for (int k = 0; k < 2; k++)
                {
                    Button b = Theme.Button("", false);
                    b.Height = 28; b.Width = 118;
                    b.Location = new Point(x + 170 + k * 126, y);
                    b.Tag = 2 * i + k;
                    b.Click += delegate(object sender, EventArgs e) { Clicked((Button)sender); };
                    b.MouseDown += delegate(object sender, MouseEventArgs e) { Pressed((Button)sender, e); };
                    cells[2 * i + k] = b;
                    Controls.Add(b);
                }
            }
            int my = 84 + 12 * 32 + 14;
            mouse = new CheckBox(); mouse.Text = "The mouse turns the camera (the cursor is hidden over the game)";
            mouse.AutoSize = true; mouse.ForeColor = Theme.Text; mouse.Location = new Point(26, my);
            mouse.CheckedChanged += delegate { if (filling) return; set.Mouse = mouse.Checked; set.Save(); };
            Label sl = Theme.Label("Sensitivity", Theme.Body, Theme.Text);
            sl.Location = new Point(26, my + 34);
            sensitivity = new NumericUpDown();
            sensitivity.DecimalPlaces = 1; sensitivity.Increment = 0.1m; sensitivity.Minimum = 0.1m; sensitivity.Maximum = 5m;
            sensitivity.Width = 70; sensitivity.Location = new Point(110, my + 31);
            sensitivity.ValueChanged += delegate { if (filling) return; set.Sensitivity = (double)sensitivity.Value; set.Save(); };
            invert = new CheckBox(); invert.Text = "Invert vertical"; invert.AutoSize = true; invert.ForeColor = Theme.Text;
            invert.Location = new Point(210, my + 33);
            invert.CheckedChanged += delegate { if (filling) return; set.InvertY = invert.Checked; set.Save(); };
            Button defaults = Theme.Button("Defaults", false);
            defaults.Width = 120; defaults.Location = new Point(24 + 880 - 254, my + 26);
            defaults.Click += delegate { set.Reset(); set.Save(); Fill(); };
            Button done = Theme.Button("Done", true);
            done.Width = 120; done.Location = new Point(24 + 880 - 120, my + 26);
            done.Click += delegate { Close(); };
            Controls.AddRange(new Control[] { mouse, sl, sensitivity, invert, defaults, done });
            ClientSize = new Size(24 + 880 + 24, my + 26 + 34 + 20);
            Fill();
        }

        void Fill()
        {
            filling = true;
            for (int n = 0; n < 48; n++) cells[n].Text = ControlSet.KeyName(set.Keys[n]);
            mouse.Checked = set.Mouse;
            sensitivity.Value = Math.Max(sensitivity.Minimum, Math.Min(sensitivity.Maximum, (decimal)set.Sensitivity));
            invert.Checked = set.InvertY;
            filling = false;
        }

        void Clicked(Button b)
        {
            if (justBound) { justBound = false; return; }
            if (listening != null) listening.Text = ControlSet.KeyName(set.Keys[(int)listening.Tag]);
            listening = b;
            b.Text = "press a key...";
        }

        // While a key is being chosen, a mouse button pressed over it is the choice.
        void Pressed(Button b, MouseEventArgs e)
        {
            if (listening == null) return;
            int vk = e.Button == MouseButtons.Left ? 0x01 : e.Button == MouseButtons.Right ? 0x02 : e.Button == MouseButtons.Middle ? 0x04
                : e.Button == MouseButtons.XButton1 ? 0x05 : e.Button == MouseButtons.XButton2 ? 0x06 : 0;
            if (vk == 0) return;
            justBound = e.Button == MouseButtons.Left;
            Bind(vk);
        }

        void Bind(int vk)
        {
            int n = (int)listening.Tag;
            set.Keys[n] = vk;
            set.Save();
            listening.Text = ControlSet.KeyName(vk);
            listening = null;
            string also = "";
            for (int m = 0; m < 48; m++)
                if (vk != 0 && m != n && set.Keys[m] == vk) also += (also.Length > 0 ? ", " : "") + ControlSet.Labels[m / 2];
            hint.Text = also.Length > 0 ? ControlSet.KeyName(vk) + " is also: " + also + "." : "Saved.";
        }

        protected override bool ProcessCmdKey(ref Message msg, Keys keyData)
        {
            if (listening != null)
            {
                Keys k = keyData & System.Windows.Forms.Keys.KeyCode;
                if (k == System.Windows.Forms.Keys.F1 || k == System.Windows.Forms.Keys.F2 || k == System.Windows.Forms.Keys.F3)
                {
                    hint.Text = "F1 opens settings. F2 captures in diagnostics builds. F3 toggles performance.";
                    return true;
                }
                Bind(k == System.Windows.Forms.Keys.Delete ? 0 : (int)k & 0xFF);
                return true;
            }
            return base.ProcessCmdKey(ref msg, keyData);
        }
    }

    class MenuForm : Form
    {
        readonly OptionsPanel panel;
        readonly Label waiting;
        public event Action Back, Restart, Quit;
        public event Action<Opt> Changed;

        public MenuForm(Store store, Card card)
        {
            Text = "VIctory-RD · In-game settings";
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false; TopMost = true; KeyPreview = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = Theme.Back;
            AutoScaleDimensions = new SizeF(96f, 96f); AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(680, 520);
            Padding = new Padding(1);
            Label head = Theme.Label("Settings", Theme.Head, Theme.Text);
            head.Location = new Point(28, 20);
            Label note = Theme.Label("F1 or Esc  Return to game     /     F3  Toggle performance in game", Theme.Small, Theme.Dim);
            note.Location = new Point(30, 58);
            panel = new OptionsPanel(store, card, true, 624);
            panel.Location = new Point(28, 88);
            panel.Changed += delegate(Opt o) { Count(); if (Changed != null) Changed(o); };
            waiting = Theme.Label("", Theme.Small, Theme.Accent);
            waiting.Location = new Point(30, 88 + panel.Height + 2);
            Label other = Theme.Label("Game folder, Streamline folder and further switches: in the launcher window, after quitting.", Theme.Small, Theme.Dim);
            other.Location = new Point(30, 88 + panel.Height + 22);
            int by = 88 + panel.Height + 52;
            Button back = Theme.Button("Back to game", true);
            back.Location = new Point(28, by); back.Width = 160;
            Button keys = Theme.Button("Controls", false);
            keys.Location = new Point(198, by); keys.Width = 130;
            keys.Click += delegate { using (ControlsForm f = new ControlsForm(true)) f.ShowDialog(this); };
            back.Click += delegate { if (Back != null) Back(); };
            Button restart = Theme.Button("Restart the game", false);
            restart.Location = new Point(338, by); restart.Width = 150;
            restart.Click += delegate
            {
                if (Ask("Restart the game now?\n\nSettings marked \"after restart\" take effect. Progress since the title's last save is lost.") && Restart != null) Restart();
            };
            Button quit = Theme.Button("Quit the game", false);
            quit.Location = new Point(498, by); quit.Width = 154;
            quit.Click += delegate
            {
                if (Ask("Quit the game?\n\nProgress since the title's last save is lost.") && Quit != null) Quit();
            };
            Controls.AddRange(new Control[] { head, note, panel, waiting, other, back, keys, restart, quit });
            ClientSize = new Size(680, by + 34 + 26);
            KeyDown += delegate(object sender, KeyEventArgs e) { if ((e.KeyCode == Keys.Escape || e.KeyCode == Keys.F1) && Back != null) Back(); };
            Paint += delegate(object sender, PaintEventArgs e)
            {
                using (Pen p = new Pen(Theme.Accent)) e.Graphics.DrawRectangle(p, 0, 0, Width - 1, Height - 1);
            };
            Count();
        }

        bool Ask(string text)
        {
            return MessageBox.Show(this, text, "VIctory-RD", MessageBoxButtons.YesNo, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2) == DialogResult.Yes;
        }

        void Count()
        {
            int n = panel.WaitingForRestart();
            waiting.Text = n == 0 ? "" : n == 1 ? "1 changed setting takes effect after a restart of the game." : n + " changed settings take effect after a restart of the game.";
        }

        public void Refill() { panel.Fill(); Count(); }
    }

    class MainForm : Form
    {
        readonly Store store = Store.Load();
        readonly Card card = Card.Detect();
        readonly string here = Path.GetDirectoryName(Application.ExecutablePath);
        readonly TextBox gameBox, streamlineBox, cacheBox, bcpackBox, extraBox, logView;
        readonly Label status, overview, hardware;
        readonly ComboBox logPicker, testProfile;
        readonly OptionsPanel panel;
        readonly Dictionary<Panel, Button> pages = new Dictionary<Panel, Button>();
        readonly System.Windows.Forms.Timer watch = new System.Windows.Forms.Timer();
        readonly object toolGate = new object();

        enum Preparation { Play, WarmUsed, Full }
        volatile bool skipPreparation;

        LoadingForm loading;
        MenuForm menu;
        Process game;          // the running title
        Process tool;          // a preparing tool
        volatile bool cancelled;
        StreamWriter log;
        string logPath = "";
        IntPtr window = IntPtr.Zero;
        bool quitting;

        string Victory { get { return Path.Combine(here, Settings.Diag(store) ? "victory-diag.exe" : "victory.exe"); } }

        readonly bool playAtOnce;
        readonly bool prepareOnly;

        // Arguments: --game <folder or executable> sets the game folder; --play starts at once
        // with the saved settings (for a shortcut that skips this window); --prepare translates the
        // shaders and compiles the pipelines with the saved settings, then closes without starting
        // the game.
        public MainForm(string[] args)
        {
            for (int n = 0; n < args.Length; n++)
            {
                if (args[n] == "--play") playAtOnce = true;
                else if (args[n] == "--prepare") { playAtOnce = true; prepareOnly = true; }
                else if (args[n] == "--game" && n + 1 < args.Length)
                {
                    string given = args[++n];
                    string exe = File.Exists(given) ? given : Directory.Exists(given) ? Settings.FindExecutable(given) : null;
                    if (exe != null) { store.Set("game_exe", Path.GetFullPath(exe)); store.Save(); }
                }
            }
            Text = "VIctory-RD Launcher";
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Theme.Back;
            Font = Theme.Body;
            AutoScaleDimensions = new SizeF(96f, 96f); AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(956, 640);
            MinimumSize = new Size(920, 590);

            Panel sidebar = new Panel { Dock = DockStyle.Left, Width = 200, BackColor = Theme.Panel };
            Panel mark = new Panel { Location = new Point(20, 24), Size = new Size(33, 33) };
            mark.Paint += delegate(object sender, PaintEventArgs e)
            {
                e.Graphics.SmoothingMode = SmoothingMode.AntiAlias;
                using (GraphicsPath shape = Theme.Outline(new Rectangle(0, 0, mark.Width - 1, mark.Height - 1), mark.Width / 4))
                using (SolidBrush fill = new SolidBrush(Theme.Selected))
                using (Pen stroke = new Pen(Theme.Accent, Math.Max(2, mark.Width / 12f)))
                {
                    e.Graphics.FillPath(fill, shape);
                    stroke.StartCap = stroke.EndCap = LineCap.Round;
                    e.Graphics.DrawLines(stroke, new[] {
                        new PointF(mark.Width * .24f, mark.Height * .35f),
                        new PointF(mark.Width * .47f, mark.Height * .69f),
                        new PointF(mark.Width * .76f, mark.Height * .29f)
                    });
                }
            };
            sidebar.Controls.Add(mark);
            Label brand = Theme.Label("VIctory-RD", Theme.Head, Theme.Text);
            brand.Location = new Point(61, 18);
            sidebar.Controls.Add(brand);
            AddLabel(sidebar, "R&D 008", 64, 51, Theme.Small, Theme.Dim);
            Panel content = new Panel { Dock = DockStyle.Fill };
            Controls.Add(content);
            Controls.Add(sidebar);

            Panel home = AddPage(content, sidebar, "Overview", 120);
            Panel settings = AddPage(content, sidebar, "Settings", 166);
            Panel logs = AddPage(content, sidebar, "Logs", 212);
            ShortcutHint(sidebar, "F1", "In-game settings", 562);
            ShortcutHint(sidebar, "F3", "Performance", 596);

            AddLabel(home, "Launch", 29, 25, Theme.Title, Theme.Text);
            gameBox = PathRow(home, "Game folder", 32, 90, 658, PickGame);
            status = new Label { Text = "", AutoEllipsis = true, Font = Theme.Body, ForeColor = Theme.Accent,
                Location = new Point(32, 134), Size = new Size(658, 58), AccessibleName = "Launcher status" };
            home.Controls.Add(status);
            Button play = AddButton(home, "Play", 32, 200, 184, true, delegate { Play(); });
            play.Height = 44;
            AddButton(home, "Warm used pipelines", 230, 200, 184, false, delegate { BeginPreparation(Preparation.WarmUsed); }).Height = 44;
            AddLabel(home, "Test profile", 32, 262, Theme.Body, Theme.Text);
            testProfile = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList, AccessibleName = "Test profile",
                Location = new Point(182, 258), Width = 508, FlatStyle = FlatStyle.Flat,
                BackColor = Theme.Panel, ForeColor = Theme.Text };
            testProfile.Items.AddRange(new object[] { "Saved graphics settings", "Native 1440p · Reference", "Native 1440p · Combined",
                "DLSS Quality · Reference", "DLSS Quality · Combined" });
            Theme.StyleCombo(testProfile);
            testProfile.SelectedIndex = 0;
            home.Controls.Add(testProfile);
            Panel summary = new Panel { Location = new Point(32, 312), Size = new Size(658, 126), BackColor = Theme.Panel };
            home.Controls.Add(summary);
            summary.Paint += delegate(object sender, PaintEventArgs e)
            {
                using (Pen line = new Pen(Theme.Edge))
                    e.Graphics.DrawLine(line, summary.Width / 2, 20, summary.Width / 2, summary.Height - 20);
            };
            AddLabel(summary, "Active profile", 20, 19, Theme.Body, Theme.Text);
            AddLabel(summary, "Graphics adapter", 351, 19, Theme.Body, Theme.Text);
            overview = new Label { Location = new Point(20, 52), Size = new Size(290, 60),
                Font = Theme.Body, ForeColor = Theme.Dim };
            hardware = new Label { Location = new Point(351, 52), Size = new Size(287, 60),
                Font = Theme.Body, ForeColor = Theme.Dim, AutoEllipsis = true };
            summary.Controls.AddRange(new Control[] { overview, hardware });
            testProfile.SelectedIndexChanged += delegate { ShowPaths(); };
            AddButton(home, "Recommended settings", 32, 464, 198, false, delegate
            {
                if (Recommended.Ask(this, store, card, false))
                {
                    panel.Fill();
                    ShowPaths();
                    status.Text = "Recommended settings saved.";
                }
            });
            AddButton(home, "Controls", 244, 464, 110, false, delegate { using (ControlsForm f = new ControlsForm(false)) f.ShowDialog(this); });
            AddButton(home, "Desktop shortcut", 368, 464, 156, false, delegate
            {
                status.Text = MakeShortcut() ? "Desktop shortcut created." : "Could not create the desktop shortcut.";
            });

            AddLabel(settings, "Settings", 29, 25, Theme.Title, Theme.Text);
            streamlineBox = PathRow(settings, "Streamline", 32, 83, 658, PickStreamline);
            cacheBox = PathRow(settings, "Cache folder", 32, 123, 658, PickCache);
            bcpackBox = PathRow(settings, "BCPack tables", 32, 163, 658, PickBcpackTables);
            AddLabel(settings, "Startup warm-up", 32, 206, Theme.Body, Theme.Text);
            ComboBox mode = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList, AccessibleName = "Startup warm-up",
                Location = new Point(182, 202), Width = 508, FlatStyle = FlatStyle.Flat,
                BackColor = Theme.Panel, ForeColor = Theme.Text };
            mode.Items.AddRange(new object[] { "Incremental (up to 48 used PSOs)", "On demand (start without warm-up)" });
            Theme.StyleCombo(mode);
            mode.SelectedIndex = store.Get("warm_startup", "1") == "0" ? 1 : 0;
            mode.SelectedIndexChanged += delegate { store.Set("warm_startup", mode.SelectedIndex == 1 ? "0" : "1"); store.Save(); ShowPaths(); };
            settings.Controls.Add(mode);
            if (!store.Has("resolution") && card.Gb > 0 && card.Gb < 11) store.Set("resolution", "1080");
            if (!store.Has("dlss") && Settings.StreamlineDir(store).Length == 0) FindStreamline();
            panel = new OptionsPanel(store, card, false, 658) { Location = new Point(32, 253) };
            panel.Changed += delegate { ShowPaths(); };
            settings.Controls.Add(panel);
            int switchesY = panel.Bottom + 4;
            AddLabel(settings, "Compatibility switches", 32, switchesY, Theme.Body, Theme.Text);
            int gridY = switchesY + 26;
            for (int i = 0; i < Settings.Switches.Length; i++)
            {
                Settings.SwitchOpt sw = Settings.Switches[i];
                int col = i % 2;
                int row = i / 2;
                CheckBox cb = new CheckBox
                {
                    Text = sw.Label,
                    AutoSize = false,
                    Size = new Size(320, 22),
                    ForeColor = Theme.Text,
                    BackColor = Theme.Back,
                    Font = Theme.Body,
                    Location = new Point(col == 0 ? 32 : 368, gridY + row * 25),
                    Checked = store.Get(sw.Key, sw.DefaultOn ? "1" : "0") != "0",
                    AccessibleName = sw.Label
                };
                cb.Enter += delegate { panel.Hint.Text = sw.Hint; };
                cb.MouseEnter += delegate { panel.Hint.Text = sw.Hint; };
                cb.CheckedChanged += delegate
                {
                    store.Set(sw.Key, cb.Checked ? "1" : "0");
                    store.Save();
                };
                settings.Controls.Add(cb);
            }
            int switchRows = (Settings.Switches.Length + 1) / 2;
            int advancedY = gridY + switchRows * 25 + 12;
            AddLabel(settings, "Further switches", 32, advancedY + 4, Theme.Body, Theme.Text);
            extraBox = new TextBox { Multiline = true, ScrollBars = ScrollBars.Vertical, BackColor = Theme.Panel,
                ForeColor = Theme.Text, BorderStyle = BorderStyle.FixedSingle, Font = new Font("Consolas", 10f),
                Location = new Point(182, advancedY), Size = new Size(508, 64), AccessibleName = "Further switches" };
            extraBox.Text = store.Get("extra", "").Replace("\n", "\r\n");
            extraBox.Enter += delegate { panel.Hint.Text = "One NAME=value per line, for example AMBIENT=0.6. These values override the settings above."; };
            extraBox.Leave += delegate { SaveExtra(); };
            settings.Controls.Add(extraBox);
            AddLabel(settings, "Changes are saved automatically. Graphics settings apply at the next start.", 32, advancedY + 85, Theme.Small, Theme.Dim);
            settings.AutoScrollMargin = new Size(0, 24);

            AddLabel(logs, "Logs", 29, 25, Theme.Title, Theme.Text);
            AddLabel(logs, "Warm-up and runtime output", 32, 72, Theme.Body, Theme.Dim);
            logPicker = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList, AccessibleName = "Log file",
                Location = new Point(32, 112), Width = 246, FlatStyle = FlatStyle.Flat,
                BackColor = Theme.Panel, ForeColor = Theme.Text };
            logs.Controls.Add(logPicker);
            Theme.StyleCombo(logPicker);
            logView = new TextBox { Multiline = true, ReadOnly = true, WordWrap = false, ScrollBars = ScrollBars.Both,
                BackColor = Theme.Panel, ForeColor = Theme.Text, BorderStyle = BorderStyle.FixedSingle,
                Font = new Font("Consolas", 10f), Location = new Point(32, 162), Size = new Size(658, 350),
                Anchor = AnchorStyles.Top | AnchorStyles.Left,
                AccessibleName = "Log output" };
            logs.Controls.Add(logView);
            logs.Resize += delegate
            {
                logView.Size = new Size(Math.Max(658, logs.ClientSize.Width - 64), Math.Max(280, logs.ClientSize.Height - 194));
            };
            logPicker.SelectedIndexChanged += delegate { ViewLog(); };
            AddButton(logs, "Refresh", 288, 105, 78, false, RefreshLogs);
            AddButton(logs, "Open folder", 374, 105, 98, false, OpenLogs);
            AddButton(logs, "Copy log tail", 480, 105, 106, false, delegate
            {
                if (logPicker.SelectedItem != null && logView.TextLength > 0)
                    try { Clipboard.SetText(logView.Text); } catch (ExternalException) { }
            });
            Button zipBtn = null;
            zipBtn = AddButton(logs, "Zip logs", 594, 105, 96, false, delegate { ZipLogs(zipBtn); });
            Page(home);
            AcceptButton = play;
            home.VisibleChanged += delegate { AcceptButton = home.Visible ? play : null; };
            watch.Interval = 40;
            watch.Tick += delegate { Watch(); };
            Shown += delegate { play.Focus(); FirstStart(); };
            FormClosing += delegate(object sender, FormClosingEventArgs e)
            {
                store.Set("extra", extraBox.Text.Replace("\r", ""));
                store.Save();
                if (game != null && !quitting) { e.Cancel = true; Hide(); }
            };
            ShowPaths();
            panel.Fill();
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Native.DarkCaption(Handle);
        }

        static void ShortcutHint(Panel sidebar, string key, string text, int top)
        {
            Label cap = new Label { Text = key, Font = Theme.Small, BorderStyle = BorderStyle.FixedSingle,
                ForeColor = Theme.Text, TextAlign = ContentAlignment.MiddleCenter,
                Location = new Point(20, top), Size = new Size(28, 23), Anchor = AnchorStyles.Left | AnchorStyles.Bottom };
            sidebar.Controls.Add(cap);
            AddLabel(sidebar, text, 57, top + 3, Theme.Small, Theme.Dim).Anchor = AnchorStyles.Left | AnchorStyles.Bottom;
        }

        Panel AddPage(Panel content, Panel sidebar, string title, int top)
        {
            Panel page = new Panel { Dock = DockStyle.Fill, AutoScroll = true, BackColor = Theme.Back };
            content.Controls.Add(page);
            Button nav = AddButton(sidebar, title, 16, top, 168, false, delegate { Page(page); });
            nav.TextAlign = ContentAlignment.MiddleLeft;
            nav.Padding = new Padding(12, 0, 0, 0);
            nav.FlatAppearance.BorderSize = 0;
            pages.Add(page, nav);
            if (title == "Logs") nav.Click += delegate { RefreshLogs(); };
            return page;
        }

        void Page(Panel page)
        {
            foreach (KeyValuePair<Panel, Button> item in pages)
            {
                bool active = item.Key == page;
                item.Key.Visible = active;
                item.Value.BackColor = active ? Theme.Selected : Theme.Panel;
                item.Value.ForeColor = active ? Theme.Accent : Theme.Text;
            }
            page.BringToFront();
        }

        static Label AddLabel(Control parent, string text, int x, int y, Font font, Color color)
        {
            Label label = Theme.Label(text, font, color);
            label.Location = new Point(x, y);
            parent.Controls.Add(label);
            return label;
        }

        static Button AddButton(Control parent, string text, int x, int y, int width, bool accent, Action action)
        {
            Button button = Theme.Button(text, accent);
            button.Location = new Point(x, y);
            button.Size = new Size(width, 36);
            button.Click += delegate { action(); };
            parent.Controls.Add(button);
            return button;
        }

        TextBox PathRow(Panel page, string label, int x, int y, int width, Action pick)
        {
            AddLabel(page, label, x, y + 6, Theme.Body, Theme.Text);
            TextBox path = new TextBox { ReadOnly = true, BackColor = Theme.Panel, ForeColor = Theme.Text,
                BorderStyle = BorderStyle.FixedSingle, Font = Theme.Body, AccessibleName = label,
                Location = new Point(x + 150, y + 4), Width = width - 258 };
            page.Controls.Add(path);
            AddButton(page, "Browse", x + width - 96, y - 2, 96, false, pick).AccessibleName = "Browse " + label;
            return path;
        }

        void SaveExtra()
        {
            store.Set("extra", extraBox.Text.Replace("\r", ""));
            store.Save();
        }

        void OpenLogs()
        {
            try
            {
                Directory.CreateDirectory(Store.LogDir);
                Process.Start("explorer.exe", "\"" + Store.LogDir + "\"");
            }
            catch (IOException e) { logView.Text = e.Message; }
            catch (UnauthorizedAccessException e) { logView.Text = e.Message; }
            catch (System.ComponentModel.Win32Exception e) { logView.Text = e.Message; }
        }

        void ZipLogs(Button trigger)
        {
            string victoryExe = Victory;
            if (!File.Exists(victoryExe))
            {
                logView.Text = "Keep victory.exe beside this launcher.";
                return;
            }
            Dictionary<string, string> env = Settings.Environment_(store, card);
            trigger.Enabled = false;
            logView.Text = "Zipping logs...";
            ThreadPool.QueueUserWorkItem(delegate
            {
                string output = "";
                try
                {
                    ProcessStartInfo psi = new ProcessStartInfo(victoryExe, "zip-logs")
                    {
                        WorkingDirectory = here,
                        UseShellExecute = false,
                        CreateNoWindow = true,
                        RedirectStandardOutput = true,
                        RedirectStandardError = true
                    };
                    psi.EnvironmentVariables["VICTORY_HOME"] = Store.Dir;
                    string dataDir;
                    if (env.TryGetValue("VICTORY_DATA_DIR", out dataDir) && dataDir.Length > 0)
                        psi.EnvironmentVariables["VICTORY_DATA_DIR"] = dataDir;
                    using (Process p = Process.Start(psi))
                    {
                        StringBuilder err = new StringBuilder();
                        p.ErrorDataReceived += delegate(object sender, DataReceivedEventArgs ev)
                        {
                            if (ev.Data != null) lock (err) err.AppendLine(ev.Data);
                        };
                        p.BeginErrorReadLine();
                        string stdout = p.StandardOutput.ReadToEnd();
                        p.WaitForExit();
                        string combined = (stdout + "\n" + err.ToString()).Trim();
                        output = p.ExitCode == 0
                            ? (combined.Length > 0 ? combined : "Logs zipped.")
                            : "zip-logs exited with code " + p.ExitCode + (combined.Length > 0 ? "\n\n" + combined : "");
                    }
                }
                catch (Exception ex) { output = ex.Message; }
                try
                {
                    if (!IsDisposed) BeginInvoke((Action)delegate
                    {
                        logView.Text = output.Replace("\r\n", "\n").Replace("\n", "\r\n");
                        trigger.Enabled = true;
                    });
                }
                catch (ObjectDisposedException) { }
            });
        }

        void RefreshLogs()
        {
            string selected = logPicker.SelectedItem as string;
            try
            {
                logPicker.Items.Clear();
                if (Directory.Exists(Store.LogDir))
                {
                    string[] paths = Directory.GetFiles(Store.LogDir, "*.log");
                    Array.Sort(paths, delegate(string a, string b) { return File.GetLastWriteTimeUtc(b).CompareTo(File.GetLastWriteTimeUtc(a)); });
                    foreach (string path in paths) logPicker.Items.Add(Path.GetFileName(path));
                }
                int index = selected == null ? -1 : logPicker.Items.IndexOf(selected);
                if (logPicker.Items.Count != 0) logPicker.SelectedIndex = index < 0 ? 0 : index;
                else logView.Text = "Run the title or warm pipelines to create a log.";
            }
            catch (IOException e) { logView.Text = e.Message; }
            catch (UnauthorizedAccessException e) { logView.Text = e.Message; }
        }

        void ViewLog()
        {
            string file = logPicker.SelectedItem as string;
            if (file == null) return;
            try
            {
                using (FileStream stream = new FileStream(Path.Combine(Store.LogDir, file), FileMode.Open,
                    FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (StreamReader reader = new StreamReader(stream, Encoding.UTF8))
                {
                    bool tail = stream.Length > 96 * 1024;
                    if (tail)
                    {
                        stream.Seek(-96 * 1024, SeekOrigin.End);
                        reader.ReadLine();
                    }
                    logView.Text = (tail ? "Showing the end of the log. Open the folder for the full file.\r\n\r\n" : "")
                        + reader.ReadToEnd().Replace("\r\n", "\n").Replace("\n", "\r\n");
                }
                logView.SelectionStart = logView.TextLength;
                logView.ScrollToCaret();
            }
            catch (IOException e) { logView.Text = e.Message; }
            catch (UnauthorizedAccessException e) { logView.Text = e.Message; }
        }

        void ShowPaths()
        {
            string exe = store.Get("game_exe", "");
            gameBox.Text = exe.Length > 0 ? Path.GetDirectoryName(exe) : "(not set)";
            string sl = Settings.StreamlineDir(store);
            streamlineBox.Text = sl.Length > 0 ? sl : "(not set: no DLSS)";
            string cache = Settings.CacheDir(store);
            cacheBox.Text = cache.Length > 0 ? cache : Settings.DefaultCacheDir;
            string tables = Settings.BcpackTables(store);
            bcpackBox.Text = tables.Length > 0 ? tables : "(choose your local table file)";
            Settings.TestProfile profile = (Settings.TestProfile)testProfile.SelectedIndex;
            bool test = profile != Settings.TestProfile.Saved;
            string renderer = test ? (Settings.QualityTest(profile) ? "DLSS Quality" : "Native 1440p")
                : Settings.DlssUsable(store, card) && Settings.EffectiveDlss(store) != "off"
                    ? "DLSS " + Settings.EffectiveDlss(store) : "DLSS off";
            overview.Text = string.Format("{0}  ·  Save profile {1}\r\n{2}  ·  {3}",
                !test && Settings.SeriesS(store) ? "Series S" : "Series X",
                store.Get("profile", "1"),
                renderer,
                store.Get("warm_startup", "1") == "0" ? "On-demand warm-up" : "Incremental warm-up");
            hardware.Text = (card.Name.Length == 0 ? "Default GPU" : card.Name)
                + (card.Gb > 0 ? string.Format("\r\n{0:0.#} GB VRAM", card.Gb) : "");
        }

        void FirstStart()
        {
            if (!File.Exists(Victory))
                status.Text = "Keep victory.exe beside this launcher.";
            else if (playAtOnce)
                BeginPreparation(prepareOnly ? Preparation.Full : Preparation.Play);
            else if (!File.Exists(store.Get("game_exe", "")))
                status.Text = "Choose the folder that contains your title executable.";
            else
                status.Text = "Ready";
        }

        void PickGame()
        {
            while (true)
            {
                using (FolderBrowserDialog d = new FolderBrowserDialog())
                {
                    d.Description = "The folder that holds your own copy of the title (the folder with its .exe).";
                    d.ShowNewFolderButton = false;
                    string now = store.Get("game_exe", "");
                    if (now.Length > 0) d.SelectedPath = Path.GetDirectoryName(now);
                    if (d.ShowDialog(this) != DialogResult.OK) return;
                    string exe = Settings.FindExecutable(d.SelectedPath);
                    if (exe != null)
                    {
                        store.Set("game_exe", exe);
                        store.Save();
                        ShowPaths();
                        status.Text = "";
                        return;
                    }
                    if (MessageBox.Show(this, "The title's executable was not found in\n" + d.SelectedPath + "\n(nor one folder below). Choose another folder?", "VIctory-RD", MessageBoxButtons.RetryCancel, MessageBoxIcon.Warning) != DialogResult.Retry) return;
                }
            }
        }

        // The folder of sl.interposer.dll: the folder given, or below it (an SDK's bin\x64).
        static string InterposerFolder(string folder, int depth)
        {
            try
            {
                if (File.Exists(Path.Combine(folder, "sl.interposer.dll"))) return folder;
                if (depth == 0) return null;
                foreach (string sub in Directory.GetDirectories(folder))
                {
                    string name = Path.GetFileName(sub).ToLowerInvariant();
                    if (name == "development" || name == "arm64" || name == "x86") continue;   // unsigned or other builds
                    string found = InterposerFolder(sub, depth - 1);
                    if (found != null) return found;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return null;
        }

        void FindStreamline()
        {
            foreach (string guess in new string[] { Environment.GetEnvironmentVariable("VICTORY_STREAMLINE_DIR"), Path.Combine(here, "streamline") })
            {
                if (string.IsNullOrEmpty(guess) || !Directory.Exists(guess)) continue;
                string found = InterposerFolder(guess, 3);
                if (found != null) { store.Set("streamline_dir", found); return; }
            }
            if (!store.Has("dlss")) store.Set("dlss", "off");
        }

        // The folder of the translated shaders and pipelines (several GB): another drive when C: is full.
        void PickCache()
        {
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = "Choose an existing cache to reuse it or select a folder for a new cache.";
                d.ShowNewFolderButton = true;
                if (d.ShowDialog(this) != DialogResult.OK) return;
                string chosen = Path.GetFullPath(d.SelectedPath);
                bool isDefault = string.Equals(chosen.TrimEnd(Path.DirectorySeparatorChar), Settings.DefaultCacheDir.TrimEnd(Path.DirectorySeparatorChar), StringComparison.OrdinalIgnoreCase);
                store.Set("cache_dir", isDefault ? "" : chosen);
                store.Save();
                ShowPaths();
            }
        }

        void PickBcpackTables()
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = "Choose your authorized local BCPack table file";
                d.Filter = "Table files (*.bin)|*.bin|All files (*.*)|*.*";
                d.CheckFileExists = true;
                if (d.ShowDialog(this) != DialogResult.OK) return;
                store.Set("bcpack_tables", Path.GetFullPath(d.FileName));
                store.Save();
                ShowPaths();
            }
        }

        void PickStreamline()
        {
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = "The folder of NVIDIA's Streamline SDK (the one you downloaded from NVIDIA and unpacked; its bin\\x64 holds sl.interposer.dll).";
                d.ShowNewFolderButton = false;
                if (d.ShowDialog(this) != DialogResult.OK) return;
                string found = InterposerFolder(d.SelectedPath, 3);
                if (found == null)
                {
                    MessageBox.Show(this, "No sl.interposer.dll in that folder or below it.", "VIctory-RD", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                    return;
                }
                store.Set("streamline_dir", found);
                if (store.Get("dlss", "off") == "off") store.Set("dlss", "quality");
                store.Save();
                ShowPaths();
                panel.Fill();
            }
        }

        bool MakeShortcut()
        {
            try
            {
                string path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "VIctory-RD.lnk");
                IShellLinkW link = (IShellLinkW)new ShellLinkObject();
                link.SetPath(Application.ExecutablePath);
                link.SetWorkingDirectory(here);
                link.SetDescription("VIctory-RD Launcher");
                ((System.Runtime.InteropServices.ComTypes.IPersistFile)link).Save(path, false);
                return true;
            }
            catch (Exception) { return false; }
        }

        // ---- preparing and starting ----

        void Play()
        {
            BeginPreparation(Preparation.Play);
        }

        void BeginPreparation(Preparation mode)
        {
            if (game != null || loading != null) return;
            SaveExtra();
            if (!File.Exists(Victory)) { status.Text = "Keep victory.exe beside this launcher."; return; }
            string exe = store.Get("game_exe", "");
            if (mode != Preparation.WarmUsed && !File.Exists(exe))
            {
                PickGame();
                exe = store.Get("game_exe", "");
                if (!File.Exists(exe)) return;
            }
            if (mode == Preparation.Play)
            {
                string memory = MemoryCheck.Warning();
                if (memory != null && MessageBox.Show(this, memory, "VIctory-RD", MessageBoxButtons.YesNo,
                    MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) != DialogResult.Yes) return;
            }
            Settings.TestProfile profile = (Settings.TestProfile)testProfile.SelectedIndex;
            if (Settings.QualityTest(profile) && !Settings.DlssUsable(store, card))
            {
                status.Text = "The DLSS test requires NVIDIA RTX and a Streamline folder in Settings.";
                return;
            }
            Dictionary<string, string> env = Settings.Environment_(store, card);
            Settings.ApplyTestProfile(env, profile, Settings.StreamlineDir(store));
            if (File.Exists(exe)) env["VICTORY_GAME_DIR"] = Path.GetDirectoryName(exe);
            string console = profile == Settings.TestProfile.Saved && Settings.SeriesS(store) ? "series-s" : "series-x";
            if (mode == Preparation.Play && store.Get("warm_startup", "1") == "0")
            {
                cancelled = false;
                Hide();
                Start(exe, console, env);
                return;
            }
            cancelled = false;
            skipPreparation = false;
            loading = new LoadingForm();
            loading.CanSkip(mode == Preparation.Play);
            loading.Skipped += delegate { StopPreparation(true); };
            loading.Cancelled += delegate { StopPreparation(false); EndProcess(game); };
            loading.Show();
            Hide();
            Thread worker = new Thread(delegate() { Prepare(exe, console, env, mode); });
            worker.IsBackground = true;
            worker.Start();
        }

        void StopPreparation(bool skip)
        {
            lock (toolGate)
            {
                if (skip) skipPreparation = true;
                else cancelled = true;
                try { if (tool != null && !tool.HasExited) tool.Kill(); }
                catch (InvalidOperationException) { }
                catch (System.ComponentModel.Win32Exception) { }
            }
        }

        void Ui(Action a)
        {
            try { if (IsHandleCreated) BeginInvoke(a); }
            catch (InvalidOperationException) { }
        }

        void Stage(string stage, string detail, int done, int total)
        {
            Ui(delegate { if (loading != null) loading.Show_(stage, detail, done, total); });
        }

        void Prepare(string exe, string console, Dictionary<string, string> env, Preparation mode)
        {
            try
            {
                Directory.CreateDirectory(Store.LogDir);
                string prepLog = Path.Combine(Store.LogDir, "prepare.log");
                File.WriteAllText(prepLog, "");
                int code = 0;
                if (mode == Preparation.Full)
                {
                    Stage("Translating shaders", "Full preparation scans the supplied title folder.", -1, 0);
                    code = RunTool("shaders \"" + Path.GetDirectoryName(exe) + "\" --jobs 4", env, prepLog, delegate(string line)
                    {
                        if (line.Contains("shaders in the cache")) Stage("Translating shaders", line, -1, 0);
                    });
                }
                string summary = "";
                if (code == 0 && !cancelled && !skipPreparation)
                {
                    Stage("Preparing pipelines", mode == Preparation.Full
                        ? "Warming the full Pipeline Book."
                        : "Checking recorded pipelines and compiling a bounded batch.", -1, 0);
                    string command = mode == Preparation.Full ? "warm --jobs 2"
                        : mode == Preparation.WarmUsed ? "warm --startup --limit 256 --jobs 2"
                        : "warm --startup --jobs 2";
                    code = RunTool(command, env, prepLog, delegate(string line)
                    {
                        if (line.Contains(" to make")) summary = line;
                        Match progress = Regex.Match(line, @"^(\d+) of (\d+), ");
                        if (!progress.Success) return;
                        int done = int.Parse(progress.Groups[1].Value), total = int.Parse(progress.Groups[2].Value);
                        Stage("Preparing pipelines", string.Format("{0:N0} of {1:N0} recipes processed", done, total), done, total);
                    });
                }
                if (code != 0 && mode == Preparation.Play && !skipPreparation && !cancelled)
                {
                    try { File.AppendAllText(prepLog, "\r\nWarm-up ended with code " + code + ". Starting on demand.\r\n"); }
                    catch (IOException) { }
                    catch (UnauthorizedAccessException) { }
                }
                Ui(delegate
                {
                    if (cancelled) { BackToLauncher("Preparation stopped. Completed work is kept."); return; }
                    if (mode != Preparation.Play)
                    {
                        if (mode == Preparation.Full && code == 0) { Application.Exit(); return; }
                        BackToLauncher(code != 0 ? "Warm-up failed. See prepare.log under Logs."
                            : summary.Contains("0 to make") && !summary.Contains(" unplanned)") ? "No recorded pipelines matched this pass."
                            : "Warm-up finished. See prepare.log for reused and deferred recipes.");
                        return;
                    }
                    if (loading != null) loading.CanSkip(false);
                    Stage("Starting the title", "F1 opens settings. F3 toggles performance.", -1, 0);
                    Start(exe, console, env);
                });
            }
            catch (Exception e)
            {
                string text = e.Message;
                Ui(delegate { BackToLauncher("Could not prepare: " + text); });
            }
        }

        static ProcessStartInfo Info(string exe, string arguments, string folder, Dictionary<string, string> env)
        {
            ProcessStartInfo i = new ProcessStartInfo(exe, arguments);
            i.UseShellExecute = false; i.CreateNoWindow = true;
            i.RedirectStandardOutput = true; i.RedirectStandardError = true;
            i.StandardOutputEncoding = Encoding.UTF8; i.StandardErrorEncoding = Encoding.UTF8;
            i.WorkingDirectory = folder;
            // Switches left over in this session do not reach the run.
            List<string> old = new List<string>();
            foreach (System.Collections.DictionaryEntry e in i.EnvironmentVariables)
                if (e.Key.ToString().StartsWith("VICTORY_", StringComparison.OrdinalIgnoreCase)) old.Add(e.Key.ToString());
            foreach (string k in old) i.EnvironmentVariables.Remove(k);
            foreach (KeyValuePair<string, string> p in env) i.EnvironmentVariables[p.Key] = p.Value;
            return i;
        }

        int RunTool(string arguments, Dictionary<string, string> env, string logFile, Action<string> line)
        {
            object gate = new object();
            using (StreamWriter w = new StreamWriter(logFile, true, new UTF8Encoding(false)))
            using (Process p = new Process())
            {
                w.AutoFlush = true;
                p.StartInfo = Info(Victory, arguments, here, env);
                DataReceivedEventHandler on = delegate(object sender, DataReceivedEventArgs e)
                {
                    if (e.Data == null) return;
                    lock (gate) { w.WriteLine(e.Data); }
                    line(e.Data);
                };
                p.OutputDataReceived += on;
                p.ErrorDataReceived += on;
                lock (gate) { w.WriteLine("> victory.exe " + arguments); }
                lock (toolGate)
                {
                    if (cancelled || skipPreparation) return 1;
                    p.Start();
                    tool = p;
                }
                try
                {
                    p.BeginOutputReadLine();
                    p.BeginErrorReadLine();
                    p.WaitForExit();
                    return p.ExitCode;
                }
                finally
                {
                    lock (toolGate) { tool = null; }
                }
            }
        }

        // Ends a tool or the game. The processes `victory warm` starts end by themselves at their
        // next line once the one that started them is gone.
        static void EndProcess(Process p)
        {
            if (p == null) return;
            try
            {
                if (p.HasExited) return;
                p.Kill();
                p.WaitForExit(5000);
            }
            catch (Exception) { }
        }

        void Start(string exe, string console, Dictionary<string, string> env)
        {
            if (cancelled) { BackToLauncher("Cancelled."); return; }
            try
            {
                // The last 8 VIctory-RD runtime logs are kept.
                Directory.CreateDirectory(Store.LogDir);
                string[] old = Directory.GetFiles(Store.LogDir, "victory-rd-*.log");
                Array.Sort(old, StringComparer.Ordinal);
                for (int n = 0; n < old.Length - 7; n++) { try { File.Delete(old[n]); } catch (IOException) { } }
                // A capture trigger left by an earlier run (the layer watches the file and does not remove it) would
                // capture this run's first frame, and a run takes one capture: F2 then did nothing (2026-11-29).
                try { File.Delete(Path.Combine(Settings.CaptureDir, "go")); } catch (IOException) { } catch (UnauthorizedAccessException) { }
                logPath = Path.Combine(Store.LogDir, "victory-rd-" + DateTime.Now.ToString("yyyyMMdd-HHmmssfff") + ".log");
                log = new StreamWriter(logPath, false, new UTF8Encoding(false));
                log.AutoFlush = true;
                List<string> parts = new List<string>();
                foreach (KeyValuePair<string, string> p in env) if (p.Key != "VICTORY_GAME_DIR") parts.Add(p.Key + "=" + p.Value);
                parts.Sort(StringComparer.Ordinal);
                log.WriteLine("# launcher " + Application.ProductVersion + "; card: " + card.Name + string.Format(" {0:0.#} GB", card.Gb) + "; console=" + console + "; display=" + store.Get("display", "fullscreen") + "; switches: " + string.Join(" ", parts.ToArray()));
                Process p2 = new Process();
                p2.StartInfo = Info(Victory, "run \"" + exe + "\" --console " + console + " --execute", here, env);
                StreamWriter w = log;
                DataReceivedEventHandler on = delegate(object sender, DataReceivedEventArgs e)
                {
                    if (e.Data == null) return;
                    if (e.Data.StartsWith("victory-key ", StringComparison.Ordinal))
                    {
                        string key = e.Data.Substring(12).Trim();
                        Ui(delegate { GameKey(key); });
                    }
                    lock (w) { try { w.WriteLine(e.Data); } catch (ObjectDisposedException) { } }
                };
                p2.OutputDataReceived += on;
                p2.ErrorDataReceived += on;
                p2.Start();
                p2.BeginOutputReadLine(); p2.BeginErrorReadLine();
                game = p2;
                SetPriority();
                window = IntPtr.Zero;
                watch.Start();
            }
            catch (Exception e)
            {
                BackToLauncher("The title could not be started: " + e.Message);
            }
        }

        void BackToLauncher(string text)
        {
            watch.Stop();
            if (loading != null) { loading.Close(); loading = null; }
            if (menu != null) { menu.Close(); menu = null; }
            if (game != null) { try { game.Dispose(); } catch (Exception) { } game = null; }
            if (log != null) { lock (log) { log.Dispose(); } log = null; }
            window = IntPtr.Zero;
            status.Text = text;
            panel.Fill();
            ShowPaths();
            Show();
            Activate();
        }

        // The last "Error: ..." line the game wrote, with a space in front; "" if none.
        string LastError()
        {
            try
            {
                // The game's output is read to its end first.
                if (game != null) game.WaitForExit();
                string found = "";
                using (FileStream f = new FileStream(logPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (StreamReader r = new StreamReader(f))
                {
                    string line;
                    while ((line = r.ReadLine()) != null)
                        if (line.StartsWith("Error: ", StringComparison.Ordinal)) found = line.Substring(7);
                }
                return found.Length > 0 ? "\n\n" + found + "\n\n" : "";
            }
            catch (Exception) { return ""; }
        }

        // ---- while the title runs (every 40 ms) ----

        void Watch()
        {
            if (game == null) return;
            if (game.HasExited)
            {
                int code = 0;
                try { code = game.ExitCode; } catch (InvalidOperationException) { }
                if (quitting) { Application.Exit(); return; }
                BackToLauncher(window == IntPtr.Zero
                    ? "The title ended before its window appeared (code " + code + ")." + LastError() + " The rest is at the end of the newest log (Logs)."
                    : "The title ended (code " + code + "). Log: " + Path.GetFileName(logPath));
                return;
            }
            if (window == IntPtr.Zero)
            {
                game.Refresh();
                IntPtr h = game.MainWindowHandle;
                if (h == IntPtr.Zero) return;
                window = h;
                if (loading != null) { loading.Close(); loading = null; }
            }
        }

        // A key the game's window was given (its line "victory-key F1" on standard output).
        void GameKey(string key)
        {
            if (game == null) return;
            if (key == "F1")
            {
                if (menu != null && menu.Visible) CloseMenu();
                else OpenMenu();
            }
            // F2 (diagnostics build): the frame being drawn is saved.
            else if (key == "F2" && Settings.Diag(store))
            {
                try
                {
                    Directory.CreateDirectory(Settings.CaptureDir);
                    File.WriteAllText(Path.Combine(Settings.CaptureDir, "go"), "go");
                    File.AppendAllText(Path.Combine(Settings.CaptureDir, "notes.txt"), DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + " F2, log " + Path.GetFileName(logPath) + "\r\n");
                }
                catch (IOException) { }
            }
        }

        void SetPriority()
        {
            if (game == null) return;
            try
            {
                string p = store.Get("priority", "normal");
                game.PriorityClass = p == "high" ? ProcessPriorityClass.High : p == "above" ? ProcessPriorityClass.AboveNormal : ProcessPriorityClass.Normal;
            }
            catch (Exception) { }
        }

        void OpenMenu()
        {
            if (menu == null)
            {
                menu = new MenuForm(store, card);
                menu.Back += CloseMenu;
                menu.Changed += delegate(Opt o)
                {
                    if (o.Key == "priority") SetPriority();
                };
                menu.Restart += delegate { RestartGame(); };
                menu.Quit += delegate { quitting = true; EndGame(); };
            }
            menu.Refill();
            PlaceMenu();
            menu.Show();
            menu.Activate();
        }

        void PlaceMenu()
        {
            Rectangle m = window != IntPtr.Zero ? Screen.FromHandle(window).Bounds : Screen.PrimaryScreen.Bounds;
            menu.Location = new Point(m.Left + (m.Width - menu.Width) / 2, m.Top + (m.Height - menu.Height) / 2);
        }

        void CloseMenu()
        {
            if (menu != null) menu.Hide();
            if (window != IntPtr.Zero) Native.SetForegroundWindow(window);
        }

        // Asks the window to close, then ends the process (the title has no way out of its own).
        void EndGame()
        {
            if (menu != null) menu.Hide();
            Process p = game;
            if (p == null) return;
            try
            {
                if (!p.HasExited) { p.CloseMainWindow(); if (!p.WaitForExit(2500)) EndProcess(p); p.WaitForExit(5000); }
            }
            catch (Exception) { }
        }

        void RestartGame()
        {
            EndGame();
            BackToLauncher("");
            Play();
        }
    }

    static class Program
    {
        [STAThread]
        static void Main(string[] args)
        {
            if (args.Length == 2 && args[0] == "--export-base-environment")
            {
                Settings.ExportBaseEnvironment(args[1]);
                return;
            }
            Native.SetProcessDPIAware();
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            bool first;
            using (Mutex one = new Mutex(true, "FoxhoundLauncher-7c1e", out first))
            {
                if (!first)
                {
                    MessageBox.Show("VIctory-RD is already running. Press F1 in the game to open settings.", "VIctory-RD", MessageBoxButtons.OK, MessageBoxIcon.Information);
                    return;
                }
                Application.Run(new MainForm(args));
            }
        }
    }
}
