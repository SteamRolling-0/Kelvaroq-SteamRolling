// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    TextBlock ReasonNote(Reason r,string brush = "Muted") {
        if (r == null) return null;
        var note = Text(r.Text(locale),12.5,P(brush));
        note.Margin = new Thickness(0,6,0,0); note.TextWrapping = TextWrapping.Wrap; note.Tag = r;
        return note;
    }
    static UIElement Below(params UIElement[] lines) {
        var some = lines.Where(l => l != null).ToList();
        if (some.Count <= 1) return some.FirstOrDefault();
        var below = new StackPanel();
        foreach (var line in some) below.Children.Add(line);
        return below;
    }

    internal static string[] ReasonShots {
        get {
            return reasonShots ?? (reasonShots = Demo.ReasonCases().Select(c => ReasonShotPrefix + c.Name)
                .Concat(new[]{"details-settings-fsr-rr","details-settings-fsr-rr-off"})
                .Concat(UpscalerModes.Enabled ? new[]{"details-settings-ultra-dlss","details-settings-ultra-xess","details-settings-ultra-fsr"} : new string[0])
                .Concat(new[]{"settings-general-reason-rebar","details-reason-rebar-optimize"}).ToArray());
        }
    }
    static string[] reasonShots;
    const string ReasonShotPrefix = "details-settings-reason-";
    void ReasonShot(string shot) {
        if (!ReasonShots.Contains(shot)) return;
        if (shot.StartsWith("details-settings-ultra-",System.StringComparison.Ordinal)) {
            demoGraphics = GraphicsSettings.Defaults();
            demoGraphics.Upscaler = shot.Substring("details-settings-ultra-".Length);
            demoGraphics.Resolution = "2560x1440";
            UpscalerModes.Choose(demoGraphics,UpscalerModes.Ultra);
            current = prefs.library[0]; page = "details"; detailsTab = "settings"; gamePage = 1;
            Draw();
            ScrollToShow(Logical(stage).OfType<OptRow>().Single(r => NameOf(r) == GameMenu.Label(Setting("render_scale"),locale.Code,false)));
            return;
        }
        if (shot == "details-settings-fsr-rr" || shot == "details-settings-fsr-rr-off") {
            RegenerationShot(shot == "details-settings-fsr-rr");
            return;
        }
        var c = shot.StartsWith(ReasonShotPrefix,System.StringComparison.Ordinal) ? Demo.ReasonCases().First(x => ReasonShotPrefix + x.Name == shot)
            : Demo.ReasonCases().First(x => x.Name == Demo.RebarCase);
        hardware = c.Hardware; demoCapabilities = c.Caps; demoGraphics = c.Graphics;
        advancedOpen.Clear(); unavailableOpen.Clear();
        if (shot == "settings-general-reason-rebar") { page = "settings"; section = "general"; current = null; settingsOpen.Add(MemoryFold); }
        else { current = prefs.library[0]; page = "details"; detailsTab = shot == "details-reason-rebar-optimize" ? "overview" : "settings"; gamePage = c.Page; }
        Draw();
        if (shot == "details-reason-rebar-optimize") { var t = Tuned; if (t != null) ShowOptimize(t); return; }
        var line = Logical(stage).OfType<TextBlock>().LastOrDefault(t => t.Tag is Reason);
        if (line != null) ScrollToShow(line);
    }
}
}
