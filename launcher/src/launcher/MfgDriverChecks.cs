// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string MfgDriverShot = "settings-hardware-mfg";
    bool mfgDriverPreview;

    static void SetMfgLaptop(Gpu gpu) {
        gpu.name = "NVIDIA GeForce RTX 5070 Ti Laptop GPU";
        gpu.driver = "32.0.15.7215";
        gpu.driver_date = null;
    }

    void CheckMfgCapture() {
        var message = LogicalAll<TextBlock>(root).Single(t => t.Text == T("adviceMfgDriver","572.16"));
        var version = LogicalAll<TextBlock>(root).Single(t => t.Text == "572.15");
        ScrollToShow(message);
        var row = (FrameworkElement)message.Parent;
        if (LogicalAll<Button>(row).Any() || Overflows(row).Any()) throw new InvalidOperationException("Driver row overflow");
        foreach (var item in new FrameworkElement[]{version,message}) {
            var box = item.TransformToAncestor(root).TransformBounds(new Rect(item.RenderSize));
            if (!VisibleInLayout(item) || box.Width <= 0 || box.Height <= 0 || !new Rect(view).Contains(box))
                throw new InvalidOperationException("Driver advice outside capture");
        }
    }

    internal static void MfgDriverChecks(string home) {
        var pc = Hardware.Sample();
        var gpu = pc.Preferred;
        SetMfgLaptop(gpu);
        var today = new DateTime(2026,12,1);
        var en = new Locale("en");
        Func<Locale,HardwareCheck> check = l => Requirements.Checks(pc,l,today,100L << 30,@"D:\cache",n => n.ToString(),null)
            .Single(c => c.Key == "driver");
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("mfgDriver: " + what); };
        foreach (var code in Locale.Codes) {
            var l = new Locale(code);
            var row = check(l);
            need(row.State == CheckState.Warn && row.Value == "572.15" && row.Advice == l.T("adviceMfgDriver","572.16")
                && row.Advice.Contains("×3/×4") && row.Advice.Contains("572.16"),"below minimum");
            need(row.Advice.Contains("NVIDIA"),code);
        }
        UiContext();
        var shell = new Shell(home,new Preferences { language = "en" },true);
        var rows = new StackPanel();
        shell.CheckRows(rows,new[]{check(en)});
        need(LogicalTexts(rows).Contains(shell.T("adviceMfgDriver","572.16")),"the advice shown");
        need(!LogicalAll<Button>(rows).Any(),"no link to a website");

        foreach (var version in new[]{"32.0.15.7216","572.16","32.0.16.105","0.0.0.0","unknown","572.1"}) {
            gpu.driver = version;
            var row = check(en);
            need(row.State == CheckState.Ok && row.Advice == null,version);
        }
        gpu.driver = null;
        need(check(en).State == CheckState.Unknown,"unread");
        gpu.driver = "571.05";
        gpu.name = "NVIDIA GeForce RTX 4070 Laptop GPU";
        need(check(en).State == CheckState.Ok,"RTX 40");
        SetMfgLaptop(gpu);
        gpu.driver_date = "2024-01-10";
        need(check(en).Advice == en.T("adviceMfgDriver","572.16"),"priority over age");
        Environment.SetEnvironmentVariable(Requirements.MfgDriverSwitch,"0");
        var old = check(en);
        need(old.State == CheckState.Warn && old.Advice == en.T("adviceDriverOld",new DateTime(2024,1,10).ToString("Y",en.Culture)),"age fallback");
        gpu.driver_date = null;
        need(check(en).State == CheckState.Ok,"switch off");
        Console.WriteLine("mfgDriver: 572.15 / 572.16, RTX 40, advice without a link and rollback OK, " + Locale.Codes.Length + " languages");
    }
}
}
