// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed class FrameGen {
    internal static readonly string[] Choices = {"off","2x","3x","4x","5x","6x","8x","dynamic"};
    internal static readonly string[] Generators = {"dlss","fsr"};
    internal static readonly string[] Asked = {"dlss","fsr","xess"};
    internal static bool Experimental(string choice) { return choice == "dynamic" || Multiplier(choice) >= 3; }
    internal static int Multiplier(string choice) { return choice != null && choice.EndsWith("x") ? Int32.Parse(choice.TrimEnd('x')) : 0; }

    internal readonly Dictionary<string,bool> Available = Asked.ToDictionary(g => g,g => false);
    internal readonly Dictionary<string,HashSet<string>> Accepts = Asked.ToDictionary(g => g,g => new HashSet<string>());
    internal EngineOffer XessOffer = new EngineOffer();
    internal readonly HashSet<string> AfterGame = new HashSet<string>();
    internal readonly Dictionary<string,List<string>> EngineWarnings = new Dictionary<string,List<string>>();
    internal readonly Dictionary<string,string> EngineReason = new Dictionary<string,string>();
    internal readonly Dictionary<string,string> ReasonId = new Dictionary<string,string>();
    internal double? BaseFps;
    internal MeasuredBase Measured;
    internal int RtxSeries;
    internal long VideoMemoryGiB;
    internal bool FromEngine;
    internal bool DlssNeedsHags;
    internal bool? HagsReason;
    internal MfgReport MfgReport;
    internal string Mfg;
    internal string Tier;
    internal DlssFgRtx2030Report Route;
    internal bool RouteOn;
    internal string RouteBound;
    internal bool RouteOff;
    internal XefgReport XefgReport;
    internal string Xefg;
    internal bool? Intel;
    internal bool Dlss { get { return Available["dlss"]; } }
    internal bool Fsr { get { return Available["fsr"]; } }

    internal static readonly string[] ByRuntime = {"5x","6x"};
    internal int? RuntimeMost;
    internal void OfferByRuntime(int? most) {
        RuntimeMost = most.HasValue && most.Value > 0 ? most : null;
        foreach (string c in ByRuntime) {
            Accepts["dlss"].Remove(c); AfterGame.Remove(c);
            if (!RuntimeMost.HasValue) AfterGame.Add(c);
            else if (Multiplier(c) - 1 <= RuntimeMost.Value) Accepts["dlss"].Add(c);
        }
    }

    internal static FrameGen For(Gpu g,bool fsrPackaged,string tier,int? runtimeMost = null) {
        var f = new FrameGen();
        if (fsrPackaged) { f.Available["fsr"] = true; f.Accepts["fsr"].Add("2x"); }
        if (g == null) return f;
        f.RtxSeries = g.RtxSeries; f.VideoMemoryGiB = Hardware.GiB(g.vram); f.Intel = g.vendor == 0x8086;
        if (g.Rtx && g.RtxSeries >= 50) {
            f.Available["dlss"] = true;
            foreach (var c in new[]{"2x","3x","4x"}) f.Accepts["dlss"].Add(c);
            foreach (var c in new[]{"8x","dynamic"}) f.AfterGame.Add(c);
        } else if (g.Rtx && g.RtxSeries >= 40) {
            f.Available["dlss"] = true; f.Accepts["dlss"].Add("2x");
        }
        if (f.Available["dlss"]) f.OfferByRuntime(runtimeMost);
        f.BaseFps = tier == "high" ? 42 : tier == "medium" ? 34 : tier == "low" || tier == "below" ? 26 : (double?)null;
        return f;
    }
    internal static FrameGen FromFile(string path) { return From(Read(path)); }
    internal static FrameGen From(Dictionary<string,object> root) {
        try {
            if (root == null) return null;
            var f = new FrameGen { FromEngine = true };
            var card = root.Get("card") as Dictionary<string,object>;
            string tier = card == null ? null : card.Get("tier") as string;
            f.Tier = tier;
            f.RtxSeries = GpuFamily.OfTier(tier);
            if (card != null && card.Get("video_memory_mb") != null) f.VideoMemoryGiB = (long)(Convert.ToDouble(card.Get("video_memory_mb")) / 1024 + 0.5);
            var fps = root.Get("base_fps") as Dictionary<string,object>;
            if (fps != null) {
                object v = fps.Get("stable_minute") ?? fps.Get("judged");
                if (v != null) f.BaseFps = Convert.ToDouble(v);
            }
            f.Measured = MeasuredBase.Of(root);
            f.MfgReport = MfgReport.From(root);
            f.Route = DlssFgRtx2030Report.From(root);
            f.XefgReport = XefgReport.From(root);
            f.Intel = XefgMfg.IntelSaid(f.XefgReport == null ? null : f.XefgReport.Family,tier);
            f.XessOffer = EngineOffer.XessGeneration(root);
            var fg = root.Get("frame_generation") as Dictionary<string,object>;
            var generators = fg == null ? null : fg.Get("generators") as Dictionary<string,object>;
            foreach (var name in Generators) {
                var g = generators == null ? null : generators.Get(name) as Dictionary<string,object>;
                if (g == null) continue;
                f.Available[name] = g.Get("available") is bool && (bool)g.Get("available");
                string reasonId = g.Get("reason_id") as string, reason = g.Get("reason") as string;
                if (reasonId != null) f.ReasonId[name] = reasonId;
                if (reasonId == "not_asked" || (reason != null && reason.StartsWith("the layer does not answer the title's upscaler",StringComparison.Ordinal))) {
                    f.Available[name] = false;
                    continue;
                }
                if (reason != null && reason.Length > 0) f.EngineReason[name] = reason;
                if (name == "dlss" && g.ContainsKey("reason_id")) f.HagsReason = reasonId == "hags_off";
                if (name == "dlss" && g.Get("runtime_max_generated") != null) {
                    int most = Convert.ToInt32(g.Get("runtime_max_generated"));
                    if (most > 0) f.RuntimeMost = most;
                }
                var multipliers = g.Get("multipliers") as Dictionary<string,object>;
                if (multipliers == null) continue;
                foreach (var pair in multipliers) {
                    var m = pair.Value as Dictionary<string,object>;
                    if (m == null || !(m.Get("accepted") is bool) || !(bool)m.Get("accepted")) continue;
                    f.Accepts[name].Add(pair.Key);
                    var list = m.Get("warnings") as System.Collections.ArrayList;
                    if (list != null && list.Count > 0) f.EngineWarnings[name + ":" + pair.Key] = list.Cast<object>().Select(o => Convert.ToString(o)).ToList();
                }
            }
            if (f.HagsReason == true) {
                f.Available["dlss"] = true; f.DlssNeedsHags = true;
                if (f.Accepts["dlss"].Count == 0 && f.RtxSeries >= 40) {
                    f.Accepts["dlss"].Add("2x");
                    if (f.RtxSeries >= 50) { f.Accepts["dlss"].Add("3x"); f.Accepts["dlss"].Add("4x"); foreach (var c in new[]{"8x","dynamic"}) f.AfterGame.Add(c); }
                    f.OfferByRuntime(f.RuntimeMost);
                }
            }
            return f;
        } catch (Exception e) {
            if (e is ArgumentException || e is InvalidOperationException || e is FormatException || e is InvalidCastException) return null;
            throw;
        }
    }
    internal void MfgNext(bool on,bool packaged) {
        Mfg = null;
        if (RtxSeries != 40) return;
        foreach (var c in MfgUnlocker.Multipliers) AfterGame.Remove(c);
        var last = MfgReport;
        bool family = last == null || last.ReasonId == "not_asked" || last.ReasonId == "off_by_player" || last.ReasonId == "off_by_env";
        Mfg = !on ? "off" : !packaged ? "not_loaded" : family || last.Loaded ? "on" : "not_loaded";
        if (Mfg != "on") foreach (var c in MfgUnlocker.Multipliers) Accepts["dlss"].Remove(c);
        else if (Available["dlss"] && (family || !MfgUnlocker.Multipliers.Any(c => Accepts["dlss"].Contains(c))))
            foreach (var c in MfgUnlocker.Multipliers) Accepts["dlss"].Add(c);
    }
    internal void RouteNext(bool on,bool fsrPackaged) {
        RouteNext(on,fsrPackaged,false,DlssFgRtx2030.OfferEarly,DlssFgRtx2030.Bound(Environment.GetEnvironmentVariable(DlssFgRtx2030.MfgVariable)));
    }
    internal void RouteNext(bool on,bool fsrPackaged,bool thirdParty,bool early,string bound) {
        RouteOn = false; RouteOff = false; RouteBound = null;
        if (RtxSeries != 20 && RtxSeries != 30) return;
        if (early && !thirdParty && RouteEarly(on,fsrPackaged,bound)) return;
        if (Route == null || Route.State != "on") return;
        if (!on) { RouteFamily(fsrPackaged); return; }
        string most = Choices.Contains(Route.Most) && Multiplier(Route.Most) >= 2 ? Route.Most : DlssFgRtx2030.Most;
        if (!Available["dlss"] && !EngineReason.ContainsKey("dlss")) {
            Available["dlss"] = true; Accepts["dlss"].Clear(); RouteUpTo(most);
            Available["fsr"] = false; Accepts["fsr"].Clear();
        }
        if (Available["dlss"] && DlssNeedsHags && Accepts["dlss"].Count == 0) RouteUpTo(most);
        RouteOn = true;
    }
    void RouteFamily(bool fsrPackaged) {
        Available["dlss"] = false; Accepts["dlss"].Clear(); AfterGame.Clear(); EngineReason.Remove("dlss"); ReasonId.Remove("dlss"); DlssNeedsHags = false;
        foreach (var key in EngineWarnings.Keys.Where(k => k.StartsWith("dlss:",StringComparison.Ordinal)).ToList()) EngineWarnings.Remove(key);
        Available["fsr"] = fsrPackaged; Accepts["fsr"].Clear(); EngineReason.Remove("fsr"); ReasonId.Remove("fsr");
        if (fsrPackaged) Accepts["fsr"].Add("2x");
    }
    static readonly string[] EarlyOff = {"off_by_player","off_after_failed_start","not_asked"};
    bool RouteEarly(bool on,bool fsrPackaged,string bound) {
        if (Route != null && Route.State != "on" && !(Route.State == "off" && (Route.ReasonId == null || EarlyOff.Contains(Route.ReasonId)))) return false;
        if (!on) { RouteFamily(fsrPackaged); RouteOff = true; return true; }
        Available["dlss"] = true; Accepts["dlss"].Clear(); AfterGame.Clear(); EngineReason.Remove("dlss"); ReasonId.Remove("dlss");
        RouteUpTo(bound);
        Available["fsr"] = false; Accepts["fsr"].Clear(); EngineReason.Remove("fsr"); ReasonId.Remove("fsr");
        RouteOn = true; RouteBound = bound;
        return true;
    }
    void RouteUpTo(string most) {
        int top = Multiplier(most);
        foreach (var c in Choices) { int m = Multiplier(c); if (m >= 2 && m <= top) Accepts["dlss"].Add(c); }
    }
    internal string NoFsrKey { get { return RouteOn ? "fgFsrRoute" : "fgFsrSoon"; } }
    internal void XessNext(bool packaged) {
        Accepts["xess"].Clear(); EngineReason.Remove("xess");
        Available["xess"] = packaged && XessOffer.Available != false;
        if (packaged && XessOffer.Available == false && XessOffer.Reason != null) EngineReason["xess"] = XessOffer.Reason;
        if (!Available["xess"]) return;
        int most = XessOffer.Available == true && Choices.Contains(XessOffer.Most) ? Math.Max(2,Multiplier(XessOffer.Most)) : 2;
        foreach (var c in Choices) { int m = Multiplier(c); if (m >= 2 && m <= most) Accepts["xess"].Add(c); }
    }
    internal void XefgNext(string variable) {
        Xefg = null;
        if (Intel == true) return;
        var last = XefgReport;
        bool? forced = XefgMfg.ForcedOn(variable);
        bool family = last == null || last.State == "off" || last.State == "not_loaded" || last.ReasonId == "not_asked";
        Xefg = forced == null ? "not_offered" : forced == false ? "off" : family || last.Unlocked ? "on" : "refused";
        if (Xefg != "on") { foreach (var c in XefgMfg.Multipliers) Accepts["xess"].Remove(c); return; }
        if (Available["xess"] && (family || !XessOffer.Known))
            foreach (var c in XefgMfg.Multipliers) Accepts["xess"].Add(c);
    }
    internal string NoXessKey { get { return EngineReason.ContainsKey("xess") ? "fgNotOffered" : "xessNotPackaged"; } }
    internal bool ExperimentalOn(string choice,string asked) {
        return Experimental(choice) || (RouteOn && Dlss && Multiplier(choice) == 2 && Generator(choice,asked) == "dlss");
    }
    internal static Dictionary<string,object> Read(string path) {
        try {
            if (!File.Exists(path)) return null;
            var root = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
            return root != null && root.Get("format") as string == "kelvaroq-capabilities" ? root : null;
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is InvalidOperationException) return null;
            throw;
        }
    }
    IEnumerable<string> AutoOrder { get { return new[]{"dlss","fsr"}; } }
    internal string Generator(string choice,string asked) {
        if (asked != null && Asked.Contains(asked)) return asked;
        foreach (var g in AutoOrder) if (Usable(g) && Accepts[g].Contains(choice)) return g;
        return Dlss ? "dlss" : "fsr";
    }
    internal string Locked(string choice,string asked) {
        if (choice == "off") return null;
        if (asked != null && Asked.Contains(asked)) return Reason(asked,choice);
        var reasons = AutoOrder.Select(g => Reason(g,choice)).ToList();
        if (reasons.Any(r => r == null)) return null;
        return Dlss ? reasons[0] : reasons[1];
    }
    internal static string NativeUpscaler(string choice,string upscaler,bool dlss,bool fsr) {
        if (choice == null || choice == "off" || upscaler == "dlss" || upscaler == "fsr" || upscaler == "xess" || upscaler == "auto") return null;
        return dlss ? "fgNativeDlss" : fsr ? "fgNativeFsr" : null;
    }
    bool Usable(string generator) { return Available[generator] && !(generator == "dlss" && DlssNeedsHags); }
    internal string NoDlssKey { get { return RouteOff ? "fgRouteOff" : RtxSeries == 20 || RtxSeries == 30 ? "fgNoDlssStreamline" : RtxSeries >= 40 && FromEngine ? "fgNotOffered" : "fgNoDlss"; } }
    internal string MissingKey(string generator) {
        string id;
        if (FromEngine && generator != "xess" && ReasonId.TryGetValue(generator,out id) && id != "not_asked" && !(generator == "dlss" && RtxSeries < 40)) {
            var said = ConfigReasons.Word(generator == "dlss" ? "dlss_fg" : "fsr_fg",id);
            if (said != null) return said.Key;
        }
        return generator == "dlss" ? NoDlssKey : generator == "xess" ? NoXessKey : NoFsrKey;
    }
    internal bool NoDlssOnRtx { get { return !Dlss && (RtxSeries == 20 || RtxSeries == 30); } }
    internal bool RunsFsr2(string choice,string asked) { return choice == "2x" && Usable("fsr") && Generator(choice,asked) == "fsr"; }
    string Reason(string generator,string choice) {
        if (!Available[generator]) return MissingKey(generator);
        if (!Accepts[generator].Contains(choice)) {
            if (generator == "dlss" && AfterGame.Contains(choice)) return "fgAfterGame";
            if (generator == "dlss" && RtxSeries > 0 && RtxSeries < 50 && Multiplier(choice) != 2) {
                if (RouteOn && RouteBound != null && Multiplier(RouteBound) >= 4) return choice == "dynamic" ? "fgRouteNoDynamic" : "fgRouteBound";
                if (RouteOn) return "fgNotOffered";
                bool beyond = choice == "8x" || choice == "dynamic";
                if (Mfg == "on") return beyond ? "fgBeyondMfg" : "fgNotOffered";
                if (Mfg == "off" && !beyond) return "fgMfgOff";
                if (Mfg == "not_loaded" && !beyond) return "fgMfgNotLoaded";
                return "fgNeedsRtx50";
            }
            if (generator == "xess" && XefgMfg.Multipliers.Contains(choice)) {
                if (Xefg == "not_offered") return "xefgNoMfgModel";
                if (Xefg == "off") return "fgXefgOff";
                if (Xefg == "refused") return "fgXefgRefused";
            }
            return generator == "fsr" ? "fgFsrOne" : "fgNotOffered";
        }
        return generator == "dlss" && DlssNeedsHags ? "fgNeedsHags" : null;
    }
    internal List<string[]> Warnings(string choice,string asked) {
        var list = new List<string[]>();
        if (choice == "off") return list;
        bool low = ScalingAdvice.LowBase(Measured,VideoMemoryGiB);
        if (low) list.Add(new[]{Measured != null ? "fgLowBase" : "fgLowBaseVram"});
        int m = Multiplier(choice);
        bool high = m >= 6 || choice == "dynamic";
        string label = choice == "dynamic" ? "dyn" : "×" + m;
        string runs = Generator(choice,asked);
        List<string> engine;
        if (FromEngine && EngineWarnings.TryGetValue(runs + ":" + choice,out engine)) {
            if (!low && engine.Contains("low_base_fps")) list.Add(new[]{BaseFps.HasValue && BaseFps.Value < 30 ? "fgWarnBase30" : "fgWarnBase40"});
            if (engine.Contains("card_tier")) list.Add(new[]{"fgWarnCard",label,RtxSeries > 0 ? RtxSeries.ToString() : "?"});
            if (engine.Contains("vram_8gb")) list.Add(new[]{"fgWarnMemory"});
            return OverMemory(list);
        }
        if (!low && BaseFps.HasValue && BaseFps.Value < 30) list.Add(new[]{"fgWarnBase30"});
        else if (!low && BaseFps.HasValue && BaseFps.Value < 40) list.Add(new[]{"fgWarnBase40"});
        if (high && RtxSeries > 0 && RtxSeries < 50) list.Add(new[]{"fgWarnCard",label,RtxSeries.ToString()});
        if (high && VideoMemoryGiB > 0 && VideoMemoryGiB <= 8) list.Add(new[]{"fgWarnMemory"});
        return OverMemory(list);
    }
    internal const long OverMemoryGiB = 8;
    List<string[]> OverMemory(List<string[]> list) {
        if (VideoMemoryGiB > 0 && VideoMemoryGiB <= OverMemoryGiB && !list.Any(w => w[0] == "fgWarnMemory")) list.Add(new[]{"fgWarnVram8"});
        return list;
    }
    internal bool Takes2x { get { return Generators.Any(g => Usable(g) && Accepts[g].Contains("2x")); } }
}

