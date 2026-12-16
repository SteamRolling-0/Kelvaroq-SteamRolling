// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class NextLaunch {
    internal const string Title = "title_settings.", Dlc = "dlc.";

    internal static Dictionary<string,string> Of(GraphicsSettings g,string overlay) {
        var said = new Dictionary<string,string>();
        foreach (var pair in GraphicsSettings.Effects)
            if (pair.Value == "next_start") said[pair.Key] = Word(g.InForce(pair.Key));
        foreach (var pair in GraphicsSettings.NextStartValues) {
            string now = Word(g.InForce(pair.Key));
            said[pair.Key] = pair.Value.Contains(now) ? now : "";
        }
        foreach (var s in GameMenu.Settings) {
            if (SettingsChanged.EngineKeys.Contains(s.Key) || Shell.WhenOf(s) != "next") continue;
            object v;
            said[Title + s.Key] = g.TitleSettings.TryGetValue(s.Key,out v) ? Word(v) : "";
        }
        said[Dlc + "enabled"] = GameMenu.Truthy(GameMenu.SectionField(overlay,"dlc","enabled"),true) ? "on" : "off";
        var off = Shell.DlcDisabled(GameMenu.SectionField(overlay,"dlc","disabled"));
        foreach (string addon in Shell.DlcAddons) said[Dlc + addon] = off.Contains(addon) ? "off" : "on";
        return said;
    }
    internal static Dictionary<string,string> Read(string settingsHome) {
        string overlay = null;
        try { overlay = File.ReadAllText(OverlayKey.PathIn(settingsHome)); }
        catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException || Diagnostics.Unavailable(e))) throw; }
        return Of(GraphicsSettings.Load(settingsHome),overlay);
    }
    internal static List<string> Changed(Dictionary<string,string> started,Dictionary<string,string> now) {
        var changed = new List<string>();
        if (started == null || now == null) return changed;
        foreach (var pair in started) {
            string was;
            if (!now.TryGetValue(pair.Key,out was) || was != pair.Value) changed.Add(pair.Key);
        }
        return changed;
    }
    static string Word(object v) {
        if (v == null) return "";
        if (v is bool) return (bool)v ? "true" : "false";
        return Convert.ToString(v,CultureInfo.InvariantCulture);
    }
}

internal sealed partial class Shell {
    Dictionary<string,string> launchedNext;
    void TakeLaunched(string settingsHome) {
        try { launchedNext = NextLaunch.Read(settingsHome); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; launchedNext = null; }
    }
    void NextChangedRows() {
        fileNext.Clear();
        if (!playing || launchedNext == null || current == null || current != playGame) return;
        Dictionary<string,string> now;
        try { now = demo ? NextLaunch.Of(CurrentGraphics(),OverlayText()) : NextLaunch.Read(SettingsHome); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; return; }
        foreach (string key in NextLaunch.Changed(launchedNext,now)) {
            string caption = NextCaption(key);
            if (caption != null) fileNext.Add(caption);
        }
    }
    internal string NextCaption(string key) {
        switch (key) {
            case "dlss_preset": return M("panel.dlss_preset");
            case "vram_limit_mb": return M(AdapterSettings.Enabled ? "panel.limit" : "panel.vram_limit");
            case "alias_share": return M("panel.alias_share");
            case "texture_budget": return M("panel.texture_budget");
            case "console_request": return M("panel.console");
            case "ray_tracing_mode": return T("rayTracing");
            case "mfg_unlocker": return T("mfgOption");
            case "dlss_fg_rtx2030": return M(DlssFgRtx2030.MenuKey);
            case "xefg_mfg": return M(XefgMfg.MenuKey);
            case "vendor_latency": { string maker = LatencyMaker(); return maker != null ? M(LowLatency.NameKey(maker)) : null; }
            case "frame_generator": return GameMenu.Label(Setting("frame_generator"),locale.Code,false);
            case "display.shape": return M("menu.shape");
            case "display.lines": return GameMenu.Label(Setting("resolution"),locale.Code,false);
            case "display.wide_ui": return M("menu.wide_ui");
            case "display.monitor": return T("displayMonitor");
            case "display.width": case "display.height": case "display.refresh": return T("displaySize");
            case "display.tearing": return T("displayTearing");
            case "display.hdr": return M("menu.hdr");
            case "display.hdr_peak": return M("menu.hdr_peak");
            case "display.hdr_paper_white": return M("menu.hdr_paper_white");
            case "display.hdr_black": return M("menu.hdr_black");
            case NextLaunch.Dlc + "enabled": return M("menu.dlc.all");
        }
        string label;
        if (PerformanceLabels.TryGetValue(key,out label)) return M(label);
        if (key.StartsWith(NextLaunch.Dlc,StringComparison.Ordinal)) return M("menu.dlc." + key.Substring(NextLaunch.Dlc.Length));
        if (key.StartsWith(NextLaunch.Title,StringComparison.Ordinal)) {
            var s = GameMenu.Settings.FirstOrDefault(x => x.Key == key.Substring(NextLaunch.Title.Length));
            return s == null ? null : GameMenu.Label(s,locale.Code,false);
        }
        return null;
    }
}
}
