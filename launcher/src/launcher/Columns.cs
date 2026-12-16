// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed class Columns : Panel {
    internal double MinColumn = 560, Gap = 24;
    internal int Max = 3;
    internal const string Card = "card";

    int Count(double width) {
        if (Double.IsInfinity(width) || Double.IsNaN(width) || width <= 0) return 1;
        return Math.Max(1,Math.Min(Max,(int)Math.Floor((width + Gap) / (MinColumn + Gap))));
    }
    static bool Flows(UIElement child) {
        var e = child as FrameworkElement;
        return e != null && (e.Tag as string) == Card;
    }
    static int Shortest(double[] heights) {
        int at = 0;
        for (int i = 1; i < heights.Length; i++) if (heights[i] < heights[at] - 0.5) at = i;
        return at;
    }
    double Lay(double width,bool measure,bool arrange) {
        int n = Count(width);
        bool open = Double.IsInfinity(width) || Double.IsNaN(width);
        double column = open || n == 1 ? width : (width - Gap * (n - 1)) / n;
        var heights = new double[n];
        foreach (UIElement child in InternalChildren) {
            if (Flows(child) && n > 1) {
                if (measure) child.Measure(new Size(column,Double.PositiveInfinity));
                int c = Shortest(heights);
                if (arrange) child.Arrange(new Rect(c * (column + Gap),heights[c],column,child.DesiredSize.Height));
                heights[c] += child.DesiredSize.Height;
            } else {
                if (measure) child.Measure(new Size(width,Double.PositiveInfinity));
                double top = heights.Max();
                if (arrange) child.Arrange(new Rect(0,top,open ? child.DesiredSize.Width : width,child.DesiredSize.Height));
                for (int i = 0; i < n; i++) heights[i] = top + child.DesiredSize.Height;
            }
        }
        return heights.Length == 0 ? 0 : heights.Max();
    }
    double measured = Double.NaN;
    protected override Size MeasureOverride(Size available) {
        measured = available.Width;
        double height = Lay(available.Width,true,false);
        double width = Double.IsInfinity(available.Width) ? InternalChildren.Cast<UIElement>().Select(c => c.DesiredSize.Width).DefaultIfEmpty(0).Max() : available.Width;
        return new Size(width,height);
    }
    protected override Size ArrangeOverride(Size final) {
        Lay(final.Width,Math.Abs(final.Width - measured) > 0.5,true);
        return final;
    }
}
}