internal sealed class EngineOs {
    internal int Build, Revision;
    internal bool? Windows11, Hags, HagsSupported, Supported;
    internal bool Unsupported;
    internal string UnsupportedReason;
    internal readonly List<string> MissingImports = new List<string>();
    internal bool DlssNeedsHags { get { return Hags == false; } }
    internal readonly List<KeyValuePair<string,int>> Missing = new List<KeyValuePair<string,int>>();
    internal readonly Dictionary<string,bool> Checks = new Dictionary<string,bool>();
    internal static EngineOs Read(string path) { return From(FrameGen.Read(path)); }
    internal static EngineOs From(Dictionary<string,object> root) {
        var os = root == null ? null : root.Get("os") as Dictionary<string,object>;
        if (os == null) return null;
        var o = new EngineOs();
        try {
            if (os.Get("build") != null) o.Build = Convert.ToInt32(os.Get("build"));
            if (os.Get("windows11") is bool) o.Windows11 = (bool)os.Get("windows11");
            if (os.Get("revision") != null) o.Revision = Convert.ToInt32(os.Get("revision"));
            var hags = os.Get("hags") as Dictionary<string,object>;
            if (os.Get("hags_enabled") is bool) o.Hags = (bool)os.Get("hags_enabled");
            else if (hags != null && hags.Get("enabled") is bool) o.Hags = (bool)hags.Get("enabled");
            else if (os.Get("hags") is bool) o.Hags = (bool)os.Get("hags");
            if (hags != null && hags.Get("supported") is bool) o.HagsSupported = (bool)hags.Get("supported");
            o.Unsupported = os.Get("unsupported") is bool && (bool)os.Get("unsupported");
            if (os.Get("supported") is bool) o.Supported = (bool)os.Get("supported");
            o.UnsupportedReason = os.Get("unsupported_reason") as string;
            var checks = os.Get("checks") as Dictionary<string,object>;
            if (checks != null) foreach (var pair in checks) if (pair.Value is bool) o.Checks[pair.Key] = (bool)pair.Value;
            var imports = os.Get("missing_imports") as System.Collections.ArrayList;
            if (imports != null) o.MissingImports.AddRange(imports.OfType<string>().Where(s => !String.IsNullOrEmpty(s)));
            var missing = os.Get("missing") as System.Collections.ArrayList;
            if (missing != null)
                foreach (var item in missing.OfType<Dictionary<string,object>>()) {
                    string id = item.Get("id") as string;
                    if (String.IsNullOrEmpty(id)) continue;
                    o.Missing.Add(new KeyValuePair<string,int>(id,item.Get("since_build") != null ? Convert.ToInt32(item.Get("since_build")) : 0));
                }
        } catch (Exception e) { if (!(e is FormatException || e is InvalidCastException || e is OverflowException)) throw; }
        return o;
    }
}

internal static class DictionaryExtensions {
    internal static object Get(this Dictionary<string,object> d,string key) { object v; return d != null && d.TryGetValue(key,out v) ? v : null; }
}
}
