// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal static class GraphicsGoalChecks {
    const long G = 1L << 30;
    static Hardware Pc(string name,int vendor,long vram,long ram,int cores = 8) {
        var gpu = new Gpu { name = name, vendor = vendor, vram = vram * G, fl12 = true, uma = false, sm66 = true, mesh = true, bindless = true,
            root11 = true, upload_heap = true, dxr = 11, probed = true, cpu_visible = vram * G };
        return new Hardware { gpus = new[]{ gpu }, physical = cores, logical = cores * 2, ram = ram * G, available_ram = ram * G / 2, Build = "26100" };
    }
    static Tuning At(Hardware h,int width,int height) {
        var t = Tuning.For(h,true,true);
        if (t != null) t.FitOutput(width,height);
        return t;
    }
    static Dictionary<string,object> Disk(string dir) { return Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(GraphicsSettings.PathIn(dir))); }
    static object Title(Dictionary<string,object> file,string key) {
        var title = file.Get("title_settings") as Dictionary<string,object>;
        return title == null ? null : title.Get(key);
    }
    static int Number(object v) { return v == null ? -1 : Convert.ToInt32(v); }

    internal static void Run(string root) {
        var failed = new List<string>();
        Action<string,bool,string> rule = (id,ok,what) => { if (!ok) failed.Add(id + " " + what); };
        string dir = Path.Combine(root,"graphics-goal"); Directory.CreateDirectory(dir);
        const string Q = GraphicsGoal.Quality, P = GraphicsGoal.Performance;

        var pcs = new[]{
            Tuple.Create("RTX 5080 16 GB, 32 GB, 4K",Pc("NVIDIA GeForce RTX 5080",0x10de,16,32),3840,2160,"dlss","2x"),
            Tuple.Create("RTX 4060 8 GB, 16 GB, 1080p",Pc("NVIDIA GeForce RTX 4060",0x10de,8,16,6),1920,1080,"dlss","off"),
            Tuple.Create("RX 6600 8 GB, 16 GB, 1440p",Pc("AMD Radeon RX 6600",0x1002,8,16),2560,1440,"fsr","off"),
            Tuple.Create("Arc A770 16 GB, 32 GB, 1440p",Pc("Intel Arc A770",0x8086,16,32),2560,1440,"xess",(string)null) };
        foreach (var pc in pcs) {
            string name = pc.Item1;
            var t = At(pc.Item2,pc.Item3,pc.Item4);
            if (t == null) { failed.Add("G1 " + name + ": no table"); continue; }
            var p = new Preferences { console = t.Console };
            var game = new GameEntry { console = t.Console, shaders = "ready", prepared = 5000 };
            var g = GraphicsSettings.Defaults();
            g.RecommendPicture(t); g.SetRecommended(t);
            rule("G1",GraphicsGoal.Shown(t,Q,g,game,p) == Q,name + ": the first start's settings are Quality (" + String.Join(",",GraphicsGoal.Diff(t,Q,g,game,p).Select(c => c.Key)) + ")");
            GraphicsGoal.Apply(t,P,g,game,p);
            g.Save(dir,"launcher");
            var file = Disk(dir);
            var perf = GraphicsGoal.For(t,P);
            rule("G1",game.console == "series-s" && (t.Console == "series-s" ? game.shaders == "ready" : game.shaders == "never" && game.prepared == 0),
                name + ": the Series S, the shaders to prepare again when it was a Series X (" + game.console + ", " + game.shaders + ")");
            rule("G1",file.Get("upscaler") as string == pc.Item5 && file.Get("dlss_mode") as string == "performance",
                name + ": " + pc.Item5 + " in Performance (" + file.Get("upscaler") + " " + file.Get("dlss_mode") + ")");
            rule("G1",Number(file.Get("texture_detail")) == Math.Min(2,t.TextureDetail + 1),name + ": textures " + t.TextureDetail + " to " + file.Get("texture_detail"));
            string fg = file.Get("frame_generation") as string;
            if (pc.Item6 != null) rule("G1",fg == pc.Item6,name + ": frame generation " + fg + ", not " + pc.Item6);
            if (t.VideoGiB <= GraphicsGoal.FrameGenerationOver) rule("G1",fg == "off",name + ": no frame generation on 8 GB (" + fg + ")");
            if (fg == "2x") rule("G1",!Equals(file.Get(FgAuto.Field),true),name + ": x2 without its automatic mode");
            rule("G1",Number(file.Get("draw_distance")) == 80 && Number(file.Get("crowd_density")) == 70 && Number(file.Get("traffic_density")) == 70,
                name + ": the world at 80/70/70 (" + file.Get("draw_distance") + "/" + file.Get("crowd_density") + "/" + file.Get("traffic_density") + ")");
            rule("G1",Title(file,"directional_shadow_quality") as string == "medium" && Title(file,"local_shadow_quality") as string == "low"
                && Title(file,"reflection_quality") as string == "low",name + ": the title's shadows and reflections lowered");
            rule("G1",file.Get("ray_tracing_mode") as string == GraphicsSettings.RayTracingFor(t),name + ": ray tracing as picked for this PC");
            rule("G1",perf.Resolution == null || Optimizer.Lines(perf.Resolution) <= 1440 && (Title(file,"resolution") as string) == perf.Resolution,
                name + ": the Series S's output (" + Title(file,"resolution") + ")");
            var read = GraphicsSettings.Load(dir);
            rule("G1",GraphicsGoal.Shown(t,P,read,game,p) == P && read.Refused.Count == 0,name + ": read back, Performance (" + String.Join(",",GraphicsGoal.Diff(t,P,read,game,p).Select(c => c.Key)) + ")");
            var block = file.Get("recommended") as Dictionary<string,object>;
            rule("G1",block != null && block.Get("dlss_mode") as string == "performance" && Number(block.Get("texture_detail")) == perf.TextureDetail,
                name + ": the in-game panel's recommendation is Performance's");
        }

        var rtx = At(Pc("NVIDIA GeForce RTX 5080",0x10de,16,32),2560,1440);
        Func<GameEntry> fresh = () => new GameEntry { console = rtx.Console, shaders = "ready" };
        var prefs = new Preferences { console = rtx.Console };
        var one = fresh();
        var s = GraphicsSettings.Defaults();
        GraphicsGoal.Apply(rtx,P,s,one,prefs);
        rule("G2",GraphicsGoal.Shown(rtx,P,s,one,prefs) == P,"Performance applied: Performance");
        rule("G2",GraphicsGoal.Shown(rtx,Q,s,one,prefs) == GraphicsGoal.Custom,"Performance's values under Quality: Custom");
        Action<string,Action,Action> custom = (what,change,back) => {
            change();
            var differ = GraphicsGoal.Diff(rtx,P,s,one,prefs);
            rule("G2",GraphicsGoal.Shown(rtx,P,s,one,prefs) == GraphicsGoal.Custom && differ.Count == 1,what + ": Custom, one setting (" + String.Join(",",differ.Select(c => c.Key)) + ")");
            back();
            rule("G2",GraphicsGoal.Shown(rtx,P,s,one,prefs) == P,what + " back: Performance");
        };
        custom("the crowd at 100",delegate { s.CrowdDensity = 100; },delegate { s.CrowdDensity = 70; });
        custom("the draw distance at 100",delegate { s.DrawDistance = 100; },delegate { s.DrawDistance = 80; });
        custom("textures one level finer",delegate { s.TextureDetail -= 1; },delegate { s.TextureDetail += 1; });
        custom("the reflections the title's own",delegate { s.SetTitleChoice("reflection_quality",null); },delegate { s.SetTitleChoice("reflection_quality","low"); });
        custom("the upscaler mode on Quality",delegate { s.DlssMode = "quality"; },delegate { s.DlssMode = "performance"; });
        custom("a Series X asked in the panel",delegate { s.ConsoleRequest = "series-x"; },delegate { s.ConsoleRequest = null; });
        s.MenuFrameRate = "40";
        rule("G2",GraphicsGoal.Shown(rtx,P,s,one,prefs) == P,"the frame rate is not the profile's: still Performance");
        s.MenuFrameRate = null;

        s.CrowdDensity = 100; s.TextureDetail = 0; s.SetTitleChoice("directional_shadow_quality","ultra");
        var again = GraphicsGoal.Apply(rtx,P,s,one,prefs);
        rule("G3",again.Count == 3 && GraphicsGoal.Shown(rtx,P,s,one,prefs) == P,"Performance again: its three settings back (" + again.Count + ")");
        one.shaders = "ready";
        GraphicsGoal.Apply(rtx,Q,s,one,prefs);
        s.Save(dir,"launcher");
        var quality = Disk(dir);
        rule("G3",GraphicsGoal.Shown(rtx,Q,GraphicsSettings.Load(dir),one,prefs) == Q,"Quality again");
        rule("G3",one.console == rtx.Console && (rtx.Console == "series-s" || one.shaders == "never"),"Quality's console (" + one.console + ")");
        rule("G3",Number(quality.Get("draw_distance")) == 100 && Number(quality.Get("crowd_density")) == 100 && Number(quality.Get("traffic_density")) == 100
            && GraphicsGoal.TitleLowered.All(x => Title(quality,x[0]) == null),"Quality: the world at 100, the title's own shadows and reflections");
        rule("G3",quality.Get("dlss_mode") as string == rtx.DlssMode && Number(quality.Get("texture_detail")) == rtx.TextureDetail,"Quality: the mode and textures picked for this PC");
        var launcher = new Preferences { console = "series-x" };
        GraphicsGoal.Apply(rtx,P,GraphicsSettings.Defaults(),null,launcher);
        rule("G3",launcher.console == "series-s","the launcher's file: new games start on the Series S");
        var bare = GraphicsSettings.Defaults(); var nothing = new Preferences { console = "series-x" };
        GraphicsGoal.Apply(null,P,bare,null,nothing);
        rule("G3",nothing.console == "series-s" && bare.CrowdDensity == 70 && bare.TextureDetail == 0 && GraphicsGoal.Shown(null,P,bare,null,nothing) == P,
            "without hardware: the console and the world, the image left as it is");

        string home = Path.Combine(root,"graphics-goal-home"); Directory.CreateDirectory(home);
        var stored = new Preferences { onboarded = true, language = "en", goal = P, data = Path.Combine(root,"goal-data"), cache = Path.Combine(root,"goal-cache") };
        stored.library.Add(new GameEntry { path = Path.Combine(root,"goal-title","title.exe"), console = "series-s", goal = P });
        stored.library.Add(new GameEntry { path = Path.Combine(root,"goal-title","other.exe"), console = "series-x", goal = "turbo" });
        stored.Write(home);
        var loaded = Preferences.Load(home);
        rule("G4",loaded.goal == P && loaded.library[0].goal == P && loaded.library[1].goal == null,"the profiles read back, a word unknown dropped");
        var older = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(Path.Combine(home,"settings")));
        older.Remove("goal");
        File.WriteAllText(Path.Combine(home,"settings"),Files.Json.Serialize(older));
        rule("G4",GraphicsGoal.Of(Preferences.Load(home).goal) == Q,"settings of an earlier launcher: Quality");

        rule("G5",GraphicsGoal.Advised(Pc("NVIDIA GeForce RTX 4060",0x10de,8,32,16)) == P,"8 GB, 16 cores: Performance");
        rule("G5",GraphicsGoal.Advised(Pc("NVIDIA GeForce RTX 4070",0x10de,12,32,6)) == P,"12 GB, 6 cores: Performance");
        rule("G5",GraphicsGoal.Advised(Pc("NVIDIA GeForce RTX 4070",0x10de,12,32,8)) == Q,"12 GB, 8 cores: Quality");
        rule("G5",GraphicsGoal.Advised(null) == null,"no hardware: no advice");

        var reco = Optimizer.Diff(GraphicsGoal.For(rtx,P),GraphicsSettings.Defaults(),fresh(),prefs,false);
        rule("G6",reco.Where(c => c.Key == "console" || c.Key == "textureDetail").All(c => c.Reason == "goal") && reco.Any(c => c.Key == "textureDetail"),
            "under Performance, the profile is the reason");

        Func<long,FrameGen> card = gib => FrameGen.For(new Gpu { name = "NVIDIA GeForce RTX 4060", vendor = 0x10de, vram = gib << 30 },true,gib <= 8 ? "low" : "high");
        Func<List<string[]>,string,int> count = (list,key) => list.Count(w => w[0] == key);
        rule("G7",count(card(8).Warnings("2x",null),"fgWarnVram8") == 1 && card(8).Warnings("2x",null)[0][0] == "fgLowBaseVram","8 GB, x2: the card's memory, after the base's line");
        rule("G7",count(card(6).Warnings("3x","fsr"),"fgWarnVram8") == 1,"6 GB, x3: the card's memory");
        rule("G7",count(card(12).Warnings("2x",null),"fgWarnVram8") == 0 && card(8).Warnings("off",null).Count == 0,"12 GB, or off: no line");
        var six = card(8).Warnings("6x",null);
        rule("G7",count(six,"fgWarnMemory") + count(six,"fgWarnVram8") == 1,"8 GB, x6: the memory said once");
        var fromEngine = FrameGen.From(Files.Json.Deserialize<Dictionary<string,object>>("{\"format\":\"kelvaroq-capabilities\",\"card\":{\"tier\":\"rtx40\",\"video_memory_mb\":8192}}"));
        rule("G7",count(fromEngine.Warnings("2x",null),"fgWarnVram8") == 1,"after a game on 8 GB: the card's memory");

        var keys = new[]{"stepGoal","goalTitle","goalQualityLine","goalPerformanceLine","goalQualityShort","goalPerformanceShort","goalAdvised","goalSetupHint",
            "goalName","goalBarHint","goalDiffers","goalDiffersOne","goalBack","goalConsoleAsk","goalConsoleBody","goalApply","goalFactWorld","goalFactShadows",
            "optReasonGoal","fgWarnVram8"};
        foreach (string code in Locale.Codes) {
            var strings = new Locale(code).Strings;
            var missing = keys.Where(k => !strings.ContainsKey(k) || String.IsNullOrWhiteSpace(strings[k])).ToList();
            rule("G8",missing.Count == 0,code + ": " + String.Join(",",missing));
        }
        rule("G8",new Locale("fr").T("goalTitle").EndsWith(((char)0xA0).ToString() + "?",StringComparison.Ordinal),"French: the question mark after a no-break space");
        string before = Environment.GetEnvironmentVariable(GraphicsGoal.Switch);
        try {
            Environment.SetEnvironmentVariable(GraphicsGoal.Switch,"0");
            rule("G8",!GraphicsGoal.Offered && Shell.SetupSteps().Length == 3 && Shell.SetupIndex("goal") < 0,"KELVAROQ_GRAPHICS_GOAL=0: three steps");
            Environment.SetEnvironmentVariable(GraphicsGoal.Switch,null);
            rule("G8",GraphicsGoal.Offered && Shell.SetupSteps().SequenceEqual(new[]{"game","pc","goal","shaders"}),"by default: the profile after this PC");
        } finally { Environment.SetEnvironmentVariable(GraphicsGoal.Switch,before); }

        if (failed.Count > 0) throw new InvalidOperationException("graphicsGoal: " + failed.Count + " failed: " + String.Join(" | ",failed));
        Console.WriteLine("graphicsGoal: Performance written exactly on four PCs (S, the card's upscaler in Performance, textures -1, x2 over 8 GB only, world 70/70/80,"
            + " shadows and reflections lowered); Custom after a change, the profile once back; Quality again; profiles kept; the advice; the 8 GB line");
    }
}

