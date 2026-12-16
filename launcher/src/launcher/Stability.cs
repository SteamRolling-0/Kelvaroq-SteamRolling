// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.IO;
using System.Text.RegularExpressions;
using Doc = System.Collections.Generic.Dictionary<string,object>;

namespace Kelvaroq {
internal static class Stability {
    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_STABILITY_REPORT"); } }

    static readonly Regex Header = new Regex(@"\Av=1 unix=([0-9]{1,12}) pid=([0-9]{1,10}) phase=before origin=unknown\z");
    static readonly Regex End = new Regex(@"\Aorigin=(start_up|thread_error|title_return|title_quit|other_quit) code=([0-9]{1,10})\z");
    static readonly string[] Origins = { "unknown","start_up","thread_error","title_return","title_quit","other_quit" };
    static readonly Regex Ansi = new Regex(@"\x1b\[[0-?]*[ -/]*[@-~]");
    static readonly Regex Stall = new Regex(@"\A(?:\S+\s+)?WARN\s+kelvaroq_gpu::diag::stall: stability; profile=(series-s|series-x|unknown) frame_stall_ms=([0-9]{1,9}) pipelines=([0-9]{1,9}) resumed=(true|false)(?: last_pipeline_ms=([0-9]{1,9}))?\z");

    static void Exit(Doc d,string raw,int pid,DateTime started) {
        if (String.IsNullOrEmpty(raw) || raw.Length > 320 || !raw.EndsWith("\n",StringComparison.Ordinal)) return;
        var lines = raw.TrimEnd('\n').Split('\n');
        var head = Header.Match(lines[0]);
        if (lines.Length > 5 || !head.Success || head.Groups[2].Value != pid.ToString(CultureInfo.InvariantCulture)) return;
        long time = Int64.Parse(head.Groups[1].Value,CultureInfo.InvariantCulture);
        if (time < new DateTimeOffset(started).ToUnixTimeSeconds() || time > DateTimeOffset.UtcNow.ToUnixTimeSeconds()) return;
        d["thread"] = 0;
        d["origin"] = 0;
        foreach (var line in lines) {
            if (line == "phase=thread origin=unknown") d["thread"] = 1;
            var end = End.Match(line);
            uint code;
            if (!end.Success || !UInt32.TryParse(end.Groups[2].Value,out code)) continue;
            int kind = Array.IndexOf(Origins,end.Groups[1].Value);
            d[kind >= 4 ? "quit" : "origin"] = kind;
            d[kind >= 4 ? "quit_failed" : "failed"] = code == 0 ? 0 : 1;
        }
    }

    internal static Doc Read(string home,int pid,DateTime started,string stderr) {
        if (!Enabled || !Diagnostics.Enabled) return null;
        var d = new Doc();
        try {
            var path = Path.Combine(home,"exit-origin.txt");
            Files.NoLinks(path);
            Exit(d,Files.ReadOptional(path,320),pid,started);
        } catch (Exception e) { if (!Diagnostics.Unavailable(e) && !(e is InvalidDataException)) throw; }
        using (var input = new StringReader(stderr ?? "")) {
            string line;
            while ((line = input.ReadLine()) != null) {
                if (line.Length > 512 || !line.Contains("frame_stall_ms=")) continue;
                var m = Stall.Match(Ansi.Replace(line,"").TrimStart());
                if (!m.Success) continue;
                int ms = Int32.Parse(m.Groups[2].Value,CultureInfo.InvariantCulture);
                int done = Int32.Parse(m.Groups[3].Value,CultureInfo.InvariantCulture);
                if (ms < 5000 || ms > 604800000 || done > 100000000 ||
                    (d.ContainsKey("stall_ms") && ms < (int)d["stall_ms"])) continue;
                d["profile"] = m.Groups[1].Value == "series-s" ? 1 : m.Groups[1].Value == "series-x" ? 2 : 0;
                d["stall_ms"] = ms;
                d["pipelines"] = done;
                d["resumed"] = m.Groups[4].Value == "true" ? 1 : 0;
                d.Remove("last_pipeline_ms");
                int last;
                if (Int32.TryParse(m.Groups[5].Value,out last) && last <= ms) d["last_pipeline_ms"] = last;
            }
        }
        if (d.Count == 0) return null;
        Diagnostics.LauncherLog(home,"Stability " + Files.Json.Serialize(d));
        return d;
    }
}
}
