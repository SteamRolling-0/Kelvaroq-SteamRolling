// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using Doc = System.Collections.Generic.Dictionary<string,object>;

namespace Kelvaroq {
internal static class StabilityChecks {
    static void Check(bool ok,string reason) {
        if (!ok) throw new InvalidOperationException("stability: " + reason);
    }

    static void Report(string home) {
        var privacy = new DiagnosticPrivacy(home,"synthetic-account","synthetic-host");
        var prefs = new Preferences { data = Path.Combine(home,"data"), cache = Path.Combine(home,"cache") };
        string file = Diagnostics.Write(home,prefs,Path.Combine(home,"app"),Path.Combine(home,"out"),"fixture",privacy,1 << 20);
        using (var zip = new ZipArchive(File.OpenRead(file),ZipArchiveMode.Read)) {
            Check(zip.GetEntry("logs/exit-origin.txt") == null,"raw milestones");
            using (var reader = new StreamReader(zip.GetEntry("logs/launcher.log").Open())) {
                string log = reader.ReadToEnd();
                Check(log.Contains("Stability ") && log.Contains("stall_ms") && log.Contains("30500") && log.Contains("origin"),"report observations");
                Check(!log.Contains("pid=") && !log.Contains("synthetic-account") && !log.Contains("@"),"identifying fields");
            }
        }
        Console.WriteLine("stability: report bytes=" + new FileInfo(file).Length.ToString(CultureInfo.InvariantCulture));
    }

    internal static void Run(string home) {
        string[] names = { "KELVAROQ_STABILITY_REPORT","KELVAROQ_LAUNCHER_DIAGNOSTICS" };
        var before = names.Select(k => Environment.GetEnvironmentVariable(k)).ToArray();
        try {
            Directory.CreateDirectory(home);
            Environment.SetEnvironmentVariable(names[0],null);
            Environment.SetEnvironmentVariable(names[1],"1");
            var now = DateTimeOffset.UtcNow;
            string file = Path.Combine(home,"exit-origin.txt");
            string header = "v=1 unix=" + now.ToUnixTimeSeconds().ToString(CultureInfo.InvariantCulture) + " pid=37 phase=before origin=unknown\n";
            File.WriteAllText(file,header + "phase=thread origin=unknown\norigin=title_return code=1\nsynthetic-account@example.invalid\n");
            string tail = "stability; profile=series-s frame_stall_ms=30500 pipelines=4 resumed=true last_pipeline_ms=29000";
            Check(Stability.Read(home,38,now.UtcDateTime,"WARN guest: " + tail) == null,"foreign child");
            Check(Stability.Read(home,37,now.UtcDateTime.AddSeconds(3),"") == null,"stale launch");
            var d = Stability.Read(home,37,now.UtcDateTime,"WARN kelvaroq_gpu::diag::stall: " + tail);
            Check(d != null && (int)d["origin"] == 3 && (int)d["failed"] == 1 && (int)d["thread"] == 1 &&
                (int)d["profile"] == 1 && (int)d["pipelines"] == 4 && (int)d["resumed"] == 1,"child evidence");
            Report(home);
            File.WriteAllText(file,new string('x',321));
            Check(Stability.Read(home,37,now.UtcDateTime,"") == null,"oversized file");
            Environment.SetEnvironmentVariable(names[0],"0");
            Check(Stability.Read(home,37,now.UtcDateTime,"WARN kelvaroq_gpu::diag::stall: " + tail) == null,"off switch");
        } finally {
            for (int i = 0; i < names.Length; ++i) Environment.SetEnvironmentVariable(names[i],before[i]);
        }
    }
}
}