internal sealed partial class Shell {
    internal static void GraphicsGoalWindowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        var failed = new List<string>();
        Action<string,bool,string> need = (id,ok,what) => { if (!ok) failed.Add(id + " " + what); };
        Action<Button> click = b => b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
        const string Q = GraphicsGoal.Quality, P = GraphicsGoal.Performance;

        foreach (string code in new[]{"en","fr"}) {
            var p = new Preferences { onboarded = false, language = code };
            var shell = new Shell(home,p,true);
            Demo.Fill(p);
            p.library.RemoveRange(1,p.library.Count - 1);
            p.goal = null; p.library[0].goal = null; p.library[0].lastPlayed = 0;
            shell.hardware = Hardware.Sample();
            shell.page = "setup"; shell.setupStep = SetupIndex("goal");
            shell.lastPageFailure = null;
            shell.Draw();
            Func<string,Button> cardOf = goal => LogicalAll<Button>(shell.stage).FirstOrDefault(b => b.Tag as string == goal);
            Func<string,bool> picked = goal => cardOf(goal) != null && NameOf(cardOf(goal)).EndsWith(", " + shell.T("selected"),StringComparison.Ordinal);
            Func<string,bool> advised = goal => cardOf(goal) != null && NameOf(cardOf(goal)).Contains(shell.T("goalAdvised"));
            need("W1",shell.lastPageFailure == null && cardOf(Q) != null && cardOf(P) != null,code + ": the two cards");
            need("W1",picked(Q) && !picked(P) && advised(Q) && !advised(P),code + ": Quality picked and advised on the sample PC");
            need("W1",Logical(shell.stage).OfType<StackPanel>().Any(x => NameOf(x) == shell.T("stepGoal")),code + ": the step named");
            need("W1",Logical(shell.stage).OfType<TextBlock>().Any(x => x.Text == shell.T("goalTitle")),code + ": the question");
            click(cardOf(P));
            var g = shell.demoGraphics;
            need("W1",p.goal == P && p.library[0].goal == P && p.console == "series-s" && p.library[0].console == "series-s","Performance picked: kept, the Series S");
            need("W1",g != null && g.CrowdDensity == 70 && g.DrawDistance == 80 && g.DlssMode == "performance","Performance picked: its values in the file");
            need("W1",picked(P) && !picked(Q),code + ": Performance shown picked");
            click(cardOf(Q));
            need("W1",p.goal == Q && p.console == shell.Tuned.Console && shell.demoGraphics.CrowdDensity == 100,"Quality picked again");
            shell.hardware.gpus[0].vram = 8L << 30; shell.hardware.gpus[0].name = "NVIDIA GeForce RTX 4060";
            shell.RenderPage(false);
            need("W1",advised(P) && !advised(Q),code + ": Performance advised on 8 GB");
        }

