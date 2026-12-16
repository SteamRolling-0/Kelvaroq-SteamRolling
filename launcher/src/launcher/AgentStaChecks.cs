// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void AgentStaChecks(string root,Action<bool,string> need) {
        var failed = new List<string>();
        foreach (string suite in new[]{ "agentStaLegacy","agentStaDialog","agentStaBanner" }) {
            var start = new ProcessStartInfo(typeof(Shell).Assembly.Location,"--self-test " + suite) {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true
            };
            start.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] = Directory.CreateDirectory(Path.Combine(root,suite)).FullName;
            start.EnvironmentVariables["KELVAROQ_TEST_HEADLESS"] = "1";
            start.EnvironmentVariables["KELVAROQ_LAUNCHER_HARDWARE"] = "0";
            start.EnvironmentVariables["KELVAROQ_LAUNCHER_UPDATES"] = "0";
            if (suite == "agentStaDialog") start.EnvironmentVariables.Remove(AgentPolicy.StaSwitch);
            else start.EnvironmentVariables[AgentPolicy.StaSwitch] = suite == "agentStaLegacy" ? "0" : "1";
            using (var child = Process.Start(start)) {
                var output = child.StandardOutput.ReadToEndAsync();
                var error = child.StandardError.ReadToEndAsync();
                if (!child.WaitForExit(60000)) {
                    child.Kill();
                    child.WaitForExit();
                    throw new TimeoutException(suite);
                }
                Console.Write(output.Result);
                Console.Error.Write(error.Result);
                if (child.ExitCode != 0) failed.Add(suite + "=" + child.ExitCode);
            }
        }
        need(failed.Count == 0,String.Join(" ",failed));
    }

    static void AgentStaWindowChecks(string suite,string root,string home,Action<bool,string> need,List<string> lines) {
        bool legacy = suite == "agentStaLegacy";
        bool bannerFirst = suite == "agentStaBanner";
        var job = System.Windows.Threading.Dispatcher.CurrentDispatcher;
        need(Product.TestHeadless && RenderOptions.ProcessRenderMode == System.Windows.Interop.RenderMode.SoftwareOnly,"software rendering");
        if (suite == "agentStaDialog")
            need(Environment.GetEnvironmentVariable(AgentPolicy.StaSwitch) == null && AgentPolicy.ShareEdge,"shared edge by default");
        need(AgentPolicy.ShareEdge == !legacy && Thread.CurrentThread.GetApartmentState() == ApartmentState.STA,"job STA and switch");
        var ready = new TaskCompletionSource<Dispatcher>();
        var thread = new Thread(() => {
            ready.SetResult(System.Windows.Threading.Dispatcher.CurrentDispatcher);
            System.Windows.Threading.Dispatcher.Run();
        }) { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        need(ready.Task.Wait(5000),"dialog dispatcher ready");
        var consent = ready.Task.Result;
        try {
            need(consent != job && consent.Thread != job.Thread && consent.Thread.GetApartmentState() == ApartmentState.STA,"distinct STA dispatchers");
            var first = bannerFirst ? job : consent;
            first.Invoke(() => RuntimeHelpers.RunClassConstructor(typeof(AgentBanner).TypeHandle));
            if (legacy) {
                var local = consent.InvokeAsync(() => {
                    var dialog = new AgentBanner.ConsentDialog(new AgentPolicy.Ask(),AgentPolicy.ConsentSeconds);
                    var edge = ((Border)dialog.View.Content).BorderBrush;
                    dialog.View.Close();
                    need(edge.Dispatcher == consent && edge.CheckAccess(),"legacy Edge must belong to the consent dispatcher");
                    need(!edge.IsFrozen,"legacy Edge must remain mutable");
                    return edge;
                }).Task.GetAwaiter().GetResult();
                need(!local.CheckAccess(),"legacy Edge must remain local");
                bool rejected = false;
                try { local.VerifyAccess(); } catch (InvalidOperationException) { rejected = true; }
                need(rejected,"legacy access must throw");
            } else {
                AgentStaJob(root,home,bannerFirst,consent,need,lines);
            }
        } finally {
            consent.BeginInvokeShutdown(DispatcherPriority.Background);
            need(thread.Join(5000) && consent.HasShutdownFinished,"dialog dispatcher shutdown");
            job.InvokeShutdown();
            need(job.HasShutdownFinished,"job dispatcher shutdown");
        }
        Console.WriteLine(suite + ": " + AgentPolicy.StaSetting + (legacy ? " Edge access rejected" :
            " Edge shared, refused=0 timeout=0 granted=1 stopped=1 closed=1") + " STA=2 shutdown=2");
    }

    static void AgentStaJob(string root,string home,bool bannerFirst,Dispatcher consent,Action<bool,string> need,List<string> lines) {
        Brush edge = null;
        if (bannerFirst) {
            var first = new AgentBanner.Banner("en",delegate {},true);
            try { edge = ((Border)first.View.Content).BorderBrush; }
            finally { first.Close(); }
            need(edge.CheckAccess(),"initial banner edge");
        }
        GameEntry game;
        var prefs = new Preferences { onboarded = true, language = "en", agentOn = true, agentGames = 4 };
        var shell = AgentShell(root,home,prefs,out game);
        shell.SettingsSaved.GetAwaiter().GetResult();
        prefs.Write(home);
        string reply = null;
        int starts = 0, closed = 0, questions = 0;
        AgentPolicy.ConsentProbe = ask => consent.InvokeAsync(() => {
            questions++;
            if (bannerFirst) need(edge.CheckAccess(),"Edge inaccessible on the consent dispatcher");
            var dialog = new AgentBanner.ConsentDialog(ask,AgentPolicy.ConsentSeconds);
            var border = (Border)dialog.View.Content;
            if (edge == null) edge = border.BorderBrush;
            need(dialog.View.Dispatcher == consent && edge.CheckAccess() && border.BorderBrush == edge
                && dialog.Allow.BorderBrush == edge && dialog.Refuse.BorderBrush == edge,"dialog edge");
            need(dialog.Answer == "refused" && dialog.Refuse.IsDefault && dialog.Refuse.IsCancel && !dialog.Allow.IsDefault,"default refusal");
            need(ask.Games == 3 && ask.Allowed == 4 && AgentPolicy.ConsentSeconds == 120,"announced limits");
            bool ended = false;
            dialog.View.Closed += delegate { ended = true; };
            if (reply == "timeout") {
                for (int i = 1; i < AgentPolicy.ConsentSeconds; i++) dialog.Tick();
                need(!ended && dialog.Answer == "refused","no early expiry");
                dialog.Tick();
            } else {
                var choice = reply == "granted" ? dialog.Allow : dialog.Refuse;
                choice.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            }
            need(ended && dialog.Answer == reply,"dialog closed with answer");
            return dialog.Answer;
        }).Task.GetAwaiter().GetResult();
        shell.CliBenchProbe = run => {
            starts++;
            var banner = shell.agentBanner;
            need(reply == "granted" && starts == 1 && run.Step == 1 && run.Steps == 3 && banner != null,"one authorized run");
            var frame = (Border)banner.View.Content;
            var row = (StackPanel)frame.Child;
            var text = (TextBlock)row.Children[0];
            var stop = (Button)row.Children[1];
            need(banner.View.Dispatcher == shell.Dispatcher && banner.View.IsVisible && frame.BorderBrush == edge && stop.BorderBrush == edge,"banner edge");
            need(text.Text == shell.T("agentBanner",1,3,12),"first step");
            banner.Show(1,3,12,true);
            need(!banner.View.IsVisible,"hidden while measuring");
            banner.Show(2,3,8,false);
            need(banner.View.IsVisible && text.Text == shell.T("agentBanner",2,3,8),"next step");
            stop.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            need(shell.agentStopped && shell.stoppedByPlayer,"Stop button");
            return Task.FromResult(new CliRunEnd { Folder = run.Folder, Result = CliChecksResult(run.Plan,60,48) });
        };
        try {
            foreach (string answer in new[]{ "refused","timeout","granted" }) {
                reply = answer;
                lines.Clear();
                var args = new[]{ "bench","1","--origin","agent","--owner",Guid.NewGuid().ToString("N"),
                    "--job","job:20000101-000000-000" + questions,"--json" };
                CliRun = Req(args);
                int code = CliGate.Pass(CliRun,home,args);
                var audit = AgentStore.AuditTail(home,1).Single();
                need(audit.Get("consent") as string == answer && audit.Get("job") as string == CliRun.Job,"consent audit");
                need(lines.All(line => !line.Contains(AgentPolicy.StaSwitch)),"clean protocol");
                if (code != Cli.Ok) {
                    need(code == Cli.Consent && answer != "granted" && Cli.LastReason == "consent_" + answer,"refusal reason");
                    need(starts == 0 && AgentStore.CurrentJob(home) == null && !Docs(lines).Any(d => d.Get("event") as string == "job"),"no job before consent");
                    continue;
                }
                need(answer == "granted" && questions == 3 && AgentGate.Allowed == 4 && !CliRun.Matrixed,"explicit consent");
                need(edge.CheckAccess(),"Edge inaccessible on the job dispatcher");
                need(edge.IsFrozen && ((SolidColorBrush)edge).Color == Color.FromArgb(0x33,0xF0,0xF5,0xFA),"frozen ARGB");
                shell.JobBegin();
                try {
                    shell.agentBanner = new AgentBanner.Banner("en",() => shell.AgentStop(null),true);
                    shell.agentBanner.View.Closed += delegate { closed++; };
                    string playerFile = GraphicsSettings.PathIn(shell.TitleHome(game));
                    code = shell.CliBenchFrom(CliRun,game,"series-x",Benchmark.Builtin,null,playerFile).GetAwaiter().GetResult();
                    need(code == Cli.Interrupted && starts == 1 && closed == 1 && shell.agentBanner == null,"matrix stopped and banner closed");
                    var result = Docs(lines).Single(d => d.Get("event") as string == "result");
                    need(result.Get("status") as string == "interrupted" && (int)result["games_played"] == 1,"one game reported");
                } finally { shell.JobEnd(code); }
                need(AgentStore.CurrentJob(home) == null && closed == 1 && !Product.CleanEngineEnvironment,"job released");
            }
        } finally {
            AgentPolicy.ConsentProbe = null;
            Cli.JobHome = null;
            shell.Close();
        }
    }
}
}
