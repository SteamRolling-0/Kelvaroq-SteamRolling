// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    FrameworkElement capFramesRow;
    void CapFramesRow(Panel card,GraphicsSettings g,bool edit) {
        capFramesRow = null;
        if (!CapFrames.Offered()) return;
        string variable = Environment.GetEnvironmentVariable(CapFrames.Env);
        string forced = CapFrames.Lock(variable,M("menu.status.forced"));
        string name = M(CapFrames.MenuKey);
        capFramesRow = Opt(card,name,When(CapFrames.Field),M(CapFrames.MenuKey + ".help"),Segmented(name,
            new[]{M(CapFrames.ChoiceKeys[0]),M(CapFrames.ChoiceKeys[1])},CapFrames.Effective(g) ? 0 : 1,i => {
                CapFrames.Set(g,i == 0); SaveGraphics(g);
                if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"The frame-rate limit counts the " + GraphicsSettings.CapFramesWords[i] + " frames, chosen by the player");
            },edit && forced == null),LockNote(forced));
    }
    TextBlock RateSeriesNote(GraphicsSettings g,bool displayed) {
        string series = CapFrames.Series(locale.Code,M("menu.cap_frames.series"),g.MenuFrameRate,g.FrameGeneration,displayed);
        if (series == null) return null;
        var note = Text(series,12.5,P("Muted")); note.Margin = new Thickness(0,6,0,0); note.TextWrapping = TextWrapping.Wrap;
        return note;
    }
}
}
