// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class WorldDensityChecks {
    static readonly string[] Keys = {"draw_distance","crowd_density","traffic_density"};
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("worldDensity: " + what); }
    static int Of(GraphicsSettings g,string key) {
        switch (key) {
            case "draw_distance": return g.DrawDistance;
            case "crowd_density": return g.CrowdDensity;
            default: return g.TrafficDensity;
        }
    }
    static int[] ListOf(string key) { return key == "draw_distance" ? GraphicsSettings.DrawDistances : GraphicsSettings.Densities; }
    static Dictionary<string,object> Disk(string home) { return Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(GraphicsSettings.PathIn(home))); }

    internal static void Run(string root) {
        string dir = Path.Combine(root,"world-density"); Directory.CreateDirectory(dir);
        string path = GraphicsSettings.PathIn(dir);

        var fresh = GraphicsSettings.Defaults();
        Need(Keys.All(k => Of(fresh,k) == 100),"the defaults are 100");
        var bare = new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version} };
        File.WriteAllText(path,Files.Json.Serialize(bare));
        var absent = GraphicsSettings.LoadFile(path);
        Need(Keys.All(k => Of(absent,k) == 100) && absent.Refused.Count == 0,"absent keys read 100");
        foreach (string k in Keys) bare[k] = null;
        File.WriteAllText(path,Files.Json.Serialize(bare));
        var nulls = GraphicsSettings.LoadFile(path);
        Need(Keys.All(k => Of(nulls,k) == 100) && nulls.Refused.Count == 0,"null reads 100, not refused");

        foreach (string key in Keys) {
            foreach (int v in ListOf(key)) {
                var g = GraphicsSettings.Defaults();
                if (key == "draw_distance") g.DrawDistance = v; else if (key == "crowd_density") g.CrowdDensity = v; else g.TrafficDensity = v;
                g.Save(dir,"launcher");
                var file = Disk(dir);
                Need(file.ContainsKey(key) && Convert.ToInt32(file[key]) == v,key + " " + v + " written at the first level");
                var title = file.Get("title_settings") as Dictionary<string,object>;
                Need(title == null || !title.ContainsKey(key),key + " not in title_settings");
                var back = GraphicsSettings.Load(dir);
                Need(Of(back,key) == v && Keys.Where(k => k != key).All(k => Of(back,k) == 100) && back.Refused.Count == 0,key + " " + v + " read back alone");
            }
        }

        var odd = new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version},
            {"draw_distance",20}, {"crowd_density",45}, {"traffic_density","50"} };
        File.WriteAllText(path,Files.Json.Serialize(odd));
        var refused = GraphicsSettings.LoadFile(path);
        Need(Keys.All(k => Of(refused,k) == 100) && new HashSet<string>(refused.Refused).SetEquals(Keys) && refused.Refused.Count == 3,"values out of their lists: 100 and named (" + String.Join(",",refused.Refused) + ")");
        foreach (var bad in new object[]{10,101,-20,2.5,true,"70%"}) {
            odd["crowd_density"] = bad; odd["draw_distance"] = 70; odd["traffic_density"] = 100;
            File.WriteAllText(path,Files.Json.Serialize(odd));
            var one = GraphicsSettings.LoadFile(path);
            Need(one.CrowdDensity == 100 && one.DrawDistance == 70 && one.Refused.SequenceEqual(new[]{"crowd_density"}),"crowd_density " + Files.Json.Serialize(bad) + " refused alone");
        }

        foreach (string key in Keys) {
            var s = GameMenu.Find(key);
            Need(s != null,key + " in the catalogue");
            foreach (string choice in s.Choices) {
                var g = GraphicsSettings.Defaults();
                GameMenu.Choose(g,s,choice);
                Need(GameMenu.Chosen(g,s) == choice && Of(g,key) == Int32.Parse(choice.TrimEnd('%'),CultureInfo.InvariantCulture),key + ": " + choice + " goes round");
                Need(Keys.Where(k => k != key).All(k => Of(g,k) == 100),key + ": " + choice + " changes no other setting");
            }
            var own = GraphicsSettings.Defaults();
            GameMenu.Choose(own,s,s.Choices[0]); GameMenu.Choose(own,s,null);
            Need(Of(own,key) == 100 && GameMenu.Chosen(own,s) == "100%","the title's own is 100");
            bool threw = false;
            try { GameMenu.Choose(own,s,"55%"); } catch (ArgumentException) { threw = true; }
            Need(threw,key + ": a word outside the choices refused");
        }

        var keys = (Dictionary<string,object>)SettingsContractChecks.Contract()["keys"];
        foreach (string key in Keys) {
            var spec = (Dictionary<string,object>)keys[key];
            var values = ((ArrayList)spec["values"]).Cast<object>().Select(v => Convert.ToInt32(v)).ToArray();
            Need(values.SequenceEqual(ListOf(key)),key + ": the launcher's list is the contract's");
            Need(spec["effect"] as string == "live" && GraphicsSettings.Effects[key] == "live" && Shell.When(key) == "live",key + ": live");
            Need(Convert.ToInt32(spec["default"]) == 100 && spec.Get("nullable") is bool && (bool)spec["nullable"],key + ": default 100, null allowed");
        }
        var order = GameMenu.Settings.Select(s => s.Key).ToList();
        int after = order.IndexOf("texture_detail");
        Need(after >= 0 && order.Skip(after + 1).Take(3).SequenceEqual(Keys),"the three follow texture_detail in the catalogue");
        var envs = new Dictionary<string,string> { {"draw_distance","KELVAROQ_DRAW_DISTANCE"}, {"crowd_density","KELVAROQ_CROWD_DENSITY"}, {"traffic_density","KELVAROQ_TRAFFIC_DENSITY"} };
        foreach (string key in Keys) {
            var s = GameMenu.Find(key);
            Need(s.When == "now" && s.Page == 0 && !s.Untested && s.Env == envs[key],key + ": now, page 0, tested, " + envs[key]);
            Need(s.Choices.SequenceEqual(ListOf(key).Select(v => v + "%")),key + ": the choices are the list in percent");
            Need(SettingsChanged.EngineKeys.Contains(key) && SettingsChanged.Find(key) != null && !SettingsChanged.Names.Contains("title_settings." + key),key + ": a field of its own, not a title setting");
        }

        Need(Locale.Codes.Length == Locale.Names.Length,"language names");
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            string text;
            Need(menu.TryGetValue("menu.world_kicker",out text) && !String.IsNullOrWhiteSpace(text),code + ": menu.world_kicker");
            foreach (string key in Keys) {
                foreach (string suffix in new[]{".label",".about"})
                    Need(menu.TryGetValue("title." + key + suffix,out text) && !String.IsNullOrWhiteSpace(text),code + ": title." + key + suffix);
                var s = GameMenu.Find(key);
                Need(GameMenu.Label(s,code,false) == menu["title." + key + ".label"] && GameMenu.Label(s,code,true) == menu["title." + key + ".about"],code + ": " + key + " by its texts");
            }
        }
        var set = GraphicsSettings.Defaults();
        set.DrawDistance = 60; set.CrowdDensity = 30; set.TrafficDensity = 50;
        set.ConsoleImage(); set.Save(dir,"launcher");
        var cleared = Disk(dir);
        Need(Keys.All(k => Convert.ToInt32(cleared[k]) == 100) && Keys.All(k => Of(GraphicsSettings.Load(dir),k) == 100),"the console's image puts 100 back");
        var tuning = new Tuning { Tier = "medium", Console = "series-x", Upscaler = "fsr", DlssMode = "quality", Reflex = "off", FrameRate = "60", FrameGeneration = "2x",
            Resolution = "1920x1080", RayTracing = true };
        Need(!Keys.Any(GraphicsSettings.RecommendedBlock(tuning).ContainsKey),"the recommended block holds none of them");
        var kept = GraphicsSettings.Defaults();
        kept.DrawDistance = 70; kept.CrowdDensity = 40; kept.TrafficDensity = 60;
        kept.Recommend(tuning);
        Need(kept.DrawDistance == 70 && kept.CrowdDensity == 40 && kept.TrafficDensity == 60,"the recommendation leaves them as they are");
        var changed = SettingsChanged.Of(kept).Select(c => c.Name).Where(n => Keys.Contains(n)).ToList();
        Need(changed.SequenceEqual(Keys),"counted as changed (" + String.Join(",",changed) + ")");
        SettingsChanged.Reset(kept);
        Need(Keys.All(k => Of(kept,k) == 100),"reset to 100");
        foreach (string key in Keys) {
            Need(Presets.Refused(new Dictionary<string,object> { {key,ListOf(key)[0]} }) == null && Presets.Refused(new Dictionary<string,object> { {key,45} }) != null,key + ": a preset takes the list only");
        }

        var table = (Dictionary<string,object>)SettingsContractChecks.Contract()["sliders"];
        var sliders = table.Keys.Where(k => k != "about").ToList();
        Need(sliders.Count == 27 && new HashSet<string>(sliders).SetEquals(Shell.SliderKeys) && Shell.SliderKeys.Length == sliders.Count,"the sliders are the contract's (" + String.Join(",",Shell.SliderKeys.Except(sliders).Concat(sliders.Except(Shell.SliderKeys))) + ")");
        foreach (string key in sliders) {
            var spec = (Dictionary<string,object>)table[key];
            var stops = ((ArrayList)spec["stops"]).Cast<object>().Select(v => (string)v).ToArray();
            var s = GameMenu.Find(key);
            Need(s != null && s.Choices.SequenceEqual(stops),key + ": the catalogue's choices are the stops");
            Need(Shell.SliderDefault(key) == (string)spec["default"],key + ": the default stop " + (Shell.SliderDefault(key) ?? "null") + ", the contract says " + ((string)spec["default"] ?? "null"));
            if (key == "render_scale")
                Need(stops.SequenceEqual(Enumerable.Range(GraphicsSettings.RenderScaleLeast,100 - GraphicsSettings.RenderScaleLeast + 1).Select(v => v + "%")) && GraphicsSettings.RenderScaleDefault + "%" == (string)spec["default"],"render_scale: the row's bounds and default are the stops'");
            else if (key == "upscaler_sharpening")
                Need(stops.SequenceEqual(GraphicsSettings.Sharpens.Select((v,i) => i == 0 ? "off" : v.ToString("0.#",CultureInfo.InvariantCulture))),"the sharpening row's steps are the stops");
            else if (Keys.Contains(key))
                Need(stops.SequenceEqual(ListOf(key).Select(v => v + "%")),key + ": the launcher's list is the stops");
        }
        File.Delete(path);
        Console.WriteLine("worldDensity: draw distance (50 to 100) and crowd and traffic density (20 to 100) read 100 absent or null, written whole at the first level of the file,"
            + " a value out of the list read 100 and named, the menu's words round, live, after texture detail in the catalogue, texts in 7 languages, the console's image back to 100,"
            + " the recommendation and its block left alone");
    }
}
}
