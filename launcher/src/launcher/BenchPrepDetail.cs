// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class BenchPrepDetail {
    internal const string Variable = "KELVAROQ_BENCH_PREP_DETAIL";
    internal static bool Enabled { get { return Product.Enabled(Variable); } }

    internal static string Recorded(Locale words,Dictionary<string,object> settings) {
        if (!Enabled || settings.Get("shaders") as string != "ready"
            || !(settings.Get("pipelines_total") is int) || !(settings.Get("pipelines_prepared") is int)
            || !(settings.Get("pipelines_waiting") is int)) return null;
        int waiting = (int)settings["pipelines_waiting"];
        return Counts(words,(int)settings["pipelines_total"],(int)settings["pipelines_prepared"],waiting,null);
    }

    internal static string Current(Locale words,GameEntry g) {
        if (!Enabled || g == null || g.shaders != "ready") return null;
        return Counts(words,g.pipelines,g.prepared,g.waiting,g);
    }

    static string Counts(Locale words,int total,int prepared,int waiting,GameEntry receipt) {
        if (total <= 0 || prepared < 0 || prepared > total || waiting < 0) return null;
        Func<int,string> count = n => n.ToString("N0",words.Culture);
        var parts = new List<string> { words.T("benchPrepPrepared",count(prepared),count(total)) };
        int left = total - prepared;
        if (receipt != null && left > 0 && receipt.prepMissing >= 0 && receipt.prepFailed >= 0
            && receipt.prepMissing == left - receipt.prepFailed) {
            if (receipt.prepMissing > 0)
                parts.Add(words.T(receipt.worldAt <= receipt.prepAt ? "prepWaitingWorld" : "benchPrepWaiting",count(receipt.prepMissing)));
            if (receipt.prepFailed > 0) parts.Add(words.T("benchPrepFailures",count(receipt.prepFailed)));
        } else if (waiting > 0 || left == 0) {
            parts.Add(words.T(waiting > left ? "benchPrepWaitingRaw" : "benchPrepWaiting",count(waiting)));
        }
        return String.Join("  ·  ",parts);
    }

    internal static string DuringRun(Locale words,long compiled) {
        return compiled == 0 && !Enabled ? words.T("benchShadersReady") : words.T("benchShadersCompiled",compiled.ToString("N0",words.Culture));
    }
}

internal sealed partial class Shell {
    void BenchPrepCounts(StackPanel stack,string detail) {
        if (detail == null) return;
        var line = Text(detail,12.5,P("Muted"));
        line.Margin = new Thickness(0,0,0,10);
        stack.Children.Add(line);
    }
}
}
