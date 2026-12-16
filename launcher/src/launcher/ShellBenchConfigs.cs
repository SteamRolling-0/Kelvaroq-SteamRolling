// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed class ConfigsRun {
    internal BenchConfigs.Session Session;
    internal int At;
    internal GameEntry Game;
    internal bool Pure;
}

internal sealed partial class Shell {
    static readonly string[] ConfigsShots = { "bench-configs-start", "bench-configs" };
    ConfigsRun configsRun;
    List<BenchConfig> configsDraft;
    bool configsAllZones;

    sealed class ConfigOption {
        internal string Label, Lock;
        internal Action<BenchConfig> Set;
        internal Func<BenchConfig,bool> Is;
    }

    string ConfigLabel(BenchConfig c,BenchConfig reference) {
        if (c.Current) return T("benchCfgCurrent");
        var parts = new List<string> { UpscalerWords(c) };
        if (c.FrameGeneration != "off") parts.Add(FgWords(c));
        if (reference != null && (c.RayTracing == "off") != (reference.RayTracing == "off")) parts.Add(T("benchSet_ray_tracing") + " " + T(c.RayTracing == "off" ? "off" : "on").ToLowerInvariant());
        if (reference != null && c.Resolution != reference.Resolution) parts.Add(SizeWords(c.Resolution,null));
        return String.Join(" + ",parts);
    }
    string UpscalerWords(BenchConfig c) {
        if (c.Upscaler != "dlss" && c.Upscaler != "fsr") return T("benchCfgNoUpscaler");
        string mode = c.Mode == "custom" && c.Scale.HasValue ? c.Scale.Value.ToString(locale.Culture) + " %" : ModeName(c.Upscaler,c.Mode);
        return (c.Upscaler == "fsr" ? "FSR " : "DLSS ") + mode;
    }
    string FgWords(BenchConfig c) {
        if (c.FrameGeneration == "off") return T("benchFgOff");
        int m = FrameGen.Multiplier(c.FrameGeneration);
        return "FG " + (m > 0 ? m.ToString(locale.Culture) + "×" : c.FrameGeneration) + (c.Generator == "fsr" ? " FSR" : c.Generator == "dlss" ? " DLSS" : "");
    }
    string SizeWords(string size,string screen,int[] unchosen = null) {
        if (size == null) return unchosen == null ? M("menu.hint.default") : M("menu.hint.default") + " · " + unchosen[0] + " × " + unchosen[1];
        return size == screen ? T("benchCfgScreen",size.Replace("x"," × ")) : size.Replace("x"," × ");
    }
    string BenchConfigsProgress(BenchRun run) {
        var s = run.Configs.Session;
        var c = run.Config >= 1 && run.Config <= s.Configs.Count ? s.Configs[run.Config - 1] : null;
        return T("benchCfgProgress",run.Config,s.Configs.Count,c == null ? "" : ConfigLabel(c,s.Configs[0]));
    }

