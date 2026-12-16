// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal static class FgAuto {
    internal const string Field = "frame_generation_auto";
    internal const string Env = "KELVAROQ_FG_AUTO";
    internal const string MenuKey = "menu.fg_auto";

    internal static bool On(GraphicsSettings g) { object v = g.Field(Field); return v is bool && (bool)v; }
    internal static void Set(GraphicsSettings g,bool on) { g.SetField(Field,on); }
    internal static string Lock(string variable,string forcedText) { return MfgUnlocker.Forced(variable) == null ? null : GameMenu.Format(forcedText,Env); }
    internal static bool? ForcedOn(string value) {
        string v = (MfgUnlocker.Forced(value) ?? "").ToLowerInvariant();
        if (v == "0" || v == "off" || v == "false" || v == "no") return false;
        if (v == "1" || v == "on" || v == "true" || v == "yes") return true;
        return null;
    }
    internal static bool Effective(GraphicsSettings g,string variable) { return ForcedOn(variable) ?? On(g); }
}
}
