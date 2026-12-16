// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal sealed class SessionFacts {
    static readonly Regex Manifest = new Regex(@"the manifest of pipeline keys .*?\(package ([0-9]{1,5}(?:\.[0-9]{1,5}){0,3}), executable [0-9a-f]{8,64} age ([0-9]{1,4})\)",RegexOptions.Compiled);
    internal int? CommitLimitMb, CommitMarginLeastMb;
    internal bool LogRead, CapLauncher, CapMargin, CapPhysical;
    internal string CapSaid;
    internal string CapSource { get { return !LogRead ? null : CapSaid ?? (CapPhysical ? "physical" : CapMargin ? "margin" : CapLauncher ? "launcher" : "dxgi"); } }
    static readonly Regex CapLine = new Regex(@"card memory: cap source (dxgi|launcher|margin|physical), budget [0-9]{1,8} MB",RegexOptions.Compiled);
    static readonly Regex CommitLine = new Regex(@"commit margin ([0-9]{1,8}) MB \(([0-9]{1,8}) of ([0-9]{1,8}) MB committed",RegexOptions.Compiled);
    static readonly Regex LauncherCap = new Regex(@"card memory: budget [0-9]{1,8} MB; the lower of it and the system's holds",RegexOptions.Compiled);
    static readonly Regex MarginCap = new Regex(@"commit margin: the card's budget held at [0-9]{1,8} MB",RegexOptions.Compiled);
    static readonly Regex PhysicalCap = new Regex(@"card memory: physically tense",RegexOptions.Compiled);
    internal int? DisplayWidth, DisplayHeight, Refresh, OutputWidth, OutputHeight, FirstDraw, ManifestAge;
    internal Dictionary<string,string> Applied;
    internal string BenchScenario, BenchSha256, BenchShvi;
    static readonly Regex BenchLine = new Regex(@"bench: plugin=virage scenario=([A-Za-z0-9_.\-]{1,64}) sha256=([0-9a-f]{16}) shvi=([0-9a-f]{7,40}|-)\s*$",RegexOptions.Compiled);
    static readonly Regex AppliedLine = new Regex(@"applied: ((?:[a-z_]+=[A-Za-z0-9.\-]+ ?)+)$",RegexOptions.Compiled);
    static readonly string[] AppliedKeys = {"output","render","upscaler","mode","rt","frame_cap","fg","console","aa"};
    static readonly Dictionary<string,Regex> AppliedForms = new Dictionary<string,Regex> {
        {"output",new Regex(@"^(-|[0-9]{3,5}x[0-9]{3,5})$")}, {"render",new Regex(@"^(-|[0-9]{3,5}x[0-9]{3,5})$")},
        {"upscaler",new Regex(@"^(off|dlss|fsr|nis)$")}, {"mode",new Regex(@"^(-|[a-z_]{3,20})$")}, {"rt",new Regex(@"^(dxr|off)$")},
        {"frame_cap",new Regex(@"^(unlocked|[0-9]{1,4})$")}, {"fg",new Regex(@"^(off|dynamic|[0-9]{1,2}x)$")}, {"console",new Regex(@"^(series-x|series-s)$")},
        {"aa",new Regex(@"^(title)$")} };
    internal static Dictionary<string,string> AppliedFromOutput(string line) {
        var match = AppliedLine.Match(Ansi.Replace(line,""));
        return match.Success ? AppliedOf(match.Groups[1].Value) : null;
    }
    internal static Dictionary<string,string> AppliedOf(string fields) {
        var j = new Dictionary<string,string>(); bool any = false;
        foreach (string part in fields.Split(new[]{' '},StringSplitOptions.RemoveEmptyEntries)) {
            int eq = part.IndexOf('=');
            if (eq <= 0) continue;
            string key = part.Substring(0,eq), value = part.Substring(eq + 1);
            if (!AppliedKeys.Contains(key) || value.Length == 0 || value.Length > 32 || !AppliedForms[key].IsMatch(value)) continue;
            j[key] = value; any = true;
        }
        return any ? j : null;
    }
    internal string ManifestPackage;
    internal double? FirstDrawMs;
    static readonly Regex Ansi = new Regex(@"\x1b\[[0-?]*[ -/]*[@-~]",RegexOptions.Compiled);
    static readonly Regex Monitor = new Regex(@"display: the monitor the window opens on .*?\bwidth=([0-9]{3,5}) height=([0-9]{3,5})(?: refresh=(?:Some\()?([0-9]{1,4}))?",RegexOptions.Compiled);
    static readonly Regex Swap = new Regex(@"swap chain: presenting to a window width=([0-9]{3,5}) height=([0-9]{3,5})",RegexOptions.Compiled);
    static readonly Regex Drawn = new Regex(@"pipelines made by the title's threads at their first draw since the last line: ([0-9]{1,9}), ([0-9]{1,9}(?:\.[0-9]+)?) ms",RegexOptions.Compiled);
    internal static SessionFacts Read(string path) {
        var f = new SessionFacts();
        long count = 0; double ms = 0; bool any = false;
        try {
            using (var s = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
            using (var r = new StreamReader(s,Encoding.UTF8)) {
                string line;
                f.LogRead = true;
                while ((line = r.ReadLine()) != null) {
                    if (line.Length > 8192) continue;
                    line = Ansi.Replace(line,"");
                    var said = CapLine.Match(line);
                    if (said.Success) { f.CapSaid = said.Groups[1].Value; continue; }
                    if (LauncherCap.IsMatch(line)) { f.CapLauncher = true; continue; }
                    if (MarginCap.IsMatch(line)) { f.CapMargin = true; continue; }
                    if (PhysicalCap.IsMatch(line)) { f.CapPhysical = true; continue; }
                    var commit = CommitLine.Match(line);
                    if (commit.Success) {
                        int margin, limit;
                        if (Int32.TryParse(commit.Groups[1].Value,NumberStyles.None,CultureInfo.InvariantCulture,out margin) && Int32.TryParse(commit.Groups[3].Value,NumberStyles.None,CultureInfo.InvariantCulture,out limit)) {
                            f.CommitLimitMb = limit; f.CommitMarginLeastMb = f.CommitMarginLeastMb.HasValue ? Math.Min(f.CommitMarginLeastMb.Value,margin) : margin;
                        }
                        continue;
                    }
                    var m = Drawn.Match(line);
                    if (m.Success) { any = true; count += Int64.Parse(m.Groups[1].Value,CultureInfo.InvariantCulture); ms += Double.Parse(m.Groups[2].Value,CultureInfo.InvariantCulture); continue; }
                    m = Swap.Match(line);
                    if (m.Success) { f.OutputWidth = Number(m.Groups[1].Value); f.OutputHeight = Number(m.Groups[2].Value); continue; }
                    m = Manifest.Match(line);
                    if (m.Success) { f.ManifestPackage = m.Groups[1].Value; f.ManifestAge = Number(m.Groups[2].Value); continue; }
                    m = BenchLine.Match(line);
                    if (m.Success) { f.BenchScenario = m.Groups[1].Value; f.BenchSha256 = m.Groups[2].Value; f.BenchShvi = m.Groups[3].Value == "-" ? null : m.Groups[3].Value; continue; }
                    m = AppliedLine.Match(line);
                    if (m.Success) { var a = AppliedOf(m.Groups[1].Value); if (a != null) f.Applied = a; continue; }
                    m = Monitor.Match(line);
                    if (m.Success) { f.DisplayWidth = Number(m.Groups[1].Value); f.DisplayHeight = Number(m.Groups[2].Value); f.Refresh = m.Groups[3].Success ? Number(m.Groups[3].Value) : null; }
                }
            }
        } catch (IOException) {} catch (UnauthorizedAccessException) {}
        if (any) { f.FirstDraw = (int)Math.Min(count,10000000); f.FirstDrawMs = Math.Min(ms,1e9); }
        return f;
    }
    static int? Number(string s) {
        int n; return s != null && Int32.TryParse(s.Trim(),NumberStyles.None,CultureInfo.InvariantCulture,out n) ? (int?)n : null;
    }
}

internal static class BenchFacts {
    internal static readonly string[] RouteSteps = { "no_interposer", "signature", "load", "slinit", "adapter", "supported_dlssg", "supported_reflex",
        "supported_pcl", "set_device", "device_proxy", "native_queue", "swap_chain" };
    internal const int SlResultLeast = 1, SlResultMost = 39;
    internal static string Name(string s) {
        if (String.IsNullOrWhiteSpace(s)) return null;
        string clean = Regex.Replace(Regex.Replace(s,@"[^A-Za-z0-9 ()@.,+_-]"," "),@"\s+"," ").Trim();
        int first = 0;
        while (first < clean.Length && !Char.IsLetterOrDigit(clean[first])) first++;
        clean = clean.Substring(first);
        if (clean.Length > 96) clean = clean.Substring(0,96).TrimEnd();
        return clean.Length > 0 ? clean : null;
    }
}
}
