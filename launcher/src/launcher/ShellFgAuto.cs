// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    FrameworkElement fgAutoRow;
    void FgAutoRow(Panel card,GraphicsSettings g,bool edit,FrameGen f) {
        fgAutoRow = null;
        if (!f.Dlss && !f.Fsr && !f.Available["xess"]) return;
        string variable = System.Environment.GetEnvironmentVariable(FgAuto.Env);
        string forced = FgAuto.Lock(variable,M("menu.status.forced"));
        string name = M(FgAuto.MenuKey);
        fgAutoRow = Opt(card,name,When(FgAuto.Field),M(FgAuto.MenuKey + ".help"),Switch(name,FgAuto.Effective(g,variable),edit && forced == null,v => {
            FgAuto.Set(g,v); SaveGraphics(g);
            if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Frame generation's automatic mode turned " + (v ? "on" : "off") + " by the player");
        }),LockNote(forced),null,"frameGenerationAuto");
    }
}
}
