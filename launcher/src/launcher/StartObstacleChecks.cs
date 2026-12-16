// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void StartObstacleChecks() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("startObstacle: " + what); };
        const long G = 1L << 30;
        var en = new Locale("en","en");
        Func<long,string> size = n => (n / (double)G).ToString("0.#",CultureInfo.InvariantCulture) + " GiB";
        string cache = @"D:\Kelvaroq\cache";
        Func<long?,List<HardwareCheck>> pc = bytes => Requirements.Checks(Hardware.Sample(),en,new DateTime(2026,12,10,0,0,0,DateTimeKind.Utc),bytes,cache,size,
            @"C:\Program Files\Kelvaroq\native\kelvaroq-engine.exe");
        Func<string,CheckState,HardwareCheck> row = (id,state) => new HardwareCheck { Key = id, Label = id, Value = id + " value", State = state, Advice = id + " advice" };
        var refused = new HardwareCheck { Key = "preflight", Label = en.T("checkPreflight"), Value = en.T("preflightRefused"), State = CheckState.Fail,
            Advice = "Windows 10 build 19042.746 is below 19042.789, the first update the engine runs on: install the latest Windows updates." };
        var at = new DateTime(2026,12,10,9,0,0,DateTimeKind.Utc);
        Func<DateTime,string> ago = t => "AGO " + t.ToString("o",CultureInfo.InvariantCulture);
        Func<List<HardwareCheck>,StartObstacle.Finding> find = list => StartObstacle.Find(list,cache,"C:",at);
        need(pc(1 * G).Single(c => c.Key == "disk").State == CheckState.Fail && pc(6 * G).Single(c => c.Key == "disk").State == CheckState.Warn
            && pc(400 * G).Single(c => c.Key == "disk").State == CheckState.Ok && pc(null).Single(c => c.Key == "disk").State == CheckState.Unknown,"the sample's disk row");

        foreach (long free in new[]{ 1 * G, 6 * G }) {
            var rows = pc(free); rows.Add(row("commit",CheckState.Warn)); rows.Add(row("systemDisk",CheckState.Warn)); rows.Add(refused);
            var f = find(rows);
            need(f.Check == refused && f.Action == StartObstacle.Act.None && f.Target == null,"refused with " + size(free) + " free: the engine's refusal (" + (f.Check == null ? "none" : f.Check.Key) + ")");
            var said = StartObstacle.Words(f,en,ago);
            need(said.Title == en.T("diagEngineRefused") && said.Measure == null && said.Advice == refused.Advice && said.Action == null,"refused: its title and the engine's sentence");
        }
        var full = find(pc(1 * G));
        need(full.Check != null && full.Check.Key == "disk" && full.Action == StartObstacle.Act.Reveal && full.Target == cache && full.Drive == "D:","the cache's volume full: D: opened");
        var fullSaid = StartObstacle.Words(full,en,ago);
        need(fullSaid.Title == en.T("diagCacheFull") && fullSaid.Measure == en.T("diskValue",size((long)(1 * G)),"D:") && fullSaid.Action == en.T("diagOpenLocation")
            && fullSaid.Advice == en.T("adviceDisk",Requirements.FreeWarnGiB),"the cache's volume full: its words (" + fullSaid.Title + " / " + fullSaid.Measure + ")");
        var both = pc(1 * G); both.Add(new HardwareCheck { Key = "systemDisk", Label = en.T("checkSystemDisk"), Value = en.T("diskValue","12 GiB","C:"), State = CheckState.Warn });
        var first = find(both);
        need(first.Check.Key == "disk" && first.Drive == "D:","the cache's volume refused, the system drive warned: D: first");
        need(StartObstacle.Words(find(pc(6 * G)),en,ago).Title == en.T("diagCacheLow"),"the cache's volume under its margin: almost full");
        var sys = pc(400 * G); sys.Add(new HardwareCheck { Key = "systemDisk", Label = en.T("checkSystemDisk"), Value = en.T("diskValue","12 GiB","C:"), State = CheckState.Warn });
        var system = find(sys);
        need(system.Check.Key == "systemDisk" && system.Action == StartObstacle.Act.Reveal && system.Target == @"C:\" && system.Drive == "C:"
            && StartObstacle.Words(system,en,ago).Title == en.T("diagSystemLow"),"the system drive alone: C:");
        var order = new List<HardwareCheck> { row("commit",CheckState.Warn), row("disk",CheckState.Warn), row("gpu",CheckState.Fail), row("windows",CheckState.Fail) };
        need(find(order).Check.Key == "windows" && find(order).Action == StartObstacle.Act.WindowsUpdate,"a refused row before a warning: Windows too old");
        order.RemoveAt(3);
        need(find(order).Check.Key == "gpu" && find(order).Action == StartObstacle.Act.None,"the card refused: its advice alone");
        order.RemoveAt(2);
        need(find(order).Check.Key == "commit" && find(order).Action == StartObstacle.Act.PerformanceOptions,"the commit limit short before a volume under its margin");
        var imports = row("preflight",CheckState.Warn); imports.Value = en.T("importsMissing",3);
        order.Add(imports);
        var lacking = find(order);
        need(lacking.Check == imports && lacking.Action == StartObstacle.Act.WindowsUpdate,"functions this Windows lacks: Windows Update");
        var lackingSaid = StartObstacle.Words(lacking,en,ago);
        need(lackingSaid.Title == imports.Value && lackingSaid.Measure == null,"functions this Windows lacks: said once, as the title");
        need(find(new List<HardwareCheck> { row("commit",CheckState.Warn), row("future",CheckState.Fail) }).Check.Key == "future","a refused row of another kind before any warning");
        var advice = pc(400 * G);
        foreach (string key in new[]{ "hags", "windows11", "driverShaderCache", "driver", "ram", "cpu", "vram", "rebar", "dxr", "windows", "gpu" }) advice.Add(row(key,CheckState.Warn));
        var none = find(advice);
        need(none.Check == null && none.Action == StartObstacle.Act.Report && none.Unmeasured.Count == 0,"warnings of speed and picture: no obstacle");
        var noneSaid = StartObstacle.Words(none,en,ago);
        need(noneSaid.Title == en.T("diagNone") && noneSaid.Measure == null && noneSaid.Advice == null && noneSaid.Action == en.T("diagReport") && noneSaid.Unmeasured == null,"no obstacle: the report offered");
        var unread = pc(null);
        unread.Add(new HardwareCheck { Key = "commit", Label = en.T("checkCommit"), Value = en.T("unknown"), State = CheckState.Unknown });
        unread.Add(new HardwareCheck { Key = "systemDisk", Label = en.T("checkSystemDisk"), Value = en.T("unknown"), State = CheckState.Unknown });
        unread.Add(row("driver",CheckState.Unknown));
        var blind = find(unread);
        need(blind.Check == null && blind.Action == StartObstacle.Act.Report && String.Join(",",blind.Unmeasured.Select(u => u.Key)) == "disk,commit,systemDisk","unread rows: not measured, not a cause");
        var blindSaid = StartObstacle.Words(blind,en,ago);
        need(blindSaid.Unmeasured == en.T("diagUnmeasured",en.T("checkDisk") + ", " + en.T("checkCommit") + ", " + en.T("checkSystemDisk")) && !blindSaid.Unmeasured.Any(ch => Char.IsDigit(ch)),
            "unread rows: their names, no figure (" + blindSaid.Unmeasured + ")");
        unread.Add(row("commit",CheckState.Warn));
        var partly = find(unread);
        need(partly.Check != null && partly.Check.Key == "commit" && partly.Unmeasured.Any(u => u.Key == "disk"),"an obstacle found beside an unread volume: both said");
        need(StartObstacle.Words(full,en,ago).Engine == en.T("diagEngineAt",ago(at)),"the engine's last check dated");
        var never = StartObstacle.Find(pc(1 * G),cache,"C:",null);
        need(never.EngineAt == null && StartObstacle.Words(never,en,ago).Engine == en.T("diagEngineNever"),"no check by the engine yet: said so");
        string spoken = StartObstacle.Spoken(fullSaid);
        need(spoken.StartsWith(fullSaid.Title + ". " + fullSaid.Measure + ". ",StringComparison.Ordinal) && spoken.Contains(fullSaid.Action) && spoken.Contains(fullSaid.Engine)
            && !spoken.Contains(".."),"spoken whole (" + spoken + ")");
        string[] keys = { "diagCheck", "diagEngineRefused", "diagWindowsOld", "diagGpuMissing", "diagCacheFull", "diagCacheLow", "diagSystemLow", "diagCommitShort",
            "diagNone", "diagOpenLocation", "diagWindowsUpdate", "diagPerformanceOptions", "diagReport", "diagEngineAt", "diagEngineNever", "diagUnmeasured" };
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            foreach (string key in keys) {
                string said = l.T(key,"X");
                need(said.Trim().Length > 0 && !said.EndsWith(".",StringComparison.Ordinal) && !said.Contains("!"),code + ": " + key + " (" + said + ")");
                if (code != "en" && key != "diagWindowsUpdate") need(l.T(key,"X") != en.T(key,"X"),code + ": " + key + " in its own words");
            }
            need(l.T("diagEngineAt","X").Contains("X") && l.T("diagUnmeasured","X").Contains("X"),code + ": the date and the rows in their sentence");
        }
        Console.WriteLine("startObstacle: the engine's refusal before a low disk, the cache's own volume (D:) before the system's, refused before warned, speed advice never a cause, unread rows not measured, the engine's last check dated");
    }

    internal static void StartObstacleWindowChecks(string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("startObstacle (window): " + what); };
        UiContext();
        bool still = Motion.Still; Motion.Still = true;
        Action<Button> press = b => b.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        var opened = new List<string>(); var probe = OpenProbe;
        var previousCommit = CommitRowProbe;
        OpenProbe = url => opened.Add(url);
        Func<DependencyObject,List<string>> words = node => LogicalTexts(node).Where(t => t != null && t.Any(ch => Char.IsLetterOrDigit(ch))).ToList();
        string caps = Path.Combine(Path.GetDirectoryName(GraphicsSettings.PathIn(home)),"capabilities.json");
        var checkedAt = DateTime.UtcNow.AddHours(-2);
        try {
            foreach (string code in Locale.Codes) {
                var shell = ShellIn(home,new Preferences { onboarded = true, language = code });
                File.WriteAllText(caps,"{\"format\":\"kelvaroq-capabilities\",\"os\":{\"build\":26100,\"windows11\":true,\"supported\":true}}");
                File.SetLastWriteTimeUtc(caps,checkedAt);
                string cache = shell.prefs.ActiveCache, drive = StaleSpace.Root(cache);
                Func<long?,List<HardwareCheck>> pc = bytes => Requirements.Checks(Hardware.Sample(),shell.locale,DateTime.UtcNow,bytes,cache,shell.Size,"kelvaroq-engine.exe");
                var rows = pc(1L << 30);
                StartChecksProbe = () => rows;
                var crash = new Crash { Code = 1, EngineCode = 1, Duration = TimeSpan.FromSeconds(4), Detail = "" };
                var strip = shell.CrashStrip(crash);
                var check = Logical(strip).OfType<Button>().FirstOrDefault(b => NameOf(b) == shell.T("diagCheck"));
                need(check != null,code + ": the strip's Check this PC");
                press(check);
                Func<Border> box = () => Logical(strip).OfType<Border>().FirstOrDefault(b => b.Tag is StartObstacle.Finding);
                var shown = box();
                need(shown != null && shown.Focusable,code + ": the finding shown, able to take the focus");
                var found = (StartObstacle.Finding)shown.Tag;
                var texts = words(shown);
                string measure = shell.T("diskValue",shell.Size(1L << 30),drive), engine = shell.T("diagEngineAt",shell.Ago(checkedAt));
                need(found.Check != null && found.Check.Key == "disk" && found.Target == cache && found.Drive == drive,code + ": the cache's own volume (" + found.Drive + ")");
                need(texts.Count > 2 && texts[0] == shell.T("diagCacheFull") && texts.Contains(measure) && texts.Any(t => t.Contains(engine)),
                    code + ": title, measure, the engine's last check (" + String.Join(" | ",texts) + ")");
                var reveal = Logical(shown).OfType<Button>().SingleOrDefault();
                need(reveal != null && NameOf(reveal) == shell.T("diagOpenLocation") + ", " + drive,code + ": Open its location, on " + drive);
                string name = NameOf(shown);
                need(name.StartsWith(shell.T("diagCacheFull") + ". " + measure,StringComparison.Ordinal) && name.Contains(shell.T("diagOpenLocation")) && name.Contains(engine),
                    code + ": named whole (" + name + ")");
                rows = pc(6L << 30);
                rows.Add(new HardwareCheck { Key = "preflight", Label = shell.T("checkPreflight"), Value = shell.T("preflightRefused"), State = CheckState.Fail,
                    Advice = "This graphics card lacks mesh shaders." });
                press(check);
                shown = box();
                need(Logical(strip).OfType<Border>().Count(b => b.Tag is StartObstacle.Finding) == 1 && ((StartObstacle.Finding)shown.Tag).Check.Key == "preflight",code + ": the refusal in its place");
                texts = words(shown);
                need(texts[0] == shell.T("diagEngineRefused") && texts.Contains("This graphics card lacks mesh shaders.") && !texts.Contains(shell.T("preflightRefused"))
                    && !Logical(shown).OfType<Button>().Any(),code + ": the refusal and the engine's sentence, said once (" + String.Join(" | ",texts) + ")");
                rows = pc(400L << 30);
                int reported = 0;
                var host = new StackPanel();
                var alone = shell.DiagnoseButton(host,delegate { reported++; });
                press(alone);
                var plain = host.Children.OfType<Border>().Single();
                texts = words(plain);
                var report = Logical(plain).OfType<Button>().SingleOrDefault();
                need(((StartObstacle.Finding)plain.Tag).Check == null && texts[0] == shell.T("diagNone") && report != null && NameOf(report) == shell.T("diagReport"),code + ": no obstacle, the report offered");
                press(report);
                need(reported == 1,code + ": Report the stop hands over to the report");
                need(NameOf(plain).StartsWith(shell.T("diagNone") + ". " + shell.T("diagReport"),StringComparison.Ordinal),code + ": no obstacle, named whole (" + NameOf(plain) + ")");
                rows = pc(null);
                rows.Add(new HardwareCheck { Key = "commit", Label = shell.T("checkCommit"), Value = shell.T("unknown"), State = CheckState.Unknown });
                press(alone);
                texts = words(host.Children.OfType<Border>().Single());
                string unmeasured = shell.T("diagUnmeasured",shell.T("checkDisk") + ", " + shell.T("checkCommit"));
                need(texts.Any(t => t.Contains(unmeasured)) && !texts.Any(t => t.Contains(shell.Size(0))),code + ": not measured, by name (" + String.Join(" | ",texts) + ")");
                rows = pc(400L << 30);
                rows.Add(new HardwareCheck { Key = "preflight", Label = shell.T("checkPreflight"), Value = shell.T("importsMissing",3), State = CheckState.Warn });
                press(alone);
                opened.Clear();
                press(Logical(host).OfType<Button>().Single(b => NameOf(b) == shell.T("diagWindowsUpdate")));
                need(opened.Count == 1 && opened[0] == "ms-settings:windowsupdate",code + ": Windows Update (" + String.Join(",",opened) + ")");
                rows = pc(400L << 30);
                rows.Add(new HardwareCheck { Key = "commit", Label = shell.T("checkCommit"), Value = shell.T("commitRoomShort"), State = CheckState.Warn,
                    Advice = shell.T("crashHint_pagefile") });
                press(alone);
                need(words(host).FirstOrDefault() == shell.T("diagCommitShort"),code + ": the commit limit short, its title");
                opened.Clear();
                press(Logical(host).OfType<Button>().Single(b => NameOf(b) == shell.T("diagPerformanceOptions")));
                need(opened.Count == 1 && opened[0].EndsWith(@"\SystemPropertiesPerformance.exe",StringComparison.OrdinalIgnoreCase),code + ": Performance Options (" + String.Join(",",opened) + ")");
                StartChecksProbe = null;
                press(alone);
                need(host.Children.OfType<Border>().Count(b => b.Tag is StartObstacle.Finding) == 1,code + ": this PC's own rows read");
                var p = new Preferences { onboarded = true, language = code };
                var captures = new Shell(home,p,true);
                Demo.Fill(p);
                captures.current = p.library[0];
                crash.Hints.Add("pagefile");
                CommitRowProbe = () => CommitAdvice.Check(16L << 30,20L << 30,0,new[]{@"?:\pagefile.sys"},captures.locale);
                captures.ShowReport(crash);
                need(!words(captures.overlay).Contains(CommitAdvice.Hint(captures.locale)),code + ": managed page file after a stop");
                CommitRowProbe = previousCommit;
                need(captures.reportDiagnose != null && NameOf(captures.reportDiagnose) == captures.T("diagCheck"),code + ": the report's Check this PC");
                var quick = captures.reportDiagnose.Parent as WrapPanel;
                need(quick != null && quick.Children.IndexOf(captures.reportDiagnose) == 1,code + ": beside the report's main action");
                press(captures.reportDiagnose);
                var inReport = Logical(captures.overlay).OfType<Border>().FirstOrDefault(b => b.Tag is StartObstacle.Finding);
                need(inReport != null && ((StartObstacle.Finding)inReport.Tag).Drive == "D:" && words(inReport).FirstOrDefault() == captures.T("diagCacheFull"),
                    code + ": in the report, the cache's volume D:");
                captures.overlay.Children.Clear();
            }
        } finally {
            CommitRowProbe = previousCommit;
            StartChecksProbe = null; OpenProbe = probe; Motion.Still = still;
            try { File.Delete(caps); } catch (IOException) {} catch (UnauthorizedAccessException) {}
        }
        Console.WriteLine("startObstacle (window): the strip's and the report's Check this PC in " + Locale.Codes.Length + " languages: the cache's volume, the engine's refusal in its place, nothing known and the report, Windows' pages, each named whole");
    }
}
}
