// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Windows;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void CheckOpening(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("primaryLauncher: " + detail);
    }

    static Shell OpeningSample(string home) {
        return new Shell(home,new Preferences { onboarded = true, language = "en" },true) {
            Width = 1280, Height = 800, MinWidth = 960, MinHeight = 620
        };
    }

    static string Pixels(Rect bounds) {
        return String.Format(CultureInfo.InvariantCulture,"{0},{1},{2},{3}",bounds.X,bounds.Y,bounds.Width,bounds.Height);
    }

    Rect OpeningLayout(int dpi) {
        double scale = dpi / 96.0;
        view = new Size(Width,Height);
        VisualTreeHelper.SetRootDpi(root,new DpiScale(scale,scale));
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        return new Rect(Left * scale,Top * scale,root.ActualWidth * scale,root.ActualHeight * scale);
    }

    static void CheckDesktop(string home,string name,List<LauncherMonitor> screens,LauncherMonitor main,Rect expected,bool reopen = false) {
        var shell = OpeningSample(home);
        try {
            shell.PrepareOpening(false,PrimaryLauncher,() => screens);
            CheckOpening(shell.WindowStartupLocation == WindowStartupLocation.Manual,name + " missing placement");
            var actual = shell.OpeningLayout(main.Dpi);
            if (reopen) {
                shell.ReopenOn(ReopenTarget("settings","agents"));
                CheckOpening(shell.page == "settings" && shell.section == "agents","page after agent");
                CheckOpening(shell.OpeningLayout(main.Dpi) == actual,"placement changed after agent");
            }
            string line = name + " dpi=" + main.Dpi + " work=" + Pixels(main.Work) + " window=" + Pixels(actual);
            CheckOpening(main.Work.Contains(actual),line + " outside primary");
            CheckOpening(actual == expected && actual.Left + actual.Right == main.Work.Left + main.Work.Right
                && actual.Top + actual.Bottom == main.Work.Top + main.Work.Bottom,line + " center or size");
            CheckOpening(shell.MinWidth <= shell.Width && shell.MinHeight <= shell.Height,line + " minimum size");
            Console.WriteLine("primaryLauncher: " + line);
        } finally { shell.Close(); }
    }

    static void CheckOpeningGuards(string home,LauncherMonitor left) {
        Func<List<LauncherMonitor>> unexpected = delegate { throw new InvalidOperationException("primaryLauncher: unexpected screen query"); };
        var shell = OpeningSample(home);
        try {
            Environment.SetEnvironmentVariable(PrimaryLauncherSwitch,null);
            CheckOpening(PrimaryLauncher,"default");
            Environment.SetEnvironmentVariable(PrimaryLauncherSwitch,"0");
            shell.PrepareOpening(false,PrimaryLauncher,unexpected);
            CheckOpening(!PrimaryLauncher && shell.WindowStartupLocation == WindowStartupLocation.CenterScreen,"mode 0");
            Environment.SetEnvironmentVariable(PrimaryLauncherSwitch,"1");
            shell.PrepareOpening(false,PrimaryLauncher,() => null);
            shell.PrepareOpening(false,PrimaryLauncher,() => new List<LauncherMonitor> { left });
            shell.PrepareOpening(false,PrimaryLauncher,() => new List<LauncherMonitor> { new LauncherMonitor { Primary = true, Work = left.Work } });
            shell.PrepareOpening(false,PrimaryLauncher,() => new List<LauncherMonitor> { new LauncherMonitor { Primary = true, Dpi = 96 } });
            var duplicate = new LauncherMonitor { Primary = true, Work = left.Work, Dpi = 96 };
            shell.PrepareOpening(false,PrimaryLauncher,() => new List<LauncherMonitor> { duplicate,duplicate });
            CheckOpening(shell.WindowStartupLocation == WindowStartupLocation.CenterScreen && Double.IsNaN(shell.Left)
                && Double.IsNaN(shell.Top) && shell.Width == 1280 && shell.Height == 800,"missing work area or primary");
            shell.WindowState = WindowState.Minimized;
            shell.PrepareOpening(false,PrimaryLauncher,unexpected);
            shell.WindowState = WindowState.Normal;
            shell.Left = -1400;
            shell.PrepareOpening(false,PrimaryLauncher,unexpected);
            shell.WindowStartupLocation = WindowStartupLocation.Manual; shell.Top = 75;
            shell.PrepareOpening(false,PrimaryLauncher,unexpected);
            CheckOpening(shell.Left == -1400 && shell.Top == 75,"restored position");
        } finally { shell.Close(); }

        foreach (bool enabled in new[]{false,true}) {
            shell = OpeningSample(home);
            try {
                shell.PrepareOpening(true,enabled,unexpected);
                var placed = shell.OpeningLayout(96);
                shell.FitToWorkArea();
                shell.PrepareOpening(false,enabled,unexpected);
                CheckOpening(!shell.ShowInTaskbar && !shell.ShowActivated && shell.WindowStartupLocation == WindowStartupLocation.Manual
                    && placed == new Rect(-32000,-32000,1280,800) && shell.Left == placed.Left && shell.Top == placed.Top,"off-screen window");
                Console.WriteLine("primaryLauncher: hidden mode=" + (enabled ? "1" : "0") + " window=" + Pixels(placed));
            } finally { shell.Close(); }
        }
    }

    internal static void PrimaryLauncherChecks(string home) {
        UiContext();
        bool still = Motion.Still, quiet = ReopenQuiet;
        string previous = Environment.GetEnvironmentVariable(PrimaryLauncherSwitch);
        string mcp = Environment.GetEnvironmentVariable("KELVAROQ_MCP");
        try {
            Motion.Still = true;
            Environment.SetEnvironmentVariable(PrimaryLauncherSwitch,"1");
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",null);
            var left = new LauncherMonitor { Work = new Rect(-1920,0,1920,1040), Dpi = 96 };
            var main = new LauncherMonitor { Primary = true, Work = new Rect(60,30,2460,1380), Dpi = 96 };
            var right = new LauncherMonitor { Work = new Rect(2560,-240,1920,1040), Dpi = 144 };
            var three = new List<LauncherMonitor> { left,main,right };
            var pointer = new Point(-960,540);
            CheckOpening(three.Find(s => s.Work.Contains(pointer)) == left && !left.Primary,"pointer on left");
            Console.WriteLine("primaryLauncher: pointer=-960,540 left=" + Pixels(left.Work) + " right=" + Pixels(right.Work));
            CheckDesktop(home,"center",three,main,new Rect(650,320,1280,800));
            main.Dpi = 120;
            CheckDesktop(home,"permuted",new List<LauncherMonitor> { right,left,main },main,new Rect(490,220,1600,1000));
            main.Dpi = 144;
            ReopenQuiet = true;
            CheckDesktop(home,"after-agent",three,main,new Rect(330,120,1920,1200),true);
            CheckOpeningGuards(home,left);
            var replacement = new LauncherMonitor { Primary = true, Work = new Rect(0,0,1920,1040), Dpi = 120 };
            CheckDesktop(home,"reconnected",new List<LauncherMonitor> { replacement,right },replacement,new Rect(160,20,1600,1000));
            var small = new LauncherMonitor { Primary = true, Work = new Rect(0,60,1200,840), Dpi = 144 };
            CheckDesktop(home,"single",new List<LauncherMonitor> { small },small,small.Work);
            Console.WriteLine("primaryLauncher: default=1 mode=0 CenterScreen fallback restored minimized PASS");
        } finally {
            Environment.SetEnvironmentVariable(PrimaryLauncherSwitch,previous);
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",mcp);
            Motion.Still = still; ReopenQuiet = quiet;
        }
    }
}
}
