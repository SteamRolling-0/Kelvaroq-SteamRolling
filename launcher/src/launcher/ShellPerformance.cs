// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string PerformanceShot = "details-settings-performance";
    internal static readonly string[] PerformanceKeys = {"process_priority","cpu_placement","efficient_cores","pipeline_workers","keep_awake"};
    internal static readonly Dictionary<string,string> PerformanceLabels = new Dictionary<string,string> {
        {"process_priority","menu.priority"}, {"cpu_placement","menu.cores"}, {"efficient_cores","menu.ecores"},
        {"pipeline_workers","menu.pipeline_workers"}, {"keep_awake","menu.keep_awake"} };
    internal static readonly Dictionary<string,string> PerformanceVariables = new Dictionary<string,string> {
        {"process_priority","KELVAROQ_PROCESS_PRIORITY"}, {"cpu_placement","KELVAROQ_CORES"}, {"efficient_cores","KELVAROQ_ECORE_BACKGROUND"},
        {"pipeline_workers","KELVAROQ_PIPELINE_WORKERS"}, {"keep_awake","KELVAROQ_KEEP_AWAKE"} };

    internal string[] PerformanceChoices(string key) {
        switch (key) {
            case "process_priority": return GraphicsSettings.ProcessPriorities.Select(w => M("menu.priority." + w)).ToArray();
            case "cpu_placement": return GraphicsSettings.CpuPlacements.Select(w => M("menu.cores." + w)).ToArray();
            case "efficient_cores": return GraphicsSettings.EfficientCoreUses.Select(w => w == "off" ? M("off") : M("menu.ecores." + w)).ToArray();
            case "pipeline_workers":
                return GraphicsSettings.PipelineWorkerCounts.Select(n => n == 0 ? M("menu.pipeline_workers.auto") : n.ToString(locale.Culture)).ToArray();
            default: return null;
        }
    }
    internal static int PerformanceIndex(GraphicsSettings g,string key) {
        switch (key) {
            case "process_priority": return Math.Max(0,Array.IndexOf(GraphicsSettings.ProcessPriorities,g.ProcessPriority));
            case "cpu_placement": return Math.Max(0,Array.IndexOf(GraphicsSettings.CpuPlacements,g.CpuPlacement));
            case "efficient_cores": return Math.Max(0,Array.IndexOf(GraphicsSettings.EfficientCoreUses,g.EfficientCores));
            case "pipeline_workers": return Math.Max(0,Array.IndexOf(GraphicsSettings.PipelineWorkerCounts,g.PipelineWorkers));
            default: return g.KeepAwake ? 1 : 0;
        }
    }
    internal static void SetPerformance(GraphicsSettings g,string key,int i) {
        switch (key) {
            case "process_priority": g.ProcessPriority = GraphicsSettings.ProcessPriorities[i]; break;
            case "cpu_placement": g.CpuPlacement = GraphicsSettings.CpuPlacements[i]; break;
            case "efficient_cores": g.EfficientCores = GraphicsSettings.EfficientCoreUses[i]; break;
            case "pipeline_workers": g.PipelineWorkers = GraphicsSettings.PipelineWorkerCounts[i]; break;
            case "keep_awake": g.KeepAwake = i == 1; break;
            default: throw new ArgumentException(key);
        }
    }
    internal string PerformanceLock(string key) {
        string variable = PerformanceVariables[key];
        return String.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable(variable)) ? null : GameMenu.Format(M("menu.status.forced"),variable);
    }
    void PerformanceRows(Panel card,GraphicsSettings g,bool edit) {
        Kicker(card,T("performanceGroup"));
        foreach (string key in PerformanceKeys) {
            string row = key, name = M(PerformanceLabels[key]), forced = PerformanceLock(key);
            bool enabled = edit && forced == null;
            UIElement control = row == "keep_awake"
                ? (UIElement)Switch(name,g.KeepAwake,enabled,v => { SetPerformance(g,row,v ? 1 : 0); SaveGraphics(g); })
                : Segmented(name,PerformanceChoices(row),PerformanceIndex(g,row),i => { SetPerformance(g,row,i); SaveGraphics(g); },enabled);
            Opt(card,name,When(row),M(PerformanceLabels[key] + ".help"),control,LockNote(forced));
        }
    }
}
}
