// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static bool? KeyboardMouseOverride(string value) {
        switch ((value ?? "").Trim().ToLowerInvariant()) {
            case "1": case "true": case "yes": case "on": return true;
            case "0": case "false": case "no": case "off": return false;
            default: return null;
        }
    }

    void KeyboardMouseRow(Panel card) {
        const string variable = "KELVAROQ_KBM_IGNORE";
        bool? forced = KeyboardMouseOverride(Environment.GetEnvironmentVariable(variable));
        bool ignore = forced ?? GameMenu.Truthy(GameMenu.SectionField(OverlayText(),"pad","ignore_kbm"),false);
        string label = M("menu.kbm");
        var choices = Segmented(label,new[]{M("menu.kbm.active"),M("menu.kbm.pad")},ignore ? 1 : 0,
            i => SetOverlayField("pad","ignore_kbm",i == 1 ? "true" : "false"),!forced.HasValue);
        Opt(card,label,"live",M("menu.kbm.help"),choices,
            LockNote(forced.HasValue ? GameMenu.Format(M("menu.status.forced"),variable) : null));
    }
}
}
