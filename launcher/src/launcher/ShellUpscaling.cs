// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static string When(string key) {
        string effect;
        if (!GraphicsSettings.Effects.TryGetValue(key,out effect)) throw new ArgumentException("no effect for " + key);
        return effect == "live" ? "live" : effect == "next_start" ? "next" : null;
    }
    string When(string key,string value,string caption) {
        string[] waits;
        bool next = GraphicsSettings.NextStartValues.TryGetValue(key,out waits) && waits.Contains(value);
        return next || (playing && NextPending(caption)) ? "next" : When(key);
    }
    internal static bool WaitsForStart(string key,string from,string to) {
        string[] waits;
        return from != to && GraphicsSettings.NextStartValues.TryGetValue(key,out waits) && (waits.Contains(from) || waits.Contains(to));
    }
    Dictionary<string,object> RawCapabilities() {
        return demo ? demoCapabilities : FrameGen.Read(Path.Combine(Path.GetDirectoryName(GraphicsSettings.PathIn(SettingsHome)),"capabilities.json"));
    }

    Dictionary<string,object> EngineCapabilities() {
        var caps = RawCapabilities();
        if (!AdapterSettings.Enabled || caps == null) return caps;
        if (demo && caps.Get("card") == null) return caps;
        return !CapabilitiesStale() && AdapterSettings.Matches(SettingsGpu,caps) ? caps : null;
    }

    void MenuUpscalingPage(Panel card,Panel adv,GraphicsSettings g,bool edit) {
        int[] outputNow = OutputNow(g);
        bool nvidia = NvidiaCard();
        string folder = Engine.Folder;
        var caps = EngineCapabilities();
        bool dlss = (AdapterSettings.Enabled ? AdapterSettings.Rtx(SettingsGpu,caps) : nvidia) && (demo || Engine.HasDlss(folder));
        bool fsr = demo || Engine.HasFsr(folder);
        bool upscaled = GraphicsSettings.Upscales(g.Upscaler);
        bool dlssOffered = dlss && (!AdapterSettings.Enabled || EngineOffer.Upscaler(caps,"dlss").Available != false);
        UpscalerRow(card,g,edit,caps,dlss,fsr);
        var mode = Setting("upscaler_mode");
        int[] output = outputNow;
        bool dlaa = GraphicsSettings.DlaaOffered(output[0],output[1]);
        string dlaaHeld = DlaaHeld(output);
        bool dlssSelected = GraphicsSettings.DlssChosen(g.Upscaler) && (!AdapterSettings.Enabled || dlssOffered);
        string fullSize = M(AdapterSettings.Enabled && !dlssSelected ? "choice.native_aa" : GraphicsSettings.FullSizeKey(g.Upscaler));
        string[] words = UpscalerModes.Choices(g);
        Func<string,string> label = m => m == "dlaa" ? fullSize : m == UpscalerModes.Ultra ? M("choice.ultra_quality") : DlssName(m);
        string scaleHeld = UpscalerModes.Fits(output) ? null :
            GameMenu.Format(M("upscaler.scale_held"),GraphicsSettings.RenderScaleMost(output[0],output[1]) + " %");
        bool preview = false;
        Action cancel = null;
        var modes = (Border)LockedSegments(GameMenu.Label(mode,locale.Code,false),words.Select(label).ToArray(),
            Math.Max(0,Array.IndexOf(words,UpscalerModes.Selected(g))),
            words.Select(m => m == "dlaa" && !dlaa ? dlaaHeld : m == UpscalerModes.Ultra ? scaleHeld : null).ToArray(),
            i => {
                if (preview || (words[i] == UpscalerModes.Ultra && scaleHeld != null)) return;
                if (cancel != null) cancel();
                UpscalerModes.Choose(g,words[i]);
                SaveGraphics(g);
            },edit && upscaled && MenuLock(mode) == null);
        if (upscaled) modes.ToolTip = T("renderModes",String.Join("  ·  ",words.Where(m => m != "custom")
            .Select(m => label(m) + " " + SizeText(m == UpscalerModes.Ultra ? GraphicsSettings.RenderSize(output[0],output[1],UpscalerModes.Percent)
                : GraphicsSettings.RenderSizeAt(output[0],output[1],OutputShapes.ModePart(m,g.RenderScale))))));
        var heldNote = new StackPanel();
        if (upscaled && !dlaa && g.DlssMode == "dlaa") { var held = Text(dlaaHeld,12.5,P("Muted")); held.Margin = new Thickness(0,6,0,0); heldNote.Children.Add(held); }
        string titleAa = TitleAaWords(g);
        if (titleAa != null) { var aa = Text(titleAa,12.5,P("Muted")); aa.Margin = new Thickness(0,6,0,0); heldNote.Children.Add(aa); }
        Opt(card,GameMenu.Label(mode,locale.Code,false),When("dlss_mode"),LineOf(mode),modes,heldNote.Children.Count > 0 ? heldNote : null,null,"upscalerMode");
        if (g.DlssMode == "custom") {
            cancel = RenderScaleRow(card,g,edit && upscaled,percent => {
                if (!words.Contains(UpscalerModes.Ultra)) return;
                int at = Array.IndexOf(words,percent == UpscalerModes.Percent ? UpscalerModes.Ultra : "custom");
                preview = true;
                try { ((RadioButton)((Panel)modes.Child).Children[at]).IsChecked = true; }
                finally { preview = false; }
            });
        }
        if (GraphicsSettings.SharpenShown(g.Upscaler)) SharpenRow(card,g,edit,dlssSelected);
        if (!upscaled) ScaleRow(card,g,edit,outputNow);
        if (dlssSelected) {
            DlssPresetRow(card,g,edit,dlss);
            RayReconstructionRow(card,g,edit,dlss,titleAa != null,caps);
        }
        Kicker(card,M("panel.frame_generation"));
        var fg = Setting("frame_generation"); var gen = Setting("frame_generator");
        var names = new[]{GameMenu.Label(fg,locale.Code,false),LineOf(fg),GameMenu.Label(gen,locale.Code,false),LineOf(gen),M("menu.hint.default")};
        var offered = FrameGenRows(card,g,edit,dlss,fsr,names);
        FrameGeneratorRows(card,g,edit,offered,names);
        if (!AdapterSettings.Enabled || SettingsGpu != null) { ReflexRow(card,g,edit,nvidia,ReflexWhyNot(nvidia,caps,g.FrameGenerator)); FrameWarpRows(card,g,edit,nvidia,caps); }
        AntiLagRow(card,g,edit,caps);
    }

    void UpscalerRow(Panel card,GraphicsSettings g,bool edit,Dictionary<string,object> caps,bool dlss,bool fsr) {
        var up = Setting("upscaler");
        string name = GameMenu.Label(up,locale.Code,false), locked = MenuLock(up);
        var why = new Dictionary<string,string> { {"off",null},
            {"dlss",AdapterSettings.Enabled && !AdapterSettings.Rtx(SettingsGpu,caps)
                ? M(NvidiaCard() ? "panel.rtx_only" : "panel.nvidia_only") : UpscalerLock(caps,"dlss",dlss,T("upscalerMenuNoDlss"))},
            {"fsr",UpscalerLock(caps,"fsr",fsr,T("fgNoFsr"))},
            {"xess",UpscalerLock(caps,"xess",demo || Engine.HasXess(Engine.Folder),T("xessNotPackaged"))} };
        string engineTakes = why["dlss"] == null ? "dlss" : why["fsr"] == null ? "fsr" : "off";
        var words = GraphicsSettings.Upscalers.ToList();
        if (g.Upscaler == GraphicsSettings.Auto) words.Insert(0,GraphicsSettings.Auto);
        var labels = words.Select(u => u == GraphicsSettings.Auto ? M("menu.hint.default") + " · " + GameMenu.Choice(engineTakes,locale.Code) : GameMenu.Choice(u,locale.Code)).ToArray();
        var below = new StackPanel();
        var note = LockNote(locked);
        if (note != null) below.Children.Add(note);
        if (AdapterSettings.Enabled && g.Upscaler == "dlss" && why["dlss"] != null)
            below.Children.Add(LockNote(why["dlss"]));
        string running = g.Upscaler == GraphicsSettings.Auto ? engineTakes : g.Upscaler;
        string version = running == "off" ? null : EngineOffer.Upscaler(caps,running).Version;
        var noFsr4 = ReasonNote(ConfigReasons.Fsr4(SettingsGpu,caps,running));
        if (noFsr4 != null) below.Children.Add(noFsr4);
        else {
            if (!String.IsNullOrWhiteSpace(version)) {
                var loaded = Text(GameMenu.Choice(running,locale.Code) + " " + version.Trim() + " · " + T("loadedLastSession"),12.5,P("Muted"));
                loaded.Margin = new Thickness(0,6,0,0); below.Children.Add(loaded);
            }
            if (running == "fsr" && ConfigReasons.FsrNoteShown(SettingsGpu,version)) {
                var rule = Text(T("fsr4Rule"),12.5,P("Muted")); rule.Margin = new Thickness(0,6,0,0); below.Children.Add(rule);
            }
        }
        Opt(card,name,When("upscaler"),LineOf(up),LockedSegments(name,labels,Math.Max(0,words.IndexOf(g.Upscaler)),words.Select(u => u == GraphicsSettings.Auto ? null : why[u]).ToArray(),
            i => { if (words[i] == GraphicsSettings.Auto) return; g.ChooseUpscaler(words[i]); SaveGraphics(g); RefreshSection(); },edit && locked == null,true),
            below.Children.Count > 0 ? below : null,null,"upscaler");
    }
    string UpscalerLock(Dictionary<string,object> caps,string upscaler,bool here,string missing) {
        string refusal = EngineOffer.Refusal(EngineOffer.Upscaler(caps,upscaler),CapabilitiesStale());
        if (refusal != null) return T("fgNotOffered") + (refusal.Length == 0 ? "" : " (" + refusal + ")");
        return here ? null : missing;
    }
    bool CapabilitiesStale() {
        if (demo) return false;
        try {
            string file = Path.Combine(Path.GetDirectoryName(GraphicsSettings.PathIn(SettingsHome)),"capabilities.json");
            var last = Library.Recent(prefs.library);
            return File.Exists(file) && EngineOffer.Stale(File.GetLastWriteTimeUtc(file),last == null ? null : last.LastPlayed);
        } catch (IOException) { return false; } catch (UnauthorizedAccessException) { return false; }
    }
    void DlssPresetRow(Panel card,GraphicsSettings g,bool edit,bool dlss) {
        string presetForced = !String.IsNullOrEmpty(Environment.GetEnvironmentVariable("KELVAROQ_DLSS_PRESET")) ? GameMenu.Format(M("menu.status.forced"),"KELVAROQ_DLSS_PRESET") : null;
        string presetLock = presetForced ?? (dlss ? null : T("upscalerMenuNoDlss"));
        Opt(card,M("panel.dlss_preset"),When("dlss_preset"),M("panel.help.dlss_preset"),Segmented(M("panel.dlss_preset"),
            GameMenu.Presets.Select(p => p == "default" ? M("menu.hint.default") : p == "recommended" ? M("menu.dlss_preset.recommended") : p.ToUpperInvariant()).ToArray(),
            Math.Max(0,Array.IndexOf(GameMenu.Presets,g.DlssPreset)),
            i => { g.DlssPreset = GameMenu.Presets[i]; SaveGraphics(g); },edit && presetLock == null),LockNote(presetLock));
    }
    void FrameGeneratorRows(Panel card,GraphicsSettings g,bool edit,FrameGen f,string[] names) {
        string generator = g.FrameGenerator, chosen = g.FrameGeneration, locked = MenuLock(Setting("frame_generator"));
        var words = GraphicsSettings.FrameGenerators;
        var below = new StackPanel();
        foreach (var said in new[]{ConfigReasons.Unchecked(f,chosen,generator),ConfigReasons.FsrMissing(f,chosen,generator,demo || Engine.HasFsr(Engine.Folder)),
                ConfigReasons.XessNext(chosen,generator,EngineCapabilities())})
            if (said != null) below.Children.Add(ReasonNote(said));
        var lockNote = LockNote(locked);
        if (lockNote != null) below.Children.Add(lockNote);
        string dlssWhy = !f.Dlss ? T(f.MissingKey("dlss")) : f.DlssNeedsHags ? T("fgNeedsHags") : null;
        if (AdapterSettings.Enabled && !NvidiaCard()) dlssWhy = M("panel.nvidia_only");
        else if (AdapterSettings.Enabled && f.RouteOff) dlssWhy = T("fgRouteOff");
        else if (AdapterSettings.Enabled && f.RtxSeries < 40 && !f.RouteOn && !f.Dlss)
            dlssWhy = M("panel.fg_native");
        if (AdapterSettings.Enabled && generator == "dlss" && dlssWhy != null)
            below.Children.Add(LockNote(dlssWhy));
        string xessWhy = f.Available["xess"] ? null : T(f.NoXessKey) + (f.EngineReason.ContainsKey("xess") ? " (" + f.EngineReason["xess"] + ")" : "");
        Opt(card,names[2],When("frame_generator",generator,names[2]),names[3],LockedSegments(names[2],
            new[]{names[4] + " · " + GeneratorName(chosen,null),"DLSS","FSR",GameMenu.Choice("xess",locale.Code)},
            Math.Max(0,Array.IndexOf(words,generator)),
            new[]{null,dlssWhy,f.Fsr ? null : T(f.MissingKey("fsr")),xessWhy},
            i => {
                if (playing && WaitsForStart("frame_generator",generator,words[i])) pendingNext.Add(names[2]);
                g.FrameGenerator = words[i]; SaveGraphics(g); RefreshSection();
            },edit && (chosen != "off" || AdapterSettings.Enabled) && locked == null,true),below.Children.Count > 0 ? below : null);
        MfgRow(card,g,edit,f);
        DlssFgRtx2030Row(card,g,edit,f);
        XefgMfgRow(card,g,edit,f);
        FgAutoRow(card,g,edit,f);
    }
    string ReflexWhyNot(bool nvidia,Dictionary<string,object> caps,string generator) {
        if (!nvidia) return Capital(M("panel.not_nvidia"));
        string word = ReflexLock(caps,generator);
        return word == ReflexOffer.Xell ? T("reflexXell") : word == ReflexOffer.Refused ? T("fgNotOffered") : null;
    }
    string ReflexLock(Dictionary<string,object> caps,string generator) {
        return AdapterSettings.Enabled ? ReflexOffer.Lock(SettingsGpu,caps,generator,playing,ReflexOffer.Early) : null;
    }
    void ReflexRow(Panel card,GraphicsSettings g,bool edit,bool nvidia,string whyNot) {
        var reflex = Setting("reflex");
        string maker = LatencyMaker();
        if (maker != null) { MakerLatencyRow(card,g,edit,maker); return; }
        bool shown = nvidia && whyNot == null;
        string name = GameMenu.Label(reflex,locale.Code,false), locked = MenuLock(reflex) ?? whyNot;
        Opt(card,name,When("reflex"),LineOf(reflex),LockedSegments(name,
            new[]{M("off"),M("on"),GameMenu.Choice("boost",locale.Code)},ReflexShown(g.Reflex,shown),new[]{shown && g.FrameGeneration != "off" ? T("fgReflex") : null,null,null},
            i => { g.Reflex = GraphicsSettings.Reflexes[i]; SaveGraphics(g); },edit && locked == null),LockNote(locked),null,"reflex");
    }
    internal static int ReflexShown(string reflex,bool nvidia) {
        return nvidia ? Math.Max(0,Array.IndexOf(GraphicsSettings.Reflexes,reflex)) : 0;
    }
    static bool AntiLagReporting {
        get { return Environment.GetEnvironmentVariable("KELVAROQ_ANTILAG2_STATUS") != "0"; }
    }
    string AntiLagSample(Dictionary<string,object> caps) {
        return AntiLagReporting ? EngineOffer.AntiLagState(caps,CapabilitiesStale()) : null;
    }
    string antiLagSeen;

    internal bool AntiLagShown(Dictionary<string,object> caps) {
        if (AdapterSettings.Enabled && !AmdCard()) return false;
        if (AntiLagReporting && CapabilitiesStale()) return AmdCard();
        if (AntiLagReporting && EngineOffer.AntiLagState(caps,false) != null) return true;
        var said = EngineOffer.AntiLag(caps);
        if (AdapterSettings.Enabled) return SettingsGpu != null && SettingsGpu.Amd && said.Available != false;
        return said.Known ? said.Available == true : AmdCard();
    }
    void AntiLagRow(Panel card,GraphicsSettings g,bool edit,Dictionary<string,object> caps) {
        string state = antiLagSeen = AntiLagSample(caps);
        if (LowLatency.OneRow || !AntiLagShown(caps)) return;
        string name = M("menu.antilag");
        bool locked = state == "bypassed" || state == "unavailable" || state == "failed";
        TextBlock note = null;
        if (state != null) {
            string key = state == "on" || state == "off" ? state : state == "unavailable" ? "unknown" : "menu.antilag." + state;
            string label = M("menu.antilag.sample") + " · " + M(key);
            if (state == "bypassed") label += " (KELVAROQ_ANTILAG2=0)";
            note = Text(label,12.5,P(locked ? "Amber" : "Muted"));
            note.Margin = new Thickness(0,6,0,0);
        }
        var warning = Text(T("antiLagAdvice"),13,P("Amber"));
        bool warn = Product.Enabled("KELVAROQ_ANTILAG_WARNING");
        warning.Visibility = warn && !locked && g.AntiLag ? Visibility.Visible : Visibility.Collapsed;
        var notes = new StackPanel();
        if (note != null) notes.Children.Add(note);
        notes.Children.Add(warning);
        Opt(card,name,When("anti_lag"),M("menu.antilag.help"),Switch(name,g.AntiLag && !locked,edit && !locked,v => {
            g.AntiLag = v;
            warning.Visibility = warn && v ? Visibility.Visible : Visibility.Collapsed;
            SaveGraphics(g);
        }),notes);
    }
}
}
