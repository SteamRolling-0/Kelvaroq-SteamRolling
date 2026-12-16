// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static Func<List<HardwareCheck>> StartChecksProbe;
    Button reportDiagnose;

    List<HardwareCheck> StartChecks() {
        if (StartChecksProbe != null) return StartChecksProbe();
        return demo ? DemoStartChecks() : HardwareChecks(true);
    }
    List<HardwareCheck> DemoStartChecks() {
        return Requirements.Checks(Hardware.Sample(),locale,Now,1200L << 20,CheckedCache,Size,EnginePath);
    }
    DateTime? EngineCheckedAt() {
        if (demo) return Demo.Clock.AddHours(-3);
        string path = CapabilitiesPath;
        try { return EngineOs.Read(path) != null ? (DateTime?)File.GetLastWriteTimeUtc(path) : null; }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; return null; }
    }
    Button DiagnoseButton(Panel host,Action report) {
        return Btn(T("diagCheck"),delegate { Diagnose(host,report); },"Button",GlyphOf(0xE721));
    }
    FrameworkElement Diagnose(Panel host,Action report) {
        var found = StartObstacle.Find(StartChecks(),CheckedCache,SystemDrive,EngineCheckedAt());
        var said = StartObstacle.Words(found,locale,at => Ago(at));
        if (Diagnostics.Enabled && !demo)
            Diagnostics.LauncherLog(home,"Start diagnosis: " + (found.Check == null ? "no known obstacle" : found.Check.Key + " (" + found.Check.State + ")")
                + (found.Unmeasured.Count > 0 ? ", not measured: " + String.Join(",",found.Unmeasured.ConvertAll(u => u.Key)) : ""));
        var box = DiagnosisBox(found,said,report);
        host.Children.Clear();
        host.Children.Add(box);
        Dispatcher.BeginInvoke(new Action(delegate { box.BringIntoView(); box.Focus(); }),DispatcherPriority.Input);
        return box;
    }
    FrameworkElement DiagnosisBox(StartObstacle.Finding found,StartObstacle.Said said,Action report) {
        var state = found.Check == null ? CheckState.Ok : found.Check.State;
        var box = new Border { Background = StateSoft(state), Padding = new Thickness(16,12,16,14), Margin = new Thickness(0,12,0,0),
            Focusable = true, Tag = found };
        var dock = new DockPanel();
        var mark = Glyph(StateGlyph(state),14,StateBrush(state)); mark.VerticalAlignment = VerticalAlignment.Top; mark.Margin = new Thickness(0,2,12,0);
        DockPanel.SetDock(mark,Dock.Left); dock.Children.Add(mark);
        var words = new StackPanel();
        words.Children.Add(Text(said.Title,14.5,P("Ink"),600));
        if (said.Measure != null) { var m = Text(said.Measure,13.5,P("Ink")); m.Margin = new Thickness(0,4,0,0); words.Children.Add(m); }
        if (said.Advice != null) { var a = Text(said.Advice,13,P("Ink")); a.Opacity = 0.86; a.Margin = new Thickness(0,4,0,0); words.Children.Add(a); }
        var act = DiagnosisAction(found,said.Action,report);
        if (act != null) { act.Margin = new Thickness(0,10,0,0); act.MinHeight = 34; act.HorizontalAlignment = HorizontalAlignment.Left; words.Children.Add(act); }
        var notes = new List<string> { said.Engine };
        if (said.Unmeasured != null) notes.Add(said.Unmeasured);
        var foot = Text(String.Join("  ·  ",notes),12,P("Muted")); foot.Margin = new Thickness(0,10,0,0); words.Children.Add(foot);
        dock.Children.Add(words);
        box.Child = dock;
        AutomationProperties.SetName(box,StartObstacle.Spoken(said));
        return box;
    }
    Button DiagnosisAction(StartObstacle.Finding found,string label,Action report) {
        if (label == null) return null;
        switch (found.Action) {
            case StartObstacle.Act.Reveal:
                var open = Btn(label,delegate { Reveal(Directory.Exists(found.Target) || found.Drive == null ? found.Target : found.Drive + "\\"); },"Button",GlyphOf(0xE838));
                if (found.Drive != null) AutomationProperties.SetName(open,label + ", " + found.Drive);
                return open;
            case StartObstacle.Act.WindowsUpdate:
                return Btn(label,delegate { Open("ms-settings:windowsupdate"); },"Button",GlyphOf(0xE8A7));
            case StartObstacle.Act.PerformanceOptions:
                return Btn(label,delegate { Open(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System),"SystemPropertiesPerformance.exe")); },"Button",GlyphOf(0xE8A7));
            case StartObstacle.Act.Report:
                return Btn(label,report,"Button",GlyphOf(0xE9D9));
            default:
                return null;
        }
    }
}
}
