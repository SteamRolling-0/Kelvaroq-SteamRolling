// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class SettingsChangedChecks {
    internal static void Run(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("settingsChanged: " + what); };
        Directory.CreateDirectory(root);

        var names = SettingsChanged.Names;
        var plain = new Regex("^[a-z][a-z0-9_.]{0,63}$");
        need(names.Length == names.Distinct().Count() && names.All(n => plain.IsMatch(n)),"the names: plain, once each");
        need(!names.Any(n => SettingsChanged.Left.Contains(n)) && SettingsChanged.Left.All(n => !names.Contains(n)),"none of the fields left out");
        need(new[]{"format","version","updated_by","updated_at","language","console_request","recommended","quality","frame_generation_multiplier","display.monitor","audio.device",
            "audio.device_name","adapter"}.All(SettingsChanged.Left.Contains),"the fields left out, by name");
        need(new[]{"vram_limit_mb","alias_share","reflex","frame_rate_cap","upscaler","dlss_mode","texture_detail","sharpen","dlss_preset","mfg_unlocker","display.mode","audio.volume",
            "title_settings.frame_rate","title_settings.directional_shadow_quality","title_settings.rt_dynamic_shadows","shadows"}.All(names.Contains),"the settings of the game's pages in the list");
        need(GameMenu.Settings.Where(s => !SettingsChanged.EngineKeys.Contains(s.Key)).All(s => names.Contains("title_settings." + s.Key))
            && !names.Contains("title_settings.upscaler"),"every title setting of the catalogue, the engine's own fields apart");

        string home = Path.Combine(root,"sc-game"); Directory.CreateDirectory(home);
        var amd = new Tuning { Tier = "medium", Console = "series-x", Upscaler = "fsr", DlssMode = "quality", Reflex = "off", FrameRate = "60", FrameGeneration = "2x",
            Resolution = "1920x1080", RayTracing = true };
        var fresh = GraphicsSettings.Defaults(); fresh.Recommend(amd); fresh.SetRecommended(amd); fresh.Save(home,"launcher");
        need(SettingsChanged.Count(GraphicsSettings.Load(home)) == 0,"a new game's file on an AMD card: 0 (" + String.Join(",",SettingsChanged.Of(GraphicsSettings.Load(home)).Select(c => c.Name)) + ")");
        string bare = Path.Combine(root,"sc-bare"); Directory.CreateDirectory(bare);
        GraphicsSettings.Defaults().Save(bare,"launcher");
        need(SettingsChanged.Count(GraphicsSettings.Load(bare)) == 0 && SettingsChanged.Count(GraphicsSettings.Load(Path.Combine(root,"sc-none"))) == 0
            && SettingsChanged.Count(GraphicsSettings.Defaults()) == 0,"the launcher's defaults, and no file: 0");
        var rtx = new Tuning { Tier = "medium", Console = "series-s", Upscaler = "dlss", DlssMode = "performance", Reflex = "on", FrameRate = "60", RayTracing = true };
        var made = GraphicsSettings.Defaults(); made.Recommend(rtx); made.SetRecommended(rtx); made.Save(home,"launcher");
        var raw = Read(home);
        raw["vram_limit_mb"] = 12288; raw["alias_share"] = "off"; raw["reflex"] = "boost";
        var title = (Dictionary<string,object>)raw["title_settings"];
        title["directional_shadow_quality"] = "medium"; title["local_shadow_quality"] = "low"; title["a_newer_title_key"] = "on";
        raw["language"] = "fr"; raw["console_request"] = "series-x"; raw["quality"] = "performance"; raw["frame_generation_multiplier"] = 4; raw["frame_generation_unlock"] = false;
        raw["updated_by"] = "overlay"; raw["updated_at"] = "2026-12-01T00:00:00Z"; raw["adapter"] = "Card A"; raw["a_newer_field"] = "kept";
        raw["display"] = new Dictionary<string,object> { {"mode","borderless"}, {"monitor",@"\\.\DISPLAY2"} };
        raw["audio"] = new Dictionary<string,object> { {"device","{0.0.0.00000000}.{5d1b}"}, {"device_name","Speakers (Studio Desk)"}, {"volume",100} };
        Write(home,raw);
        var tester = GraphicsSettings.Load(home);
        var changes = SettingsChanged.Of(tester);
        Func<string,object> valueOf = name => changes.Where(c => c.Name == name).Select(c => c.Value).FirstOrDefault();
        Func<string,object> defaultOf = name => changes.Where(c => c.Name == name).Select(c => c.Default).FirstOrDefault();
        need(changes.Select(c => c.Name).SequenceEqual(new[]{"reflex","alias_share","vram_limit_mb","title_settings.directional_shadow_quality","title_settings.local_shadow_quality"}),
            "tester's five, in the list's order (" + String.Join(",",changes.Select(c => c.Name)) + ")");
        need(Equals(valueOf("vram_limit_mb"),12288) && Equals(defaultOf("vram_limit_mb"),0) && valueOf("alias_share") as string == "off" && defaultOf("alias_share") as string == "auto"
            && valueOf("reflex") as string == "boost" && defaultOf("reflex") as string == "on" && valueOf("title_settings.local_shadow_quality") as string == "low"
            && defaultOf("title_settings.directional_shadow_quality") == null,"their values and this PC's defaults");
        var odd = GraphicsSettings.Defaults();
        char sep = Path.DirectorySeparatorChar;
        string users = "C:" + sep + "Users" + sep, games = "D:" + sep + "Games";
        odd.SkipIntro = users + "someone" + sep + "x"; odd.SetField("vram_limit_mb",12345); odd.SetField("alias_share"," OFF "); odd.SetTitleChoice("taa",games);
        odd.SetField("mfg_unlocker",true); odd.SetField("dlss_fg_rtx2030",true); odd.SetField("sharpen",0.75); odd.SetField("lod_bias",-0.5);
        var oddOf = SettingsChanged.Of(odd).ToDictionary(c => c.Name,c => c.Value);
        need(oddOf["skip_intro"] as string == SettingsChanged.Other && oddOf["vram_limit_mb"] as string == SettingsChanged.Other && oddOf["title_settings.taa"] as string == SettingsChanged.Other,
            "a value outside its list said \"other\"");
        need(oddOf["alias_share"] as string == "off" && Equals(oddOf["sharpen"],0.75) && Equals(oddOf["lod_bias"],-0.5),"read as the rows read them, numbers bounded");
        need(!oddOf.ContainsKey("mfg_unlocker") && !oddOf.ContainsKey("dlss_fg_rtx2030"),"mfg_unlocker and dlss_fg_rtx2030 true (on by default since test.42): as none");
        odd.SetField("mfg_unlocker",false); odd.SetField("dlss_fg_rtx2030",false);
        oddOf = SettingsChanged.Of(odd).ToDictionary(c => c.Name,c => c.Value);
        need(Equals(oddOf["mfg_unlocker"],false) && Equals(oddOf["dlss_fg_rtx2030"],false),"mfg_unlocker and dlss_fg_rtx2030 off: counted");
        var cut = GraphicsSettings.Defaults(); MfgUnlocker.Set(cut,false); cut.SetField("alias_share","off");
        var marked = new GameEntry { mfgFallback = new MfgFallback { at = "2026-12-09T17:20:00Z", code = 1, cause = "before_world" } };
        var held = SettingsChanged.HeldFor(marked,cut);
        need(held.SequenceEqual(new[]{MfgUnlocker.Field}) && SettingsChanged.HeldFor(new GameEntry(),cut).Length == 0 && SettingsChanged.HeldFor(null,cut).Length == 0,
            "held: the launcher's cut alone");
        need(SettingsChanged.HeldFor(marked,GraphicsSettings.Defaults()).Length == 0,"a mark with the option on again: nothing held");
        need(SettingsChanged.Count(cut,held) == 1 && SettingsChanged.Count(cut) == 2,"the launcher's cut not counted on the game's pages, still in the reports' list");
        SettingsChanged.Reset(cut,held);
        need(Equals(cut.Field(MfgUnlocker.Field),false) && !MfgUnlocker.On(cut) && cut.Field("alias_share") == null,"the reset keeps the launcher's cut off, the rest put back");
        var own = GraphicsSettings.Defaults(); MfgUnlocker.Set(own,false);
        SettingsChanged.Reset(own,SettingsChanged.HeldFor(new GameEntry(),own));
        need(own.Field(MfgUnlocker.Field) == null && MfgUnlocker.On(own),"the player's own cut put back (on)");
        var fast = GraphicsSettings.Defaults(); fast.MenuFrameRate = "120";
        need(SettingsChanged.Of(fast).Select(c => c.Name).SequenceEqual(new[]{"frame_rate_cap"}),"120 frames a second: one setting");
        fast.MenuFrameRate = null;
        need(SettingsChanged.Of(fast).Select(c => c.Name).SequenceEqual(new[]{"frame_rate_cap"}),"the game's own clock differs from unlocked");

        raw["skip_intro"] = users + Environment.UserName + sep + "v"; title["taa"] = games + sep + "x";
        raw["capture_folder"] = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Kelvaroq","shots");
        Write(home,raw);
        var block = PlayerSettings.Build(new PlayerSettings.Inputs { Prefs = new Preferences(), GraphicsFile = GraphicsSettings.PathIn(home) });
        var group = ((List<object>)block["groups"]).Cast<Dictionary<string,object>>().FirstOrDefault(g => (string)g["id"] == SettingsChanged.GroupId);
        need(group != null,"the report's group");
        var items = ((List<object>)group["items"]).Cast<Dictionary<string,object>>().ToList();
        need(items.Count == 7 && items.All(i => names.Contains((string)i["key"]) && i.ContainsKey("default")),"names of the list only, each with its default (" + String.Join(",",items.Select(i => i["key"])) + ")");
        need(items.All(i => Bounded(SettingsChanged.Find((string)i["key"]),i["value"]) && Bounded(SettingsChanged.Find((string)i["key"]),i["default"])),"values bounded or among their words");
        need(items.First(i => (string)i["key"] == "skip_intro")["value"] as string == SettingsChanged.Other
            && items.First(i => (string)i["key"] == "title_settings.taa")["value"] as string == SettingsChanged.Other,"a path said \"other\"");
        string said = Files.Json.Serialize(group);
        foreach (string left in new[]{@"\", ":/", "Users", "DISPLAY2", "Studio Desk", "Card A", "5d1b", "capture_folder", "shots", "a_newer", "language", "console_request", "adapter",
                PlayerSettings.Masked})
            need(said.IndexOf(left,StringComparison.Ordinal) < 0,"left in the report's group: " + left);
        var freshBlock = PlayerSettings.Build(new PlayerSettings.Inputs { Prefs = new Preferences(), GraphicsFile = GraphicsSettings.PathIn(bare) });
        var freshGroup = ((List<object>)freshBlock["groups"]).Cast<Dictionary<string,object>>().First(g => (string)g["id"] == SettingsChanged.GroupId);
        need(((List<object>)freshGroup["items"]).Count == 0 && ((List<object>)freshBlock["groups"]).Count == 7,"a new game: the group there, empty");
        raw["skip_intro"] = "off"; raw.Remove("capture_folder"); title.Remove("taa");
        Write(home,raw);

        var beside = new Dictionary<string,string> { {"settings","{\"library\":[]}"}, {OverlayKey.FileName,"[overlay]\nkey = \"Insert\"\n"}, {Path.Combine("presets","mine.json"),"{\"format\":\"kelvaroq-preset\"}"},
            {Path.Combine("mods","hook.asi"),"MZ"}, {Path.Combine("data","saves","slot"),"save"} };
        var stamp = new DateTime(2026,12,1,12,0,0,DateTimeKind.Utc);
        foreach (var f in beside) {
            string path = Path.Combine(home,f.Key); Directory.CreateDirectory(Path.GetDirectoryName(path));
            File.WriteAllText(path,f.Value); File.SetLastWriteTimeUtc(path,stamp);
        }
        string graphicsFile = GraphicsSettings.PathIn(home);
        string kept = File.ReadAllText(graphicsFile); var keptAt = File.GetLastWriteTimeUtc(graphicsFile);
        var g0 = GraphicsSettings.Load(home);
        SettingsChanged.Of(g0); SettingsChanged.Group(g0); SettingsChanged.VramLimitOver(g0,Hardware.Sample().Preferred);
        need(File.ReadAllText(graphicsFile) == kept && File.GetLastWriteTimeUtc(graphicsFile) == keptAt,"read, counted, listed: nothing written");
        var before = Read(home);
        SettingsChanged.Reset(g0);
        g0.Save(home,"launcher");
        var after = Read(home);
        var moved = before.Keys.Union(after.Keys).Where(k => !before.ContainsKey(k) || !after.ContainsKey(k) || Files.Json.Serialize(before[k]) != Files.Json.Serialize(after[k])).OrderBy(k => k,StringComparer.Ordinal).ToList();
        need(moved.SequenceEqual(new[]{"alias_share","reflex","title_settings","updated_at","updated_by","vram_limit_mb"}),"only the settings counted changed (" + String.Join(",",moved) + ")");
        var titleAfter = (Dictionary<string,object>)after["title_settings"];
        need(!titleAfter.ContainsKey("directional_shadow_quality") && !titleAfter.ContainsKey("local_shadow_quality") && titleAfter["a_newer_title_key"] as string == "on"
            && titleAfter["frame_rate"] as string == "60","the title's settings back, a newer one kept");
        need(after["language"] as string == "fr" && after["console_request"] as string == "series-x" && after["a_newer_field"] as string == "kept" && after["adapter"] as string == "Card A"
            && ((Dictionary<string,object>)after["display"])["monitor"] as string == @"\\.\DISPLAY2" && ((Dictionary<string,object>)after["audio"])["device_name"] as string == "Speakers (Studio Desk)"
            && after["updated_by"] as string == "launcher" && after.ContainsKey("recommended"),"the fields left out kept, updated_by the launcher's");
        need(SettingsChanged.Count(GraphicsSettings.Load(home)) == 0,"after it: 0");
        foreach (var f in beside) {
            string path = Path.Combine(home,f.Key);
            need(File.ReadAllText(path) == f.Value && File.GetLastWriteTimeUtc(path) == stamp,"untouched: " + f.Key);
        }
        need(Directory.GetFiles(home).Select(Path.GetFileName).OrderBy(x => x,StringComparer.Ordinal)
            .SequenceEqual(new[]{GraphicsSettings.FileName,OverlayKey.FileName,"settings"}.OrderBy(x => x,StringComparer.Ordinal)),"nothing else written beside it");
        string newer = Path.Combine(root,"sc-newer"); Directory.CreateDirectory(newer);
        File.WriteAllText(GraphicsSettings.PathIn(newer),"{\"format\":\"kelvaroq-graphics\",\"version\":2,\"alias_share\":\"off\"}");
        var gn = GraphicsSettings.Load(newer);
        need(gn.ReadOnly && SettingsChanged.Of(gn).Any(c => c.Name == "alias_share"),"a newer file read, its setting counted");
        bool refused = false;
        try { SettingsChanged.Reset(gn); gn.Save(newer,"launcher"); } catch (Problem) { refused = true; }
        need(refused && File.ReadAllText(GraphicsSettings.PathIn(newer)).Contains("\"version\":2"),"a newer file never written");

        const long G = 1L << 30, M = 1L << 20;
        var card = new Gpu { name = "NVIDIA GeForce RTX 2060", vendor = 0x10de, vram = 12 * G, budget = 11293 * M };
        var noBudget = new Gpu { name = "NVIDIA GeForce RTX 2060", vendor = 0x10de, vram = 12 * G };
        need(SettingsChanged.CardBudgetMb(card) == 11293 && SettingsChanged.CardBudgetMb(noBudget) == 12288 && SettingsChanged.CardBudgetMb(null) == 0,"the card's budget, else its memory");
        Func<object,GraphicsSettings> limited = v => { var x = GraphicsSettings.Defaults(); x.SetField("vram_limit_mb",v); return x; };
        need(SettingsChanged.VramLimitOver(limited(12288),card) == 11293,"12 GB on tester's budget: said");
        need(SettingsChanged.VramLimitOver(limited(8192),card) == 0 && SettingsChanged.VramLimitOver(limited(null),card) == 0 && SettingsChanged.VramLimitOver(limited(12288),null) == 0
            && SettingsChanged.VramLimitOver(limited(12345),card) == (VideoBudget.Wide ? 11293 : 0),"budget warning follows accepted limits");
        need(SettingsChanged.VramLimitOver(limited(12288),noBudget) == 0 && SettingsChanged.VramLimitOver(limited(13312),noBudget) == 12288,"the budget unknown: above the card's memory only");
        Func<object,GraphicsSettings> shared = v => { var x = GraphicsSettings.Defaults(); x.SetField("alias_share",v); return x; };
        long sixteen = 16 * G - 300 * M;
        need(SettingsChanged.AliasOffWarned(shared("off"),sixteen) && SettingsChanged.AliasOffWarned(shared(" Off "),8 * G),"off on 16 GB or less: said");
        need(!SettingsChanged.AliasOffWarned(shared("off"),32 * G) && !SettingsChanged.AliasOffWarned(shared("auto"),sixteen) && !SettingsChanged.AliasOffWarned(shared("on"),sixteen)
            && !SettingsChanged.AliasOffWarned(shared(null),sixteen) && !SettingsChanged.AliasOffWarned(shared("off"),null),"32 GB, Auto, On, none, the memory unknown: nothing");

        var en = new Locale("en","en");
        var keys = new[]{"settingsChanged","settingsDefaults","settingsDefaultsBody","settingsDefaultsYes","vramLimitOver","aliasOffWarn"};
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            foreach (string key in keys) {
                string text;
                need(l.Strings.TryGetValue(key,out text) && text.Trim().Length > 0,key + " in " + code);
                need(code == "en" || text != en.Strings[key],key + " in " + code + ": its own words");
            }
            need(l.T("settingsChanged","4").Contains("4") && !l.Strings["settingsChanged"].StartsWith("{",StringComparison.Ordinal),code + ": the label first, the count after");
            need(l.T("vramLimitOver","11 GiB","X1").Contains("11 GiB") && l.T("vramLimitOver","11 GiB","X1").Contains("X1"),code + ": the budget and the advice said");
            need(l.T("aliasOffWarn","X0",16).Contains("X0") && l.T("aliasOffWarn","X0",16).Contains("16"),code + ": the advice and the memory said");
            need(l.T("settingsDefaultsBody").IndexOf(l.T("settingsDefaults"),StringComparison.OrdinalIgnoreCase) < 0 && l.T("settingsDefaultsBody") != l.T("settingsDefaults"),
                code + ": the question's line does not say its title again");
        }
        Console.WriteLine("settingsChanged: " + names.Length + " settings in a closed list (the language, the console asked, the file's own fields and this PC's devices left out); 0 for a new game"
            + " (an AMD card's too), tester's five counted; the reset changes those alone in graphics.json, nothing beside it; the report's group names and bounded values only,"
            + " the session's carried by default, left out when cut; the two warnings in their cases only; the words in " + Locale.Codes.Length + " languages");
    }
    static bool Bounded(SettingsChanged.Setting s,object v) {
        if (s == null) return false;
        if (v == null || v as string == SettingsChanged.Other) return true;
        if (v is string) return s.Words != null && s.Words.Contains((string)v);
        if (v is bool) return s.Kind == "bool";
        double d;
        try { d = Convert.ToDouble(v,CultureInfo.InvariantCulture); } catch (InvalidCastException) { return false; }
        if (s.Kind == "int") return d == Math.Floor(d) && (s.Ints != null ? s.Ints.Contains((int)d) : d >= s.Least && d <= s.Most);
        return (s.Kind == "number" || s.Kind == "lod") && d >= s.Least && d <= s.Most;
    }
    static Dictionary<string,object> Read(string home) { return Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(GraphicsSettings.PathIn(home))); }
    static void Write(string home,Dictionary<string,object> raw) { Files.WriteAtomic(GraphicsSettings.PathIn(home),Files.Json.Serialize(raw)); }
}
}
