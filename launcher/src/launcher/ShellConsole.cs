// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal sealed partial class Shell {
    string sessionConsole;
    internal static string NextConsoleOf(string request,string game,string launcher) { return request ?? game ?? launcher; }
    string NextConsole(GraphicsSettings g) { return NextConsoleOf(g.ConsoleRequest,current != null ? current.console : null,prefs.console); }
    string NextConsoleOf(GameEntry g) {
        string request = null;
        try { request = GraphicsFor(g).ConsoleRequest; } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        return NextConsoleOf(request,g.console,prefs.console);
    }
    string SessionConsoleOf(GameEntry g) { return playing && playGame == g ? sessionConsole : null; }
    internal static bool ConsolesDiffer(string session,string next) { return session != null && (session == "series-s") != (next == "series-s"); }
    internal static string ConsoleWords(Locale l,string session,string next) {
        Func<string,string> name = c => l.T(c == "series-s" ? "seriesS" : "seriesX");
        if (session == null) return name(next);
        return ConsolesDiffer(session,next) ? name(session) + "  ·  " + l.T("consoleNextLaunch",name(next)) : name(session);
    }
    void ChooseConsole(GameEntry g,string console) {
        if (g.console != console) { g.shaders = "never"; g.prepared = 0; }
        g.console = console;
        var settings = GraphicsFor(g);
        if (settings.ConsoleRequest != null && settings.ConsoleRequest != console && !settings.ReadOnly) {
            settings.ConsoleRequest = null;
            SaveFor(g,settings);
        }
        Persist(); UpdateStatus();
    }
}
}
