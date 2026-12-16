// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class CliProfiles {
    internal static readonly string[] ProfileKeys = {"name","settings","saved_at","origin","changes"};
    internal static readonly string[] GetKeys = {"event","schema","command","game","file","settings","refused","imposed","exists"};
    internal static readonly string[] ValidateKeys = {"event","schema","command","kind","valid","keys","constraints"};
    internal static string Folder(string home) { return AgentStore.Sub(home,AgentStore.Profiles); }
    internal static List<Presets.Preset> List(string home) {
        var found = new List<Presets.Preset>();
        foreach (string file in Confined.Entries(home,Folder(home),"*.json",false)) {
            try {
                var p = Presets.Import(Confined.ReadText(home,file,Presets.MostBytes));
                p.File = file; p.Merge = true;
                var doc = Confined.ReadJson(home,file,Presets.MostBytes);
                DateTime when;
                if (doc.Get("saved_at") is string && DateTime.TryParse((string)doc["saved_at"],CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out when)) p.Saved = when;
                found.Add(p);
            } catch (Exception e) { if (!(e is Problem || e is InvalidDataException || Diagnostics.Unavailable(e))) throw; }
        }
        return found.OrderBy(p => p.Name,StringComparer.OrdinalIgnoreCase).ToList();
    }
    internal static Presets.Preset Find(string home,string name) {
        return Presets.Find(PlayerPresets(home),name) ?? Presets.Find(List(home),name);
    }
    internal static List<Presets.Preset> PlayerPresets(string home) {
        string reason;
        if (!Confined.FolderExists(home,Presets.Folder(home)) || Confined.Folder(home,Presets.Folder(home),out reason) == null) return new List<Presets.Preset>();
        return Presets.List(home,file => { try { return Confined.ReadText(home,file,Presets.MostBytes); } catch (InvalidDataException) { return null; } });
    }
    internal static int Profile(Cli.Request r,string home) {
        switch (r.Sub) {
            case "show": {
                var p = Presets.Find(List(home),r.Words[0]);
                if (p == null) return Cli.Fail(Cli.NoGame,"not_found","no such agent profile: " + r.Words[0] + " (see \"profile list\")");
                var d = Json(p);
                Cli.Say("result",new Dictionary<string,object>(d) { {"schema",Cli.Schema}, {"command","profile"} },p.Name + ": " + Files.Json.Serialize(p.Settings));
                return Cli.Ok;
            }
            case "delete": {
                var p = Presets.Find(List(home),r.Words[0]);
                if (p == null) return Cli.Fail(Cli.NoGame,"not_found","no such agent profile: " + r.Words[0]);
                if (r.ApprovedChange == null || r.ApprovedChange != CliGate.ChangeSeal(r,p))
                    return Cli.Fail(Cli.Consent,"consent_refused",r.ApprovedChange == null ? "the player did not allow this delete" : "the profile changed after the delete was allowed");
                string reason;
                string checkedFolder = Confined.Folder(home,Folder(home),out reason), file = Confined.Check(home,p.File,out reason);
                if (checkedFolder == null || file == null || !Files.Names.Equals(Path.GetDirectoryName(file),checkedFolder))
                    return Cli.Fail(Cli.Refused,"outside_root","the profile's file is outside the Kelvaroq folder");
                try { Confined.Delete(home,file); } catch (IOException e) { return Cli.Fail(Cli.Refused,"outside_root",e.Message); }
                Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","profile"}, {"name",p.Name}, {"status","deleted"} },"Deleted " + p.Name + ".");
                return Cli.Ok;
            }
            case "save": return Save(r,home);
            default: {
                var list = List(home);
                foreach (var p in list) Cli.Say("profile",Json(p),p.Name + "  " + String.Join(", ",p.Settings.Keys));
                Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","profile"}, {"profiles",list.Count} },list.Count == 0 ? "No agent profile." : list.Count + " profile(s).");
                return Cli.Ok;
            }
        }
    }
    static Dictionary<string,object> Json(Presets.Preset p) {
        return new Dictionary<string,object> { {"name",p.Name}, {"settings",p.Settings}, {"saved_at",p.Saved == default(DateTime) ? null : p.Saved.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)},
            {"origin","agent"}, {"changes",null} };
    }
    static string FromText(Cli.Request r,string home,out int code) {
        code = Cli.Ok;
        try { return Cli.Input(r); }
        catch (InvalidDataException) { code = Cli.Fail(Cli.Refused,"too_large","the input is larger than 64 KB"); return null; }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; code = Cli.Fail(Cli.Usage,null,"cannot read the standard input: " + e.Message); return null; }
    }
    static string Fail(out int code,int c,string reason,string message) { code = Cli.Fail(c,reason,message); return null; }
    static int Save(Cli.Request r,string home) {
        string name = Presets.Clean(r.Words[0]);
        if (name == null || name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0) return Cli.Fail(Cli.Usage,"bad_id","a profile's name: letters, digits, spaces, - and _, 40 at most");
        if (r.ApprovedChange == null) return Cli.Fail(Cli.Consent,"consent_refused","the player did not allow this save");
        if (r.From != null && r.Input == null) { int code0; if (FromText(r,home,out code0) == null) return code0; }
        if (r.ApprovedChange != CliGate.ChangeSeal(r,Presets.Find(List(home),name)))
            return Cli.Fail(Cli.Consent,"consent_refused","the profile changed (or appeared) after the save was allowed");
        Dictionary<string,object> settings;
        var changes = new Dictionary<string,object>();
        if (r.From != null) {
            int code;
            string text = FromText(r,home,out code);
            if (text == null) return code;
            try {
                Dictionary<string,object> doc;
                try { doc = Files.Json.Deserialize<Dictionary<string,object>>(text); } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; doc = null; }
                if (doc == null) return Cli.Fail(Cli.Refused,null,"not a JSON object");
                settings = doc.Get("format") as string == Presets.Format ? Presets.Import(text).Settings : FromKeys(home,doc,changes);
            } catch (Problem p) { return Cli.Fail(Cli.Refused,null,"refused: " + p.Message + (p.Args.Length > 0 ? " " + String.Join(" ",p.Args) : "")); }
            catch (ArgumentException e) { return Cli.Fail(Cli.Refused,e.Message.StartsWith("forbidden",StringComparison.Ordinal) ? "forbidden_variable" : null,e.Message); }
        } else {
            var doc = new Dictionary<string,object>();
            foreach (var s in r.Sets) doc[s.Key] = s.Value;
            try { settings = FromKeys(home,doc,changes); }
            catch (ArgumentException e) { return Cli.Fail(Cli.Refused,e.Message.StartsWith("forbidden",StringComparison.Ordinal) ? "forbidden_variable" : null,e.Message); }
        }
        var refused = Presets.Refused(settings);
        if (refused.HasValue) return Cli.Fail(Cli.Refused,null,"refused: " + refused.Value.Key + " " + refused.Value.Value);
        var list = List(home);
        var same = Presets.Find(list,name);
        if (r.ApprovedChange != CliGate.ChangeSeal(r,same)) return Cli.Fail(Cli.Consent,"consent_refused","the profile changed (or appeared) after the save was allowed");
        if (same == null && list.Count >= Presets.Most) return Cli.Fail(Cli.Refused,null,"at most " + Presets.Most + " agent profiles: delete one first");
        string folder = Folder(home);
        string reason;
        if (Confined.Check(home,folder,out reason) == null) return Cli.Fail(Cli.Refused,reason,"agent\\profiles is outside the Kelvaroq folder");
        string file = same != null ? same.File : null;
        if (file == null) {
            var stem = new string(name.Select(c => Char.IsLetterOrDigit(c) || c == ' ' || c == '-' || c == '_' ? c : '_').ToArray()).Trim();
            file = Path.Combine(folder,(stem.Length == 0 ? "profile" : stem) + ".json");
            for (int n = 2; Confined.FileExists(home,file); n++) file = Path.Combine(folder,stem + " " + n.ToString(CultureInfo.InvariantCulture) + ".json");
        }
        var now = DateTime.UtcNow;
        var saved = new Dictionary<string,object> { {"format",Presets.Format}, {"version",Presets.Version}, {"name",name}, {"graphics_version",GraphicsSettings.Version},
            {"saved_at",now.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)}, {"settings",settings} };
        try { Confined.WriteText(home,file,Files.Json.Serialize(saved),same != null); }
        catch (IOException e) { return Cli.Fail(Cli.Refused,"outside_root","agent\\profiles: " + e.Message); }
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","profile"}, {"name",name}, {"settings",settings}, {"saved_at",saved["saved_at"]},
            {"origin","agent"}, {"changes",changes.Count > 0 ? changes : null}, {"status",same != null ? "replaced" : "saved"} },"Saved " + name + ": " + Files.Json.Serialize(settings));
        return Cli.Ok;
    }
    static readonly Dictionary<string,string[]> Writes = new Dictionary<string,string[]> {
        {"upscaler",new[]{"upscaler"}}, {"upscaler_mode",new[]{"dlss_mode"}}, {"render_scale",new[]{"render_scale"}}, {"upscaler_sharpening",new[]{"sharpen"}},
        {"frame_generation",new[]{"frame_generation","frame_generation_multiplier"}}, {"frame_generator",new[]{"frame_generator"}}, {"reflex",new[]{"reflex"}},
        {"texture_detail",new[]{"texture_detail"}}, {"draw_distance",new[]{"draw_distance"}}, {"crowd_density",new[]{"crowd_density"}}, {"traffic_density",new[]{"traffic_density"}} };
    internal static Dictionary<string,object> FromKeys(string home,Dictionary<string,object> doc,Dictionary<string,object> changes) {
        if (doc.Count == 0) throw new ArgumentException("no setting given");
        bool menu = doc.Keys.Any(k => CliMatrix.Setting(k) != null);
        if (!menu) {
            var refused = Presets.Refused(doc);
            if (refused.HasValue) throw new ArgumentException(refused.Value.Key + " " + refused.Value.Value);
            return doc;
        }
        var g = GraphicsSettings.Defaults();
        foreach (var p in doc) {
            if (p.Key.StartsWith("KELVAROQ_",StringComparison.OrdinalIgnoreCase) || p.Key.StartsWith("BENCHMARK_",StringComparison.OrdinalIgnoreCase))
                throw new ArgumentException("forbidden: " + p.Key + " is an engine variable, never in a profile");
            var s = CliMatrix.Setting(p.Key);
            string v = Convert.ToString(p.Value,CultureInfo.InvariantCulture);
            if (s == null) throw new ArgumentException(p.Key + ": not a setting (see \"kelvaroq-cli settings\")");
            if (!s.Choices.Contains(v)) throw new ArgumentException(s.Key + ": " + v + " is not one of its values");
            GameMenu.Choose(g,s,v);
            changes[s.Key] = v;
        }
        using (var temp = new Confined.Scratch(home)) {
            g.Save(temp.Path,"cli");
            var raw = Files.Json.Deserialize<Dictionary<string,object>>(Confined.ReadText(home,GraphicsSettings.PathIn(temp.Path),Confined.MostSettings));
            var kept = new Dictionary<string,object>();
            foreach (var key in changes.Keys) {
                var s = GameMenu.Find(key);
                string[] fields;
                if (Writes.TryGetValue(s.Key,out fields)) { foreach (var f in fields) if (raw.ContainsKey(f)) kept[f] = raw[f]; continue; }
                var title = raw.Get("title_settings") as Dictionary<string,object>;
                if (title != null && title.ContainsKey(s.Key)) {
                    var t = kept.Get("title_settings") as Dictionary<string,object> ?? new Dictionary<string,object>();
                    t[s.Key] = title[s.Key]; kept["title_settings"] = t;
                }
            }
            if (kept.ContainsKey("frame_generation") && raw.ContainsKey("reflex") && !kept.ContainsKey("reflex") && (raw["frame_generation"] as string) != "off") kept["reflex"] = raw["reflex"];
            return kept;
        }
    }

    internal static int Get(Cli.Request r,string home,Preferences prefs) {
        var g = CliInfo.Game(prefs,r.Game);
        if (g == null) return Cli.Fail(Cli.NoGame,"not_found","no such game in the library: " + r.Game + " (see \"list\")");
        string path = GraphicsSettings.PathIn(CliInfo.TitleHome(home,g)), reason;
        GraphicsSettings gs;
        string text;
        try { text = Confined.ReadText(home,path,Confined.MostSettings); }
        catch (InvalidDataException) { return Cli.Fail(Cli.Refused,"too_large","the game's settings are larger than 1 MB"); }
        if (text == null && Confined.Check(home,path,out reason) == null) return Cli.Fail(Cli.Refused,"outside_root","the game's settings are outside the Kelvaroq folder");
        gs = text != null ? GraphicsSettings.FromText(text) : GraphicsSettings.Defaults();
        if (!gs.Exists && !r.Agent) { var shared = GraphicsSettings.FromText(Confined.ReadRootFile(home,GraphicsSettings.FileName,Confined.MostSettings)); if (shared.Exists) gs = shared; }
        var values = new Dictionary<string,object>();
        var imposed = new List<object>();
        foreach (var s in GameMenu.Settings) {
            string v;
            try { v = GameMenu.Chosen(gs,s); } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; v = null; }
            values[s.Key] = v ?? "default";
            string env = s.Env != null ? Environment.GetEnvironmentVariable(s.Env) : null;
            if (!String.IsNullOrEmpty(env)) imposed.Add(new Dictionary<string,object> { {"key",s.Key}, {"variable",s.Env}, {"value",GameMenu.Imposed(s,env)} });
        }
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","settings"}, {"game",g.Title}, {"file",AgentStore.Masked(home,path)}, {"settings",values},
            {"refused",gs.Refused.Cast<object>().ToList()}, {"imposed",imposed}, {"exists",gs.Exists} };
        Cli.Say("result",said,g.Title + ": " + String.Join(", ",values.Where(p => (string)p.Value != "default").Select(p => p.Key + "=" + p.Value))
            + (gs.Refused.Count > 0 ? Environment.NewLine + "refused (read at their defaults): " + String.Join(", ",gs.Refused.ToArray()) : "")
            + (imposed.Count > 0 ? Environment.NewLine + "imposed by a variable: " + String.Join(", ",imposed.Cast<Dictionary<string,object>>().Select(i => i["key"] + " (" + i["variable"] + ")")) : ""));
        return Cli.Ok;
    }
    internal static int Validate(Cli.Request r,string home) {
        int code;
        string text = FromText(r,home,out code);
        if (text == null) return code;
        Dictionary<string,object> doc;
        try { doc = Files.Json.Deserialize<Dictionary<string,object>>(text); } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; doc = null; }
        if (doc == null) return Cli.Fail(Cli.Refused,null,"not a JSON object");
        string kind;
        var keys = new List<object>();
        var constraints = new List<object>();
        if (doc.Get("format") as string == Presets.Format) {
            kind = "preset";
            string why = null;
            try { Presets.Import(text); } catch (Problem p) { why = p.Message + (p.Args.Length > 0 ? " " + String.Join(" ",p.Args.Select(a => Convert.ToString(a,CultureInfo.InvariantCulture))) : ""); }
            var settings = doc.Get("settings") as Dictionary<string,object> ?? new Dictionary<string,object>();
            foreach (var p in settings) {
                var one = Presets.Refused(new Dictionary<string,object> { {p.Key,p.Value} });
                keys.Add(new Dictionary<string,object> { {"key",p.Key}, {"ok",!one.HasValue}, {"reason",one.HasValue ? one.Value.Key : null} });
            }
            if (why != null && keys.Cast<Dictionary<string,object>>().All(k => (bool)k["ok"])) keys.Add(new Dictionary<string,object> { {"key","(file)"}, {"ok",false}, {"reason",why} });
        } else if (doc.Keys.Any(k => CliMatrix.Setting(k) != null || k.StartsWith("KELVAROQ_",StringComparison.OrdinalIgnoreCase))) {
            kind = "settings";
            var values = new Dictionary<string,string>();
            foreach (var p in doc) {
                string v = Convert.ToString(p.Value,CultureInfo.InvariantCulture), reason = null, why = null;
                var s = CliMatrix.Setting(p.Key);
                if (p.Key.StartsWith("KELVAROQ_",StringComparison.OrdinalIgnoreCase) || p.Key.StartsWith("BENCHMARK_",StringComparison.OrdinalIgnoreCase)) { reason = "forbidden_variable"; why = "an engine variable"; }
                else if (s == null) why = "not a setting";
                else if (!s.Choices.Contains(v)) { reason = "value_not_offered"; why = v + " is not one of its values"; }
                else values[s.Key] = v;
                keys.Add(new Dictionary<string,object> { {"key",p.Key}, {"ok",why == null}, {"reason",reason}, {"why",why} });
            }
            string broken = CliMatrix.Broken(values,values.Keys.ToList());
            if (broken != null) constraints.Add(broken);
        } else {
            kind = "graphics";
            foreach (var p in doc) {
                var one = Presets.Refused(new Dictionary<string,object> { {p.Key,p.Value} });
                keys.Add(new Dictionary<string,object> { {"key",p.Key}, {"ok",!one.HasValue}, {"reason",one.HasValue ? one.Value.Key : null} });
            }
        }
        bool valid = keys.Cast<Dictionary<string,object>>().All(k => (bool)k["ok"]) && constraints.Count == 0;
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","settings"}, {"kind",kind}, {"valid",valid}, {"keys",keys}, {"constraints",constraints} };
        Cli.Say("result",said,(valid ? "valid" : "not valid") + " (" + kind + ")" + String.Concat(keys.Cast<Dictionary<string,object>>().Where(k => !(bool)k["ok"])
            .Select(k => Environment.NewLine + "  " + k["key"] + ": " + (k.Get("why") ?? k["reason"]))) + String.Concat(constraints.Select(c => Environment.NewLine + "  " + c)));
        return valid ? Cli.Ok : Cli.Refused;
    }
}
}
