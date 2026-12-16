// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal static class Dlss86Checks {
    internal static void Run() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("dlss86: " + what); };
        string saved = Environment.GetEnvironmentVariable(GraphicsSettings.Split8Switch);
        string savedParts = Environment.GetEnvironmentVariable(GraphicsSettings.PartsSwitch);
        try {
            Environment.SetEnvironmentVariable(GraphicsSettings.PartsSwitch,null);
            Environment.SetEnvironmentVariable(GraphicsSettings.Split8Switch,null);
            need(GraphicsSettings.Split8 && GraphicsSettings.MostTiles == 65535 && GraphicsSettings.Tiles(5120,2880) == 57600,"eight parts by default: 65,535 tiles");
            need(GraphicsSettings.RenderScaleMost(5120,2160) == 100 && GraphicsSettings.RenderScaleMost(5120,2880) == 100
                && GraphicsSettings.DlaaOffered(5120,2160) && GraphicsSettings.DlaaOffered(5120,2880),"5120x2160 and 5120x2880 whole, DLAA offered");
            var held = GraphicsSettings.RenderSize(7680,4320,100);
            need(!GraphicsSettings.DlaaOffered(7680,4320) && GraphicsSettings.RenderScaleMost(7680,4320) < 100
                && GraphicsSettings.Tiles(held[0],held[1]) <= 65535,"7680x4320 held within 65,535 tiles (" + held[0] + "x" + held[1] + ")");
            Environment.SetEnvironmentVariable(GraphicsSettings.Split8Switch,"0");
            need(!GraphicsSettings.Split8 && GraphicsSettings.MostTiles == 32767 && GraphicsSettings.RenderScaleMost(5120,2160) == 86
                && !GraphicsSettings.DlaaOffered(5120,2880) && GraphicsSettings.DlaaOffered(3840,2160) && GraphicsSettings.RenderScaleMost(3840,2160) == 100,
                "KELVAROQ_SPLIT8=0: the 45's ceiling (" + GraphicsSettings.MostTiles + ", " + GraphicsSettings.RenderScaleMost(5120,2160) + " % at 5120x2160)");
            Environment.SetEnvironmentVariable(GraphicsSettings.Split8Switch,"1");
            need(GraphicsSettings.Split8 && GraphicsSettings.MostTiles == 65535,"KELVAROQ_SPLIT8=1: eight parts");
            need(GraphicsSettings.PartsTable.Length == 11,"the parts table has its 11 rows (" + GraphicsSettings.PartsTable.Length + ")");
            foreach (string row in GraphicsSettings.PartsTable) {
                string[] c = row.Split('|');
                need(c.Length == 5,"a parts row has five columns: " + row);
                Environment.SetEnvironmentVariable(GraphicsSettings.Split8Switch,c[0] == "-" ? null : c[0]);
                Environment.SetEnvironmentVariable(GraphicsSettings.PartsSwitch,c[1] == "-" ? null : c[1]);
                int[] parts = GraphicsSettings.PartsFor(GraphicsSettings.SwitchValue(GraphicsSettings.Split8Switch),GraphicsSettings.SwitchValue(GraphicsSettings.PartsSwitch));
                long most = long.Parse(c[4],System.Globalization.CultureInfo.InvariantCulture);
                need(parts[0].ToString(System.Globalization.CultureInfo.InvariantCulture) == c[2] && parts[1].ToString(System.Globalization.CultureInfo.InvariantCulture) == c[3],
                    "parts " + parts[0] + "/" + parts[1] + " for " + row);
                need(GraphicsSettings.MostTiles == most && GraphicsSettings.TilesIn(parts[1]) == most,"most tiles " + GraphicsSettings.MostTiles + " for " + row);
                need((most == 32767) == (GraphicsSettings.RenderScaleMost(5120,2160) == 86),"5120x2160 held at 86 % with 32,767 tiles only: " + row);
            }
        } finally {
            Environment.SetEnvironmentVariable(GraphicsSettings.Split8Switch,saved);
            Environment.SetEnvironmentVariable(GraphicsSettings.PartsSwitch,savedParts);
        }
        Console.WriteLine("dlss86: 65,535 tiles in eight parts, 5120x2160 and 5120x2880 whole with DLAA, 7680x4320 held; KELVAROQ_SPLIT8=0 the 45's 32,767 and 86 % at 5120x2160; the parts table's 11 rows");
    }
}
}
