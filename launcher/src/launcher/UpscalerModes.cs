// SPDX-License-Identifier: GPL-3.0-or-later
using System.Linq;

namespace Kelvaroq {
internal static class UpscalerModes {
    internal const string Ultra = "ultra_quality";
    internal const int Percent = 77;
    static readonly string[] Named = GraphicsSettings.DlssModes.SelectMany(m =>
        m == "quality" ? new[]{Ultra,m} : new[]{m}).ToArray();

    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_SCALE_ULTRAQ"); } }

    internal static bool Offered(GraphicsSettings g) {
        return Enabled && GraphicsSettings.Upscales(g.Upscaler);
    }

    internal static string[] Choices(GraphicsSettings g) {
        return Offered(g) ? Named : GraphicsSettings.DlssModes;
    }

    internal static string Selected(GraphicsSettings g) {
        return Offered(g) && g.DlssMode == "custom" && g.RenderScale == Percent ? Ultra : g.DlssMode;
    }

    internal static bool Fits(int[] output) {
        return GraphicsSettings.RenderScaleMost(output[0],output[1]) >= Percent;
    }

    internal static void Choose(GraphicsSettings g,string mode) {
        if (mode == Ultra) {
            if (!Offered(g)) return;
            g.DlssMode = "custom";
            g.RenderScale = Percent;
        } else {
            if (mode == "custom" && Offered(g) && g.RenderScale == Percent)
                g.RenderScale = GraphicsSettings.RenderScaleDefault;
            g.DlssMode = mode;
        }
    }
}
}
