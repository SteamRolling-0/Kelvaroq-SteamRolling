// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class SettingsMig43Checks {
    const string Ini41 = "; written by an earlier version\r\nframe_generator = xess\r\nreflex = off\r\nnot_a_setting = 3\r\n";
    static readonly byte[] Slot = {1,2,3,4};

    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("settingsMig43: " + what); }

    static Dictionary<string,object> File42() {
        return new Dictionary<string,object> {
            {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version}, {"language","fr"},
            {"frame_rate_cap",30}, {"upscaler","dlss"}, {"dlss_mode","performance"}, {"frame_generation","2x"}, {"frame_generation_multiplier",2},
            {"reflex","on"}, {"sharpen",0.3}, {"future_key","kept"}, {"updated_by","launcher"}, {"updated_at","2026-12-14T20:00:00Z"} };
    }
    static string Title(string dir,Dictionary<string,object> file) {
        string title = Directory.CreateDirectory(Path.Combine(dir,"title")).FullName;
        File.WriteAllText(Path.Combine(title,"settings.ini"),Ini41);
        File.WriteAllBytes(Path.Combine(Directory.CreateDirectory(Path.Combine(title,"saves")).FullName,"slot0"),Slot);
        if (file != null) Write(title,file);
        return title;
    }
    static void Write(string title,Dictionary<string,object> file) { File.WriteAllText(GraphicsSettings.PathIn(title),Files.Json.Serialize(file)); }
    static Dictionary<string,object> Read(string title) { return Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(GraphicsSettings.PathIn(title))); }
    static bool IsNull(Dictionary<string,object> json,string key) { return json.ContainsKey(key) && json[key] == null; }
    static bool Untouched(string title) {
        return File.ReadAllText(Path.Combine(title,"settings.ini")) == Ini41 && File.ReadAllBytes(Path.Combine(title,"saves","slot0")).SequenceEqual(Slot)
            && Directory.GetFiles(title,"settings.ini*").Length == 1;
    }

    internal static void Run(string root) {
        string previous = Environment.GetEnvironmentVariable(GraphicsSettings.MigrateSwitch);
        try {
            Environment.SetEnvironmentVariable(GraphicsSettings.MigrateSwitch,null);
            Need(GraphicsSettings.Migrates,"on by default");
            Migrated(Path.Combine(root,"settingsmig43-on"));
            Environment.SetEnvironmentVariable(GraphicsSettings.MigrateSwitch,"0");
            Need(!GraphicsSettings.Migrates,"0 turns it off");
            The42(Path.Combine(root,"settingsmig43-off"));
        } finally { Environment.SetEnvironmentVariable(GraphicsSettings.MigrateSwitch,previous); }
        Console.WriteLine("settingsMig43: a file of the 42 given null for " + String.Join(", ",GraphicsSettings.DefaultedKeys)
            + " at the start, once, settings.ini and the saves untouched; a choice kept; Default written as null; =0 the 42's (the key taken out)");
    }

    static void Migrated(string dir) {
        string title = Title(dir,File42()), path = GraphicsSettings.PathIn(title);
        var before = GraphicsSettings.Load(title);
        Need(before.Exists && before.FrameGenerator == null && before.RenderScale == null,"the 42's file reads as the defaults");
        var g = GraphicsSettings.ForLaunch(title,"en");
        var json = Read(title);
        foreach (string key in GraphicsSettings.DefaultedKeys.Where(k => k != "sharpen"))
            Need(IsNull(json,key),key + ": given null at the start (" + (json.ContainsKey(key) ? Convert.ToString(json[key]) : "missing") + ")");
        Need(Math.Abs(Convert.ToDouble(json["sharpen"]) - 0.3) < 1e-9,"sharpen: the file's 0.3 kept");
        Need((string)json["upscaler"] == "dlss" && (string)json["dlss_mode"] == "performance" && (string)json["reflex"] == "on" && (string)json["frame_generation"] == "2x"
            && (string)json["future_key"] == "kept" && (string)json["language"] == "fr" && Convert.ToInt32(json["frame_rate_cap"]) == 30,"every other key kept");
        Need(g.FrameGenerator == null && g.RenderScale == null && g.TextureDetail == 0 && g.DrawDistance == 100 && Math.Abs(g.Sharpen - 0.3) < 1e-9
            && g.Upscaler == "dlss" && g.Reflex == "on" && g.Refused.Count == 0,"read back: the defaults, nothing refused (" + String.Join(",",g.Refused) + ")");
        Need(Untouched(title),"settings.ini and the saves untouched");
        string text = File.ReadAllText(path);
        GraphicsSettings.ForLaunch(title,"en");
        Need(File.ReadAllText(path) == text && GraphicsSettings.FillDefaults(path).Count == 0,"the next start writes nothing");
        foreach (string chosen in new[]{"dlss","xess"}) {
            var file = File42(); file["frame_generator"] = chosen; file["render_scale"] = 80;
            Write(title,file);
            var kept = GraphicsSettings.ForLaunch(title,"en");
            json = Read(title);
            Need((string)json["frame_generator"] == chosen && Convert.ToInt32(json["render_scale"]) == 80 && kept.FrameGenerator == chosen && kept.RenderScale == 80,
                "the player's " + chosen + " and 80 % kept");
            Need(IsNull(json,"texture_detail") && IsNull(json,"draw_distance"),"beside " + chosen + ": the keys left out given null");
        }
        var pick = GraphicsSettings.Load(title);
        pick.FrameGenerator = null; pick.Save(title,"launcher");
        json = Read(title);
        Need(IsNull(json,"frame_generator"),"frame_generator: Default chosen written null, never taken out");
        pick.RenderScale = null; pick.Save(title,"launcher");
        json = Read(title);
        Need(IsNull(json,"render_scale"),"render_scale: Default chosen written null, never taken out");
        var back = GraphicsSettings.Load(title);
        Need(back.FrameGenerator == null && back.RenderScale == null && back.Refused.Count == 0,"Default read back, nothing refused");
        back.FrameGenerator = "fsr"; back.SetField("render_scale",70); back.Save(title,"launcher");
        back.FrameGenerator = null; back.SetField("render_scale",null); back.Save(title,"launcher");
        json = Read(title);
        Need(IsNull(json,"frame_generator") && IsNull(json,"render_scale"),"the benchmark's reset: null");
        Need(Untouched(title),"settings.ini and the saves untouched after the saves");
        string fresh = Title(Path.Combine(dir,"new"),null);
        GraphicsSettings.ForLaunch(fresh,"en");
        json = Read(fresh);
        Need(GraphicsSettings.DefaultedKeys.All(k => json.ContainsKey(k)) && IsNull(json,"frame_generator") && IsNull(json,"render_scale"),"a new game's file: every key there");
        string newer = Title(Path.Combine(dir,"newer"),null);
        var future = File42(); future["version"] = GraphicsSettings.Version + 1; Write(newer,future);
        text = File.ReadAllText(GraphicsSettings.PathIn(newer));
        Need(GraphicsSettings.ForLaunch(newer,"en").ReadOnly && File.ReadAllText(GraphicsSettings.PathIn(newer)) == text,"a newer format left as it is");
    }

    static void The42(string dir) {
        string title = Title(dir,File42()), path = GraphicsSettings.PathIn(title);
        string text = File.ReadAllText(path);
        GraphicsSettings.ForLaunch(title,"en");
        Need(File.ReadAllText(path) == text && GraphicsSettings.FillDefaults(path).Count == 0,"0: nothing filled, the file as it was");
        var pick = GraphicsSettings.Load(title);
        pick.FrameGenerator = "xess"; pick.RenderScale = 80; pick.Save(title,"launcher");
        var json = Read(title);
        Need((string)json["frame_generator"] == "xess" && Convert.ToInt32(json["render_scale"]) == 80,"0: a choice written");
        pick.FrameGenerator = null; pick.RenderScale = null; pick.Save(title,"launcher");
        json = Read(title);
        Need(!json.ContainsKey("frame_generator") && !json.ContainsKey("render_scale"),"0: Default chosen takes the key out, the 42's");
        Need(Untouched(title),"0: settings.ini and the saves untouched");
    }
}
}
