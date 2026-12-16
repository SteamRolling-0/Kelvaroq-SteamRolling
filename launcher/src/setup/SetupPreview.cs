using System;
using System.Collections.Generic;
using System.Windows;

namespace Kelvaroq {
internal sealed partial class SetupWindow {
    internal void ShowSample(string name,string lang) {
        if (name == "progress-frame") {
            SamplePhase = SampleDone >= SampleTotal ? "finish" : "copy"; page = "progress"; Build(); return;
        }
        if (String.IsNullOrEmpty(lang)) { SampleTotal = 1840; return; }
        text = new SetupText(lang);
        if (name == "welcome-all") { allUsers = true; folder = SetupPlaces.DefaultFolder(true); }
#if KELVAROQ_PC_BIND
        if (name == "failed-personalization") {
            failure = T("failPersonalization");
            page = "failed";
            Build();
            return;
        }
#endif
        licenseOpen = name == "welcome-license"; cancelState.Open = name == "progress-cancel" || name == "progress-cancel-update"; cancelState.Requested = false;
        SampleTotal = 1840; SamplePhase = cancelState.Open ? "prepare" : "copy"; SampleDone = 912;
        if (name == "progress-runtime") { SamplePhase = "runtime"; SampleDone = 0; SampleTotal = 0; }
        if (name == "uninstall-progress") { SamplePhase = "uninstall"; SampleDone = 1203; SampleTotal = 1840; }
        SampleLocked = name == "uninstalled-locked" ? new List<string>{ System.IO.Path.Combine(SetupPlaces.DefaultFolder(false),"Kelvaroq.exe"), System.IO.Path.Combine(SetupPlaces.DefaultFolder(false),"vcruntime140.dll") } : new List<string>();
        if (name == "failed") failure = T("failLocked","Kelvaroq");
        string target = name.StartsWith("welcome") ? "welcome" : name.StartsWith("progress") || name == "uninstall-progress" ? "progress" : name == "uninstall-confirm" ? "uninstall" : name == "uninstall-running" ? "running" : name == "uninstalled-locked" ? "uninstalled" : name;
        page = target == "cancelled-update" ? "cancelled" : target;
        Build();
    }
    internal FrameworkElement Root { get { return root; } }
}
}
