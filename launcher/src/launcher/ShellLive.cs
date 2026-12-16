// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Windows;
using Forms = System.Windows.Forms;

namespace Kelvaroq {
internal struct UpdateActivity {
    internal bool Game, Benchmark, Warmup, Working;
    internal bool Busy { get { return Game || Benchmark || Warmup || Working; } }
}

internal sealed partial class Shell {
    Forms.NotifyIcon tray;

    UpdateActivity UpdateWork { get {
        return new UpdateActivity { Game = playing && bench == null, Benchmark = playing && bench != null,
            Warmup = warmGame != null || warmQueue.Count > 0, Working = working && !playing };
    } }
    internal static string StartMinimizedPath { get { return Path.Combine(Updater.Root,"start-minimized"); } }
    bool StartMinimized() {
        return UpdateStore.Current.TakeMinimized(Product.Version,DateTime.UtcNow);
    }

    void TrayStart() {
        if (tray != null) return;
        tray = new Forms.NotifyIcon { Text = "Kelvaroq", Visible = true };
        try { tray.Icon = System.Drawing.Icon.ExtractAssociatedIcon(System.Reflection.Assembly.GetExecutingAssembly().Location); } catch (Exception e) { if (!(e is ArgumentException || e is IOException)) throw; }
        var menu = new Forms.ContextMenuStrip();
        menu.Items.Add(T("trayOpen"),null,delegate { Dispatcher.BeginInvoke(new Action(BringBack)); });
        menu.Items.Add(T("trayQuit"),null,delegate { Dispatcher.BeginInvoke(new Action(Close)); });
        tray.ContextMenuStrip = menu;
        tray.DoubleClick += delegate { Dispatcher.BeginInvoke(new Action(BringBack)); };
        tray.BalloonTipClicked += delegate { Dispatcher.BeginInvoke(new Action(BringBack)); };
        Closed += delegate { if (tray != null) { tray.Visible = false; tray.Dispose(); tray = null; } };
    }
    void BringBack() {
        if (WindowState == WindowState.Minimized) WindowState = WindowState.Normal;
        Show(); Activate();
    }

    void ClearNoticeIfApplied() {
        if (!demo) UpdateStore.Current.ClearNotice(Product.Version);
    }
}
}
