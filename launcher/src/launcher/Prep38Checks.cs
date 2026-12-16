// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows.Controls;
using System.Windows.Automation;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Prep38Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("prep38: " + what); };
        string home = Path.Combine(root,"prep38"); Directory.CreateDirectory(home);
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,true);
        Demo.Fill(p);
        shell.page = "warmup"; shell.RenderPage(false);
        var texts = LogicalTexts(shell.stage).ToList();
        need(texts.Contains(shell.T("warmMode")),"the intensity on the Warm-up page");
        var link = LogicalAll<Button>(shell.stage).FirstOrDefault(b => LogicalTexts(b).Contains(shell.T("warmModeLink")));
        need(link != null,"the link to the Preparation's settings");
        link.RaiseEvent(new System.Windows.RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        need(shell.page == "settings" && shell.section == "storage","the link opens Settings, its group");
        var settings = LogicalTexts(shell.stage).ToList();
        int group = settings.IndexOf(shell.T("warmup")), threads = settings.IndexOf(shell.T("warmMode")), caches = settings.IndexOf(shell.T("shadersCache"));
        need(group >= 0 && threads > group && caches > threads,"the group Preparation holds the intensity, above the caches (" + group + "," + threads + "," + caches + ")");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            need(l.T("warmModeLink") != "warmModeLink" && (code == "en" || l.T("warmModeLink") != new Locale("en").T("warmModeLink")),code + ": the link's words");
        }
        Console.WriteLine("prep38: the Preparation's intensity on its page with a link, its own group in Settings above the caches, 7 languages");
    }
}
}
