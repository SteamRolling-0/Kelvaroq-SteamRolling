// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class ConsoleValuesChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("console marks: " + what); }
    static void Played(string dir,object titleOwn,string format = "kelvaroq-capabilities") {
        var root = new Dictionary<string,object> { {"format",format}, {"version",1}, {"title_own",titleOwn} };
        File.WriteAllText(Path.Combine(dir,"capabilities.json"),Files.Json.Serialize(root));
    }
    static Dictionary<string,object> Own(string console,Dictionary<string,object> values) {
        return new Dictionary<string,object> { {"console",console}, {"values",values} };
    }
    static void MarksMatch(Dictionary<string,Dictionary<string,string>> all,string when) {
        string[] consoles = {"series-s","series-x"}, letters = {"S","X"};
        foreach (var s in GameMenu.Settings.Where(x => x.Choices != null)) {
            var marks = ConsoleValues.Marks(all,s.Key,new string[]{null}.Concat(s.Choices));
            Need(marks[0] == null,when + ": the Default of " + s.Key + " is not marked");
            for (int i = 0; i < s.Choices.Length; i++) {
                var want = new List<string>();
                for (int c = 0; c < consoles.Length; c++) {
                    Dictionary<string,string> values; string v;
                    if (all.TryGetValue(consoles[c],out values) && values.TryGetValue(s.Key,out v) && v == s.Choices[i]) want.Add(letters[c]);
                }
                string expected = want.Count == 0 ? null : String.Join("·",want.ToArray());
                Need(marks[i + 1] == expected,when + ": " + s.Key + "=" + s.Choices[i] + " marked " + (marks[i + 1] ?? "none") + ", its values say " + (expected ?? "none"));
            }
        }
        var rates = ConsoleValues.Marks(all,"frame_rate",GraphicsSettings.MenuFrameRates.Select(r => ConsoleValues.FrameRateChoice(r)));
        for (int i = 0; i < rates.Length; i++)
            Need(rates[i] == ConsoleValues.Mark(all,"frame_rate",ConsoleValues.FrameRateChoice(GraphicsSettings.MenuFrameRates[i])),when + ": frame rate row " + i);
    }
    internal static void Run(string root) {
        string dir = Path.Combine(root,"console-marks");
        Directory.CreateDirectory(dir);
        var none = ConsoleValues.Take(dir);
        Need(none.Count == 0 && ConsoleValues.Mark(none,"directional_shadow_quality","high") == null && !File.Exists(Path.Combine(dir,ConsoleValues.FileName)),"nothing before a run");
        MarksMatch(none,"never played");
        Played(dir,Own("series-x",new Dictionary<string,object> { {"resolution","3840x2160"}, {"frame_rate","unlocked"}, {"directional_shadow_quality","high"},
            {"volumetrics_quality","high"}, {"taa","1"} }));
        var x = ConsoleValues.Take(dir);
        Need(x.Count == 1 && x.ContainsKey("series-x") && File.Exists(Path.Combine(dir,ConsoleValues.FileName)),"a Series X run kept");
        Need(ConsoleValues.Mark(x,"directional_shadow_quality","high") == "X" && ConsoleValues.Mark(x,"directional_shadow_quality","medium") == null,"Series X marks only");
        MarksMatch(x,"Series X played");
        Played(dir,Own("series-s",new Dictionary<string,object> { {"resolution","1920x1080"}, {"frame_rate","30"}, {"directional_shadow_quality","medium"},
            {"volumetrics_quality","high"}, {"taa","1"} }));
        var both = ConsoleValues.Take(dir);
        Need(both.Count == 2,"both profiles kept: " + both.Count);
        Need(ConsoleValues.Mark(both,"directional_shadow_quality","high") == "X" && ConsoleValues.Mark(both,"directional_shadow_quality","medium") == "S","each profile its mark");
        Need(ConsoleValues.Mark(both,"volumetrics_quality","high") == "S·X" && ConsoleValues.Mark(both,"taa","1") == "S·X","one S·X mark for a shared value");
        Need(ConsoleValues.Mark(both,"resolution","3840x2160") == "X" && ConsoleValues.Mark(both,"resolution","1920x1080") == "S","the resolution's");
        int unlocked = Array.IndexOf(GraphicsSettings.MenuFrameRates,"0"), thirty = Array.IndexOf(GraphicsSettings.MenuFrameRates,"30");
        var rates = ConsoleValues.Marks(both,"frame_rate",GraphicsSettings.MenuFrameRates.Select(r => ConsoleValues.FrameRateChoice(r)));
        Need(rates[unlocked] == "X" && rates[thirty] == "S" && rates[0] == null,"the frame rate's 0 is the catalogue's unlocked");
        MarksMatch(both,"both played");
        MarksMatch(ConsoleValues.Load(dir),"from the file");
        Need(ConsoleValues.Load(dir)["series-x"]["directional_shadow_quality"] == "high","the file holds the Series X values");
        Played(dir,Own("series-x",new Dictionary<string,object> { {"directional_shadow_quality","ultra"} }));
        var again = ConsoleValues.Take(dir);
        Need(ConsoleValues.Mark(again,"directional_shadow_quality","ultra") == "X" && ConsoleValues.Mark(again,"directional_shadow_quality","high") == null
            && ConsoleValues.Mark(again,"directional_shadow_quality","medium") == "S","a new run replaces its profile's values only");
        MarksMatch(again,"Series X again");
        var kept = Files.Json.Serialize(ConsoleValues.Load(dir));
        foreach (var bad in new object[] { null, Own("ps5",new Dictionary<string,object> { {"taa","2"} }), Own("series-s",null),
                Own("series-s",new Dictionary<string,object>()), "series-s" }) {
            Played(dir,bad);
            ConsoleValues.Take(dir);
            Need(Files.Json.Serialize(ConsoleValues.Load(dir)) == kept,"ignored: " + Files.Json.Serialize(bad));
        }
        Played(dir,Own("series-s",new Dictionary<string,object> { {"taa","2"} }),"something-else");
        ConsoleValues.Take(dir);
        Need(Files.Json.Serialize(ConsoleValues.Load(dir)) == kept,"another file's title_own ignored");
        File.WriteAllText(Path.Combine(dir,ConsoleValues.FileName),"{ not json");
        Need(ConsoleValues.Load(dir).Count == 0,"an unreadable file: no marks");
        Played(dir,Own("series-s",new Dictionary<string,object> { {"taa","2"} }));
        var fresh = ConsoleValues.Take(dir);
        Need(fresh.Count == 1 && ConsoleValues.Mark(fresh,"taa","2") == "S","written again after an unreadable file");
        MarksMatch(fresh,"after an unreadable file");
    }
}
}
