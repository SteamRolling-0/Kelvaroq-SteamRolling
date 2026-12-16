// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class DiagnosticChecks {
    static void Require(bool ok,string reason) { if (!ok) throw new InvalidOperationException(reason); }
    static Dictionary<string,string> Read(string zip) {
        using (var bytes = File.OpenRead(zip))
        using (var archive = new ZipArchive(bytes,ZipArchiveMode.Read)) {
            return archive.Entries.ToDictionary(e => e.FullName,e => {
                using (var r = new StreamReader(e.Open())) return r.ReadToEnd();
            });
        }
    }
    internal static void Run(string root,string home,Preferences p) {
        var profile = Path.Combine(root,"Users","SampleAccount");
        var privacy = new DiagnosticPrivacy(profile,"SampleAccount","sample-host");
        var app = Path.Combine(root,"application");
        var dest = Path.Combine(root,"exports");
        p.data = Path.Combine(profile,"data"); p.cache = Path.Combine(profile,"cache");
        p.executable = Path.Combine(profile,"private-install","private.exe");
        var empty = new Hardware();
        string system = DiagnosticSystem.Describe(p,empty,new Product.Receipt(),new Locale("en"),false,privacy);
        var first = Diagnostics.Write(home,p,app,dest,system,privacy,4096);
        var missing = Read(first);
        Require(missing.Count == 3 && missing["system.txt"].Contains("GPU: unknown") && missing["README.txt"].Contains("defaults"),"missing hardware or folders");
        Require(Regex.IsMatch(Path.GetFileName(first),@"^kelvaroq-diagnostics-\d{8}-\d{6}\.zip$"),"filename");
        Directory.CreateDirectory(app);
        string temp = Path.Combine(p.data,"12345678","temp"), pipelines = Path.Combine(p.cache,"pipelines");
        Directory.CreateDirectory(temp); Directory.CreateDirectory(pipelines);
        p.Write(home);
        var raw = Path.Combine(home,"settings");
        File.WriteAllText(raw,File.ReadAllText(raw).TrimEnd('}') + ",\"token\":\"sample-secret\"}");
        File.WriteAllText(Path.Combine(temp,"SampleAccount.crash.log"),profile.ToUpperInvariant() +
            "\r\nSampleAccount sample-host\r\nexception 0xc0000005\nAuthorization: Bearer sample-secret\n192.0.2.1\n" +
            "Cookie: theme=dark; sid=sample-cookie\ntoken: Basic sample-basic\n{\"access_token\": \"sample-token\", \"clientSecret\":\"sample-client\"}\n" +
            "LoadLibrary failed: nvngx_dlss.dll not found in C:\\Games\\Sample Studio\\Title\\bin\\nvngx_dlss.dll\nunknownOpaqueValue");
        File.WriteAllText(Path.Combine(p.data,"crashes.log"),"fatal exception 0x80",Encoding.Unicode);
        File.WriteAllText(Path.Combine(temp,"bad.crash.log"),"\0binary");
        File.WriteAllText(Path.Combine(temp,"save.dat"),"private-save");
        string game = Path.Combine(p.data,"installation");
        Directory.CreateDirectory(game); File.WriteAllText(Path.Combine(game,"MicrosoftGame.Config"),"");
        File.WriteAllText(Path.Combine(game,"never.crash.log"),"draws=999");
        File.WriteAllText(Path.Combine(pipelines,"precompiled-v1.txt"),"precompiled 123");
        File.WriteAllText(Path.Combine(home,"session.log"),"frame 24");
        var launch = new System.Diagnostics.ProcessStartInfo();
        launch.EnvironmentVariables["KELVAROQ_WIDE_THREADS"] = "7";
        Diagnostics.RecordLaunch(home,p,launch);
        File.WriteAllText(Path.Combine(home,"precompile.log"),"precompile total=14");
        File.WriteAllText(Path.Combine(app,"kelvaroq-1-1.csv"),"frame,draws\n1,999");
        File.SetLastWriteTimeUtc(Path.Combine(app,"kelvaroq-1-1.csv"),DateTime.UtcNow.AddDays(-1));
        File.WriteAllText(Path.Combine(app,"kelvaroq-2-2.csv"),"frame,draws\n2,3");
        string zip = Diagnostics.Write(home,p,app,dest,profile.Replace('\\','/') + " sample-host",privacy,4096);
        Require(zip != first && File.Exists(first),"no replacement on collision");
        var files = Read(zip);
        string all = String.Join("\n",files.Select(kv => kv.Key + "\n" + kv.Value));
        Require(files.Count == 10 && files.Keys.Count(k => k.StartsWith("logs/crash-")) == 2,"eligible sources");
        Require(files["system.txt"].Contains("%USERPROFILE%") && files["config/settings.json"].Contains("%USERPROFILE%"),"profile masking");
        Require(files["logs/monitor.csv"] == "frame,draws\n2,3\n" && all.Contains("exception 0xc0000005"),"diagnostic values");
        Require(files["logs/launcher.log"].Contains("KELVAROQ_WIDE_THREADS=7"),"profile at launch");
        Require(all.Contains("LoadLibrary failed: nvngx_dlss.dll not found in [folder]\\nvngx_dlss.dll"),"engine words kept");
        Require(all.Contains("\nunknownOpaqueValue\n"),"unknown words kept");
        foreach (string secret in new[]{"SampleAccount","sample-host","sample-secret","192.0.2.1","private-save","private.exe","999",
                                        "sample-cookie","sample-basic","sample-token","sample-client","Sample Studio"})
            Require(all.IndexOf(secret,StringComparison.OrdinalIgnoreCase) < 0,"private data: " + secret);
        Require(files.Keys.All(k => files["README.txt"].Contains(k)) && files["README.txt"].Contains("non-text"),"manifest");
        File.WriteAllText(Path.Combine(home,"session.log"),"draws=7");
        File.SetLastWriteTimeUtc(Path.Combine(home,"session.log"),DateTime.UtcNow.AddDays(1));
        var capped = Read(Diagnostics.Write(home,p,app,dest,system,privacy,10));
        Require(capped["logs/session.log"] == "draws=7\n" && capped["README.txt"].Contains("size limit"),"newest logs first");
        Require(capped.Where(kv => kv.Key.StartsWith("logs/")).Sum(kv => Encoding.UTF8.GetByteCount(kv.Value)) <= 10,"byte cap");
        var counts = Diagnostics.Available(home,p,app);
        Require(counts["engine"] == 1 && counts["crash"] == 3 && counts["shaders"] == 2 && counts["launcher"] == 1 && counts["monitor"] == 1,"available parts");
        var parts = new Diagnostics.Parts();
        parts.Included.Remove("engine"); parts.Included.Remove("system"); parts.Included.Remove("monitor");
        var chosen = Read(Diagnostics.Write(home,p,app,dest,system,privacy,4096,parts));
        Require(!chosen.ContainsKey("logs/session.log") && !chosen.ContainsKey("system.txt") && !chosen.ContainsKey("config/settings.json") && !chosen.ContainsKey("logs/monitor.csv"),"left out");
        Require(chosen.ContainsKey("logs/launcher.log") && chosen.Keys.Count(k => k.StartsWith("logs/crash-")) == 2 && chosen.ContainsKey("logs/precompile.log"),"kept");
        Require(chosen["README.txt"].Contains("Left out by the person") && chosen["README.txt"].Contains("logs/session.log") && chosen["README.txt"].Contains("system.txt"),"manifest of choices");
        string older = Path.Combine(Benchmark.Runs(home),"20261207-101500"), newest = Path.Combine(Benchmark.Runs(home),"20261207-161000");
        Directory.CreateDirectory(Path.Combine(older,"shvi")); Directory.CreateDirectory(Path.Combine(newest,"shvi"));
        File.WriteAllText(Path.Combine(older,"scenario.jsonl"),"{\"event\":\"finish\",\"name\":\"session\"}\n");
        File.WriteAllText(Path.Combine(newest,"scenario.jsonl"),"{\"event\":\"error\",\"name\":\"flight_position_mismatch\"}\n");
        File.WriteAllText(Path.Combine(newest,"shvi","shvi.log"),"host dll " + profile + "\\shvi_core.dll loaded\ntitle: object lock guard on\n");
        File.WriteAllText(Path.Combine(newest,"frames.csv"),"elapsed_seconds\n1\n");
        Require(Diagnostics.Available(home,p,app)["benchmark"] == 2,"benchmark part: " + Diagnostics.Available(home,p,app)["benchmark"]);
        var sent = Read(Diagnostics.Write(home,p,app,dest,system,privacy,4096));
        Require(sent.ContainsKey("logs/benchmark/scenario.jsonl") && sent["logs/benchmark/scenario.jsonl"].Contains("flight_position_mismatch")
            && sent.ContainsKey("logs/benchmark/shvi.log") && sent["logs/benchmark/shvi.log"].Contains("object lock guard on")
            && !sent["logs/benchmark/shvi.log"].Contains("SampleAccount") && !sent.ContainsKey("logs/benchmark/frames.csv"),"benchmark run in the report");
        string frames = Path.Combine(newest,"presents.csv");
        File.WriteAllText(frames,"qpc_ticks,qpc_hz,swap_chain,generated\n112253310060,10000000,0000027A007C7BD0,0\n" + profile + " SampleAccount\n"
            + "112253476727,10000000,0000027A007C7BD0,1\n112253643394,10000000,0000031B00AA0010,0\n112253810061,10000000,0000027A007C7BD0,0\n");
        Require(Diagnostics.Available(home,p,app)["benchmark"] == 3,"benchmark part with its frame file: " + Diagnostics.Available(home,p,app)["benchmark"]);
        var timed = Read(Diagnostics.Write(home,p,app,dest,system,privacy,4096));
        string carried = timed.ContainsKey("logs/benchmark/presents.csv") ? timed["logs/benchmark/presents.csv"] : "";
        Require(carried == "qpc_ticks,qpc_hz,swap_chain,generated\n112253310060,10000000,0000000000000001,0\n112253476727,10000000,0000000000000001,1\n"
            + "112253643394,10000000,0000000000000002,0\n112253810061,10000000,0000000000000001,0\n","frame file in the report: " + carried);
        Require(timed["README.txt"].Contains("logs/benchmark/presents.csv  (4 frames"),"frame file in the manifest");
        int kept, total;
        string last = Encoding.ASCII.GetString(Diagnostics.Presents(frames,40 + 2 * 41,out kept,out total));
        Require(kept == 2 && total == 4 && last.StartsWith("qpc_ticks,") && last.Contains("112253643394,") && last.Contains("112253810061,") && !last.Contains("112253476727,"),
            "frame file capped to its last lines: " + kept + " of " + total);
        File.WriteAllText(frames,"qpc_ticks,qpc_hz,swap_chain,generated\n");
        Require(Diagnostics.Presents(frames,1 << 20,out kept,out total) == null && !Read(Diagnostics.Write(home,p,app,dest,system,privacy,4096)).ContainsKey("logs/benchmark/presents.csv"),
            "an empty frame file stays out");
        var noBench = new Diagnostics.Parts(); noBench.Included.Remove("benchmark");
        Require(!Read(Diagnostics.Write(home,p,app,dest,system,privacy,4096,noBench)).Keys.Any(k => k.StartsWith("logs/benchmark/")),"benchmark part left out");
        foreach (var code in Locale.Codes) Require(new Locale(code).T("exportDiagnostics").Length > 0,"locale");
        string mfg = Path.Combine(home,"games","0123456789abcdef","mfg-unlocker");
        Directory.CreateDirectory(mfg);
        File.WriteAllText(Path.Combine(mfg,"RTXMFG-Universal.json"),"{\"followGame\": true, \"multiplier\": 4}");
        File.WriteAllText(Path.Combine(mfg,"RTXMFG-Universal.status.json"),"{\"loaded\": true, \"config\": \"" + profile.Replace("\\","\\\\") + "\\x.json\"}");
        var games = Read(Diagnostics.Write(home,p,app,dest,system,privacy,4096));
        Require(games["config/games/0123456789abcdef/mfg-unlocker/RTXMFG-Universal.json"].Contains("\"multiplier\": 4"),"MFG Unlocker settings");
        string state = games["config/games/0123456789abcdef/mfg-unlocker/RTXMFG-Universal.status.json"];
        Require(state.Contains("\"loaded\": true") && state.IndexOf("SampleAccount",StringComparison.OrdinalIgnoreCase) < 0,"MFG Unlocker state, masked");
        Require(games["README.txt"].Contains("config/games/0123456789abcdef/mfg-unlocker/RTXMFG-Universal.status.json"),"manifest of MFG Unlocker");
    }
}
}
