// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class PrepOverlay {
    internal const string Field = "prep_overlay";
    internal const string Variable = "KELVAROQ_PREP_OVERLAY";

    internal static int? Forced {
        get {
            switch ((Environment.GetEnvironmentVariable(Variable) ?? "").Trim()) {
                case "badge": return 0;
                case "fullscreen": return 1;
                default: return null;
            }
        }
    }

    internal static int Read(string home) {
        return OverlayKey.Field(home,Field,true) == "\"fullscreen\"" ? 1 : 0;
    }

    internal static string Value(int index) {
        switch (index) {
            case 0: return "\"badge\"";
            case 1: return "\"fullscreen\"";
            default: throw new ArgumentOutOfRangeException("index");
        }
    }
}

internal sealed partial class Shell {
    int demoPrepOverlay;

    void PrepOverlayRow(Panel card) {
        string label = M("panel.prep_overlay");
        int? forced = PrepOverlay.Forced;
        int choice = forced ?? (demo ? demoPrepOverlay : PrepOverlay.Read(SettingsHome));
        string why = forced.HasValue ? GameMenu.Format(M("menu.status.forced"),PrepOverlay.Variable) : null;
        Opt(card,label,"live",M("panel.help.prep_overlay"),
            Segmented(label,new[]{M("panel.prep_overlay.badge"),M("panel.prep_overlay.fullscreen")},choice,i => {
                if (!forced.HasValue) SetPanelField(PrepOverlay.Field,PrepOverlay.Value(i),() => demoPrepOverlay = i);
            },!forced.HasValue),LockNote(why));
    }
}
}