    List<ConfigOption> UpscalerOptions(bool dlss,bool fsr,int[] output) {
        var list = new List<ConfigOption>();
        string dlaaHeld = GraphicsSettings.DlaaOffered(output[0],output[1]) ? null : DlaaHeld(output);
        string[] modes = { "quality", "balanced", "performance", "ultra_performance" };
        foreach (var name in new[]{ "dlss", "fsr" }) {
            string up = name;
            string locked = up == "dlss" ? (dlss ? null : T("upscalerMenuNoDlss")) : (fsr ? null : T("fgFsrSoon"));
            foreach (var m in modes) {
                string mode = m;
                list.Add(new ConfigOption { Label = up.ToUpperInvariant() + " " + DlssName(mode), Lock = locked,
                    Set = c => { c.Upscaler = up; c.Mode = mode; c.Scale = null; }, Is = c => c.Upscaler == up && c.Mode == mode });
            }
            if (up == "dlss")
                list.Add(new ConfigOption { Label = "DLSS DLAA", Lock = locked ?? dlaaHeld,
                    Set = c => { c.Upscaler = "dlss"; c.Mode = "dlaa"; c.Scale = null; }, Is = c => c.Upscaler == "dlss" && c.Mode == "dlaa" });
        }
        list.Add(new ConfigOption { Label = T("benchCfgNoUpscaler"), Set = c => { c.Upscaler = "off"; }, Is = c => c.Upscaler != "dlss" && c.Upscaler != "fsr" });
        return list;
    }
    List<ConfigOption> FgOptions(FrameGen offer) {
        var list = new List<ConfigOption> { new ConfigOption { Label = T("benchFgOff"), Set = c => { c.FrameGeneration = "off"; c.Generator = null; }, Is = c => c.FrameGeneration == "off" } };
        foreach (var pair in new[]{ new[]{"dlss","2x"}, new[]{"dlss","3x"}, new[]{"dlss","4x"}, new[]{"fsr","2x"} }) {
            string gen = pair[0], choice = pair[1];
            string key = offer != null ? offer.Locked(choice,gen) : null;
            bool experimental = offer != null ? offer.ExperimentalOn(choice,gen) : FrameGen.Experimental(choice);
            list.Add(new ConfigOption { Label = FgWords(new BenchConfig { FrameGeneration = choice, Generator = gen }) + (experimental ? " (" + T("fgExperimental") + ")" : ""),
                Lock = key != null ? T(key) : null,
                Set = c => { c.FrameGeneration = choice; c.Generator = gen; }, Is = c => c.FrameGeneration == choice && (c.Generator ?? "dlss") == gen });
        }
        return list;
    }
    List<ConfigOption> RayTracingOptions(BenchConfig reference) {
        var gpu = hardware == null ? null : hardware.Preferred;
        bool dxr = demo || gpu == null || gpu.Dxr11;
        string on = reference.RayTracing != null && reference.RayTracing != "off" ? reference.RayTracing : "dxr";
        return new List<ConfigOption> {
            new ConfigOption { Label = T("on"), Lock = dxr ? null : T("rtNoDxr"), Set = c => { c.RayTracing = on; }, Is = c => c.RayTracing != "off" },
            new ConfigOption { Label = T("off"), Set = c => { c.RayTracing = "off"; }, Is = c => c.RayTracing == "off" } };
    }
    List<ConfigOption> OutputOptions(string screen,string console,int[] unchosen) {
        return BenchConfigs.Sizes(screen).Select(s => { string size = s; return new ConfigOption { Label = SizeWords(size,screen,unchosen),
            Lock = OutputShapes.Untested(console,size) == null ? null : GameMenu.Format(M("resolution.untested"),ConsoleName(OutputShapes.Untested(console,size))),
            Set = c => { c.Resolution = size; }, Is = c => c.Resolution == size }; }).ToList();
    }
    ComboBox ConfigList(string name,List<ConfigOption> options,BenchConfig c,Action changed) {
        var box = new ComboBox { MinWidth = 120, HorizontalAlignment = HorizontalAlignment.Stretch, Margin = new Thickness(0,0,10,0) };
        int selected = -1;
        for (int i = 0; i < options.Count; i++) {
            var o = options[i];
            var item = new ComboBoxItem { Content = o.Label, IsEnabled = o.Lock == null };
            if (o.Lock != null) { item.ToolTip = o.Lock; ToolTipService.SetShowOnDisabled(item,true); }
            box.Items.Add(item);
            if (selected < 0 && o.Is(c)) selected = i;
        }
        box.SelectedIndex = selected;
        AutomationProperties.SetName(box,name);
        box.SelectionChanged += delegate { if (box.SelectedIndex >= 0) Guard(delegate { options[box.SelectedIndex].Set(c); changed(); }); };
        return box;
    }

