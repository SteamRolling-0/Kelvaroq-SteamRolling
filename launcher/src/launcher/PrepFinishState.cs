// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;

namespace Kelvaroq {
internal sealed class PrepFinishState {
    internal const string Switch = "KELVAROQ_PREP_FINISH_STATE";
    readonly string home;
    readonly HashSet<string> seen = new HashSet<string>();
    readonly Stopwatch clock = Stopwatch.StartNew();

    PrepFinishState(string home) { this.home = home; }

    internal static PrepFinishState Begin(string home,GameEntry g) {
        if ((Environment.GetEnvironmentVariable(Switch) ?? "1") != "1" || !Diagnostics.Enabled) return null;
        var state = new PrepFinishState(home);
        WarmRetry retry;
        if (g.prepRetries == null || !g.prepRetries.TryGetValue(Product.Version,out retry)) retry = null;
        state.Note("check","checked=" + g.fullChecked + " left=" + g.fullLeft
            + " pending=" + (retry != null && retry.completePending) + " retried=" + (retry != null && retry.retried));
        return state;
    }

    void Note(string stage,string details) {
        if (seen.Add(stage))
            Diagnostics.LauncherLog(home,"Complete pass " + stage + " ms=" + clock.ElapsedMilliseconds + " " + details);
    }

    internal void Checked(int? total) {
        Note("count","requested=" + (total.HasValue ? total.Value.ToString() : "unknown"));
    }

    internal void Sample(Process child,bool stdoutDone,WarmupProgress last) {
        bool exited;
        try { exited = child.HasExited; }
        catch (InvalidOperationException) { return; }
        catch (System.ComponentModel.Win32Exception) { return; }
        WarmupProgress value;
        lock (last) value = last.Copy();
        Observe(value,stdoutDone,exited);
    }

    internal void Observe(WarmupProgress value,bool stdoutDone,bool exited) {
        if (seen.Contains("exit")) return;
        string stage = exited ? "exit" : value.Skipped ? "stopping" : stdoutDone ? "stdout-closed" :
            value.Total > 0 && value.Done == value.Total ? "await-exit" :
            value.Finishing ? "finalizing" : value.Total > 0 && value.Done >= value.Total * 0.99 ? "tail" : "work";
        if (!seen.Contains(stage))
            Note(stage,"count=" + value.Done + "/" + value.Total + " stdoutDone=" + stdoutDone + " finishing=" + value.Finishing);
    }

    internal void Result(int code,WarmupProgress value,bool stdoutDone) {
        Note("result","code=" + code + " count=" + value.Done + "/" + value.Total + " stdoutDone=" + stdoutDone
            + " skipped=" + value.Skipped + " failed=" + value.Failed + " waiting=" + value.Waiting
            + " deferred=" + (value.Missing.HasValue ? value.Missing.Value.ToString() : "unknown")
            + " counted=" + (value.Counted.HasValue ? value.Counted.Value.ToString() : "unknown"));
    }

    internal void Released(GameEntry g,bool failed,bool paused,bool held) {
        Note("release","failed=" + failed + " paused=" + paused + " held=" + held
            + " checked=" + g.fullChecked + " left=" + g.fullLeft + " due=" + Shell.CompleteDue(g)
            + " blocked=" + WarmRetry.Blocked(g,true,Product.Version));
    }
}
}
