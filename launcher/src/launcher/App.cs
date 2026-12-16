// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Threading;
using System.Windows;

namespace Kelvaroq {
internal sealed class Locale {
    internal static readonly string[] Codes = InterfaceLanguages.Codes;
    internal static readonly string[] Names = InterfaceLanguages.Names;
    internal string Code;
    internal Dictionary<string,string> Strings;
    internal CultureInfo Culture;
    internal Locale(string preference) : this(preference,CultureInfo.CurrentUICulture.Name) {}
    internal Locale(string preference,string system) {
        if (!Product.Enabled("KELVAROQ_LAUNCHER_I18N")) preference = "fr";
        Code = Resolve(preference,system);
        Culture = CultureInfo.CreateSpecificCulture(Code);
        using (var r = new StreamReader(Assembly.GetExecutingAssembly().GetManifestResourceStream(Code + ".json")))
            Strings = Files.Json.Deserialize<Dictionary<string,string>>(r.ReadToEnd());
        var ux = Assembly.GetExecutingAssembly().GetManifestResourceStream("ux-" + Code + ".json");
        if (ux != null) using (var r = new StreamReader(ux))
            foreach (var pair in Files.Json.Deserialize<Dictionary<string,string>>(r.ReadToEnd())) if (!Strings.ContainsKey(pair.Key)) Strings[pair.Key] = pair.Value;
        var agents = Assembly.GetExecutingAssembly().GetManifestResourceStream("agents-" + Code + ".json");
        if (agents != null) using (var r = new StreamReader(agents))
            foreach (var pair in Files.Json.Deserialize<Dictionary<string,string>>(r.ReadToEnd())) if (!Strings.ContainsKey(pair.Key)) Strings[pair.Key] = pair.Value;
    }
    internal static string Resolve(string preference,string system) {
        return InterfaceLanguages.Match(preference) ?? InterfaceLanguages.Match(system) ?? "en";
    }
    internal static string Clean(string preference) {
        return Codes.FirstOrDefault(c => String.Equals(c,preference,StringComparison.OrdinalIgnoreCase)) ?? "system";
    }
    internal string T(string key, params object[] args) { return String.Format(Culture,Strings[key],args); }
    internal string BenchDate(DateTime utc) {
        DateTime local = utc.ToLocalTime();
        if (!Product.Enabled("KELVAROQ_BENCH_WINDOWS_TIME")) return local.ToString("g",Culture);
        return local.ToString("d",CultureInfo.CurrentCulture) + " " + local.ToString("t",CultureInfo.CurrentCulture);
    }
    internal string Error(Exception ex) {
        var problem = ex as Problem;
        if (problem != null && problem.Folder != null) return problem.Folder.Text(this);
        if (problem != null && Strings.ContainsKey(problem.Message)) return T(problem.Message,problem.Args);
        return T("failed") + "\n" + ex.Message;
    }
}
internal enum EngineState { None, Ending, Live }
internal static class Product {
    internal const string SteamRequest = "steam-play.request";
    internal static string Version {
        get {
            var info = (AssemblyInformationalVersionAttribute)Attribute.GetCustomAttribute(Assembly.GetExecutingAssembly(),typeof(AssemblyInformationalVersionAttribute));
            return info != null && Release.Number("v" + info.InformationalVersion) != null ? info.InformationalVersion : Assembly.GetExecutingAssembly().GetName().Version.ToString(3);
        }
    }
#if TESTER
    internal static readonly bool Tester = true;
#else
    internal static readonly bool Tester = false;
#endif
    internal static readonly string Base = AppDomain.CurrentDomain.BaseDirectory;
    internal static bool Enabled(string key) { return Environment.GetEnvironmentVariable(key) != "0"; }
    internal static string ProfileDir {
        get {
            string dir = Environment.GetEnvironmentVariable("KELVAROQ_PROFILE_DIR");
            if (String.IsNullOrWhiteSpace(dir)) return null;
            dir = dir.Trim();
            bool absolute = dir.Length > 2 && ((Char.IsLetter(dir[0]) && dir[1] == ':' && (dir[2] == '\\' || dir[2] == '/')) || dir.StartsWith(@"\\"));
            if (!absolute) return null;
            try { return Path.GetFullPath(dir).TrimEnd('\\'); } catch (Exception e) { if (e is ArgumentException || e is NotSupportedException || e is PathTooLongException || e is System.Security.SecurityException) return null; throw; }
        }
    }
    internal static bool TestHeadless { get { return ProfileDir != null && Environment.GetEnvironmentVariable("KELVAROQ_TEST_HEADLESS") == "1"; } }
    internal static string Roaming { get { string d = ProfileDir; return d != null ? Path.Combine(d,"Roaming") : Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData); } }
    internal static string Local { get { string d = ProfileDir; return d != null ? Path.Combine(d,"Local") : Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData); } }
    internal static void Isolate(ProcessStartInfo start) {
        if (ProfileDir == null) return;
        Directory.CreateDirectory(Roaming); Directory.CreateDirectory(Local);
        start.EnvironmentVariables["APPDATA"] = Roaming; start.EnvironmentVariables["LOCALAPPDATA"] = Local;
    }
    internal static string Shown(string path) {
        if (String.IsNullOrEmpty(path)) return path;
        foreach (var pair in new[]{ new KeyValuePair<string,string>(Local,"%LOCALAPPDATA%"), new KeyValuePair<string,string>(Roaming,"%APPDATA%"),
                                    new KeyValuePair<string,string>(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),"%USERPROFILE%") }) {
            if (String.IsNullOrEmpty(pair.Key)) continue;
            string root = pair.Key.TrimEnd('\\');
            if (Files.Names.Equals(path.TrimEnd('\\'),root)) return pair.Value;
            if (path.StartsWith(root + "\\",StringComparison.OrdinalIgnoreCase)) return pair.Value + path.Substring(root.Length);
        }
        return path;
    }
    internal sealed class Patch { public string name { get; set; } }
    internal sealed class Receipt { public string revision { get; set; } public string name { get; set; } public string patched_tree { get; set; } public Patch[] patches { get; set; }
        public string cache_digest { get; set; } }
    internal static readonly string[] EngineNames = {"kelvaroq-engine.exe"};
    internal static EngineState Engines() {
        var state = EngineState.None;
        foreach (var name in EngineNames) {
            foreach (var p in Process.GetProcessesByName(Path.GetFileNameWithoutExtension(name))) {
                using (p) { var s = StateOf(p.Id); if (s > state) state = s; }
            }
        }
        return state;
    }
    internal static List<int> EnginePids() {
        var pids = new List<int>();
        foreach (var name in EngineNames)
            foreach (var p in Process.GetProcessesByName(Path.GetFileNameWithoutExtension(name)))
                using (p) if (StateOf(p.Id) == EngineState.Live) pids.Add(p.Id);
        return pids;
    }
    internal static string LiveEngines() {
        var said = new List<string>();
        foreach (var name in EngineNames) {
            foreach (var p in Process.GetProcessesByName(Path.GetFileNameWithoutExtension(name))) {
                using (p) {
                    if (StateOf(p.Id) != EngineState.Live) continue;
                    string started;
                    try { started = p.StartTime.ToString("HH:mm:ss",System.Globalization.CultureInfo.InvariantCulture); }
                    catch (Exception e) { if (!(e is InvalidOperationException) && !(e is System.ComponentModel.Win32Exception) && !(e is NotSupportedException)) throw; started = "?"; }
                    said.Add("process " + p.Id + " started at " + started);
                }
            }
        }
        return said.Count == 0 ? "" : " (" + String.Join(", ",said) + ")";
    }
    internal static EngineState StateOf(int pid) {
        IntPtr h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE,false,pid);
        if (h == IntPtr.Zero) return System.Runtime.InteropServices.Marshal.GetLastWin32Error() == ERROR_INVALID_PARAMETER ? EngineState.None : EngineState.Live;
        try {
            bool exited = WaitForSingleObject(h,0) == WAIT_OBJECT_0;
            var info = new ExtendedBasicInformation { Size = (IntPtr)System.Runtime.InteropServices.Marshal.SizeOf(typeof(ExtendedBasicInformation)) };
            int length;
            bool known = NtQueryInformationProcess(h,0,ref info,System.Runtime.InteropServices.Marshal.SizeOf(typeof(ExtendedBasicInformation)),out length) == 0;
            return Classify(exited,known && (info.Flags & IS_PROCESS_DELETING) != 0);
        } finally { CloseHandle(h); }
    }
    internal static EngineState Classify(bool exited,bool deleting) {
        return exited ? EngineState.None : deleting ? EngineState.Ending : EngineState.Live;
    }
    const int PROCESS_QUERY_LIMITED_INFORMATION = 0x1000, SYNCHRONIZE = 0x100000, ERROR_INVALID_PARAMETER = 87;
    const uint WAIT_OBJECT_0 = 0;
    const uint IS_PROCESS_DELETING = 1 << 2;
    [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
    struct ExtendedBasicInformation {
        public IntPtr Size; public int ExitStatus; public IntPtr PebBaseAddress; public IntPtr AffinityMask; public int BasePriority;
        public IntPtr UniqueProcessId; public IntPtr InheritedFromUniqueProcessId; public uint Flags;
    }
    [System.Runtime.InteropServices.DllImport("kernel32.dll",SetLastError = true)] static extern IntPtr OpenProcess(int access,bool inherit,int pid);
    [System.Runtime.InteropServices.DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle,uint ms);
    [System.Runtime.InteropServices.DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [System.Runtime.InteropServices.DllImport("ntdll.dll")] static extern int NtQueryInformationProcess(IntPtr process,int infoClass,ref ExtendedBasicInformation info,int size,out int length);
    internal static string EngineIn(string folder) {
        foreach (string name in EngineNames) {
            string engine = Path.Combine(folder,name);
            if (File.Exists(engine)) return engine;
        }
        return Path.Combine(folder,EngineNames[0]);
    }
    internal static Receipt Build() {
        var file = Path.Combine(Base,"native","build.json");
        if (File.Exists(file)) return Files.Json.Deserialize<Receipt>(File.ReadAllText(file));
        var receipt = new Receipt();
        var engine = EngineIn(Path.Combine(Base,"native"));
        if (File.Exists(engine)) using (var bytes = File.OpenRead(engine)) receipt.patched_tree = Files.Hash(bytes);
        return receipt;
    }
    internal static bool PreloadAllowed { get { return Enabled("KELVAROQ_PIPELINE_PRECOMPILE"); } }
    internal static string Arguments(Installation game, string console) {
        return "play --console " + (console == "series-s" ? "series-s" : "series-x") + " -- \"" + game.Image + "\"";
    }
    [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool AllowSetForegroundWindow(int processId);
    internal static bool CleanEngineEnvironment;
    internal const bool EngineSwitchesForGames = true;
    internal static void HandForeground() { if (TestHeadless) return; try { AllowSetForegroundWindow(-1); } catch (Exception) {} }
    internal const string DredVariable = "KELVAROQ_D3D12_DRED";
    internal const string MipTimingVariable = "KELVAROQ_MIP_TIMING";
    internal static void SetMipTiming(ProcessStartInfo start,bool on) {
        if (on && String.IsNullOrEmpty(start.EnvironmentVariables[MipTimingVariable])) start.EnvironmentVariables[MipTimingVariable] = "1";
    }
    internal const string GpuMarkersVariable = "KELVAROQ_GPU_MARKERS";
    internal const string GpuMarkersFlushVariable = "KELVAROQ_GPU_MARKERS_FLUSH";
    internal static readonly string[] CardDiagnosticVariables = {DredVariable,GpuMarkersVariable,GpuMarkersFlushVariable,"KELVAROQ_VARIANT_PROGRAMS"};
    internal static void ApplyCardDiagnostics(ProcessStartInfo start,Preferences prefs,bool clean) {
        ApplyCardDiagnostics(start,prefs.cardDiagnostics && !clean);
    }
    internal static bool SpendCardDiagnostics(Preferences prefs) {
        if (!prefs.cardDiagnostics || CleanEngineEnvironment) return false;
        prefs.cardDiagnostics = false;
        return true;
    }
    internal static void ApplyCardDiagnostics(ProcessStartInfo start,bool asked) {
        if (!asked) return;
        foreach (string name in CardDiagnosticVariables)
            if (String.IsNullOrEmpty(start.EnvironmentVariables[name])) start.EnvironmentVariables[name] = "1";
    }
    internal static void ApplyMarkersAfterLoss(ProcessStartInfo start,bool lost) {
        if (!lost || CleanEngineEnvironment) return;
        if (String.IsNullOrEmpty(start.EnvironmentVariables[GpuMarkersVariable])) start.EnvironmentVariables[GpuMarkersVariable] = "1";
    }
    internal static ProcessStartInfo Command(Installation game, Preferences p, Locale locale, bool dark, Hardware hardware, string console = null) {
        string cli = Path.Combine(Base,"kelvaroq-cli.exe");
        if (!File.Exists(cli) && Files.Names.Equals(Path.GetFileName(Environment.GetEnvironmentVariable("KELVAROQ_LAUNCHER_EXE")),"kelvaroq-launcher.exe"))
            cli = Path.Combine(Base,"kelvaroq.exe");
        if (!File.Exists(cli) || !File.Exists(EngineIn(Engine.Folder))) throw new Problem("engineMissing");
        Engine.Check(Engine.Folder);
        var start = new ProcessStartInfo(cli,Arguments(game,console)) {
            UseShellExecute = false, CreateNoWindow = true, RedirectStandardError = true, RedirectStandardOutput = true,
            StandardOutputEncoding = new System.Text.UTF8Encoding(false), StandardErrorEncoding = new System.Text.UTF8Encoding(false), WorkingDirectory = Base };
        if (CleanEngineEnvironment) AgentPolicy.CleanStart(start);
        Configure(start,game,p,locale,dark,hardware,console);
        CardDiagnosticsThenSwitches(start,p,Engine.Folder);
        start.EnvironmentVariables["KELVAROQ_LAUNCHER_JOURNAL"] = "1";
        SetMipTiming(start,p.mipTiming && !CleanEngineEnvironment);
        return start;
    }
    internal static void CardDiagnosticsThenSwitches(ProcessStartInfo start,Preferences p,string engineFolder) {
        ApplyCardDiagnostics(start,p,CleanEngineEnvironment);
        if (EngineSwitchesForGames) EngineSwitches.ForGame(start,engineFolder);
    }
    internal static void Configure(ProcessStartInfo start,Installation game,Preferences p,Locale locale,bool dark,Hardware hardware = null,string console = null) {
        ProfileRule.Apply(start,hardware,p);
        if (!AslrPolicy.Force) start.EnvironmentVariables[AslrPolicy.Switch] = "0";
        GpuPreference.Configure(start,hardware);
        Isolate(start);
        start.EnvironmentVariables["KELVAROQ_LOG_DIR"] = LogFiles.Folder;
        start.EnvironmentVariables["KELVAROQ_DESKTOP_LOG"] = "1";
        start.EnvironmentVariables["KELVAROQ_LAUNCHER_UI"] = "1";
        start.EnvironmentVariables["KELVAROQ_LAUNCHER"] = "1";
        start.EnvironmentVariables["KELVAROQ_RELEASE"] = Version;
        UpdateStore.Current.ConfigureNotice(start);
        start.EnvironmentVariables["KELVAROQ_GAME_DIR"] = game.Root;
        start.EnvironmentVariables["KELVAROQ_CACHE_DIR"] = Engine.CacheFor(p.ActiveCache,console);
        start.EnvironmentVariables["KELVAROQ_DATA_DIR"] = p.ActiveData;
        start.EnvironmentVariables["KELVAROQ_PIPELINE_SHARE"] = "0";
        if (String.IsNullOrEmpty(start.EnvironmentVariables["KELVAROQ_ALLOCATOR"])) start.EnvironmentVariables["KELVAROQ_ALLOCATOR"] = "system";
        start.EnvironmentVariables["KELVAROQ_AUTO_SEND"] = "0";
        start.EnvironmentVariables["KELVAROQ_LANGUAGE"] = locale.Code;
        start.EnvironmentVariables["KELVAROQ_LAUNCHER_DARK"] = dark ? "1" : "0";
        start.EnvironmentVariables["KELVAROQ_PIPELINE_PRECOMPILE"] = p.preload && PreloadAllowed ? "1" : "0";
        if (!p.sessionLog) start.EnvironmentVariables["KELVAROQ_LAUNCHER_SESSION_LOG"] = "0";
        string mods = Mods.List(p.mods);
        if (mods == null) start.EnvironmentVariables.Remove(Mods.Variable); else start.EnvironmentVariables[Mods.Variable] = mods;
        if (p.scriptHooks != null && p.scriptHooks.Count > 0) start.EnvironmentVariables["KELVAROQ_LOAD_DLLS"] = String.Join(";",p.scriptHooks);
        else start.EnvironmentVariables.Remove("KELVAROQ_LOAD_DLLS");
        foreach (var budget in new[]{new KeyValuePair<string,int>("KELVAROQ_STREAM_BUDGET_MB",Tuning.Floored(p.streamBudget,console)),new KeyValuePair<string,int>("KELVAROQ_CARD_BUDGET_MB",p.cardBudget)}) {
            if (budget.Value > 0) start.EnvironmentVariables[budget.Key] = budget.Value.ToString(CultureInfo.InvariantCulture);
            else start.EnvironmentVariables.Remove(budget.Key);
        }
    }
}
internal static class Engine {
    internal static string Folder { get { return Path.Combine(Product.Base,"native"); } }
    internal static void Check(string folder) {
        string shaders = Path.Combine(folder,"shader-replace"), agility = Path.Combine(folder,"D3D12");
        bool any;
        try { any = Directory.Exists(shaders) && Directory.EnumerateFiles(shaders,"*.dxil").Any(); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; any = false; }
        if (!any) throw new Problem("engineShadersMissing",shaders);
        if (!File.Exists(Path.Combine(agility,"D3D12Core.dll"))) throw new Problem("engineAgilityMissing",agility);
    }
    internal static bool HasDlss(string folder) { return File.Exists(Path.Combine(folder,"streamline","nvngx_dlss.dll")); }
    internal static bool HasFsr(string folder) { return Directory.Exists(Path.Combine(folder,"fsr")); }
    internal static bool HasXess(string folder) { return Directory.Exists(Path.Combine(folder,"xess")); }
    internal static string CacheFor(string cache,string console) {
        return Path.Combine(cache,console == "series-s" ? "series-s" : "series-x");
    }
    internal static bool Recorded(string cache,string console) {
        try {
            string dir = Path.Combine(CacheFor(cache,console),"pipelines");
            return Directory.Exists(dir) && Directory.EnumerateFiles(dir,PipelinesFile,SearchOption.AllDirectories).Any(HasRecords);
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException) return false;
            throw;
        }
    }
    internal const string PipelinesFile = "created-pipelines.bin";
    static readonly byte[] PipelinesTag = System.Text.Encoding.ASCII.GetBytes("VICPSOS1");
    internal static bool HasRecords(string file) { return Tagged(file,true); }
    internal static bool Tagged(string file,bool records) {
        try {
            using (var s = new FileStream(file,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) {
                if (s.Length < PipelinesTag.Length + (records ? 1 : 0)) return false;
                var head = new byte[PipelinesTag.Length];
                return s.Read(head,0,head.Length) == head.Length && head.SequenceEqual(PipelinesTag);
            }
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException) return false;
            throw;
        }
    }
    internal static bool CacheUsed(string cache,string console) {
        try {
            string dir = Path.Combine(CacheFor(cache,console),"pipelines");
            return Directory.Exists(dir) && Directory.EnumerateFiles(dir,"*",SearchOption.AllDirectories).Any();
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException) return false;
            throw;
        }
    }
}
internal static class Session {
    internal static int Run(Preferences prefs,string history,string build,bool snapshots,Func<int> play) {
        if (snapshots) Snapshot(prefs,history,build,"beforeLaunch");
        int status = play();
        if ((status == 0 || status == SessionEnd.RestartCode) && snapshots) Snapshot(prefs,history,build,"afterExit");
        return status;
    }
    static void Snapshot(Preferences prefs,string history,string build,string reason) {
        Archives.Write(prefs.ActiveData,history,build,reason,null);
        Archives.Prune(history,prefs);
    }
}
internal static class App {
    [STAThread] internal static int Main(string[] args) {
#if KELVAROQ_PC_BIND
        if (args.Length == 2 && args[0] == "--verify-setup")
            return TesterBuild.VerifyStage(args[1]) ? 0 : 1;
#endif
        bool plainStart = args.Length == 0;
        if (args.Length >= 2 && args[0] == "--stand-in-engine") return Checks.StandInEngine(args);
        if (args.Length == 1 && args[0] == "--rebar-probe") { try { return RebarProbe.Run(); } catch (Exception) { return 1; } }
        Cli.Request cliRun = null;
        string[] cliArgs = null;
        if (args.Length > 0 && args[0] == "--cli") {
            Cli.AttachParent();
            Cli.Utf8Console();
            string usage;
            cliRun = Cli.Parse(args.Skip(1).ToArray(),out usage);
            Cli.AsJson = cliRun != null && cliRun.Json;
            if (cliRun != null && cliRun.Command == "send") return Cli.Sending();
            if (cliRun == null) { Cli.Error(usage); Cli.Out(Cli.HelpLine()); return Cli.Usage; }
            if (cliRun.Command == "help" || cliRun.Help) { Cli.Out(Cli.Help(cliRun.Lang ?? CliLanguage())); return Cli.Ok; }
            string cliHome;
            try { string unwritable; cliHome = Home(RoamingHome,out unwritable); }
            catch (Problem p) { return CliFailure(cliRun,p); }
            int gate;
            try { gate = CliGate.Pass(cliRun,cliHome,args.Skip(1).ToArray()); }
            catch (Exception ex) { if (!(ex is Problem || Diagnostics.Unavailable(ex))) throw; return CliFailure(cliRun,ex,false); }
            if (gate != Cli.Ok) return gate;
            var route = CliGate.RouteOf(cliRun);
            if (route == CliGate.Route.Info || route == CliGate.Route.Profile || route == CliGate.Route.Stop) return CliRead(cliRun,cliHome,route);
            cliArgs = args.Skip(1).ToArray();
            args = new string[0];
        }
        if (Product.TestHeadless) System.Windows.Media.RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
        var locale = new Locale("en");
        bool demo = args.Length > 0 && args[0] == "--ui-demo";
        bool test = args.Length == 2 && args[0] == "--self-test";
        bool dump = args.Length > 0 && args[0] == "--dump-logs" && Diagnostics.Enabled;
        string steamPlay = args.Length == 2 && args[0] == "--play" ? args[1] : null;
        int launcher;
        if (args.Length > 0 && args[0] == "--apply-update") {
            if (args.Length != 4 || !Int32.TryParse(args[2],out launcher)) return 2;
            try { return Updater.Helper(args[1],launcher,args[3]); }
            catch (Exception ex) {
                try { locale = new Locale(GraphicsSettings.LanguageIn(Path.Combine(Product.Roaming,"Kelvaroq")) ?? "en"); } catch (Exception) {}
                MessageBox.Show(locale.T("updateHelperFailed") + Environment.NewLine + ex.Message,"Kelvaroq",MessageBoxButton.OK,MessageBoxImage.Error);
                return 1;
            }
        }
        if (args.Length > 0 && args[0] == "--switch-version") {
            if (args.Length != 4 || !Int32.TryParse(args[2],out launcher)) return 2;
            try { return VersionSwitch.Helper(args[1],launcher,args[3]); }
            catch (Exception ex) {
                try { locale = new Locale(GraphicsSettings.LanguageIn(Path.Combine(Product.Roaming,"Kelvaroq")) ?? "en"); } catch (Exception) {}
                MessageBox.Show(locale.T("rollbackHelperFailed") + Environment.NewLine + ex.Message,"Kelvaroq",MessageBoxButton.OK,MessageBoxImage.Error);
                return 1;
            }
        }
        int reopenFrom, reopenCount;
        if (args.Length == 4 && args[0] == "--reopen" && Int32.TryParse(args[2],out reopenFrom) && Int32.TryParse(args[3],out reopenCount)) {
            try { using (var old = Process.GetProcessById(reopenFrom)) old.WaitForExit(20000); } catch (Exception) {}
            Shell.ReopenedCount = reopenCount; Shell.ReopenPage = args[1];
            if (reopenCount >= 2) System.Windows.Media.RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
            args = new string[0];
        }
        int agentFrom;
        if (args.Length == 3 && args[0] == "--after-agent" && Int32.TryParse(args[2],out agentFrom)) {
            try { using (var old = Process.GetProcessById(agentFrom)) old.WaitForExit(60000); } catch (Exception) {}
            Shell.ReopenPage = args[1]; Shell.ReopenQuiet = true;
            args = new string[0];
        }
        string home = demo || test ? Files.Unique(Path.GetTempPath()) : RoamingHome;
        string wanted = home, refused = null;
        try {
            if (!demo && !test) try { locale = new Locale(GraphicsSettings.LanguageIn(home) ?? "en"); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
            if (!demo && !test && !dump) home = Home(home,out refused);
            if (dump) {
                var settings = Preferences.LoadForReport(home);
                locale = new Locale(settings.language);
                if (args.Length > 2) throw new Problem("diagnosticUsage");
                var path = Diagnostics.Export(home,settings,args.Length == 2 ? args[1] : Diagnostics.Desktop,locale,Shell.SystemDark());
                Diagnostics.Reveal(path,locale,true);
                return 0;
            }
            Directory.CreateDirectory(home);
            if (test) {
                StoreClean.Automatic = false;
                Shell.JoinCheckWrites(() => Checks.Run(args[1],home)); return 0; }
            if (cliRun != null && cliRun.Command == "bench" && cliRun.DryRun) return CliSend.DryRun(cliRun,home,cliArgs);
            bool isolatedProcess = demo || Product.TestHeadless;
            string lockHome = home;
            FileStream session = isolatedProcess ? Lock(home) : StartLock(LockFolders,out lockHome);
            Func<FileStream> takeLock = () => isolatedProcess ? Lock(lockHome) : Lock(lockHome,LockFolders);
            if (session == null && steamPlay != null) {
                var holder = AgentStore.Holder(home);
                int wait = holder != null && (string)holder.Get("kind") == "cli" ? 180 : 40;
                try { File.WriteAllText(Path.Combine(home,Product.SteamRequest),steamPlay); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                for (int i = 0; i < wait && session == null; i++) { System.Threading.Thread.Sleep(500); session = takeLock(); }
                try { File.Delete(Path.Combine(home,Product.SteamRequest)); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
            }
            if (session == null && cliRun != null && cliRun.Agent && AgentGate.Job != null) {
                int yielded;
                session = AgentGate.Yield(home,takeLock,out yielded);
                if (session == null) { AgentStore.Audit(home,"agent","yield",AgentGate.Job,null,yielded,0,AgentGate.Job); return yielded; }
            }
            if (session == null && cliRun != null) {
                Cli.Error("busy: the launcher's window is open; close it first (never two engines on the card)","window_busy");
                return Cli.Busy;
            }
            if (session == null && steamPlay == null && !demo && AgentStore.CurrentJob(home) != null) {
                try { File.WriteAllText(Path.Combine(home,AgentStore.OpenRequest),"open"); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                return 0;
            }
            if (session == null) { if (BringBack()) return 0; throw new Problem("alreadyOpen"); }
            using (session) {
                bool primaryLauncher = Shell.PrimaryLauncher;
                string setAside = null;
                Preferences prefs;
                if (demo) prefs = new Preferences { data = Path.Combine(home,"sample-data"), cache = Path.Combine(home,"sample-cache") };
                else {
                    bool help = FolderConflict.Enabled;
                    bool canAsk = FolderConflict.Interactive(plainStart,Product.TestHeadless,Environment.UserInteractive)
                        && !File.Exists(Shell.StartMinimizedPath);
                    bool interactive = help && canAsk;
                    string start = "Launcher started " + Product.Version + " " + FolderConflict.Variable + "=" + (help ? "1" : "0")
                        + " " + AgentPolicy.StaSetting + " " + SegmentTrack.Switch + "=" + (SegmentTrack.Enabled ? "1" : "0")
                        + " " + Shell.HistoryFooterSwitch + "=" + (Shell.HistoryFooterEnabled ? "1" : "0")
                        + " " + CliChangelog.Variable + "=" + (CliChangelog.Enabled ? "1" : "0")
                        + " " + Shell.PrimaryLauncherSwitch + "=" + (primaryLauncher ? "1" : "0")
                        + " " + BenchPrepDetail.Variable + "=" + (BenchPrepDetail.Enabled ? "1" : "0")
                        + " " + Shell.ModsEmptyRefreshSwitch + "=" + (Shell.ModsEmptyRefreshEnabled ? "1" : "0")
                        + " " + OverlayKey.SimpleCloseSwitch + "=" + (OverlayKey.SimpleCloseEnabled ? "1" : "0")
                        + " " + GameMenu.BandSwitch + "=" + (GameMenu.BandEnabled ? "1" : "0")
                        + " KELVAROQ_CHOSEN_SIZE=" + (OutputShapes.ChosenSize ? "1" : "0");
                    if (!interactive && Diagnostics.Enabled) Diagnostics.LauncherLog(home,start);
                    prefs = FolderConflict.Load(home,interactive,refused != null || Product.ProfileDir != null,
                        issue => {
                            if (issue.Language != null) locale = new Locale(issue.Language);
                            return Shell.ShowFolderConflict(issue,locale);
                        },path => Shell.ConfirmCacheFolder(path,locale),out setAside,
                        canAsk ? new Func<FolderIssue,string,bool>(Shell.ConfirmLocalFolder) : null);
                    if (prefs == null) return 1;
                    if (interactive && Diagnostics.Enabled) Diagnostics.LauncherLog(home,start);
                }
                if (!demo) {
                    if (FolderPath.Enabled) PlayerProfiles.Recover(prefs,home);
                    if (GraphicsSettings.ImportFallback(home,prefs.ActiveData) && Diagnostics.Enabled)
                        Diagnostics.LauncherLog(home,"Took in the engine's settings from " + Path.Combine(prefs.ActiveData,GraphicsSettings.FileName) + " (newer than the shared file)");
                    if (OverlayKey.ImportFallback(home,prefs.ActiveData) && Diagnostics.Enabled)
                        Diagnostics.LauncherLog(home,"Took in the engine's panel settings from " + Path.Combine(prefs.ActiveData,OverlayKey.FileName) + " (newer than the shared file)");
                }
                if (setAside != null && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Unreadable settings set aside as " + Path.GetFileName(setAside));
                locale = new Locale(prefs.language);
                if (!demo && !FolderPath.Enabled) Archives.Recover(prefs.ActiveData,PlayerProfiles.HistoryOf(prefs,home));
                if (!demo) try { Updater.RecoverIfInterrupted(UpdateStore.Current,cliRun == null ? Product.Version : null); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                if (!demo) try { VersionSwitch.Recover(UpdateStore.Current,cliRun == null ? Product.Version : null); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                string graphicsAside = null;
                if (!demo) try { graphicsAside = GraphicsSettings.SetAsideIfCorrupt(home,prefs.language); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                if (!demo) LogFiles.Prune(home);
                Shell.CliRun = cliRun;
                var window = new Shell(home,prefs,demo);
                if (cliRun != null) window.Loaded += delegate { window.RunCli(); };
                if (setAside != null) window.Loaded += delegate { window.SettingsSetAside(setAside); };
                if (graphicsAside != null) window.Loaded += delegate { window.GraphicsSetAside(graphicsAside); };
                if (refused != null) window.Loaded += delegate { window.HomeFallback(wanted,refused); };
                if (FolderPath.Enabled && !demo && cliRun == null && prefs.ProfileIssue != null)
                    window.Loaded += delegate { window.FolderWarnings(); };
                if (demo && args.Length == 3 && args[1] == "--capture") { window.Capture(args[2]); return 0; }
                if (steamPlay != null && !demo) { window.Loaded += delegate { window.PlayFromSteam(steamPlay); }; args = new string[0]; }
                var selections = args.Where(a => a != "--ui-demo").ToArray();
                if (selections.Length > 1) throw new Problem("selectExe");
                if (selections.Length == 1 && !demo) window.Loaded += delegate { window.OpenArgument(selections[0]); };
                if (Shell.ReopenPage != null && !demo) window.Loaded += delegate { window.ReopenOn(Shell.ReopenPage); };
                window.PrepareOpening(cliRun != null || Product.TestHeadless,primaryLauncher && !demo,LauncherMonitor.Read);
                var app = new Application();
                var failures = new List<DateTime>();
                var renderLosses = new List<DateTime>();
                string logHome = home;
                app.DispatcherUnhandledException += (s,e) => {
                    if (cliRun != null) { Cli.Error(e.Exception.GetType().Name + ": " + e.Exception.Message); LogFiles.LauncherCrash(e.Exception,"cli"); e.Handled = true; window.CliEnd(Cli.Failed); return; }
                    e.Handled = WindowFailure(e.Exception,failures,renderLosses,ex => OfferCrash(ex,"window",locale),
                        line => { if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(logHome,line); },DateTime.UtcNow,
                        delegate { RedrawBySoftware(app); },window.DrawingLost,window.ShowPageError);
                };
                AppDomain.CurrentDomain.UnhandledException += (s,e) => { var ex = e.ExceptionObject as Exception; if (ex != null) OfferCrash(ex,"worker",locale); };
                System.Threading.Tasks.TaskScheduler.UnobservedTaskException += (s,e) => { LogFiles.LauncherCrash(e.Exception,"task"); e.SetObserved(); };
                app.Run(window);
                if (!demo) System.Threading.Tasks.Task.Run(() => window.FinishSettings()).GetAwaiter().GetResult();
                return window.ExitStatus;
            }
        } catch (Exception ex) {
            if (cliRun != null) { Cli.Error(ex is Problem ? locale.Error(ex) : ex.GetType().Name + ": " + ex.Message); return Cli.Failed; }
            if (test || (demo && args.Length > 1)) Console.Error.WriteLine(ex);
            else if (dump && Console.IsErrorRedirected && Console.OpenStandardError() != Stream.Null) Console.Error.WriteLine(locale.Error(ex));
            else if (ex is Problem) MessageBox.Show(locale.Error(ex),"Kelvaroq",MessageBoxButton.OK,MessageBoxImage.Error);
            else OfferCrash(ex,"start",locale);
            return 1;
        } finally { if (demo || test) Files.RemoveTree(home); }
    }
    static int CliFailure(Cli.Request r,Exception ex,bool translate = true) {
        if (r.Command == "changelog") return Cli.Fail(Cli.Failed,null,"release notes unavailable");
        Cli.Error(translate && ex is Problem ? new Locale("en").Error(ex) : ex.GetType().Name + ": " + ex.Message);
        return Cli.Failed;
    }
    internal static int CliRead(Cli.Request r,string home,CliGate.Route route) {
        var started = DateTime.UtcNow;
        int code;
        try {
            code = route == CliGate.Route.Info ? CliInfo.Run(r,home) : CliInfo.Change(r,home);
        } catch (Exception ex) { code = CliFailure(r,ex); }
        if (r.Agent && CliGate.Of(r) != CliGate.Access.Public) AgentStore.Audit(home,"agent",r.Command + (r.Sub != null ? " " + r.Sub : ""),AgentStore.ArgsOf(r),null,code,(DateTime.UtcNow - started).TotalSeconds);
        return code;
    }
    static string CliLanguage() {
        try { return GraphicsSettings.LanguageIn(Path.Combine(Product.Roaming,"Kelvaroq")) == "fr" ? "fr" : "en"; }
        catch (Exception e) { if (Diagnostics.Unavailable(e)) return "en"; throw; }
    }
    internal const int RenderThreadFailure = unchecked((int)0x88980406), OutOfVideoMemory = unchecked((int)0x8876017C);
    internal static bool RenderLost(Exception ex) {
        for (var e = ex; e != null; e = e.InnerException) {
            if (e.HResult == RenderThreadFailure || e.HResult == OutOfVideoMemory || (e.Message != null && e.Message.IndexOf("UCEERR_RENDERTHREADFAILURE",StringComparison.Ordinal) >= 0)) return true;
            if (PartitionDied(SiteOf(e),e.StackTrace)) return true;
            var all = e as AggregateException;
            if (all != null && all.InnerExceptions.Any(RenderLost)) return true;
        }
        return false;
    }
    internal static bool PartitionDied(string site,string trace) {
        return site == "NotifyPartitionIsZombie" || (trace != null && trace.IndexOf("MediaContext.NotifyPartitionIsZombie",StringComparison.Ordinal) >= 0);
    }
    static string SiteOf(Exception e) {
        try { var site = e.TargetSite; return site == null ? null : site.Name; } catch (Exception) { return null; }
    }
    internal static string LossCause(Exception ex) {
        for (var e = ex; e != null; e = e.InnerException) {
            if (e.HResult == OutOfVideoMemory) return "out of video memory, 0x8876017C";
            if (e is OutOfMemoryException) return "out of memory: " + e.Message;
        }
        return "UCEERR_RENDERTHREADFAILURE, 0x88980406, the card's driver was reset";
    }
    internal static bool WindowFailure(Exception ex,List<DateTime> failures,List<DateTime> renderLosses,Action<Exception> offer,Action<string> log,DateTime now,Action redraw = null,
            Action lost = null,Func<Exception,bool> inPage = null) {
        if (RenderLost(ex)) {
            renderLosses.Add(now); renderLosses.RemoveAll(t => now - t > TimeSpan.FromSeconds(10));
            if (renderLosses.Count < 5) {
                bool first = System.Windows.Media.RenderOptions.ProcessRenderMode != System.Windows.Interop.RenderMode.SoftwareOnly;
                System.Windows.Media.RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
                if (log != null) log(first ? "Window drawing lost (" + LossCause(ex) + "): drawn by the processor" + (lost != null ? ", the launcher reopens itself" : " until the launcher closes")
                    : "Window drawing lost again (" + LossCause(ex) + "): already drawn by the processor");
                if (redraw != null) try { redraw(); } catch (Exception e) { if (log != null) log("Redraw after the lost drawing failed: " + e.GetType().Name + ": " + e.Message); }
                if (lost != null) try { lost(); } catch (Exception e) { if (log != null) log("Reopening after the lost drawing failed: " + e.GetType().Name + ": " + e.Message); }
                return true;
            }
        }
        failures.Add(now); failures.RemoveAll(t => now - t > TimeSpan.FromSeconds(10));
        if (failures.Count < 3 && inPage != null) {
            bool shown = false;
            try { shown = inPage(ex); } catch (Exception e) { if (log != null) log("The page's error could not be shown either: " + e.GetType().Name + ": " + e.Message); }
            if (shown) return true;
        }
        offer(ex);
        return failures.Count < 3;
    }
    static void RedrawBySoftware(Application app) {
        foreach (Window w in app.Windows) {
            var source = PresentationSource.FromVisual(w) as System.Windows.Interop.HwndSource;
            if (source != null && source.CompositionTarget != null) source.CompositionTarget.RenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
            w.InvalidateVisual();
        }
    }
    static void OfferCrash(Exception ex,string where,Locale locale) {
        string path = LogFiles.LauncherCrash(ex,where);
        try {
            string message = locale.T("launcherCrashed") + "\n\n" + (path != null ? locale.T("launcherCrashReport",Product.Shown(path)) : locale.Error(ex));
            var answer = MessageBox.Show(message,"Kelvaroq",path != null ? MessageBoxButton.YesNo : MessageBoxButton.OK,MessageBoxImage.Error);
            if (answer == MessageBoxResult.Yes && path != null) Process.Start(new ProcessStartInfo(path) { UseShellExecute = true });
        } catch (Exception) {}
    }
    internal static readonly string ConsentHome = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData,Environment.SpecialFolderOption.DoNotVerify),"Kelvaroq");
    internal static readonly string RoamingHome = Product.ProfileDir == null ? ConsentHome : Path.Combine(Product.Roaming,"Kelvaroq");
    static string ProbeHome(string folder) {
        if (FolderPath.Enabled) {
            try {
                string profile = Files.Names.Equals(Path.GetFileName(folder),"Kelvaroq") ? Path.GetDirectoryName(folder) : null;
                folder = FolderPath.Root(folder,profile);
                Files.NoLinks(Path.Combine(folder,"session.lock"),true);
            } catch (Exception e) {
                if (!FolderPath.Expected(e)) throw;
                var issue = FolderIssue.Describe(e,"settings",folder).Folder;
                throw new Problem("homeUnwritable",folder,issue.Reason) { Folder = issue };
            }
        }
        Files.Probe(folder,"homeUnwritable");
        return folder;
    }
    internal static string Home(string wanted,out string refused) {
        refused = null;
        if (Path.IsPathRooted(wanted)) {
            try { return ProbeHome(wanted); }
            catch (Problem p) { refused = (string)p.Args[1]; }
        } else refused = "%APPDATA%";
        string local = Product.Local;
        foreach (var other in new[]{ String.IsNullOrEmpty(local) ? null : Path.Combine(local,"Kelvaroq","settings"), Path.Combine(Path.GetTempPath(),"Kelvaroq") }) {
            if (other == null) continue;
            try { return ProbeHome(other); } catch (Problem) {}
        }
        throw HomeFailure(wanted,refused);
    }
    static Problem HomeFailure(string folder,string reason) {
        var failure = new Problem("homeUnwritable",folder,reason);
        if (FolderPath.Enabled && reason != null && reason.StartsWith("folder",StringComparison.Ordinal) &&
            reason.All(Char.IsLetter)) failure.Folder = new FolderIssue("settings",folder,reason);
        return failure;
    }
    internal static string[] LockFolders {
        get {
            return new[]{ ConsentHome,
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData,Environment.SpecialFolderOption.DoNotVerify),"Kelvaroq","settings"),
                Path.Combine(Path.GetTempPath(),"Kelvaroq") };
        }
    }
    internal static string LockHome(string[] folders) {
        string reason = null;
        foreach (string folder in folders) {
            if (!Path.IsPathRooted(folder)) { if (reason == null) reason = "%APPDATA%"; continue; }
            try { return ProbeHome(folder); }
            catch (Problem p) { if (reason == null) reason = (string)p.Args[1]; }
        }
        throw HomeFailure(folders[0],reason);
    }
    internal static FileStream StartLock(string[] folders,out string folder) {
        folder = LockHome(folders);
        return Lock(folder,folders);
    }
    static FileStream Lock(string home) {
        try { return new FileStream(Path.Combine(home,"session.lock"),FileMode.OpenOrCreate,FileAccess.ReadWrite,FileShare.None); }
        catch (IOException) { return null; }
    }
    internal static FileStream Lock(string folder,string[] folders) {
        var session = Lock(folder);
        if (session != null && folders.Any(other => !Files.Names.Equals(other,folder) &&
            !(FolderPath.Enabled && Files.Names.Equals(Confined.FinalFolder(other),folder)) && ProfileFile.Held(other))) { session.Dispose(); return null; }
        return session;
    }
    [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
    [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool ShowWindow(IntPtr hwnd,int command);
    [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
    static bool BringBack() {
        if (Product.TestHeadless) return false;
        try {
            var self = Process.GetCurrentProcess();
            foreach (var other in Process.GetProcessesByName(self.ProcessName)) {
                if (other.Id == self.Id || other.MainWindowHandle == IntPtr.Zero) continue;
                if (IsIconic(other.MainWindowHandle)) ShowWindow(other.MainWindowHandle,9);
                return SetForegroundWindow(other.MainWindowHandle);
            }
        } catch (Exception) {}
        return false;
    }
}
}
