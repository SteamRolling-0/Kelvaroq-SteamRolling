// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;

namespace Kelvaroq {
internal sealed partial class Shell {
    sealed class RepairRun {
        internal string Fingerprint, Failure;
        internal NvRun Applied, Global;
        internal NvRead Read;
        internal int Caches;
        internal List<Leftovers.Found> Found;
        internal Leftovers.Removed Removed;
        internal bool TakeAsked, LeftoversAsked;
    }
    void Repair() {
        if (demo || working || playing) return;
        var r = new RepairRun { Fingerprint = NvFingerprint(prefs.library) };
        bool profile = prefs.nvProfile && NvidiaPc && NvTool != null;
        string raise = NvTool != null ? NvGlobalRaise : null;
        var protect = RepairProtected();
        var places = Leftovers.Places().ToList();
        NvLog("Repair: asked by the player" + (profile ? "" : ", the NVIDIA profile not kept up to date (left as it is)"));
        Work(() => Task.Run(delegate {
            if (profile) r.Applied = NvTry(NvArguments("apply",prefs.library,false,raise),out r.Failure);
            else if (raise != null) r.Global = NvTry(NvArguments("global",null,false,raise),out r.Failure);
            r.Found = Leftovers.Find(places,protect,NvLog);
        }),null,delegate {
            if (r.Applied != null) {
                NvLog("Repair: NVIDIA profile apply exit " + r.Applied.Code + NvExitWords(r.Applied.Code));
                NvRecord(r.Applied,r.Fingerprint);
                r.Read = NvRead.Parse(r.Applied.Output);
            } else if (r.Global != null) {
                NvLog("Repair: driver shader cache global exit " + r.Global.Code + NvExitWords(r.Global.Code));
                NvGlobalNoted(r.Global);
            } else if (r.Failure != null) NvLog("Repair: NVIDIA profile apply not run: " + r.Failure);
            nvStatus = null;
            r.Caches = DriverCacheTidy(false).Count;
            Persist();
            NvLog("Repair: " + r.Caches + " driver cache file(s) set aside, " + (r.Found == null ? 0 : r.Found.Count) + " old installation folder(s) found");
        },delegate { RepairNext(r); });
    }
    List<string> RepairProtected() {
        var kept = new List<string> { Product.Base, Engine.Folder, home, prefs.cache, prefs.data, prefs.ActiveCache, prefs.ActiveData, Path.GetTempPath() };
        foreach (var g in prefs.library)
            try { kept.Add(Path.GetDirectoryName(g.path)); } catch (ArgumentException) {} catch (PathTooLongException) {}
        return kept.Where(p => !String.IsNullOrEmpty(p)).ToList();
    }
    void RepairNext(RepairRun r) {
        if (r.Read != null && r.Read.Engine == "elsewhere" && !r.TakeAsked) {
            r.TakeAsked = true; nvTakeAsked = true;
            Ask(T("nvTakeTitle"),T("nvTakeBody",r.Read.Holder ?? "?"),T("nvTake"),delegate {
                NvLog("Repair: the player agreed to take the engine back from another profile");
                NvRun run = null; string failure = null;
                Work(() => Task.Run(delegate { run = NvTry(NvArguments("apply",prefs.library,true,NvTool != null ? NvGlobalRaise : null),out failure); }),null,delegate {
                    if (run == null) { NvLog("Repair: NVIDIA profile apply not run: " + failure); return; }
                    NvLog("Repair: NVIDIA profile apply with the engine taken back, exit " + run.Code + NvExitWords(run.Code));
                    NvRecord(run,r.Fingerprint); Persist();
                    r.Applied = run; r.Read = NvRead.Parse(run.Output);
                },delegate { RepairNext(r); });
            },false,delegate {
                NvLog("Repair: the player left the engine in another profile");
                RepairNext(r);
            },T("nvLeave"));
            return;
        }
        if (r.Found != null && r.Found.Count > 0 && !r.LeftoversAsked) {
            r.LeftoversAsked = true;
            Ask(T("leftoversTitle"),T("leftoversBody",r.Found.Count,Size(r.Found.Sum(f => f.Bytes))),T("leftoversRemove"),delegate {
                var found = r.Found;
                Work(() => Task.Run(delegate {
                    r.Removed = Leftovers.Remove(found,true,() => (EnginePidsProbe != null ? EnginePidsProbe() : Product.EnginePids()).Any(),NvLog);
                }),null,null,delegate { RepairNext(r); });
            },true,delegate {
                r.Removed = Leftovers.Remove(r.Found,false,null,NvLog);
                RepairNext(r);
            },T("leftoversKeep"));
            return;
        }
        RenderPage(false);
        Toast(T("done"),RepairSummary(r),r.Applied != null && r.Applied.Code != 0 && r.Applied.Code != 2 ? "info" : "success");
    }
    string RepairSummary(RepairRun r) {
        string first;
        if (!prefs.nvProfile) first = T("nvOff");
        else if (r.Applied == null) first = r.Failure != null ? T("nvFailed",r.Failure) : null;
        else if (r.Applied.Code == 0) first = T(r.Read != null && r.Read.Changed ? "repairApplied" : "repairInPlace");
        else if (r.Applied.Code == 3) first = T("nvDeclined");
        else if (r.Applied.Code == 2) first = T("nvUnavailable");
        else if (r.Applied.Code == NvProfile.ElsewhereCode) first = T("nvElsewhere",r.Read != null && r.Read.Holder != null ? r.Read.Holder : "?");
        else first = T("nvFailed",r.Applied.Output);
        var second = new List<string>();
        var global = r.Applied ?? r.Global;
        if (global != null && NvReport.LineOf(global.Output,NvReport.GlobalActionWord) == "raised") second.Add(T("checkNvGlobalCache") + ": " + NvGlobalShown(nvGlobal) + ".");
        else if (r.Global != null && r.Global.Code == 3) second.Add(T("nvGlobalDeclined"));
        if (r.Caches > 0) second.Add(T("repairCaches",r.Caches));
        var removed = r.Removed;
        if (removed != null && removed.Busy) second.Add(T("repairBusy"));
        if (removed != null && removed.Folders > 0) second.Add(T("repairRemoved",removed.Folders,Size(removed.Bytes)));
        if (removed != null && removed.Kept > 0) second.Add(T("repairPartly",removed.Kept));
        if (removed != null && removed.Saves && (removed.Folders > 0 || removed.Kept > 0)) second.Add(T("repairSavesKept"));
        if (second.Count == 0 && first == null) return T("repairNothing");
        var lines = new List<string>();
        if (first != null) lines.Add(first);
        if (second.Count > 0) lines.Add(String.Join(" ",second));
        return String.Join("\n",lines);
    }
}
}
