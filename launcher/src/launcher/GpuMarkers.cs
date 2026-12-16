// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class GpuMarkers {
    internal static readonly string[] Names = {"gpu-markers.txt","gpu-markers-previous.txt"};
    internal const string ArchiveFolder = "gpu-markers";
    internal static Func<bool> EngineProbe;
    internal static bool EngineRuns() { return EngineProbe != null ? EngineProbe() : Product.EnginePids().Any(); }

    internal static int Archive(string home,DateTime nowUtc) {
        if (String.IsNullOrEmpty(home) || EngineRuns()) return 0;
        int moved = 0;
        string folder = Path.Combine(home,ArchiveFolder);
        string stamp = nowUtc.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture);
        foreach (string name in Names) {
            string from = Path.Combine(home,name);
            try {
                if (!File.Exists(from)) continue;
                Files.NoLinks(from);
                Directory.CreateDirectory(folder);
                string kind = name == Names[0] ? "last" : "previous";
                string to = Path.Combine(folder,stamp + "-" + kind + ".txt");
                for (int n = 2; File.Exists(to) && n < 100; n++) to = Path.Combine(folder,stamp + "-" + kind + "-" + n.ToString(CultureInfo.InvariantCulture) + ".txt");
                File.Move(from,to);
                moved++;
            } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        }
        Prune(folder);
        return moved;
    }
    static void Prune(string folder) {
        try {
            if (!Directory.Exists(folder)) return;
            foreach (var old in new DirectoryInfo(folder).GetFiles("*.txt").OrderByDescending(f => f.Name,StringComparer.Ordinal).Skip(LogFiles.CrashesKept)) {
                try { old.Delete(); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
            }
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
}

internal static class GpuMarkersChecks {
    internal static void Run(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("gpuMarkers: " + what); };
        string home = Path.Combine(root,"markers-home"); Directory.CreateDirectory(home);
        Func<string,string> at = n => Path.Combine(home,n);
        string last = "kelvaroq 0.3.1 GPU markers, process 12345\nstarted unix time 1796851200, written unix time 1796851931, rewrite 732, flushed 731, frame 19544 being made\n"
            + "entered without leaving: a list (frame 19543, pass 4112907, submission 88231 on queue 0) > phase 46: ray-traced local shadows (frame 19543, pass 4112915)\n";
        File.WriteAllText(at("gpu-markers.txt"),last);
        File.WriteAllText(at("gpu-markers-previous.txt"),last.Replace("12345","12000"));
        File.WriteAllText(at("session-running.txt"),"unix time 1796851200, process 12345, kelvaroq 0.3.1\n");
        var p = new Preferences { language = "en", data = Path.Combine(root,"markers-data"), cache = Path.Combine(root,"markers-cache") };
        string app = Path.Combine(root,"markers-app");
        bool running = true;
        GpuMarkers.EngineProbe = () => running;
        try {
            need(Diagnostics.Parts.Of("logs/gpu-markers.txt") == "engine" && Diagnostics.Parts.Of("logs/gpu-markers-previous.txt") == "engine","not in the engine part");
            int during = Diagnostics.Available(home,p,app)["engine"];
            need(GpuMarkers.Archive(home,new DateTime(2026,12,10,1,25,0,DateTimeKind.Utc)) == 0 && File.Exists(at("gpu-markers.txt")) && File.Exists(at("gpu-markers-previous.txt")),
                "touched while an engine runs");
            running = false;
            int after = Diagnostics.Available(home,p,app)["engine"];
            need(after == during + 3,"not joined once no engine runs (" + during + ", " + after + ")");
            need(GpuMarkers.Archive(home,new DateTime(2026,12,10,1,25,0,DateTimeKind.Utc)) == 2,"not archived");
            string folder = Path.Combine(home,GpuMarkers.ArchiveFolder);
            need(!File.Exists(at("gpu-markers.txt")) && !File.Exists(at("gpu-markers-previous.txt")) && File.Exists(Path.Combine(folder,"20261210-012500-last.txt"))
                && File.Exists(Path.Combine(folder,"20261210-012500-previous.txt")) && File.ReadAllText(Path.Combine(folder,"20261210-012500-last.txt")) == last,"archived under their time");
            need(File.Exists(at("session-running.txt")),"session-running.txt touched");
            need(Diagnostics.Available(home,p,app)["engine"] == during + 1,"joined again after the archive");
            need(GpuMarkers.Archive(home,DateTime.UtcNow) == 0,"nothing left to archive");
            File.WriteAllText(at("gpu-markers.txt"),last);
            need(GpuMarkers.Archive(home,new DateTime(2026,12,10,1,25,0,DateTimeKind.Utc)) == 1 && File.Exists(Path.Combine(folder,"20261210-012500-last-2.txt")),"the same second overwritten");
            for (int i = 0; i < 25; i++) File.WriteAllText(Path.Combine(folder,"20261201-0000" + i.ToString("D2",CultureInfo.InvariantCulture) + "-last.txt"),"x");
            File.WriteAllText(at("gpu-markers.txt"),last);
            GpuMarkers.Archive(home,new DateTime(2026,12,11,0,0,0,DateTimeKind.Utc));
            var kept = Directory.GetFiles(folder,"*.txt").Select(Path.GetFileName).OrderByDescending(n => n,StringComparer.Ordinal).ToList();
            need(kept.Count == LogFiles.CrashesKept && kept[0] == "20261211-000000-last.txt","the newest " + LogFiles.CrashesKept + " kept: " + kept.Count);
        } finally { GpuMarkers.EngineProbe = null; }
        Console.WriteLine("gpuMarkers: joined to the engine part while no engine runs, archived once a report is made (the newest 20 kept), session-running.txt left alone");
    }
}
}
