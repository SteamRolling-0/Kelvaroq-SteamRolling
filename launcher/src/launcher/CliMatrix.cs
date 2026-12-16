// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal static class CliMatrix {
    internal sealed class Rule {
        internal string Key, Value;
        internal string Needs;
        internal string[] In, NotIn;
        internal string Kind, Why;
        internal bool Holds(string needed) {
            if (In != null && !In.Contains(needed)) return false;
            if (NotIn != null && NotIn.Contains(needed)) return false;
            return true;
        }
    }
    static readonly string[] Upscaling = {"dlss","fsr"};
    internal static readonly Rule[] Rules = {
        new Rule { Key = "upscaler_mode", Needs = "upscaler", In = Upscaling, Kind = "requires", Why = "applies only while DLSS or FSR upscales" },
        new Rule { Key = "upscaler_sharpening", Needs = "upscaler", In = Upscaling, Kind = "requires", Why = "applies only while DLSS or FSR upscales" },
        new Rule { Key = "render_scale", Needs = "upscaler_mode", In = new[]{"custom"}, Kind = "requires", Why = "applies only in the custom upscaler mode" },
        new Rule { Key = "frame_generator", Needs = "frame_generation", NotIn = new[]{"off"}, Kind = "requires", Why = "applies only with frame generation on" },
        new Rule { Key = "reflex", Value = "off", Needs = "frame_generation", In = new[]{"off"}, Kind = "impossible", Why = "frame generation turns Reflex on" },
        new Rule { Key = "taa", Value = "0", Needs = "upscaler", NotIn = Upscaling, Kind = "held", Why = "the engine gives the title 1 for 0 while DLSS or FSR upscales" } };
    internal static List<object> RulesOf(string key) {
        return Rules.Where(r => r.Key == key).Select(r => (object)RuleJson(r)).ToList();
    }
    static Dictionary<string,object> RuleJson(Rule r) {
        return new Dictionary<string,object> { {"key",r.Key}, {"value",r.Value}, {"needs",r.Needs}, {"in",r.In == null ? null : r.In.ToList()},
            {"not_in",r.NotIn == null ? null : r.NotIn.ToList()}, {"kind",r.Kind}, {"why",r.Why} };
    }
    internal static List<object> RulesJson() { return Rules.Select(r => (object)RuleJson(r)).ToList(); }
    internal static string Broken(IDictionary<string,string> values,ICollection<string> changed) {
        foreach (var rule in Rules) {
            string v;
            if (!changed.Contains(rule.Key) && !(rule.Value != null && changed.Contains(rule.Needs))) continue;
            if (!values.TryGetValue(rule.Key,out v)) continue;
            if (rule.Value != null && v != rule.Value) continue;
            string needed;
            values.TryGetValue(rule.Needs,out needed);
            if (!rule.Holds(needed)) return rule.Key + (rule.Value != null ? "=" + rule.Value : "") + ": " + rule.Why + " (" + rule.Needs + " is " + (needed ?? "default") + ")"
                + (changed.Contains(rule.Key) ? "" : "; " + rule.Key + "=" + v + " is the base's own (the game's settings or the profile), not this combination's: set another " + rule.Key + " for every game (set, --set) to measure it");
        }
        return null;
    }
    static readonly string[] Graphics = {"resolution","frame_rate","upscaler","upscaler_mode","render_scale","upscaler_sharpening","frame_generation","frame_generator","reflex","texture_detail","draw_distance","crowd_density","traffic_density"};
    internal static string ScopeOf(MenuSetting s) { return Graphics.Contains(s.Key) ? "graphics" : "title"; }
    internal static string DefaultOf(MenuSetting s) {
        try { return GameMenu.Chosen(GraphicsSettings.Defaults(),s); } catch (Exception e) { if (e is ArgumentException || e is InvalidOperationException) return null; throw; }
    }
    static readonly Dictionary<string,string> Aliases = new Dictionary<string,string> { {"dlss_mode","upscaler_mode"}, {"sharpen","upscaler_sharpening"},
        {"frame_rate_cap","frame_rate"}, {"frame_generation_multiplier","frame_generation"} };
    internal static MenuSetting Setting(string key) {
        string own; if (key != null && Aliases.TryGetValue(key,out own)) key = own;
        return GameMenu.Find(key);
    }

    internal sealed class Spec {
        internal List<KeyValuePair<string,string>> Fixed = new List<KeyValuePair<string,string>>();
        internal List<KeyValuePair<string,List<string>>> Factors = new List<KeyValuePair<string,List<string>>>();
    }
    internal static Spec Parse(string text,IEnumerable<KeyValuePair<string,string>> sets,out string error,out string reason) {
        error = null; reason = null;
        var spec = new Spec();
        foreach (var s in sets ?? new KeyValuePair<string,string>[0]) {
            if (!Known(s.Key,new[]{s.Value},out error,out reason)) return null;
            if (spec.Fixed.Any(f => Setting(f.Key).Key == Setting(s.Key).Key)) { error = "--set " + s.Key + ": given twice"; return null; }
            spec.Fixed.Add(new KeyValuePair<string,string>(Setting(s.Key).Key,s.Value));
        }
        if (String.IsNullOrWhiteSpace(text)) return spec;
        text = text.Trim();
        if (text.StartsWith("{",StringComparison.Ordinal)) {
            Dictionary<string,object> doc;
            try { doc = Files.Json.Deserialize<Dictionary<string,object>>(text); }
            catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; doc = null; }
            if (doc == null) { error = "the matrix is not a JSON object"; return null; }
            var factors = doc;
            if (doc.ContainsKey("factors")) {
                if (doc.Keys.Any(k => k != "factors" && k != "set")) { error = "the matrix's fields: factors and set only (" + String.Join(", ",doc.Keys.Where(k => k != "factors" && k != "set")) + ")"; return null; }
                factors = doc["factors"] as Dictionary<string,object>;
                var set = doc.Get("set") as Dictionary<string,object>;
                if (factors == null || (doc.ContainsKey("set") && set == null)) { error = "factors and set: JSON objects"; return null; }
                foreach (var p in set ?? new Dictionary<string,object>()) {
                    string v = Convert.ToString(p.Value,CultureInfo.InvariantCulture);
                    if (!(p.Value is string || p.Value is int || p.Value is decimal) || !Known(p.Key,new[]{v},out error,out reason)) { if (error == null) error = "set." + p.Key + ": a value"; return null; }
                    spec.Fixed.Add(new KeyValuePair<string,string>(Setting(p.Key).Key,v));
                }
            }
            foreach (var p in factors) {
                var list = p.Value as IEnumerable;
                if (list == null || p.Value is string) { error = p.Key + ": a list of values"; return null; }
                var values = list.Cast<object>().Select(v => Convert.ToString(v,CultureInfo.InvariantCulture)).ToList();
                if (!AddFactor(spec,p.Key,values,out error,out reason)) return null;
            }
        } else {
            foreach (string part in text.Split(';').Select(x => x.Trim()).Where(x => x.Length > 0)) {
                int eq = part.IndexOf('=');
                if (eq <= 0) { error = "the matrix: key=a,b;key2=c (" + part + ")"; return null; }
                var values = part.Substring(eq + 1).Split(',').Select(v => v.Trim()).Where(v => v.Length > 0).ToList();
                if (!AddFactor(spec,part.Substring(0,eq).Trim(),values,out error,out reason)) return null;
            }
        }
        if (spec.Factors.Count == 0 && spec.Fixed.Count == 0) { error = "the matrix names no setting"; return null; }
        return spec;
    }
    static bool AddFactor(Spec spec,string key,List<string> values,out string error,out string reason) {
        if (!Known(key,values,out error,out reason)) return false;
        string own = Setting(key).Key;
        if (values.Count == 0 || values.Count > 16) { error = own + ": 1 to 16 values"; return false; }
        if (spec.Factors.Any(f => f.Key == own) || spec.Fixed.Any(f => f.Key == own)) { error = own + ": given twice"; return false; }
        spec.Factors.Add(new KeyValuePair<string,List<string>>(own,values.Distinct().ToList()));
        return true;
    }
    static bool Known(string key,IEnumerable<string> values,out string error,out string reason) {
        error = null; reason = null;
        if (key != null && (key.StartsWith("KELVAROQ_",StringComparison.OrdinalIgnoreCase) || key.StartsWith("BENCHMARK_",StringComparison.OrdinalIgnoreCase) || key.Contains("."))) {
            error = key + ": the engine's variables are not offered to a matrix"; reason = "forbidden_variable"; return false;
        }
        var s = Setting(key);
        if (s == null) { error = (key ?? "?") + ": not a setting (see \"kelvaroq-cli settings\")"; return false; }
        var wrong = values.FirstOrDefault(v => !s.Choices.Contains(v));
        if (wrong != null) { error = s.Key + ": " + wrong + " is not one of its values (" + String.Join(", ",s.Choices.Length > 12 ? s.Choices.Take(6).Concat(new[]{"…"}) : s.Choices) + ")"; return false; }
        return true;
    }

    internal sealed class Game {
        internal int Index;
        internal string Role;
        internal Dictionary<string,string> Changes = new Dictionary<string,string>();
        internal int Combo, Repeat = 1;
    }
    internal sealed class Plan {
        internal string Strategy = "oat", Order = "interleaved";
        internal int? Seed;
        internal int Repeat = 1;
        internal bool Throwaway;
        internal Dictionary<string,string> Base = new Dictionary<string,string>();
        internal List<Dictionary<string,string>> Combos = new List<Dictionary<string,string>>();
        internal List<KeyValuePair<Dictionary<string,string>,string>> Skipped = new List<KeyValuePair<Dictionary<string,string>,string>>();
        internal List<Game> Games = new List<Game>();
        internal int References { get { return Games.Count(g => g.Role == "reference"); } }
        internal int Seconds { get { return Games.Count * AgentPolicy.SecondsPerGame; } }
    }
    internal const int MostGrid = 64;
    internal static Plan Make(Spec spec,Dictionary<string,string> reference,string strategy,string order,int? seed,int repeat,bool throwaway,Func<string,string,string> lockOf) {
        var p = new Plan { Strategy = strategy, Order = order, Seed = order == "random" ? (seed ?? Environment.TickCount & 0x7fffffff) : (int?)null, Repeat = Math.Max(1,repeat), Throwaway = throwaway };
        p.Base = new Dictionary<string,string>(reference);
        foreach (var f in spec.Fixed) p.Base[f.Key] = f.Value;
        var combos = new List<Dictionary<string,string>>();
        if (strategy == "grid" && spec.Factors.Count > 0) {
            IEnumerable<Dictionary<string,string>> all = new[]{ new Dictionary<string,string>() };
            foreach (var f in spec.Factors) {
                var factor = f;
                all = all.SelectMany(c => factor.Value.Select(v => { var d = new Dictionary<string,string>(c); d[factor.Key] = v; return d; })).ToList();
                if (all.Count() > MostGrid * 4) break;
            }
            combos = all.Take(MostGrid * 4).Select(c => c.Where(x => Value(p.Base,x.Key) != x.Value).ToDictionary(x => x.Key,x => x.Value)).Where(c => c.Count > 0).ToList();
        } else foreach (var f in spec.Factors)
            foreach (var v in f.Value) if (Value(p.Base,f.Key) != v) combos.Add(new Dictionary<string,string> { {f.Key,v} });
        var seen = new HashSet<string>();
        foreach (var c in combos) {
            string key = String.Join(";",c.OrderBy(x => x.Key,StringComparer.Ordinal).Select(x => x.Key + "=" + x.Value));
            if (!seen.Add(key)) continue;
            var values = new Dictionary<string,string>(p.Base);
            foreach (var x in c) values[x.Key] = x.Value;
            string why = Broken(values,c.Keys);
            if (why == null && lockOf != null) foreach (var x in c) { why = lockOf(x.Key,x.Value); if (why != null) { why = x.Key + "=" + x.Value + ": " + why; break; } }
            if (why != null) p.Skipped.Add(new KeyValuePair<Dictionary<string,string>,string>(c,why));
            else p.Combos.Add(c);
        }
        string baseWhy = Broken(p.Base,spec.Fixed.Select(f => f.Key).ToList());
        if (baseWhy != null) p.Skipped.Insert(0,new KeyValuePair<Dictionary<string,string>,string>(new Dictionary<string,string>(),"the base: " + baseWhy));
        var order_ = Enumerable.Range(0,p.Combos.Count).ToList();
        if (order == "random") {
            var rng = new Random(p.Seed.Value);
            for (int i = order_.Count - 1; i > 0; i--) { int j = rng.Next(i + 1); int t = order_[i]; order_[i] = order_[j]; order_[j] = t; }
        }
        var values_ = new List<Game>();
        for (int k = 1; k <= p.Repeat; k++) foreach (int i in order_) values_.Add(new Game { Role = "value", Changes = p.Combos[i], Combo = i + 1, Repeat = k });
        if (throwaway) p.Games.Add(new Game { Role = "throwaway" });
        Action addReference = () => p.Games.Add(new Game { Role = "reference" });
        addReference();
        for (int i = 0; i < values_.Count; i++) {
            p.Games.Add(values_[i]);
            if ((i + 1) % Every == 0 && i + 1 < values_.Count) addReference();
        }
        addReference();
        for (int i = 0; i < p.Games.Count; i++) p.Games[i].Index = i + 1;
        return p;
    }
    internal const int Every = 4;
    static string Value(Dictionary<string,string> d,string key) { string v; return d.TryGetValue(key,out v) ? v : null; }

    internal static readonly string[] PlanKeys = {"event","schema","command","mode","game","console","profile","origin","strategy","order","seed","repeat","throwaway","base",
        "games","references","combinations","skipped","estimated_s","bounds","dry_run"};
    internal static readonly string[] GameKeys = {"index","role","changes","combination","repeat"};
    internal static Dictionary<string,object> PlanJson(Dictionary<string,object> head,Plan p,AgentPolicy.Settings bounds,bool dryRun) {
        var d = new Dictionary<string,object>(head);
        d["strategy"] = p.Strategy; d["order"] = p.Order; d["seed"] = p.Seed; d["repeat"] = p.Repeat; d["throwaway"] = p.Throwaway;
        d["base"] = p.Base.Where(x => x.Value != null).ToDictionary(x => x.Key,x => (object)x.Value);
        d["games"] = p.Games.Select(g => (object)GameJson(g)).ToList();
        d["references"] = p.References; d["combinations"] = p.Combos.Count;
        d["skipped"] = p.Skipped.Select(s => (object)new Dictionary<string,object> { {"changes",s.Key.ToDictionary(x => x.Key,x => (object)x.Value)}, {"reason",s.Value} }).ToList();
        d["estimated_s"] = p.Seconds;
        d["bounds"] = new Dictionary<string,object> { {"max_games",bounds.Games}, {"max_minutes",bounds.Minutes} };
        d["dry_run"] = dryRun;
        return d;
    }
    internal static Dictionary<string,object> GameJson(Game g) {
        return new Dictionary<string,object> { {"index",g.Index}, {"role",g.Role}, {"changes",g.Changes.ToDictionary(x => x.Key,x => (object)x.Value)}, {"combination",g.Combo}, {"repeat",g.Repeat} };
    }
    internal static string PlanText(Plan p) {
        var lines = new List<string> { p.Games.Count + " games (" + (p.Throwaway ? "1 throwaway, " : "") + p.References + " references, " + p.Games.Count(g => g.Role == "value") + " values), about "
            + (p.Seconds + 59) / 60 + " min; strategy " + p.Strategy + ", order " + p.Order + (p.Seed.HasValue ? " (seed " + p.Seed + ")" : "") };
        foreach (var g in p.Games) lines.Add("  " + g.Index + ". " + g.Role + (g.Changes.Count > 0 ? ": " + String.Join(", ",g.Changes.Select(x => x.Key + "=" + x.Value)) : ""));
        foreach (var s in p.Skipped) lines.Add("  skipped " + (s.Key.Count > 0 ? String.Join(", ",s.Key.Select(x => x.Key + "=" + x.Value)) : "") + ": " + s.Value);
        return String.Join(Environment.NewLine,lines);
    }
    internal static Plan FromJson(Dictionary<string,object> doc) {
        var plan = doc.Get("plan") as Dictionary<string,object>;
        if (plan == null) return null;
        var p = new Plan { Strategy = plan.Get("strategy") as string ?? "oat", Order = plan.Get("order") as string ?? "interleaved", Seed = plan.Get("seed") as int?,
            Repeat = plan.Get("repeat") is int ? (int)plan["repeat"] : 1, Throwaway = plan.Get("throwaway") is bool && (bool)plan["throwaway"] };
        var b = plan.Get("base") as Dictionary<string,object>;
        if (b != null) foreach (var x in b) p.Base[x.Key] = x.Value as string;
        var games = plan.Get("games") as IEnumerable;
        if (games == null) return null;
        foreach (Dictionary<string,object> g in games.Cast<object>().OfType<Dictionary<string,object>>()) {
            var game = new Game { Index = g.Get("index") is int ? (int)g["index"] : 0, Role = g.Get("role") as string, Combo = g.Get("combination") is int ? (int)g["combination"] : 0,
                Repeat = g.Get("repeat") is int ? (int)g["repeat"] : 1 };
            var c = g.Get("changes") as Dictionary<string,object>;
            if (c != null) foreach (var x in c) game.Changes[x.Key] = x.Value as string;
            if (game.Role != "throwaway" && game.Role != "reference" && game.Role != "value") return null;
            if (game.Changes.Any(x => Setting(x.Key) == null || !Setting(x.Key).Choices.Contains(x.Value))) return null;
            p.Games.Add(game);
        }
        foreach (var combo in p.Games.Where(g => g.Role == "value").GroupBy(g => g.Combo).OrderBy(x => x.Key)) p.Combos.Add(combo.First().Changes);
        return p;
    }

    internal static readonly string[] ComparedFields = {"route","track_sha256","save_sha256","launcher","engine","gpu","gpu_driver","console","resolution","pure","virage_commit"};
    internal static string Comparable(Dictionary<string,object> results) {
        if (results == null) return null;
        var settings = results.Get("settings") as Dictionary<string,object> ?? new Dictionary<string,object>();
        return String.Join("|",ComparedFields.Select(f => Convert.ToString(settings.Get(f) ?? results.Get(f),CultureInfo.InvariantCulture) ?? ""));
    }
    internal sealed class Drift {
        internal double? FpsPct, Step;
        internal bool Beyond, Monotonic;
        internal int References;
    }
    internal static Drift DriftOf(IList<CliBench.Measure> references) {
        var done = references.Where(m => m.Complete).ToList();
        var d = new Drift { References = done.Count };
        if (done.Count < 2) return d;
        double mean = done.Average(m => m.Fps.Value);
        if (mean <= 0) return d;
        d.FpsPct = (done.Last().Fps.Value - done.First().Fps.Value) / mean * 100;
        if (done.Count < 3) return d;
        var steps = new List<double>();
        for (int i = 1; i < done.Count; i++) steps.Add((done[i].Fps.Value - done[i - 1].Fps.Value) / mean * 100);
        d.Monotonic = steps.All(s => s > 0) || steps.All(s => s < 0);
        var abs = steps.Select(Math.Abs).OrderBy(x => x).ToList();
        d.Step = abs.Count % 2 == 1 ? abs[abs.Count / 2] : (abs[abs.Count / 2 - 1] + abs[abs.Count / 2]) / 2;
        d.Beyond = d.Monotonic && Math.Abs(d.FpsPct.Value) > 2 * d.Step.Value;
        return d;
    }
    internal static Dictionary<string,object> DriftJson(Drift d) {
        return new Dictionary<string,object> { {"fps_pct",d.FpsPct.HasValue ? (object)Math.Round(d.FpsPct.Value,2) : null}, {"step_pct",d.Step.HasValue ? (object)Math.Round(d.Step.Value,2) : null},
            {"monotonic",d.Monotonic}, {"beyond_noise",d.Beyond}, {"references",d.References} };
    }
    internal static readonly string[] ResultKeys = {"event","schema","command","mode","game","console","profile","origin","automated","job_id","id","folder","status","reason",
        "games_played","reference","drift","comparable","values","possibly_placebo"};
    internal static readonly string[] ValueKeys = {"changes","runs","status","fps","low1","over100","displayed","fps_pct","low1_pct","over100_delta","verdict","reason","ids"};
    internal static List<Dictionary<string,object>> Values(Plan p,IList<CliBench.Measure> measures,IList<string> keys,IList<string> ids,CliBench.Noise noise,Drift drift,string referenceKey) {
        var rows = new List<Dictionary<string,object>>();
        for (int c = 1; c <= p.Combos.Count; c++) {
            var games = p.Games.Where(g => g.Role == "value" && g.Combo == c).ToList();
            var ms = games.Select(g => g.Index - 1 < measures.Count ? measures[g.Index - 1] : null).ToList();
            var done = ms.Where(m => m != null && m.Complete).ToList();
            var merged = new CliBench.Measure { Status = done.Count > 0 ? "complete" : ms.Any(m => m != null) ? (ms.First(m => m != null).Status) : CliBench.NotRun };
            if (done.Count > 0) {
                merged.Fps = done.Average(m => m.Fps.Value); merged.Low1 = done.Average(m => m.Low1.Value);
                merged.Over100 = (int)Math.Round(done.Average(m => (double)m.Over100.Value));
                merged.Displayed = done.Any(m => m.Displayed.HasValue) ? done.Where(m => m.Displayed.HasValue).Average(m => m.Displayed.Value) : (double?)null;
            }
            var row = CliBench.Compare(null,ms.All(m => m == null) ? null : merged,noise);
            bool foreign = games.Any(g => g.Index - 1 < keys.Count && keys[g.Index - 1] != null && referenceKey != null && keys[g.Index - 1] != referenceKey);
            if (foreign && row.Verdict != CliBench.NotRun) { row.Verdict = CliBench.Unknown; row.Reason = "not comparable: its game ran on another route, save, version, driver, console or output than the references"; }
            else if (drift.Beyond && (row.Verdict == CliBench.Effect || row.Verdict == CliBench.NoEffect)) { row.Verdict = CliBench.Unknown; row.Reason = "drift: the references moved one way beyond their noise while the job ran"; }
            var json = CliBench.RowJson(row);
            var d = new Dictionary<string,object> { {"changes",p.Combos[c - 1].ToDictionary(x => x.Key,x => (object)x.Value)}, {"runs",done.Count} };
            foreach (var k in new[]{"status","fps","low1","over100","displayed","fps_pct","low1_pct","over100_delta","verdict","reason"}) d[k] = json[k];
            d["ids"] = games.Select(g => g.Index - 1 < ids.Count ? (object)ids[g.Index - 1] : null).ToList();
            rows.Add(d);
        }
        foreach (var s in p.Skipped)
            rows.Add(new Dictionary<string,object> { {"changes",s.Key.ToDictionary(x => x.Key,x => (object)x.Value)}, {"runs",0}, {"status",CliBench.Skipped}, {"fps",null}, {"low1",null},
                {"over100",null}, {"displayed",null}, {"fps_pct",null}, {"low1_pct",null}, {"over100_delta",null}, {"verdict",CliBench.Skipped}, {"reason",s.Value}, {"ids",new List<object>()} });
        return rows;
    }
}
}
