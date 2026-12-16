// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void ShapeRowChecks(string home) {
        UiContext();
        const string variable = "KELVAROQ_SHAPE_ROW_MAIN";
        const string untested = "series-s 32:9";
        string saved = Environment.GetEnvironmentVariable(variable);
        const string lines = "KELVAROQ_WIDE_LINES";
        string savedLines = Environment.GetEnvironmentVariable(lines);
        var preferences = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,preferences,true);
        bool verified = OutputShapes.Verified.Remove(untested);
        try {
            Environment.SetEnvironmentVariable(variable,null);
            Environment.SetEnvironmentVariable(lines,"0");
            var g = GraphicsSettings.Defaults();
            g.ConsoleRequest = "series-s";
            g.Resolution = "1920x1080";
            shell.demoGraphics = g;
            shell.current = preferences.library[0];
            shell.page = "details";
            shell.detailsTab = "settings";
            shell.gamePage = 0;
            shell.advancedOpen.Add(0);
            shell.RenderPage(false);

            Action<bool,string> need = (ok,why) => { if (!ok) throw new InvalidOperationException("shapeRow: " + why); };
            string resolution = GameMenu.Label(Setting("resolution"),shell.locale.Code,false);
            string shape = shell.M("menu.shape"), fill = shell.M("panel.aspect");
            Func<string,OptRow> row = name => Logical(shell.sectionHost).OfType<OptRow>().Single(r => NameOf(r) == name);
            Func<string,RadioButton> choice = key => Logical(row(shape)).OfType<RadioButton>()
                .Single(b => b.Content as string == shell.M("menu.shape." + key));
            Func<ComboBox> sizes = () => Logical(row(resolution)).OfType<ComboBox>().Single();
            Func<ComboBox> monitor = () => Logical(row(shell.T("displayMonitor"))).OfType<ComboBox>().Single();
            Action<string,bool,bool> layout = (where,main,filled) => {
                if (shell.lastPageFailure != null) throw new InvalidOperationException("shapeRow: " + where,shell.lastPageFailure);
                var anchor = row(main ? resolution : shell.T("displaySize"));
                var rows = ((Panel)anchor.Parent).Children.OfType<OptRow>().ToList();
                need(rows.IndexOf(row(shape)) == rows.IndexOf(anchor) + 1,where + ": output shape after " + NameOf(anchor));
                int count = Logical(shell.sectionHost).OfType<OptRow>().Count(r => NameOf(r) == fill);
                need(count == (filled ? 1 : 0) && (!filled || rows.IndexOf(row(fill)) == rows.IndexOf(row(shape)) + 1),
                    where + ": fill follows shape only when applicable");
                need(choice("21_9").IsEnabled,where + ": 21:9 available");
                var locked = choice("32_9");
                need(!locked.IsEnabled && ToolTipService.GetShowOnDisabled(locked)
                    && locked.ToolTip as string == GameMenu.Format(shell.M("resolution.untested"),shell.ConsoleName("series-s")),
                    where + ": untested 32:9 names the console");
            };

            need(shell.GameMonitor(g).Width == 3440 && shell.GameMonitor(g).Height == 1440,"wide sample monitor");
            layout("3440x1440",true,true);
            choice("screen").IsChecked = true;
            layout("screen",true,false);
            need(!sizes().IsEnabled && (string)((ComboBoxItem)sizes().SelectedItem).Content == SizeText(new[]{5160,2160}),"screen output");
            choice("21_9").IsChecked = true;
            monitor().SelectedIndex = 1;
            need(shell.GameMonitor(g).Aspect == "16:9" && OutputShapes.ShapeOf(g) == "21:9","21:9 retained on the second monitor");
            layout("16:9 with 21:9",true,true);
            need(!sizes().IsEnabled && (string)((ComboBoxItem)sizes().SelectedItem).Content == SizeText(new[]{5040,2160})
                && g.Resolution == "1920x1080","21:9 output preserves the stored resolution");
            Environment.SetEnvironmentVariable(lines,"1");
            shell.RenderPage(false);
            layout("21:9 with line choices",true,true);
            need(sizes().IsEnabled && sizes().Items.Count > 1,"wide output offers line choices");
            sizes().SelectedIndex = 1;
            need(OutputShapes.LinesOf(g).HasValue && g.Resolution == "1920x1080","line choice keeps the 16:9 resolution");
            need(row(shell.M("menu.wide_ui")) != null && row(shell.M("menu.hdr")) != null,"advanced display controls");
            choice("16_9").IsChecked = true;
            layout("16:9 restored",false,false);
            if (OutputShapes.ChosenSize) {
                need(g.DisplayNumber("width") == 5040 && g.DisplayNumber("height") == 2160 &&
                    (string)((ComboBoxItem)sizes().SelectedItem).Content == SizeText(new[]{5040,2160}),"selected output retained");
                var display = Logical(row(shell.T("displaySize"))).OfType<ComboBox>().Single();
                need(display.SelectedIndex > 0 && (string)display.Items[0] == shell.M("menu.hint.default"),"display size reset available");
                display.SelectedIndex = 0;
                need(g.DisplayValue("width") == null && g.DisplayValue("height") == null &&
                    !OutputShapes.LinesOf(g).HasValue,"default clears the selected output");
            }
            need(g.Resolution == "1920x1080" && sizes().SelectedIndex == Array.IndexOf(GraphicsSettings.Resolutions,g.Resolution),"restored resolution");
            g.SetDisplay("shape",null);
            shell.RenderPage(false);
            layout("16:9 without a shape",false,false);

            Environment.SetEnvironmentVariable(variable,"0");
            choice("21_9").IsChecked = true;
            layout("disabled with 21:9",false,true);
            monitor().SelectedIndex = 0;
            choice("16_9").IsChecked = true;
            layout("disabled on wide monitor",false,true);
            Environment.SetEnvironmentVariable(variable,"1");
            shell.RenderPage(false);
            layout("enabled on wide monitor",true,true);
        } finally {
            if (verified) OutputShapes.Verified.Add(untested);
            Environment.SetEnvironmentVariable(variable,saved);
            Environment.SetEnvironmentVariable(lines,savedLines);
            shell.Close();
        }
        Console.WriteLine("shapeRow: monitor and shape changes, fill, output size, untested choice and switch");
    }
}
}
