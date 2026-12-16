// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static partial class WindowsEvents {
    internal static string FirstBurst(string window,IEnumerable<Event> reports,DiagnosticPrivacy privacy,
                                      Func<string,string,List<Event>,int,string> collect) {
        var providers = Drivers.Where(d => d != "Microsoft-Windows-WHEA-Logger")
            .Concat(new[]{"amdwddmg","Microsoft-Windows-DxgKrnl"});
        string gpu = "(" + String.Join(" or ",providers.Select(d => "Provider[@Name='" + d + "']")) + ")";
        var anchors = new List<Event>();
        string reason = collect("System","*[System[" + gpu + " and EventID=141 and " + window + "]]",anchors,1);
        const string label = "\nfirst 141 burst: ";
        if (reason != null) return label + "System not read (" + reason + ")\n";
        var wer = reports.Where(e => Is(e.Provider,Reporting) && e.Id == 1001
            && (e.Text ?? "").IndexOf("LiveKernelEvent",StringComparison.OrdinalIgnoreCase) >= 0 && KernelCode(e.Text) == "141")
            .OrderBy(e => e.Time).ToList();
        Event first = anchors.FirstOrDefault() ?? wer.FirstOrDefault();
        if (first == null) return label + "none in window\n";
        DateTime time = Utc(first.Time);
        DateTime second = time.AddTicks(-(time.Ticks % TimeSpan.TicksPerSecond)), end = second.AddSeconds(1);
        string range = "TimeCreated[@SystemTime>='" + Iso(second) + "' and @SystemTime<'" + Iso(end) + "']";
        var records = new List<Event>();
        reason = collect("System","*[System[" + gpu + " and (EventID=141 or EventID=4101) and " + range + " and " + window + "]]",records,Most + 1);
        var text = new StringBuilder(label).Append(second.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",Inv))
            .Append(anchors.Count == 0 ? " (Application LiveKernelEvent 141)\n" : " (System 141)\n");
        if (reason != null) text.Append("System not read (").Append(reason).Append(")\n");
        var burst = records.Concat(wer.Where(e => Utc(e.Time) >= second && Utc(e.Time) < end))
            .OrderBy(e => e.Time).ToList();
        var kept = burst.Take(Most).ToList();
        if (!kept.Any(e => e.Time == first.Time && e.Id == first.Id && Is(e.Provider,first.Provider))) {
            if (kept.Count == Most) kept.RemoveAt(kept.Count - 1);
            kept.Add(first);
        }
        foreach (var e in kept.OrderBy(e => e.Time)) AppendEvent(text,e,privacy);
        if (burst.Count > Most) text.Append("additional events omitted\n");
        return text.ToString();
    }
}
}
