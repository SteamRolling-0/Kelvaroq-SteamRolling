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
    internal static Func<DefenderState> DefenderStateProbe;
    internal static Func<string,string,int> DefenderElevateProbe;
    DefenderState? defenderState;
    DateTime defenderReadAt;
    bool defenderReading;
    FrameworkElement defenderRowShown;

    bool DefenderExcluded { get { return prefs.defenderFolders != null && prefs.defenderFolders.Count > 0; } }
    void DefenderLog(string line) { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Defender exclusion: " + line); }

    DefenderState? DefenderNow() {
        if (demo) return DefenderState.Active;
        if (!defenderReading && (!defenderState.HasValue || DateTime.UtcNow - defenderReadAt > TimeSpan.FromMinutes(1))) {
            defenderReading = true;
            Task.Run(delegate {
                DefenderState read;
                try { read = DefenderStateProbe != null ? DefenderStateProbe() : DefenderExclusion.Read(); }
                catch (Exception e) { if (e is OutOfMemoryException) throw; read = DefenderState.Unknown; }
                Dispatcher.BeginInvoke(new Action(delegate { Guard(delegate {
                    bool changed = defenderState != read;
                    defenderState = read; defenderReadAt = DateTime.UtcNow; defenderReading = false;
                    if (changed && page == "settings" && section == "storage") RefreshSection();
                }); }));
            });
        }
        return defenderState;
    }

    void DefenderRow(Panel card) {
        var state = DefenderNow();
        string detail = null;
        Button button = null;
        if (state == DefenderState.Inactive) detail = T("defenderOff");
        else if (state == DefenderState.Unknown) detail = T("defenderUnknown");
        else if (state == DefenderState.Active) {
            bool excluded = DefenderExcluded;
            detail = T(excluded ? "defenderOn" : "defenderHint");
            button = Btn(T(excluded ? "defenderRemove" : "defenderApply"),delegate { DefenderChange(!excluded); },"Button");
            button.IsEnabled = !working;
            WhilePlaying(button);
        }
        Row(card,T("defenderExcl"),detail,button);
        defenderRowShown = card.Children[card.Children.Count - 1] as FrameworkElement;
    }

    internal DefenderOutcome DefenderRun(bool add,string root,List<string> recorded,out List<string> done) {
        done = null;
        var wanted = add ? DefenderExclusion.Folders(root,true) : recorded;
        try { return DefenderExclusion.Change(add,root,wanted,DefenderElevateProbe ?? (Func<string,string,int>)WindowsPowerShell.Elevated,out done); }
        catch (InvalidOperationException) { return DefenderOutcome.Failed; }
    }
    internal void DefenderRemember(bool add,string root,DefenderOutcome outcome,List<string> done) {
        if (outcome != DefenderOutcome.Done) return;
        prefs.defenderRoot = add ? root : null;
        prefs.defenderFolders = add ? done : null;
        Persist();
    }
    void DefenderChange(bool add) {
        if (demo || working) return;
        string root = add ? prefs.ActiveCache : prefs.defenderRoot;
        var recorded = prefs.defenderFolders;
        DefenderOutcome outcome = DefenderOutcome.Invalid;
        List<string> done = null;
        Work(() => Task.Run(delegate { outcome = DefenderRun(add,root,recorded,out done); }),null,delegate {
            DefenderRemember(add,root,outcome,done);
        },delegate {
            DefenderLog((add ? "added" : "removed") + ": " + outcome + (done != null ? ", " + done.Count + " folder(s)" : ""));
            if (outcome == DefenderOutcome.Done) Toast(T("defenderExcl"),T(add ? "defenderOn" : "defenderRemoved"),"success");
            else Toast(T("defenderExcl"),T(outcome == DefenderOutcome.Refused ? "defenderRefused" : "defenderFailed"),"error");
        });
    }
}
}