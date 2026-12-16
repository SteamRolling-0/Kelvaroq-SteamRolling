// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string AnisotropyShot = "details-settings-anisotropy";
    internal const string AnisotropyVariable = "KELVAROQ_ANISOTROPY";

    internal static string AnisotropyForced(string value) {
        if (value == null) return null;
        string word = value.Trim();
        if (word == "0") return GraphicsSettings.Anisotropies[0];
        return GraphicsSettings.Anisotropies.FirstOrDefault(w => w.Equals(word,StringComparison.OrdinalIgnoreCase));
    }
    internal string[] AnisotropyChoices() {
        return GraphicsSettings.Anisotropies.Select((w,i) => i == 0 ? M("menu.anisotropy.auto") : w + "\u00D7").ToArray();
    }
    void AnisotropyRow(Panel card,GraphicsSettings g,bool edit) {
        var words = GraphicsSettings.Anisotropies;
        string forced = AnisotropyForced(Environment.GetEnvironmentVariable(AnisotropyVariable));
        int at = Math.Max(0,Array.IndexOf(words,forced ?? g.Anisotropy));
        string label = M("menu.anisotropy");
        var locked = forced == null ? null : LockNote(GameMenu.Format(M("menu.status.forced"),AnisotropyVariable));
        searchKeyNext = "anisotropic_filtering";
        Opt(card,label,When("anisotropic_filtering"),M("menu.anisotropy.help"),Segmented(label,AnisotropyChoices(),at,
            i => { g.Anisotropy = words[i]; SaveGraphics(g); },edit && forced == null),locked);
    }
}
}
