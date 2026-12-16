// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal sealed class Crash {
        internal GameEntry Game;
        internal int Code;
        internal string Detail;
        internal TimeSpan Duration;
        internal int? EngineCode;
        internal string Cause, Summary, Engine, ReportPath;
        internal string MfgFallback;
        internal string RouteFallback;
        internal readonly List<string> Hints = new List<string>();
        internal void NoteAntiLag(JournalSession journal) {
            if (Product.Enabled("KELVAROQ_ANTILAG_WARNING") && journal.AntiLagActive && ReasonKey == "reasonDeviceRemoved"
                && !Hints.Contains("anti-lag")) Hints.Add("anti-lag");
        }
        internal bool Frozen;
        internal bool BenchTeleport;
        internal const int BodyLines = 200;
        static readonly System.Text.RegularExpressions.Regex WatchdogAt = new System.Text.RegularExpressions.Regex(
            @"\bkelvaroq-image-[0-9a-f]+\.dll\+0x0*2215c35(?![0-9a-f])",System.Text.RegularExpressions.RegexOptions.IgnoreCase);
        static readonly System.Text.RegularExpressions.Regex WriteAtNull = new System.Text.RegularExpressions.Regex(
            @"^\s+write at 0x0+(?![0-9a-f])",System.Text.RegularExpressions.RegexOptions.IgnoreCase);
        static readonly System.Text.RegularExpressions.Regex FirstFrame = new System.Text.RegularExpressions.Regex(@"^\s+#0\s");
        internal static bool TitleWatchdog(TextReader reader) {
            string line, block = null;
            bool access = false, at = false, write = false, seen = false;
            for (int n = 0; n < BodyLines && (line = reader.ReadLine()) != null; n++) {
                if (line.Trim().Length == 0) { block = null; continue; }
                if (!Char.IsWhiteSpace(line[0])) {
                    int colon = line.IndexOf(':');
                    block = colon > 0 ? line.Substring(0,colon).Trim().ToLowerInvariant() : null;
                    if (block != "exception") continue;
                    if (seen) { block = null; continue; }
                    seen = true;
                    string value = line.Substring(colon + 1).Trim();
                    access = value.StartsWith("0xC0000005",StringComparison.OrdinalIgnoreCase);
                    if (WatchdogAt.IsMatch(value)) at = true;
                    continue;
                }
                if (block == "exception" && WriteAtNull.IsMatch(line)) write = true;
                else if (block == "backtrace" && FirstFrame.IsMatch(line) && WatchdogAt.IsMatch(line)) at = true;
            }
            return access && at && write;
        }
        internal static bool AtTeleport(List<Benchmark.Event> events) {
            if (events == null || events.Count == 0) return false;
            var last = events[events.Count - 1];
            return last.Kind == "setup" && last.Name == "teleport";
        }
        internal string Status {
            get {
                if (EngineCode.HasValue) return Journal.Hex(EngineCode.Value);
                var m = System.Text.RegularExpressions.Regex.Match(Detail ?? "",@"0x[0-9A-Fa-f]{8}\b");
                return m.Success ? "0x" + m.Value.Substring(2).ToUpperInvariant() : Code.ToString(System.Globalization.CultureInfo.InvariantCulture);
            }
        }
        internal string ReasonKey { get { return Frozen ? "reasonFrozen" : Journal.ReasonOf(Cause) ?? Journal.ReasonFor(EngineCode,Code); } }
        internal string Explained { get { return Frozen ? null : Summary; } }
        internal string AloneKey { get { string key = ReasonKey; return key == "reasonDeviceRemoved" ? "reasonDeviceRemovedCode" : key; } }
        internal string LineWords {
            get {
                string key = ReasonKey;
                if (Explained != null && key != "reasonDeviceRemoved") return Explained;
                if (key == "reasonOther" || key == "reasonError") return null;
                return new Locale("en").T(key,Status).TrimEnd('.');
            }
        }
        internal string NoteKey { get { return Frozen && BenchTeleport ? "crashBenchTeleport" : null; } }
        internal bool Unsupported { get { return ReasonKey == "reasonUnsupported"; } }
    }
    void FindCrashReport(Crash crash,DateTime started,JournalSession journal) {
        try {
            string path = null;
            if (journal != null)
                foreach (var line in journal.Lines.AsEnumerable().Reverse().Take(400)) {
                    int at = line.Text.IndexOf("crash report: ",StringComparison.OrdinalIgnoreCase);
                    if (at >= 0) { path = line.Text.Substring(at + 14).Trim().Trim('"'); break; }
                }
            if (path == null || !File.Exists(path)) {
                path = null;
                if (Directory.Exists(home)) {
                    var newest = new DirectoryInfo(home).GetFiles("crash-*.txt").Where(f => f.LastWriteTimeUtc >= started.AddSeconds(-5))
                        .OrderByDescending(f => f.LastWriteTimeUtc).FirstOrDefault();
                    if (newest != null) path = newest.FullName;
                }
            }
            if (path == null) return;
            crash.ReportPath = path;
            using (var reader = new StreamReader(new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete),Encoding.UTF8))
                ReadReport(crash,reader);
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static void ReadReport(Crash crash,TextReader reader) {
        ReadHead(crash,reader);
        crash.Frozen = Crash.TitleWatchdog(reader);
    }
    internal static readonly string[] KnownHints = {"nvidia-capture","pagefile"};
    internal static void ReadHead(Crash crash,TextReader reader) {
        string line;
        for (int n = 0; n < 40 && (line = reader.ReadLine()) != null && line.Trim().Length > 0; n++) {
            int colon = line.IndexOf(':');
            if (colon <= 0) continue;
            string key = line.Substring(0,colon).Trim().ToLowerInvariant(), value = line.Substring(colon + 1).Trim();
            if (value.Length > 300) value = value.Substring(0,300);
            if (key == "cause") crash.Cause = value.ToLowerInvariant();
            else if (key == "summary") crash.Summary = value;
            else if (key == "engine") crash.Engine = value;
            else if (key == "hint") {
                string hint = value.ToLowerInvariant();
                if (KnownHints.Contains(hint) && !crash.Hints.Contains(hint)) crash.Hints.Add(hint);
            }
        }
    }
    FrameworkElement HintNote(string hint) {
        var box = new Border { Background = P("AmberSoft"), Padding = new Thickness(16,12,16,12), Margin = new Thickness(0,10,0,0) };
        box.Child = Text(hint == "pagefile" ? CommitAdvice.Hint(locale) : T("crashHint_" + hint),13.5,P("Ink"),500);
        return box;
    }
    void MfgFallBack(Crash crash,string titleHome,bool on,bool forced,JournalSession journal,DateTime started) {
        var gpu = hardware == null ? null : hardware.Preferred;
        if (gpu != null && DlssFgRtx2030.Card(null,gpu.RtxSeries)) return;
        string cause = MfgUnlocker.FallbackCause(true,on,forced,journal.MfgAsked,journal.SceneAt,started + crash.Duration);
        if (cause == null) return;
        try {
            if (!MfgUnlocker.TurnOff(titleHome,crash.Game,crash.EngineCode ?? crash.Code,crash.Status,cause,crash.ReportPath,home,DateTime.UtcNow)) return;
        } catch (Exception e) {
            if (!Diagnostics.Unavailable(e)) throw;
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"MFG Unlocker could not be turned off after the stop: " + e.Message);
            return;
        } finally { SharedWritten(); }
        crash.MfgFallback = cause;
        Persist();
    }
    void RouteFallBack(Crash crash,string titleHome,bool on,bool forced,JournalSession journal,DateTime started) {
        string cause = DlssFgRtx2030.FallbackCause(true,on,forced,journal.RouteTaken,journal.SceneAt,started + crash.Duration);
        if (cause == null) return;
        try {
            if (!DlssFgRtx2030.TurnOff(titleHome,crash.Game,crash.EngineCode ?? crash.Code,crash.Status,cause,crash.ReportPath,home,DateTime.UtcNow)) return;
        } catch (Exception e) {
            if (!Diagnostics.Unavailable(e)) throw;
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"DLSS frame generation on an RTX 20 or 30 could not be turned off after the stop: " + e.Message);
            return;
        } finally { SharedWritten(); }
        crash.RouteFallback = cause;
        Persist();
    }
    FrameworkElement RouteFallbackNote(Crash crash) {
        var box = new Border { Background = P("AmberSoft"), Padding = new Thickness(16,12,16,12), Margin = new Thickness(0,10,0,0) };
        var words = new StackPanel();
        words.Children.Add(Text(M(DlssFgRtx2030.MenuKey),13.5,P("Ink"),600));
        var line = Text(T(RouteFallbackKey(crash.RouteFallback)),13.5,P("Ink"),500); line.Margin = new Thickness(0,4,0,0); words.Children.Add(line);
        Button again = null;
        again = Btn(T("mfgReactivate"),delegate {
            RouteReactivate(crash.Game);
            crash.RouteFallback = null; line.Text = T("dlssFg2030Reactivated"); again.IsEnabled = false;
        },"Button",GlyphOf(0xE72C));
        again.HorizontalAlignment = HorizontalAlignment.Left; again.Margin = new Thickness(0,10,0,0); again.MinHeight = 34;
        words.Children.Add(again);
        box.Child = words;
        return box;
    }
    FrameworkElement MfgFallbackNote(Crash crash) {
        var box = new Border { Background = P("AmberSoft"), Padding = new Thickness(16,12,16,12), Margin = new Thickness(0,10,0,0) };
        var words = new StackPanel();
        var line = Text(T(MfgFallbackKey(crash.MfgFallback)),13.5,P("Ink"),500); words.Children.Add(line);
        Button again = null;
        again = Btn(T("mfgReactivate"),delegate {
            MfgReactivate(crash.Game);
            crash.MfgFallback = null; line.Text = T("mfgReactivated"); again.IsEnabled = false;
        },"Button",GlyphOf(0xE72C));
        again.HorizontalAlignment = HorizontalAlignment.Left; again.Margin = new Thickness(0,10,0,0); again.MinHeight = 34;
        words.Children.Add(again);
        box.Child = words;
        return box;
    }
    string CrashText(Crash crash) {
        var text = new StringBuilder();
        text.Append("Kelvaroq ").Append(Product.Version);
        if (crash.Engine != null) text.Append(" · ").Append(crash.Engine); else text.Append(" · ").Append(T("engineShort",EngineVersion));
        if (crash.Game != null) text.Append(" · ").Append(ConsoleName(crash.Game.console));
        text.Append('\n').Append(T("crashCopyLine",Duration(crash.Duration.TotalSeconds),Lowered(T(crash.ReasonKey,crash.Status))));
        text.Append('\n').Append(T("crashCopyCode",crash.Status));
        if (crash.NoteKey != null) text.Append('\n').Append(T(crash.NoteKey));
        if (crash.Explained != null) text.Append('\n').Append(crash.Explained);
        foreach (string hint in crash.Hints) text.Append('\n').Append("hint: ").Append(hint);
        return text.ToString();
    }
    string Lowered(string s) { return String.IsNullOrEmpty(s) ? s : s.TrimEnd('.'); }
    string Capital(string s) { return String.IsNullOrEmpty(s) ? s : s.Substring(0,1).ToUpper(locale.Culture) + s.Substring(1); }

    string[] LogTail(Crash crash,int lines) {
        if (demo) return crash != null && crash.Unsupported ? Demo.UnsupportedTail : Demo.LogTail;
        string path = Path.Combine(home,"session.log");
        try {
            if (File.Exists(path)) {
                using (var stream = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) {
                    long start = Math.Max(0,stream.Length - 16384);
                    stream.Position = start;
                    var bytes = new byte[stream.Length - start];
                    int read = 0, n;
                    while (read < bytes.Length && (n = stream.Read(bytes,read,bytes.Length - read)) > 0) read += n;
                    var text = Encoding.UTF8.GetString(bytes,0,read).Replace("\r","");
                    var all = text.Split('\n').Where(l => l.Trim().Length > 0).ToArray();
                    if (start > 0 && all.Length > 0) all = all.Skip(1).ToArray();
                    if (all.Length > 0) return all.Skip(Math.Max(0,all.Length - lines)).ToArray();
                }
            }
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (crash != null && !String.IsNullOrWhiteSpace(crash.Detail))
            return crash.Detail.Replace("\r","").Split('\n').Where(l => l.Trim().Length > 0).Reverse().Take(lines).Reverse().ToArray();
        return new string[0];
    }

    static string Quote(string s) { return "\"" + s + "\""; }
    Panel reportResult;
    async void ShowReport(Crash crash,bool problem = false) {
        if (demo) { BuildReport(crash,new Dictionary<string,int> { {"engine",2}, {"benchmark",4}, {"crash",1}, {"shaders",2}, {"launcher",1}, {"monitor",0}, {"system",1} },problem); return; }
        Dictionary<string,int> counts;
        var p = prefs;
        try { counts = await Task.Run(() => Diagnostics.Available(home,p,Product.Base)); }
        catch (Exception e) {
            if (e is OutOfMemoryException) throw;
            counts = Diagnostics.Parts.Names.ToDictionary(n => n,n => n == "system" ? 1 : 0);
        }
        BuildReport(crash,counts,problem);
    }
    static readonly string[] ProblemParts = {"engine","shaders","launcher","system"};
    string PcCheckText() {
        var saved = locale;
        try {
            locale = new Locale("en");
            var text = new StringBuilder();
            foreach (var c in HardwareChecks())
                text.Append(c.State).Append("  ").Append(c.Label).Append(": ").Append(c.Value).Append(String.IsNullOrEmpty(c.Advice) ? "" : "  · " + c.Advice).Append('\n');
            return text.ToString();
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; return null; }
        finally { locale = saved; }
    }
    void BuildReport(Crash crash,Dictionary<string,int> counts,bool problem = false) {
        problem = problem && crash == null;
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { Width = crash != null ? 720 : 640, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,24,0,24) };
        var face = DialogFace(card,new Thickness(28,24,28,22));
        var stack = new StackPanel();
        Action close = delegate { overlay.Children.Remove(shade); };

        var head = new DockPanel();
        bool crashed = crash != null;
        var badge = new Border { Width = 44, Height = 44, Background = crashed ? P("DangerSoft") : P("AccentSoft"), VerticalAlignment = VerticalAlignment.Top,
            Child = Glyph(crashed ? "\uE783" : "\uE9D9",18,crashed ? P("Danger") : P("AccentLine")), Margin = new Thickness(0,0,16,0) };
        ((TextBlock)badge.Child).HorizontalAlignment = HorizontalAlignment.Center;
        DockPanel.SetDock(badge,Dock.Left); head.Children.Add(badge);
        var titles = new StackPanel();
        titles.Children.Add(Heading(crashed ? T(crash.Unsupported ? "unsupportedTitle" : "crashTitle") : T(problem ? "reportIssue" : "reportTitle"),21,P("Ink")));
        string sub = crashed && crash.Unsupported ? T("unsupportedIntro") : crashed ? T("crashSummary",crash.Game == null ? "" : crash.Game.Title,Duration(crash.Duration.TotalSeconds),crash.Status)
            : T(problem ? "problemIntro" : "reportIntro");
        var subtitle = Text(sub,13.5,P("Muted")); subtitle.Margin = new Thickness(0,5,0,0); titles.Children.Add(subtitle);
        head.Children.Add(titles);
        stack.Children.Add(head);
        Button relaunch = null;
        Action toReport = null;
        reportDiagnose = null;
        if (crashed) {
            var cause = new Border { Background = P("DangerSoft"), Padding = new Thickness(16,12,16,12), Margin = new Thickness(0,18,0,0) };
            var words = new StackPanel();
            words.Children.Add(Text(Capital(T(crash.ReasonKey,crash.Status)),14.5,P("Ink"),600));
            if (crash.Summary != null && crash.Unsupported) { var sm = Text(crash.Summary,13.5,P("Ink")); sm.Margin = new Thickness(0,5,0,0); words.Children.Add(sm); }
            else if (crash.Explained != null) { var sm = Text(T("crashReportSummary",crash.Explained),12.5,P("Muted")); sm.Margin = new Thickness(0,5,0,0); words.Children.Add(sm); }
            if (crash.NoteKey != null) { var nt = Text(T(crash.NoteKey),13.5,P("Ink")); nt.Margin = new Thickness(0,5,0,0); words.Children.Add(nt); }
            var rp = Text(crash.ReportPath != null ? "" : T("crashNoReport"),12,P("Faint"));
            if (crash.ReportPath != null) {
                string mark = ((char)1).ToString(), line = T("crashReportAt",mark); int at = line.IndexOf(mark,StringComparison.Ordinal);
                rp.Inlines.Add(new System.Windows.Documents.Run(line.Substring(0,at)));
                rp.Inlines.Add(new System.Windows.Documents.Run(Product.Shown(crash.ReportPath)) { FontFamily = Mono });
                rp.Inlines.Add(new System.Windows.Documents.Run(line.Substring(at + 1)));
            }
            rp.Margin = new Thickness(0,6,0,0); words.Children.Add(rp);
            cause.Child = words; stack.Children.Add(cause);
            foreach (string said in crash.Hints) {
                if (said == "pagefile" && !CommitAdvice.Warns(CommitRow())) continue;
                stack.Children.Add(HintNote(said));
            }
            if (crash.MfgFallback != null && (demo || crash.Game == null || crash.Game.mfgFallback != null)) stack.Children.Add(MfgFallbackNote(crash));
            if (crash.RouteFallback != null && (demo || crash.Game == null || crash.Game.routeFallback != null)) stack.Children.Add(RouteFallbackNote(crash));
            var quick = new WrapPanel { Margin = new Thickness(0,14,0,0) };
            relaunch = Btn(T("relaunch"),delegate { close(); if (crash.Game != null && !demo) Launch(crash.Game); },"Primary",GlyphOf(0xE768));
            var open = Btn(T("openReport"),delegate {
                if (demo || crash.ReportPath == null) return;
                Process.Start(new ProcessStartInfo(crash.ReportPath) { UseShellExecute = true });
            },crash.Unsupported ? "Primary" : "Button",GlyphOf(0xE8A5));
            open.IsEnabled = demo || crash.ReportPath != null;
            var copy = Btn(T("copySummary"),delegate { Clipboard.SetText(CrashText(crash)); Toast(T("summaryCopied"),null,"success"); },"Button",GlyphOf(0xE8C8));
            var folder = Btn(T("logsFolder"),delegate { Reveal(home); },"Button",GlyphOf(0xE838));
            if (crash.Unsupported) relaunch = null;
            var help = DocsButton("troubleshooting",T("docsTroubleshooting"));
            var diagnosis = new StackPanel();
            var check = DiagnoseButton(diagnosis,delegate { if (toReport != null) toReport(); });
            reportDiagnose = check;
            var order = relaunch != null ? new[]{relaunch,check,open,copy,folder,help} : new[]{open,check,copy,folder,help};
            foreach (var b in order) { if (b == null) continue; b.Margin = new Thickness(0,0,10,8); b.MinHeight = 40; quick.Children.Add(b); }
            stack.Children.Add(quick);
            stack.Children.Add(diagnosis);
        }
        if (crashed && (demo || (Product.Enabled("KELVAROQ_SAVE_HISTORY") && Product.Enabled("KELVAROQ_SAVE_SNAPSHOTS")))) {
            if (!crash.Unsupported) { var saves = Text(T("crashSaves"),13,P("Ink")); saves.Margin = new Thickness(0,6,0,0); saves.Opacity = 0.86; stack.Children.Add(saves); }
        }

        if (crashed) {
            var tail = LogTail(crash,8);
            var label = Text(T("crashLog"),12.5,P("Muted"),600); label.Margin = new Thickness(0,18,0,6); stack.Children.Add(label);
            var box = new Border { Background = P("Field"), BorderBrush = P("Edge"), BorderThickness = new Thickness(1),
                Padding = new Thickness(12,10,12,10) };
            var text = new TextBox { Text = tail.Length == 0 ? T("crashNoLog") : String.Join("\n",tail), IsReadOnly = true, BorderThickness = new Thickness(0),
                Background = Brushes.Transparent, Foreground = P("Ink"), FontFamily = Mono, FontSize = 11.5, TextWrapping = TextWrapping.Wrap,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Disabled, MaxHeight = 190 };
            AutomationProperties.SetName(text,T("crashLog"));
            box.Child = text;
            stack.Children.Add(box);
        }

        var pickLabel = Text(T("reportChoose"),14,P("Ink"),600); pickLabel.Margin = new Thickness(0,20,0,2); stack.Children.Add(pickLabel);
        var hint = Text(T("reportPrivacy"),12.5,P("Muted")); hint.Margin = new Thickness(0,0,0,4); stack.Children.Add(hint);
        var parts = new Diagnostics.Parts();
        var list = new StackPanel();
        foreach (var part in Diagnostics.Parts.Names) {
            int count = counts.ContainsKey(part) ? counts[part] : 0;
            if (count == 0) { parts.Included.Remove(part); if (part == "monitor" || part == "benchmark") continue; }
            bool on = count > 0 && (!problem || ProblemParts.Contains(part));
            if (!on) parts.Included.Remove(part);
            string name = part;
            var toggle = Switch(T("part_" + part),on,count > 0,v => { if (v) parts.Included.Add(name); else parts.Included.Remove(name); });
            string detail = count == 0 ? T("partNone") : part == "crash" ? T("partCrash",count) : T("partHint_" + part);
            if (list.Children.Count > 0) list.Children.Add(new Border { Height = 1, Background = P("Edge") });
            var row = new DockPanel { Margin = new Thickness(0,8,0,8) };
            DockPanel.SetDock(toggle,Dock.Right); toggle.VerticalAlignment = VerticalAlignment.Center; row.Children.Add(toggle);
            var words = new StackPanel();
            words.Children.Add(Text(T("part_" + part),13.5,P("Ink"),600));
            var d = Text(detail,12.5,P("Muted")); d.Margin = new Thickness(0,2,0,0); words.Children.Add(d);
            row.Children.Add(words);
            list.Children.Add(row);
        }
        stack.Children.Add(list);
        var footer = new StackPanel();
        var buttons = new WrapPanel { Margin = new Thickness(0,16,0,0) };

        var result = new StackPanel { Margin = new Thickness(0,8,0,0) };
        Button save = null;
        save = Btn(T("saveReport"),delegate {
            if (demo) return;
            string folder = FolderPicker.Show(this,T("saveReport"),Diagnostics.Desktop);
            if (folder == null) return;
            SaveReport(folder,parts,save,result);
        },"Primary","\uE74E");
        var logs = Btn(T("logsFolder"),delegate { Reveal(home); },"Button","\uE838");
        var done = Btn(T("close"),delegate { close(); },"Ghost");
        toReport = delegate {
            pickLabel.BringIntoView();
            save.Focus();
        };
        var guide = crashed ? null : DocsButton("crash-reports");
        foreach (var b in crashed ? new[]{save,done} : new[]{save,logs,guide,done}) { if (b == null) continue; b.Margin = new Thickness(0,0,10,8); b.MinHeight = 40; buttons.Children.Add(b); }
        var never = Text(T("reportNothingSent"),12.5,P("Faint")); never.Margin = new Thickness(0,14,0,0); stack.Children.Add(never);
        footer.Children.Add(result);
        footer.Children.Add(buttons);
        reportResult = result;

        card.Children.Add(face);
        FitDialog(card,face,stack,footer);
        shade.Children.Add(card);
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) close(); };
        shade.KeyDown += (s,e) => { if (e.Key == System.Windows.Input.Key.Escape) { close(); e.Handled = true; } };
        overlay.Children.Add(shade);
        Motion.Enter(card,14);
        if (!quietJournal || !crashed || IsActive) (relaunch ?? save).Focus();
    }
    async void SaveReport(string folder,Diagnostics.Parts parts,Button save,Panel result) {
        save.IsEnabled = false;
        result.Children.Clear();
        result.Children.Add(Text(T("savingReport"),13,P("Muted")));
        string path;
        try {
            var hw = hardware; bool night = dark; var loc = locale; var p = prefs;
            string checks = PcCheckText();
            path = await Task.Run(() => Diagnostics.Export(home,p,folder,loc,night,parts,hw,checks));
        } catch (Exception ex) {
            result.Children.Clear();
            result.Children.Add(Text(locale.Error(ex),13,P("Danger")));
            save.IsEnabled = true;
            return;
        }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Diagnostics report saved with " + String.Join(",",parts.Included.OrderBy(n => n)));
        if (parts.Has("logs/gpu-markers.txt")) Guard(delegate { GpuMarkers.Archive(home,DateTime.UtcNow); });
        save.IsEnabled = true;
        ReportSaved(result,path);
    }
    void ReportSaved(Panel result,string path) {
        result.Children.Clear();
        var box = new Border { Background = P("AccentSoft"), Padding = new Thickness(14,12,14,12) };
        var stack = new StackPanel();
        var line = new StackPanel { Orientation = Orientation.Horizontal };
        line.Children.Add(Glyph("\uE73E",13,P("AccentLine")));
        var saved = Text(T("reportSaved"),13.5,P("Ink"),600); saved.Margin = new Thickness(8,0,0,0); line.Children.Add(saved);
        stack.Children.Add(line);
        var where = Text(Product.Shown(path),12,P("Muted")); where.FontFamily = Mono; where.Margin = new Thickness(21,4,0,0); stack.Children.Add(where);
        var buttons = new WrapPanel { Margin = new Thickness(13,10,0,0) };
        var show = Btn(T("showFile"),delegate {
            if (demo) return;
            Process.Start(new ProcessStartInfo(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows),"explorer.exe"),"/select," + Quote(path)) { UseShellExecute = false });
        },"Button","\uE838");
        var list = new List<Button> { show };
        foreach (var b in list) { b.Margin = new Thickness(0,0,10,0); b.MinHeight = 34; buttons.Children.Add(b); }
        stack.Children.Add(buttons);
        var how = Text(T("reportUnavailable"),12.5,P("Muted")); how.Margin = new Thickness(21,8,0,0); stack.Children.Add(how);
        box.Child = stack;
        result.Children.Add(box);
    }
}
}
