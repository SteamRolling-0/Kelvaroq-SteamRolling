// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class ConsoleValues {
    internal const string FileName = "console-values.json";
    static readonly string[] Order = {"series-s","series-x"};
    static readonly string[] Letters = {"S","X"};

    internal static Dictionary<string,Dictionary<string,string>> Take(string dir) {
        var kept = Load(dir);
        string console; Dictionary<string,string> run;
        if (!FromRun(FrameGen.Read(Path.Combine(dir,"capabilities.json")),out console,out run)) return kept;
        Dictionary<string,string> before;
        if (kept.TryGetValue(console,out before) && Same(before,run)) return kept;
        kept[console] = run;
        try { Files.WriteAtomic(Path.Combine(dir,FileName),Files.Json.Serialize(kept)); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        return kept;
    }
    internal static Dictionary<string,Dictionary<string,string>> Load(string dir) {
        var all = new Dictionary<string,Dictionary<string,string>>();
        try {
            string path = Path.Combine(dir,FileName);
            if (!File.Exists(path)) return all;
            var root = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
            foreach (string console in Order) {
                var values = Values(root.Get(console));
                if (values != null) all[console] = values;
            }
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is InvalidOperationException) return all;
            throw;
        }
        return all;
    }
    internal static bool FromRun(Dictionary<string,object> capabilities,out string console,out Dictionary<string,string> values) {
        var own = capabilities.Get("title_own") as Dictionary<string,object>;
        console = own.Get("console") as string;
        values = Order.Contains(console) ? Values(own.Get("values")) : null;
        return values != null;
    }
    static Dictionary<string,string> Values(object raw) {
        var d = raw as Dictionary<string,object>;
        if (d == null) return null;
        var values = new Dictionary<string,string>();
        foreach (var pair in d) {
            string v = pair.Value is string ? (string)pair.Value
                : pair.Value != null && !(pair.Value is bool) && !(pair.Value is Dictionary<string,object>) && !(pair.Value is System.Collections.ArrayList)
                    ? Convert.ToString(pair.Value,CultureInfo.InvariantCulture) : null;
            if (!String.IsNullOrEmpty(pair.Key) && !String.IsNullOrEmpty(v)) values[pair.Key] = v;
        }
        return values.Count > 0 ? values : null;
    }
    static bool Same(Dictionary<string,string> a,Dictionary<string,string> b) {
        string v;
        return a.Count == b.Count && a.All(p => b.TryGetValue(p.Key,out v) && v == p.Value);
    }
    internal static string Mark(Dictionary<string,Dictionary<string,string>> all,string key,string choice) {
        if (all == null || key == null || choice == null) return null;
        var on = new List<string>();
        for (int i = 0; i < Order.Length; i++) {
            Dictionary<string,string> values; string v;
            if (all.TryGetValue(Order[i],out values) && values.TryGetValue(key,out v) && v == choice) on.Add(Letters[i]);
        }
        return on.Count == 0 ? null : String.Join("·",on.ToArray());
    }
    internal static string FrameRateChoice(string rate) { return rate == "0" ? "unlocked" : rate; }
    internal static string[] Marks(Dictionary<string,Dictionary<string,string>> all,string key,IEnumerable<string> choices) {
        return choices.Select(c => Mark(all,key,c)).ToArray();
    }
}
}
