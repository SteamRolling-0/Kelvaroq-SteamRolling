// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Windows.Media;
using Microsoft.Win32;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void NoLicensePlay46Checks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("noLicensePlay46: " + what); };
        RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
        UiContext();
        string title = Path.Combine(root,"title"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        try {
            ProcessStartInfo got = null;
            LaunchProbe = s => got = s;
            CommitRowProbe = null; EngineRunningProbe = () => false;
            Action<string,Cli.Request> play = (how,cli) => {
                var p = new Preferences { onboarded = true, language = "en" };
                var shell = new Shell(home,p,false);
                var g = shell.AddGame(Path.Combine(title,"title.exe")); g.preload = false; g.shaders = "ready";
                g.outputOffered = true; shell.commitAccepted = true;
                got = null;
                CliRun = cli;
                try { shell.Launch(g,cli != null); } finally { CliRun = null; }
                need(got != null,how + ": the play command reaches the engine");
            };
            play("Play",null);
            string error;
            var launch = Cli.Parse(new[]{ "launch","1" },out error);
            need(launch != null,"kelvaroq-cli launch 1: " + error);
            play("kelvaroq-cli launch",launch);
        } finally {
            LaunchProbe = null; EngineRunningProbe = null; CliRun = null;
        }
        Console.WriteLine("noLicensePlay46: never activated, Play and kelvaroq-cli launch start the game");
    }
}
}
