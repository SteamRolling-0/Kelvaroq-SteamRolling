// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Small38Checks(string root) {
        UiContext();
        var failed = new List<string>();
        Action<string,Action> part = (name,run) => { try { run(); } catch (Exception e) { failed.Add(name + ": " + e.Message); } };
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(what); };
        Action<ButtonBase> click = b => b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
        string home = Path.Combine(root,"small38"); Directory.CreateDirectory(home);
        const long G = 1L << 30;
        Func<string,long,long,Hardware> pc = (name,vram,ram) => new Hardware { gpus = new[]{ new Gpu { name = name, vendor = 0x10de, vram = vram * G, fl12 = true, uma = false,
            sm66 = true, mesh = true, bindless = true, root11 = true, upload_heap = true, dxr = 11, probed = true, cpu_visible = vram * G } },
            physical = 8, logical = 16, ram = ram * G, available_ram = ram * G / 2, Build = "26100" };
        Func<Hardware> rtx4060 = () => pc("NVIDIA GeForce RTX 4060",8,16);
        Func<Hardware,Tuning> tuned = h => { var t = Tuning.For(h,true,true); if (t != null) t.FitOutput(1920,1080); return t; };
        Func<Tuning,string> said = t => t == null ? "none" : t.Console + " " + t.Resolution + " " + t.Upscaler + " " + t.DlssMode + " fg " + t.FrameGeneration
            + " textures -" + t.TextureDetail + " stream " + t.StreamBudget + " rt " + t.RayTracing + " rate " + t.FrameRate
            + " base " + t.AdvisedBase.ToString("0.00",System.Globalization.CultureInfo.InvariantCulture);
        Func<IEnumerable<TuneChange>,string> keys = list => String.Join(",",list.Select(c => c.Key + "=" + c.Picked + (c.Proposal ? "?" : "")));
        Func<double,FrameGen> measure = median => FrameGen.From(Files.Json.Deserialize<Dictionary<string,object>>(
            "{\"format\":\"kelvaroq-capabilities\",\"measured_with\":{\"segment_since_s\":600,\"seconds\":600,\"base_fps\":{\"median\":"
            + median.ToString(System.Globalization.CultureInfo.InvariantCulture) + ",\"low_1pct\":18,\"run_average\":" + median.ToString(System.Globalization.CultureInfo.InvariantCulture)
            + "},\"console\":\"series-s\",\"upscaler\":{\"running\":\"dlss\",\"mode\":\"quality\",\"custom_percent\":null,\"scale\":0.667},"
            + "\"render\":{\"width\":1280,\"height\":720,\"from\":\"dlss_feature\"},\"output\":{\"width\":1920,\"height\":1080},\"frame_generation\":null,"
            + "\"ray_tracing\":\"dxr\",\"title_rate\":30,\"frame_rate_cap\":null}}"));
        string was = Environment.GetEnvironmentVariable(Optimizer.ProposalsSwitch);
        try {
            Environment.SetEnvironmentVariable(Optimizer.ProposalsSwitch,null);

            part("rtx4060",() => {
                var t = tuned(rtx4060());
                need(t != null && t.Console == "series-s" && t.Resolution == "1920x1080" && t.Upscaler == "dlss" && t.DlssMode == "quality" && t.FrameGeneration == "off"
                    && t.TextureDetail == 1 && t.Target == 30 && t.FrameGenerationOffered && t.TwoX,"the picked settings: " + said(t));
                need(!t.BaseMeasured && t.AdvisedBase > 23.5 && t.AdvisedBase < 24.1,"the estimated base at Quality: " + said(t));
                var g = GraphicsSettings.Defaults(); g.Recommend(t);
                var game = new GameEntry { console = "series-s" }; var p = new Preferences();
                var offered = Optimizer.Proposals(t,g);
                need(offered.Count == 2,"two proposals: " + keys(offered));
                var mode = offered[0]; var fg = offered[1];
                need(mode.Key == "upscalerMode" && mode.Proposal && (string)mode.Now == "quality" && (string)mode.Picked == "performance" && mode.Reason == "estimated"
                    && mode.Target == 30 && mode.BaseFps > 28.0 && mode.BaseFps < 28.5,"Performance, its estimated base: " + mode.Picked + " " + mode.BaseFps);
                need(fg.Key == "frameGeneration" && fg.Proposal && (string)fg.Picked == "2x" && fg.Reason == "display" && Math.Abs(fg.BaseFps - t.AdvisedBase) < 1e-9
                    && fg.Bases != null && fg.Bases["performance"] == mode.BaseFps,"x2, the base at Quality: " + fg.Picked + " " + fg.BaseFps);
                var all = Optimizer.Diff(t,g,game,p,false);
                need(!all.Any(c => c.Proposal || c.Key == "upscalerMode" || c.Key == "frameGeneration"),"Apply all: " + keys(all));
                var before = Optimizer.Remember(g,game,p);
                Optimizer.Apply(new[]{ mode, new TuneChange { Key = "upscalerMode", Now = "quality", Picked = t.DlssMode } },t,g,game,p,false);
                need(g.DlssMode == "performance","the proposal wins over the picked mode: " + g.DlssMode);
                Optimizer.Apply(new[]{ fg },t,g,game,p,false);
                need(g.FrameGeneration == "2x" && g.TextureDetail == 1,"x2 applied when ticked, nothing else: " + g.FrameGeneration);
                Optimizer.Undo(before,g,game,p);
                need(g.DlssMode == "quality" && g.FrameGeneration == "off","undone: " + g.DlssMode + " " + g.FrameGeneration);
                g.DlssMode = "performance"; g.FrameGeneration = "2x";
                need(Optimizer.Proposals(t,g).Count == 0,"held already: " + keys(Optimizer.Proposals(t,g)));
            });

            part("12gb",() => {
                foreach (var h in new[]{ pc("NVIDIA GeForce RTX 3060",12,16), pc("NVIDIA GeForce RTX 4070",12,32) }) {
                    var t = tuned(h);
                    var g = GraphicsSettings.Defaults(); g.Recommend(t);
                    need(t != null && t.VideoGiB == 12 && Optimizer.Proposals(t,g).Count == 0,h.Preferred.name + " 12 GB: " + keys(Optimizer.Proposals(t,g)) + " (" + said(t) + ")");
                }
                var low = tuned(pc("NVIDIA GeForce RTX 3060",12,16));
                need(low.AdvisedBase < 28.5,"the 12 GB case is under the floor: " + said(low));
            });

            part("measured",() => {
                var held = Tuning.For(rtx4060(),true,true); held.AfterGame(measure(31)); held.FitOutput(1920,1080);
                var g = GraphicsSettings.Defaults(); g.Recommend(held);
                need(held.BaseMeasured && held.AdvisedBase >= 28.5 && held.DlssMode == "quality" && Optimizer.Proposals(held,g).Count == 0,
                    "a measured base of 31: " + keys(Optimizer.Proposals(held,g)) + " (" + said(held) + ")");
                var slow = Tuning.For(rtx4060(),true,true); slow.AfterGame(measure(22)); slow.FitOutput(1920,1080);
                var gs = GraphicsSettings.Defaults(); gs.Recommend(slow);
                var offered = Optimizer.Proposals(slow,gs);
                need(slow.BaseMeasured && offered.Count == 2 && (string)offered[0].Picked == "performance" && offered[0].Reason == "measured" && slow.FrameGeneration == "off",
                    "a measured base of 22: " + keys(offered) + " (" + said(slow) + ")");
            });

            part("switch",() => {
                var t = tuned(rtx4060());
                var g = GraphicsSettings.Defaults(); g.Recommend(t);
                Environment.SetEnvironmentVariable(Optimizer.ProposalsSwitch,"0");
                try {
                    need(Optimizer.Proposals(t,g).Count == 0,"switched off: " + keys(Optimizer.Proposals(t,g)));
                    var shell = SmallShell(home,"en",rtx4060(),false);
                    int under = shell.overlay.Children.Count;
                    shell.ShowOptimize(shell.Tuned);
                    need(shell.overlay.Children.Count == under,"switched off: no window where nothing differs");
                    need(AimButton(shell) == null,"switched off: no way from the pill");
                } finally { Environment.SetEnvironmentVariable(Optimizer.ProposalsSwitch,null); }
                need(Optimizer.Proposals(t,g).Count == 2,"on again");
            });

            part("firstStart",() => {
                var files = new List<string>();
                var tables = new List<string>();
                foreach (string value in new[]{ null, "0" }) {
                    Environment.SetEnvironmentVariable(Optimizer.ProposalsSwitch,value);
                    try {
                        var t = tuned(rtx4060());
                        tables.Add(said(t));
                        need(t.DlssMode == "quality" && t.FrameGeneration == "off" && t.TextureDetail == 1 && t.Resolution == "1920x1080","Tuning.For (" + value + "): " + said(t));
                        var performance = GraphicsGoal.For(t,GraphicsGoal.Performance);
                        need(performance.DlssMode == "performance" && performance.FrameGeneration == "off","Performance on 8 GB (" + value + "): " + said(performance));
                        var quality = GraphicsSettings.Defaults();
                        var changes = GraphicsGoal.Apply(t,GraphicsGoal.Quality,quality,new GameEntry { console = "series-x" },new Preferences());
                        need(!changes.Any(c => c.Proposal) && quality.DlssMode == "quality" && quality.FrameGeneration == "off" && quality.TextureDetail == 1,
                            "the Quality profile (" + value + "): " + keys(changes));
                        var shell = SmallShell(home,"en",rtx4060(),false);
                        shell.demoGraphics = null;
                        shell.ApplyTuning(shell.Tuned,true);
                        var first = shell.demoGraphics;
                        need(first != null && first.Upscaler == "dlss" && first.DlssMode == "quality" && first.FrameGeneration == "off" && first.TextureDetail == 1,
                            "the first start (" + value + "): " + (first == null ? "nothing" : first.Upscaler + " " + first.DlssMode + " " + first.FrameGeneration + " " + first.TextureDetail));
                        string dir = Path.Combine(home,"fresh-" + (value ?? "on"));
                        if (Directory.Exists(dir)) Directory.Delete(dir,true);
                        Directory.CreateDirectory(dir);
                        shell.RecommendFresh(dir,shell.current);
                        var made = GraphicsSettings.Load(dir);
                        need(made.Upscaler == "dlss" && made.DlssMode == "quality" && made.FrameGeneration == "off" && made.TextureDetail == 1 && made.Resolution == shell.Tuned.Resolution,
                            "the first start's file (" + value + "): " + made.Upscaler + " " + made.DlssMode + " " + made.FrameGeneration + " " + made.TextureDetail + " " + made.Resolution);
                        var json = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(GraphicsSettings.PathIn(dir)));
                        files.Add(String.Join(";",json.Keys.Where(k => k != "updated_at" && k != "updated_by").OrderBy(k => k,StringComparer.Ordinal)
                            .Select(k => k + "=" + Files.Json.Serialize(json[k]))));
                    } finally { Environment.SetEnvironmentVariable(Optimizer.ProposalsSwitch,null); }
                }
                need(tables[0] == tables[1],"Tuning.For the same either way: " + tables[0] + " / " + tables[1]);
                need(files[0] == files[1],"the first start's file the same either way");
            });

            part("window",() => {
                foreach (string code in new[]{ "en", "fr" }) {
                    var shell = SmallShell(home,code,rtx4060(),true);
                    var t = shell.Tuned;
                    need(t != null && t.VideoGiB == 8 && t.DlssMode == "quality" && t.Resolution == "1920x1080",code + ": the window's PC: " + said(t));
                    int under = shell.overlay.Children.Count;
                    shell.ShowOptimize(t);
                    need(shell.overlay.Children.Count == under + 1,code + ": the window shown");
                    var view = OptimizeView.Of(shell,under);
                    need(view.Picked.Count == 1 && view.Picked[0].Value.Key == "upscalerMode" && view.Picked[0].Key.IsChecked == true,code + ": the picked mode's line, ticked: " + keys(view.Picked.Select(x => x.Value)));
                    need(view.Offered.Count == 2 && view.Offered.All(x => x.Key.IsChecked == false),code + ": two proposals, unticked: " + keys(view.Offered.Select(x => x.Value)));
                    need((string)view.Offered[0].Value.Picked == "performance" && (string)view.Offered[1].Value.Picked == "2x",code + ": Performance and x2");
                    need(view.Label() == shell.T("optApplyAll") && view.Apply.IsEnabled,code + ": Apply all, as before");
                    var mode = view.Offered[0].Value; var fg = view.Offered[1].Value;
                    string modeLine = shell.T("optProposeEstimated",mode.BaseFps.ToString("0",shell.locale.Culture),"30");
                    Func<double,string> display = b => shell.T("optProposeFg",(2 * b).ToString("0",shell.locale.Culture),b.ToString("0",shell.locale.Culture));
                    need(view.Says(shell.T("optProposeHeading","30")) && view.Says(modeLine) && view.Says(display(fg.Bases["quality"])),
                        code + ": the heading and the lines: " + String.Join(" | ",view.Texts()));
                    click(view.Apply);
                    var g = shell.demoGraphics;
                    need(shell.overlay.Children.Count == under && g.DlssMode == "quality" && g.FrameGeneration == "off",code + ": Apply all: the picked mode, no generation: " + g.DlssMode + " " + g.FrameGeneration);

                    g.DlssMode = "dlaa";
                    shell.ShowOptimize(t);
                    view = OptimizeView.Of(shell,under);
                    view.Offered[0].Key.IsChecked = true; click(view.Offered[0].Key);
                    need(view.Picked[0].Key.IsChecked == false,code + ": the mode's proposal unticks the picked mode");
                    need(view.Label() == shell.T("optApplySome"),code + ": a selection");
                    need(view.Says(display(fg.Bases["performance"])),code + ": x2 says the lighter base: " + String.Join(" | ",view.Texts()));
                    view.Picked[0].Key.IsChecked = true; click(view.Picked[0].Key);
                    need(view.Offered[0].Key.IsChecked == false && view.Says(display(fg.Bases["quality"])),code + ": the picked mode back, the proposal unticked");
                    view.Offered[0].Key.IsChecked = true; click(view.Offered[0].Key);
                    view.Offered[1].Key.IsChecked = true; click(view.Offered[1].Key);
                    var earlier = LogicalAll<Button>(shell.toastHost).Where(b => NameOf(b) == shell.T("optUndo")).ToList();
                    click(view.Apply);
                    g = shell.demoGraphics;
                    need(g.DlssMode == "performance" && g.FrameGeneration == "2x" && g.TextureDetail == 1,code + ": the ticked proposals applied: " + g.DlssMode + " " + g.FrameGeneration);
                    var undo = LogicalAll<Button>(shell.toastHost).LastOrDefault(b => NameOf(b) == shell.T("optUndo") && !earlier.Contains(b));
                    need(undo != null,code + ": the notice's Undo");
                    click(undo);
                    g = shell.demoGraphics;
                    need(g.DlssMode == "dlaa" && g.FrameGeneration == "off",code + ": undone: " + g.DlssMode + " " + g.FrameGeneration);
                }
            });

            part("pill",() => {
                var shell = SmallShell(home,"en",rtx4060(),false);
                var aim = AimButton(shell);
                need(aim != null && aim.IsEnabled,"the pill's way to the proposals");
                int under = shell.overlay.Children.Count;
                click(aim);
                need(shell.overlay.Children.Count == under + 1,"the window opened from the pill");
                var view = OptimizeView.Of(shell,under);
                need(view.Picked.Count == 0 && view.Offered.Count == 2 && !view.Apply.IsEnabled && view.Label() == shell.T("optApplySome"),
                    "the proposals alone: " + view.Picked.Count + " " + view.Offered.Count + " " + view.Apply.IsEnabled + " " + view.Label());
                var big = SmallShell(home,"en",pc("NVIDIA GeForce RTX 3060",12,16),false);
                need(AimButton(big) == null,"12 GB: no way from the pill");
            });

            part("locales",() => {
                foreach (string key in new[]{"optProposeHeading","optProposeEstimated","optProposeMeasured","optProposeFg","optProposeOpen"}) {
                    string english = new Locale("en").T(key,"AAA","BBB");
                    foreach (string code in Locale.Codes) {
                        string text = new Locale(code).T(key,"AAA","BBB");
                        need(text.Length > 0 && text != key,code + ": " + key + " missing");
                        need(code == "en" || text != english,code + ": " + key + " not translated");
                        foreach (string hole in new[]{"AAA","BBB"}) need(english.Contains(hole) == text.Contains(hole),code + ": " + key + " " + hole);
                    }
                }
            });
        } finally { Environment.SetEnvironmentVariable(Optimizer.ProposalsSwitch,was); }
        if (failed.Count > 0) throw new InvalidOperationException("small38: " + String.Join(" | ",failed));
        Console.WriteLine("small38: Performance and x2 offered unticked on an 8 GB card under its target, out of Apply all, applied when ticked and undone; none on 12 GB, "
            + "on a measured base that holds, or switched off; the first start and the Quality profile unchanged; the words in the seven languages");
    }
    static Shell SmallShell(string home,string code,Hardware h,bool dlaa) {
        var p = new Preferences { onboarded = true, language = code };
        var shell = new Shell(home,p,true);
        Demo.Fill(p);
        shell.hardware = h;
        var game = p.library[0]; game.goal = null;
        var t = shell.Tuned;
        var g = GraphicsSettings.Defaults();
        if (t != null) {
            game.console = t.Console;
            Optimizer.Apply(Optimizer.Diff(t,g,game,p,shell.WideDisplay),t,g,game,p,shell.WideDisplay);
        }
        if (dlaa) g.DlssMode = "dlaa";
        shell.demoGraphics = g;
        shell.current = game; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 0;
        shell.lastPageFailure = null;
        shell.Draw();
        if (shell.lastPageFailure != null) throw new InvalidOperationException("the game's settings page: " + shell.lastPageFailure.Message);
        return shell;
    }
    static Button AimButton(Shell shell) {
        var t = shell.TunedFor(shell.current);
        if (t == null) return null;
        string name = shell.T("optProposeOpen",t.Target.ToString("0",shell.locale.Culture));
        return LogicalAll<Button>((object)shell.gameHeadHost ?? shell.stage).FirstOrDefault(b => NameOf(b) == name);
    }
    sealed class OptimizeView {
        internal UIElement Window;
        internal List<KeyValuePair<CheckBox,TuneChange>> Picked, Offered;
        internal Button Apply;
        internal static OptimizeView Of(Shell shell,int index) {
            var v = new OptimizeView { Window = shell.overlay.Children[index] };
            var lines = LogicalAll<CheckBox>(v.Window).Where(b => b.Tag is TuneChange).Select(b => new KeyValuePair<CheckBox,TuneChange>(b,(TuneChange)b.Tag)).ToList();
            v.Picked = lines.Where(x => !x.Value.Proposal).ToList();
            v.Offered = lines.Where(x => x.Value.Proposal).ToList();
            v.Apply = LogicalAll<Button>(v.Window).FirstOrDefault(b => NameOf(b) == shell.T("optApplyAll") || NameOf(b) == shell.T("optApplySome"));
            if (v.Apply == null) throw new InvalidOperationException("no Apply in the window");
            return v;
        }
        internal string Label() { return ((TextBlock)((StackPanel)Apply.Content).Children[1]).Text; }
        internal List<string> Texts() { return LogicalAll<TextBlock>(Window).Select(x => x.Text).Where(x => !String.IsNullOrEmpty(x)).ToList(); }
        internal bool Says(string text) { return Texts().Contains(text); }
    }
}
}