        {
            var p = new Preferences { onboarded = true, language = "fr" };
            var shell = new Shell(home,p,true);
            Demo.Fill(p);
            shell.hardware = Hardware.Sample();
            var game = p.library[0]; game.goal = null;
            var applied = GraphicsSettings.Defaults();
            GraphicsGoal.Apply(shell.Tuned,Q,applied,game,p);
            shell.demoGraphics = applied;
            shell.current = game; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 0;
            shell.lastPageFailure = null;
            shell.Draw();
            Func<string,Button> cardOf = goal => shell.goalBar == null ? null : LogicalAll<Button>(shell.goalBar).FirstOrDefault(b => b.Tag as string == goal);
            Func<string,bool> picked = goal => cardOf(goal) != null && NameOf(cardOf(goal)).EndsWith(", " + shell.T("selected"),StringComparison.Ordinal);
            Func<bool> customShown = () => shell.goalBar != null && LogicalAll<FrameworkElement>(shell.goalBar).Any(x => x.Tag as string == GraphicsGoal.Custom);
            need("W2",shell.lastPageFailure == null && shell.goalBar != null,"the bar over the pages");
            need("W2",picked(Q) && !picked(P) && !customShown(),"Quality picked, not Custom");
            click(cardOf(P));
            need("W2",game.goal == P && shell.demoGraphics.CrowdDensity == 70 && game.console == "series-s","Performance picked: kept, applied");
            need("W2",picked(P) && !customShown(),"Performance shown picked");
            shell.demoGraphics.CrowdDensity = 100;
            shell.RefreshSection();
            need("W2",customShown() && !picked(P) && !picked(Q),"a change by hand: Custom, no card picked");
            var back = shell.goalBar == null ? null : LogicalAll<Button>(shell.goalBar).FirstOrDefault(b => NameOf(b) == shell.T("goalBack",shell.T("qPerformance")));
            need("W2",back != null,"the way back to Performance");
            if (back != null) click(back);
            need("W2",shell.demoGraphics.CrowdDensity == 70 && !customShown() && picked(P),"back: Performance");
        }

