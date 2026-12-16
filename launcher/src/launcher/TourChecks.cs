// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void TourChecks(string root,string home) {
        UiContext();
        bool still = Motion.Still;
        Motion.Still = true;
        var problems = new List<string>();
        Action<bool,string> need = (ok,what) => { if (!ok) problems.Add(what); };
        bool diag = Diagnostics.Enabled;
        var full = new List<string>{"add","play","shaders","details","bench","graphics","controls","report"};
        var empty = new List<string>{"add","shaders","report"};
        if (diag) { full.Add("diagnostics"); empty.Add("diagnostics"); }
        full.Add("news"); empty.Add("news");
        var mini = new List<string>{"bench","graphics","controls"};
        var sizes = new[]{ new Size(1440,900), new Size(1152,720), new Size(960,600), new Size(1024,768), new Size(819,614), new Size(682,512) };
        int placed = 0;
        try {
            foreach (string lang in Locale.Codes)
                foreach (string kind in new[]{"full","empty","mini"})
                    foreach (var size in lang == "en" || lang == "fr" || lang == "de" || lang == "ru" ? sizes : sizes.Take(1).ToArray()) {
                        string where = lang + " " + kind + " " + size.Width + "x" + size.Height;
                        var p = new Preferences { onboarded = true, language = lang };
                        var shell = new Shell(home,p,true);
                        Demo.Fill(p);
                        if (kind == "empty") p.library.Clear();
                        shell.view = size; shell.Draw();
                        if (kind == "mini") { shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "overview"; shell.RenderPage(false); }
                        shell.StartTour(0,kind == "mini");
                        if (shell.tourSteps == null || shell.tour == null) { need(false,where + ": no tour"); continue; }
                        var keys = shell.tourSteps.Select(s => s.Key).ToList();
                        var want = kind == "full" ? full : kind == "empty" ? empty : mini;
                        need(keys.SequenceEqual(want),where + ": steps " + String.Join(",",keys) + ", expected " + String.Join(",",want));
                        for (int i = 0; i < shell.tourSteps.Count; i++) {
                            if (i > 0) shell.TourMove(1);
                            var step = shell.tourSteps[shell.tourAt];
                            string at = where + " " + (shell.tourAt + 1) + " " + step.Key;
                            var target = step.Target();
                            var bounds = shell.TourBounds(step);
                            if (target == null || !bounds.HasValue) { need(false,at + ": its element is not on screen"); continue; }
                            placed++;
                            string title = step.Title();
                            need(Words(target).Any(w => w.StartsWith(title,StringComparison.CurrentCulture)),at + ": the title «" + title + "» is not the element's label («" + String.Join(" | ",Words(target)) + "»)");
                            string body = step.Body();
                            need(!String.IsNullOrWhiteSpace(body) && !body.StartsWith(title,StringComparison.CurrentCultureIgnoreCase),at + ": the text repeats the title");
                            var b = bounds.Value;
                            bool roomy = size.Width >= 960;
                            if (roomy) need(b.Left >= -0.5 && b.Top >= -0.5 && b.Right <= size.Width + 0.5 && b.Bottom <= size.Height + 0.5,
                                at + ": the element out of the window " + b);
                            RingOn(shell,b,size,at,need);
                            var bubble = new Rect(shell.tourBubble.Margin.Left,shell.tourBubble.Margin.Top,shell.tourBubble.ActualWidth,shell.tourBubble.ActualHeight);
                            need(bubble.Width > 0 && bubble.Left >= 0 && bubble.Top >= 0 && bubble.Right <= size.Width + 0.5 && bubble.Bottom <= size.Height + 0.5,at + ": the bubble out of the window " + bubble);
                            var covered = bubble; covered.Intersect(b);
                            double share = covered.IsEmpty ? 0 : covered.Width * covered.Height / (b.Width * b.Height);
                            need(share <= (roomy ? 0.1 : 0.5),at + ": the bubble over the element (" + share.ToString("P0") + ")");
                        }
                        var other = size.Width > 1000 ? new Size(size.Width - 180,size.Height - 60) : new Size(size.Width + 220,size.Height + 80);
                        shell.view = other; shell.root.Measure(other); shell.root.Arrange(new Rect(other)); shell.root.UpdateLayout();
                        var moved = shell.TourBounds(shell.tourSteps[shell.tourAt]);
                        if (!moved.HasValue) need(false,where + ": resized, the last element is gone");
                        else RingOn(shell,moved.Value,other,where + " resized to " + other.Width + "x" + other.Height,need);
                        shell.CloseTour(false);
                    }
            {
                var p = new Preferences { onboarded = true, language = "en" };
                var shell = new Shell(home,p,true);
                Demo.Fill(p);
                shell.view = sizes[0]; shell.Draw();
                shell.StartTour(full.IndexOf("details"));
                Motion.Still = false;
                try { shell.TourMove(1); } finally { Motion.Still = true; }
                var page = shell.stage.Children.Count > 0 ? shell.stage.Children[0] as FrameworkElement : null;
                var slide = page == null ? null : page.RenderTransform as TranslateTransform;
                need(shell.page == "details" && page != null && (slide == null || slide.Y == 0) && page.Opacity == 1,"the game's page opened by the tour slides in (its ring would be measured off its place)");
                shell.CloseTour(false);
            }

            string folder = Path.Combine(root,"tour-title"); Directory.CreateDirectory(folder);
            File.WriteAllText(Path.Combine(folder,"MicrosoftGame.config"),
                "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            File.WriteAllText(Path.Combine(folder,"title.exe"),"a stand-in, not a title");
            var q = new Preferences { onboarded = true, language = "fr" };
            var live = new Shell(home,q,false);
            var g = live.AddGame(Path.Combine(folder,"title.exe"));
            live.view = sizes[0]; live.Draw();
            need(!GameTourDue(q),"the game page's tour due before the launcher's");
            live.Go("details",g);
            need(!live.GameTourWaiting,"the game page's tour waits before the launcher's was shown");
            live.Go("library");
            TourSeen(q,false,true,false);
            need(GameTourDue(q),"an empty library's tour finished: the game page's tour not due");
            live.Go("details",g);
            need(live.GameTourWaiting,"the first game page opened: its tour does not wait for its turn");
            OverlayKey.SaveCycle(live.TitleHome(g),0x72);
            live.StartTour(0,true);
            need(!live.GameTourWaiting,"the game page's tour shown: its wait not over");
            var steps = live.tourSteps == null ? new List<string>() : live.tourSteps.Select(s => s.Key).ToList();
            need(steps.SequenceEqual(new[]{"graphics","controls"}) || steps.SequenceEqual(mini),"the game page's tour: " + String.Join(",",steps));
            var controls = live.tourSteps == null ? null : live.tourSteps.FirstOrDefault(s => s.Key == "controls");
            string said = controls == null ? "" : controls.Body();
            need(said.Contains("(F3)") && !said.Contains("F10") && !said.Contains("F9"),"Controls & keys: the panel key of overlay.toml (F3) not said: " + said);
            live.CloseTour(true);
            need(!GameTourDue(q) && q.tourGame == TourGameVersion,"the game page's tour closed: still due");
            need(live.page == "details" && live.detailsTab == "overview","the game page's tour closed: not back on the game's overview");
            live.Go("library"); live.Go("details",g);
            need(!live.GameTourWaiting,"the game page's tour shown a second time");
            OverlayKey.SaveCycle(live.TitleHome(g),OverlayKey.F9);
            live.tourGame = g;
            need(live.TourPanelKey() == "F9","the panel key by default: " + live.TourPanelKey());
            OverlayKey.SaveCycle(live.TitleHome(g),OverlayKey.Insert);
            need(live.TourPanelKey() == live.T("keyInsert"),"the panel key Insert: " + live.TourPanelKey());
            var r = new Preferences(); TourSeen(r,false,true,true);
            need(r.tour == TourVersion && !GameTourDue(r),"a tour with games finished: the game page's still due");
            var s2 = new Preferences(); TourSeen(s2,false,false,false);
            need(s2.tour == TourVersion && !GameTourDue(s2),"a tour left before its end: the game page's still due");
            var u = new Preferences { onboarded = true, language = "fr" };
            var shown = new Shell(home,u,false);
            shown.AddGame(Path.Combine(folder,"title.exe"));
            shown.view = sizes[0]; shown.Draw();
            shown.detailsTab = "overview"; shown.section = "general";
            shown.StartTour(0);
            need(shown.tourSteps != null && shown.tourSteps[0].Key == "add","the launcher's tour does not start with Add games");
            if (shown.tourSteps != null) { shown.StartTour(shown.tourSteps.FindIndex(x => x.Key == "controls")); shown.CloseTour(true); }
            need(u.tour == TourVersion && u.tourGame == TourGameVersion && shown.page == "library" && shown.detailsTab == "overview" && shown.section == "general",
                "the launcher's tour left: tour " + u.tour + ", game page's " + u.tourGame + ", page " + shown.page + ", view " + shown.detailsTab + ", section " + shown.section);

            foreach (string code in Locale.Codes) {
                var locale = new Locale(code,code);
                foreach (var pair in locale.Strings.Where(x => x.Key.StartsWith("tour",StringComparison.Ordinal)))
                    need(!pair.Value.Contains("F10"),code + ": " + pair.Key + " names F10");
                foreach (var pair in locale.Strings.Where(x => x.Key.StartsWith("tour",StringComparison.Ordinal)))
                    need(!pair.Value.Any(ch => ch < 0x20 && ch != 0x0A),code + ": " + pair.Key + " holds a control character");
                need(locale.T("tour_controls_body","X").Contains("(X)"),code + ": the controls step does not show the panel key");
            }
        } finally { Motion.Still = still; }
        if (problems.Count > 0) throw new InvalidOperationException("tour: " + problems.Count + " problem(s): " + String.Join(" | ",problems.Take(80)));
        Console.WriteLine("tour: the steps of a first session (" + full.Count + " with games, " + empty.Count + " with none, " + mini.Count + " on the game page) in " + Locale.Codes.Length
            + " languages, titled as their elements; " + placed + " rings on their element's bounds at 1440 and 1024 wide at 100, 125 and 150 %, following a resize; no page sliding in;"
            + " the game page's tour once; the panel key read in overlay.toml; no fixed F10");
    }

    static void RingOn(Shell shell,Rect b,Size window,string at,Action<bool,string> need) {
        var ring = new Rect(shell.tourRing.Margin.Left,shell.tourRing.Margin.Top,shell.tourRing.Width,shell.tourRing.Height);
        var want = b; want.Inflate(TourMargin,TourMargin); want.Intersect(new Rect(window));
        if (want.IsEmpty || want.Width <= 0 || want.Height <= 0) { need(shell.tourRing.Visibility != Visibility.Visible,at + ": a ring for an element out of the window"); return; }
        need(shell.tourRing.Visibility == Visibility.Visible && NearRect(ring,want),at + ": the ring " + ring + " is not around the element " + want);
        need(NearRect(shell.tourHole.Rect,want),at + ": the hole " + shell.tourHole.Rect + " is not around the element " + want);
    }
    static List<string> Words(FrameworkElement e) {
        var words = new List<string>();
        string name = AutomationProperties.GetName(e);
        if (!String.IsNullOrEmpty(name)) words.Add(name);
        var content = e is ContentControl ? ((ContentControl)e).Content as string : null;
        if (!String.IsNullOrEmpty(content)) words.Add(content);
        foreach (var text in Below<TextBlock>(e)) if (!String.IsNullOrEmpty(text.Text)) words.Add(text.Text);
        return words;
    }
}
}
