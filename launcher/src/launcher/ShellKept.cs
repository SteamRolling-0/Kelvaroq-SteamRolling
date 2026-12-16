// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    Kept keptVersion;
    Kept demoKept;

    void LookForKept() {
        if (demo || CliRun != null) return;
        var worker = new System.Threading.Thread(() => {
            Kept found = null;
            string failure = null;
            try {
                found = KeptVersion.Find(Product.Base.TrimEnd('\\'),Product.Version);
            } catch (Exception e) {
                if (!(Diagnostics.Unavailable(e) || e is ArgumentException)) throw;
                failure = e.GetType().Name + ": " + e.Message;
            }
            Dispatcher.BeginInvoke(new Action(delegate {
                bool changed = (found == null) != (keptVersion == null) || (found != null && found.Version != keptVersion.Version);
                keptVersion = found;
                if (Diagnostics.Enabled && changed)
                    Diagnostics.LauncherLog(home,found != null ? "Kept version: " + found.Version + " beside the installation" : "Kept version: none" + (failure != null ? " (" + failure + ")" : ""));
                if (changed && page == "settings" && section == "updates") Guard(RefreshSection);
            }));
        }) { IsBackground = true, Priority = System.Threading.ThreadPriority.BelowNormal };
        worker.Start();
    }

    void KeptRow(Panel card) {
        var kept = demo ? demoKept : keptVersion;
        if (kept == null) return;
        var number = Release.Number(kept.Tag);
        bool older = number != null && number < ReleaseNumber.Parse(Product.Version);
        Row(card,T(older ? "keptPrevious" : "keptLeft"),T("keptHint"),
            Btn(T("rollbackTo",kept.Version),delegate { AskRollback(kept); },"Button",""));
    }
    void AskRollback(Kept kept) {
        if (kept == null) return;
        Ask(T("rollbackAsk",kept.Version),T("rollbackAskBody"),T("rollbackConfirm"),delegate { SwitchTo(kept); });
    }
    void SwitchTo(Kept kept) {
        if (demo || working) return;
        if (UpdateWork.Busy) { Toast(T("rollbackLater"),T("rollbackBusy"),"info"); return; }
        SwitchRecord plan = null;
        var store = UpdateStore.Current;
        Work(() => Task.Run(delegate { plan = VersionSwitch.Plan(store,kept,Product.Version); }),
            T("rollbackChecking",kept.Version),null,delegate {
                if (plan == null) {
                    keptVersion = null;
                    if (page == "settings" && section == "updates") RefreshSection();
                    return;
                }
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Kept version " + plan.target + " checked: " + plan.incoming.Count + " file(s) in, " + plan.outgoing.Count + " out; the launcher closes for the switch");
                try { VersionSwitch.StartHelper(store,plan); }
                catch (Exception e) {
                    if (!(Diagnostics.Unavailable(e) || e is ArgumentException || e is System.ComponentModel.Win32Exception)) throw;
                    VersionSwitch.Drop(store);
                    Toast(T("failedTitle"),T("rollbackHelperFailed") + "\n" + e.Message,"error");
                    return;
                }
                ExitStatus = 0; Close();
            },T("rollbackVerified",kept.Version));
    }
    void SwitchOnStart() {
        if (demo) return;
        SwitchRecord r = null;
        try { r = VersionSwitch.Notice(UpdateStore.Current,Product.Version); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (r == null) return;
        if (r.state == "restored") Toast(T("rollbackFailedTitle"),T("rollbackFailed",r.target,UpdateReason(r.reason),r.from),"error",null,true);
        else Toast(T("rollbackDone",r.target),T("rollbackDoneBody",r.from),"info");
    }
}
}
