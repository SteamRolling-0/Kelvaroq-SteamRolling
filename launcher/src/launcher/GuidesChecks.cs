// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class GuidesChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("guides: " + what); }
    static readonly string[] Expected = {"overview","script-hooks","benchmark","troubleshooting","crash-reports","f10-menu","f10-picture","f10-upscaling",
        "f10-raytracing","f10-quality","f10-panel","f10-controls","f10-sound","recommendations","nvidia-profile"};
    internal static bool LocalFile(string target) {
        return !String.IsNullOrEmpty(target) && target.IndexOf("://",StringComparison.Ordinal) < 0 && target.IndexOf("kelvaroq.eu",StringComparison.OrdinalIgnoreCase) < 0
            && target.EndsWith(".md",StringComparison.Ordinal);
    }
    internal static void Run(string home) {
        var topics = Guides.Topics.ToList();
        Need(topics.Count == topics.Distinct().Count() && topics.OrderBy(t => t,StringComparer.Ordinal).SequenceEqual(Expected.OrderBy(t => t,StringComparer.Ordinal)),
            "the topics, each once (" + String.Join(",",topics) + ")");
        foreach (string topic in topics)
            foreach (string code in Locale.Codes) {
                string name = Guides.Name(topic,code), expected = Path.Combine("docs",topic + (code == "fr" ? ".fr.md" : ".md"));
                Need(name == expected && LocalFile(name),topic + " in " + code + ": " + name + ", not " + expected);
            }
        foreach (string topic in new[]{ "no-such-page", "mods", "release-notes", "" }) {
            bool refused = false;
            try { Guides.Name(topic,"en"); } catch (ArgumentException) { refused = true; }
            Need(refused,"a topic not in the table refused: " + topic);
        }
        Need(Guides.MenuPages.Length == GameMenu.Tabs.Length && Guides.MenuPages.All(topics.Contains),"a guide for each of the in-game menu's categories");
        Need(Guides.MenuPages[6] == "f10-menu" && Guides.MenuPages[8] == "f10-menu" && Guides.MenuPages.Take(6).Concat(new[]{ Guides.MenuPages[7] }).Distinct().Count() == 7,
            "Language and About on the menu's guide, the others their own");

        string docs = Shell.GuideFolder();
        Need(docs != null,"the docs folder beside the program or in the tree");
        int links = 0;
        foreach (string topic in topics)
            foreach (string suffix in new[]{ ".md", ".fr.md" }) {
                string path = Path.Combine(docs,topic + suffix);
                Need(File.Exists(path),topic + suffix + " in the package");
                string page = File.ReadAllText(path);
                Need(page.StartsWith("# ",StringComparison.Ordinal) && page.Length > 200,topic + suffix + " starts with its title");
                Need(page.IndexOf("://",StringComparison.Ordinal) < 0 && page.IndexOf("kelvaroq.eu",StringComparison.OrdinalIgnoreCase) < 0 && page.IndexOf("](/",StringComparison.Ordinal) < 0,
                    topic + suffix + ": no web address");
                Need(page.IndexOf("---",0,Math.Min(page.Length,8),StringComparison.Ordinal) < 0 && !Regex.IsMatch(page,@"^import |<[A-Z][A-Za-z]+[ />]",RegexOptions.Multiline),
                    topic + suffix + ": plain Markdown");
                foreach (Match m in Regex.Matches(page,@"\]\(([^)#\s]+)(#[^)\s]*)?\)")) {
                    string target = m.Groups[1].Value;
                    Need(target.EndsWith(".md",StringComparison.Ordinal) && File.Exists(Path.GetFullPath(Path.Combine(docs,target))),topic + suffix + ": the link " + target);
                    Need(suffix == ".md" ? !target.EndsWith(".fr.md",StringComparison.Ordinal) : target.EndsWith(".fr.md",StringComparison.Ordinal) || target.StartsWith("../",StringComparison.Ordinal),
                        topic + suffix + ": the link " + target + " in the same language");
                    links++;
                }
            }
        Need(File.Exists(Path.Combine(Path.GetDirectoryName(docs),Guides.ReleaseNotes)),"RELEASE_NOTES.md beside docs");

        string package = Path.Combine(home,"guides-package"), inside = Path.Combine(package,"docs");
        Directory.CreateDirectory(inside);
        Need(Guides.Find(package,"troubleshooting","en") == null && Guides.Notes(package) == null,"none in an empty package");
        File.WriteAllText(Path.Combine(inside,"troubleshooting.md"),"# Troubleshooting\n");
        Need(Guides.Find(package,"troubleshooting","fr") == Path.Combine(inside,"troubleshooting.md"),"English when the French is missing");
        File.WriteAllText(Path.Combine(inside,"troubleshooting.fr.md"),"# Dépannage\n");
        Need(Guides.Find(package,"troubleshooting","fr") == Path.Combine(inside,"troubleshooting.fr.md") && Guides.Find(package,"troubleshooting","de") == Path.Combine(inside,"troubleshooting.md"),
            "French in French, English otherwise");
        File.WriteAllText(Path.Combine(package,Guides.ReleaseNotes),"# Release notes\n");
        Need(Guides.Notes(package) == Path.Combine(package,Guides.ReleaseNotes),"the release notes of the package");
        Need(Guides.Find(@"docs","troubleshooting","en") == null && Guides.Notes("") == null && Guides.Notes(null) == null,"no guide outside a full path");

        var en = new Locale("en","en");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            foreach (string key in new[]{ "docsGuide", "docsTroubleshooting" }) {
                string said;
                Need(l.Strings.TryGetValue(key,out said) && said.Trim().Length > 0 && said.Length <= 32,code + ": " + key);
            }
            if (code != "en") Need(l.T("docsTroubleshooting") != en.T("docsTroubleshooting"),code + ": troubleshooting in its own words");
        }
        int places = Shell.GuidesWindowChecks(home);
        Console.WriteLine("guides: " + topics.Count + " topics, each docs\\<topic>.md in English and docs\\<topic>.fr.md in French in the package, plain Markdown, no web address, "
            + links + " links between guides all found; French for fr, English otherwise; " + places + " guide buttons pressed in the window, each opening a file of the package, never an address");
    }
}

