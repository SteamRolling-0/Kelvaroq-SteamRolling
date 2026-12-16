// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal sealed class EngineOffer {
    internal bool? Available;
    internal string Reason, Version, Most;
    internal bool Known { get { return Available.HasValue; } }
    internal static EngineOffer Of(object block) {
        var d = block as Dictionary<string,object>;
        var o = new EngineOffer();
        if (d == null || d.Get("reason_id") as string == "not_asked") return o;
        if (d.Get("available") is bool) o.Available = (bool)d.Get("available");
        o.Reason = d.Get("reason") as string;
        o.Version = d.Get("version") as string;
        o.Most = d.Get("most") as string;
        return o;
    }
    internal static EngineOffer Upscaler(Dictionary<string,object> caps,string name) { return Of((caps.Get("upscalers") as Dictionary<string,object>).Get(name)); }
    internal static bool Stale(DateTime writtenUtc,DateTime? lastLaunchUtc) { return lastLaunchUtc.HasValue && writtenUtc < lastLaunchUtc.Value; }
    internal static string Refusal(EngineOffer said,bool stale) {
        return said.Available == false && !stale ? (String.IsNullOrWhiteSpace(said.Reason) ? "" : said.Reason.Trim()) : null;
    }
    internal static EngineOffer AntiLag(Dictionary<string,object> caps) { return Of(caps.Get("anti_lag")); }
    internal static string AntiLagState(Dictionary<string,object> caps,bool stale) {
        if (stale) return null;
        var block = caps.Get("anti_lag") as Dictionary<string,object>;
        string state = block.Get("state") as string;
        var offer = Of(block);
        switch (state) {
            case "bypassed": return block.Get("available") == null && block.Get("reason_id") as string == "not_asked" ? state : null;
            case "unavailable": return offer.Available == false ? state : null;
            case "on": case "off": case "pending": case "paused": case "failed":
                return offer.Available == true ? state : null;
            default: return null;
        }
    }
    internal static EngineOffer XessGeneration(Dictionary<string,object> caps) {
        var fg = caps.Get("frame_generation") as Dictionary<string,object>;
        return Of(fg.Get("xess") ?? (fg.Get("generators") as Dictionary<string,object>).Get("xess"));
    }
}
}
