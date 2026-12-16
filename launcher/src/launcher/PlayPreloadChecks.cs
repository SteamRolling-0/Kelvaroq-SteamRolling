// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void PlayPreloadChecks(string root,string home) {
        System.Windows.Media.RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
        UiContext();
        Action<bool,string> need = (ok,why) => {
            if (!ok) throw new InvalidOperationException("playPreload: " + why);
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
        Precompile.ReadProbe = (console,progress) => 0;
        Precompile.ScopeProbe = console => essential;
        Precompile.CheckProbe = (console,level) => level == "essential" ? essential - made : essential - made + rest;
        Precompile.RunProbe = (console,total) => {
            made += total;
            return new WarmupProgress { Done = total, Total = total };
        };
        try {
            foreach (var key in saved.Keys) Environment.SetEnvironmentVariable(key,null);
            NoWindowsNotice = true;
            var p = new Preferences { onboarded = true, console = "series-s", language = "en", prepLevel = "essential",
                data = Path.Combine(root,"data"), cache = Path.Combine(root,"cache") };
            var first = new Shell(home,p,false);
            first.commitAccepted = true;
            var entry = first.AddGame(path);
            entry.outputOffered = true;
            first.Launch(entry);
            Pump(() => play != null || first.warmGame == null,30000);
            need(made == essential && entry.fullChecked && entry.fullLeft == rest && entry.shaders == "ready","Essential did not finish");
            need(play != null && play.EnvironmentVariables[skip] == "1","first Play after preparation");
            first.SettingsSaved.GetAwaiter().GetResult();

            var loaded = Preferences.Load(home);
            var shell = new Shell(home,loaded,false);
            shell.commitAccepted = true;
            var game = loaded.library.Single(g => g.path == path);
            need(game.shaderCache == "cache-b" && CacheKeeper.Recorded(loaded.ActiveCache) == game.shaderCache
                && game.shaders == "ready" && game.essentialTotal == essential && game.fullLeft == rest,"saved preparation");
            string log = Path.Combine(home,"precompile.log");
            File.WriteAllText(log,"precompile total=36770 exit=failed");
            File.SetLastWriteTimeUtc(log,DateTime.UtcNow.AddMinutes(-5));
            shell.Preloaded(game,DateTime.UtcNow);
            need(game.shaders == "ready","previous session log changed readiness");

            Func<ProcessStartInfo> launch = delegate {
                play = null;
                shell.Launch(game);
                need(play != null,"no Play command");
                return play;
            };
            var env = launch().EnvironmentVariables;
            need(env["KELVAROQ_CACHE_DIR"] == Path.Combine(p.cache,"series-s") && env[skip] == null
                && env["KELVAROQ_PIPELINE_PRECOMPILE"] == "1","lost cache or disabled receipt check");
            int? left = Precompile.CheckProbe(game.console,env[scope]);
            need(env[scope] == "essential" && left == 0,"second Play requested Complete, left=" + left);
            need(game.fullLeft == rest && !game.fullWanted && Environment.GetEnvironmentVariable(scope) == null,
                "Play changed background preparation");

            game.fullWanted = true;
            need(launch().EnvironmentVariables[scope] == "essential" && CompleteDue(game),"pending Complete became mandatory");
            game.fullLeft = 0;
            need(launch().EnvironmentVariables[scope] == "essential" && !CompleteDue(game),"new optional work after Complete");
            made--;
            need(Precompile.CheckProbe(game.console,launch().EnvironmentVariables[scope]) == 1,"missing Essential receipt ignored");
            Environment.SetEnvironmentVariable(Precompile.PlayScopeVariable,"0");
            env = launch().EnvironmentVariables;
            need(env[scope] == null && Precompile.CheckProbe(game.console,env[scope]) == rest + 1,"legacy scope");
            Environment.SetEnvironmentVariable(Precompile.PlayScopeVariable,"1");
            Environment.SetEnvironmentVariable(scope,"all");
            need(launch().EnvironmentVariables[scope] == "all","explicit scope overwritten");
            Environment.SetEnvironmentVariable(scope,null);
            game.preload = false;
            env = launch().EnvironmentVariables;
            need(env[scope] == null && env["KELVAROQ_PIPELINE_PRECOMPILE"] == "0","preload disabled");
            game.preload = true;
            game.essentialTotal = 0;
            need(launch().EnvironmentVariables[scope] == null,"legacy preparation without levels");
            game.essentialTotal = essential;
            var graphics = GraphicsSettings.Load(shell.TitleHome(game));
            graphics.ConsoleRequest = "series-x";
            graphics.Save(shell.TitleHome(game),"engine");
            env = launch().EnvironmentVariables;
            need(env[scope] == null && env["KELVAROQ_CACHE_DIR"] == Path.Combine(p.cache,"series-x"),"scope reused across consoles");
            game.shaderCache = "cache-a";
            need(shell.Outdated(null).Contains(game) && game.shaders == "needed","new key ignored");
            Console.WriteLine("playPreload: second Play checks Essential, 36770 optional pipelines stay in the background");
        } finally {
            foreach (var pair in saved) Environment.SetEnvironmentVariable(pair.Key,pair.Value);
            LaunchProbe = null; EngineRunningProbe = null; EnginePidsProbe = null;
            Precompile.ReadProbe = null; Precompile.ScopeProbe = null; Precompile.CheckProbe = null; Precompile.RunProbe = null;
            NoWindowsNotice = quiet;
        }
    }
}
}
