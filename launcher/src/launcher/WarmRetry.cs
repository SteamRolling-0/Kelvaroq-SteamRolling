// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal sealed class WarmRetry {
    public bool essentialPending { get; set; }
    public bool completePending { get; set; }
    public bool retried { get; set; }

    internal const string Switch = "KELVAROQ_WARMUP_RECOVERY";
    internal static bool Enabled {
        get { return (Environment.GetEnvironmentVariable(Switch) ?? "1") == "1"; }
    }

    internal static bool Blocked(GameEntry g,bool full,string release) {
        WarmRetry state;
        return Enabled && g.prepRetries != null && g.prepRetries.TryGetValue(release,out state) && state != null && state.retried
            && (full ? state.completePending : state.essentialPending);
    }

    internal static WarmRetry Begin(GameEntry g,bool full,bool automatic,string release) {
        if (!Enabled) return null;
        if (g.prepRetries == null) g.prepRetries = new Dictionary<string,WarmRetry>();
        WarmRetry state;
        if (!g.prepRetries.TryGetValue(release,out state) || state == null) g.prepRetries[release] = state = new WarmRetry();
        if (automatic && (full ? state.completePending : state.essentialPending)) state.UseRetry();
        if (full) state.completePending = true;
        else state.essentialPending = true;
        return state;
    }

    internal void UseRetry() {
        if (retried) throw new Problem("warmRetryHeld");
        retried = true;
    }

    internal static void Finish(GameEntry g,bool full) {
        WarmRetry state;
        string release = Product.Version;
        if (!Enabled || g.prepRetries == null || !g.prepRetries.TryGetValue(release,out state) || state == null) return;
        if (full) state.completePending = false;
        else state.essentialPending = false;
        if (!state.retried && !state.essentialPending && !state.completePending) g.prepRetries.Remove(release);
    }
}
}
