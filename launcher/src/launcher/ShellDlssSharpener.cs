// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string DlssSharpenerShot = "details-settings-dlss-sharpener";
    internal const string SharpenModeVariable = "KELVAROQ_SHARPEN_MODE";

    internal static string DlssSharpenerForced(string value) {
        if (value == null) return null;
        string word = value.Trim();
        if (word == "0") return GraphicsSettings.DlssSharpeners[0];
        return GraphicsSettings.DlssSharpeners.FirstOrDefault(w => w.Equals(word,StringComparison.OrdinalIgnoreCase));
    }
    internal string[] DlssSharpenerChoices() {
        return GraphicsSettings.DlssSharpeners.Select(w => M("menu.dlss_sharpener." + w)).ToArray();
    }
    void DlssSharpenerRow(Panel card,GraphicsSettings g,bool edit) {
        var words = GraphicsSettings.DlssSharpeners;
        string forced = DlssSharpenerForced(Environment.GetEnvironmentVariable(SharpenModeVariable));
        int at = Math.Max(0,Array.IndexOf(words,forced ?? g.DlssSharpener));
        bool off = g.Sharpen <= 0;
        string label = M("menu.dlss_sharpener");
        var notes = Below(forced == null ? null : LockNote(GameMenu.Format(M("menu.status.forced"),SharpenModeVariable)),
            off ? LockNote(M("menu.dlss_sharpener.off")) : null);
        searchKeyNext = "dlss_sharpener";
        Opt(card,label,When("dlss_sharpener"),M("menu.dlss_sharpener.help"),Segmented(label,DlssSharpenerChoices(),at,
            i => { g.DlssSharpener = words[i]; SaveGraphics(g); },edit && forced == null && !off),notes);
    }
}
}
