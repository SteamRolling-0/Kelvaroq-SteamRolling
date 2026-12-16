// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string RrVariable = "KELVAROQ_DLSS_RR";

    static bool? ForcedReconstruction(string value) {
        switch ((value ?? "").Trim()) {
            case "0": return false;
            case "1": return true;
            default: return null;
        }
    }

    static string ReconstructionBlock(bool model,bool titleAa,string rt,string last) {
        if (!model) return "model_missing";
        if (titleAa) return "upscaler_not_dlss";
        if (rt == "off") return "rt_off";
        switch (last) {
            case "no_dlss": case "driver_old": case "not_available": return last;
            default: return null;
        }
    }

    void RayReconstructionRow(Panel card,GraphicsSettings g,bool edit,bool dlss,bool titleAa,Dictionary<string,object> caps) {
        if (!dlss || Environment.GetEnvironmentVariable("KELVAROQ_DLSS_RR_UI") == "0") return;
        var report = caps == null || CapabilitiesStale() ? null : caps.Get("ray_reconstruction") as Dictionary<string,object>;
        string last = report == null ? null : report.Get("locked_id") as string;
        bool model = NvidiaFiles.Enabled ? NvidiaState(NvidiaFiles.RayReconstruction) != NvidiaFiles.State.Missing
            : demo || File.Exists(Path.Combine(Engine.Folder,"streamline","nvngx_dlssd.dll"));
        string reason = ReconstructionBlock(model,titleAa,g.RayTracingMode,last);
        string unverified = reason == null ? NvidiaFileWhyNot(NvidiaFiles.RayReconstruction) : null;
        bool? forced = ForcedReconstruction(Environment.GetEnvironmentVariable(RrVariable));
        string note = forced.HasValue ? GameMenu.Format(M("menu.status.forced"),RrVariable)
            : reason == null ? unverified : M("menu.dlss_rr.why." + reason);
        bool repair = !forced.HasValue && NvidiaFiles.Enabled && (reason == "model_missing" || unverified != null);
        string name = M("menu.dlss_rr");
        bool enabled = edit && !forced.HasValue && ((reason == null && unverified == null) || g.RayReconstruction);
        Opt(card,name,When("dlss_rr"),M("menu.dlss_rr.help"),Switch(name,forced ?? g.RayReconstruction,enabled,on => {
            g.RayReconstruction = on;
            SaveGraphics(g);
            RefreshSection();
        }),repair ? RepairNote(note) : LockNote(note));
    }
}
}
