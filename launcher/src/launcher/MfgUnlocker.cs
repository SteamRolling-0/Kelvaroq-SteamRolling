// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class MfgUnlocker {
    internal const string Version = "1.7.3";
    internal const string Field = "mfg_unlocker";
    internal const string Env = "KELVAROQ_MFG_UNLOCKER";
    internal const string Folder = "mfg-unlocker";
    internal const string ConfigName = "RTXMFG-Universal.json", StatusName = "RTXMFG-Universal.status.json";
    internal static readonly TimeSpan AfterScene = TimeSpan.FromSeconds(60);
    internal static readonly string[] Multipliers = {"3x","4x","6x"};
    internal static readonly string[] Causes = {"before_world","entering_world"};

    internal static bool On(GraphicsSettings g) { object v = g.Field(Field); return !(v is bool) || (bool)v; }
    internal static void Set(GraphicsSettings g,bool on) { g.SetField(Field,on ? null : (object)false); }
    internal static bool ByDefault(GraphicsSettings g) { return g.Field(Field) == null; }
    internal const string DefaultOnLine = "MFG Unlocker on by default: no mfg_unlocker in graphics.json";
    internal static string Forced(string value) { return String.IsNullOrWhiteSpace(value) ? null : value.Trim(); }
    internal static string Forced() { return Forced(Environment.GetEnvironmentVariable(Env)); }
    internal static string Lock(string variable,string forcedText) { return Forced(variable) == null ? null : GameMenu.Format(forcedText,Env); }
    internal static bool? ForcedOn(string value) {
        string v = (Forced(value) ?? "").ToLowerInvariant();
        if (v == "0" || v == "off" || v == "false" || v == "no") return false;
        if (v == "1" || v == "on" || v == "true" || v == "yes" || v == "force") return true;
        return null;
    }
    internal static bool Effective(GraphicsSettings g,string variable) { return ForcedOn(variable) ?? On(g); }

    internal static string FamilyReason(Gpu g) {
        if (g == null) return null;
        if (!g.Rtx) return "no_target";
        int series = g.RtxSeries;
        if (series >= 50) return "rtx50_native";
        if (series == 40) return null;
        if (series == 30) return "rtx30_no_streamline";
        if (series == 20) return "rtx20_no_streamline";
        return "unknown_card";
    }
    internal static bool Packaged(string engineFolder) {
        return File.Exists(Path.Combine(engineFolder,Folder,"MFGUnlocker.dll")) && File.Exists(Path.Combine(engineFolder,"RTX40MFG-UI.ini"));
    }

    internal static string ConfigPath(string settingsHome) { return Path.Combine(settingsHome,Folder,ConfigName); }
    internal static string StatusPath(string settingsHome) { return Path.Combine(settingsHome,Folder,StatusName); }
    internal static int ConfigMultiplier(string choice) { int m = FrameGen.Multiplier(choice); return m < 2 ? 2 : m > 6 ? 6 : m; }
    internal static string Config(string choice) {
        return "{\"followGame\": true, \"mode\": \"follow\", \"multiplier\": " + ConfigMultiplier(choice).ToString(CultureInfo.InvariantCulture) +
            ", \"dynamicTargetFrameRate\": 0, \"dlssgPreset\": 0, \"dlssgDefaults\": 1, \"dlssSrPreset\": 0, \"dlssRrPreset\": 0, \"vsyncMode\": 0," +
            " \"reflexFrameLimitFps\": 0, \"xemfgStandalone\": 0, \"xessVulkan\": false, \"updatedBy\": \"kelvaroq-launcher\"}";
    }
    internal static bool WriteConfig(string settingsHome,GraphicsSettings g,string variable) {
        if (!Effective(g,variable)) return false;
        Files.WriteAtomic(ConfigPath(settingsHome),Config(g.FrameGeneration));
        return true;
    }
    internal static void Prepare(ProcessStartInfo start,string settingsHome,GraphicsSettings g) {
        start.EnvironmentVariables["RTX_MFG_CONFIG_PATH"] = ConfigPath(settingsHome);
        start.EnvironmentVariables["RTX_MFG_STATUS_PATH"] = StatusPath(settingsHome);
        Directory.CreateDirectory(Path.Combine(settingsHome,Folder));
        WriteConfig(settingsHome,g,start.EnvironmentVariables[Env]);
    }

    static readonly Regex Asked = new Regex(@"^mfg unlocker\s+(loading|loaded|not loaded)\b",RegexOptions.Compiled | RegexOptions.IgnoreCase);
    static readonly Regex Scene = new Regex(@"^scene\s+shown:",RegexOptions.Compiled | RegexOptions.IgnoreCase);
    internal static readonly Regex Traced = new Regex(@"^\d{4}-\d\d-\d\dT\S+\s+(?:TRACE|DEBUG|INFO|WARN|ERROR)\s+\S+?:\s(.*)$",RegexOptions.Compiled);
    internal static string Said(string raw) {
        if (raw == null || (raw.IndexOf("mfg unlocker",StringComparison.OrdinalIgnoreCase) < 0 && raw.IndexOf("scene",StringComparison.OrdinalIgnoreCase) < 0)) return null;
        string text = Journal.Clean(raw).Trim();
        var traced = Traced.Match(text);
        if (traced.Success) text = traced.Groups[1].Value.Trim();
        var m = Asked.Match(text);
        if (m.Success) return m.Groups[1].Value.ToLowerInvariant();
        return Scene.IsMatch(text) ? "scene" : null;
    }

    internal static string FallbackCause(bool abnormal,bool optionOn,bool forced,bool asked,DateTime? sceneAt,DateTime endedAt) {
        if (!abnormal || !optionOn || forced || !asked) return null;
        if (!sceneAt.HasValue) return "before_world";
        return endedAt - sceneAt.Value < AfterScene ? "entering_world" : null;
    }
    internal static string Words(string cause) { return cause == "entering_world" ? "entering the world" : "before the world"; }
    internal static string ReportLine(string status,string cause) {
        return "mfg unlocker fallback: turned off for the next session by the launcher (exit " + status + ", " + Words(cause) + ")";
    }
    internal static bool TurnOff(string settingsHome,GameEntry game,int code,string status,string cause,string report,string logHome,DateTime now) {
        var g = GraphicsSettings.Load(settingsHome);
        if (g.ReadOnly) return false;
        Set(g,false); g.Save(settingsHome,"launcher");
        if (game != null) game.mfgFallback = new MfgFallback { at = now.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture), code = code, cause = cause };
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(logHome,"MFG Unlocker turned off for the next session of this game: the session with it stopped " + Words(cause) + " (exit " + status + ")");
        AppendToReport(report,ReportLine(status,cause));
        return true;
    }
    internal static void AppendToReport(string report,string line) {
        try {
            if (report != null && File.Exists(report)) {
                Files.NoLinks(report);
                string before = File.ReadAllText(report);
                File.AppendAllText(report,(before.Length == 0 || before.EndsWith("\n") ? "" : "\n") + line + "\n",new UTF8Encoding(false));
            }
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static void Reactivate(string settingsHome,GameEntry game,string variable) {
        var g = GraphicsSettings.Load(settingsHome);
        if (!g.ReadOnly) { Set(g,true); g.Save(settingsHome,"launcher"); }
        if (game != null) game.mfgFallback = null;
        WriteConfig(settingsHome,g,variable);
    }
    internal static MfgFallback Shown(GameEntry game,GraphicsSettings g) {
        return game != null && game.mfgFallback != null && !On(g) ? game.mfgFallback : null;
    }

    internal static string[] Status(MfgReport last,Gpu gpu,bool on,bool packaged) {
        if (last != null && last.ReasonId == "rtx2030_route") return new[]{"mfgRtx2030Route"};
        if (last != null && last.ReasonId != "not_asked") {
            string id = last.ReasonId ?? "";
            if (last.Loaded) return on ? new[]{id == "forced" ? "mfgLoadedForced" : "mfgLoaded",null,last.Most} : new[]{"mfgOffNext"};
            switch (id) {
                case "rtx50_native": return new[]{"mfgRtx50"};
                case "rtx30_no_streamline": case "rtx20_no_streamline": return new[]{"mfgRtx2030Route"};
                case "no_target": return new[]{"mfgNoTarget"};
                case "unknown_card": return new[]{"mfgUnknownCard"};
                case "off_by_player": case "off_by_env": break;
                case "files_missing": return on ? new[]{"mfgNotLoaded","mfgWhyFilesMissing",Plain(last.Reason)} : new[]{"mfgOffNext"};
                case "files_changed": return on ? new[]{"mfgNotLoaded","mfgWhyFilesChanged",Plain(last.Reason)} : new[]{"mfgOffNext"};
                case "settings_changed": return on ? new[]{"mfgNotLoaded","mfgWhySettingsChanged",Plain(last.Reason)} : new[]{"mfgOffNext"};
                case "load_failed": return on ? new[]{"mfgNotLoaded","mfgWhyLoadFailed",Plain(last.Reason)} : new[]{"mfgOffNext"};
                default: return on ? new[]{"mfgNotLoaded",null,Plain(last.Reason) ?? id} : new[]{"mfgOffNext"};
            }
        }
        if (gpu == null) return null;
        switch (FamilyReason(gpu)) {
            case "rtx50_native": return new[]{"mfgRtx50"};
            case "rtx30_no_streamline": case "rtx20_no_streamline": return new[]{"mfgRtx2030Route"};
            case "no_target": return new[]{"mfgNoTarget"};
            case "unknown_card": return new[]{"mfgUnknownCard"};
        }
        if (!on) return new[]{"mfgOffNext"};
        return packaged ? new[]{"mfgNext"} : new[]{"mfgNotPackaged"};
    }
    static string Plain(string reason) { return String.IsNullOrWhiteSpace(reason) ? null : reason.Trim().TrimEnd('.'); }
}

internal sealed class MfgReport {
    internal bool? Setting;
    internal bool Loaded;
    internal string Version, ReasonId, Reason, Most;
    internal static MfgReport From(Dictionary<string,object> root) {
        var b = root == null ? null : root.Get(MfgUnlocker.Field) as Dictionary<string,object>;
        if (b == null) return null;
        return new MfgReport {
            Setting = b.Get("setting") is bool ? (bool?)(bool)b.Get("setting") : null,
            Loaded = b.Get("loaded") is bool && (bool)b.Get("loaded"),
            Version = b.Get("version") as string, ReasonId = b.Get("reason_id") as string,
            Reason = b.Get("reason") as string, Most = b.Get("most") as string,
        };
    }
    internal static MfgReport Read(string capabilities) { return From(FrameGen.Read(capabilities)); }
}

internal sealed class MfgFallback {
    public string at { get; set; }
    public int code { get; set; }
    public string cause { get; set; }
    internal bool Valid { get { return MfgUnlocker.Causes.Contains(cause) && at != null && at.Length <= 40; } }
}

internal static class DlssFgRtx2030 {
    internal const string Field = "dlss_fg_rtx2030";
    internal const string MenuKey = "menu.dlss_fg_route";
    internal const string Env = "KELVAROQ_DLSS_FG_RTX2030";
    internal const string FallbackVariable = "KELVAROQ_DLSS_ROUTE_FALLBACK";
    internal const string Most = "2x";
    internal const string Bound4 = "4x";
    internal const string MfgVariable = "KELVAROQ_DLSS_ROUTE_MFG";
    internal static string Bound(string mfgVariable) { return mfgVariable != null && mfgVariable.Trim() == "0" ? Most : Bound4; }
    internal const string OfferEarlySwitch = "KELVAROQ_ROUTE_OFFER_EARLY";
    internal static bool OfferEarly { get { return Product.Enabled(OfferEarlySwitch); } }

    internal static bool On(GraphicsSettings g) { object v = g.Field(Field); return !(v is bool) || (bool)v; }
    internal static void Set(GraphicsSettings g,bool on) { g.SetField(Field,on ? null : (object)false); }
    internal static string Lock(string variable,string forcedText) { return MfgUnlocker.Forced(variable) == null ? null : GameMenu.Format(forcedText,Env); }

    internal static bool Card(string tier,int familySeries) {
        if (!String.IsNullOrEmpty(tier) && tier != "unknown" && tier != "not_checked") return tier == "rtx20" || tier == "rtx30";
        return familySeries == 20 || familySeries == 30;
    }
    internal static string FailedWhy(DlssFgRtx2030Report last) {
        if (last == null || last.State != "failed") return null;
        switch (last.ReasonId) {
            case "sr_failed": return "dlssFg2030WhySr";
            case "streamline_refused": case "streamline_gave_up": return "dlssFg2030WhyStreamline";
            case "unlocker_files_missing": return "mfgWhyFilesMissing";
            case "unlocker_files_changed": return "mfgWhyFilesChanged";
            case "unlocker_settings_changed": return "mfgWhySettingsChanged";
            case "unlocker_load_failed": case "unlocker_not_loaded": return "mfgWhyLoadFailed";
            default: return "dlssFg2030WhyOther";
        }
    }

    internal const string ThirdPartyFile = "version.dll";
    internal static bool ThirdParty(DlssFgRtx2030Report last,string engineFolder) {
        if (engineFolder != null && Directory.Exists(engineFolder)) return File.Exists(Path.Combine(engineFolder,ThirdPartyFile));
        return last != null && last.State == "off" && last.ReasonId == "third_party_ngx";
    }

    static readonly Regex TakenLine = new Regex(@"^mfg unlocker\s+DLSS frame generation on an RTX 20 or 30 \(unofficial, experimental\): taken on this (\S+) \((\w+)\)",
        RegexOptions.Compiled);
    internal static string Said(string raw) {
        if (raw == null || raw.IndexOf(": taken on this ",StringComparison.Ordinal) < 0) return null;
        string text = Journal.Clean(raw).Trim();
        var traced = MfgUnlocker.Traced.Match(text);
        if (traced.Success) text = traced.Groups[1].Value.Trim();
        var m = TakenLine.Match(text);
        if (!m.Success) return null;
        string tier = m.Groups[1].Value, why = m.Groups[2].Value;
        if (why == "forced") return "forced";
        return why == "on" && (tier == "rtx20" || tier == "rtx30") ? "on" : null;
    }
    internal static string FallbackCause(bool abnormal,bool optionOn,bool forced,string taken,DateTime? sceneAt,DateTime endedAt) {
        if (!abnormal || !optionOn || forced || taken != "on") return null;
        if (!sceneAt.HasValue) return "before_world";
        return endedAt - sceneAt.Value < MfgUnlocker.AfterScene ? "entering_world" : null;
    }
    internal static string ReportLine(string status,string cause) {
        return "dlss route fallback: DLSS frame generation on an RTX 20 or 30 turned off for the next session by the launcher (exit " + status + ", "
            + MfgUnlocker.Words(cause) + ")";
    }
    internal static bool TurnOff(string settingsHome,GameEntry game,int code,string status,string cause,string report,string logHome,DateTime now) {
        var g = GraphicsSettings.Load(settingsHome);
        if (g.ReadOnly) return false;
        Set(g,false); g.Save(settingsHome,"launcher");
        if (game != null) game.routeFallback = new MfgFallback { at = now.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture), code = code, cause = cause };
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(logHome,"DLSS frame generation on an RTX 20 or 30 turned off for the next session of this game: the session with it stopped "
            + MfgUnlocker.Words(cause) + " (exit " + status + ")");
        MfgUnlocker.AppendToReport(report,ReportLine(status,cause));
        return true;
    }
    internal static void Reactivate(string settingsHome,GameEntry game) {
        var g = GraphicsSettings.Load(settingsHome);
        if (!g.ReadOnly) { Set(g,true); g.Save(settingsHome,"launcher"); }
        if (game != null) game.routeFallback = null;
    }
    internal static MfgFallback Shown(GameEntry game,GraphicsSettings g) {
        return game != null && game.routeFallback != null && !On(g) ? game.routeFallback : null;
    }
    internal static MfgFallback Prepare(ProcessStartInfo start,GameEntry game,GraphicsSettings g) {
        var mark = Shown(game,g);
        if (mark != null) start.EnvironmentVariables[FallbackVariable] = mark.cause;
        else start.EnvironmentVariables.Remove(FallbackVariable);
        return mark;
    }
}

