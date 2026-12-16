// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class PanelBackgroundChecks {
    static void Need(bool condition,string error) {
        if (!condition) throw new InvalidOperationException("simpleBackground: " + error);
    }

    internal static void Run(string home) {
        const string flag = "KELVAROQ_SIMPLE_BACKGROUND";
        string before = Environment.GetEnvironmentVariable(flag);
        try {
            Environment.SetEnvironmentVariable(flag,null);
            Need(PanelBackground.Enabled && PanelBackground.Minimum == 0,"zero unavailable");
            Need(PanelBackground.Opacity(null) == 88 && PanelBackground.Opacity("invalid") == 88,"default");
            Need(PanelBackground.Opacity("-1") == 0 && PanelBackground.Opacity("0%") == 0
                && PanelBackground.Opacity("17") == 17 && PanelBackground.Opacity("101") == 100,"bounds");
            string file = OverlayKey.PathIn(home);
            File.WriteAllText(file,"[overlay]\nopacity = 72\nview = \"advanced\"\n[window]\nwidth = 1280\n");
            Need(PanelBackground.Visible(home),"old profile");
            OverlayKey.SetField(home,"simple_background","false");
            Need(!PanelBackground.Visible(home) && OverlayKey.Field(home,"opacity") == "72","hide");
            OverlayKey.SetField(home,"opacity","0");
            Need(!PanelBackground.Visible(home) && PanelBackground.Opacity(OverlayKey.Field(home,"opacity")) == 0,"transparent");
            Environment.SetEnvironmentVariable(flag,"0");
            Need(!PanelBackground.Enabled && PanelBackground.Visible(home) && PanelBackground.Opacity("0") == 40,"rollback");
            Environment.SetEnvironmentVariable(flag,"1");
            Need(!PanelBackground.Visible(home),"restore");
            OverlayKey.SetField(home,"simple_background","true");
            Need(PanelBackground.Visible(home) && OverlayKey.Field(home,"view") == "advanced"
                && File.ReadAllText(file).Contains("width = 1280")
                && File.ReadAllLines(file).Count(s => s.StartsWith("simple_background",StringComparison.Ordinal)) == 1,"profile");
            foreach (string code in Locale.Codes)
                foreach (string key in new[]{"panel.simple_background","panel.help.simple_background","panel.opacity","panel.help.opacity"}) {
                    string value;
                    Need(GameMenu.Texts(code).TryGetValue(key,out value) && !String.IsNullOrWhiteSpace(value),code + " " + key);
                }
            Console.WriteLine("simpleBackground: 0-100, hide, restore, rollback, locales OK");
        } finally { Environment.SetEnvironmentVariable(flag,before); }
    }
}
}
