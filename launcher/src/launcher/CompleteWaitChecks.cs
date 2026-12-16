// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void CompleteWaitChecks(string root,string home) {
        System.Windows.Media.RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
        UiContext();
        Action<bool,string> need = (ok,why) => {
            if (!ok) throw new InvalidOperationException("completeWait: " + why);
        };
        const string scope = "KELVAROQ_PRECOMPILE_SCOPE", skip = "KELVAROQ_SKIP_PRELOAD";
        const int essential = 5900, rest = 36770;
        string title = Directory.CreateDirectory(Path.Combine(root,"title")).FullName;
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        string path = Path.Combine(title,"title.exe");
        File.WriteAllText(path,"stand-in");
        var saved = new[]{scope,skip,"KELVAROQ_PIPELINE_PRECOMPILE",Precompile.PlayScopeVariable}
            .ToDictionary(key => key,key => Environment.GetEnvironmentVariable(key));
        bool quiet = NoWindowsNotice;
        ProcessStartInfo play = null;
        LaunchProbe = start => play = start;
        EngineRunningProbe = () => false;
        EnginePidsProbe = () => new int[0];
        int made = 0;
        Shell shell = null;
        bool skipComplete = false, waitedRow = false;
        string rowStep = null, rowTime = null;
        Precompile.ReadProbe = (console,progress) => 0;
        Precompile.ScopeProbe = console => essential;
        Precompile.CheckProbe = (console,level) => level == "essential" ? Math.Max(0,essential - made) : Math.Max(0,essential + rest - made);
        Precompile.RunProbe = (console,total) => {
            bool complete = false;
            shell.Dispatcher.Invoke(new Action(delegate {
                complete = shell.warmFull;
                if (!complete) return;
                waitedRow = shell.warmThenPlay == shell.warmGame;
                rowStep = shell.WarmActivity(shell.warmGame); rowTime = shell.WarmEta();
                if (skipComplete) shell.SkipThenPlay(shell.warmGame);
            }));
            bool paused = complete && skipComplete;
            int done = paused ? total / 4 : total;
            made += done;
            return new WarmupProgress { Done = done, Total = total, Skipped = paused };
        };
        try {
            foreach (var key in saved.Keys) Environment.SetEnvironmentVariable(key,null);
            NoWindowsNotice = true;
            var p = new Preferences { onboarded = true, console = "series-s", language = "en",
                data = Path.Combine(root,"data"), cache = Path.Combine(root,"cache") };
            p.prepRate = 30;
            shell = new Shell(home,p,false);
            shell.commitAccepted = true;
            need(p.prepLevel == null && shell.CompleteChosen,"Complete by default");
            var g = shell.AddGame(path);
            g.outputOffered = true;
            need(g.fullWanted && g.preload,"a game added asks its rest");

            shell.Launch(g);
            need(shell.warmThenPlay == g && shell.page == "warmup" && play == null,"a first Play: no game before its preparation");
            Pump(() => play != null || (shell.warmGame == null && shell.warmThenPlay == null),30000);
            need(play != null && made == essential + rest,"a first Play: the game started with " + made + " of " + (essential + rest) + " pipelines made");
            need(g.shaders == "ready" && g.fullChecked && g.fullLeft == 0 && !CompleteDue(g) && play.EnvironmentVariables[skip] == "1",
                "a first Play: Complete not settled before the game");

            made = essential; g.fullLeft = rest; g.fullChecked = true; play = null; waitedRow = false; rowStep = rowTime = null;
            shell.page = "library";
            shell.Launch(g);
            string reason;
            need(shell.warmThenPlay == g && shell.warmGame == g && shell.warmFull && shell.page == "warmup" && play == null,"Play on a ready game: its rest first");
            need(shell.PlayStateOf(g,out reason) == PlayState.Preparing,"Play says it prepares");
            Pump(() => play != null || (shell.warmGame == null && shell.warmThenPlay == null),30000);
            need(play != null && made == essential + rest && g.fullChecked && g.fullLeft == 0,"Play on a ready game: the game started with " + made + " pipelines made");
            need(waitedRow && rowStep != null && rowStep.StartsWith(shell.T("levelComplete"),StringComparison.Ordinal)
                && (!WarmSnapshot.Enabled || rowStep.Contains(shell.T("warmRemaining",shell.Grouped(rest)))),"the row of the Complete waited for: " + rowStep);
            need(!WarmSnapshot.Live || rowTime.StartsWith(shell.T("timeLeft",shell.Duration(shell.PrepSeconds(rest,false)[0])),StringComparison.Ordinal),
                "the time left of the Complete waited for: " + rowTime);
            need(RunWorkers("quiet",true,true,24) == RunWorkers("quiet",false,true,24)
                && RunWorkers("quiet",true,false,24) == (Precompile.CompleteCores ? Precompile.Workers("quiet",24) : Precompile.Workers("gentle",24)),
                "waited for, Complete takes an Essential's workers; in the background, the intensity's (test.43)");

            made = essential; g.fullLeft = rest; g.fullChecked = true; play = null; skipComplete = true;
            shell.Launch(g);
            Pump(() => play != null || (shell.warmGame == null && shell.warmThenPlay == null),30000);
            need(play != null && made == essential + rest / 4 && CompleteDue(g) && g.fullLeft == rest - rest / 4,"Skip: the game at once, the rest still due (" + made + ")");
            play = null; skipComplete = false;
            shell.Launch(g);
            need(shell.warmThenPlay == g && shell.warmFull && play == null,"after Skip, the next Play waits for the rest again");
            Pump(() => play != null || (shell.warmGame == null && shell.warmThenPlay == null),30000);
            need(play != null && made == essential + rest && !CompleteDue(g),"after Skip, the rest made then the game (" + made + ")");

            made = 0; play = null;
            var q = new Preferences { onboarded = true, console = "series-s", language = "en", prepLevel = "essential",
                data = Path.Combine(root,"data-essential"), cache = Path.Combine(root,"cache-essential") };
            shell = new Shell(Directory.CreateDirectory(Path.Combine(home,"essential")).FullName,q,false);
            shell.commitAccepted = true;
            var h = shell.AddGame(path);
            h.outputOffered = true;
            need(!shell.CompleteChosen && !h.fullWanted,"Essential chosen: no rest asked");
            shell.Launch(h);
            Pump(() => play != null || (shell.warmGame == null && shell.warmThenPlay == null),30000);
            need(play != null && made == essential && h.shaders == "ready" && h.fullChecked && h.fullLeft == rest && !CompleteDue(h),
                "Essential chosen: the game after Essential alone (" + made + ")");
            play = null;
            shell.Launch(h);
            need(play != null && made == essential && shell.warmGame == null && shell.warmThenPlay == null,"Essential chosen: Play at once, the rest not waited for");
            Console.WriteLine("completeWait: Complete by default; Play waits for Essential then the rest, the row saying what is left and the time; Skip plays at once; Essential chosen waits for Essential only");
        } finally {
            foreach (var pair in saved) Environment.SetEnvironmentVariable(pair.Key,pair.Value);
            LaunchProbe = null; EngineRunningProbe = null; EnginePidsProbe = null;
            Precompile.ReadProbe = null; Precompile.ScopeProbe = null; Precompile.CheckProbe = null; Precompile.RunProbe = null;
            NoWindowsNotice = quiet;
        }
    }
}
}
