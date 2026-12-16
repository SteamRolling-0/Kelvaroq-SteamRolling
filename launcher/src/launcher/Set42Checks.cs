// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading;

namespace Kelvaroq {
internal static class Set42Checks {
    static void Need(bool ok,string suite,string what) { if (!ok) throw new InvalidOperationException(suite + ": " + what); }
    static Dictionary<string,object> Disk(string path) { return Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path)); }
    static string Words(IEnumerable values) { return String.Join(",",values.Cast<object>().Select(v => Convert.ToString(v,CultureInfo.InvariantCulture))); }
    static GraphicsSettings FileWith(string path,Dictionary<string,object> fields) {
        var all = new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version} };
        foreach (var pair in fields) all[pair.Key] = pair.Value;
        File.WriteAllText(path,Files.Json.Serialize(all));
        return GraphicsSettings.LoadFile(path);
    }

    internal static void Keys(string root) {
        const string S = "set42Keys";
        string dir = Path.Combine(root,"set42-keys"); Directory.CreateDirectory(dir);
        string path = GraphicsSettings.PathIn(dir);

        var keys = (Dictionary<string,object>)SettingsContractChecks.Contract()["keys"];
        var lists = new Dictionary<string,object[]> {
            {"process_priority",GraphicsSettings.ProcessPriorities}, {"cpu_placement",GraphicsSettings.CpuPlacements},
            {"efficient_cores",GraphicsSettings.EfficientCoreUses}, {"pipeline_workers",GraphicsSettings.PipelineWorkerCounts.Cast<object>().ToArray()} };
        var defaults = new Dictionary<string,object> { {"process_priority","normal"}, {"cpu_placement","fast"}, {"efficient_cores","pipelines"}, {"pipeline_workers",0}, {"keep_awake",true} };
        var clocks = new Dictionary<string,string> { {"process_priority","live"}, {"cpu_placement","next_start"}, {"efficient_cores","next_start"},
            {"pipeline_workers","next_start"}, {"keep_awake","next_start"} };
        Need(Shell.PerformanceKeys.SequenceEqual(new[]{"process_priority","cpu_placement","efficient_cores","pipeline_workers","keep_awake"}),S,"the five switches");
        foreach (string key in Shell.PerformanceKeys) {
            var spec = keys.Get(key) as Dictionary<string,object>;
            Need(spec != null,S,key + " in the contract");
            Need(spec.Get("effect") as string == clocks[key] && GraphicsSettings.Effects[key] == clocks[key]
                && Shell.When(key) == (clocks[key] == "live" ? "live" : "next"),S,key + ": " + clocks[key]);
            Need(spec.Get("label") as string == Shell.PerformanceLabels[key],S,key + ": its label " + Shell.PerformanceLabels[key]);
            Need(Words(new[]{spec.Get("default")}) == Words(new[]{defaults[key]}),S,key + ": its default");
            if (key == "keep_awake") Need(spec.Get("type") as string == "bool" && !spec.ContainsKey("values"),S,"keep_awake: on or off");
            else Need(Words((ArrayList)spec["values"]) == Words(lists[key]) && Words(new[]{lists[key][0]}) == Words(new[]{defaults[key]}),S,key + ": " + Words(lists[key]) + " in the contract's order, its default first");
        }
        Need(((Dictionary<string,object>)keys[MfgUnlocker.Field]).Get("label") as string == "menu.mfg_unlocker",S,"MFG Unlocker's label");
        var menuKeys = new List<string> { "menu.mfg_unlocker", "menu.mfg_unlocker.help", "menu.status.forced", "off" };
        foreach (string key in Shell.PerformanceKeys) { menuKeys.Add(Shell.PerformanceLabels[key]); menuKeys.Add(Shell.PerformanceLabels[key] + ".help"); }
        menuKeys.AddRange(GraphicsSettings.ProcessPriorities.Select(w => "menu.priority." + w));
        menuKeys.AddRange(GraphicsSettings.CpuPlacements.Select(w => "menu.cores." + w));
        menuKeys.AddRange(GraphicsSettings.EfficientCoreUses.Where(w => w != "off").Select(w => "menu.ecores." + w));
        menuKeys.Add("menu.pipeline_workers.auto");
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            var lacks = menuKeys.Where(k => !menu.ContainsKey(k) || String.IsNullOrWhiteSpace(menu[k])).ToList();
            Need(lacks.Count == 0,S,code + ": F10's texts (" + String.Join(",",lacks) + ")");
            Need(new Locale(code).T("performanceGroup").Length > 0,S,code + ": the group's intertitle");
        }

        var none = FileWith(path,new Dictionary<string,object>());
        Need(none.ProcessPriority == "normal" && none.CpuPlacement == "fast" && none.EfficientCores == "pipelines" && none.PipelineWorkers == 0 && none.KeepAwake
            && none.Refused.Count == 0,S,"no key: the defaults, nothing refused");
        foreach (var pair in lists)
            foreach (object v in pair.Value) {
                var g = FileWith(path,new Dictionary<string,object> { {pair.Key,v} });
                Need(g.Refused.Count == 0 && Words(new[]{g.InForce(pair.Key)}) == Words(new[]{v}),S,pair.Key + " = " + Words(new[]{v}) + " taken");
            }
        var loose = FileWith(path,new Dictionary<string,object> { {"process_priority"," Above_Normal "}, {"cpu_placement","FREE"}, {"efficient_cores"," all"} });
        Need(loose.Refused.Count == 0 && loose.ProcessPriority == "above_normal" && loose.CpuPlacement == "free" && loose.EfficientCores == "all",S,"another case, spaces around: the words");
        var off = FileWith(path,new Dictionary<string,object> { {"keep_awake",false} });
        Need(!off.KeepAwake && off.Refused.Count == 0,S,"keep_awake false");
        foreach (var bad in new Dictionary<string,object[]> {
                {"process_priority",new object[]{"high","realtime","",1,true,null}}, {"cpu_placement",new object[]{"pcores","fast cores",0,null}},
                {"efficient_cores",new object[]{"some","none",false,null}}, {"pipeline_workers",new object[]{3,8,-1,1.5,"2",true,null}},
                {"keep_awake",new object[]{"no","false",0,1,null}} })
            foreach (object v in bad.Value) {
                var g = FileWith(path,new Dictionary<string,object> { {bad.Key,v} });
                Need(g.Refused.SequenceEqual(new[]{bad.Key}) && Words(new[]{g.InForce(bad.Key)}) == Words(new[]{defaults[bad.Key]}),
                    S,bad.Key + " = " + (v == null ? "null" : Files.Json.Serialize(v)) + ": refused, read at the default (" + String.Join(",",g.Refused) + ")");
            }

        FileWith(path,new Dictionary<string,object> { {"future_key",7}, {"upscaler","fsr"} });
        var mine = GraphicsSettings.LoadFile(path);
        Shell.SetPerformance(mine,"process_priority",1); Shell.SetPerformance(mine,"cpu_placement",2); Shell.SetPerformance(mine,"efficient_cores",2);
        Shell.SetPerformance(mine,"pipeline_workers",2); Shell.SetPerformance(mine,"keep_awake",0);
        var f10 = Disk(path); f10["upscaler"] = "xess"; f10["updated_by"] = "overlay"; Files.WriteAtomic(path,Files.Json.Serialize(f10));
        mine.Save(dir,"launcher");
        var disk = Disk(path);
        Need(disk.Get("process_priority") as string == "above_normal" && disk.Get("cpu_placement") as string == "free" && disk.Get("efficient_cores") as string == "off",S,"the words written");
        Need(disk.Get("pipeline_workers") is int && (int)disk["pipeline_workers"] == 2,S,"pipeline_workers a whole number (" + Files.Json.Serialize(disk.Get("pipeline_workers")) + ")");
        Need(Equals(disk.Get("keep_awake"),false),S,"keep_awake false");
        Need(disk.Get("upscaler") as string == "xess" && disk.ContainsKey("future_key"),S,"F10's change and an unknown key kept");
        var back = GraphicsSettings.LoadFile(path);
        foreach (string key in Shell.PerformanceKeys)
            Need(Shell.PerformanceIndex(back,key) == Shell.PerformanceIndex(mine,key),S,key + ": read back as written");
        for (int i = 0; i < GraphicsSettings.PipelineWorkerCounts.Length; i++) {
            var g = GraphicsSettings.LoadFile(path); Shell.SetPerformance(g,"pipeline_workers",i); g.Save(dir,"launcher");
            Need(Shell.PerformanceIndex(GraphicsSettings.LoadFile(path),"pipeline_workers") == i,S,"pipeline_workers' choice " + i);
        }
        var reset = GraphicsSettings.LoadFile(path);
        foreach (string key in Shell.PerformanceKeys) Shell.SetPerformance(reset,key,key == "keep_awake" ? 1 : 0);
        reset.Save(dir,"launcher");
        disk = Disk(path);
        Need(Shell.PerformanceKeys.All(k => !disk.ContainsKey(k)) && disk.Get("upscaler") as string == "xess",S,"the defaults: no key (" + String.Join(",",Shell.PerformanceKeys.Where(disk.ContainsKey)) + ")");
        foreach (var pair in lists) {
            foreach (object v in pair.Value) Need(Presets.Refused(new Dictionary<string,object> { {pair.Key,v} }) == null,S,"a preset takes " + pair.Key + " = " + Words(new[]{v}));
            Need(Presets.Refused(new Dictionary<string,object> { {pair.Key,"other"} }) != null && Presets.Refused(new Dictionary<string,object> { {pair.Key,3} }) != null,S,"a preset refuses " + pair.Key + " out of its list");
        }
        Need(Presets.Refused(new Dictionary<string,object> { {"keep_awake",false} }) == null && Presets.Refused(new Dictionary<string,object> { {"keep_awake","no"} }) != null,S,"a preset's keep_awake");

        FileWith(path,new Dictionary<string,object> { {"reflex","off"}, {"frame_generation","off"}, {"upscaler","dlss"} });
        var fg = GraphicsSettings.LoadFile(path); fg.FrameGeneration = "2x"; fg.Save(dir,"launcher");
        disk = Disk(path);
        Need(disk.Get("frame_generation") as string == "2x" && disk.Get("reflex") as string == "off",S,"frame generation on: Reflex left off (" + Files.Json.Serialize(disk.Get("reflex")) + ")");
        FileWith(path,new Dictionary<string,object> { {"frame_generation","off"}, {"upscaler","dlss"} });
        fg = GraphicsSettings.LoadFile(path); fg.FrameGeneration = "3x"; fg.Save(dir,"launcher");
        Need(!Disk(path).ContainsKey("reflex"),S,"frame generation on: no Reflex key added");
        fg = GraphicsSettings.LoadFile(path); fg.Reflex = "boost"; fg.Save(dir,"launcher");
        Need(Disk(path).Get("reflex") as string == "boost",S,"the Reflex row's own choice written");
        var cfg = GraphicsSettings.Defaults(); cfg.Reflex = "off";
        var withFg = new BenchConfig { Upscaler = "dlss", Mode = "performance", FrameGeneration = "2x", Generator = "dlss", RayTracing = "dxr" };
        withFg.ApplyTo(cfg);
        Need(cfg.Reflex == "off",S,"a benchmark configuration changes its own keys only");
        FileWith(path,new Dictionary<string,object> { {"reflex","off"}, {"frame_generation","off"}, {"upscaler","dlss"} });
        string copied = BenchConfigs.WriteGraphics(path,Path.Combine(dir,"bench-copy"),withFg);
        Need(Disk(copied).Get("reflex") as string == "on",S,"a benchmark configuration's copy with frame generation says Reflex as its run has it");
        Need(Disk(path).Get("reflex") as string == "off",S,"the player's file keeps Reflex off");

        Need(GraphicsSettings.DisplayModeChoices.SequenceEqual(new[]{"borderless","windowed"}),S,"two modes offered");
        Need(GraphicsSettings.DisplayModeShown("fullscreen") == "borderless" && GraphicsSettings.DisplayModeShown(null) == "borderless"
            && GraphicsSettings.DisplayModeShown(" Windowed ") == "windowed" && GraphicsSettings.DisplayModeShown("borderless") == "borderless",S,"fullscreen read as the borderless window");
        FileWith(path,new Dictionary<string,object> { {"display",new Dictionary<string,object> { {"mode","fullscreen"} }} });
        var full = GraphicsSettings.LoadFile(path);
        Need(full.Refused.Count == 0 && Optimizer.DisplayOf(full) == "borderless",S,"fullscreen: no difference with the borderless window");
        full.SetHdr("on"); full.Cap = 60; full.Save(dir,"launcher");
        Need(((Dictionary<string,object>)Disk(path)["display"]).Get("mode") as string == "fullscreen",S,"a save of other keys leaves fullscreen as the file says it");
        var aspects = Words((ArrayList)((Dictionary<string,object>)keys["display.aspect"])["values"]);
        Need(Words(GraphicsSettings.Fills) == aspects && aspects == "wide,pillarbox,stretch,screen",S,"the fill's four choices, F10's (" + Words(GraphicsSettings.Fills) + ")");
        var fill = GraphicsSettings.LoadFile(path); fill.SetDisplay("shape","16:9"); fill.SetDisplay("aspect","screen"); fill.Save(dir,"launcher");
        var filled = GraphicsSettings.LoadFile(path);
        Need(((Dictionary<string,object>)Disk(path)["display"]).Get("aspect") as string == "screen" && filled.InForce("display.aspect") as string == "screen" && filled.Refused.Count == 0,
            S,"screen written and read back");

        Need(PanelBackground.Step == 5 && PanelBackground.Stepped(47) == 45 && PanelBackground.Stepped(48) == 50 && PanelBackground.Stepped(88) == 90
            && PanelBackground.Stepped(103) == 100 && PanelBackground.Stepped(-4) == PanelBackground.Minimum,S,"steps of 5");
        Console.WriteLine("set42Keys: five performance switches as the contract has them (lists, defaults, clocks, F10's labels in 7 languages), read and refused as the engine"
            + " reads them, written in their forms with each default as no key, F10's keys kept, presets; no Reflex written for frame generation; fullscreen read as"
            + " the borderless window and never written back; screen among the fills; the opacity by 5");
    }

    internal static void Lock(string root) {
        const string S = "set42Lock";
        string home = Path.Combine(root,"set42-lock"); Directory.CreateDirectory(home);
        string overlay = OverlayKey.PathIn(home), graphics = GraphicsSettings.PathIn(home);
        var said = new List<string>();
        var before = SettingsWriteLock.Said;
        SettingsWriteLock.Said = line => { lock (said) said.Add(line); };
        try {
            Need(SettingsWriteLock.Name == @"Local\KelvaroqSettingsWrite" && SettingsWriteLock.Wait == TimeSpan.FromSeconds(2),S,"the mutex's name and wait");
            int late = SettingsWriteLock.Late;
            var quick = Stopwatch.StartNew();
            SettingsWriteLock.Run(() => GraphicsSettings.SaveLanguage(home,"fr"));
            Need(SettingsWriteLock.Late == late && quick.ElapsedMilliseconds < 1500 && GraphicsSettings.LanguageIn(home) == "fr",S,"taken again by its holder");

            Action<Action> other = change => {
                var holding = new ManualResetEventSlim(false);
                var thread = new Thread(() => SettingsWriteLock.Run(() => { holding.Set(); change(); }));
                thread.Start();
                if (!holding.Wait(5000)) throw new InvalidOperationException(S + ": the other program never held the lock");
                Thread.Sleep(50);
                otherThread = thread;
            };
            File.WriteAllText(overlay,"[overlay]\nkey = \"Insert\"\n");
            other(() => {
                string text = File.ReadAllText(overlay);
                Thread.Sleep(500);
                Files.WriteAtomic(overlay,OverlayKey.MergeField(text,"opacity","55"));
            });
            var waited = Stopwatch.StartNew();
            OverlayKey.SetField(home,"corner","\"top-right\"");
            long overlayWait = waited.ElapsedMilliseconds;
            otherThread.Join();
            Need(OverlayKey.Field(home,"opacity") == "55" && OverlayKey.Field(home,"corner") == "top-right" && OverlayKey.Field(home,"key") == "Insert",S,"overlay.toml: both changes kept (" + File.ReadAllText(overlay).Replace("\n"," | ") + ")");
            Need(overlayWait >= 250,S,"overlay.toml: the launcher's write waited (" + overlayWait + " ms)");
            var mine = GraphicsSettings.Load(home);
            other(() => {
                var fields = Disk(graphics);
                Thread.Sleep(500);
                fields["upscaler"] = "xess"; fields["updated_by"] = "overlay";
                Files.WriteAtomic(graphics,Files.Json.Serialize(fields));
            });
            waited = Stopwatch.StartNew();
            mine.CpuPlacement = "title"; mine.Save(home,"launcher");
            long graphicsWait = waited.ElapsedMilliseconds;
            otherThread.Join();
            var disk = Disk(graphics);
            Need(disk.Get("upscaler") as string == "xess" && disk.Get("cpu_placement") as string == "title",S,"graphics.json: both changes kept");
            Need(graphicsWait >= 250 && SettingsWriteLock.Late == late,S,"graphics.json: the launcher's save waited (" + graphicsWait + " ms), within the wait");
            Need(said.Count == 0,S,"nothing said while the lock was given in time");

            var release = new ManualResetEventSlim(false);
            var stuck = new ManualResetEventSlim(false);
            var holder = new Thread(() => {
                using (var m = new Mutex(false,SettingsWriteLock.Name)) {
                    m.WaitOne(); stuck.Set();
                    release.Wait(15000);
                    m.ReleaseMutex();
                }
            });
            holder.Start();
            Need(stuck.Wait(5000),S,"a program that keeps the lock");
            waited = Stopwatch.StartNew();
            OverlayKey.SetField(home,"scale","125");
            long lateWait = waited.ElapsedMilliseconds;
            release.Set(); holder.Join();
            Need(OverlayKey.Field(home,"scale") == "125" && lateWait >= 1800 && lateWait < 10000,S,"written after the wait (" + lateWait + " ms)");
            Need(SettingsWriteLock.Late == late + 1 && said.Count == 1 && said[0].Contains(OverlayKey.FileName),S,"one line said (" + String.Join(" | ",said) + ")");

            var gone = new Thread(() => { var m = new Mutex(false,SettingsWriteLock.Name); m.WaitOne(); });
            gone.Start(); gone.Join();
            waited = Stopwatch.StartNew();
            OverlayKey.SetField(home,"view","\"advanced\"");
            Need(OverlayKey.Field(home,"view") == "advanced" && waited.ElapsedMilliseconds < 1500 && SettingsWriteLock.Late == late + 1,S,"an abandoned lock taken at once");
            SettingsWriteLock.Run(() => {});
            Need(SettingsWriteLock.Late == late + 1,S,"free again after it");
        } finally { SettingsWriteLock.Said = before; }
        Console.WriteLine("set42Lock: " + SettingsWriteLock.Name + " around each write of graphics.json and overlay.toml: F10's change in progress waited for and kept,"
            + " a holder past 2 s written over with one line, an abandoned lock taken, the holder's own writes nested");
    }
    static Thread otherThread;
}
}
