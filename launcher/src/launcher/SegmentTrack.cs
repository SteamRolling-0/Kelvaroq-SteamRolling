// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed class SegmentTrack : Border {
    internal const string Switch = "KELVAROQ_SEGMENT_EDGE";
    internal static bool Enabled { get { return Product.Enabled(Switch); } }

    protected override Size ArrangeOverride(Size finalSize) {
        Size size = base.ArrangeOverride(finalSize);
        FitRow(size.Width);
        return size;
    }

    internal void FitRow(double width) {
        var row = Child as Panel;
        if (row == null || !UseLayoutRounding) return;
        Rect slot = LayoutInformation.GetLayoutSlot(row);
        double missing = row.DesiredSize.Width - slot.Width;
        if (missing > 0.0001 && missing * VisualTreeHelper.GetDpi(this).DpiScaleX <= 1.0001
            && slot.Right + missing <= width - BorderThickness.Right) {
            slot.Width = row.DesiredSize.Width;
            row.Arrange(slot);
        }
    }
}
}
