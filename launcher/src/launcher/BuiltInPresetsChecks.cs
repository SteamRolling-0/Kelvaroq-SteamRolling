// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal static class BuiltInPresetsChecks {
    const long G = 1L << 30;
    static Hardware Pc(string name,int vendor,long vram,long ram) {
        var gpu = new Gpu { name = name, vendor = vendor, vram = vram * G, fl12 = true, uma = false, sm66 = true, mesh = true, bindless = true,
            root11 = true, upload_heap = true, dxr = 11, probed = true, cpu_visible = vram * G };
        return new Hardware { gpus = new[]{ gpu }, physical = 8, logical = 16, ram = ram * G, available_ram = ram * G / 2, Build = "26100" };
    }
    static Tuning At(Hardware h) {
        var t = Tuning.For(h,true,true);
        if (t != null) t.FitOutput(2560,1440);
        return t;
    }
    static Dictionary<string,object> Disk(string dir) { return Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(GraphicsSettings.PathIn(dir))); }
    static Dictionary<string,object> Inner(Dictionary<string,object> d,string key) { return d.Get(key) as Dictionary<string,object> ?? new Dictionary<string,object>(); }
    static bool IsNumber(object v) { return v is int || v is long || v is decimal || v is double || v is float; }
    static bool Same(object a,object b) {
        if (a == null || b == null) return a == null && b == null;
        if (IsNumber(a) && IsNumber(b)) return Math.Abs(Convert.ToDouble(a,CultureInfo.InvariantCulture) - Convert.ToDouble(b,CultureInfo.InvariantCulture)) < 1e-9;
        return a.Equals(b);
    }
    static string Word(object v) { return v == null ? "null" : v is bool ? ((bool)v ? "true" : "false") : Convert.ToString(v,CultureInfo.InvariantCulture); }
    static Dictionary<string,string> Texts(string code) {
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream(code + ".json")) {
            if (stream == null) return new Dictionary<string,string>();
            using (var reader = new StreamReader(stream,Encoding.UTF8)) return Files.Json.Deserialize<Dictionary<string,string>>(reader.ReadToEnd());
        }
    }

    static readonly Dictionary<string,object> Top = new Dictionary<string,object> {
        {"crowd_density",100}, {"dlss_mode","dlaa"}, {"dlss_preset","default"}, {"draw_distance",100}, {"frame_generation","2x"},
        {"frame_generation_auto",false}, {"frame_generation_multiplier",2}, {"frame_generator","dlss"}, {"frame_rate_cap",30},
        {"ray_tracing_mode","dxr"}, {"reflex","on"}, {"render_scale",99}, {"sharpen",0.0}, {"sharpen_dlss",0.0}, {"texture_detail",0},
        {"traffic_density",100}, {"upscaler","dlss"} };
    static readonly Dictionary<string,object> Display = new Dictionary<string,object> { {"mode","borderless"} };
    static readonly Dictionary<string,string> Title = new Dictionary<string,string> {
        {"frame_rate","60"}, {"resolution","2560x1440"}, {"global_illumination_quality","high"}, {"bvh_quality","ultra"},
        {"rt_lod_light_shadows","on"}, {"shadow_alpha_shadow_quality","high"}, {"directional_shadow_quality","low"},
        {"local_shadow_quality","low"}, {"motion_blur_scale","1.5"} };

    static List<string> Off(Dictionary<string,object> settings,Dictionary<string,object> expected) {
        var off = new List<string>();
        foreach (var pair in expected)
            if (!settings.ContainsKey(pair.Key) || !Same(settings[pair.Key],pair.Value)) off.Add(pair.Key + "=" + Word(settings.Get(pair.Key)));
        var display = Inner(settings,"display");
        foreach (var pair in Display) if (!Same(display.Get(pair.Key),pair.Value)) off.Add("display." + pair.Key + "=" + Word(display.Get(pair.Key)));
        var title = Inner(settings,"title_settings");
        foreach (var pair in Title) if (title.Get(pair.Key) as string != pair.Value) off.Add("title_settings." + pair.Key + "=" + Word(title.Get(pair.Key)));
        foreach (string key in settings.Keys) if (!expected.ContainsKey(key) && key != "display" && key != "title_settings") off.Add("more: " + key);
        foreach (string key in display.Keys) if (!Display.ContainsKey(key)) off.Add("more: display." + key);
        foreach (string key in title.Keys) if (!Title.ContainsKey(key)) off.Add("more: title_settings." + key);
        return off;
    }
    static List<string> InFile(Dictionary<string,object> raw,Dictionary<string,object> expected) {
        var off = new List<string>();
        foreach (var pair in expected) {
            object v = raw.Get(pair.Key);
            if (pair.Key == "dlss_preset" && v == null && "default".Equals(pair.Value)) continue;
            if (pair.Value == null ? raw.ContainsKey(pair.Key) && v != null : !Same(v,pair.Value)) off.Add(pair.Key + "=" + Word(v));
        }
        var display = Inner(raw,"display");
        foreach (var pair in Display) if (!Same(display.Get(pair.Key),pair.Value)) off.Add("display." + pair.Key + "=" + Word(display.Get(pair.Key)));
        var title = Inner(raw,"title_settings");
        foreach (var pair in Title) if (title.Get(pair.Key) as string != pair.Value) off.Add("title_settings." + pair.Key + "=" + Word(title.Get(pair.Key)));
        return off;
    }
    static List<string> ReadBack(GraphicsSettings g,Dictionary<string,object> expected) {
        var off = new List<string>();
        Action<string,object,object> want = (key,got,v) => { if (expected.ContainsKey(key) && !Same(got,v)) off.Add(key + "=" + Word(got)); };
        want("upscaler",g.Upscaler,expected.Get("upscaler")); want("dlss_mode",g.DlssMode,expected.Get("dlss_mode"));
        want("render_scale",g.RenderScale,expected.Get("render_scale")); want("frame_generation",g.FrameGeneration,expected.Get("frame_generation"));
        want("frame_generation_multiplier",g.FrameMultiplier,expected.Get("frame_generation_multiplier"));
        want("frame_generation_auto",FgAuto.On(g),expected.Get("frame_generation_auto")); want("frame_generator",g.FrameGenerator,expected.Get("frame_generator"));
        want("reflex",g.Reflex,expected.Get("reflex")); want("ray_tracing_mode",g.RayTracingMode,expected.Get("ray_tracing_mode"));
        want("sharpen",g.Sharpen,expected.Get("sharpen")); want("sharpen_dlss",g.InForce("sharpen_dlss"),expected.Get("sharpen_dlss"));
        want("dlss_preset",g.DlssPreset,expected.Get("dlss_preset")); want("texture_detail",g.TextureDetail,expected.Get("texture_detail"));
        want("draw_distance",g.DrawDistance,expected.Get("draw_distance")); want("crowd_density",g.CrowdDensity,expected.Get("crowd_density"));
        want("traffic_density",g.TrafficDensity,expected.Get("traffic_density")); want("frame_rate_cap",g.Cap,expected.Get("frame_rate_cap"));
        if (g.MenuFrameRate != "60") off.Add("the frame-rate row " + Word(g.MenuFrameRate));
        if (g.Resolution != "2560x1440") off.Add("resolution " + Word(g.Resolution));
        if (!Same(g.InForce("display.mode"),"borderless")) off.Add("display.mode " + Word(g.InForce("display.mode")));
        foreach (var pair in Title) {
            var s = GameMenu.Find(pair.Key);
            if (s == null || GameMenu.Chosen(g,s) != pair.Value) off.Add("title_settings." + pair.Key + " " + (s == null ? "unknown" : Word(GameMenu.Chosen(g,s))));
        }
        if (g.Refused.Count > 0) off.Add("refused: " + String.Join(",",g.Refused));
        return off;
    }

    internal static void Run(string root) {
        var failed = new List<string>();
        Action<string,bool,string> rule = (id,ok,what) => { if (!ok) failed.Add(id + " " + what); };
        Func<List<string>,string> said = list => String.Join(", ",list);
        string dir = Path.Combine(root,"ps5pro"); Directory.CreateDirectory(dir);
        const string Q = GraphicsGoal.Quality, P = GraphicsGoal.Performance;

        Presets.Preset preset = null;
        try { preset = BuiltInPresets.Ps5ProPreset(); }
        catch (Problem e) { failed.Add("P1 refused by Presets.Import: " + e.Message + " " + String.Join(",",e.Args.Select(a => Word(a)))); }
        if (preset != null) {
            rule("P1",preset.Name == "PS5 Pro" && preset.Name == BuiltInPresets.Ps5ProName && preset.Of == 1 && preset.Merge,"its name, version " + preset.Of + ", merged");
            rule("P1",Presets.Refused(preset.Settings) == null,"every value accepted by Presets.Fields");
            var off = Off(preset.Settings,Top);
            rule("P1",off.Count == 0,"exactly the owner's values (" + said(off) + ")");
            var shared = Presets.Import(Presets.Export(preset));
            off = Off(shared.Settings,Top);
            rule("P1",off.Count == 0 && shared.Name == "PS5 Pro","a shared copy keeps every value (" + said(off) + ")");
            var doc = Files.Json.Deserialize<Dictionary<string,object>>(BuiltInPresets.Ps5ProFile);
            rule("P1",doc.Get("format") as string == Presets.Format && Same(doc.Get("version"),1) && Same(doc.Get("graphics_version"),1),"the file's format and versions");
        }

        var contract = SettingsContractChecks.Contract();
        var keys = contract.Get("keys") as Dictionary<string,object> ?? new Dictionary<string,object>();
        var outside = new HashSet<string>(new[]{"retired","unused","meta"}.SelectMany(k => (contract.Get(k) as ArrayList ?? new ArrayList()).Cast<object>().Select(x => Word(x))));
        Func<string,object,bool> allowed = (key,v) => {
            var entry = keys.Get(key) as Dictionary<string,object>;
            if (entry == null || outside.Contains(key)) return false;
            if (v == null) return entry.Get("nullable") is bool && (bool)entry.Get("nullable");
            var values = entry.Get("values") as ArrayList;
            if (values != null) return values.Cast<object>().Any(x => Same(x,v) || Word(x) == Word(v));
            string type = entry.Get("type") as string;
            if (type == "bool") return v is bool;
            if ((type == "integer" || type == "number") && IsNumber(v)) {
                double d = Convert.ToDouble(v,CultureInfo.InvariantCulture);
                if (type == "integer" && d != Math.Floor(d)) return false;
                return entry.Get("least") != null && entry.Get("most") != null && d >= Convert.ToDouble(entry.Get("least"),CultureInfo.InvariantCulture)
                    && d <= Convert.ToDouble(entry.Get("most"),CultureInfo.InvariantCulture);
            }
            return false;
        };
        foreach (var pair in Top) rule("P2",allowed(pair.Key,pair.Value),"the contract takes " + pair.Key + " = " + Word(pair.Value));
        foreach (var pair in Display) rule("P2",allowed("display." + pair.Key,pair.Value),"the contract takes display." + pair.Key + " = " + Word(pair.Value));
        foreach (var pair in Title) {
            var s = GameMenu.Find(pair.Key);
            rule("P2",s != null && s.Choices.Contains(pair.Value) && !s.NoReader,"the catalogue offers " + pair.Key + " = " + pair.Value);
        }

        var rtx = At(Pc("NVIDIA GeForce RTX 4070 Ti SUPER",0x10de,16,32));
        if (rtx == null) failed.Add("P3 no table for the RTX");
        else {
            var prefs = new Preferences { console = rtx.Console };
            var game = new GameEntry { console = rtx.Console, shaders = "ready", goal = P };
            var start = GraphicsSettings.Defaults();
            start.Language = "fr";
            GraphicsGoal.Apply(rtx,P,start,game,prefs);
            start.SetAudio("volume",40); start.SetHdr("auto"); start.ProcessPriority = "above_normal"; start.SetTitleChoice("gamma","20");
            start.ConsoleRequest = "series-s";
            start.Save(dir,"launcher");
            var first = Disk(dir);
            rule("P3",game.console == "series-s" && Inner(first,"title_settings").Get("reflection_quality") as string == "low"
                && Inner(first,"title_settings").Get("directional_shadow_quality") as string == "medium","Performance first: the Series S, its reflections and shadows");
            game.shaders = "ready"; game.prepared = 5000;
            var g = GraphicsSettings.Load(dir);
            bool moved = BuiltInPresets.ApplyPs5Pro(g,rtx,game,prefs);
            g.Save(dir,"launcher");
            rule("P3",moved && game.console == "series-x" && game.shaders == "never" && game.prepared == 0,
                "the Series X, the shaders to prepare again (" + game.console + ", " + game.shaders + ")");
            var raw = Disk(dir);
            var off = InFile(raw,Top);
            rule("P3",off.Count == 0,"RTX: every value in graphics.json as given (" + said(off) + ")");
            var title = Inner(raw,"title_settings");
            var extra = title.Keys.Where(k => !Title.ContainsKey(k)).ToList();
            rule("P3",extra.Count == 0 && title.Count == Title.Count,"the title's other settings its own on the Series X (left: " + String.Join(",",extra) + ")");
            rule("P3",raw.Get("console_request") == null,"the panel's request for the Series S dropped (" + Word(raw.Get("console_request")) + ")");
            var read = GraphicsSettings.Load(dir);
            off = ReadBack(read,Top);
            rule("P3",off.Count == 0,"RTX: read back as given, nothing refused (" + said(off) + ")");
            string next = Shell.NextConsoleOf(read.ConsoleRequest,game.console,prefs.console);
            rule("P3",next == "series-x" && BuiltInPresets.Ps5ProShown(read,rtx,next),"RTX: the card picked (" + said(BuiltInPresets.Ps5ProDiffers(read,rtx,next)) + ")");
            rule("P3",Same(Inner(raw,"audio").Get("volume"),40) && Inner(raw,"display").Get("hdr") as string == "auto" && raw.Get("process_priority") as string == "above_normal"
                && raw.Get("language") as string == "fr","the settings that are not the title's kept (audio, HDR, priority, language)");
            rule("P3",game.goal == P && GraphicsGoal.Shown(rtx,P,read,game,prefs) == GraphicsGoal.Custom,"the profile stored, its values no longer the game's");
            var launcher = new Preferences { console = "series-s" };
            var own = GraphicsSettings.Defaults();
            rule("P3",BuiltInPresets.ApplyPs5Pro(own,rtx,null,launcher) && launcher.console == "series-x","without a game: the launcher's console, the Series X");
        }

        var cards = new[]{
            Tuple.Create("RX 7800 XT 16 GB",Pc("AMD Radeon RX 7800 XT",0x1002,16,32),"fsr",(string)null,"off"),
            Tuple.Create("Arc A770 16 GB",Pc("Intel Arc A770",0x8086,16,32),"xess",(string)null,"off"),
            Tuple.Create("RTX 3080 10 GB",Pc("NVIDIA GeForce RTX 3080",0x10de,10,32),"dlss",(string)null,"on"),
            Tuple.Create("RTX 5080 16 GB",Pc("NVIDIA GeForce RTX 5080",0x10de,16,32),"dlss","dlss","on") };
        foreach (var card in cards) {
            string name = card.Item1, folder = Path.Combine(root,"ps5pro-" + card.Item3 + "-" + card.Item5 + "-" + (card.Item4 ?? "engine"));
            Directory.CreateDirectory(folder);
            try {
                var t = At(card.Item2);
                if (t == null) { failed.Add("P4 " + name + ": no table"); continue; }
                var expected = new Dictionary<string,object>(Top);
                expected["upscaler"] = card.Item3; expected["frame_generator"] = card.Item4; expected["reflex"] = card.Item5;
                if (t.ArcRtOff) expected["ray_tracing_mode"] = "off";
                var game = new GameEntry { console = t.Console };
                var prefs = new Preferences { console = t.Console };
                var start = GraphicsSettings.Defaults();
                GraphicsGoal.Apply(t,Q,start,game,prefs);
                start.Save(folder,"launcher");
                var g = GraphicsSettings.Load(folder);
                BuiltInPresets.ApplyPs5Pro(g,t,game,prefs);
                g.Save(folder,"launcher");
                var off = InFile(Disk(folder),expected);
                rule("P4",off.Count == 0,name + ": " + card.Item3 + ", the generator " + (card.Item4 ?? "the engine's") + ", Reflex " + card.Item5 + ", the rest as given (" + said(off) + ")");
                var read = GraphicsSettings.Load(folder);
                off = ReadBack(read,expected);
                rule("P4",off.Count == 0,name + ": read back (" + said(off) + ")");
                rule("P4",game.console == "series-x" && BuiltInPresets.Ps5ProShown(read,t,game.console),
                    name + ": the Series X, the card picked (" + said(BuiltInPresets.Ps5ProDiffers(read,t,game.console)) + ")");
            } catch (Exception e) {
                if (!(e is Problem || e is InvalidCastException || e is ArgumentException || e is KeyNotFoundException || e is NullReferenceException)) throw;
                failed.Add("P4 " + name + ": " + e.GetType().Name + " " + e.Message);
            }
        }
        var unknown = BuiltInPresets.Ps5ProFor(null,GraphicsSettings.Defaults());
        var asGiven = Off(unknown,Top);
        rule("P4",asGiven.Count == 0,"the hardware unknown: the values as given (" + said(asGiven) + ")");

        if (rtx != null) {
            var s = GraphicsSettings.Defaults();
            var picked = new GameEntry { console = "series-s" };
            BuiltInPresets.ApplyPs5Pro(s,rtx,picked,new Preferences { console = "series-s" });
            string next = picked.console;
            rule("P5",next == "series-x" && BuiltInPresets.Ps5ProShown(s,rtx,next),"applied: picked (" + said(BuiltInPresets.Ps5ProDiffers(s,rtx,next)) + ")");
            Action<string,string,Action,Action> one = (what,key,change,back) => {
                change();
                var differ = BuiltInPresets.Ps5ProDiffers(s,rtx,next);
                rule("P5",differ.Count == 1 && differ[0] == key,what + ": " + key + " alone (" + said(differ) + ")");
                back();
                rule("P5",BuiltInPresets.Ps5ProShown(s,rtx,next),what + " back: picked");
            };
            one("the structures on high","title_settings.bvh_quality",delegate { s.SetTitleChoice("bvh_quality","high"); },delegate { s.SetTitleChoice("bvh_quality","ultra"); });
            one("the draw distance at 90","draw_distance",delegate { s.DrawDistance = 90; },delegate { s.DrawDistance = 100; });
            one("a window","display.mode",delegate { s.SetDisplay("mode","windowed"); },delegate { s.SetDisplay("mode","borderless"); });
            one("40 frames a second","title_settings.frame_rate",delegate { s.MenuFrameRate = "40"; },delegate { s.MenuFrameRate = "60"; });
            one("DLSS Quality","dlss_mode",delegate { s.DlssMode = "quality"; },delegate { s.DlssMode = "dlaa"; });
            one("a title setting it does not name","title_settings.gamma",delegate { s.SetTitleChoice("gamma","20"); },delegate { s.SetTitleChoice("gamma",null); });
            one("the Series S next","console",delegate { next = "series-s"; },delegate { next = "series-x"; });
        }

        foreach (string code in InterfaceLanguages.Bundled) {
            string line;
            Texts(code).TryGetValue("goalPs5ProShort",out line);
            rule("P6",!String.IsNullOrWhiteSpace(line) && line.IndexOf("PS5",StringComparison.OrdinalIgnoreCase) < 0 && line.Length <= 80,
                code + ": the card's line, short, without the preset's name (" + line + ")");
        }
        rule("P6",InterfaceLanguages.Bundled.Length == 9,"nine languages (" + InterfaceLanguages.Bundled.Length + ")");
        string before = Environment.GetEnvironmentVariable(BuiltInPresets.Switch);
        try {
            Environment.SetEnvironmentVariable(BuiltInPresets.Switch,null);
            rule("P6",BuiltInPresets.Offered,"on by default");
            Environment.SetEnvironmentVariable(BuiltInPresets.Switch,"0");
            rule("P6",!BuiltInPresets.Offered,"KELVAROQ_PRESET_PS5PRO=0: away");
        } finally { Environment.SetEnvironmentVariable(BuiltInPresets.Switch,before); }

        if (failed.Count > 0) throw new InvalidOperationException("ps5Pro: " + failed.Count + " failed: " + String.Join(" | ",failed));
        Console.WriteLine("ps5Pro: the preset read strictly with exactly the owner's values, within the contract and the catalogue; over Performance the Series X"
            + " and the title's settings its own, then every value written into graphics.json and read back as given on an RTX, the settings that are not the"
            + " title's kept; FSR on AMD, XeSS on Intel, the generator the engine's and Reflex off there; picked while every value holds; the card's line in"
            + " nine languages; the switch");
    }
}