    void ShowBenchConfigsStart(GameEntry g) {
        if (!demo && (working || !Benchmark.Available || !Benchmark.Supports(g))) return;
        StackPanel stack; Action close;
        BenchSheet(940,out stack,out close);
        stack.Children.Add(Heading(T("benchCfgTitle"),21,P("Ink")));
        var lead = Text(T("benchCfgLead"),12.5,P("Muted")); lead.Margin = new Thickness(0,4,0,16); stack.Children.Add(lead);
        var mine = demo ? (demoGraphics ?? GraphicsSettings.Defaults()) : GraphicsSettings.LoadFile(GraphicsSettings.PathIn(TitleHome(g)));
        var reference = BenchConfig.Of(mine,true);
        bool nvidia = NvidiaCard();
        bool dlss = nvidia && (demo || Engine.HasDlss(Engine.Folder)), fsr = demo || Engine.HasFsr(Engine.Folder);
        string screen = BenchConfigs.ScreenSize(demo ? Displays.Sample() : Displays.Read()), sizeConsole = mine.ConsoleRequest ?? prefs.console;
        var monitor = GameMonitor(mine);
        int[] unchosen = OutputShapes.ScreenFit(sizeConsole,monitor != null ? monitor.Width : 0,monitor != null ? monitor.Height : 0);
        if (configsDraft == null || configsDraft.Count < BenchConfigs.Least || configsDraft[0].Key != reference.Key) {
            var second = reference.Copy();
            second.Upscaler = dlss || !fsr ? "dlss" : "fsr";
            second.Mode = reference.Mode == "performance" && reference.Upscaler == second.Upscaler ? "quality" : "performance";
            configsDraft = new List<BenchConfig> { reference, second };
            if (demo) { var third = reference.Copy(); third.FrameGeneration = "2x"; third.Generator = "dlss"; configsDraft.Add(third); }
        } else configsDraft[0] = reference;
        var offer = Offered(fsr,mine);
        RevalidateConfigs(configsDraft,offer);
        var lists = new[]{
            new KeyValuePair<string,List<ConfigOption>>(T("benchSet_upscaler"),UpscalerOptions(dlss,fsr,OutputOf(mine))),
            new KeyValuePair<string,List<ConfigOption>>(T("benchSet_frame_generation"),FgOptions(offer)),
            new KeyValuePair<string,List<ConfigOption>>(T("benchSet_ray_tracing"),RayTracingOptions(reference)),
            new KeyValuePair<string,List<ConfigOption>>(T("benchCfgOutput"),OutputOptions(screen,sizeConsole,unchosen)) };
        var table = new ContentControl();
        stack.Children.Add(table);
        var same = Text(T("benchCfgSame"),12.5,P("Amber")); same.Margin = new Thickness(0,8,0,0); stack.Children.Add(same);
        var zones = new DockPanel { Margin = new Thickness(0,16,0,0) };
        TextBlock duration = Text("",13,P("Ink"),600);
        Button go = null;
        Action check = delegate {
            var timing = demo ? new Benchmark.Timing() : BenchHistory.Timing(BenchHistory.Load(Benchmark.Runs(home)));
            int minutes = Math.Max(1,(int)Math.Round(BenchConfigs.Estimate(configsDraft.Count,configsAllZones ? BenchConfigs.AllZones : BenchConfigs.ShortZones,timing) / 60.0));
            duration.Text = T("benchDuration",minutes);
            bool twice = configsDraft.Select(c => c.Key).Distinct().Count() < configsDraft.Count;
            same.Visibility = twice ? Visibility.Visible : Visibility.Collapsed;
            if (go != null) go.IsEnabled = !twice;
        };
        Action render = null;
        render = delegate {
            var grid = new Grid();
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(170) });
            for (int k = 0; k < configsDraft.Count; k++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1,GridUnitType.Star) });
            if (configsDraft.Count < BenchConfigs.Most) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            for (int r = 0; r <= lists.Length; r++) grid.RowDefinitions.Add(new RowDefinition());
            for (int k = 0; k < configsDraft.Count; k++) {
                int at = k;
                var head = new DockPanel { Margin = new Thickness(0,0,10,8) };
                if (k > 0 && configsDraft.Count > BenchConfigs.Least) {
                    var remove = Btn("",delegate { configsDraft.RemoveAt(at); render(); check(); },"Ghost",GlyphOf(0xE711));
                    remove.ToolTip = T("benchCfgRemove"); AutomationProperties.SetName(remove,T("benchCfgRemove")); remove.Padding = new Thickness(6,2,6,2);
                    DockPanel.SetDock(remove,Dock.Right); head.Children.Add(remove);
                }
                var name = Text(k == 0 ? T("benchCfgCurrent") : T("benchCfgColumn",k + 1),13,P(k == 0 ? "Muted" : "Ink"),600); name.VerticalAlignment = VerticalAlignment.Center;
                head.Children.Add(name);
                Grid.SetColumn(head,k + 1); grid.Children.Add(head);
            }
            if (configsDraft.Count < BenchConfigs.Most) {
                var add = Btn(T("benchCfgAdd"),delegate {
                    var next = configsDraft[configsDraft.Count - 1].Copy();
                    configsDraft.Add(next); render(); check();
                },"Ghost",GlyphOf(0xE710));
                add.VerticalAlignment = VerticalAlignment.Top; Grid.SetColumn(add,configsDraft.Count + 1); Grid.SetRowSpan(add,2); grid.Children.Add(add);
            }
            for (int r = 0; r < lists.Length; r++) {
                var label = Text(lists[r].Key,13,P("Ink"),600); label.VerticalAlignment = VerticalAlignment.Center; label.Margin = new Thickness(0,6,12,6);
                Grid.SetRow(label,r + 1); grid.Children.Add(label);
                for (int k = 0; k < configsDraft.Count; k++) {
                    var c = configsDraft[k];
                    FrameworkElement cell;
                    if (k == 0) {
                        string said = r == 0 ? UpscalerWords(c) : r == 1 ? FgWords(c) : r == 2 ? T(c.RayTracing == "off" ? "off" : "on") : SizeWords(c.Resolution,screen,unchosen);
                        var t = Text(said,13,P("Muted")); t.VerticalAlignment = VerticalAlignment.Center; t.TextTrimming = TextTrimming.CharacterEllipsis;
                        t.Margin = new Thickness(0,6,10,6); cell = t;
                    } else {
                        var box = ConfigList(lists[r].Key + " · " + T("benchCfgColumn",k + 1),lists[r].Value,c,check);
                        box.Margin = new Thickness(0,4,10,4); cell = box;
                    }
                    Grid.SetRow(cell,r + 1); Grid.SetColumn(cell,k + 1); grid.Children.Add(cell);
                }
            }
            table.Content = grid;
        };
        render();
        var zoneChoice = Segmented(T("benchCfgZones"),new[]{ T("benchCfgZonesShort"), T("benchCfgZonesAll",BenchConfigs.AllZones.Length) },configsAllZones ? 1 : 0,i => { configsAllZones = i == 1; check(); });
        ((FrameworkElement)zoneChoice).VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(zoneChoice,Dock.Right); zones.Children.Add(zoneChoice);
        var zoneWords = new StackPanel { Margin = new Thickness(0,0,16,0) };
        zoneWords.Children.Add(Text(T("benchCfgZones"),13.5,P("Ink"),600));
        var zoneHint = Text(T("benchCfgZonesHint"),12.5,P("Muted")); zoneHint.Margin = new Thickness(0,3,0,0); zoneWords.Children.Add(zoneHint);
        zones.Children.Add(zoneWords);
        stack.Children.Add(zones);
        stack.Children.Add(RunNoteField());
        duration.Margin = new Thickness(0,14,0,0); stack.Children.Add(duration);
        var actions = new WrapPanel { Margin = new Thickness(0,20,0,0) };
        go = Btn(T("benchCfgStart"),delegate {
            close();
            StartConfigs(g,configsDraft.ToList(),configsAllZones ? BenchConfigs.AllZones : BenchConfigs.ShortZones);
        },"Primary",GlyphOf(0xEC4A));
        go.Margin = new Thickness(0,0,10,0); actions.Children.Add(go);
        actions.Children.Add(Btn(T("back"),delegate { close(); ShowBenchStart(g); },"Ghost"));
        stack.Children.Add(actions);
        check();
        var powered = Text(T("benchCredit"),11.5,P("Faint")); powered.Margin = new Thickness(0,16,0,0); stack.Children.Add(powered);
    }

    void StartConfigs(GameEntry g,List<BenchConfig> configs,int[] zones) {
        if (demo) { ShowBenchConfigs(g,null,DemoConfigs(),DemoConfigsResults()); return; }
        if (working || configs.Count < BenchConfigs.Least) return;
        try {
            string folder = Path.Combine(Benchmark.Runs(home),DateTime.UtcNow.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture));
            Directory.CreateDirectory(folder);
            RevalidateConfigs(configs,ConfigsOffer(g));
            var s = new BenchConfigs.Session { Folder = folder, Zones = zones, Started = DateTime.UtcNow };
            for (int i = 0; i < configs.Count && i < BenchConfigs.Most; i++) s.Configs.Add(configs[i].Copy(i == 0));
            BenchConfigs.Save(s);
            KeepRunNote(folder,runNoteDraft);
            configsRun = new ConfigsRun { Session = s, Game = g, Pure = prefs.benchPure };
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark comparison of settings: " + Product.Shown(folder) + ", " + s.Configs.Count + " configurations, zones "
                + String.Join(",",zones.Select(z => z.ToString(CultureInfo.InvariantCulture))) + ": " + String.Join(" | ",s.Configs.Select(c => c.Key)));
        } catch (Exception e) {
            if (!Diagnostics.Unavailable(e)) throw;
            Toast(T("benchFailedTitle"),locale.Error(e),"error");
            configsRun = null;
            return;
        }
        NextConfig();
    }
    FrameGen ConfigsOffer(GameEntry g) {
        var mine = demo ? (demoGraphics ?? GraphicsSettings.Defaults()) : GraphicsSettings.LoadFile(GraphicsSettings.PathIn(TitleHome(g)));
        return Offered(demo || Engine.HasFsr(Engine.Folder),mine);
    }
    void RevalidateConfigs(List<BenchConfig> configs,FrameGen offer) {
        if (offer == null) return;
        var changed = BenchConfigs.Revalidate(configs,(choice,generator) => offer.Locked(choice,generator));
        if (changed.Count == 0) return;
        var words = changed.Select(c => T("benchCfgFgLoweredOne",c.Key + 1,FgWords(c.Value),FgWords(configs[c.Key]))).ToList();
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark comparison: frame generation lowered, " + String.Join(" | ",words));
        Toast(T("benchCfgFgLowered"),String.Join("\n",words),"info");
    }
    void NextConfig() {
        var run = configsRun;
        if (run == null) return;
        var s = run.Session;
        if (run.At >= s.Configs.Count) { EndConfigs(null); return; }
        int k = run.At + 1;
        string folder = BenchConfigs.ConfigFolder(s.Folder,k), graphics;
        try { graphics = BenchConfigs.WriteGraphics(GraphicsSettings.PathIn(TitleHome(run.Game)),folder,s.Configs[k - 1]); }
        catch (Exception e) {
            if (!(e is Problem || Diagnostics.Unavailable(e))) throw;
            Toast(T("benchFailedTitle"),locale.Error(e),"error");
            EndConfigs("stopped");
            return;
        }
        var bench = PrepareBench(run.Game,run.Pure,false,1,folder,BenchConfigs.Plan(s.Zones),graphics,k,s.Configs.Count);
        if (bench == null) { EndConfigs("stopped"); return; }
        bench.Configs = run; bench.Config = k;
        run.At = k; s.Begun = k;
        try { BenchConfigs.Save(s); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark comparison: configuration " + k + "/" + s.Configs.Count + " (" + s.Configs[k - 1].Key + ") in a game of its own");
        Launch(run.Game,true,bench);
    }
    void ConfigDone(GameEntry g,BenchRun bench,Benchmark.Result result) {
        var run = bench.Configs;
        BenchConfigs.KeepEngineFiles(bench.Folder,TitleHome(g));
        try { string log = Path.Combine(home,"session.log"); if (File.Exists(log)) File.Copy(log,Path.Combine(bench.Folder,"session.log"),true); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (run != configsRun) return;
        bool crashed = !bench.Stopped && ExitStatus != 0 && !stoppedByPlayer;
        bool measured = result != null && result.Overall != null && (result.Status == "complete" || !crashed);
        string why = stoppedByPlayer ? "cancelled" : measured ? null : crashed ? "crashed" : "stopped";
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark comparison: configuration " + bench.Config + " " + (result != null ? result.Status : "without results") + (why != null ? ", comparison ended (" + why + ")" : ""));
        if (why != null || run.At >= run.Session.Configs.Count) { EndConfigs(why); return; }
        var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(3) };
        timer.Tick += delegate {
            if (configsRun != run) { timer.Stop(); return; }
            if (working || playing) return;
            timer.Stop();
            Guard(NextConfig);
        };
        timer.Start();
    }
    void EndConfigs(string why) {
        var run = configsRun; configsRun = null;
        if (run == null) return;
        run.Session.Ended = why;
        try { BenchConfigs.Save(run.Session); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        ShowBenchConfigs(run.Game,run.Session.Folder);
    }

    void ShowBenchConfigs(GameEntry g,string folder) {
        BenchConfigs.Session s = null;
        var results = new List<Benchmark.Result>();
        try {
            s = BenchConfigs.Read(folder);
            if (s != null)
                for (int k = 1; k <= s.Configs.Count; k++) {
                    var doc = Benchmark.ReadJson(Path.Combine(BenchConfigs.ConfigFolder(folder,k),"results.json"));
                    results.Add(doc != null && doc.Get("format") as string == "kelvaroq-virage-results" ? Benchmark.ResultOf(doc,0,0) : null);
                }
        } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is FormatException || e is InvalidCastException || e is OverflowException)) throw; }
        ShowBenchConfigs(g,folder,s,results);
    }
    void ShowBenchConfigs(GameEntry g,string folder,BenchConfigs.Session s,List<Benchmark.Result> results) {
        StackPanel stack; Action close;
        BenchSheet(940,out stack,out close);
        stack.Children.Add(Heading(T("benchCfgResults"),21,P("Ink")));
        var by = Text(BenchBy(demo ? DemoRoute : folder == null ? Benchmark.Builtin : Benchmark.RouteOf(BenchConfigs.ConfigFolder(folder,1))),12.5,P("Muted")); by.Margin = new Thickness(0,4,0,14); stack.Children.Add(by);
        if (s == null) {
            var none = Text(T("benchNoResults"),13.5,P("Danger"),600); none.Margin = new Thickness(0,0,0,10); stack.Children.Add(none);
        } else {
            var rows = BenchConfigs.Table(s,results);
            int done = rows.Count(r => r.Complete);
            var head = Text(T("benchCfgDone",done,s.Configs.Count,String.Join(", ",s.Zones.Select(z => z.ToString(locale.Culture)))),13.5,P(done == s.Configs.Count ? "Ink" : done > 0 ? "Amber" : "Danger"),600);
            head.Margin = new Thickness(0,0,0,6); stack.Children.Add(head);
            if (s.Ended != null) { var ended = Text(T("benchCfgEnded_" + s.Ended),12.5,P("Amber")); ended.Margin = new Thickness(0,0,0,6); stack.Children.Add(ended); }
            bool generating = rows.Any(r => r.Complete && r.Settings.FrameGeneration != "off" && r.Result.Overall.Displayed.HasValue);
            var grid = new Grid { Margin = new Thickness(0,10,0,0) };
            var widths = new List<double> { 2.4, 0.9, 0.8, 0.8, 0.7, 0.9 };
            if (generating) widths.Add(0.9);
            foreach (var w in widths) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(w,GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var heads = new List<string> { T("benchCfgHead"), T("benchFps"), T("benchLow1"), "p99", T("benchOverHead"), T("benchChangeHead") };
            if (generating) heads.Add(T("benchCfgShownHead"));
            heads.Add("");
            grid.RowDefinitions.Add(new RowDefinition());
            for (int c = 0; c < heads.Count; c++) {
                var h = Text(heads[c],12.5,P("Muted"),600); h.TextAlignment = c > 0 ? TextAlignment.Right : TextAlignment.Left; h.Margin = new Thickness(0,0,12,4);
                Grid.SetColumn(h,c); grid.Children.Add(h);
            }
            foreach (var row in rows) {
                var r = row;
                grid.RowDefinitions.Add(new RowDefinition());
                int at = grid.RowDefinitions.Count - 1;
                var o = r.Complete ? r.Result.Overall : null;
                var cells = new List<TextBlock>();
                Action<string,string,int,bool> cell = (text,ink,column,strong) => {
                    var t = Text(text,13.5,P(ink),strong ? 600 : 400); t.Margin = new Thickness(0,8,12,0); t.VerticalAlignment = VerticalAlignment.Center;
                    t.TextAlignment = column > 0 ? TextAlignment.Right : TextAlignment.Left; t.TextTrimming = TextTrimming.CharacterEllipsis;
                    Grid.SetColumn(t,column); Grid.SetRow(t,at); grid.Children.Add(t); cells.Add(t);
                };
                string name = ConfigLabel(r.Settings,s.Configs[0]);
                cell(name,"Ink",0,r.Config == 1);
                cells[0].ToolTip = name;
                cell(o != null ? o.Fps.ToString("0.0",locale.Culture) : "—",r.Best ? "Teal" : o != null ? "Ink" : "Muted",1,r.Best);
                cell(o != null ? o.Low1.ToString("0.0",locale.Culture) : "—",o != null ? "Ink" : "Muted",2,false);
                cell(o != null ? o.P99.ToString("0.0",locale.Culture) + " ms" : "—",o != null ? "Ink" : "Muted",3,false);
                cell(o != null ? o.Over100.ToString(locale.Culture) : "—",o != null ? "Ink" : "Muted",4,false);
                if (r.Config == 1) cell(o != null ? T("benchCfgReference") : "—","Muted",5,false);
                else if (r.Change.HasValue) cell(r.Even ? "≈" : r.Change.Value.ToString("+0.0;-0.0;0.0",locale.Culture) + " %",r.Even ? "Muted" : r.Change.Value > 0 ? "Teal" : "Danger",5,!r.Even);
                else if (!r.Complete) {
                    var badge = r.Result == null ? BenchBadge(T("benchRunNotRun"),"Field","Faint") : r.Result.Failure == "crashed" ? BenchBadge(T("benchOutcome_crash"),"DangerSoft","Danger")
                        : BenchBadge(T("benchOutcome_interrupted"),"AmberSoft","Amber");
                    badge.HorizontalAlignment = HorizontalAlignment.Right; badge.Margin = new Thickness(0,8,12,0); Grid.SetColumn(badge,5); Grid.SetRow(badge,at); grid.Children.Add(badge);
                } else cell("—","Muted",5,false);
                int last = 6;
                if (generating) { cell(o != null && o.Displayed.HasValue && r.Settings.FrameGeneration != "off" ? o.Displayed.Value.ToString("0.0",locale.Culture) : "—","Muted",6,false); last = 7; }
                if (r.Config > 1 && r.Complete && folder != null) {
                    BenchConfig chosen = r.Settings;
                    Button apply = null;
                    apply = Btn(T("benchCfgApply"),delegate { ApplyConfig(g,chosen,apply,ConfigLabel(chosen,s.Configs[0])); },"Ghost",GlyphOf(0xE73E));
                    apply.HorizontalAlignment = HorizontalAlignment.Right; apply.Margin = new Thickness(0,4,0,0); apply.Padding = new Thickness(8,2,8,2);
                    Grid.SetColumn(apply,last); Grid.SetRow(apply,at); grid.Children.Add(apply);
                }
                if (r.Result != null && folder != null && !demo) {
                    string own = BenchConfigs.ConfigFolder(folder,r.Config);
                    foreach (var t in cells) {
                        t.Cursor = System.Windows.Input.Cursors.Hand;
                        t.MouseLeftButtonUp += delegate { var record = BenchHistory.Read(own); if (record == null) return; close(); ShowBenchDetail(g,record); };
                    }
                }
            }
            stack.Children.Add(grid);
            var how = Text(T("benchCfgRanked") + (generating ? " " + T("benchCfgRankedFg") : ""),12.5,P("Muted")); how.Margin = new Thickness(0,12,0,0); stack.Children.Add(how);
        }
        string noteHome = folder != null && !demo ? RunNote.Home(folder) : null;
        stack.Children.Add(RunNoteEditor(noteHome));
        var actions = new WrapPanel { Margin = new Thickness(0,20,0,0) };
        if (folder != null) {
            string where = folder;
            var open = Btn(T("benchOpenFolder"),delegate { Reveal(where); },"Primary",GlyphOf(0xE838));
            open.Margin = new Thickness(0,0,10,0); actions.Children.Add(open);
        }
        var past = Btn(T("benchHistory"),delegate { close(); ShowBenchHistory(g); },"Ghost",GlyphOf(0xE81C));
        past.Margin = new Thickness(0,0,10,0); actions.Children.Add(past);
        actions.Children.Add(Btn(T("close"),delegate { close(); },"Ghost"));
        stack.Children.Add(actions);
        var powered = Text(T("benchCredit"),11.5,P("Faint")); powered.Margin = new Thickness(0,16,0,0); stack.Children.Add(powered);
    }
    void ApplyConfig(GameEntry g,BenchConfig c,Button button,string label) {
        if (demo) return;
        try {
            string where = TitleHome(g);
            var mine = GraphicsSettings.Ensure(where,prefs.language);
            c.Copy().ApplyTo(mine);
            try { mine.Save(where,"launcher"); } finally { SharedWritten(); }
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark comparison: configuration applied to the player's settings (" + c.Key + ")");
            if (button != null) button.IsEnabled = false;
            Toast(T("benchCfgApplied"),label,"success");
        } catch (Exception e) {
            if (!(e is Problem || Diagnostics.Unavailable(e))) throw;
            Toast(T("graphicsNotSaved"),locale.Error(e),"error");
        }
    }

    static BenchConfigs.Session DemoConfigs() {
        var s = new BenchConfigs.Session { Folder = @"%APPDATA%\Kelvaroq\benchmarks\20261207-210000", Started = new DateTime(2026,12,7,21,0,0,DateTimeKind.Utc), Begun = 3 };
        s.Configs.Add(new BenchConfig { Current = true, Upscaler = "dlss", Mode = "quality", RayTracing = "dxr" });
        s.Configs.Add(new BenchConfig { Upscaler = "dlss", Mode = "performance", RayTracing = "dxr" });
        s.Configs.Add(new BenchConfig { Upscaler = "dlss", Mode = "quality", FrameGeneration = "2x", Generator = "dlss", RayTracing = "dxr" });
        return s;
    }
    static List<Benchmark.Result> DemoConfigsResults() {
        var list = new List<Benchmark.Result>();
        foreach (var f in new[]{ new[]{ 59.4, 0 }, new[]{ 66.5, 0 }, new[]{ 58.6, 115.9 } }) {
            var r = DemoResult();
            double scale = f[0] / r.Overall.Fps;
            r.Overall.Fps = f[0]; r.Overall.Low1 = Math.Round(r.Overall.Low1 * scale,1); r.Overall.P99 = Math.Round(r.Overall.P99 / scale,1); r.Overall.Displayed = f[1] > 0 ? (double?)f[1] : null;
            r.Measured = 2;
            list.Add(r);
        }
        return list;
    }
}
}
