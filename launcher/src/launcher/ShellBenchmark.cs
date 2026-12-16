// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    sealed class BenchRun {
        internal string Folder;
        internal bool Stopped, Nudging, Pure, Warm;
        internal DateTime NextNudge, NextEnter, Started, EventAt, FramesAt;
        internal DispatcherTimer Watch;
        internal int Zone, Pass, Events = -1;
        internal string Phase;
        internal List<BenchPass> Plan;
        internal BenchRoute Route = Benchmark.Builtin;
        internal int Rounds = 1;
        internal BenchProbe Probe;
        internal long FramesBytes = -1;
        internal DateTime? FinishedAt;
        internal Benchmark.Ending Ending;
        internal Benchmark.Timing Timing;
        internal long StartNs;
        internal DateTime? GateAt;
        internal bool CameraTold;
        internal string WaitingFor;
        internal bool ScreensHeld, ScreensTold;
        internal DateTime? TitleAt;
        internal JournalSession Journal;
        internal bool HookSeen;
        internal string HookFailure, HookDetail;
        internal ConfigsRun Configs;
        internal int Config;
        internal string Graphics, Overlay;
        internal string Standard, Console;
        internal GpuClocks Clocks;
    }
    BenchRun bench;
    Process sessionChild;
    Process quitAsked;
    TextBlock benchNote;
    string runNoteDraft;
    bool BenchWarm { get { return prefs.benchWarm == "on"; } }
    int BenchRunCount { get { return Benchmark.RunChoices.Where(n => n <= Math.Max(1,prefs.benchRuns)).Max(); } }

    void StartBenchmark(GameEntry g) {
        if (!demo && (working || !Benchmark.Available || !Benchmark.Supports(g))) return;
        if (PrepIncomplete(g,warmGame,AllowEssential)) { ShowBenchPrepGate(g); return; }
        ShowBenchStart(g);
    }
    internal static bool PrepHoldsBench(GameEntry g) { return g.shaders == "needed" || g.shaders == "never"; }
    void RunBenchmark(GameEntry g,int zone = 0,BenchRoute selectedRoute = null) {
        if (demo) { if (BenchRunCount > 1) ShowBenchSeries(g,null,DemoSeries()); else ShowBenchResults(g,null,DemoResult()); return; }
        if (!Benchmark.FirstScreensPassed(BenchSource(),prefs.ActiveData,Benchmark.BundledSave)) { Toast(T("benchTitle"),T("benchFirstLaunch"),"info"); return; }
        string standard = BenchStandard.Valid(prefs.benchStandard) ? prefs.benchStandard : null;
        string folder = null, graphics = null;
        if (standard != null) {
            folder = Path.Combine(Benchmark.Runs(home),MeasuredSession.FolderName());
            var hw = CurrentHardware() ?? Hardware.Cached(home);
            try { graphics = BenchStandard.WriteGraphics(GraphicsSettings.PathIn(TitleHome(g)),folder,standard,hw != null ? hw.Preferred : null,Engine.HasFsr(Engine.Folder)); }
            catch (Exception e) {
                if (!(e is Problem || Diagnostics.Unavailable(e))) throw;
                Toast(T("benchFailedTitle"),locale.Error(e),"error");
                return;
            }
        }
        var run = PrepareBench(g,prefs.benchPure,BenchWarm,BenchRunCount,folder,null,graphics,0,0,standard,zone,selectedRoute);
        if (run == null) return;
        KeepRunNote(run.Folder,runNoteDraft);
        if (standard != null) {
            run.Standard = standard; run.Console = BenchStandard.Console;
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark: standard " + standard + ", its own settings for this run, the player's untouched");
        }
        Launch(g,true,run);
    }
    string BenchSource() { return Benchmark.Source(prefs.benchSave,Benchmark.BundledSave,Benchmark.SaveFolder(home),prefs.ActiveData); }
    string BenchSourceKind() {
        string source = BenchSource();
        return source == Benchmark.BundledSave ? "bundled" : source == prefs.ActiveData ? "own" : "imported";
    }
    string benchRoutePick;
    List<BenchRoute> OfferedRoutes() {
        if (!demo) return Benchmark.Offered();
        return Benchmark.RoutePicker ? new List<BenchRoute> { DemoRoute,Benchmark.Builtin,Benchmark.Weather } : new List<BenchRoute> { DemoRoute };
    }
    string RouteLabel(BenchRoute route,int index) {
        return route.Variant ? T("benchRouteWeather") : route.Builtin ? T("benchRouteActor") : route.Camera ? T("benchRouteCamera") : T("benchRouteNumbered",index + 1);
    }
    void ShowBenchStart(GameEntry g,int zone = 0) {
        var offered = OfferedRoutes();
        var route = offered.FirstOrDefault(r => r.Name == benchRoutePick) ?? offered[0];
        if (zone > route.Zones.Length) zone = 0;
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { Width = 620, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var face = DialogFace(card,new Thickness(28,24,28,22));
        var stack = new StackPanel();
        Action close = delegate { overlay.Children.Remove(shade); };
        Action finish = delegate { benchRoutePick = null; close(); };
        stack.Children.Add(Heading(T("benchTitle"),21,P("Ink")));
        var by = Text(BenchBy(route),12.5,P("Muted")); by.Margin = new Thickness(0,4,0,16); stack.Children.Add(by);
        bool bundled = demo || Benchmark.HasGameSave(Benchmark.BundledSave);
        bool imported = !demo && Benchmark.HasGameSave(Benchmark.SaveFolder(home));
        string source = demo ? "bundled" : BenchSourceKind();
        bool ready = demo || Benchmark.HasGameSave(BenchSource());
        bool firstScreens = demo || !ready || Benchmark.FirstScreensPassed(BenchSource(),prefs.ActiveData,Benchmark.BundledSave);
        var kinds = new List<string>(); if (bundled) kinds.Add("bundled"); kinds.Add("own"); if (imported) kinds.Add("imported");
        var head = new DockPanel();
        var choice = Segmented(T("benchSaveHead"),kinds.Select(k => T("benchSaveChoice_" + k)).ToArray(),Math.Max(0,kinds.IndexOf(source)),
            i => { prefs.benchSave = kinds[i]; if (!demo) Persist(); close(); ShowBenchStart(g,zone); });
        DockPanel.SetDock(choice,Dock.Right); head.Children.Add(choice);
        var title = Text(T("benchSaveHead"),13.5,P("Ink"),600); title.VerticalAlignment = VerticalAlignment.Center; head.Children.Add(title);
        stack.Children.Add(head);
        string said = !ready ? T("benchNeedsSave") : source == "bundled" ? T("benchSaveBundled") : source == "own" ? T("benchSaveOwn") : T("benchSaveImported");
        if (!firstScreens) said = T("benchFirstLaunch");
        var saved = Text(said,13,P(ready && firstScreens ? "Muted" : "Danger"));
        saved.Margin = new Thickness(0,8,0,6); stack.Children.Add(saved);
        var saveActions = new WrapPanel { Margin = new Thickness(0,2,0,16) };
        if (!ready && !bundled) {
            var repair = Btn(T("repair"),delegate { close(); RepairEngine(); },"Primary",GlyphOf(0xE90F));
            repair.Margin = new Thickness(0,0,8,0); saveActions.Children.Add(repair);
        }
        var import = Btn(T(imported ? "benchImportReplace" : "benchImport"),delegate { close(); ImportBenchSave(g,zone); },"Button",GlyphOf(0xE8B5));
        import.Margin = new Thickness(0,0,8,0); import.IsEnabled = !demo; saveActions.Children.Add(import);
        if (imported) {
            var remove = Btn(T("benchImportRemove"),delegate {
                try { Directory.Delete(Benchmark.SaveFolder(home),true); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                close(); ShowBenchStart(g,zone);
            },"Ghost");
            remove.Margin = new Thickness(0,0,8,0); saveActions.Children.Add(remove);
        }
        stack.Children.Add(saveActions);
        BenchPrepCounts(stack,BenchPrepDetail.Current(locale,g));
        if (!demo && BenchWait.Needed(g,warmGame != null || warmQueue.Count > 0)) {
            var wait = Text(T("benchWaitNotice"),12.5,P("Amber")); wait.Margin = new Thickness(0,0,0,14); stack.Children.Add(wait);
        }
        var timing = demo ? new Benchmark.Timing() : BenchHistory.Timing(BenchHistory.Load(Benchmark.Runs(home)));
        TextBlock duration = null;
        Action showDuration = delegate {
            int minutes = Math.Max(1,(int)Math.Round(Benchmark.Estimate(Benchmark.WindowPlan(BenchWarm,BenchRunCount,route,zone),timing,route) / 60.0));
            if (duration != null) duration.Text = T("benchDuration",minutes);
        };
        var warm = new DockPanel { Margin = new Thickness(0,0,0,12) };
        if (offered.Count > 1) {
            var routes = new DockPanel { Margin = new Thickness(0,0,0,12) };
            var routePicker = new ComboBox { ItemsSource = offered.Select((r,i) => RouteLabel(r,i)).ToList(), SelectedIndex = offered.IndexOf(route), MinWidth = 210 };
            System.Windows.Automation.AutomationProperties.SetName(routePicker,T("benchRouteChoice"));
            routePicker.SelectionChanged += delegate {
                if (routePicker.SelectedIndex < 0 || offered[routePicker.SelectedIndex].Name == route.Name) return;
                benchRoutePick = offered[routePicker.SelectedIndex].Name; close(); ShowBenchStart(g,0);
            };
            DockPanel.SetDock(routePicker,Dock.Right); routes.Children.Add(routePicker);
            routes.Children.Add(Text(T("benchRouteChoice"),13.5,P("Ink"),600));
            stack.Children.Add(routes);
        }
        if (Benchmark.ZonePicker) {
            var zones = new DockPanel { Margin = new Thickness(0,0,0,12) };
            var names = new List<string> { T("benchZoneAll") };
            for (int z = 1; z <= route.Zones.Length; z++) names.Add("Z" + z + " · " + ZoneName(route,z));
            var picker = new ComboBox { ItemsSource = names, SelectedIndex = zone, MinWidth = 210 };
            System.Windows.Automation.AutomationProperties.SetName(picker,T("benchZoneChoice"));
            picker.SelectionChanged += delegate { if (picker.SelectedIndex >= 0) { zone = picker.SelectedIndex; showDuration(); } };
            DockPanel.SetDock(picker,Dock.Right); zones.Children.Add(picker);
            zones.Children.Add(Text(T("benchZoneChoice"),13.5,P("Ink"),600));
            stack.Children.Add(zones);
        }
        var warmSwitch = Switch(T("benchWarm"),BenchWarm,true,on => { prefs.benchWarm = on ? "on" : null; if (!demo) Persist(); showDuration(); });
        warmSwitch.VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(warmSwitch,Dock.Right); warm.Children.Add(warmSwitch);
        var warmWords = new StackPanel { Margin = new Thickness(0,0,16,0) };
        warmWords.Children.Add(Text(T("benchWarm"),13.5,P("Ink"),600));
        var warmHint = Text(T("benchWarmHint"),12.5,P("Muted")); warmHint.Margin = new Thickness(0,3,0,0); warmWords.Children.Add(warmHint);
        warm.Children.Add(warmWords);
        stack.Children.Add(warm);
        var modes = new[]{ (string)null, "gpu", "cpu" };
        var mode = new DockPanel { Margin = new Thickness(0,0,0,12) };
        int modeAt = Math.Max(0,Array.IndexOf(modes,BenchStandard.Valid(prefs.benchStandard) ? prefs.benchStandard : null));
        var modeChoice = Segmented(T("benchModeHead"),modes.Select(m => T("benchMode_" + (m ?? "player"))).ToArray(),modeAt,
            i => { prefs.benchStandard = modes[i]; if (!demo) Persist(); close(); ShowBenchStart(g,zone); });
        ((FrameworkElement)modeChoice).VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(modeChoice,Dock.Right); mode.Children.Add(modeChoice);
        var modeWords = new StackPanel { Margin = new Thickness(0,0,16,0) };
        modeWords.Children.Add(Text(T("benchModeHead"),13.5,P("Ink"),600));
        if (modes[modeAt] != null) { var modeHint = Text(T("benchModeHint_" + modes[modeAt]),12.5,P("Muted")); modeHint.Margin = new Thickness(0,3,0,0); modeWords.Children.Add(modeHint); }
        mode.Children.Add(modeWords);
        stack.Children.Add(mode);
        var runs = new DockPanel { Margin = new Thickness(0,0,0,12) };
        var counts = Benchmark.RunChoices.Select(n => n.ToString(locale.Culture)).ToArray();
        var runChoice = Segmented(T("benchRuns"),counts,Array.IndexOf(Benchmark.RunChoices,BenchRunCount),
            i => { prefs.benchRuns = Benchmark.RunChoices[i]; if (!demo) Persist(); showDuration(); });
        ((FrameworkElement)runChoice).VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(runChoice,Dock.Right); runs.Children.Add(runChoice);
        var runWords = new StackPanel { Margin = new Thickness(0,0,16,0) };
        runWords.Children.Add(Text(T("benchRuns"),13.5,P("Ink"),600));
        var runHint = Text(T("benchRunsHint"),12.5,P("Muted")); runHint.Margin = new Thickness(0,3,0,0); runWords.Children.Add(runHint);
        runs.Children.Add(runWords);
        stack.Children.Add(runs);
        var configs = new DockPanel { Margin = new Thickness(0,0,0,12) };
        var pick = Btn(T("benchCfgOpen"),delegate { close(); ShowBenchConfigsStart(g); },"Button",GlyphOf(0xE8F3));
        pick.IsEnabled = ready; pick.VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(pick,Dock.Right); configs.Children.Add(pick);
        var cfgWords = new StackPanel { Margin = new Thickness(0,0,16,0) };
        cfgWords.Children.Add(Text(T("benchCfgTitle"),13.5,P("Ink"),600));
        var cfgHint = Text(T("benchCfgHint"),12.5,P("Muted")); cfgHint.Margin = new Thickness(0,3,0,0); cfgWords.Children.Add(cfgHint);
        configs.Children.Add(cfgWords);
        stack.Children.Add(configs);
        var pure = new DockPanel { Margin = new Thickness(0,0,0,4) };
        var sw = Switch(T("benchPure"),prefs.benchPure,true,on => { prefs.benchPure = on; if (!demo) Persist(); });
        sw.VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(sw,Dock.Right); pure.Children.Add(sw);
        var words = new StackPanel { Margin = new Thickness(0,0,16,0) };
        words.Children.Add(Text(T("benchPure"),13.5,P("Ink"),600));
        var hint = Text(T("benchPureHint"),12.5,P("Muted")); hint.Margin = new Thickness(0,3,0,0); words.Children.Add(hint);
        pure.Children.Add(words);
        stack.Children.Add(pure);
        stack.Children.Add(RunNoteField());
        if (demo || prefs.scriptHooks.Count > 0 || prefs.mods.Count > 0) {
            var aside = Text(T("benchHooksAside"),12.5,P("Muted")); aside.Margin = new Thickness(0,12,0,0); stack.Children.Add(aside);
        }
        duration = Text("",13,P("Ink"),600); duration.Margin = new Thickness(0,14,0,0); stack.Children.Add(duration);
        showDuration();
        var busy = Text("",12.5,P("Amber")); busy.Margin = new Thickness(0,4,0,0); busy.Visibility = Visibility.Collapsed; stack.Children.Add(busy);
        if (!demo) {
            Task.Run(() => BenchProbe.BusyNow(1500)).ContinueWith(t => {
                if (t.IsFaulted || !t.Result.HasValue || t.Result.Value <= Benchmark.BackgroundLimit) return;
                busy.Text = T("benchBusy",t.Result.Value.ToString("0",locale.Culture)); busy.Visibility = Visibility.Visible;
            },TaskScheduler.FromCurrentSynchronizationContext());
        }
        var actions = new WrapPanel { Margin = new Thickness(0,20,0,0) };
        var go = Btn(T("benchStart"),delegate { bool picked = benchRoutePick != null; finish(); RunBenchmark(g,zone,zone > 0 || picked ? route : null); },"Primary",GlyphOf(0xEC4A));
        go.IsEnabled = ready && firstScreens; go.Margin = new Thickness(0,0,10,0); actions.Children.Add(go);
        if (demo || BenchHistory.Load(Benchmark.Runs(home),10).Count > 0) {
            var history = Btn(T("benchHistory"),delegate { close(); ShowBenchHistory(g); },"Button",GlyphOf(0xE81C));
            history.Margin = new Thickness(0,0,10,0); actions.Children.Add(history);
        }
        var guide = DocsButton("benchmark");
        if (guide != null) { guide.Margin = new Thickness(0,0,10,0); actions.Children.Add(guide); }
        actions.Children.Add(Btn(T("cancel"),delegate { finish(); },"Ghost"));
        stack.Children.Add(actions);
        var powered = Text(T("benchCredit"),11.5,P("Faint")); powered.Margin = new Thickness(0,16,0,0); stack.Children.Add(powered);
        card.Children.Add(face); FitDialog(card,face,stack,actions);
        shade.Children.Add(card);
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) finish(); };
        shade.KeyDown += (s,e) => { if (e.Key == System.Windows.Input.Key.Escape) { finish(); e.Handled = true; } };
        overlay.Children.Add(shade);
        Motion.Enter(card,14);
    }
    void ImportBenchSave(GameEntry g,int zone) {
        string picked = FolderPicker.Show(this,T("benchImportPick"),null);
        if (picked != null) {
            string problem = null;
            try { problem = Benchmark.ImportSave(picked,Benchmark.SaveFolder(home),Benchmark.TitleIn(prefs.ActiveData)); }
            catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; problem = "benchImportNone"; }
            if (problem != null) Toast(T("benchImportFailed"),T(problem),"error");
            else Toast(T("benchImported"),T("benchImportedBody"),"success");
        }
        ShowBenchStart(g,zone);
    }
    BenchRun PrepareBench(GameEntry g,bool pure,bool warm,int runs = 1,string folder = null,List<BenchPass> passes = null,string graphics = null,int config = 0,int configs = 0,
            string standard = null,int zone = 0,BenchRoute selectedRoute = null) {
        try {
            string run = folder ?? Path.Combine(Benchmark.Runs(home),MeasuredSession.FolderName());
            Directory.CreateDirectory(run);
            KeepPrepMark(g,run);
            PrepareHook(run);
            string data = BenchSource();
            if (Directory.Exists(data))
                foreach (var title in Directory.GetDirectories(data).Where(d => Directory.Exists(Path.Combine(d,"saves")))) {
                    string id = Path.GetFileName(title);
                    Copy(Path.Combine(title,"saves"),Path.Combine(run,"data",id,"saves"));
                    string mine = Path.Combine(prefs.ActiveData,id,"saves");
                    if (data != prefs.ActiveData && Directory.Exists(mine) && !Directory.EnumerateDirectories(Path.Combine(title,"saves"),"SettingsProfileSettings~*",SearchOption.AllDirectories).Any())
                        foreach (var profile in Directory.EnumerateDirectories(mine,"SettingsProfileSettings~*",SearchOption.AllDirectories).ToList())
                            Copy(profile,Path.Combine(run,"data",id,"saves",profile.Substring(mine.Length).TrimStart(Path.DirectorySeparatorChar)));
                    string settings = Path.Combine(title,"storage","settings");
                    if (!Directory.Exists(settings)) settings = Path.Combine(prefs.ActiveData,id,"storage","settings");
                    if (Directory.Exists(settings)) Copy(settings,Path.Combine(run,"data",id,"storage","settings"));
                }
            File.WriteAllText(Path.Combine(run,"flight-input.txt"),"");
            var route = selectedRoute ?? Benchmark.Current;
            string asked = (Environment.GetEnvironmentVariable(Benchmark.RouteVariable) ?? "").Trim();
            var plan = passes ?? Benchmark.WindowPlan(warm,runs,route,zone);
            Benchmark.SavePlan(run,plan,config,configs,route);
            int paths = Benchmark.WritePaths(run,plan,route);
            if (Diagnostics.Enabled)
                Diagnostics.LauncherLog(home,"Benchmark run: route " + route.Name + " (" + route.Zones.Length + " zones" + (route.Camera ? ", flown by the camera" : "") +
                    (route.Commit != null ? ", bench " + route.Commit.Substring(0,7) : "") + ", " + paths + " camera path(s))" +
                    (asked.Length > 0 && asked != route.Name ? "; " + Benchmark.RouteVariable + "=" + asked + " is not offered here" : ""));
            WriteBenchSettings(g,run,pure,plan.Any(p => p.Warmup),graphics,plan,standard,route,zone);
            return new BenchRun { Folder = run, Pure = pure, Warm = plan.Any(p => p.Warmup), Plan = plan, Route = route, Rounds = Benchmark.Rounds(plan), Graphics = graphics,
                Overlay = graphics != null ? Path.Combine(TitleHome(g),OverlayKey.FileName) : null };
        } catch (Exception e) {
            if (!Diagnostics.Unavailable(e)) throw;
            Toast(T("benchFailedTitle"),locale.Error(e),"error");
            return null;
        }
    }
    internal static void PrepareHook(string run) {
        string shvi = Path.Combine(run,"shvi");
        Copy(Path.Combine(Benchmark.Folder,"shvi"),shvi);
        string hello = Path.Combine(shvi,"plugins","hello_engine.asi");
        if (File.Exists(hello)) File.Delete(hello);
        File.Copy(Path.Combine(shvi,"scenarios","benchmark_flyover.asi"),Path.Combine(shvi,"plugins","benchmark_flyover.asi"),true);
        File.WriteAllText(Path.Combine(shvi,"overlay.off"),"");
        Directory.CreateDirectory(Path.Combine(run,"metrics"));
    }
    void WriteBenchSettings(GameEntry g,string run,bool pure,bool warm,string graphics = null,List<BenchPass> plan = null,string standard = null,BenchRoute route = null,int selectedZone = 0) {
        route = route ?? Benchmark.Builtin;
        var gs = GraphicsSettings.LoadFile(graphics ?? GraphicsSettings.PathIn(TitleHome(g)));
        var zones = plan == null ? new List<int>() : plan.Where(p => !p.Warmup).Select(p => p.Zone).Distinct().OrderBy(z => z).ToList();
        var h = CurrentHardware() ?? Hardware.Cached(home);
        var gpu = h != null ? h.Preferred : null;
        bool generating = gs.FrameGeneration != "off";
        var doc = new Dictionary<string,object> {
            {"started_utc",DateTime.UtcNow.ToString("o",CultureInfo.InvariantCulture)}, {"launcher",Product.Version}, {"engine",BenchCommit()},
            {"console",standard != null ? BenchStandard.Console : g.console ?? prefs.console ?? "series-x"}, {"resolution",gs.Resolution}, {"upscaler",gs.Upscaler},
            {"upscaler_mode",gs.Upscaler == "off" ? null : gs.DlssMode}, {"frame_generation",gs.FrameGeneration},
            {"frame_multiplier",generating ? (object)gs.FrameMultiplier : null}, {"ray_tracing",gs.RayTracingMode ?? "default"}, {"reflex",gs.Reflex},
            {"frame_rate_cap",gs.Cap}, {"pure",pure}, {"save",BenchSourceKind()}, {"save_sha256",BenchHistory.SaveDigest(Path.Combine(run,"data"))},
            {"warmup_pass",warm}, {"gpu",gpu != null ? BenchFacts.Name(gpu.name) : null}, {"gpu_driver",gpu != null ? gpu.driver : null},
            {"shaders",g.shaders}, {"pipelines_total",g.pipelines}, {"pipelines_prepared",g.prepared}, {"pipelines_waiting",g.waiting} };
        if (zones.Count > 0 && zones.Count < route.Zones.Length) doc["zones"] = String.Join(",",zones.Select(z => z.ToString(CultureInfo.InvariantCulture)));
        if (selectedZone > 0 && zones.Count == 1 && zones[0] == selectedZone) doc["selected_zone"] = selectedZone;
        if (!route.Builtin) doc["route"] = route.Name;
        if (gs.Field("render_scale") != null && gs.DlssMode == "custom") doc["render_scale"] = gs.Field("render_scale");
        if (standard != null) doc["standard"] = standard;
        Files.WriteAtomic(Path.Combine(run,Benchmark.SettingsFile),Files.Json.Serialize(doc));
    }
    void KeepBenchGenerator(GameEntry g,string run,DateTime since) {
        string file = Path.Combine(run,Benchmark.SettingsFile);
        try {
            if (!File.Exists(file)) return;
            var doc = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
            if (doc == null || doc.Get("frame_generation") as string == null || doc.Get("frame_generation") as string == "off") return;
            string caps = Path.Combine(TitleHome(g),"capabilities.json");
            var root = File.Exists(caps) && File.GetLastWriteTimeUtc(caps) >= since ? FrameGen.Read(caps) : null;
            string generator = BenchGenerator(root,GraphicsSettings.Load(TitleHome(g)).FrameGenerator);
            if (generator == null || doc.Get("frame_generator") as string == generator) return;
            doc["frame_generator"] = generator;
            Files.WriteAtomic(file,Files.Json.Serialize(doc));
        } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is ArgumentException || e is InvalidOperationException)) throw; }
    }
    internal static bool BenchGenerated(string folder) {
        var fg = Benchmark.ReadJson(Path.Combine(folder,Benchmark.SettingsFile)).Get("frame_generation") as string;
        return fg != null && fg != "off";
    }
    internal static string BenchGenerator(Dictionary<string,object> capabilities,string asked) {
        var fg = capabilities.Get("frame_generation") as Dictionary<string,object>;
        string running = (fg.Get("running") as Dictionary<string,object>).Get("generator") as string;
        foreach (string g in new[]{ running, asked, fg.Get("engine_choice") as string })
            if (g == "dlss" || g == "fsr" || g == "xess") return g;
        return null;
    }
    static void Copy(string from,string to) {
        Directory.CreateDirectory(to);
        foreach (var file in Directory.GetFiles(from)) File.Copy(file,Path.Combine(to,Path.GetFileName(file)),true);
        foreach (var dir in Directory.GetDirectories(from)) Copy(dir,Path.Combine(to,Path.GetFileName(dir)));
    }
    void ApplyBench(ProcessStartInfo command) {
        if (bench == null) return;
        bench.Started = DateTime.UtcNow;
        var env = command.EnvironmentVariables;
        var variables = BenchVariables(bench.Folder,bench.Plan,bench.Route,bench.Pure,bench.Graphics);
        foreach (var pair in variables) if (pair.Key != "KELVAROQ_LOAD_DLLS") env[pair.Key] = pair.Value;
        if (bench.Graphics != null && String.IsNullOrEmpty(env["KELVAROQ_SETTINGS"]) && bench.Overlay != null) env["KELVAROQ_SETTINGS"] = bench.Overlay;
        var aside = Benchmark.HookOnly(env,variables["KELVAROQ_LOAD_DLLS"]);
        if (Diagnostics.Enabled && (aside[0] > 0 || aside[1] > 0))
            Diagnostics.LauncherLog(home,"Benchmark run: " + aside[0] + " script hook(s) and " + aside[1] + " mod(s) set aside for this run (the settings are kept)");
        bench.Timing = BenchHistory.Timing(BenchHistory.Load(Benchmark.Runs(home)));
        bench.StartNs = Benchmark.NowNs();
        try { Benchmark.SaveTime(bench.Folder,bench.StartNs,bench.Timing); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: " + Product.Shown(bench.Folder) + ", " + bench.Plan.Count + " passes" + (bench.Warm ? " (the warm-up pass first)" : "") + (bench.Rounds > 1 ? ", a series of " + bench.Rounds + " runs" : ""));
    }
    internal static Dictionary<string,string> BenchVariables(string folder,List<BenchPass> plan,BenchRoute route,bool pure,string graphics) {
        var env = Benchmark.PassEnvironment(plan,route,folder);
        env["BENCHMARK_RUN_DIR"] = folder;
        if (graphics != null) env["KELVAROQ_GRAPHICS_FILE"] = graphics;
        env["BENCHMARK_SHVI_ROOT"] = folder;
        env["BENCHMARK_METRICS_DIR"] = Path.Combine(folder,"metrics");
        env["KELVAROQ_FRAME_FILE"] = Path.Combine(folder,"presents.csv");
        if (pure) env["BENCHMARK_FRAME_FILE"] = Path.Combine(folder,"presents-hook.csv");
        env["KELVAROQ_LOAD_DLLS"] = Path.Combine(folder,"shvi","shvi_core.dll");
        if (Directory.Exists(Path.Combine(folder,"data"))) env["KELVAROQ_DATA_DIR"] = Path.Combine(folder,"data");
        env["KELVAROQ_KEYS"] = "10:Enter";
        env["KELVAROQ_KEYS_FILE"] = Path.Combine(folder,"flight-input.txt");
        env["KELVAROQ_PERF_OVERLAY"] = pure ? "0" : "1";
        return env;
    }
    void WatchBench() {
        if (bench == null) return;
        var run = bench;
        if (run.Started == default(DateTime)) run.Started = DateTime.UtcNow;
        run.EventAt = run.FramesAt = DateTime.UtcNow;
        run.NextEnter = run.Started.AddSeconds(8);
        try {
            run.Probe = new BenchProbe("kelvaroq-engine",Path.Combine(run.Folder,Benchmark.ProbeFile),Path.Combine(home,"session.log"),
                run.Clocks,Path.Combine(run.Folder,BenchEnvironment.ClocksFile));
            run.Probe.Start();
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; run.Probe = null; }
        run.Watch = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        run.Watch.Tick += delegate {
            var now = DateTime.UtcNow;
            var events = Benchmark.Events(run.Folder);
            bool anchored = false; long flight = -1;
            foreach (var e in events) {
                if (e.Kind == "anchor") anchored = true;
                else if (e.Kind == "pass") {
                    int n; if (Int32.TryParse(e.Name,out n)) { run.Pass = n; var p = Benchmark.PassOf(run.Plan,n); run.Zone = p != null ? p.Zone : n; run.Phase = null; }
                } else if (e.Kind == "phase" || e.Kind == "checkpoint") run.Phase = e.Name;
                if (e.Kind == "phase" && e.Name == "flight") flight = e.Ns;
                else if (e.Kind == "finish") flight = -1;
            }
            if (events.Count != run.Events) { run.Events = events.Count; run.EventAt = now; }
            bool world = anchored || events.Count > 0 || run.GateAt != null || (run.Journal != null && run.Journal.WorldAt > 0);
            if (run.Journal != null && run.Journal.Startup == "shaders") run.TitleAt = null;
            else if (run.TitleAt == null) run.TitleAt = now;
            if (world) run.ScreensHeld = false;
            else if (!run.ScreensTold && run.TitleAt != null && Benchmark.FirstScreensHint(world,run.TitleAt.Value,now)) {
                run.ScreensHeld = run.ScreensTold = true;
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: no world " + Benchmark.FirstScreensSeconds + " s after the start (past its startup shaders); the title's first screens are taken for the player's to pass");
            }
            string waiting = Benchmark.Waiting(events) ?? (run.ScreensHeld ? "first_screens" : null);
            if (waiting != run.WaitingFor) {
                if (waiting != null) BenchWaits(run,waiting);
                else {
                    run.EventAt = run.FramesAt = now;
                    try { File.Delete(Path.Combine(run.Folder,Benchmark.NoticeFile)); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                    if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: the scenario goes on after waiting for " + run.WaitingFor);
                }
                run.WaitingFor = waiting;
            }
            if (!run.HookSeen && CheckHook(run,events.Count)) return;
            if (!anchored && run.GateAt == null && Benchmark.HookGateOpen(run.Folder)) run.GateAt = now;
            bool camera = Benchmark.CameraHint(anchored,run.GateAt,now);
            if (camera && !run.CameraTold) {
                run.CameraTold = true;
                try { Benchmark.SaveNotice(run.Folder,"move_camera"); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: no start " + Benchmark.CameraHintSeconds + " s after the hook's gate opened; the player is told to move the camera");
            }
            if (events.Any(e => e.Kind == "error")) {
                run.Watch.Stop(); run.Stopped = true;
                StopSession();
                return;
            }
            if (events.Any(e => e.Kind == "finish" && e.Name == "session")) {
                if (run.FinishedAt == null) { run.FinishedAt = now; if (benchNote != null) benchNote.Text = T("benchFinishing"); }
                else if ((now - run.FinishedAt.Value).TotalSeconds >= Benchmark.ExitGraceSeconds) { run.Watch.Stop(); run.Stopped = true; StopSession(); }
                return;
            }
            if (!anchored && now >= run.NextEnter && (now - run.Started).TotalSeconds < 600) {
                run.NextEnter = now.AddSeconds(3);
                try { File.AppendAllText(Path.Combine(run.Folder,"flight-input.txt"),"Enter" + (char)10); } catch (IOException) {}
            }
            if (!run.Nudging && events.Count > 0) { run.Nudging = true; run.NextNudge = now.AddSeconds(Benchmark.NudgeSeconds); }
            if (run.Nudging && now >= run.NextNudge) {
                run.NextNudge = now.AddSeconds(Benchmark.NudgeSeconds);
                try { File.AppendAllText(Path.Combine(run.Folder,"flight-input.txt"),"J 0.150 0.000" + (char)10 + "L 0.150 0.150" + (char)10); } catch (IOException) {}
            }
            if (benchNote != null && run.Configs != null) {
                string text = BenchConfigsProgress(run) + (run.Zone == 0 ? " · " + T("benchCfgLoading") : " · " + T("benchCfgZone",Math.Max(1,run.Pass),run.Plan.Count));
                var left = Benchmark.SecondsLeft(events,Benchmark.NowNs(),run.Plan,run.Timing ?? new Benchmark.Timing(),run.StartNs,run.Route);
                if (left.HasValue && left.Value >= 1) {
                    int s = (int)Math.Round(left.Value);
                    text += " · " + T("benchLeft",(s / 60).ToString(CultureInfo.InvariantCulture) + ":" + (s % 60).ToString("00",CultureInfo.InvariantCulture));
                }
                benchNote.Text = camera ? T("benchWaitCamera") : text;
            } else if (benchNote != null) {
                var p = Benchmark.PassOf(run.Plan,run.Pass);
                bool series = run.Rounds > 1 && p != null && !p.Warmup && p.Round > 0;
                int zones = run.Route.Zones.Length;
                string text = run.Zone == 0 ? T("benchLoading") : (series ? T("benchZoneRun",p.Round,run.Rounds,run.Zone,zones) :
                    T(p != null && p.Warmup ? "benchZoneWarm" : "benchZone",run.Zone,zones)) + (run.Phase == null ? "" : " · " + T("benchPhase_" + run.Phase));
                var left = Benchmark.SecondsLeft(events,Benchmark.NowNs(),run.Plan,run.Timing ?? new Benchmark.Timing(),run.StartNs,run.Route);
                if (left.HasValue && left.Value >= 1) {
                    int s = (int)Math.Round(left.Value);
                    text += " · " + T("benchLeft",(s / 60).ToString(CultureInfo.InvariantCulture) + ":" + (s % 60).ToString("00",CultureInfo.InvariantCulture));
                }
                benchNote.Text = camera ? T("benchWaitCamera") : text;
            }
            if (run.WaitingFor != null) { if (benchNote != null) benchNote.Text = T("benchWaitBar"); return; }
            string save = run.Probe != null ? run.Probe.SaveFailed : null;
            if (save != null) { EndBench(run,new Benchmark.Ending { Kind = "save", Detail = save }); return; }
            string stall = BenchStall(run,events,now,flight);
            if (stall != null) EndBench(run,new Benchmark.Ending { Kind = "stalled", Detail = stall });
        };
        run.Watch.Start();
    }
    bool CheckHook(BenchRun run,int events) {
        if (events > 0) { run.HookSeen = true; return false; }
        var hook = Benchmark.Hook(run.Folder);
        if (hook.Ticking) { run.HookSeen = true; return false; }
        string cause = hook.Cause, detail = hook.Line;
        var journal = run.Journal;
        var now = DateTime.UtcNow;
        double since = (now - run.Started).TotalSeconds;
        long world = journal == null ? 0 : journal.WorldAt;
        if (cause == null && journal != null && journal.RefusedHost != null) { cause = "silent"; detail = journal.RefusedHost; }
        if (cause == null && !hook.Ready && since >= Benchmark.HookReadySeconds)
            { cause = "silent"; detail = "the hook not in " + (int)since + " s after the start (no ready line in shvi.log)"; }
        if (cause == null && world != 0 && (now - new DateTime(world,DateTimeKind.Utc)).TotalSeconds >= Benchmark.HookWorldSeconds)
            { cause = "silent"; detail = "no script ran through the hook " + Benchmark.HookWorldSeconds + " s after the game showed its world (no first tick in shvi.log)"; }
        if (cause == null && world == 0 && since >= Benchmark.HookLateSeconds)
            { cause = "silent"; detail = "no script ran through the hook " + (int)since + " s after the start (no first tick in shvi.log)"; }
        if (cause == null) return false;
        run.HookFailure = cause; run.HookDetail = detail;
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run stopped: the benchmark's hook could not start (" + cause + "): " + detail);
        if (benchNote != null) benchNote.Text = T("benchHookStopping");
        run.Watch.Stop(); run.Stopped = true;
        StopSession();
        return true;
    }
    internal const double PicturesStallSeconds = 15;
    internal static bool PicturesStalled(DateTime framesAt,DateTime now) { return (now - framesAt).TotalSeconds >= PicturesStallSeconds; }
    static string BenchStall(BenchRun run,List<Benchmark.Event> events,DateTime now,long flight) {
        if (flight >= 0) {
            long bytes = -1;
            try { var f = new FileInfo(Path.Combine(run.Folder,"presents.csv")); if (f.Exists) bytes = f.Length; } catch (IOException) {} catch (UnauthorizedAccessException) {}
            if (bytes != run.FramesBytes) { run.FramesBytes = bytes; run.FramesAt = now; }
            else if (bytes >= 0 && PicturesStalled(run.FramesAt,now)) return "pictures";
            return (Benchmark.NowNs() - flight) / 1e9 >= FlightLimit(run.Route,run.Zone) ? "flight" : null;
        }
        run.FramesBytes = -1; run.FramesAt = now;
        if (events.Count == 0) return (now - run.Started).TotalSeconds >= 900 ? "world" : null;
        var last = events[events.Count - 1];
        double quiet = (now - run.EventAt).TotalSeconds;
        if (last.Kind == "finish" && last.Name == "flyover") return quiet >= 90 ? "transition" : null;
        return quiet >= 120 ? "warmup" : null;
    }
    internal static double FlightLimit(BenchRoute route,int zone) { return Benchmark.Seconds(route,zone) + 12; }
    string BenchBy(BenchRoute route) {
        route = route ?? Benchmark.Builtin;
        return route.Builtin ? T("benchBy") : T(route.Variant ? "benchByWeather" : route.Camera ? "benchByCamera" : "benchByRoute",route.Zones.Length);
    }
    static Dictionary<string,object> RecordedBenchSettings(string folder) {
        if (folder == null) return null;
        int round;
        string session = Benchmark.SessionOf(folder,out round) ?? folder;
        return Benchmark.ReadJson(Path.Combine(session,Benchmark.SettingsFile));
    }
    string BenchRouteCaption(BenchRoute route,int zone) {
        return zone > 0 ? BenchBy(route) + " · Z" + zone + " · " + ZoneName(route,zone) : BenchBy(route);
    }
    string ZoneName(BenchRoute route,int zone) {
        var zones = (route ?? Benchmark.Builtin).Zones;
        string part = zone >= 1 && zone <= zones.Length ? zones[zone - 1].Part : null;
        string key = part == null ? null : PlaceKey(part);
        return key != null && locale.Strings.ContainsKey(key) ? T(key) : T("benchZoneName",zone);
    }
    internal static string PlaceKey(string part) { return "benchPlace_" + part.Replace('-','_'); }
    void BenchWaits(BenchRun run,string waiting) {
        string body = T(Benchmark.WaitWords(waiting)) + " " + T("benchWaitWhat");
        try { Benchmark.SaveNotice(run.Folder,"wait_" + waiting); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: the scenario waits for " + waiting + "; the run is held and the player told");
        var stop = Btn(T("stopGame"),delegate { stoppedByPlayer = true; StopSession(); },"Button",GlyphOf(0xE71A));
        Toast(T("benchWaitTitle"),body,"info",stop,true);
        if (!demo && (!IsVisible || !IsActive || WindowState == WindowState.Minimized)) {
            TrayStart();
            if (tray != null) tray.ShowBalloonTip(10000,T("benchWaitTitle"),body,System.Windows.Forms.ToolTipIcon.Info);
        }
    }
    void EndBench(BenchRun run,Benchmark.Ending ending) {
        run.Ending = ending;
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run stopped by its watch (" + ending.Kind + "): " + ending.Detail + ", pass " + run.Pass + ", zone " + run.Zone + ", " + (run.Phase ?? "no phase"));
        if (benchNote != null) benchNote.Text = T("benchStopping");
        run.Watch.Stop(); run.Stopped = true;
        StopSession();
    }
    void StopSession() {
        var child = sessionChild;
        if (child == null || quitAsked == child) return;
        quitAsked = child;
        Task.Run(delegate { EndSession(child,ProcessTree.QuitWait); });
    }
    void EndSession(Process child,int wait) {
        try {
            string how = ProcessTree.Quit(child,Product.EngineNames,wait,line => { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Session: " + line); });
            if (how != "none" && child.WaitForExit(5000)) return;
            if (how != "none" && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Session: the play command did not end 5 s after its engine; ended");
            ProcessTree.Kill(child,0);
        } catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
    }
    string SessionEndedBy() {
        if (bench != null && bench.Stopped)
            return Benchmark.Events(bench.Folder).Any(e => e.Kind == "finish" && e.Name == "session") ? "journalEnd_benchDone" : "journalEnd_benchStopped";
        return stoppedByPlayer ? "journalEnd_player" : null;
    }
    bool FinishBench(GameEntry g) {
        var run = bench; bench = null; benchNote = null;
        if (run == null) return false;
        if (run.Watch != null) run.Watch.Stop();
        if (run.Probe != null) { run.Probe.Dispose(); run.Probe = null; }
        if (run.Clocks != null) { run.Clocks.Dispose(); run.Clocks = null; }
        Benchmark.Result result = null; Benchmark.Series series = null;
        try {
            var events = Benchmark.Events(run.Folder);
            bool ended = events.Any(e => (e.Kind == "finish" && e.Name == "session") || e.Kind == "error");
            var ending = run.Ending;
            if (!ended && ending == null && run.HookFailure != null) ending = new Benchmark.Ending { Kind = "hook", Cause = run.HookFailure, Detail = run.HookDetail };
            if (!ended && ending == null && run.WaitingFor != null) ending = new Benchmark.Ending { Kind = "waiting", Detail = run.WaitingFor };
            if (!ended && ending == null)
                ending = stoppedByPlayer ? new Benchmark.Ending { Kind = "cancelled" } :
                    ExitStatus != 0 ? new Benchmark.Ending { Kind = "crashed", Detail = "exit code " + ExitStatus.ToString(CultureInfo.InvariantCulture) } :
                    new Benchmark.Ending { Kind = "exited" };
            if (!ended && ending != null) Benchmark.SaveEnding(run.Folder,ending);
            KeepBenchGenerator(g,run.Folder,run.Started);
            if (run.StartNs > 0) Benchmark.SaveTime(run.Folder,run.StartNs,run.Timing ?? new Benchmark.Timing(),Benchmark.NowNs());
            if (run.Rounds > 1) series = Benchmark.SaveSeries(run.Folder,ending);
            BenchMemory.LogPath = Path.Combine(home,"session.log");
            if (series == null) {
                result = Benchmark.Compute(run.Folder);
                Benchmark.Save(run.Folder,result,null,null,run.Configs != null ? BenchConfigs.Block(run.Configs.Session,run.Config) : null);
            }
        }
        catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is FormatException || e is OverflowException)) throw; }
        if (CliBenchEnded != null) { CliBenchDone(g,run,result); var said = CliBenchEnded; CliBenchEnded = null; said(run,result); return run.Stopped; }
        if (run.Configs != null) { ConfigDone(g,run,result); return run.Stopped; }
        if (run.Standard != null) BenchConfigs.KeepEngineFiles(run.Folder,TitleHome(g));
        if (series != null) {
            var mean = series.Mean(x => x.Fps);
            if (mean.HasValue && run.Standard == null) { g.benchFps = mean.Value; g.benchAt = DateTimeOffset.UtcNow.ToUnixTimeSeconds(); g.benchPartial = false; g.benchFg = BenchGenerated(run.Folder); Persist(); }
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark series: " + series.Done.Count + " of " + series.Rounds + " runs complete, " +
                String.Join(", ",series.Runs.Select(r => r.Status + (r.Failure != null ? " (" + r.Failure + (r.FailureCause != null ? ": " + r.FailureCause : "") + ")" : ""))));
            ShowBenchSeries(g,run.Folder,series);
            return run.Stopped;
        }
        if (result != null && result.Status == "complete" && result.Overall != null && run.Standard == null) {
            g.benchFps = result.Overall.Fps; g.benchAt = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            g.benchPartial = false; g.benchFg = BenchGenerated(run.Folder); Persist();
        }
        if (Diagnostics.Enabled && result != null) Diagnostics.LauncherLog(home,"Benchmark run: " + result.Status + (result.Failure != null ? " (" + result.Failure + (result.FailureCause != null ? ": " + result.FailureCause : "") + ")" : ""));
        ShowBenchResults(g,run.Folder,result);
        return run.Stopped;
    }

    internal static DateTime RunStart(string folder) {
        try { return Directory.GetCreationTimeUtc(folder).AddSeconds(-5); }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException) return DateTime.UtcNow.AddHours(-2); throw; }
    }
    string BenchCommit() {
        try {
            string note = Path.Combine(Engine.Folder,"COMMIT.txt");
            if (File.Exists(note)) {
                var words = File.ReadAllText(note).Split(new[]{' ','\t','\r','\n'},StringSplitOptions.RemoveEmptyEntries);
                if (words.Length > 0 && System.Text.RegularExpressions.Regex.IsMatch(words[0],"^[0-9a-f]{7,40}$")) return words[0].Substring(0,Math.Min(12,words[0].Length));
            }
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        string revision = build.revision ?? "";
        return System.Text.RegularExpressions.Regex.IsMatch(revision,"^[0-9a-f]{7,40}$") ? revision.Substring(0,Math.Min(12,revision.Length)) : null;
    }

    static BenchRoute demoRoute;
    static BenchRoute DemoRoute {
        get {
            if (demoRoute != null) return demoRoute;
            BenchRoute read = null;
            using (var stream = System.Reflection.Assembly.GetExecutingAssembly().GetManifestResourceStream(BenchChecks.CameraFixture))
                if (stream != null)
                    using (var text = new StreamReader(stream,System.Text.Encoding.UTF8)) read = Benchmark.ReadTracks(text.ReadToEnd()).FirstOrDefault(x => x.Name == Benchmark.DefaultRoute);
            demoRoute = read ?? Benchmark.Builtin;
            return demoRoute;
        }
    }
    static double DemoLonger {
        get {
            var t = new Benchmark.Timing();
            return Benchmark.Estimate(Benchmark.Plan(false,1,DemoRoute),t,DemoRoute) - Benchmark.Estimate(Benchmark.Plan(false,1,Benchmark.Builtin),t,Benchmark.Builtin);
        }
    }
    static Benchmark.Result DemoResult() {
        var route = DemoRoute;
        var r = new Benchmark.Result { Status = "complete", Warm = false, Measured = route.Zones.Length, Duration = Math.Round(493 + DemoLonger) };
        var random = new Random(7);
        var fps = new[]{ 60.1, 57.8, 61.0, 58.3, 58.2, 59.8 };
        double frames = 0, seconds = 0;
        for (int i = 0; i < route.Zones.Length; i++) {
            double f = fps[i % fps.Length];
            var z = new Benchmark.Stats { Samples = (int)Math.Round(f * route.Zones[i].Seconds), Fps = f, P50 = Math.Round(1000 / f,1), P95 = 19.0 + (60 - f), P99 = 23.0 + (60 - f),
                Over100 = f < 59 ? 1 : 0, Worst = f < 58 ? 214 : f < 59 ? 140 : 62 };
            z.Low1 = DemoLow1(z);
            r.Zones.Add(z);
            frames += z.Samples; seconds += route.Zones[i].Seconds;
            r.Series.Add(Enumerable.Range(0,400).Select(n => 1000.0 / f + random.NextDouble() * 2.5 + (random.Next(60) == 0 ? 9 + random.NextDouble() * 10 : 0)).ToArray());
        }
        double all = Math.Round(frames / seconds,1);
        r.Overall = new Benchmark.Stats { Samples = (int)frames, Fps = all, P50 = 16.7, P95 = 19.8, P99 = 24.6, Over100 = r.Zones.Sum(z => z.Over100), Worst = r.Zones.Max(z => z.Worst),
            Displayed = Math.Round(all * 1.985,1), DriverCores = 0.1, BackgroundCpu = 2 };
        r.Overall.Low1 = DemoLow1(r.Overall);
        if (RunMetrics.Enabled) {
            r.Overall.Generated = r.Overall.Displayed - r.Overall.Fps;
            r.Overall.Low01 = Math.Round(r.Overall.Low1 * 0.6,1);
            r.Overall.GpuBusy = new Benchmark.Busy { P50 = 15.8 };
            r.Overall.CpuBusy = new Benchmark.Busy { P50 = 7.3 };
            r.Metrics = new RunMetrics();
            r.Metrics.Values["limited_by"] = "gpu";
            r.Metrics.Values["limiter_source"] = "last_flight";
            r.Metrics.Values["used_peak_mb"] = 8192;
            r.Metrics.Values["budget_at_peak_mb"] = 14848;
            r.Metrics.Values["card_total_mb"] = 16384;
            r.Metrics.Values["console_active"] = "series-s";
            r.Metrics.Values["active_upscaler"] = "dlss";
            r.Metrics.Values["render_width"] = 1280;
            r.Metrics.Values["render_height"] = 720;
            r.Metrics.Values["output_width"] = 2560;
            r.Metrics.Values["output_height"] = 1440;
        }
        r.FpsOfZones = Math.Round(r.Zones.Average(z => z.Fps),1);
        r.Anchored = true;
        r.Environment = new BenchEnv { IdleCore = 210, IdleMemory = 405, CoreMin = 2790, CoreMedian = 2842, CoreMax = 2872, MemoryMin = 15001, MemoryMedian = 15001, MemoryMax = 15001,
            Samples = 58, Plan = "high_performance", Processes = 214 };
        return r;
    }
    static double DemoLow1(Benchmark.Stats s) {
        int slowest = Math.Max(1,(int)Math.Ceiling(0.01 * s.Samples)), hitches = Math.Min(s.Over100,slowest);
        return Math.Round(1000.0 * slowest / (hitches * s.Worst + (slowest - hitches) * s.P99 * 1.1),1);
    }
    static Benchmark.Result DemoStop() {
        var r = DemoResult();
        r.Status = "failed"; r.Failure = "plugin"; r.FailureCause = "flight_position_mismatch";
        r.FailureZone = 3; r.FailurePass = 3; r.FailureSeconds = 41.2; r.Measured = 2; r.Duration = 301;
        r.Zones.RemoveRange(2,r.Zones.Count - 2); r.Series.RemoveRange(2,r.Series.Count - 2);
        return r;
    }
    string BenchLastFlight(RunMetrics metrics) {
        if (metrics == null) return "";
        var parts = new List<string>();
        var data = metrics.Values;
        string profile = data.Get("console_active") as string;
        if (profile != null) parts.Add(T(profile == "series-s" ? "seriesS" : "seriesX"));
        Func<string,string> name = v => v == "xess" ? "XeSS" : v == "off" ? T("off") : v.ToUpperInvariant();
        string up = data.Get("active_upscaler") as string, fg = data.Get("generator") as string;
        if (up != null) parts.Add(T("benchSet_upscaler") + " " + name(up));
        if (fg != null && metrics.Value("multiplier") > 1) parts.Add("FG " + name(fg) + " " + metrics.Value("multiplier") + "×");
        foreach (var key in new[]{"render","output"}) {
            var w = metrics.Value(key + "_width"); var h = metrics.Value(key + "_height");
            if (w > 0 && h > 0) parts.Add(T(key == "render" ? "benchInternal" : "benchCfgOutput") + " " + w + "×" + h);
        }
        var ram = metrics.Value("ram_used_mb"); var total = metrics.Value("ram_total_mb");
        if (ram.HasValue && total > 0) parts.Add("RAM " + Gb(ram.Value) + " / " + Gb(total.Value));
        return parts.Count == 0 ? "" : T("benchObserved",String.Join(" · ",parts));
    }

    string BenchObservations(Benchmark.Result result) {
        var stats = result.Overall;
        var parts = new List<string>();
        Func<double,string> number = x => x.ToString("0.0",locale.Culture);
        if (stats.Low01.HasValue) parts.Add(T("benchLow01",number(stats.Low01.Value)));
        var busy = new List<string>();
        if (stats.CpuBusy != null) busy.Add("CPU " + number(stats.CpuBusy.P50) + " ms");
        if (stats.GpuBusy != null) busy.Add("GPU " + number(stats.GpuBusy.P50) + " ms");
        if (busy.Count > 0) parts.Add(T("benchBusyP50") + " · " + String.Join(" / ",busy));
        string why = result.Metrics == null ? "unknown" : result.Metrics.Bound;
        if (why != "unknown") {
            string label = why == "ram" ? T("benchCommitBound") : why == "frame_cap" ? T("benchCapBound") : why.ToUpperInvariant();
            bool live = result.Metrics.Values.Get("limiter_source") as string == "last_flight";
            if (live && why == "ram") label = "RAM";
            parts.Add(T(live ? "benchBoundLast" : "benchBound",label));
        }
        string last = BenchLastFlight(result.Metrics);
        var metrics = result.Metrics;
        if (metrics != null && metrics.Value("used_peak_mb").HasValue) {
            var budget = metrics.Value("budget_at_peak_mb");
            var total = metrics.Value("card_total_mb");
            parts.Add(T("benchPeak",Gb(metrics.Value("used_peak_mb").Value),
                budget > 0 ? Gb(budget.Value) : "—",total > 0 ? Gb(total.Value) : "—"));
        }
        string figures = String.Join("    ",parts);
        return last.Length == 0 ? figures : figures.Length == 0 ? last : figures + Environment.NewLine + last;
    }

    void BenchObservations(StackPanel stack,Benchmark.Result result) {
        string text = BenchObservations(result);
        if (text.Length == 0) return;
        var line = Text(text,12.5,P("Muted"));
        line.TextWrapping = TextWrapping.Wrap;
        line.Margin = new Thickness(0,0,0,4);
        stack.Children.Add(line);
    }

    void ShowBenchResults(GameEntry g,string folder,Benchmark.Result r,BenchRecord shown = null) {
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { Width = 820, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var face = DialogFace(card,new Thickness(28,24,28,22));
        var stack = new StackPanel();
        stack.Children.Add(Heading(T("benchTitle"),21,P("Ink")));
        int round = 0; bool ofSeries = folder != null && Benchmark.SessionOf(folder,out round) != null;
        if (shown != null && shown.Series != null) { ofSeries = true; round = shown.Round; }
        else if (!ofSeries && r != null && r.Round > 0) round = r.Round;
        int rounds = shown != null && shown.Rounds > 0 ? shown.Rounds : r != null ? r.Rounds : 0;
        var route = demo ? DemoRoute : folder == null ? Benchmark.Builtin : Benchmark.RouteOf(folder);
        var settings = shown != null ? shown.Settings : RecordedBenchSettings(folder);
        int selectedZone = Benchmark.SelectedZone(settings);
        var by = Text(BenchRouteCaption(route,selectedZone) + (round > 0 && rounds > 1 ? " · " + T("benchRunOf",round,rounds) : ""),12.5,P("Muted")); by.Margin = new Thickness(0,4,0,14); stack.Children.Add(by);
        int standardAt; string standardRun = demo || folder == null ? null : Benchmark.RecordedStandard(Benchmark.SessionOf(folder,out standardAt) ?? folder);
        if (standardRun != null) {
            var which = Text(T("benchStandardLine",T("benchMode_" + standardRun)),13,P("Ink"),600); which.Margin = new Thickness(0,-8,0,14);
            stack.Children.Add(which);
        }
        BenchPrepLine(stack,shown != null ? shown.PrepIncomplete : folder != null && !demo && BenchPrepMark.Read(RunNote.Home(folder)));
        BenchPrepCounts(stack,BenchPrepDetail.Recorded(locale,settings));
        bool complete = r != null && r.Status == "complete" && r.Overall != null;
        var history = folder != null && !demo ? BenchHistory.Load(Benchmark.Runs(home)) : new List<BenchRecord>();
        var current = shown ?? (folder != null && !demo ? (history.FirstOrDefault(h => h.Folder == folder) ?? BenchHistory.Read(folder)) : null);
        if (!complete) BenchStatus(stack,r);
        if (r != null && r.Overall != null) {
            if (complete) {
                var head = new System.Windows.Controls.Primitives.UniformGrid { Columns = 4, Margin = new Thickness(0,0,0,10) };
                head.Children.Add(BenchFigure(T(RunMetrics.Enabled ? "benchRendered" : "benchFps"),r.Overall.Fps.ToString("0.0",locale.Culture)));
                head.Children.Add(BenchFigure(T("benchLow1"),r.Overall.HasLow1 ? r.Overall.Low1.ToString("0.0",locale.Culture) : "—"));
                head.Children.Add(BenchFigure("p95",r.Overall.P95.ToString("0.0",locale.Culture) + " ms"));
                head.Children.Add(BenchFigure("p99",r.Overall.P99.ToString("0.0",locale.Culture) + " ms"));
                stack.Children.Add(head);
                if (RunMetrics.Enabled) BenchObservations(stack,r);
                var hitches = Text(T("benchOver100",r.Overall.Over100,r.Overall.Worst.ToString("0",locale.Culture)),12.5,P(r.Overall.Worst >= 1000 ? "Amber" : "Muted"));
                hitches.Margin = new Thickness(0,0,0,4); stack.Children.Add(hitches);
                if (r.FpsOfZones.HasValue) { var mz = Text(T("benchFpsOfZones",r.FpsOfZones.Value.ToString("0.0",locale.Culture)),12.5,P("Muted")); mz.Margin = new Thickness(0,0,0,4); stack.Children.Add(mz); }
                if (r.Overall.Displayed.HasValue && (RunMetrics.Enabled && r.Overall.Generated.HasValue
                    ? r.Overall.Generated > 0 : r.Overall.Displayed.Value > r.Overall.Fps * 1.05)) {
                    var dz = Text(T("benchDisplayed",r.Overall.Displayed.Value.ToString("0.0",locale.Culture)),12.5,P("Muted")); dz.Margin = new Thickness(0,0,0,4); stack.Children.Add(dz);
                }
                if (r.Duration.HasValue) { var took = Text(BenchTook(r.Duration.Value),12.5,P("Muted")); took.Margin = new Thickness(0,0,0,4); stack.Children.Add(took); }
                long? compiled = demo ? 0 : RunMetrics.Enabled && r.Metrics != null ? (long?)r.Metrics.Value("compiled_pipelines")
                    : folder != null ? BenchPipelines.CompiledDuringRun(folder) : null;
                if (compiled.HasValue) {
                    var sh = Text(BenchPrepDetail.Enabled ? BenchPrepDetail.DuringRun(locale,compiled.Value) : compiled.Value == 0 ? T(RunMetrics.Enabled ? "benchNoCompile" : "benchShadersReady") : T(RunMetrics.Enabled ? "benchCompiled" : "benchShadersCompiled",compiled.Value.ToString("N0",locale.Culture)),12.5,P(compiled.Value == 0 ? "Muted" : "Amber"));
                    sh.Margin = new Thickness(0,0,0,4); stack.Children.Add(sh);
                }
                BenchQuality(stack,r);
                if (!demo && shown == null) BenchComparison(stack,history,current);
                else if (shown == null) { var cmp = Text(T("benchChange","+3.1",DateTime.Now.AddDays(-1).ToString("g",locale.Culture)),12.5,P("Ink"),600); cmp.Margin = new Thickness(0,4,0,4); stack.Children.Add(cmp); }
            } else {
                var before = Text(T("benchZonesBefore"),12.5,P("Muted")); before.Margin = new Thickness(0,4,0,6); stack.Children.Add(before);
                if (r.Duration.HasValue) { var took = Text(BenchTook(r.Duration.Value),12.5,P("Muted")); took.Margin = new Thickness(0,0,0,6); stack.Children.Add(took); }
            }
            var real = Text(T(RunMetrics.Enabled ? "benchFrameScope" : "benchRealFrames"),12,P("Faint")); real.Margin = new Thickness(0,6,0,10); stack.Children.Add(real);
            var table = new Grid();
            foreach (var w in new[]{ 1.0, 0.8, 0.85, 0.85, 0.8, 2.4 }) table.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(w,GridUnitType.Star) });
            string[] heads = { T("benchZoneHead"), T(RunMetrics.Enabled ? "benchRendered" : "benchFps"), "p95", "p99", T("benchOverHead"), T("benchFrameTimes") };
            for (int c = 0; c < heads.Length; c++) { var h = Text(heads[c],12.5,P("Muted"),600); h.TextWrapping = TextWrapping.Wrap; Grid.SetColumn(h,c); table.Children.Add(h); }
            table.RowDefinitions.Add(new RowDefinition());
            for (int i = 0; i < r.Zones.Count; i++) {
                table.RowDefinitions.Add(new RowDefinition());
                var z = r.Zones[i];
                string[] cells = { ZoneName(route,i + 1), z == null ? "—" : z.Fps.ToString("0.0",locale.Culture),
                    z == null ? "—" : z.P95.ToString("0.0",locale.Culture) + " ms", z == null ? "—" : z.P99.ToString("0.0",locale.Culture) + " ms",
                    z == null ? "—" : z.Over100.ToString(locale.Culture) };
                for (int c = 0; c < cells.Length; c++) { var t = Text(cells[c],13.5,P("Ink")); t.Margin = new Thickness(0,6,0,0); t.VerticalAlignment = VerticalAlignment.Center; Grid.SetColumn(t,c); Grid.SetRow(t,i + 1); table.Children.Add(t); }
                var curve = Sparkline(i < r.Series.Count ? r.Series[i] : null,z);
                curve.Margin = new Thickness(0,6,0,0); Grid.SetColumn(curve,5); Grid.SetRow(curve,i + 1); table.Children.Add(curve);
            }
            stack.Children.Add(table);
        }
        var shots = BenchShotsBox(folder,route);
        if (shots != null) stack.Children.Add(shots);
        var environment = BenchEnvBox(r != null && r.Environment != null ? r.Environment : shown != null ? shown.Environment : null);
        if (environment != null) stack.Children.Add(environment);
        string noteHome = folder != null && !demo ? RunNote.Home(folder) : null;
        stack.Children.Add(RunNoteEditor(noteHome));
        if (shown != null && shown.Settings != null) stack.Children.Add(BenchSettingsGrid(shown));
        var actions = new WrapPanel { Margin = new Thickness(0,20,0,0) };
        Action close = delegate { overlay.Children.Remove(shade); };
        if (folder != null) {
            string where = folder;
            var open = Btn(T("benchOpenFolder"),delegate { Reveal(where); },"Primary",GlyphOf(0xE838));
            open.Margin = new Thickness(0,0,10,0); actions.Children.Add(open);
        }
        if (complete) {
            var copy = Btn(T("benchCopy"),delegate { Clipboard.SetText(BenchSummary(r,current)); Toast(T("benchCopied"),null,"success"); },"Button",GlyphOf(0xE8C8));
            copy.Margin = new Thickness(0,0,10,0); actions.Children.Add(copy);
        }
        var past = Btn(T("benchHistory"),delegate { close(); ShowBenchHistory(g); },"Ghost",GlyphOf(0xE81C));
        past.Margin = new Thickness(0,0,10,0); actions.Children.Add(past);
        actions.Children.Add(Btn(T("close"),delegate { close(); },"Ghost"));
        stack.Children.Add(actions);
        card.Children.Add(face); FitDialog(card,face,stack,actions);
        shade.Children.Add(card);
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) close(); };
        shade.KeyDown += (s,e) => { if (e.Key == System.Windows.Input.Key.Escape) { close(); e.Handled = true; } };
        overlay.Children.Add(shade);
        Motion.Enter(card,14);
    }
    string BenchTook(double seconds) {
        int s = (int)Math.Round(seconds);
        return T("benchTook",s / 60,(s % 60).ToString("00",locale.Culture));
    }
    void BenchStatus(StackPanel stack,Benchmark.Result r) {
        string title, what = null, saw = null, code = null; bool soft = false;
        string where = r == null || r.FailureZone <= 0 ? T("benchWhereStart") : T(r.FailureWarm ? "benchWhereWarm" : "benchWhereZone",r.FailureZone);
        string kind = r != null ? r.Failure : null;
        if (r == null || (kind == null && r.Overall == null)) {
            title = T("benchNoResults");
            if (r != null && !r.Anchored) what = T("benchNoAnchor");
        } else if (kind == null) { title = T("benchPartial"); soft = true; }
        else if (kind == "plugin") {
            bool inFlight = r.FailureSeconds.HasValue;
            string stop = Benchmark.StopKind(r.FailureCause,inFlight);
            var words = Benchmark.StopText(r.FailureCause,inFlight);
            saw = words[0] != null ? T(words[0]) : null; what = T(words[1]); code = r.FailureCause;
            if (stop == "flight" && r.FreezeMs.HasValue && r.FreezeMs.Value >= 400) {
                title = T("benchFail_freeze",where,(r.FreezeMs.Value / 1000).ToString("0.0",locale.Culture),(r.FreezeAt ?? 0).ToString("0",locale.Culture));
                if (words[1] == "benchAdvice_slow") what = T("benchAdvice_freeze");
            } else if (stop == "setup") title = T("benchFail_setup");
            else title = T("benchFail_stop",where);
        }
        else if (kind == "stalled") {
            string detail = r.FailureDetail;
            if (!new[]{"pictures","flight","transition","warmup","world"}.Contains(detail)) detail = "flight";
            title = T("benchFail_stalled_" + detail,where); what = T("benchWhat_stalled");
        } else if (kind == "cancelled") { title = T("benchFail_cancelled"); what = T("benchWhat_cancelled"); soft = true; }
        else if (kind == "waiting") { title = T("benchWaited"); saw = T(Benchmark.WaitWords(r.FailureDetail)); what = T("benchWaitAfter"); soft = true; }
        else if (kind == "frames") { title = T(r.FailureCause == "generated_unknown" ? "benchFail_generated" : "benchFail_frames"); what = T("benchWhat_frames"); }
        else if (kind == "timing") { title = T("benchFail_timing",where); what = T("benchWhat_freeze"); }
        else if (kind == "hook") {
            title = T("benchHookFailed"); what = T("benchHookCause_" + (r.FailureCause ?? "silent")) + " " + T("benchHookWhat");
        }
        else if (new[]{"save","exited","crashed"}.Contains(kind)) { title = T("benchFail_" + kind,where); what = T("benchWhat_" + kind); }
        else title = T("benchNoResults");
        var t = Text(title,13.5,P(soft ? "Amber" : "Danger"),600); t.Margin = new Thickness(0,0,0,6); stack.Children.Add(t);
        if (saw != null) { var v = Text(saw,13,P("Ink")); v.Margin = new Thickness(0,0,0,4); stack.Children.Add(v); }
        if (what != null) { var w = Text(what,13,P("Ink")); w.Margin = new Thickness(0,0,0,code != null ? 4 : 10); stack.Children.Add(w); }
        if (!string.IsNullOrEmpty(code)) { var c = Text(T("benchStopCode",code),12,P("Muted")); c.Margin = new Thickness(0,0,0,10); stack.Children.Add(c); }
    }
    void BenchQuality(StackPanel stack,Benchmark.Result r) {
        var lines = new List<KeyValuePair<string,string>>();
        lines.Add(new KeyValuePair<string,string>(T(r.Warm ? "benchWarmDone" : "benchColdDone"),"Muted"));
        var o = r.Overall;
        if (o.DriverCores.HasValue && o.DriverCores.Value > Benchmark.DriverWarmCores)
            lines.Add(new KeyValuePair<string,string>(T("benchDriverBusy",o.DriverCores.Value.ToString("0.0",locale.Culture)),"Amber"));
        if (o.BackgroundCpu.HasValue && o.BackgroundCpu.Value > Benchmark.BackgroundLimit)
            lines.Add(new KeyValuePair<string,string>(T("benchPcBusy",o.BackgroundCpu.Value.ToString("0",locale.Culture)),"Amber"));
        foreach (var l in lines) { var t = Text(l.Key,12.5,P(l.Value)); t.Margin = new Thickness(0,0,0,4); stack.Children.Add(t); }
    }
    void BenchComparison(StackPanel stack,List<BenchRecord> history,BenchRecord current) {
        if (current == null || !current.Complete) return;
        string text; string ink = "Ink";
        var comparable = BenchHistory.Comparable(history,current);
        var before = comparable.FirstOrDefault();
        if (before != null) {
            double change = BenchHistory.Change(before.Fps.Value,current.Fps.Value), noise = current.Warm ? BenchHistory.WarmNoise : BenchHistory.ColdNoise;
            string when = locale.BenchDate(before.At), signed = change.ToString("+0.0;-0.0;0.0",locale.Culture);
            text = Math.Abs(change) < noise ? T("benchSame",signed,when,noise.ToString("0",locale.Culture)) : T("benchChange",signed,when);
            var spread = BenchHistory.Spread(new[]{ current }.Concat(comparable));
            if (spread.HasValue && comparable.Count >= 2) text += " · " + T("benchSpread",3,spread.Value.ToString("0.0",locale.Culture));
        } else {
            var last = BenchHistory.LastComplete(history,current);
            if (last != null) {
                var diffs = BenchHistory.Differences(current,last).Select(k => k == "warmup" ? "warmup" : k == "console" ? "console" : k == "pure" ? "overlay" :
                    k == "save" || k == "save_sha256" ? "save" : k == "gpu" || k == "gpu_driver" ? "card" : "graphics").Distinct().Select(k => T("benchDiff_" + k));
                text = T("benchNotComparable",String.Join(", ",diffs)); ink = "Muted";
            } else { text = T("benchFirst"); ink = "Muted"; }
        }
        var t = Text(text,12.5,P(ink),ink == "Ink" ? 600 : 400); t.Margin = new Thickness(0,4,0,4); stack.Children.Add(t);
    }
    string BenchSummary(Benchmark.Result r,BenchRecord current) {
        var o = r.Overall;
        string figures = T("benchCopyLine",o.Fps.ToString("0.0",locale.Culture),o.P95.ToString("0.0",locale.Culture),o.P99.ToString("0.0",locale.Culture),o.Over100,o.Worst.ToString("0",locale.Culture));
        string zones = T("benchCopyZones",String.Join(" · ",r.Zones.Select((z,i) => (i + 1) + " " + (z == null ? "—" : z.Fps.ToString("0.0",locale.Culture)))));
        if (RunMetrics.Enabled) {
            figures = T("benchRendered") + " · " + figures;
            if (o.HasLow1) figures += " · " + T("benchLow1") + " " + o.Low1.ToString("0.0",locale.Culture);
            if (o.Displayed.HasValue && o.Generated > 0) figures += Environment.NewLine + T("benchDisplayed",o.Displayed.Value.ToString("0.0",locale.Culture));
            var details = BenchObservations(r);
            if (details.Length > 0) figures += Environment.NewLine + details;
        }
        return BenchSummaryHead(r.Warm,current) + Environment.NewLine + figures + Environment.NewLine + zones;
    }
    string BenchSummaryHead(bool warm,BenchRecord current) {
        Func<string,string> s = key => current != null ? current.Setting(key) : null;
        var parts = new List<string> { "Kelvaroq " + Product.Version };
        if (s("engine") != null) parts[0] += " (" + s("engine") + ")";
        parts.Add("Benchmark");
        if (RunMetrics.Enabled && current != null) parts.Add(T("benchHistorySettings"));
        if (s("console") != null) parts.Add(s("console") == "series-s" ? "Series S" : "Series X");
        if (s("upscaler") != null) parts.Add(s("upscaler") == "off" ? "TAA" : s("upscaler").ToUpperInvariant() + (s("upscaler_mode") != null ? " " + s("upscaler_mode") : ""));
        if (s("frame_generation") != null) parts.Add(s("frame_generation") == "off" ? "FG off" : "FG " + BenchFgWords(s("frame_generation"),s("frame_multiplier"),s("frame_generator")));
        if (s("ray_tracing") != null) parts.Add("RT " + s("ray_tracing"));
        if (s("gpu") != null) parts.Add(s("gpu") + (s("gpu_driver") != null ? " " + s("gpu_driver") : ""));
        parts.Add(T(warm ? "benchCopyWarm" : "benchCopyCold"));
        return String.Join(" · ",parts);
    }
    FrameworkElement Sparkline(double[] points,Benchmark.Stats z) {
        const double W = 240, H = 36;
        var canvas = new Canvas { Width = W, Height = H, ClipToBounds = true, HorizontalAlignment = HorizontalAlignment.Left };
        canvas.Children.Add(new Border { Width = W, Height = H, Background = P("Field") });
        if (points == null || points.Length < 2 || z == null) return canvas;
        double top = Math.Max(40,Math.Ceiling(z.P99 * 1.25 / 10) * 10);
        Func<double,double> y = ms => H - 2 - Math.Min(ms,top) / top * (H - 4);
        foreach (var mark in new[]{ new KeyValuePair<double,DoubleCollection>(1000.0 / 30,new DoubleCollection{ 4,3 }), new KeyValuePair<double,DoubleCollection>(z.P99,new DoubleCollection{ 1,2 }) }) {
            if (mark.Key >= top) continue;
            canvas.Children.Add(new System.Windows.Shapes.Line { X1 = 0, X2 = W, Y1 = y(mark.Key), Y2 = y(mark.Key), Stroke = P("Faint"), StrokeThickness = 1, StrokeDashArray = mark.Value });
        }
        var line = new System.Windows.Shapes.Polyline { Stroke = P("AccentLine"), StrokeThickness = 1.2, StrokeLineJoin = PenLineJoin.Round };
        for (int i = 0; i < points.Length; i++) line.Points.Add(new Point(i * (W - 1) / (points.Length - 1),y(points[i])));
        canvas.Children.Add(line);
        System.Windows.Automation.AutomationProperties.SetName(canvas,T("benchFrameTimes"));
        return canvas;
    }
    FrameworkElement BenchFigure(string label,string value) {
        var s = new StackPanel();
        s.Children.Add(Text(label,12.5,P("Muted"),500));
        var v = Text(value,24,P("Ink"),600); v.FontFamily = Display; v.Margin = new Thickness(0,4,0,0); s.Children.Add(v);
        return s;
    }

    GpuClocks BenchEnvironmentNow(string folder) {
        var h = CurrentHardware() ?? Hardware.Cached(home);
        var gpu = h != null ? h.Preferred : null;
        var read = Task.Run(() => BenchEnvironment.Snapshot(folder,gpu));
        try {
            if (read.Wait(BenchEnvironment.SnapshotMs)) {
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: environment read before the game" +
                    (read.Result != null ? ", the card's clocks sampled in flight" : ", no clock reader for this card"));
                return read.Result;
            }
        } catch (AggregateException e) {
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: environment not read (" + e.GetBaseException().GetType().Name + ")");
            return null;
        }
        read.ContinueWith(t => { if (t.Status == TaskStatus.RanToCompletion && t.Result != null) t.Result.Dispose(); });
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: environment not read within " + BenchEnvironment.SnapshotMs + " ms");
        return null;
    }
    FrameworkElement BenchEnvBox(BenchEnv e) {
        if (e == null || e.Empty) return null;
        Func<int,string> number = v => v.ToString("N0",locale.Culture);
        Func<int?,int?,int?,string> core = (min,median,max) => T("benchEnvMhz",number(median.Value))
            + (min.HasValue && max.HasValue && min.Value != max.Value ? " (" + number(min.Value) + "–" + number(max.Value) + ")" : "");
        Func<string,string,string> both = (a,b) => a != null && b != null ? a + " · " + b : a ?? b;
        var rows = new List<KeyValuePair<string,string>>();
        if (e.IdleCore.HasValue || e.IdleMemory.HasValue)
            rows.Add(new KeyValuePair<string,string>(T("benchEnvIdle"),both(e.IdleCore.HasValue ? T("benchEnvMhz",number(e.IdleCore.Value)) : null,
                e.IdleMemory.HasValue ? T("benchEnvMemory",number(e.IdleMemory.Value)) : null)));
        if (e.CoreMedian.HasValue || e.MemoryMedian.HasValue)
            rows.Add(new KeyValuePair<string,string>(T("benchEnvLoad"),both(e.CoreMedian.HasValue ? core(e.CoreMin,e.CoreMedian,e.CoreMax) : null,
                e.MemoryMedian.HasValue ? T("benchEnvMemory",number(e.MemoryMedian.Value)) : null)));
        if (e.Plan != null) rows.Add(new KeyValuePair<string,string>(T("benchEnvPlan"),T("benchEnvPlan_" + e.Plan)));
        if (e.Processes.HasValue) rows.Add(new KeyValuePair<string,string>(T("benchEnvProcesses"),number(e.Processes.Value)));
        var stack = new StackPanel();
        stack.Children.Add(Text(T("benchEnv"),13,P("Ink"),600));
        var grid = new Grid { Margin = new Thickness(0,4,0,0) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1,GridUnitType.Star) });
        for (int i = 0; i < rows.Count; i++) {
            grid.RowDefinitions.Add(new RowDefinition());
            var label = Text(rows[i].Key,12.5,P("Muted")); label.Margin = new Thickness(0,3,16,0);
            var value = Text(rows[i].Value,12.5,P("Ink")); value.Margin = new Thickness(0,3,0,0);
            Grid.SetRow(label,i); Grid.SetRow(value,i); Grid.SetColumn(value,1);
            grid.Children.Add(label); grid.Children.Add(value);
        }
        stack.Children.Add(grid);
        return new Border { Child = stack, BorderBrush = P("Edge"), BorderThickness = new Thickness(Tokens.Number("shape.edgeWidth")), Padding = new Thickness(14,10,14,12),
            Margin = new Thickness(0,14,0,0) };
    }
    TextBox RunNoteBox(string text) {
        var field = new TextBox { Style = S("FieldStyle"), Tag = T("benchRunNoteHint"), Text = text ?? "", AcceptsReturn = true, TextWrapping = TextWrapping.Wrap,
            MinHeight = 44, MaxHeight = 96, MaxLength = RunNote.Most, VerticalContentAlignment = VerticalAlignment.Top, VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            Margin = new Thickness(0,6,0,0) };
        System.Windows.Automation.AutomationProperties.SetName(field,T("benchRunNote"));
        return field;
    }
    FrameworkElement RunNoteField() {
        var box = new StackPanel { Margin = new Thickness(0,12,0,0) };
        box.Children.Add(Text(T("benchRunNote"),13.5,P("Ink"),600));
        var field = RunNoteBox(runNoteDraft);
        field.TextChanged += delegate { runNoteDraft = field.Text; };
        box.Children.Add(field);
        return box;
    }
    void KeepRunNote(string folder,string text) {
        try { RunNote.Write(folder,text); }
        catch (Exception e) {
            if (!Diagnostics.Unavailable(e)) throw;
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark run: its note not kept (" + e.GetType().Name + ")");
        }
    }
    FrameworkElement RunNoteEditor(string folder) {
        var box = new StackPanel { Margin = new Thickness(0,16,0,0) };
        var head = new DockPanel();
        var said = Text("",12,P("Muted")); said.Margin = new Thickness(12,0,0,0);
        DockPanel.SetDock(said,Dock.Right); head.Children.Add(said);
        head.Children.Add(Text(T("benchRunNote"),13.5,P("Ink"),600));
        box.Children.Add(head);
        string kept = folder != null ? RunNote.Read(folder) ?? "" : "";
        var field = RunNoteBox(kept);
        box.Children.Add(field);
        if (folder == null) return box;
        var wait = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(700) };
        Action save = delegate {
            wait.Stop();
            string now = RunNote.Bound(field.Text);
            if (now == kept) return;
            try { RunNote.Write(folder,now); kept = now; said.Text = T("benchRunNoteSaved"); said.Foreground = P("Muted"); }
            catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; said.Text = locale.Error(e); said.Foreground = P("Danger"); }
        };
        wait.Tick += delegate { Guard(save); };
        field.TextChanged += delegate { said.Text = ""; wait.Stop(); wait.Start(); };
        field.LostKeyboardFocus += delegate { Guard(save); };
        return box;
    }

    void BenchModCard(Panel panel) {
        if (!demo && !Benchmark.Available) return;
        var card = Card(panel,T("benchModTitle"),T("benchModHint"));
        Row(card,T("benchModName"),BenchBy(demo ? DemoRoute : Benchmark.Current));
    }
}
}
