// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class ScreenEffects {
    internal static readonly string[] Fields = {
        "vignette","depth_of_field","heat_haze","dark_edges","aim_vignette","speed_vignette"
    };
    internal static string MenuKey(string field) { return "menu." + field; }
    internal static bool Kept(GraphicsSettings g,string field) { object v = g.Field(field); return !(v is bool) || (bool)v; }
    internal static void Set(GraphicsSettings g,string field,bool kept) { g.SetField(field,kept ? null : (object)false); }
}

internal sealed partial class Shell {
    const string ScreenEffectsShot = "details-settings-effects";
    readonly Dictionary<string,FrameworkElement> effectRows = new Dictionary<string,FrameworkElement>();

    void ScreenEffectRows(Panel card,GraphicsSettings g,bool edit) {
        effectRows.Clear();
        Kicker(card,M("menu.group.effects"));
        var choices = new[]{T("asOnConsole"),T("off")};
        foreach (string field in ScreenEffects.Fields) {
            string key = field, name = M(ScreenEffects.MenuKey(key));
            effectRows[key] = Opt(card,name,When(key),M(ScreenEffects.MenuKey(key) + ".help"),Segmented(name,choices,ScreenEffects.Kept(g,key) ? 0 : 1,
                i => { ScreenEffects.Set(g,key,i == 0); SaveGraphics(g); },edit));
        }
    }
}
}
