// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    string LatencyMaker() {
        return LowLatency.Maker(LowLatency.OneRow,SettingsGpu,LatencyCapabilities());
    }
    Dictionary<string,object> LatencyCapabilities() {
        return CapabilitiesStale() ? null : EngineCapabilities();
    }
    string LatencyLock(string maker) {
        return LowLatency.Lock(maker,LatencyCapabilities(),AntiLagReporting,Environment.GetEnvironmentVariable,M);
    }
    void MakerLatencyRow(Panel card,GraphicsSettings g,bool edit,string maker) {
        var reflex = Setting("reflex");
        var caps = LatencyCapabilities();
        string name = M(LowLatency.NameKey(maker)), locked = LatencyLock(maker) ?? MenuLock(reflex);
        TextBlock below = LockNote(locked);
        if (locked == null) {
            string waits = playing ? LowLatency.WaitNote(maker,caps,g.VendorLatency,M) : null;
            string said = waits ?? LowLatency.Sample(maker,caps,AntiLagReporting,M);
            if (said != null) { below = Text(said,12.5,P("Muted")); below.Margin = new Thickness(0,6,0,0); }
        }
        Opt(card,name,When("reflex"),M(LowLatency.HelpKey(maker)),LockedSegments(name,
            new[]{M("off"),M("on"),GameMenu.Choice("boost",locale.Code)},
            LowLatency.Shown(maker,g.Reflex,g.AntiLag,g.VendorLatency,Environment.GetEnvironmentVariable),
            new[]{null,null,LowLatency.HasBoost(maker) ? null : M("menu.latency.no_boost")},
            i => { LowLatency.Choose(g,maker,i); SaveGraphics(g); },edit && locked == null),below,null,"reflex");
    }
}
}
