// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class ReflexOffer {
    internal const string Variable = "KELVAROQ_REFLEX_OFFER_EARLY";
    internal static bool Early { get { return Product.Enabled(Variable); } }
    internal const string Xell = "xell", Refused = "refused";

    internal static bool XellRan(Dictionary<string,object> caps) {
        var generation = caps.Get("frame_generation") as Dictionary<string,object>;
        var xess = generation.Get("xess") as Dictionary<string,object>;
        return Object.Equals(xess.Get("available"),true);
    }
    internal static bool XessNext(string generator) {
        string forced = Environment.GetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR");
        if (!String.IsNullOrEmpty(forced)) return String.Equals(forced.Trim(),"xess",StringComparison.OrdinalIgnoreCase);
        return generator == "xess";
    }
    internal static string Lock(Gpu gpu,Dictionary<string,object> caps,string generator,bool playing,bool early) {
        if (AdapterSettings.Reflex(gpu,caps)) return null;
        if (!early || gpu == null || !gpu.Nvidia || !XellRan(caps)) return Refused;
        return playing || XessNext(generator) ? Xell : null;
    }
}
}
