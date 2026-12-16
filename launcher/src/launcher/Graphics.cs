// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal sealed partial class GraphicsSettings {
    internal const string Format = "kelvaroq-graphics";
    internal const int Version = 1;
    internal const string FileName = "graphics.json";
    internal const string MigrateSwitch = "KELVAROQ_SETTINGS_MIGRATE";
    internal static bool Migrates { get { return Product.Enabled(MigrateSwitch); } }
    internal static readonly string[] DefaultedKeys = {"frame_generator","render_scale","sharpen","texture_detail","draw_distance","crowd_density","traffic_density"};
    static readonly string[] ClearedKeys = {"frame_generator","render_scale"};
    static object DefaultOf(string key) { return Migrates && ClearedKeys.Contains(key) ? null : Unset; }
    internal static readonly bool Frame20 = Frame20On(Environment.GetEnvironmentVariable("KELVAROQ_FRAME_RATE_20"));
    internal static bool Frame20On(string variable) { return variable == null || variable.Trim() != "0"; }
    internal static bool DisplayedCap {
        get { return CapFrames.Forced(Environment.GetEnvironmentVariable(CapFrames.Env)) ?? true; }
    }
    internal static bool TearingOffered {
        get { return (Environment.GetEnvironmentVariable("KELVAROQ_DISPLAY_TEARING") ?? "").Trim() != "0"; }
    }
    internal static readonly int[] Caps = Frame20 ? new[]{20,30,40,60,120,0} : new[]{30,40,60,120,0};
    internal static readonly string[] Qualities = {"performance","balanced","quality"};
    internal static readonly string[] Upscalers = {"off","dlss","fsr","xess"};
    internal static readonly string[] DlssModes = {"dlaa","quality","balanced","performance","ultra_performance","custom"};
    internal const int RenderScaleLeast = 33, RenderScaleDefault = 75;
    internal static string PartWords(int percent,int[] render,int[] output) {
        Func<int,string> n = v => v.ToString(CultureInfo.InvariantCulture);
        return n(percent) + "% · " + n(render[0]) + "×" + n(render[1]) + " → " + n(output[0]) + "×" + n(output[1]);
    }
    internal static readonly string[] SharpenUpscalers = {"dlss","fsr","xess"};
    internal static string SharpenKey(string upscaler) { return SharpenUpscalers.Contains(upscaler) ? "sharpen_" + upscaler : null; }
    internal static bool SharpenShown(string upscaler) { return upscaler != "off"; }
    internal static bool Upscales(string upscaler) { return upscaler != null && upscaler != "off"; }
    internal static bool DlssChosen(string upscaler) { return upscaler == "dlss" || upscaler == "auto"; }
    internal static string FullSizeKey(string upscaler) { return DlssChosen(upscaler) ? "choice.dlaa" : "choice.native_aa"; }
    internal static string SharpenWords(double strength) {
        return ((int)Math.Round(Math.Max(0,Math.Min(1,strength)) * 10)).ToString(CultureInfo.InvariantCulture);
    }
    internal static long MostTiles { get { return TilesIn(PartsFor(SwitchValue(Split8Switch),SwitchValue(PartsSwitch))[1]); } }
    internal const long MostTilesWide = 8L * 65535 / 8, MostTilesFour = 4L * 65535 / 8;
    internal const string Split8Switch = "KELVAROQ_SPLIT8", PartsSwitch = "KELVAROQ_INDIRECT_PARTS";
    internal static bool Split8 { get { return SwitchValue(Split8Switch) != "0"; } }
    internal static long TilesIn(int parts) { return parts * 65535L / 8; }
    internal static string SwitchValue(string name) {
        string value = Environment.GetEnvironmentVariable(name);
        if (!String.IsNullOrEmpty(value)) return value;
        return EngineSwitches.OffForLauncher(name,Engine.Folder) ? "0" : null;
    }
    internal static int[] PartsFor(string split8,string asked) {
        if (split8 != null && split8.Trim() == "0") return new[]{4,4};
        switch (asked == null ? null : asked.Trim()) {
            case "4": case "0": return new[]{4,4};
            case "6": return new[]{6,6};
            case "8": return new[]{8,8};
            default: return new[]{4,8};
        }
    }
    internal static readonly string[] PartsTable = {
        "-|-|4|8|65535",
        "1|-|4|8|65535",
        "0|-|4|4|32767",
        "-|0|4|4|32767",
        "-|4|4|4|32767",
        "-|6|6|6|49151",
        "-|8|8|8|65535",
        "-|auto|4|8|65535",
        "-|5|4|8|65535",
        "0|6|4|4|32767",
        "0|8|4|4|32767",
    };
    internal static long Tiles(int width,int height) { return (long)((width + 15) / 16) * ((height + 15) / 16); }
    internal static float MostScale(int width,int height) {
        if (width <= 0 || height <= 0) return 1f;
        Func<float,bool> fits = s => Tiles(Side(width,s),Side(height,s)) <= MostTiles;
        if (fits(1f)) return 1f;
        float scale = (float)Math.Min(1.0,Math.Sqrt(MostTiles * 256.0 / ((double)width * height)));
        while (scale > 0.01f && !fits(scale)) scale -= 1f / 1024f;
        return scale;
    }
    static int Side(int output,float scale) { return Math.Max(1,Math.Min(output,(int)(float)(scale * output))); }
    internal static int RenderScaleMost(int width,int height) { return (int)Math.Floor(MostScale(width,height) * 100 + 1e-4); }
    internal static bool DlaaOffered(int width,int height) { return MostScale(width,height) >= 1f; }
    internal static int[] RenderSize(int width,int height,int percent) {
        float scale = Math.Min((float)(percent / 100.0),MostScale(width,height));
        return new[]{Side(width,scale),Side(height,scale)};
    }
    internal static int[] RenderSizeAt(int width,int height,float scale) {
        scale = Math.Min(scale,MostScale(width,height));
        return new[]{Side(width,scale),Side(height,scale)};
    }
    internal static readonly string[] SkipIntros = {"off","once","all"};
    internal static readonly string[] FrameGenerations = {"off","2x","3x","4x","5x","6x","8x","dynamic"};
    internal static readonly string[] Reflexes = {"off","on","boost"};
    internal static readonly string[] RayTracingModes = {null,"console","dxr","off"};
    internal static readonly string[] FrameRates = {null,"30","40","60"};
    internal static readonly string[] PassFields = {"shadows","ray_tracing","reflections","volumetrics","ambient_occlusion"};
    internal static readonly string[] MenuFrameRates = Frame20 ? new[]{null,"20","30","40","60","120","0"} : new[]{null,"30","40","60","120","0"};
    internal static readonly string[] Resolutions = {null,"3840x2160","2560x1440","1920x1080","1664x936","1280x720"};
    internal static readonly double[] Sharpens = {0,0.1,0.2,0.3,0.4,0.5,0.6,0.7,0.8,0.9,1};
    internal static readonly int[] Multipliers = {2,3,4,5,6,8};
    internal static readonly string[] FrameGenerators = {null,"dlss","fsr","xess"};
    internal static readonly int[] TextureDetails = {0,1,2};
    internal static readonly int[] DrawDistances = {50,60,70,80,90,100};
    internal static readonly int[] Densities = {20,30,40,50,60,70,80,90,100};
    internal static readonly KeyValuePair<string,string[]>[] TitlePicture = {
        new KeyValuePair<string,string[]>("scaling_mode",new[]{"1/1","1/2","2/3","3/4","4/5","5/6","7/8","9/10","11/12","14/15","29/30"}),
        new KeyValuePair<string,string[]>("taa",new[]{"0","1","2"}),
        new KeyValuePair<string,string[]>("motion_blur",new[]{"off","on"}),
        new KeyValuePair<string,string[]>("motion_blur_limit",new[]{"4","8","12","16","24","32"}),
        new KeyValuePair<string,string[]>("motion_blur_scale",new[]{"0.25","0.5","0.75","1","1.5","2"}),
        new KeyValuePair<string,string[]>("gamma",Enumerable.Range(0,31).Select(i => i.ToString(CultureInfo.InvariantCulture)).ToArray()),
        new KeyValuePair<string,string[]>("sync_interval",new[]{"1","2","3","4"}),
    };

    internal bool TaaHeld { get { return Upscaler == "dlss" || Upscaler == "fsr" || Upscaler == "xess"; } }
    internal static string TaaGiven(string choice,bool held) { return held && choice == "0" ? "1" : choice; }

    internal int Cap;
    internal string Quality = "balanced", Upscaler = "dlss", DlssMode = "performance", FrameGeneration = "off", Reflex = "on";
    internal string RayTracingMode;
    internal int? RenderScale;
    internal string SkipIntro = "off";
    internal string Language = "en";
    internal string UpdatedBy;
    internal string ConsoleRequest;
    internal readonly Dictionary<string,string> Passes = PassFields.ToDictionary(f => f,f => "console");
    Dictionary<string,string> passesSeen = PassFields.ToDictionary(f => f,f => "console");
    Dictionary<string,object> seen, titleSeen;
    internal Dictionary<string,object> TitleSettings = new Dictionary<string,object>();
    internal bool Exists;
    internal bool HasLanguage;
    internal bool Corrupt;
    internal static string SetAsideIfCorrupt(string home,string language) {
        using (SettingsWriteLock.Hold(FileName)) {
            var s = Load(home);
            if (!s.Corrupt) return null;
            string aside = Files.SetAside(PathIn(home));
            Ensure(home,language);
            return aside;
        }
    }
    internal bool ReadOnly;
    internal string Text;
    Dictionary<string,object> raw = new Dictionary<string,object>();

    internal static string PathIn(string home) { return Path.Combine(home,FileName); }
    internal static GraphicsSettings Defaults() { return new GraphicsSettings(); }

    internal string TitleFrameRate {
        get { object v; return TitleSettings.TryGetValue("frame_rate",out v) && v is string && FrameRates.Contains((string)v) ? (string)v : null; }
        set { if (value == null) TitleSettings.Remove("frame_rate"); else TitleSettings["frame_rate"] = value; }
    }
    bool rateChosen;
    internal string MenuFrameRate {
        get { return Cap == 30 ? TitleFrameRate : Cap.ToString(CultureInfo.InvariantCulture); }
        set {
            rateChosen = true;
            if (value == "20" && !Frame20) value = "0";
            if (value == "120" || value == "0" || value == "20") {
                Cap = Int32.Parse(value,CultureInfo.InvariantCulture);
                TitleFrameRate = null;
            } else {
                Cap = 30;
                TitleFrameRate = value;
            }
        }
    }
    internal string TitleChoice(string key,string[] choices) {
        object v; return TitleSettings.TryGetValue(key,out v) && v is string && choices.Contains((string)v) ? (string)v : null;
    }
    internal void SetTitleChoice(string key,string value) {
        if (value == null) TitleSettings.Remove(key); else TitleSettings[key] = value;
    }
    internal string Resolution {
        get { return TitleChoice("resolution",Resolutions); }
        set { SetTitleChoice("resolution",value); }
    }
    internal void Recommend(Tuning t = null) {
        var d = Defaults();
        if (t == null) { Cap = d.Cap; Upscaler = d.Upscaler; DlssMode = d.DlssMode; Reflex = d.Reflex; FrameGeneration = d.FrameGeneration; TitleFrameRate = d.TitleFrameRate; return; }
        Cap = 30; Upscaler = t.Upscaler; DlssMode = t.DlssMode; Reflex = t.Reflex; FrameGeneration = t.FrameGeneration ?? "off"; TitleFrameRate = t.FrameRate; TextureDetail = t.TextureDetail;
        if (t.FrameGenerator != null) FrameGenerator = DlssFgRtx2030.On(this) ? null : t.FrameGenerator;
        RayTracingMode = RayTracingFor(t);
        if (t.Resolution != null) Resolution = t.Resolution;
    }
    internal void RecommendPicture(Tuning tuning) {
        int cap = Cap;
        string titleRate = TitleFrameRate;
        Recommend(tuning);
        Cap = cap;
        TitleFrameRate = titleRate;
    }
    internal static string RayTracingFor(Tuning t) { return t.RayTracing ? "dxr" : "off"; }
    internal static string RayTracingInEffect(string written) { return written ?? "dxr"; }
    internal static readonly string[] DisplayModes = {"borderless","fullscreen","windowed"};
    internal static readonly string[] DisplayModeChoices = {"borderless","windowed"};
    internal static string DisplayModeShown(string mode) {
        return mode != null && mode.Trim().Equals("windowed",StringComparison.OrdinalIgnoreCase) ? "windowed" : "borderless";
    }
    internal static readonly string[] Aspects = {"wide","pillarbox","stretch","screen"};
    internal static readonly string[] Fills = {"wide","pillarbox","stretch","screen"};
    internal static readonly string[] HdrModes = {"auto","on","off"};
    internal static readonly int[] HdrPeaks = {0,400,600,800,1000,1500,2000,4000};
    internal string DisplayHdr { get { string v = (DisplayValue("hdr") as string ?? "").Trim(); return HdrModes.FirstOrDefault(x => x.Equals(v,StringComparison.OrdinalIgnoreCase)) ?? "off"; } }
    internal int DisplayHdrPeak { get { object v = DisplayValue("hdr_peak"); long? n = v is int ? (int)v : v is long ? (long?)(long)v : null; return n.HasValue && HdrPeaks.Any(p => p == n.Value) ? (int)n.Value : 0; } }
    internal static readonly int[] HdrPaperWhites = {80,100,150,200,250,300,400};
    internal static readonly int[] HdrBlacks = {0,1,10,50,100,500,1000};
    internal int DisplayHdrPaperWhite { get { object v = DisplayValue("hdr_paper_white"); long? n = v is int ? (int)v : v is long ? (long?)(long)v : null; return n.HasValue && HdrPaperWhites.Any(p => p == n.Value) ? (int)n.Value : 200; } }
    internal int DisplayHdrBlack { get { object v = DisplayValue("hdr_black"); long? n = v is int ? (int)v : v is long ? (long?)(long)v : null; return n.HasValue && HdrBlacks.Any(p => p == n.Value) ? (int)n.Value : 0; } }
    internal void SetHdrPaperWhite(int nits) { SetDisplay("hdr_paper_white",nits == 200 ? null : (object)nits); }
    internal void SetHdrBlack(int units) { SetDisplay("hdr_black",units == 0 ? null : (object)units); }
    internal void SetHdr(string mode) { SetDisplay("hdr",mode == "off" ? null : mode); }
    internal void SetHdrPeak(int nits) { SetDisplay("hdr_peak",nits == 0 ? null : (object)nits); }
    Dictionary<string,object> DisplayObject() {
        var d = PanelField("display") as Dictionary<string,object>;
        return d != null ? new Dictionary<string,object>(d) : new Dictionary<string,object>();
    }
    internal bool TearingAllowed { get { return !Object.Equals(DisplayValue("tearing"),false); } }
    internal void AllowTearing(bool allowed) { SetDisplay("tearing",allowed ? null : (object)false); }

    internal object DisplayValue(string key) { object v; return DisplayObject().TryGetValue(key,out v) ? v : null; }
    internal int? DisplayNumber(string key) { double? n = Number(DisplayValue(key)); return n.HasValue && n.Value > 0 && n.Value < 100000 ? (int?)(int)n.Value : null; }
    internal void SetDisplay(string key,object value) {
        var d = DisplayObject();
        if (value == null) d.Remove(key); else d[key] = value;
        forced["display"] = d; Touch("display",key,value);
    }
    internal static readonly string[] AudioChannels = {"auto","stereo","5.1","7.1"};
    internal static readonly string[] AudioLatencies = {"auto","low","safe"};
    Dictionary<string,object> AudioObject() {
        var d = PanelField("audio") as Dictionary<string,object>;
        return d != null ? new Dictionary<string,object>(d) : new Dictionary<string,object>();
    }
    internal object AudioValue(string key) { object v; return AudioObject().TryGetValue(key,out v) ? v : null; }
    internal void SetAudio(string key,object value) {
        var d = AudioObject();
        if (value == null) d.Remove(key); else d[key] = value;
        forced["audio"] = d; Touch("audio",key,value);
    }
    internal int AudioVolume { get { double? n = Number(AudioValue("volume")); return n.HasValue ? (int)Math.Max(0,Math.Min(100,Math.Round(n.Value))) : 100; } }
    internal void DisplayDefaults(bool wide) {
        SetDisplay("mode","borderless"); SetDisplay("monitor",null); SetDisplay("width",null); SetDisplay("height",null); SetDisplay("refresh",null);
        SetDisplay("aspect",wide ? "wide" : null); SetDisplay("shape",null); SetDisplay("lines",null); SetDisplay("wide_ui",null);
        if (!Product.Enabled("KELVAROQ_TEARING_SYNC")) AllowTearing(true);
    }
    internal static Dictionary<string,object> RecommendedBlock(Tuning t) {
        return new Dictionary<string,object> {
            {"upscaler",t.Upscaler}, {"dlss_mode",t.DlssMode}, {"reflex",t.Reflex}, {"frame_generation",t.FrameGeneration ?? "off"},
            {"texture_detail",t.TextureDetail}, {"frame_rate_cap",30}, {"title_settings",TitleRecommended(t)},
            {"ray_tracing_mode",RayTracingFor(t)},
            {"tier",t.Tier},
        };
    }
    static Dictionary<string,object> TitleRecommended(Tuning t) {
        var d = new Dictionary<string,object> {{"frame_rate",t.FrameRate}};
        if (t.Resolution != null) d["resolution"] = t.Resolution;
        return d;
    }
    internal bool HasRecommended(Tuning t) {
        object v = PanelField("recommended");
        return v != null && Files.Json.Serialize(v) == Files.Json.Serialize(RecommendedBlock(t));
    }
    internal void SetRecommended(Tuning t) { forced["recommended"] = RecommendedBlock(t); }
    internal void ResetImage(Tuning t = null) {
        if (t == null) TextureDetail = 0;
        DrawDistance = 100; CrowdDensity = 100; TrafficDensity = 100;
        Recommend(t); Resolution = null; Sharpen = 0; FrameMultiplier = 2;
        FrameGenerator = t != null && t.FrameGenerator != null && !DlssFgRtx2030.On(this) ? t.FrameGenerator : null;
    }
    internal void ResetTitlePicture() { foreach (var pair in TitlePicture) TitleSettings.Remove(pair.Key); }
    internal void ConsoleImage() {
        forced["sharpen"] = 0; forced["lod_bias"] = "off"; forced["texture_detail"] = 0;
        DrawDistance = 100; CrowdDensity = 100; TrafficDensity = 100;
        Cap = 30; Upscaler = "off"; DlssMode = "quality"; FrameGeneration = "off";
        foreach (string f in PassFields) Passes[f] = "console";
        TitleSettings.Clear();
        ConsoleRequest = "series-x";
    }
    internal int OtherTitleSettings { get { return TitleSettings.Keys.Count(k => k != "frame_rate"); } }
    readonly Dictionary<string,object> forced = new Dictionary<string,object>();
    static readonly object Unset = new object();
    readonly Dictionary<string,Dictionary<string,object>> touched = new Dictionary<string,Dictionary<string,object>>();
    void Touch(string field,string key,object value) {
        Dictionary<string,object> keys;
        if (!touched.TryGetValue(field,out keys)) touched[field] = keys = new Dictionary<string,object>();
        keys[key] = value;
    }
    internal object Field(string key) { return PanelField(key); }
    internal void SetField(string key,object value) { forced[key] = value ?? DefaultOf(key); }
    object PanelField(string key) {
        object v;
        if (forced.TryGetValue(key,out v)) return v == Unset ? null : v;
        return raw.TryGetValue(key,out v) ? v : null;
    }
    static double? Number(object v) {
        double d;
        return v != null && !(v is bool) && Double.TryParse(Convert.ToString(v,CultureInfo.InvariantCulture),NumberStyles.Float,CultureInfo.InvariantCulture,out d)
            && !Double.IsNaN(d) && !Double.IsInfinity(d) ? (double?)d : null;
    }
    internal double Sharpen {
        get { return (double)Setting("sharpen"); }
        set {
            forced["sharpen"] = value;
            string kept = SharpenKey(Upscaler);
            if (kept != null) forced[kept] = value;
        }
    }
    internal string DlssSharpener {
        get { return (string)Setting("dlss_sharpener"); }
        set {
            if (Array.IndexOf(DlssSharpeners,value) < 0) throw new ArgumentException("dlss_sharpener: " + value);
            SetField("dlss_sharpener",value);
        }
    }
    internal void ChooseUpscaler(string upscaler) {
        Upscaler = upscaler;
        string key = SharpenKey(upscaler);
        object kept;
        if (key == null || !HasPanelField(key,out kept)) return;
        if (kept != null && !(kept is int || kept is long || kept is decimal || kept is double || kept is float)) return;
        double? n = Number(kept);
        int step = n.HasValue ? Array.FindIndex(Sharpens,s => Math.Abs(s - n.Value) < 1e-6) : -1;
        if (step >= 0) { Sharpen = Sharpens[step]; return; }
        forced["sharpen"] = null; forced[key] = null;
    }
    bool HasPanelField(string key,out object value) {
        if (forced.TryGetValue(key,out value)) {
            if (value != Unset) return true;
            value = null; return false;
        }
        return raw.TryGetValue(key,out value);
    }
    internal string LodBias {
        get { object v = PanelField("lod_bias"); return v == null ? "off" : Convert.ToString(v,CultureInfo.InvariantCulture); }
    }
    internal int FrameMultiplier {
        get { double? n = Number(PanelField("frame_generation_multiplier")); return n.HasValue && Multipliers.Contains((int)n.Value) && n.Value == Math.Floor(n.Value) ? (int)n.Value : 2; }
        set { forced["frame_generation_multiplier"] = value; }
    }
    internal string FrameGenerator {
        get { return Setting("frame_generator") as string; }
        set { forced["frame_generator"] = (object)value ?? DefaultOf("frame_generator"); }
    }
    internal int TextureDetail {
        get { return (int)Setting("texture_detail"); }
        set { forced["texture_detail"] = value; }
    }
    internal int DrawDistance {
        get { return (int)Setting("draw_distance"); }
        set { forced["draw_distance"] = value; }
    }
    internal int CrowdDensity {
        get { return (int)Setting("crowd_density"); }
        set { forced["crowd_density"] = value; }
    }
    internal int TrafficDensity {
        get { return (int)Setting("traffic_density"); }
        set { forced["traffic_density"] = value; }
    }
    internal bool AntiLag {
        get { return (bool)Setting("anti_lag"); }
        set { forced["anti_lag"] = value; }
    }
    internal bool VendorLatency {
        get { return (bool)Setting("vendor_latency"); }
        set { SetField("vendor_latency",value ? (object)true : null); }
    }
    internal bool RayRegeneration {
        get { return (bool)Setting("fsr_rr"); }
        set { SetField("fsr_rr",value); }
    }
    internal bool RayReconstruction {
        get { return (bool)Setting("dlss_rr"); }
        set { SetField("dlss_rr",value); }
    }

    internal string DlssPreset {
        get { return (string)Setting("dlss_preset"); }
        set { SetField("dlss_preset",value == "default" ? null : value); }
    }
    internal int VramLimit {
        get { return (int)Setting("vram_limit_mb"); }
        set { SetField("vram_limit_mb",value == 0 ? null : (object)value); }
    }
    internal string AliasShare {
        get { return (string)Setting("alias_share"); }
        set { SetField("alias_share",value == "auto" ? null : value); }
    }
    internal string TextureBudget {
        get { return (string)Setting("texture_budget"); }
        set { SetField("texture_budget",value == "game" ? null : value); }
    }
    internal string Anisotropy {
        get { return (string)Setting("anisotropic_filtering"); }
        set { SetField("anisotropic_filtering",value == Anisotropies[0] ? null : value); }
    }
    internal string RtOffLight {
        get { return (string)Setting("rt_off_light"); }
        set { SetField("rt_off_light",value == "uniform" ? null : value); }
    }
    internal string ProcessPriority {
        get { return (string)Setting("process_priority"); }
        set { SetField("process_priority",value == ProcessPriorities[0] ? null : value); }
    }
    internal string CpuPlacement {
        get { return (string)Setting("cpu_placement"); }
        set { SetField("cpu_placement",value == CpuPlacements[0] ? null : value); }
    }
    internal string EfficientCores {
        get { return (string)Setting("efficient_cores"); }
        set { SetField("efficient_cores",value == EfficientCoreUses[0] ? null : value); }
    }
    internal int PipelineWorkers {
        get { return (int)Setting("pipeline_workers"); }
        set { SetField("pipeline_workers",value == 0 ? null : (object)value); }
    }
    internal bool KeepAwake {
        get { return (bool)Setting("keep_awake"); }
        set { SetField("keep_awake",value ? null : (object)false); }
    }
    internal bool FrameWarp {
        get { return (bool)Setting("frame_warp"); }
        set { SetField("frame_warp",value ? (object)true : null); }
    }
    internal int FrameWarpReach {
        get { return (int)Setting("frame_warp_reach"); }
        set { SetField("frame_warp_reach",value == FrameWarpReachDefault ? null : (object)value); }
    }
    internal string FrameWarpEdges {
        get { return (string)Setting("frame_warp_edges"); }
        set { SetField("frame_warp_edges",value == FrameWarpEdgeFills[0] ? null : value); }
    }
    internal string CapFramesCounted {
        get { return (string)Setting(CapFrames.Field); }
        set { SetField(CapFrames.Field,value); }
    }
    internal List<string> Departures() {
        var list = new List<string>();
        if (TitleFrameRate != null && TitleFrameRate != "30") list.Add("dep_frame_rate");
        if (Cap != 30) list.Add("dep_cap");
        if (Upscaler != "off") list.Add("dep_upscaler");
        if (FrameGeneration != "off") list.Add("dep_frame_generation");
        if (OtherTitleSettings > 0) list.Add("dep_title_settings");
        if (Sharpen > 0) list.Add("dep_sharpen");
        if (TextureDetail > 0) list.Add("dep_texture_detail");
        if (LodBias != "off") list.Add("dep_lod_bias");
        foreach (string f in PassFields) if (Passes[f] != "console") list.Add("pass_" + f + "_" + Passes[f]);
        return list;
    }
    internal bool Recommended(Tuning t = null) {
        var d = Defaults();
        if (t == null) return Cap == d.Cap && Upscaler == d.Upscaler && DlssMode == d.DlssMode && FrameGeneration == d.FrameGeneration && Reflex == d.Reflex && TitleFrameRate == d.TitleFrameRate;
        return Upscaler == t.Upscaler && DlssMode == t.DlssMode && FrameGeneration == (t.FrameGeneration ?? "off") && Reflex == t.Reflex && TitleFrameRate == t.FrameRate && TextureDetail == t.TextureDetail
            && RayTracingMode == RayTracingFor(t) && (t.Resolution == null || Resolution == t.Resolution);
    }

    static string Pick(object value,string[] allowed,string fallback) {
        var s = value as string;
        return s != null && allowed.Contains(s) ? s : fallback;
    }
    internal static GraphicsSettings Load(string home) { return LoadFile(PathIn(home)); }
    internal static GraphicsSettings LoadFile(string file) {
        string text;
        try {
            if (!File.Exists(file)) return new GraphicsSettings();
            text = ReadShared(file);
        } catch (Exception e) {
            if (!Diagnostics.Unavailable(e)) throw;
            return new GraphicsSettings();
        }
        return FromText(text);
    }
    internal static GraphicsSettings FromText(string text) {
        var s = new GraphicsSettings();
        if (text == null) return s;
        Dictionary<string,object> raw;
        try {
            raw = Files.Json.Deserialize<Dictionary<string,object>>(text);
        } catch (Exception e) {
            if (!(e is ArgumentException || e is InvalidOperationException)) throw;
            s.Corrupt = true;
            return s;
        }
        object format;
        if (raw == null || !raw.TryGetValue("format",out format) || format as string != Format) return s;
        s.Text = text;
        s.Take(raw);
        return s;
    }
    void Take(Dictionary<string,object> fields) {
        rateChosen = false;
        raw = fields; Exists = true;
        object version, value;
        ReadOnly = (fields.TryGetValue("version",out version) && version is int ? (int)version : Version) > Version;
        Refused.Clear();
        Cap = (int)Read(fields,"frame_rate_cap",Refused);
        var legacyTitle = fields.Get("title_settings") as Dictionary<string,object>;
        if (!fields.ContainsKey("frame_rate_cap") && legacyTitle != null && legacyTitle.ContainsKey("frame_rate")) Cap = 30;
        if (fields.TryGetValue("quality",out value)) Quality = Pick(value,Qualities,Quality);
        Upscaler = (string)Read(fields,"upscaler",Refused);
        DlssMode = (string)Read(fields,"dlss_mode",Refused);
        RenderScale = (int?)Read(fields,"render_scale",Refused);
        FrameGeneration = FrameGenerationOf(fields,Refused);
        Reflex = (string)Read(fields,"reflex",Refused);
        RayTracingMode = (string)Read(fields,"ray_tracing_mode",Refused);
        ConsoleRequest = (string)Read(fields,"console_request",Refused);
        foreach (string key in ReadInPlace) Read(fields,key,Refused);
        ReadObject(fields,"display",DisplayKeys,Refused);
        ReadObject(fields,"audio",AudioKeys,Refused);
        SkipIntro = fields.TryGetValue("skip_intro",out value) && value is string && ((string)value).Length > 0 && ((string)value).Length <= 32 ? (string)value : "off";
        foreach (string field in PassFields) {
            var level = fields.TryGetValue(field,out value) ? value as string : null;
            Passes[field] = level == "off" || level == "reduced" && field == "shadows" ? level : "console";
        }
        TitleSettings = fields.TryGetValue("title_settings",out value) && value is Dictionary<string,object>
            ? new Dictionary<string,object>((Dictionary<string,object>)value) : new Dictionary<string,object>();
        HasLanguage = fields.TryGetValue("language",out value) && value is string;
        if (HasLanguage) Language = Locale.Clean((string)value);
        UpdatedBy = fields.TryGetValue("updated_by",out value) ? value as string : null;
        seen = Typed();
        passesSeen = new Dictionary<string,string>(Passes);
        titleSeen = new Dictionary<string,object>(TitleSettings);
    }
    Dictionary<string,object> Typed() {
        return new Dictionary<string,object> {
            {"frame_rate_cap",Cap}, {"quality",Quality}, {"upscaler",Upscaler}, {"dlss_mode",DlssMode}, {"render_scale",RenderScale},
            {"frame_generation",FrameGeneration}, {"reflex",Reflex}, {"ray_tracing_mode",RayTracingMode}, {"skip_intro",SkipIntro},
            {"console_request",ConsoleRequest}, {"language",Language} };
    }
    static string ReadShared(string file) {
        using (var stream = new FileStream(file,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
        using (var reader = new StreamReader(stream,Encoding.UTF8)) return reader.ReadToEnd();
    }
    internal static string LanguageIn(string home) {
        var s = Load(home);
        return s.Exists && s.HasLanguage ? s.Language : null;
    }
    internal void Save(string home,string by) {
        if (ReadOnly) throw new Problem("graphicsNewer");
        using (SettingsWriteLock.Hold(FileName)) SaveHeld(home,by);
    }
    void SaveHeld(string home,string by) {
        var current = LoadFile(PathIn(home));
        if (current.ReadOnly) throw new Problem("graphicsNewer");
        var next = new Dictionary<string,object>(current.Exists ? current.raw : raw);
        foreach (var pair in forced) {
            Dictionary<string,object> keys;
            if (pair.Value != Unset && touched.TryGetValue(pair.Key,out keys)) {
                var merged = next.Get(pair.Key) as Dictionary<string,object>;
                merged = merged != null ? new Dictionary<string,object>(merged) : new Dictionary<string,object>();
                foreach (var key in keys) if (key.Value == null) merged.Remove(key.Key); else merged[key.Key] = key.Value;
                next[pair.Key] = merged;
            }
            else if (pair.Value == Unset) next.Remove(pair.Key); else next[pair.Key] = pair.Value;
        }
        forced.Clear(); touched.Clear();
        next["format"] = Format; next["version"] = Version;
        foreach (var pair in Typed()) {
            object was;
            bool changed = seen == null || !seen.TryGetValue(pair.Key,out was) || !Object.Equals(was,pair.Value);
            if (!changed && !(pair.Key == "language" && !next.ContainsKey("language"))) continue;
            if (pair.Value == null && pair.Key == "render_scale" && DefaultOf(pair.Key) == Unset) next.Remove(pair.Key); else next[pair.Key] = pair.Value;
            int multiplier = FrameGen.Multiplier(FrameGeneration);
            if (pair.Key == "frame_generation" && multiplier > 0) next["frame_generation_multiplier"] = multiplier;
        }
        foreach (string field in PassFields)
            if (seen == null || Passes[field] != passesSeen[field] || !next.ContainsKey(field)) next[field] = Passes[field];
        var title = TitleMerged(next.Get("title_settings") as Dictionary<string,object>);
        if (rateChosen && (CapFrames.Offered() || DisplayedCap)) {
            next["frame_rate_cap"] = Cap;
            if (title == null) title = new Dictionary<string,object>();
            if (TitleFrameRate == null) title.Remove("frame_rate");
            else title["frame_rate"] = TitleFrameRate;
        }
        if (title != null) next["title_settings"] = title;
        next["updated_by"] = by; next["updated_at"] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
        string text = Files.Json.Serialize(next);
        try {
            Files.WriteAtomic(PathIn(home),text);
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException) throw new Problem("graphicsUnwritable",PathIn(home),Files.Reason(e));
            throw;
        }
        Text = text;
        Take(next);
    }
    Dictionary<string,object> TitleMerged(Dictionary<string,object> now) {
        if (titleSeen == null) return new Dictionary<string,object>(TitleSettings);
        var merged = now != null ? new Dictionary<string,object>(now) : new Dictionary<string,object>();
        bool changed = false;
        foreach (var pair in TitleSettings) {
            object was;
            if (titleSeen.TryGetValue(pair.Key,out was) && Object.Equals(was,pair.Value)) continue;
            merged[pair.Key] = pair.Value; changed = true;
        }
        foreach (string key in titleSeen.Keys) if (!TitleSettings.ContainsKey(key)) { merged.Remove(key); changed = true; }
        return changed || now != null ? merged : null;
    }
    internal bool TakeConsoleRequest(GameEntry g,string home) {
        if (ConsoleRequest == null) return false;
        bool changed = g.console != ConsoleRequest;
        g.console = ConsoleRequest;
        ConsoleRequest = null;
        if (!ReadOnly) Save(home,"launcher");
        return changed;
    }
    internal static bool ImportFallback(string home,string data) {
        if (String.IsNullOrEmpty(data)) return false;
        string from = Path.Combine(data,FileName), to = PathIn(home);
        try {
            if (!File.Exists(from) || String.Equals(Path.GetFullPath(from),Path.GetFullPath(to),StringComparison.OrdinalIgnoreCase)) return false;
            if (File.Exists(to) && File.GetLastWriteTimeUtc(from) <= File.GetLastWriteTimeUtc(to)) return false;
        } catch (Exception e) { if (e is ArgumentException || e is NotSupportedException || Diagnostics.Unavailable(e)) return false; throw; }
        var fallback = LoadFile(from);
        if (!fallback.Exists || fallback.ReadOnly) return false;
        using (SettingsWriteLock.Hold(FileName)) return TakeFallback(fallback,to);
    }
    static bool TakeFallback(GraphicsSettings fallback,string to) {
        var current = LoadFile(to);
        if (current.ReadOnly) return false;
        var merged = current.Exists ? new Dictionary<string,object>(current.raw) : new Dictionary<string,object>();
        foreach (var pair in fallback.raw) merged[pair.Key] = pair.Value;
        merged["format"] = Format; merged["version"] = Version;
        merged["updated_by"] = "launcher"; merged["updated_at"] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
        try {
            Files.WriteAtomic(to,Files.Json.Serialize(merged));
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException) return false;
            throw;
        }
        return true;
    }
    internal static GraphicsSettings Ensure(string home,string language,Tuning t = null) {
        var s = Load(home);
        if (s.Exists && (s.HasLanguage || s.ReadOnly)) return s;
        if (!s.Exists) {
            s = Defaults();
            if (t != null) { s.RecommendPicture(t); s.SetRecommended(t); }
        }
        s.Language = Locale.Clean(language);
        s.Save(home,"launcher");
        return s;
    }
    internal static GraphicsSettings ForLaunch(string home,string language) {
        var s = Ensure(home,language);
        return !s.ReadOnly && FillDefaults(PathIn(home)).Count > 0 ? Load(home) : s;
    }
    internal static List<string> FillDefaults(string file) {
        var filled = new List<string>();
        if (!Migrates) return filled;
        using (SettingsWriteLock.Hold(FileName)) {
            var current = LoadFile(file);
            if (!current.Exists || current.ReadOnly) return filled;
            var next = new Dictionary<string,object>(current.raw);
            foreach (string key in DefaultedKeys) if (!next.ContainsKey(key)) { next[key] = null; filled.Add(key); }
            if (filled.Count == 0) return filled;
            next["updated_by"] = "launcher"; next["updated_at"] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
            try {
                Files.WriteAtomic(file,Files.Json.Serialize(next));
            } catch (Exception e) {
                if (e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException) return new List<string>();
                throw;
            }
        }
        return filled;
    }
    internal static void SaveLanguage(string home,string language) {
        using (SettingsWriteLock.Hold(FileName)) {
            var s = Load(home);
            if (!s.Exists) s = Defaults();
            s.Language = Locale.Clean(language);
            s.Save(home,"launcher");
        }
    }
    internal void Apply(ProcessStartInfo start,string file) {
        start.EnvironmentVariables["KELVAROQ_GRAPHICS_FILE"] = file;
    }
}
}
