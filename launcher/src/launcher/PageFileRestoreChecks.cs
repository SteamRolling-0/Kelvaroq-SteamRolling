// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class PageFileRestoreChecks {
    static void Need(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("pageFileRestore: " + what);
    }

    internal static void Run(string home) {
        var files = new[]{@"C:\pagefile.sys 4096 4096",@"D:\pagefile.sys 1024 1024"};
        var managed = new[]{@"?:\pagefile.sys"};
        var mixed = new[]{@"C:\pagefile.sys 0 0",files[1]};
        Func<long?> low = () => 12L << 30;
        int calls = 0;
        Func<string,string,int> succeed = (program,args) => {
            calls++;
            var start = WindowsPowerShell.StartInfo(program,args);
            Need(start.UseShellExecute && start.Verb == "runas" && start.WorkingDirectory == Environment.SystemDirectory
                && start.FileName == Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe"),"system elevation");
            string command = WindowsPowerShell.Decoded(args);
            Need(args.StartsWith("-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand ",StringComparison.Ordinal)
                && command.Contains("Get-CimInstance -ClassName Win32_ComputerSystem")
                && command.Contains("Set-CimInstance -InputObject $pc -Property @{AutomaticManagedPagefile = $true}")
                && command.Contains("Get-CimInstance -ClassName Win32_PageFileSetting")
                && command.Contains("$file.InitialSize -gt 0 -and $file.InitialSize -eq $file.MaximumSize")
                && command.Contains("@{InitialSize = [uint32]0; MaximumSize = [uint32]0}")
                && command.Contains("$file.InitialSize -ne 0 -or $file.MaximumSize -ne 0")
                && command.Contains("$true -ne (Get-CimInstance -ClassName Win32_ComputerSystem).AutomaticManagedPagefile")
                && !command.Contains("Remove-") && !command.Contains("Restart-") && !command.Contains("pagefile.sys"),"scoped command and readback");
            return 0;
        };
        var ample = new[]{@"C:\pagefile.sys 32768 32768"};
        foreach (long? margin in new long?[]{null,-1,31L << 30,51L << 30}) {
            Need(PageFileRestore.Notice(ample,false,margin) == PageFileNotice.None,"no warning with enough or unknown headroom");
            Need(PageFileRestore.Restore(() => ample,succeed,() => margin) == PageFileResult.Unchanged && calls == 0,
                "recheck margin before elevation");
        }
        Need(PageFileRestore.Notice(ample,false,(31L << 30) - 1) == PageFileNotice.Fixed,"one byte short");
        Need(PageFileRestore.Notice(new[]{files[0]},false,low()) == PageFileNotice.Fixed,"small fixed file under pressure");
        Need(PageFileRestore.Notice(files,true,low()) == PageFileNotice.Fixed,"fixed again after a restore");
        foreach (var entries in new[]{null,new string[0],managed,mixed,new[]{@"C:\pagefile.sys 0 0"},
            new[]{@"D:\pagefile.sys"},new[]{@"D:\pagefile.sys 16 32"},new[]{"bad"}}) {
            Need(PageFileRestore.Notice(entries,false,low()) == PageFileNotice.None,"no fixed configuration");
            Need(PageFileRestore.Restore(() => entries,succeed,low) == PageFileResult.Unchanged,"stale button");
        }
        Need(calls == 0,"no implicit elevation");
        int reads = 0;
        Need(PageFileRestore.Restore(() => { reads++; return files; },delegate {
            throw new Win32Exception(1223);
        },low) == PageFileResult.Refused && reads == 1 && PageFileRestore.Notice(files,false,low()) == PageFileNotice.Fixed,"UAC refused");
        Need(PageFileRestore.Restore(() => files,delegate { throw new Win32Exception(5); },low) == PageFileResult.Failed,"access denied");
        foreach (int code in new[]{-1,1,2,3})
            Need(PageFileRestore.Restore(() => files,delegate { return code; },low) == PageFileResult.Failed,"command failed " + code);
        Need(PageFileRestore.Restore(() => files,succeed,low) == PageFileResult.Failed,"still fixed after exit zero");
        foreach (var after in new[]{null,new string[0],new[]{"bad"},mixed,new[]{@"C:\pagefile.sys 0 4096"}}) {
            reads = 0;
            Need(PageFileRestore.Restore(() => ++reads == 1 ? files : after,succeed,low) == PageFileResult.Failed,"unverified result");
        }
        foreach (var after in new[]{managed,new[]{@"C:\pagefile.sys 0 0",@"D:\pagefile.sys 0 0"}}) {
            reads = calls = 0;
            Need(PageFileRestore.Restore(() => ++reads == 1 ? files : after,succeed,low) == PageFileResult.Verified
                && reads == 2 && calls == 1 && PageFileRestore.Notice(after,true,null) == PageFileNotice.Restart,"verified restart");
        }
        Shell.PageFileWindowChecks(home,Need);
        Environment.SetEnvironmentVariable(CommitAdvice.HeadroomSwitch,"0");
        try {
            Need(PageFileRestore.Notice(ample,false,51L << 30) == PageFileNotice.Fixed,"size-based banner");
        } finally { Environment.SetEnvironmentVariable(CommitAdvice.HeadroomSwitch,null); }
        foreach (string key in new[]{PageFileRestore.Switch,CommitAdvice.Switch}) {
            Environment.SetEnvironmentVariable(key,"0");
            calls = 0;
            Need(PageFileRestore.Notice(files,false,low()) == PageFileNotice.None && PageFileRestore.Notice(managed,true,null) == PageFileNotice.None
                && PageFileRestore.Restore(() => files,succeed,low) == PageFileResult.Unchanged && calls == 0,"disabled " + key);
            Environment.SetEnvironmentVariable(key,null);
        }
        Console.WriteLine("pageFileRestore: headroom rechecked, simulated UAC, both home views, 7 languages, switches off");
    }
}

