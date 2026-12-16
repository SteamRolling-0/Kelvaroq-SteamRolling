// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void BenchRoutesChecks(string home) {
        UiContext();
        string before = Environment.GetEnvironmentVariable("KELVAROQ_BENCH_ROUTES");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_BENCH_ROUTES",null);
            RouteSettings();
            RouteHistory(home);
            RouteWindow(home);
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_BENCH_ROUTES",before); }
    }
    static void RouteSettings() {
        var weather = Benchmark.Weather;
        var plan = Benchmark.Plan(false,1,weather);
        var env = Benchmark.PassEnvironment(plan,weather);
        var sent = Enumerable.Range(1,plan.Count).Select(i => env["BENCHMARK_P" + i + "_FLIGHT_WEATHER"]).ToList();
        var table = new[] { 0xD61BDE01L,0x7C1C4A13L,0xBB898D2DL,0xD61BDE01L,0x7C1C4A13L }.Select(w => w.ToString()).ToList();
        VerifySuggestion(sent.SequenceEqual(table) && sent.Distinct().Count() == 3,"each zone's weather goes to the plugin as written");
        VerifySuggestion(Enumerable.Range(1,plan.Count).All(i => env["BENCHMARK_P" + i + "_FLIGHT_WEATHER_AFTER_HALF"] == sent[i - 1]),"the weather holds after the half");
        VerifySuggestion(weather.Variant && weather.Zones.Select(z => z.Part).SequenceEqual(Benchmark.Builtin.Zones.Select(z => z.Part)),"the same zones as the built-in route");
        var again = Benchmark.PassEnvironment(Benchmark.Plan(false,1,weather),weather);
        VerifySuggestion(env.Keys.OrderBy(k => k).SequenceEqual(again.Keys.OrderBy(k => k)) && env.All(p => again[p.Key] == p.Value),"the same on every pass");
        var standard = Benchmark.PassEnvironment(Benchmark.Plan(false,1,Benchmark.Builtin),Benchmark.Builtin);
        VerifySuggestion(Enumerable.Range(1,5).All(i => standard["BENCHMARK_P" + i + "_FLIGHT_WEATHER"] == "1632247697" && standard["BENCHMARK_P" + i + "_FLIGHT_WEATHER_AFTER_HALF"] == "0"),"the built-in route stays sunny");
        VerifySuggestion(!Benchmark.Builtin.Variant && Benchmark.Routes().All(r => !r.Variant) && Benchmark.Current.Name != weather.Name,"never the default");
        VerifySuggestion(Benchmark.Offered().Count > 1 && Benchmark.Offered()[0].Name == Benchmark.Current.Name && Benchmark.Offered().Any(r => r == weather),"offered after the default");
        Environment.SetEnvironmentVariable("KELVAROQ_BENCH_ROUTES","0");
        VerifySuggestion(Benchmark.Offered().Count == 1 && Benchmark.Route(weather.Name) == null,"switched off: the default alone");
        Environment.SetEnvironmentVariable("KELVAROQ_BENCH_ROUTES",null);
    }
    static void RouteHistory(string home) {
        var records = new List<BenchRecord>();
        foreach (var route in new[] { Benchmark.Builtin,Benchmark.Weather }) {
            string folder = Directory.CreateDirectory(Path.Combine(home,"routes-" + route.Name)).FullName;
            var plan = Benchmark.Plan(false,1,route);
            Benchmark.SavePlan(folder,plan,0,0,route);
            var shell = new Shell(home,new Preferences { language = "en" },true);
            shell.WriteBenchSettings(shell.prefs.library[0],folder,false,false,null,plan,null,route,0);
            Benchmark.Save(folder,BenchChecks.MeasurePlan(folder,plan,route));
            var record = BenchHistory.Read(folder);
            VerifySuggestion(record != null && record.Route == route.Name,"the run keeps its route's name");
            VerifySuggestion(Benchmark.RouteOf(folder).Name == route.Name && Benchmark.RouteOf(folder).Variant == route.Variant,"the route is read back from the plan");
            records.Add(record);
        }
        VerifySuggestion(records[0].Fingerprint != records[1].Fingerprint,"the variant route has a fingerprint of its own");
        records[1].At = records[0].At.AddMinutes(5);
        VerifySuggestion(BenchHistory.Comparable(new List<BenchRecord> { records[0] },records[1]).Count == 0,"no comparison with the standard route");
        VerifySuggestion(Benchmark.Ranked(records[0].Folder) && !Benchmark.Ranked(records[1].Folder),"only the standard route ranks");
    }
    static void RouteWindow(string home) {
        var shell = new Shell(home,new Preferences { language = "en" },true);
        shell.hardware = Hardware.Sample();
        var game = shell.prefs.library[0];
        shell.Draw(); shell.ShowBenchStart(game,0);
        Func<ComboBox> picker = () => LogicalAll<ComboBox>(shell.overlay).SingleOrDefault(c => NameOf(c) == shell.T("benchRouteChoice"));
        var first = picker();
        VerifySuggestion(first != null && first.Items.Count == 3 && first.SelectedIndex == 0,"route choice, the default first");
        first.SelectedIndex = 2;
        var weather = picker();
        VerifySuggestion(weather != null && weather.SelectedIndex == 2 && Benchmark.Weather.Zones.Length == 5,"the variant route chosen");
        var texts = LogicalAll<TextBlock>(shell.overlay).Select(t => t.Text).ToList();
        VerifySuggestion(texts.Contains(shell.T("benchByWeather",5)),"its credit line");
        VerifySuggestion(Equals(weather.SelectedItem,shell.T("benchRouteWeather")),"its name in the choice");
        var zones = LogicalAll<ComboBox>(shell.overlay).Single(c => NameOf(c) == shell.T("benchZoneChoice"));
        VerifySuggestion(zones.Items.Count == 6,"zones of the chosen route");
        foreach (var b in LogicalAll<Button>(shell.overlay)) if (NameOf(b) == shell.T("cancel")) b.RaiseEvent(new System.Windows.RoutedEventArgs(Button.ClickEvent));
        shell.ShowBenchStart(game,0);
        VerifySuggestion(picker().SelectedIndex == 0,"the choice lasts one window");
        Environment.SetEnvironmentVariable("KELVAROQ_BENCH_ROUTES","0");
        shell.Draw(); shell.ShowBenchStart(game,0);
        VerifySuggestion(picker() == null,"switched off: the window of test.38");
    }
}
}