internal sealed class DlssFgRtx2030Report {
    internal bool? Setting;
    internal string State, ReasonId, Reason, Tier, Most, Step;
    internal bool? DisplayElsewhere;
    internal int? SlResult;
    internal bool Experimental;
    internal static DlssFgRtx2030Report From(Dictionary<string,object> root) {
        var b = root == null ? null : root.Get(DlssFgRtx2030.Field) as Dictionary<string,object>;
        if (b == null) return null;
        return new DlssFgRtx2030Report {
            Setting = b.Get("setting") is bool ? (bool?)(bool)b.Get("setting") : null,
            State = b.Get("state") as string, ReasonId = b.Get("reason_id") as string, Reason = b.Get("reason") as string,
            Tier = b.Get("tier") as string, Most = b.Get("most") as string,
            DisplayElsewhere = b.Get("display_elsewhere") is bool ? (bool?)(bool)b.Get("display_elsewhere") : null,
            Step = b.Get("step") is string && BenchFacts.RouteSteps.Contains((string)b.Get("step")) ? (string)b.Get("step") : null,
            SlResult = b.Get("sl_result") is int && (int)b.Get("sl_result") >= BenchFacts.SlResultLeast && (int)b.Get("sl_result") <= BenchFacts.SlResultMost ? (int?)(int)b.Get("sl_result") : null,
            Experimental = b.Get("experimental") is bool && (bool)b.Get("experimental"),
        };
    }
    internal static DlssFgRtx2030Report Read(string capabilities) { return From(FrameGen.Read(capabilities)); }
}
}
