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
    internal static void ConsoleMomentsChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("consoleMoments: " + what); };
        UiContext();
        var en = new Locale("en","en");
        need(NextConsoleOf(null,"series-s","series-x") == "series-s" && NextConsoleOf("series-x","series-s","series-x") == "series-x"
            && NextConsoleOf(null,null,"series-s") == "series-s","the next start: the request, else the game's, else the launcher's");
        need(ConsoleWords(en,null,"series-s") == "Series S" && ConsoleWords(en,"series-s","series-s") == "Series S"
            && ConsoleWords(en,"series-s","series-x") == "Series S  ·  " + en.T("consoleNextLaunch","Series X"),"the words: one console, or both");
        string title = Path.Combine(root,"title-console"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),"<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        var started = new List<GameEntry>();
        WarmProbe = x => started.Add(x); BackgroundProbe = x => started.Add(x);
        try {
            var shell = ShellIn(home,new Preferences { onboarded = true, language = "en", console = "series-x" });
            var g = shell.AddGame(Path.Combine(title,"title.exe"));
            g.console = "series-s"; g.shaders = "ready"; g.pipelines = 4000; g.prepared = 4000;
            string titleHome = shell.TitleHome(g);
            Func<FrameworkElement,List<string>> texts = root2 => {
                var found = new List<string>(); var todo = new Stack<object>(); todo.Push(root2);
                while (todo.Count > 0) {
                    object o = todo.Pop();
                    var t = o as TextBlock; if (t != null && !String.IsNullOrEmpty(t.Text)) found.Add(t.Text);
                    var d = o as DependencyObject;
                    if (d != null) foreach (object c in LogicalTreeHelper.GetChildren(d)) todo.Push(c);
                }
                return found;
            };
            Func<List<string>> play = () => texts(shell.PlayButton(g,true));
            Func<List<string>> figure = () => texts(shell.Stats(g));
            string s = shell.T("seriesS"), x = shell.T("seriesX"), nextX = shell.T("consoleNextLaunch",x), nextS = shell.T("consoleNextLaunch",s);
            shell.playing = true; shell.playGame = g; shell.sessionConsole = "series-s";
            need(play().Any(t => t.StartsWith(s,StringComparison.Ordinal)) && !play().Any(t => t.Contains(nextX)),"started in S: Play says S alone (" + String.Join(" | ",play()) + ")");
            need(figure().Contains(s) && !figure().Any(t => t.Contains(nextX)),"started in S: the figure says S");
            var asked = GraphicsSettings.Load(titleHome); asked.ConsoleRequest = "series-x"; asked.Save(titleHome,"engine");
            need(play().Any(t => t.StartsWith(s,StringComparison.Ordinal) && t.Contains(nextX)),"X asked: Play names the session's S and the next launch's X (" + String.Join(" | ",play()) + ")");
            need(figure().Contains(s) && figure().Contains(nextX),"X asked: the figure says S, the next launch's X under it");
            shell.playing = false; shell.playGame = null; shell.sessionConsole = null;
            need(figure().Contains(x) && !figure().Contains(s) && !figure().Any(t => t.Contains(nextX)) && shell.NextConsoleOf(g) == "series-x","ended: the next start's X alone");
            need(g.console == "series-s" && g.shaders == "ready" && g.prepared == 4000 && started.Count == 0 && shell.warmGame == null
                && GraphicsSettings.Load(titleHome).ConsoleRequest == "series-x","looking: no request taken, no preparation, the shaders as they were");
            need(GraphicsSettings.Load(titleHome).TakeConsoleRequest(g,titleHome) && g.console == "series-x","started again: the request taken at the start");
            shell.playing = true; shell.playGame = g; shell.sessionConsole = "series-x";
            need(play().Any(t => t.StartsWith(x,StringComparison.Ordinal)) && !play().Any(t => t.Contains(nextS) || t.Contains(nextX)) && figure().Contains(x),"started again in X: X alone");
            shell.playing = false; shell.playGame = null; shell.sessionConsole = null;
            asked = GraphicsSettings.Load(titleHome); asked.ConsoleRequest = "series-x"; asked.Save(titleHome,"engine");
            shell.ChooseConsole(g,"series-s");
            need(g.console == "series-s" && GraphicsSettings.Load(titleHome).ConsoleRequest == null && shell.NextConsoleOf(g) == "series-s","the page's choice: the other request dropped");
            foreach (string code in Locale.Codes) {
                var l = new Locale(code,code);
                need(l.T("consoleNextLaunch","Series X").Contains("Series X") && l.T("consoleThisSession","Series S").Contains("Series S") && l.T("consoleNewGames").Length > 0,"the words in " + code);
            }
        } finally { WarmProbe = null; BackgroundProbe = null; }
        Console.WriteLine("consoleMoments: started in S, X asked during the game (both named), ended (X), started again (X alone); looking takes no request and prepares nothing");
    }
}
}
