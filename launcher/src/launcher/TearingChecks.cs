// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void TearingChecks(string root) {
        const string sync = "KELVAROQ_TEARING_SYNC", offer = "KELVAROQ_DISPLAY_TEARING", force = "KELVAROQ_PRESENT_TEARING";
        string oldSync = Environment.GetEnvironmentVariable(sync), oldOffer = Environment.GetEnvironmentVariable(offer),
            oldForce = Environment.GetEnvironmentVariable(force);
        Action<bool,string> need = (ok,why) => { if (!ok) throw new InvalidOperationException("tearing: " + why); };
        string dir = Path.Combine(root,"tearing");
        Directory.CreateDirectory(dir);
        try {
            Environment.SetEnvironmentVariable(sync,null);
            Environment.SetEnvironmentVariable(offer,null);
            Environment.SetEnvironmentVariable(force,null);
            var g = GraphicsSettings.Defaults();
            g.AllowTearing(false);
            g.DisplayDefaults(true);
            need(!g.TearingAllowed,"display recommendations must preserve OFF");
            Environment.SetEnvironmentVariable(sync,"0");
            g.DisplayDefaults(false);
            need(g.TearingAllowed,"legacy display recommendations");
            Environment.SetEnvironmentVariable(sync,null);

            string path = GraphicsSettings.PathIn(dir);
            foreach (string mode in GraphicsSettings.DisplayModes)
            foreach (string generation in new[]{"off","2x"})
            foreach (int cap in new[]{0,60})
            foreach (bool allowed in new[]{false,true}) {
                g.SetDisplay("mode",mode);
                g.FrameGeneration = generation;
                g.Cap = cap;
                g.Reflex = generation == "off" ? "off" : "on";
                g.AntiLag = cap != 0;
                g.AllowTearing(allowed);
                g.Save(dir,"launcher");
                var start = new ProcessStartInfo { UseShellExecute = false };
                g.Apply(start,path);
                string file = start.EnvironmentVariables["KELVAROQ_GRAPHICS_FILE"];
                need(file == path && start.EnvironmentVariables[force] == null,"shared path without override");
                var disk = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
                var display = (Dictionary<string,object>)disk["display"];
                need(allowed ? !display.ContainsKey("tearing") : Object.Equals(display["tearing"],false),"boolean OFF or implicit ON");
                g = GraphicsSettings.LoadFile(file);
                need(g.TearingAllowed == allowed && Object.Equals(g.DisplayValue("mode"),mode),"mode and tearing");
                need(g.FrameGeneration == generation && g.Cap == cap && g.AntiLag == (cap != 0),"pacing settings");
                need(g.Reflex == (generation == "off" ? "off" : "on"),"Reflex setting");
            }

            var menu = GraphicsSettings.Load(dir);
            menu.SetDisplay("tearing",false);
            menu.Save(dir,"engine");
            g.SetDisplay("mode","windowed");
            g.Save(dir,"launcher");
            need(!GraphicsSettings.Load(dir).TearingAllowed,"a concurrent menu edit survives");

            UiContext();
            Motion.Still = true;
            foreach (string code in Locale.Codes) {
                string home = Directory.CreateDirectory(Path.Combine(dir,code)).FullName;
                var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
                need(shell.locale.Code == code,"display language");
                var settings = GraphicsSettings.Defaults();
                Func<CheckBox> toggle = () => {
                    var panel = new StackPanel();
                    shell.DisplayRows(panel,settings,true,null);
                    return Logical(panel).OfType<CheckBox>().SingleOrDefault(c => NameOf(c) == shell.T("displayTearing"));
                };
                Environment.SetEnvironmentVariable(offer,null);
                Environment.SetEnvironmentVariable(force,null);
                foreach (bool allowed in new[]{false,true}) {
                    var box = toggle();
                    need(box != null && box.IsEnabled && box.IsChecked == !allowed,"display switch before click");
                    box.IsChecked = allowed;
                    box.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                    need(settings.TearingAllowed == allowed && toggle().IsChecked == allowed,"display switch after click");
                }
                foreach (string forced in new[]{"0","1"}) {
                    Environment.SetEnvironmentVariable(force,forced);
                    var box = toggle();
                    need(!box.IsEnabled && box.IsChecked == (forced == "1") && settings.TearingAllowed,"locked override");
                }
                Environment.SetEnvironmentVariable(offer," 0 ");
                need(toggle() == null,"hidden switch");
            }
        } finally {
            Environment.SetEnvironmentVariable(force,oldForce);
            Environment.SetEnvironmentVariable(offer,oldOffer);
            Environment.SetEnvironmentVariable(sync,oldSync);
        }
        Console.WriteLine("tearing: display defaults, 24 launch configurations and seven languages checked");
    }
}
}
