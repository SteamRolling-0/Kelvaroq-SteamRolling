// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string FrameWarpRepairShot = "details-settings-warp-repair";
    NvidiaFiles.State NvidiaState(string name) {
        if (demo && !NvidiaFiles.Imposed.ContainsKey(name)) return NvidiaFiles.Enabled ? NvidiaFiles.State.Verified : NvidiaFiles.State.Unknown;
        return NvidiaFiles.Known(NvidiaFiles.Folder(Engine.Folder),name);
    }
    string NvidiaFileWhyNot(string name) {
        string key = NvidiaFiles.SentenceKey(NvidiaState(name));
        return key == null ? null : T(key,name);
    }
    UIElement RepairNote(string reason) {
        if (String.IsNullOrWhiteSpace(reason)) return null;
        var note = new StackPanel();
        note.Children.Add(LockNote(reason));
        var repair = LinkBtn(T("repair"),RepairEngine);
        repair.Margin = new Thickness(0,4,0,0);
        note.Children.Add(repair);
        return note;
    }
    UIElement FrameWarpNote(string locked,bool file,GraphicsSettings g,Dictionary<string,object> caps) {
        if (locked != null) return file ? RepairNote(locked) : LockNote(locked);
        if (!NvidiaFiles.Enabled || !g.FrameWarp || caps == null || CapabilitiesStale()) return null;
        bool repair;
        var said = ConfigReasons.FrameWarp(caps,out repair);
        if (said == null || (repair && NvidiaState(NvidiaFiles.FrameWarp) == NvidiaFiles.State.Verified)) return null;
        return repair ? RepairNote(said.Text(locale)) : LockNote(said.Text(locale));
    }
    static List<string> NvidiaFilesInUse(GraphicsSettings g) {
        var names = new List<string> { NvidiaFiles.Dlss };
        if (g != null && g.RayReconstruction) names.Add(NvidiaFiles.RayReconstruction);
        if (g != null && g.FrameWarp) names.Add(NvidiaFiles.FrameWarp);
        return names;
    }
    void CheckNvidiaFiles() {
        if (demo || !NvidiaFiles.Enabled) return;
        NvidiaFiles.Changed += delegate {
            Dispatcher.BeginInvoke(new Action(delegate { if (page == "details" && detailsTab == "settings") Guard(RefreshSection); }));
        };
        GraphicsSettings g = null;
        try { g = GraphicsSettings.Load(SettingsHome); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        var names = NvidiaFilesInUse(g);
        string folder = NvidiaFiles.Folder(Engine.Folder);
        var states = new List<KeyValuePair<string,NvidiaFiles.State>>();
        Task.Run(delegate {
            foreach (string name in names) states.Add(new KeyValuePair<string,NvidiaFiles.State>(name,NvidiaFiles.Verify(folder,name)));
        }).ContinueWith(t => {
            if (t.Exception != null) return;
            Dispatcher.BeginInvoke(new Action(delegate { Guard(delegate { SayNvidiaFiles(states); }); }));
        },TaskScheduler.Default);
    }
    void SayNvidiaFiles(List<KeyValuePair<string,NvidiaFiles.State>> states) {
        var lines = states.Where(s => NvidiaFiles.SentenceKey(s.Value) != null).Select(s => T(NvidiaFiles.SentenceKey(s.Value),s.Key)).ToList();
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"NVIDIA files: " + String.Join(", ",states.Select(s => s.Key + " " + s.Value)));
        if (lines.Count == 0) return;
        Toast(T("engineDamagedTitle"),String.Join("\n",lines),"error",Btn(T("repair"),RepairEngine,"Primary",GlyphOf(0xE90F)),true);
    }
}
}
