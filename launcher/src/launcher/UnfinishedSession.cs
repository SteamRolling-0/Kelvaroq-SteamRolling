// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal const string RunningMark = "session-running.txt";
    internal const string LostCardMark = "dred-next-session.txt";
    internal static string LostCardSession(string home) {
        if (String.IsNullOrEmpty(home) || GpuMarkers.EngineRuns()) return null;
        string path = Path.Combine(home,LostCardMark);
        try {
            if (!File.Exists(path)) return null;
            Files.NoLinks(path);
            string line = (File.ReadLines(path).FirstOrDefault() ?? "").Trim();
            if (line.Length > 120) line = line.Substring(0,120);
            return line.Length > 0 ? line : "(empty)";
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; return null; }
    }
    internal static bool MarkersAfterLoss(string home) { return LostCardSession(home) != null; }
    string unfinishedSaid;
    internal static string UnfinishedSession(string home) {
        if (String.IsNullOrEmpty(home) || GpuMarkers.EngineRuns()) return null;
        string path = Path.Combine(home,RunningMark);
        try {
            if (!File.Exists(path)) return null;
            Files.NoLinks(path);
            string line = File.ReadLines(path).FirstOrDefault();
            line = (line ?? "").Trim();
            if (line.Length > 120) line = line.Substring(0,120);
            return line.Length > 0 ? line : "(empty)";
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; return null; }
    }
    void CheckUnfinished(bool atStart) {
        if (demo) return;
        string line = UnfinishedSession(home);
        if (line == null || line == unfinishedSaid) return;
        unfinishedSaid = line;
        Diagnostics.LauncherLog(home,"The last session did not end cleanly (" + RunningMark + ": " + line
            + "): its engine.1.log and gpu-markers-previous.txt go with the next report");
        if (atStart) Toast(T("lastSessionUnfinished"),null,"info",Btn(T("reportTitle"),delegate { ShowReport(null,true); },"Button",GlyphOf(0xE9D9)));
    }
}

internal static class P0ReportChecks {
    internal static void Run(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("p0Reports: " + what); };
        string home = Path.Combine(root,"p0-home"), data = Path.Combine(root,"p0-data");
        Directory.CreateDirectory(home); Directory.CreateDirectory(data);
        var p = new Preferences { language = "en", data = data, cache = Path.Combine(root,"p0-cache") };
        string app = Path.Combine(root,"p0-app");
        GpuMarkers.EngineProbe = () => false;
        try {
            need(Diagnostics.Parts.Of("logs/stalls.log") == "engine" && Diagnostics.Parts.Of("logs/benchmark/stalls.log") == "benchmark"
                && Diagnostics.Parts.Of("logs/" + Shell.RunningMark) == "engine","the parts of stalls.log and the session's mark");
            int engine = Diagnostics.Available(home,p,app)["engine"];
            File.WriteAllText(Path.Combine(data,"stalls.log"),"stall: frame 14183 not begun for 10027 ms; every thread's stack follows\n");
            need(Diagnostics.Available(home,p,app)["engine"] == engine + 1,"the game's stalls.log not joined");
            string run = Path.Combine(Benchmark.Runs(home),"20261210-020000");
            Directory.CreateDirectory(Path.Combine(run,"data"));
            int bench = Diagnostics.Available(home,p,app)["benchmark"];
            File.WriteAllText(Path.Combine(run,"data","stalls.log"),"stall: frame 900 not begun for 5015 ms\n");
            need(Diagnostics.Available(home,p,app)["benchmark"] == bench + 1,"the benchmark's stalls.log not joined");
            need(Shell.UnfinishedSession(home) == null,"a mark read where there is none");
            string mark = Path.Combine(home,Shell.RunningMark);
            File.WriteAllText(mark,"unix time 1796851200, process 12345, kelvaroq 0.3.1\n");
            need(Shell.UnfinishedSession(home) == "unix time 1796851200, process 12345, kelvaroq 0.3.1","the mark's line");
            need(Diagnostics.Available(home,p,app)["engine"] == engine + 2,"the mark not joined");
            GpuMarkers.EngineProbe = () => true;
            need(Shell.UnfinishedSession(home) == null,"an engine runs: the mark is its own session's");
            need(File.Exists(mark),"the mark touched");
            var t0 = new DateTime(2026,12,10,2,0,0,DateTimeKind.Utc);
            need(Shell.PicturesStallSeconds == 15 && !Shell.PicturesStalled(t0,t0.AddSeconds(14.9)) && Shell.PicturesStalled(t0,t0.AddSeconds(15)),"the pictures' watch");
            foreach (string code in Locale.Codes) need(new Locale(code).T("lastSessionUnfinished").Length > 0,"the notice in " + code);
        } finally { GpuMarkers.EngineProbe = null; }
        Console.WriteLine("p0Reports: stalls.log joined (game and benchmark), the unfinished session's mark read and joined, never touched; the pictures' watch at 15 s");
    }
}
}