internal sealed partial class Shell {
    internal static int GuidesWindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("guides (window): " + what); };
        Action<Button> press = b => b.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        var opened = new List<string>();
        int places = 0;
        var probe = OpenProbe;
        OpenProbe = target => opened.Add(target);
        try {
            foreach (string code in new[]{ "en", "fr", "ru" }) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                need(shell.locale.Code == code,code + ": the window in " + shell.locale.Code);
                shell.hardware = Hardware.Sample();
                var game = p.library[0];
                shell.current = game;
                string guideName = shell.T("docsGuide");
                Func<DependencyObject,string,List<Button>> named = (node,name) => Logical(node).OfType<Button>().Where(b => NameOf(b) == name).ToList();
                Action<Button,string,string> opens = (button,file,what) => {
                    need(button.ToolTip as string == Path.GetFileName(file) && (AutomationProperties.GetHelpText(button) ?? "").IndexOf("://",StringComparison.Ordinal) < 0,
                        code + ": " + what + " names " + Path.GetFileName(file) + " (" + button.ToolTip + ")");
                    opened.Clear();
                    press(button);
                    need(opened.Count == 1 && opened[0] == file && GuidesChecks.LocalFile(opened[0]),code + ": " + what + " opens " + file + " (" + String.Join(",",opened) + ")");
                    places++;
                };
                Action<DependencyObject,string,string,string> place = (node,name,topic,what) => {
                    var found = named(node,name);
                    need(found.Count == 1,code + ": " + what + ": one guide button (" + found.Count + ")");
                    opens(found[0],Guides.Name(topic,code),what);
                };
                Func<string,StackPanel> built = name => {
                    shell.lastPageFailure = null;
                    var panel = new StackPanel();
                    shell.BuildSection(name,panel);
                    need(shell.lastPageFailure == null && panel.Children.Count > 0,code + ": " + name + " built" + (shell.lastPageFailure == null ? "" : ": " + shell.lastPageFailure.Message));
                    return panel;
                };
                var bar = shell.ModsScopeBar();
                var guides = named(bar,shell.T("modsGuide"));
                need(guides.Count == 1 && Logical(bar).OfType<Button>().Count() == 1,code + ": the mods guide, one button (" + guides.Count + ")");
                opens(guides[0],@"docs\mods.md","the mods guide");
                opens(shell.NotesButton(shell.T("whatsNew"),"Button"),Guides.ReleaseNotes,"What's new");
                var hooks = new StackPanel();
                shell.HooksCard(hooks,new List<string>(),new Dictionary<string,LoadNote>());
                place(hooks,guideName,"script-hooks","the script hooks' card");
                place(built("diagnostics"),guideName,"crash-reports","Diagnostics");
                var nv = new StackPanel();
                shell.NvCard(nv);
                place(nv,guideName,"nvidia-profile","the NVIDIA profile's card");
                var settings = GraphicsSettings.Defaults();
                shell.demoGraphics = settings;
                shell.page = "details"; shell.detailsTab = "settings";
                for (int n = 0; n < GameMenu.Tabs.Length; n++) {
                    shell.gamePage = n; shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + " " + n + ": the game's settings built" + (shell.lastPageFailure == null ? "" : ": " + shell.lastPageFailure.Message));
                    var columns = shell.sectionHost == null ? null : shell.sectionHost.Child as Panel;
                    var grid = columns == null ? null : columns as Grid ?? columns.Children.OfType<Grid>().FirstOrDefault();
                    need(grid != null && grid.Children.Count == 2,code + " " + n + ": the categories beside the page");
                    place(grid.Children[1],guideName,Guides.MenuPages[n],"the category " + GameMenu.Tabs[n]);
                }
                Func<Action,DependencyObject> dialog = show => {
                    int under = shell.overlay.Children.Count;
                    show();
                    need(shell.overlay.Children.Count == under + 1,code + ": a dialog shown");
                    var shown = shell.overlay.Children[under];
                    shell.overlay.Children.Remove(shown);
                    return shown;
                };
                var stop = dialog(delegate {
                    shell.ShowReport(new Crash { Game = game, Code = 1, EngineCode = 4, Cause = "device-removed",
                        Summary = "device removed: the graphics card stopped answering (DXGI_ERROR_DEVICE_HUNG)", Engine = "kelvaroq 0.1.0 f962b38e",
                        ReportPath = @"%APPDATA%\Kelvaroq\crash-20261128-101500.txt", Duration = TimeSpan.FromMinutes(42), Detail = Demo.LogTail.Last() });
                });
                place(stop,shell.T("docsTroubleshooting"),"troubleshooting","the stop's report");
                need(named(stop,guideName).Count == 0,code + ": the stop's report, troubleshooting only");
                place(dialog(delegate { shell.ShowReport(null,true); }),guideName,"crash-reports","Report an issue");
                place(dialog(delegate { shell.ShowBenchStart(game); }),guideName,"benchmark","the benchmark's start");
                var tuned = shell.Tuned;
                need(tuned != null,code + ": the sample PC's recommendation");
                Optimizer.Apply(Optimizer.Diff(tuned,settings,game,p,shell.WideDisplay),tuned,settings,game,p,shell.WideDisplay);
                settings.DlssMode = tuned.DlssMode == "dlaa" ? "quality" : "dlaa";
                settings.FrameGeneration = (tuned.FrameGeneration ?? "off") == "off" ? "2x" : "off";
                settings.TitleFrameRate = tuned.FrameRate == "40" ? "60" : "40";
                need(Optimizer.Diff(tuned,settings,game,p,shell.WideDisplay).Count > 0,code + ": settings off the recommendation");
                place(dialog(delegate { shell.ShowOptimize(tuned); }),guideName,"recommendations","Optimize");
            }
        } finally { OpenProbe = probe; }
        return places;
    }
}
}
