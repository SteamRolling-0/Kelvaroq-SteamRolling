// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal static class GraphicsGoal {
    internal const string Quality = "quality", Performance = "performance", Custom = "custom";
    internal static readonly string[] Goals = {Quality,Performance};
    internal const string Switch = "KELVAROQ_GRAPHICS_GOAL";
    internal static bool Offered { get { return Product.Enabled(Switch); } }
    internal static string Of(string stored) { return stored == Performance ? Performance : Quality; }
    internal static string Clean(string stored) { return stored == Performance || stored == Quality ? stored : null; }

    internal const int Traffic = 70, Crowd = 70, Distance = 80;
    internal static readonly string[][] TitleLowered = {
        new[]{"directional_shadow_quality","medium"}, new[]{"local_shadow_quality","low"}, new[]{"reflection_quality","low"} };
    internal const long FrameGenerationOver = 8;
    internal const long AdviseVram = 8;
    internal const int AdviseCores = 6;

    internal static string Advised(Hardware h) {
        var g = h == null ? null : h.Preferred;
        bool card = g != null && g.vram > 0, cores = h != null && h.physical > 0;
        if (!card && !cores) return null;
        if (card && Hardware.GiB(g.vram) <= AdviseVram) return Performance;
        if (cores && h.physical <= AdviseCores) return Performance;
        return Quality;
    }

    internal static Tuning For(Tuning t,string goal) {
        if (t == null || Of(goal) != Performance) return t;
        var p = t.Copy();
        p.Goal = Performance;
        if (p.Console != "series-s") { p.Console = "series-s"; p.Measured = null; p.ConsoleFamily = null; }
        p.StreamBudget = p.StreamOn("series-s");
        if (p.ScreenWidth > 0 && p.ScreenHeight > 0) p.FitOutput(p.ScreenWidth,p.ScreenHeight);
        p.DlssMode = "performance";
        p.TextureDetail = Math.Min(2,t.TextureDetail + 1);
        bool generates = p.VideoGiB > FrameGenerationOver && p.FrameGenerationOffered && p.TwoX;
        p.FrameGeneration = generates ? "2x" : "off";
        return p;
    }

    static readonly string[] Picked = {"upscaler","upscalerMode","resolution","rayTracing","frameGeneration","textureDetail","reflex"};
    static readonly string[] World = {"drawDistance","crowdDensity","trafficDensity"};
    internal const string TitlePrefix = "title.";

    internal static List<TuneChange> Settings(Tuning tuned,string goal,GraphicsSettings g,GameEntry game,Preferences p) {
        goal = Of(goal);
        var t = For(tuned,goal);
        var list = new List<TuneChange>();
        string console = t != null ? t.Console : goal == Performance ? "series-s" : null;
        if (console != null)
            list.Add(new TuneChange { Key = "console", Now = Shell.NextConsoleOf(g.ConsoleRequest,game != null ? game.console : null,p.console), Picked = console,
                Reason = goal == Performance ? "goal" : null });
        if (t != null)
            foreach (string key in Picked) { var c = Optimizer.Change(key,t,g,game,p,false); if (c != null) list.Add(c); }
        bool lighter = goal == Performance;
        list.Add(new TuneChange { Key = "drawDistance", Now = g.DrawDistance, Picked = lighter ? Distance : 100, Reason = lighter ? "goal" : null });
        list.Add(new TuneChange { Key = "crowdDensity", Now = g.CrowdDensity, Picked = lighter ? Crowd : 100, Reason = lighter ? "goal" : null });
        list.Add(new TuneChange { Key = "trafficDensity", Now = g.TrafficDensity, Picked = lighter ? Traffic : 100, Reason = lighter ? "goal" : null });
        foreach (var pair in TitleLowered) {
            var s = GameMenu.Find(pair[0]);
            list.Add(new TuneChange { Key = TitlePrefix + pair[0], Now = g.TitleChoice(pair[0],s.Choices), Picked = lighter ? pair[1] : null, Reason = lighter ? "goal" : null });
        }
        return list;
    }
    internal static List<TuneChange> Diff(Tuning tuned,string goal,GraphicsSettings g,GameEntry game,Preferences p) {
        return Settings(tuned,goal,g,game,p).Where(c => !Equals(c.Now,c.Picked)).ToList();
    }
    internal static string Shown(Tuning tuned,string stored,GraphicsSettings g,GameEntry game,Preferences p) {
        return Diff(tuned,stored,g,game,p).Count == 0 ? Of(stored) : Custom;
    }
    internal static List<TuneChange> Apply(Tuning tuned,string goal,GraphicsSettings g,GameEntry game,Preferences p) {
        goal = Of(goal);
        var t = For(tuned,goal);
        var changes = Diff(tuned,goal,g,game,p).Where(c => c.Key == "console").ToList();
        foreach (var c in changes) {
            string console = (string)c.Picked;
            if (game != null) {
                if (game.console != console) { game.shaders = "never"; game.prepared = 0; game.console = console; }
            } else p.console = console;
            if (g.ConsoleRequest != null && g.ConsoleRequest != console) g.ConsoleRequest = null;
        }
        var rest = Diff(tuned,goal,g,game,p).Where(c => c.Key != "console").ToList();
        changes.AddRange(rest);
        foreach (var c in rest) {
            switch (c.Key) {
                case "drawDistance": g.DrawDistance = (int)c.Picked; break;
                case "crowdDensity": g.CrowdDensity = (int)c.Picked; break;
                case "trafficDensity": g.TrafficDensity = (int)c.Picked; break;
                default:
                    if (c.Key.StartsWith(TitlePrefix,StringComparison.Ordinal)) g.SetTitleChoice(c.Key.Substring(TitlePrefix.Length),(string)c.Picked);
                    else if (t != null) Optimizer.Apply(new[]{ c },t,g,game,p,false);
                    break;
            }
        }
        if (t != null) g.SetRecommended(t);
        return changes;
    }
    internal static void ApplyFile(string goal,GraphicsSettings g) {
        bool lighter = Of(goal) == Performance;
        g.DrawDistance = lighter ? Distance : 100; g.CrowdDensity = lighter ? Crowd : 100; g.TrafficDensity = lighter ? Traffic : 100;
        foreach (var pair in TitleLowered) g.SetTitleChoice(pair[0],lighter ? pair[1] : null);
    }
}
}
