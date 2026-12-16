// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string MinimizeSwitch = "KELVAROQ_LAUNCHER_MINIMIZE";
    readonly bool minimizeInGame = Environment.GetEnvironmentVariable(MinimizeSwitch) != "0" && !EngineSwitches.OffForLauncher(MinimizeSwitch,Engine.Folder);
    enum GameWindow { Idle, Waiting, Automatic, Manual }
    GameWindow gameWindow;
    bool manualRestart, deferShared, quietJournal;
    bool quiet, quietWatched, minimizedForGame;
    WindowState restoreTo = WindowState.Normal;
    internal static readonly TimeSpan JournalEvery = TimeSpan.FromMilliseconds(200), JournalQuiet = TimeSpan.FromSeconds(1);
    internal static bool QuietFor(Preferences p) { return p != null && !p.stayOpenWhilePlaying; }

    void QuietStart(bool continuing = false) {
        quietJournal = false;
        if (!QuietFor(prefs)) return;
        if (minimizeInGame) {
            if (bench != null) return;
            if (warmGame != null || CliRun != null || !ShowInTaskbar || !IsVisible) return;
            gameWindow = WindowState == WindowState.Minimized || (continuing && manualRestart)
                ? GameWindow.Manual : GameWindow.Waiting;
        }
        if (!quietWatched) { quietWatched = true; StateChanged += delegate { Guard(QuietStateChanged); }; }
        if (minimizeInGame) return;
        if (ShowInTaskbar && WindowState != WindowState.Minimized) { restoreTo = WindowState; minimizedForGame = true; WindowState = WindowState.Minimized; }
        Hush();
    }
    void QuietTick(JournalSession journal) {
        if (gameWindow == GameWindow.Idle || !playing || quiet || !QuietFor(prefs)) return;
        if (journal.Ended || journal.EngineCode.HasValue || journal.Phase == "preparing" || journal.Startup == "shaders"
            || (journal.Startup != "world" && journal.WorldAt == 0) || warmGame != null || stoppedByPlayer) return;
        if (gameWindow == GameWindow.Waiting) {
            if (!IsVisible || !ShowInTaskbar || sessionChild == null) return;
            try { if (sessionChild.HasExited) return; }
            catch (InvalidOperationException) { return; }
            catch (System.ComponentModel.Win32Exception) { return; }
            restoreTo = WindowState;
            gameWindow = GameWindow.Automatic;
            WindowState = WindowState.Minimized;
        }
        if (WindowState == WindowState.Minimized) { quietJournal = true; Hush(); }
    }

    void QuietStateChanged() {
        if (minimizeInGame) {
            if (gameWindow == GameWindow.Idle) return;
            if (gameWindow != GameWindow.Automatic || WindowState != WindowState.Minimized)
                gameWindow = GameWindow.Manual;
            if (WindowState != WindowState.Minimized) Wake();
            return;
        }
        if (!playing) { Wake(); return; }
        if (!QuietFor(prefs)) return;
        if (WindowState == WindowState.Minimized) Hush(); else Wake();
    }
    void EndSessionView(bool again) {
        sessionTimer.Stop();
        playing = false; playGame = null; sessionClock = null; sessionConsole = null;
        QuietEnd(again);
    }

    void QuietEnd(bool again) {
        if (minimizeInGame) {
            bool restore = gameWindow == GameWindow.Automatic;
            manualRestart = again && gameWindow == GameWindow.Manual;
            gameWindow = GameWindow.Idle;
            Wake();
            if (restore && WindowState == WindowState.Minimized && IsVisible) RestoreGameWindow();
            return;
        }
        Wake();
        if (again || !minimizedForGame) return;
        minimizedForGame = false;
        if (WindowState == WindowState.Minimized) WindowState = restoreTo;
    }
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window,int command);
    void RestoreGameWindow() {
        const int SW_SHOWNOACTIVATE = 4;
        var handle = new WindowInteropHelper(this).Handle;
        if (handle == IntPtr.Zero) return;
        ShowWindow(handle,SW_SHOWNOACTIVATE);
        Activated -= MaximizeOnReturn;
        if (restoreTo == WindowState.Maximized && WindowState == WindowState.Normal)
            Activated += MaximizeOnReturn;
    }
    void MaximizeOnReturn(object sender,EventArgs e) {
        Activated -= MaximizeOnReturn;
        if (WindowState == WindowState.Normal) WindowState = WindowState.Maximized;
    }
    bool RestingInGame { get { return minimizeInGame && quiet; } }

    internal void Hush() {
        if (quiet) return;
        quiet = true;
        Motion.Hold();
        sessionTimer.Stop();
        if (padTimer != null) padTimer.Stop();
        if (minimizeInGame) {
            if (savesCalm != null) savesCalm.Stop();
            if (sharedTimer != null && sharedTimer.IsEnabled) { sharedTimer.Stop(); deferShared = true; }
        }
        if (journalTimer != null) journalTimer.Interval = JournalQuiet;
        if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Launcher at rest during the game: window minimised, animations and timers held");
    }
    internal void Wake() {
        if (!quiet) return;
        quiet = false;
        Motion.Release();
        if (padTimer != null) padTimer.Start();
        if (minimizeInGame) {
            if (savesCalm != null && (savesDirty || historyDirty)) savesCalm.Start();
            if (deferShared) { deferShared = false; sharedTimer.Start(); }
        }
        if (journalTimer != null) journalTimer.Interval = JournalEvery;
        if (playing) {
            if (sessionClock != null) sessionClock.Text = Elapsed();
            if (!Motion.Still) sessionTimer.Start();
        }
        if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Launcher live again" + (playing ? " during the game" : " after the game"));
    }
}
}
