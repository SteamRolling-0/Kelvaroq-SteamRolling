// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    string EnginePath { get { return demo ? @"C:\Program Files\Kelvaroq\native\kelvaroq-engine.exe" : Product.EngineIn(Engine.Folder); } }
    string CheckedCache { get { return demo ? @"D:\Kelvaroq\cache" : prefs.ActiveCache; } }
    string CapabilitiesPath { get { return System.IO.Path.Combine(System.IO.Path.GetDirectoryName(GraphicsSettings.PathIn(LatestHome)),"capabilities.json"); } }
    static string SystemDrive { get { return (Environment.GetEnvironmentVariable("SystemDrive") ?? "C:").TrimEnd('\\'); } }
    bool demoAslrOff;
    List<HardwareCheck> HardwareChecks(bool unmeasured = false) {
        string cache = CheckedCache;
        long? free = demo ? (long?)(412L << 30) : Requirements.FreeBytes(prefs.ActiveCache);
        var os = demo ? null : EngineOs.Read(CapabilitiesPath);
        var checks = Requirements.Checks(hardware,locale,Now,free,cache,Size,EnginePath,os != null && os.Checks.Count > 0 ? os.Checks : null,demo ? null : GpuPreference.Read(EnginePath));
        if (AslrPolicy.Check && (demo ? demoAslrOff : AslrPolicy.SystemDisabled()))
            checks.Insert(0,AslrPolicy.Warning(locale,AslrPolicy.Force));
        var commit = CommitRow();
        if (commit != null) checks.Add(commit);
        else if (unmeasured && !demo)
            checks.Add(new HardwareCheck { Key = "commit", Glyph = "\uE964", Label = T("checkCommit"), Value = T("unknown"), State = CheckState.Unknown });
        string systemDrive = SystemDrive;
        long[] systemSpace = demo ? null : Requirements.DriveSpace(systemDrive + "\\");
        var system = Requirements.SystemDiskCheck(systemSpace != null ? (long?)systemSpace[0] : null,systemDrive,locale,Size);
        string cacheDrive = (System.IO.Path.GetPathRoot(cache ?? "") ?? "").TrimEnd('\\');
        bool cacheWarns = checks.Any(c => c.Key == "disk" && c.State != CheckState.Ok);
        if (system != null && !(cacheWarns && String.Equals(cacheDrive,systemDrive,StringComparison.OrdinalIgnoreCase))) checks.Add(system);
        if (unmeasured && !demo && systemSpace == null)
            checks.Add(new HardwareCheck { Key = "systemDisk", Glyph = "\uEDA2", Label = T("checkSystemDisk"), Value = T("unknown"), State = CheckState.Unknown });
        var driverShaders = Requirements.DriverShaderCacheCheck(NvidiaPc,demo ? NvGlobalCache.Text(NvGlobalCache.Wanted) : nvGlobal,prefs.nvGlobalCache,locale,Size,NvGlobalSwitchPath,NvRepairPath);
        if (driverShaders != null) checks.Add(driverShaders);
        if (os == null && !demo) {
            int build = Requirements.WindowsBuildNow();
            if (Requirements.HagsSetting(build) == false) checks.Add(new HardwareCheck { Key = "hags", Glyph = Shell.GlyphOf(0xE7F4), Label = T("checkHags"), Value = T("hagsOffSetting"), State = CheckState.Warn, Advice = T("adviceHags") });
        }
        if (os != null) {
            if (os.Supported == false || os.Unsupported) {
                string why = os.UnsupportedReason ?? T("adviceWindowsOld");
                if (os.MissingImports.Count > 0) why += "\n" + T("missingImports",String.Join(", ",os.MissingImports.Take(8)) + (os.MissingImports.Count > 8 ? ", …" : ""));
                checks.Add(new HardwareCheck { Key = "preflight", Glyph = Shell.GlyphOf(0xE7BA), Label = T("checkPreflight"), Value = T("preflightRefused"), State = CheckState.Fail, Advice = why });
            } else if (os.MissingImports.Count > 0)
                checks.Add(new HardwareCheck { Key = "preflight", Glyph = Shell.GlyphOf(0xE7BA), Label = T("checkPreflight"), Value = T("importsMissing",os.MissingImports.Count), State = CheckState.Warn,
                    Advice = T("missingImports",String.Join(", ",os.MissingImports.Take(8)) + (os.MissingImports.Count > 8 ? ", …" : "")) });
            if (os.Hags == false && os.HagsSupported != false) checks.Add(new HardwareCheck { Key = "hags", Glyph = Shell.GlyphOf(0xE7F4), Label = T("checkHags"), Value = T("hagsOff"), State = CheckState.Warn, Advice = T("adviceHags") });
            bool windows10 = os.Windows11 == false || (os.Build > 0 && os.Build < Requirements.Windows11Build);
            if (windows10 && os.Missing.Count > 0) {
                var names = os.Missing.Select(m => OsFeature(m.Key) + (m.Value > 0 ? " (build " + m.Value + ")" : ""));
                checks.Add(new HardwareCheck { Key = "windows11", Glyph = Shell.GlyphOf(0xE770), Label = T("checkWindows11"), Value = T("windows11Missing",os.Missing.Count),
                    State = CheckState.Warn, Advice = T("adviceWindows11",String.Join(", ",names)) });
            }
        }
        return checks;
    }
    HardwareCheck CommitRow() {
        if (SessionUsesCommit) return null;
        if (CommitRowProbe != null) return CommitRowProbe();
        if (demo) return null;
        long ram, limit, available;
        if (!HardwareProbe.CommitLimit(out ram,out limit,out available)) return null;
        return CommitAdvice.Check(ram,limit,available,Requirements.PagingFiles(),locale);
    }
    bool commitAccepted;
    bool CommitGate(GameEntry g,bool playNow,BenchRun run) {
        if (demo || commitAccepted) return false;
        var row = CommitRow();
        if (!CommitAdvice.Warns(row)) return false;
        AskCommit(row,delegate {
            commitAccepted = true; Launch(g,playNow,run);
        });
        return true;
    }
    void AskCommit(HardwareCheck row,Action proceed) {
        bool large = row.Key == CommitAdvice.LargeFile;
        string message = row.Value + "\n\n" + row.Advice;
        if (!large) message += "\n\n" + T("commitGateBody");
        Ask(T(large ? "checkCommit" : "commitGateTitle"),message,T("commitContinue"),proceed);
    }
    string OsFeature(string id) {
        string key = "os_" + id;
        return locale.Strings.ContainsKey(key) ? T(key) : id;
    }
    Brush StateBrush(CheckState s) {
        return P(s == CheckState.Ok ? "AccentLine" : s == CheckState.Warn ? "Amber" : s == CheckState.Fail ? "Danger" : "Never");
    }
    Brush StateSoft(CheckState s) {
        return P(s == CheckState.Ok ? "AccentSoft" : s == CheckState.Warn ? "AmberSoft" : s == CheckState.Fail ? "DangerSoft" : "Field");
    }
    static string StateGlyph(CheckState s) {
        return s == CheckState.Ok ? "\uE73E" : s == CheckState.Warn ? "\uE7BA" : s == CheckState.Fail ? "\uE711" : "\uE9CE";
    }
    string VerdictText(CheckState s) {
        return T(s == CheckState.Ok ? "verdictReady" : s == CheckState.Warn ? "verdictWarn" : s == CheckState.Fail ? "verdictFail" : "verdictUnknown");
    }
    Border VerdictBadge(CheckState s) {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(Glyph(StateGlyph(s),12,StateBrush(s)));
        var t = new TextBlock { Text = VerdictText(s), FontSize = 12.5, FontWeight = FontWeights.SemiBold, Foreground = StateBrush(s), Margin = new Thickness(7,0,0,0) };
        row.Children.Add(t);
        return new Border { Background = StateSoft(s), Padding = new Thickness(10,4,12,5),
            VerticalAlignment = VerticalAlignment.Center, Child = row };
    }
    string TierText(string tier) { return tier == null ? T("unknown") : T(tier == "high" ? "tierHigh" : tier == "medium" ? "tierMedium" : "tierLow"); }
    void CheckRows(Panel card,IEnumerable<HardwareCheck> checks) {
        foreach (var c in checks) {
            if (card.Children.Count > 0) card.Children.Add(new Border { Height = 1, Background = P("Edge") });
            var dock = new DockPanel { Margin = new Thickness(0,11,0,11) };
            var mark = new Border { Width = 26, Height = 26, Background = StateSoft(c.State),
                VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0,0,14,0), Child = Glyph(StateGlyph(c.State),11,StateBrush(c.State)) };
            ((TextBlock)mark.Child).HorizontalAlignment = HorizontalAlignment.Center;
            DockPanel.SetDock(mark,Dock.Left); dock.Children.Add(mark);
            var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
            var line = new Grid();
            line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(192) });
            line.ColumnDefinitions.Add(new ColumnDefinition());
            line.Children.Add(Line(c.Label,14,P("Ink"),600));
            var value = Text(c.Brand != null ? c.Shown ?? c.Value : c.Value,13.5,P("Muted"));
            FrameworkElement shown = c.Brand != null ? (FrameworkElement)Branded(value,c.Brand) : value;
            Grid.SetColumn(shown,1); line.Children.Add(shown);
            text.Children.Add(line);
            if (!String.IsNullOrEmpty(c.Advice)) {
                var advice = Text(c.Advice,13,c.State == CheckState.Fail ? P("Danger") : P("Ink"));
                advice.Margin = new Thickness(0,5,0,0); advice.Opacity = c.State == CheckState.Fail ? 1 : 0.86;
                text.Children.Add(advice);
            }
            if (!String.IsNullOrEmpty(c.Copy)) text.Children.Add(CopyLine(c.Copy));
            AutomationProperties.SetName(dock,c.Label + ": " + c.Value + (String.IsNullOrEmpty(c.Advice) ? "" : ". " + c.Advice) + (String.IsNullOrEmpty(c.Copy) ? "" : " " + c.Copy));
            dock.Children.Add(text);
            card.Children.Add(dock);
        }
    }
    FrameworkElement CopyLine(string path) {
        var line = new DockPanel { Margin = new Thickness(0,8,0,0) };
        var copy = Btn(T("copyPath"),delegate {
            try { Clipboard.SetText(path); Toast(T("pathCopied"),null,"success"); }
            catch (System.Runtime.InteropServices.ExternalException) { Toast(T("pathNotCopied"),null,"error"); }
        },"Button",GlyphOf(0xE8C8));
        copy.MinHeight = 32; copy.VerticalAlignment = VerticalAlignment.Center; copy.Margin = new Thickness(12,0,0,0);
        DockPanel.SetDock(copy,Dock.Right); line.Children.Add(copy);
        var shown = Text(path,12.5,P("Ink")); shown.FontFamily = Mono;
        line.Children.Add(new Border { Background = P("Field"), Padding = new Thickness(10,6,10,6), VerticalAlignment = VerticalAlignment.Center, Child = shown });
        return line;
    }
    void HardwareSummary(Panel parent,bool compact) {
        var gpu = hardware == null ? null : hardware.Preferred;
        var checks = HardwareChecks();
        var verdict = Requirements.Verdict(checks);
        var badge = VerdictBadge(verdict);
        var card = Card(parent,T("detected"),null,badge);
        var head = new StackPanel { Margin = new Thickness(0,0,0,6) };
        bool named = gpu != null && !String.IsNullOrWhiteSpace(gpu.name);
        string maker = named ? BrandMarks.HardwareBrand(gpu.name,gpu.vendor) : null;
        var name = Heading(named ? BrandMarks.Shown(gpu.name,maker) : T("unknown"),20,P("Ink"));
        head.Children.Add(maker != null ? (UIElement)Branded(name,maker) : name);
        string tier = Requirements.Tier(hardware);
        var sub = Text(T("tierLine",TierText(tier)),13,P("Muted")); sub.Margin = new Thickness(0,4,0,4); head.Children.Add(sub);
        card.Children.Add(head);
        var rows = new StackPanel();
        CheckRows(rows,checks);
        card.Children.Add(rows);
        if (!compact && gpu != null) {
            var caps = Text(T("capabilities",Capability(gpu.barriers),Capability(gpu.upload_heap),
                gpu.wave_min == 0 ? T("unknown") : gpu.wave_min == gpu.wave_max ? gpu.wave_max.ToString() : gpu.wave_min + "–" + gpu.wave_max),12,P("Faint"));
            caps.Margin = new Thickness(40,4,0,4); card.Children.Add(caps);
            var extra = new List<string>();
            if (gpu.budget.HasValue) extra.Add(T("videoBudget",Size(gpu.budget.Value)));
            if (hardware.logical > 0) extra.Add(T("cpuThreads",hardware.physical,hardware.logical));
            if (gpu.probed == false) extra.Add(T("probeListed"));
            if (extra.Count > 0) { var more = Text(String.Join("  ·  ",extra),12,P("Faint")); more.Margin = new Thickness(40,0,0,8); card.Children.Add(more); }
        }
    }
    FrameworkElement Detecting() {
        var wait = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,6,0,12) };
        var live = Dot(P("AccentLine")); Motion.Pulse(live); wait.Children.Add(live);
        var t = Text(T("detectingHardware"),13.5,P("Muted")); t.Margin = new Thickness(10,0,0,0); wait.Children.Add(t);
        return wait;
    }
}
}
