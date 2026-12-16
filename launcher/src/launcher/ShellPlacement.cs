// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using System.Windows;
using System.Windows.Interop;
using Screen = System.Windows.Forms.Screen;

namespace Kelvaroq {
internal sealed class LauncherMonitor {
    internal bool Primary;
    internal Rect Work;
    internal int Dpi;

    internal static List<LauncherMonitor> Read() {
        var monitors = new List<LauncherMonitor>();
        try {
            foreach (var screen in Screen.AllScreens) {
                var live = Screen.FromPoint(screen.Bounds.Location);
                if (live.DeviceName != screen.DeviceName || live.Bounds != screen.Bounds || live.Primary != screen.Primary) continue;
                var work = live.WorkingArea;
                if (work.Width <= 0 || work.Height <= 0 || !live.Bounds.Contains(work)) continue;
                monitors.Add(new LauncherMonitor {
                    Primary = live.Primary, Work = new Rect(work.Left,work.Top,work.Width,work.Height),
                    Dpi = Displays.DpiAt(work.Left,work.Top,0)
                });
            }
        } catch (Win32Exception) { return null; }
        return monitors;
    }
}

internal sealed partial class Shell {
    internal const string PrimaryLauncherSwitch = "KELVAROQ_PRIMARY_LAUNCHER";
    internal static bool PrimaryLauncher { get { return Product.Enabled(PrimaryLauncherSwitch); } }
    bool keepOffScreen;

    internal void PrepareOpening(bool offScreen,bool primary,Func<List<LauncherMonitor>> read) {
        if (IsLoaded || IsVisible || new WindowInteropHelper(this).Handle != IntPtr.Zero) return;
        if (offScreen) {
            keepOffScreen = primary;
            ShowActivated = false; ShowInTaskbar = false;
            WindowStartupLocation = WindowStartupLocation.Manual; Left = -32000; Top = -32000;
            return;
        }
        if (!primary || WindowState != WindowState.Normal || WindowStartupLocation != WindowStartupLocation.CenterScreen
            || !Double.IsNaN(Left) || !Double.IsNaN(Top)) return;
        var screens = read();
        if (screens == null || screens.Count(s => s.Primary) != 1) return;
        var target = screens.First(s => s.Primary);
        var area = target.Work;
        if (target.Dpi <= 0 || area.Width <= 0 || area.Height <= 0) return;

        double scale = target.Dpi / 96.0;
        var work = new Rect(area.Left / scale,area.Top / scale,area.Width / scale,area.Height / scale);
        double width = Math.Min(Width,work.Width), height = Math.Min(Height,work.Height);
        MinWidth = Math.Min(MinWidth,width); MinHeight = Math.Min(MinHeight,height);
        Width = width; Height = height;
        WindowStartupLocation = WindowStartupLocation.Manual;
        Left = work.Left + (work.Width - width) / 2;
        Top = work.Top + (work.Height - height) / 2;
    }
}
}