internal sealed partial class Shell {
    internal static void PageFileWindowChecks(string home,Action<bool,string> need) {
        UiContext();
        Motion.Still = true;
        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            shell.current = p.library[0];
            need(shell.locale.Code == code && shell.T("pageFileFailed").Length > 0,code + " language");
            foreach (string viewName in new[]{"library","details"}) {
                shell.page = viewName;
                shell.demoPageFile = DemoPageFileNotice(viewName + "-pagefile-room");
                shell.RenderPage(false);
                need(shell.shownPageFile == PageFileNotice.None && !LogicalTexts(shell.stage).Contains(shell.T("pageFileRestore")),
                    code + " adequate fixed file on " + viewName);
                shell.demoPageFile = DemoPageFileNotice(viewName + "-pagefile");
                shell.playing = true;
                need(shell.ReadPageFileNotice() == PageFileNotice.None,"session already in progress");
                shell.playing = false;
                shell.warmGame = shell.current;
                need(shell.ReadPageFileNotice() == PageFileNotice.None,"preparation in progress");
                shell.warmGame = null;
                shell.RenderPage(false);
                var buttons = Logical(shell.stage).OfType<Button>().ToList();
                var action = buttons.SingleOrDefault(b => NameOf(b) == shell.T("pageFileRestore"));
                var play = buttons.FirstOrDefault(b => b.Style == shell.S("PlayStyle"));
                need(action != null && play != null && buttons.IndexOf(action) < buttons.IndexOf(play),code + " above play on " + viewName);
                var red = Logical(shell.stage).OfType<Border>().FirstOrDefault(b => b.Background == shell.P("Danger")
                    && LogicalTexts(b).Contains(shell.T("commitGateTitle")));
                need(red != null && LogicalTexts(red).Contains(shell.T("commitCloseApps") + " " + shell.T("pageFileConsent"))
                    && Logical(red).Contains(action),code + " red warning with consent");
                action.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                need(!shell.working && shell.shownPageFile == PageFileNotice.Fixed,"inert demo");
                shell.demoPageFile = DemoPageFileNotice("library-pagefile-restart");
                shell.RenderPage(false);
                need(Logical(shell.stage).OfType<Border>().Any(b => b.Background == shell.P("Amber")
                    && LogicalTexts(b).Contains(shell.T("pageFileRestart"))) && !LogicalTexts(shell.stage).Contains(shell.T("pageFileRestore")),
                    code + " restart without action");
                shell.demoPageFile = PageFileNotice.None;
                shell.RenderPage(false);
                need(!LogicalTexts(shell.stage).Contains(shell.T("commitGateTitle")) && !LogicalTexts(shell.stage).Contains(shell.T("pageFileRestart")),
                    code + " managed silently");
            }
        }
    }
}
}
