// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows.Controls;
using System.Windows.Automation;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Tray38Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("tray38: " + what); };
        string home = Path.Combine(root,"tray38"); Directory.CreateDirectory(home);
        need(TrayGlyph == "" && TrayGlyph != "","an arrow down");
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,true);
        Demo.Fill(p);
        shell.WarmWideDemo();
        shell.page = "warmup"; shell.RenderPage(false);
        var away = LogicalAll<Button>(shell.stage).FirstOrDefault(b => AutomationProperties.GetName(b) == shell.T("warmToTray"));
        need(away != null,"the button");
        var row = away.Content as StackPanel;
        bool labelled = row != null && row.Children.OfType<TextBlock>().Any(t => t.Text == shell.T("warmTrayAction"));
        need(labelled == TrayLabel,"visible tray action");
        need((away.ToolTip as string) == shell.T("warmToTrayTip") && AutomationProperties.GetHelpText(away) == shell.T("warmToTrayTip"),"its tip: " + away.ToolTip);
        string tip = shell.T("warmToTrayTip");
        need(tip.Contains("notification area") && tip.Contains("clock"),"the tip says where it goes");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            need(l.T("warmTrayAction") != "warmTrayAction" && l.T("warmTrayAction").Length > 0,code + ": tray label");
            need(l.T("warmToTrayTip") != "warmToTrayTip" && l.T("warmToTrayTip").Length > l.T("warmToTray").Length && (code == "en" || l.T("warmToTrayTip") != tip),code + ": the tip's words");
        }
        Console.WriteLine("tray38: the tray button is an arrow down with a tip that says where it goes, 7 languages");
    }
}
}
