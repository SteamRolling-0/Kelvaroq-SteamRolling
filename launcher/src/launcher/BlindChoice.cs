// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal static class BlindChoice {
    internal enum Vote { Left, Right, None }

    internal static bool Comparable(BenchRecord a,BenchRecord b) {
        if (a == null || b == null || !a.Complete || !b.Complete || a.Folder == null || b.Folder == null) return false;
        if (String.Equals(a.Folder,b.Folder,StringComparison.OrdinalIgnoreCase)) return false;
        string output = a.Setting("resolution");
        return output != null && output == b.Setting("resolution") && RouteOf(a) == RouteOf(b);
    }
    static string RouteOf(BenchRecord r) { return r.Route ?? Benchmark.BuiltinRoute; }

    internal static List<BenchCaptures.Pair> Places(BenchRecord a,List<BenchCaptures.Shot> shotsA,BenchRecord b,List<BenchCaptures.Shot> shotsB) {
        if (!Comparable(a,b) || shotsA == null || shotsB == null) return new List<BenchCaptures.Pair>();
        return BenchCaptures.Pairs(shotsA,shotsB).Where(p => p.A != null && p.B != null && p.A.Hour == p.B.Hour && SameSize(p.A,p.B)).ToList();
    }
    static bool SameSize(BenchCaptures.Shot x,BenchCaptures.Shot y) {
        if (x.Width == 0 || y.Width == 0 || x.Height == 0 || y.Height == 0) return true;
        return x.Width == y.Width && x.Height == y.Height;
    }

    internal sealed class Round {
        internal BenchCaptures.Pair Place;
        internal BenchRecord A, B;
        internal bool AOnLeft;
        internal BenchRecord LeftRun { get { return AOnLeft ? A : B; } }
        internal BenchRecord RightRun { get { return AOnLeft ? B : A; } }
        internal BenchCaptures.Shot LeftShot { get { return AOnLeft ? Place.A : Place.B; } }
        internal BenchCaptures.Shot RightShot { get { return AOnLeft ? Place.B : Place.A; } }
        internal BenchRecord Chosen(Vote vote) { return vote == Vote.Left ? LeftRun : vote == Vote.Right ? RightRun : null; }
    }
    internal static Round Draw(BenchRecord a,BenchRecord b,BenchCaptures.Pair place,Random random) {
        if (random == null) throw new ArgumentNullException("random");
        return new Round { Place = place, A = a, B = b, AOnLeft = random.Next(2) == 0 };
    }
}
}