internal sealed partial class Shell {
    internal static void Ps5ProWindowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        var failed = new List<string>();
        Action<string,bool,string> need = (id,ok,what) => { if (!ok) failed.Add(id + " " + what); };
        Action<Button> click = b => b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
        const string Q = GraphicsGoal.Quality, P = GraphicsGoal.Performance, X = BuiltInPresets.Ps5Pro;
        string before = Environment.GetEnvironmentVariable(BuiltInPresets.Switch);
        try {
            foreach (string code in new[]{"en","fr"}) {
                Environment.SetEnvironmentVariable(BuiltInPresets.Switch,null);
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                Demo.Fill(p);
                shell.hardware = Hardware.Sample();
                var game = p.library[0]; game.goal = null;
                var applied = GraphicsSettings.Defaults();
                GraphicsGoal.Apply(shell.Tuned,Q,applied,game,p);
                string console = game.console;
                shell.demoGraphics = applied;
                shell.current = game; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 0;
                shell.lastPageFailure = null;
                shell.Draw();
                Func<List<Button>> cards = () => shell.goalBar == null ? new List<Button>()
                    : LogicalAll<Button>(shell.goalBar).Where(b => b.Tag as string == Q || b.Tag as string == P || b.Tag as string == X).ToList();
                Func<string,Button> cardOf = goal => cards().FirstOrDefault(b => b.Tag as string == goal);
                Func<string,bool> picked = goal => cardOf(goal) != null && NameOf(cardOf(goal)).EndsWith(", " + shell.T("selected"),StringComparison.Ordinal);
                Func<bool> customShown = () => shell.goalBar != null && LogicalAll<FrameworkElement>(shell.goalBar).Any(x => x.Tag as string == GraphicsGoal.Custom);
                need("W1",shell.lastPageFailure == null && cards().Select(b => b.Tag as string).SequenceEqual(new[]{Q,P,X}),code + ": Quality, Performance and PS5 Pro in that order");
                need("W1",cardOf(X) != null && NameOf(cardOf(X)).StartsWith("PS5 Pro",StringComparison.Ordinal)
                    && LogicalAll<TextBlock>(cardOf(X)).Any(t => t.Text == shell.T("goalPs5ProShort")),code + ": PS5 Pro's name and line");
                need("W1",picked(Q) && !picked(P) && !picked(X) && !customShown(),code + ": Quality picked");
                if (cardOf(X) != null) click(cardOf(X));
                var g = shell.demoGraphics;
                need("W1",g.Upscaler == "dlss" && g.DlssMode == "dlaa" && g.RenderScale == 99 && g.FrameGeneration == "2x" && g.FrameGenerator == "dlss" && g.Cap == 30
                    && g.MenuFrameRate == "60" && g.Resolution == "2560x1440" && g.TitleChoice("bvh_quality",GameMenu.Find("bvh_quality").Choices) == "ultra"
                    && g.TitleChoice("directional_shadow_quality",GameMenu.Find("directional_shadow_quality").Choices) == "low",code + ": its values written");
                need("W1",BuiltInPresets.Ps5ProShown(g,shell.Tuned,shell.NextConsole(g)),
                    code + ": every value held (" + String.Join(",",BuiltInPresets.Ps5ProDiffers(g,shell.Tuned,shell.NextConsole(g))) + ")");
                need("W1",picked(X) && !picked(Q) && !picked(P) && !customShown(),code + ": PS5 Pro picked, neither profile, no Custom");
                need("W1",game.goal == null && game.console == "series-x",code + ": the stored profile kept, the Series X (from " + console + ")");
                need("W1",shell.goalBar != null && NameOf(shell.goalBar) == shell.T("goalName") + ", PS5 Pro",code + ": the bar says PS5 Pro");
                g.SetTitleChoice("bvh_quality","high");
                shell.RefreshSection();
                need("W2",!picked(X) && customShown() && !picked(Q),code + ": a value by hand: PS5 Pro no longer picked, Custom");
                var back = shell.goalBar == null ? null : LogicalAll<Button>(shell.goalBar).FirstOrDefault(b => NameOf(b) == shell.T("goalBack",shell.T("qQuality")));
                need("W2",back != null,code + ": the way back to Quality");
                if (back != null) click(back);
                need("W2",picked(Q) && !picked(X) && !customShown(),code + ": back: Quality");
                if (cardOf(X) != null) click(cardOf(X));
                need("W3",picked(X),code + ": PS5 Pro picked again");
                if (cardOf(P) != null) click(cardOf(P));
                need("W3",picked(P) && !picked(X) && game.goal == P,code + ": Performance picked after it");
                Environment.SetEnvironmentVariable(BuiltInPresets.Switch,"0");
                shell.RefreshSection();
                need("W4",cardOf(X) == null && cardOf(Q) != null && cardOf(P) != null && cards().Count == 2,code + ": KELVAROQ_PRESET_PS5PRO=0, the two profiles alone");
            }
            Environment.SetEnvironmentVariable(BuiltInPresets.Switch,null);
            Func<GraphicsSettings,string,string> titleOf = (s,key) => { object v; return s.TitleSettings.TryGetValue(key,out v) ? v as string : null; };

            {
                var p = new Preferences { onboarded = true, language = "fr" };
                var shell = new Shell(home,p,true);
                Demo.Fill(p);
                shell.hardware = Hardware.Sample();
                var game = p.library[0]; game.goal = P;
                var applied = GraphicsSettings.Defaults();
                GraphicsGoal.Apply(shell.Tuned,P,applied,game,p);
                applied.SetTitleChoice("gamma","20");
                shell.demoGraphics = applied;
                shell.current = game; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 0;
                shell.lastPageFailure = null;
                shell.Draw();
                Func<string,Button> cardOf = goal => shell.goalBar == null ? null : LogicalAll<Button>(shell.goalBar).FirstOrDefault(b => b.Tag as string == goal);
                Func<string,bool> picked = goal => cardOf(goal) != null && NameOf(cardOf(goal)).EndsWith(", " + shell.T("selected"),StringComparison.Ordinal);
                need("W5",game.console == "series-s" && picked(P) && titleOf(applied,"reflection_quality") == "low","Performance first: the Series S, its reflections");
                if (cardOf(X) != null) click(cardOf(X));
                var g = shell.demoGraphics;
                need("W5",game.console == "series-x" && game.goal == P,"the Series X, Performance kept stored (" + game.console + ")");
                need("W5",titleOf(g,"reflection_quality") == null && titleOf(g,"gamma") == null && titleOf(g,"directional_shadow_quality") == "low"
                    && g.TitleSettings.Count == 9,"the title's settings its own but the preset's nine (" + String.Join(",",g.TitleSettings.Keys) + ")");
                need("W5",picked(X) && !picked(P) && !picked(Q),"PS5 Pro picked");
            }

            string title = Path.Combine(root,"ps5pro-window-title"); Directory.CreateDirectory(title);
            File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),"<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
            string startHome = Path.Combine(root,"ps5pro-window-home"); Directory.CreateDirectory(startHome);
            {
                var p = new Preferences { onboarded = true, language = "en" };
                var shell = ShellIn(startHome,p);
                shell.hardware = Hardware.Sample();
                var game = shell.AddGame(Path.Combine(title,"title.exe"));
                game.console = "series-x"; game.goal = P;
                var g = shell.GraphicsFor(game);
                GraphicsGoal.Apply(shell.Tuned,P,g,game,p);
                g.SetTitleChoice("gamma","20");
                game.shaders = "ready"; game.prepared = 9000;
                shell.Persist();
                shell.SaveFor(game,g);
                string path = GraphicsSettings.PathIn(shell.TitleHome(game));
                string text = File.ReadAllText(path);
                shell.current = game; shell.page = "details"; shell.detailsTab = "settings";
                shell.Draw();
                int shades = shell.overlay.Children.Count;
                shell.ChoosePs5Pro(game);
                bool asked = shell.overlay.Children.Count == shades + 1 && game.console == "series-s" && game.shaders == "ready" && File.ReadAllText(path) == text;
                need("W6",asked,"a game prepared for the Series S: asked first, nothing changed yet (" + game.console + ", " + game.shaders + ")");
                var yes = LogicalAll<Button>(shell.overlay).FirstOrDefault(b => NameOf(b) == shell.T("goalApply"));
                if (asked && yes != null) click(yes);
                need("W6",game.console == "series-x" && game.shaders == "never" && game.prepared == 0 && game.goal == P,
                    "confirmed: the Series X, the shaders to prepare, Performance kept stored");
                var raw = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
                var titles = raw.Get("title_settings") as Dictionary<string,object> ?? new Dictionary<string,object>();
                need("W6",titles.Count == 9 && !titles.ContainsKey("reflection_quality") && !titles.ContainsKey("gamma") && titles.Get("bvh_quality") as string == "ultra",
                    "the file: the title's settings its own but the preset's nine (" + String.Join(",",titles.Keys) + ")");
                var saved = Preferences.Load(startHome);
                var kept = saved.library.FirstOrDefault(x => x.path == game.path);
                var read = GraphicsSettings.LoadFile(path);
                need("W6",kept != null && kept.console == "series-x" && kept.goal == P && BuiltInPresets.Ps5ProShown(read,shell.Tuned,kept.console),
                    "the next start: the Series X kept, the file at PS5 Pro (" + String.Join(",",BuiltInPresets.Ps5ProDiffers(read,shell.Tuned,kept == null ? null : kept.console)) + ")");
            }
        } finally { Environment.SetEnvironmentVariable(BuiltInPresets.Switch,before); }
        if (failed.Count > 0) throw new InvalidOperationException("ps5Pro (window): " + failed.Count + " failed: " + String.Join(" | ",failed));
        Console.WriteLine("ps5Pro (window): three cards over a game's settings, PS5 Pro picked writes its values and shows alone picked, a value by hand gives"
            + " Custom and the way back, Performance after it, the switch; from Performance the Series X and the title's settings its own, a prepared game asked first");
    }
}
}
