// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string FrameWarpShot = "details-settings-warp";
    internal static readonly string[] FrameWarpKeys = {"frame_warp","frame_warp_reach","frame_warp_edges"};
    internal static readonly Dictionary<string,string> FrameWarpLabels = new Dictionary<string,string> {
        {"frame_warp","menu.frame_warp"}, {"frame_warp_reach","menu.frame_warp_reach"}, {"frame_warp_edges","menu.frame_warp_edges"} };

    internal string FrameWarpReachText(int tenths) { return (tenths / 10.0).ToString("0.0",locale.Culture) + "\u00B0"; }
    internal string[] FrameWarpEdgeChoices() { return GraphicsSettings.FrameWarpEdgeFills.Select(w => M("menu.frame_warp_edges." + w)).ToArray(); }
    string FrameWarpWhyNot(bool nvidia,Dictionary<string,object> caps,string generator) {
        if (!nvidia) return Capital(M("panel.not_nvidia"));
        if (ReflexLock(caps,generator) == ReflexOffer.Refused) return T("fgNotOffered");
        return AdapterSettings.Enabled && !AdapterSettings.Rtx(SettingsGpu,caps) ? M("panel.rtx_only") : null;
    }
    void FrameWarpRows(Panel card,GraphicsSettings g,bool edit,bool nvidia,Dictionary<string,object> caps) {
        string locked = FrameWarpWhyNot(nvidia,caps,g.FrameGenerator);
        bool on = g.FrameWarp && locked == null, free = edit && locked == null;
        string name = M(FrameWarpLabels["frame_warp"]);
        string file = locked == null ? NvidiaFileWhyNot(NvidiaFiles.FrameWarp) : null;
        if (file != null) on = free = false;
        Opt(card,name,When("frame_warp"),M("menu.frame_warp.help"),Switch(name,on,free,v => { g.FrameWarp = v; SaveGraphics(g); RefreshSection(); }),FrameWarpNote(locked ?? file,file != null,g,caps));
        string reach = M(FrameWarpLabels["frame_warp_reach"]), edges = M(FrameWarpLabels["frame_warp_edges"]);
        Opt(card,reach,When("frame_warp_reach"),M("menu.frame_warp_reach.help"),Segmented(reach,GraphicsSettings.FrameWarpReaches.Select(t => FrameWarpReachText(t)).ToArray(),
            Math.Max(0,Array.IndexOf(GraphicsSettings.FrameWarpReaches,g.FrameWarpReach)),i => { g.FrameWarpReach = GraphicsSettings.FrameWarpReaches[i]; SaveGraphics(g); },free && on));
        Opt(card,edges,When("frame_warp_edges"),M("menu.frame_warp_edges.help"),Segmented(edges,FrameWarpEdgeChoices(),
            Math.Max(0,Array.IndexOf(GraphicsSettings.FrameWarpEdgeFills,g.FrameWarpEdges)),i => { g.FrameWarpEdges = GraphicsSettings.FrameWarpEdgeFills[i]; SaveGraphics(g); },free && on));
    }
}
}