        string title = Path.Combine(root,"goal-window-title"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),"<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        string startHome = Path.Combine(root,"goal-window-home"); Directory.CreateDirectory(startHome);
        {
            var p = new Preferences { onboarded = true, language = "en" };
            var shell = ShellIn(startHome,p);
            shell.hardware = Hardware.Sample();
            var game = shell.AddGame(Path.Combine(title,"title.exe"));
            game.console = "series-x"; game.shaders = "ready"; game.prepared = 9000;
            shell.Persist();
            var g = shell.GraphicsFor(game);
            GraphicsGoal.Apply(shell.Tuned,Q,g,game,p);
            shell.SaveFor(game,g);
            shell.current = game; shell.page = "details"; shell.detailsTab = "settings";
            shell.Draw();
            int shades = shell.overlay.Children.Count;
            shell.ChooseGoal(game,P);
            bool asked = shell.overlay.Children.Count == shades + 1 && game.goal != P && game.console == "series-x";
            need("W3",asked || shell.Tuned.Console == "series-s","a prepared game on a Series X: asked first, nothing changed yet");
            var yes = LogicalAll<Button>(shell.overlay).FirstOrDefault(b => NameOf(b) == shell.T("goalApply"));
            if (asked && yes != null) click(yes);
            need("W3",game.goal == P && game.console == "series-s" && game.shaders == "never","confirmed: Performance, the Series S, the shaders to prepare");
            string path = GraphicsSettings.PathIn(shell.TitleHome(game));
            string text = File.ReadAllText(path);
            var saved = Preferences.Load(startHome);
            var next = new Shell(startHome,saved,false);
            next.hardware = Hardware.Sample();
            next.SettleForHardware(next.hardware);
            var kept = saved.library.FirstOrDefault(x => x.path == game.path);
            need("W3",kept != null && kept.goal == P && kept.console == "series-s","the profile and the console kept at the next start");
            var after = GraphicsSettings.LoadFile(path);
            need("W3",kept != null && GraphicsGoal.Shown(next.Tuned,kept.goal,after,kept,saved) == P,"its settings kept: Performance, not Custom");
            var before = Files.Json.Deserialize<Dictionary<string,object>>(text);
            var now = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
            var moved = before.Keys.Union(now.Keys).Where(k => k != "updated_at" && k != "updated_by" && k != "recommended"
                && Files.Json.Serialize(before.Get(k)) != Files.Json.Serialize(now.Get(k))).ToList();
            need("W3",moved.Count == 0,"nothing of the file rewritten at the start (" + String.Join(",",moved) + ")");
        }

        if (failed.Count > 0) throw new InvalidOperationException("graphicsGoal (window): " + failed.Count + " failed: " + String.Join(" | ",failed));
        Console.WriteLine("graphicsGoal (window): the first start's step (two cards, the advice, Performance applied), the bar of a game's settings (Custom and"
            + " the way back), a prepared game asked before its console changes, the profile kept at the next start");
    }
}
}
