// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Kelvaroq {
internal static class PanelBackground {
    internal static bool Enabled { get { return Environment.GetEnvironmentVariable("KELVAROQ_SIMPLE_BACKGROUND") != "0"; } }
    internal static int Minimum { get { return Enabled ? 0 : 40; } }

    internal static int Opacity(string text) {
        int value;
        if (!Int32.TryParse((text ?? "").TrimEnd('%'),NumberStyles.Integer,CultureInfo.InvariantCulture,out value)) return 88;
        return Math.Max(Minimum,Math.Min(100,value));
    }

    internal static bool Visible(string home) {
        return !Enabled || GameMenu.Truthy(OverlayKey.Field(home,"simple_background"),true);
    }
    internal const int Step = 5;
    internal static int Stepped(double value) {
        int v = (int)(Math.Round(value / Step,MidpointRounding.AwayFromZero) * Step);
        return Math.Max(Minimum,Math.Min(100,v));
    }
}

internal sealed partial class Shell {
    bool demoSimpleBackground = true;

    void PanelBackgroundRows(Panel adv) {
        if (PanelBackground.Enabled) {
            string label = M("panel.simple_background");
            bool shown = demo ? demoSimpleBackground : PanelBackground.Visible(SettingsHome);
            Opt(adv,label,"live",M("panel.help.simple_background"),Switch(label,shown,true,
                on => SetPanelField("simple_background",on ? "true" : "false",() => demoSimpleBackground = on)));
        }
        int opacity = demo ? demoOpacity : PanelBackground.Opacity(OverlayKey.Field(SettingsHome,"opacity"));
        var value = Text(opacity + " %",13.5,P("Ink"),600); value.Width = 52; value.TextAlignment = TextAlignment.Right;
        var slider = new Slider { Minimum = PanelBackground.Minimum, Maximum = 100, SmallChange = PanelBackground.Step, LargeChange = 2 * PanelBackground.Step,
            IsSnapToTickEnabled = true, TickFrequency = PanelBackground.Step, Value = opacity, Width = 220, VerticalAlignment = VerticalAlignment.Center, Style = VolumeStyle() };
        AutomationProperties.SetName(slider,M("panel.opacity"));
        var pending = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(300) };
        pending.Tick += delegate {
            pending.Stop(); int v = PanelBackground.Stepped(slider.Value);
            Guard(delegate { SetPanelField("opacity",v.ToString(CultureInfo.InvariantCulture),() => demoOpacity = v); });
        };
        slider.ValueChanged += delegate { value.Text = PanelBackground.Stepped(slider.Value) + " %"; pending.Stop(); pending.Start(); };
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(slider); row.Children.Add(value);
        Opt(adv,M("panel.opacity"),"live",PanelBackground.Enabled ? M("panel.help.opacity") : null,row);
    }
}
}
