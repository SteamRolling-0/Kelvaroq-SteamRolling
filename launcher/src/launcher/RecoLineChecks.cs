// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void RecoLineFitChecks(string home) {
        UiContext();
        Motion.Still = true;
        var problems = new List<string>();
        int lines = 0;
        foreach (string code in Locale.Codes)
            foreach (var size in new[]{ new Size(1280,800), new Size(853,533) }) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                shell.hardware = Hardware.Sample();
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings";
                shell.demoGraphics = GraphicsSettings.Defaults();
                shell.view = size; shell.Draw();
                string apply = shell.T("recoApply") + ": ";
                for (int tab = 0; tab < GameMenu.Tabs.Length; tab++) {
                    shell.gamePage = tab; shell.advancedOpen.Add(tab);
                    shell.RenderPage(false);
                    for (int pass = 0; pass < 2; pass++) { shell.root.Measure(size); shell.root.Arrange(new Rect(size)); shell.root.UpdateLayout(); }
                    string where = code + " " + size.Width + "x" + size.Height + " category " + tab;
                    if (shell.lastPageFailure != null) { problems.Add(where + ": " + shell.lastPageFailure.Message); continue; }
                    foreach (var button in Below<Button>(shell.sectionHost).Where(b => NameOf(b).StartsWith(apply,StringComparison.Ordinal) && VisibleInLayout(b))) {
                        var line = VisualTreeHelper.GetParent(button) as Panel;
                        DependencyObject up = line;
                        while (up != null && !(up is OptRow)) up = VisualTreeHelper.GetParent(up);
                        var row = up as OptRow;
                        if (line == null || row == null || row.Children.Count == 0) { problems.Add(where + ": " + NameOf(button) + " outside a setting's row"); continue; }
                        var column = (FrameworkElement)row.Children[0];
                        Func<FrameworkElement,Rect> at = e => e.TransformToAncestor(shell.root).TransformBounds(new Rect(e.RenderSize));
                        var inside = at(column);
                        lines++;
                        foreach (var part in line.Children.OfType<FrameworkElement>()) {
                            var r = at(part);
                            bool whole = r.Left >= inside.Left - 0.5 && r.Right <= inside.Right + 0.5
                                && part.ActualWidth + part.Margin.Left + part.Margin.Right + 0.5 >= part.DesiredSize.Width;
                            if (!whole) problems.Add(where + ": " + NameOf(button) + " › " + (part is Button ? "Apply" : "value") + " at " + Math.Round(r.Left) + ".." + Math.Round(r.Right)
                                + " in its column " + Math.Round(inside.Left) + ".." + Math.Round(inside.Right));
                        }
                    }
                }
            }
        if (lines == 0) problems.Add("no recommendation line measured");
        if (problems.Count > 0) throw new InvalidOperationException("recoLineFit: " + problems.Count + " problem(s): " + String.Join(" | ",problems.Take(10)));
        Console.WriteLine("recoLineFit: " + lines + " recommendation lines whole inside their column, every category, 2 sizes, " + Locale.Codes.Length + " languages");
    }
}
}
