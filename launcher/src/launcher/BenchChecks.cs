// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class BenchChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("benchmark: " + what); }
    const long Hz = 10000000;
    sealed class StandIn {
        internal readonly string Folder;
        readonly StringBuilder events = new StringBuilder(), presents = new StringBuilder();
        internal long Now = 1000L * Hz;
        internal Func<int,double> GpuBusy, CpuBusy;
        int realFrames;
        internal StandIn(string folder) { Folder = folder; Directory.CreateDirectory(folder); }
        internal void Event(string kind,string name,double[] at = null) {
            string p = at == null ? "[0.0,0.0,0.0]" : "[" + String.Join(",",at.Select(v => v.ToString("0.0000",CultureInfo.InvariantCulture))) + "]";
            events.Append("{\"event\":\"" + kind + "\",\"name\":\"" + name + "\",\"qpc_ticks\":" + Now + ",\"qpc_hz\":" + Hz + ",\"position\":" + p + ",\"yaw_deg\":0.000,\"hour\":12}\n");
        }
        internal int Frames(double seconds,double ms,string chain = "0000020000000001",bool generating = false) {
            long step = (long)(ms * Hz / 1000), end = Now + (long)(seconds * Hz); int n = 0;
            while (Now + step <= end) {
                Now += step; presents.Append(Now + "," + Hz + "," + chain + ",0").Append(BusyColumns(realFrames++)).Append('\n'); n++;
                if (generating) presents.Append((Now + step / 2) + "," + Hz + "," + chain + ",1").Append(GpuBusy != null ? ",," : "").Append('\n');
            }
            return n;
        }
        string BusyColumns(int k) {
            if (GpuBusy == null) return "";
            Func<Func<int,double>,string> one = f => f == null ? "" : f(k).ToString("0.###",CultureInfo.InvariantCulture);
            return "," + one(GpuBusy) + "," + one(CpuBusy);
        }
        internal void Gap(double ms) { Now += (long)(ms * Hz / 1000); }
        internal void Write() {
            File.WriteAllText(Path.Combine(Folder,"scenario.jsonl"),events.ToString());
            File.WriteAllText(Path.Combine(Folder,"presents.csv"),"qpc_ticks,qpc_hz,swap_chain,generated" + (GpuBusy != null ? ",gpu_busy_ms,cpu_busy_ms" : "") + "\n" + presents);
        }
    }
    static double[] Start(int zone,BenchRoute route = null) { return Benchmark.Point((route ?? Benchmark.Builtin).Zones[zone - 1].Start); }
    static void Pass(StandIn r,int pass,int zone,double ms,double freezeAt = 0,double freezeMs = 0,bool generating = false,BenchRoute route = null) {
        r.Event("pass",pass.ToString(CultureInfo.InvariantCulture)); r.Event("setup","teleport",Start(zone,route));
        r.Frames(14,ms); r.Event("phase","warmup",Start(zone,route)); r.Frames(14,ms);
        r.Event("phase","flight",Start(zone,route));
        double quarter = (route ?? Benchmark.Builtin).Zones[zone - 1].Seconds / 4.0, flown = 0;
        string[] marks = { "quarter", "half", "three_quarters" };
        for (int q = 0; q < 4; q++) {
            double left = quarter;
            if (freezeMs > 0 && freezeAt >= flown && freezeAt < flown + quarter) {
                r.Frames(freezeAt - flown,ms,generating: generating); r.Gap(freezeMs); left = quarter - (freezeAt - flown) - freezeMs / 1000;
            }
            r.Frames(left,ms,generating: generating); flown += quarter;
            if (q < 3) r.Event("checkpoint",marks[q]); else r.Event("finish","flyover");
        }
    }
    internal static Benchmark.Result MeasurePlan(string folder,List<BenchPass> plan,BenchRoute route) {
        var run = new StandIn(folder);
        run.Frames(20,40); run.Event("anchor","player");
        for (int i = 0; i < plan.Count; i++) Pass(run,i + 1,plan[i].Zone,25,route: route);
        run.Event("finish","session"); run.Write();
        return Benchmark.Compute(folder);
    }
    internal static void Run(string root) {
        var before = Benchmark.RouteForTests;
        Benchmark.RouteForTests = Benchmark.Builtin;
        try { OnBuiltin(root); } finally { Benchmark.RouteForTests = before; }
    }
    static void OnBuiltin(string root) {
        var warm = Benchmark.Plan(true);
        Need(warm.Count == 10 && warm.Take(5).All(p => p.Warmup) && warm.Skip(5).All(p => !p.Warmup) && warm.Skip(5).Select(p => p.Zone).SequenceEqual(new[]{1,2,3,4,5}),"plan");
        var env = Benchmark.PassEnvironment(warm);
        Need(env["BENCHMARK_PASS_COUNT"] == "10" && env["BENCHMARK_P1_FLIGHT_START"] == Benchmark.Builtin.Zones[0].Start && env["BENCHMARK_P6_FLIGHT_START"] == Benchmark.Builtin.Zones[0].Start
            && env["BENCHMARK_P10_SCENARIO_SECONDS"] == "60" && env["BENCHMARK_P4_SCENARIO_SECONDS"] == "51" && env["BENCHMARK_P9_FLIGHT_HOUR_AFTER_HALF"] == "22","pass environment");
        Need(Benchmark.PassEnvironment()["BENCHMARK_PASS_COUNT"] == "5" && !Benchmark.PassEnvironment().Keys.Any(k => k.StartsWith("BENCHMARK_P6_")),"the five passes");
        Need(Benchmark.ZoneAt(Start(3)) == 3 && Benchmark.ZoneAt(new[]{ 0.0, 0.0, 0.0 }) == 0,"zone by position");
        var ours = new Benchmark.Timing();
        double whole = Benchmark.Estimate(Benchmark.Plan(false),ours);
        Need(Math.Abs(whole - (84 + 5 * 20.6 + 291 + Benchmark.ExitGraceSeconds)) < 1e-9 && Math.Abs(Benchmark.Estimate(warm,ours) - whole - (5 * 20.6 + 291)) < 1e-9,"duration: " + whole);
        Need(Math.Abs(Benchmark.Estimate(new List<BenchPass> { new BenchPass { Zone = 4 } },ours) - (84 + 20.6 + 51 + Benchmark.ExitGraceSeconds)) < 1e-9,"one zone");
        string none = Path.Combine(root,"no-plan"); Directory.CreateDirectory(none);
        Need(Benchmark.ReadPlan(none).Count == 5 && Benchmark.ReadPlan(none).All(p => !p.Warmup),"no plan file: the five zones");

        var a = new StandIn(Path.Combine(root,"short"));
        var plan = new List<BenchPass> { new BenchPass { Zone = 2, Warmup = true }, new BenchPass { Zone = 2 }, new BenchPass { Zone = 4 } };
        Benchmark.SavePlan(a.Folder,plan);
        Need(Benchmark.ReadPlan(a.Folder).Select(p => p.Zone + (p.Warmup ? "w" : "")).SequenceEqual(new[]{"2w","2","4"}),"plan read back");
        a.Frames(30,40); a.Event("anchor","player");
        Pass(a,1,2,20);
        Pass(a,2,2,25,20,1500);
        Pass(a,3,4,30);
        a.Event("finish","session"); a.Write();
        var r = Benchmark.Compute(a.Folder);
        Need(r.Status == "complete" && r.Failure == null && r.Warm && r.Measured == 2,"short run complete: " + r.Status + " " + r.Failure);
        Need(r.Zones[0] == null && r.Zones[2] == null && r.Zones[4] == null && r.Zones[1] != null && r.Zones[3] != null,"only zones 2 and 4");
        var z2 = r.Zones[1];
        Need(z2.Over100 == 1 && Math.Abs(z2.Worst - 1525) < 1 && Math.Abs(z2.P50 - 25) < 0.01,"zone 2: one freeze (" + z2.Over100 + ", " + z2.Worst + ")");
        Need(Math.Abs(r.Zones[3].Fps - 1000.0 / 30) < 0.05 && r.Zones[3].Over100 == 0,"zone 4 at 30 ms");
        Need(r.Overall.Samples == z2.Samples + r.Zones[3].Samples && r.Overall.P50 >= 25,"overall: the measured zones only (" + r.Overall.Samples + ")");
        Need(r.FpsOfZones.HasValue && Math.Abs(r.FpsOfZones.Value - (z2.Fps + r.Zones[3].Fps) / 2) < 1e-9,"the mean of the planned zones");
        double sum = z2.Samples * 1000.0 / z2.Fps + r.Zones[3].Samples * 1000.0 / r.Zones[3].Fps;
        Need(Math.Abs(r.Overall.Fps - 1000.0 * r.Overall.Samples / sum) < 1e-6,"fps_mean = 1000 × n / sum");
        long endNs = a.Now * (1000000000L / Hz) + 5000000000L;
        Benchmark.SaveTime(a.Folder,1000L * 1000000000L,ours,endNs);
        r = Benchmark.Compute(a.Folder);
        Need(r.Load.HasValue && Math.Abs(r.Load.Value - 30) < 0.05 && r.PassTime.HasValue && Math.Abs(r.PassTime.Value - 28) < 0.05 && r.Exit.HasValue && Math.Abs(r.Exit.Value - 5) < 1e-6
            && r.Duration.HasValue && Math.Abs(r.Duration.Value - (endNs / 1e9 - 1000)) < 1e-6,"real times (" + r.Load + ", " + r.PassTime + ", " + r.Exit + ", " + r.Duration + ")");
        var ev0 = Benchmark.Events(a.Folder);
        var none0 = new List<Benchmark.Event>();
        Need(Math.Abs(Benchmark.SecondsLeft(none0,1000000000000L,plan,ours,1000000000000L).Value - (84 + 3 * 20.6 + 60 + 60 + 51)) < 1e-6,"time left at the start");
        Need(Math.Abs(Benchmark.SecondsLeft(none0,1000000000000L + 100000000000L,plan,ours,1000000000000L).Value - (3 * 20.6 + 171)) < 1e-6,"the load longer than told: no negative");
        Need(!Benchmark.SecondsLeft(none0,0,plan,ours,0).HasValue,"no start: no time");
        var upTo = ev0.TakeWhile(e => !(e.Kind == "phase" && e.Name == "flight")).ToList();
        long passNs = upTo.Last(e => e.Kind == "pass").Ns;
        Need(Math.Abs(Benchmark.SecondsLeft(upTo,passNs + 5000000000L,plan,ours,1000000000000L).Value - ((20.6 - 5) + 60 + 20.6 + 60 + 20.6 + 51)) < 1e-6,"time left in a pass");
        var flying = ev0.Take(ev0.FindIndex(e => e.Kind == "phase" && e.Name == "flight") + 1).ToList();
        Need(Math.Abs(Benchmark.SecondsLeft(flying,flying.Last().Ns + 10000000000L,plan,ours,1000000000000L).Value - (50 + 20.6 + 60 + 20.6 + 51)) < 1e-6,"time left in a flight");
        Need(Benchmark.SecondsLeft(ev0,endNs,plan,ours,1000000000000L) == 0,"time left at the end");
        Benchmark.Save(a.Folder,r);
        var saved = Benchmark.ReadJson(Path.Combine(a.Folder,"results.json"));
        Need((int)saved["version"] == 2 && (string)saved["status"] == "complete" && (bool)saved["warmup_pass"] && saved["failure"] == null,"results.json");
        var frames = File.ReadAllLines(Path.Combine(a.Folder,"frames.csv"));
        Need(frames[0] == "elapsed_seconds,qpc_ticks,qpc_hz,swap_chain,frametime_ms,pass,phase,generated" && frames.Any(l => l.EndsWith(",1,flight_1,0")) && frames.Any(l => l.EndsWith(",3,flight_4,0")),"frames.csv");
        Need(File.ReadAllLines(Path.Combine(a.Folder,"summary.csv")).Length == 7,"summary.csv");
        var moved = new List<BenchPass> { new BenchPass { Zone = 3, Warmup = true }, new BenchPass { Zone = 3 }, new BenchPass { Zone = 4 } };
        Benchmark.SavePlan(a.Folder,moved);
        r = Benchmark.Compute(a.Folder);
        Need(r.Zones[1] != null && r.Zones[2] == null && r.Status != "complete","the zone by the teleport: " + r.Status);

        var b = new StandIn(Path.Combine(root,"freeze"));
        Benchmark.SavePlan(b.Folder,Benchmark.Plan(false));
        b.Frames(20,40); b.Event("anchor","player");
        b.Event("pass","1"); b.Event("setup","teleport",Start(1)); b.Frames(14,25); b.Event("phase","warmup"); b.Frames(14,25);
        b.Event("phase","flight",Start(1)); b.Frames(15,25); b.Event("checkpoint","quarter"); b.Frames(15,25); b.Event("checkpoint","half");
        b.Gap(1400); b.Frames(1,25); b.Event("error","actor_camera_or_route_unverified"); b.Write();
        r = Benchmark.Compute(b.Folder);
        Need(r.Status == "failed" && r.Failure == "plugin" && r.FailureCause == "actor_camera_or_route_unverified" && r.FailureZone == 1 && r.FailurePass == 1 && !r.FailureWarm,"plugin error");
        Need(r.FreezeMs.HasValue && Math.Abs(r.FreezeMs.Value - 1425) < 1 && r.FreezeAt.HasValue && Math.Abs(r.FreezeAt.Value - 30) < 0.1 && r.FailureSeconds.HasValue && r.FailureSeconds.Value > 31,"the freeze before it (" + r.FreezeMs + ")");
        Need(r.Overall == null,"no figures from the stopped flight");
        Benchmark.Save(b.Folder,r);
        var stopped = Benchmark.ReadJson(Path.Combine(b.Folder,"results.json"));
        var failed = stopped["failure"] as Dictionary<string,object>;
        Need(failed != null && (string)failed["code"] == "scenario_error" && (string)failed["cause"] == "actor_camera_or_route_unverified"
            && (string)stopped["virage_commit"] == Benchmark.VirageCommit,"results.json of a stopped run");
        File.WriteAllText(Path.Combine(b.Folder,"results.json"),File.ReadAllText(Path.Combine(b.Folder,"results.json")).Replace(Benchmark.VirageCommit,"07d37b49f180ba9d74bdbab68c2291c10b0c410a"));
        Benchmark.Save(b.Folder,Benchmark.Compute(b.Folder),"0.3.1-test.15");
        stopped = Benchmark.ReadJson(Path.Combine(b.Folder,"results.json"));
        Need((string)stopped["virage_commit"] == "07d37b49f180ba9d74bdbab68c2291c10b0c410a" && (string)stopped["launcher"] == "0.3.1-test.15","computed again: its commit kept");

        var c = new StandIn(Path.Combine(root,"stalled"));
        c.Frames(20,40); c.Event("anchor","player"); Pass(c,1,1,25); c.Event("pass","2"); c.Event("setup","teleport",Start(2)); c.Write();
        Benchmark.SaveEnding(c.Folder,new Benchmark.Ending { Kind = "stalled", Detail = "warmup" });
        r = Benchmark.Compute(c.Folder);
        Need(r.Status == "failed" && r.Failure == "stalled" && r.FailureDetail == "warmup" && r.FailureZone == 2 && r.Zones[0] != null,"stalled: " + r.Status + " " + r.Failure + " " + r.FailureZone);
        Benchmark.SaveEnding(c.Folder,new Benchmark.Ending { Kind = "cancelled" });
        r = Benchmark.Compute(c.Folder);
        Need(r.Status == "incomplete" && r.Failure == "cancelled","cancelled");
        File.Delete(Path.Combine(c.Folder,Benchmark.EndFile));
        r = Benchmark.Compute(c.Folder);
        Need(r.Status == "incomplete" && r.Failure == null,"no ending: incomplete");

        var d = new StandIn(Path.Combine(root,"timing"));
        Benchmark.SavePlan(d.Folder,new List<BenchPass> { new BenchPass { Zone = 5 } });
        d.Frames(20,40); d.Event("anchor","player");
        d.Event("pass","1"); d.Event("setup","teleport",Start(5)); d.Frames(28,25); d.Event("phase","flight");
        d.Frames(17,25,generating: true); d.Event("checkpoint","quarter"); d.Frames(15,25,generating: true); d.Event("checkpoint","half");
        d.Frames(13,25,generating: true); d.Event("checkpoint","three_quarters"); d.Frames(15,25,generating: true); d.Event("finish","flyover"); d.Event("finish","session"); d.Write();
        r = Benchmark.Compute(d.Folder);
        Need(r.Status == "failed" && r.Failure == "timing" && r.FailureZone == 5,"quarter timing: " + r.Status + " " + r.Failure);
        Need(r.Zones[4] != null && Math.Abs(r.Zones[4].P50 - 25) < 0.01 && r.Zones[4].Generated.HasValue && Math.Abs(r.Zones[4].Generated.Value - 40) < 0.5 && Math.Abs(r.Zones[4].Displayed.Value - 80) < 1,"generated apart");

        var probe = new StringBuilder("qpc_ns,driver_cores,background_cpu\n");
        var ev = Benchmark.Events(a.Folder);
        long flight = ev.Where(e => e.Kind == "phase" && e.Name == "flight").Select(e => e.Ns).Skip(1).First();
        probe.Append(flight + 5000000000L).Append(",1.200,30.0\n").Append(flight + 10000000000L).Append(",0.800,10.0\n").Append(ev[0].Ns).Append(",9.000,90.0\n");
        File.WriteAllText(Path.Combine(a.Folder,Benchmark.ProbeFile),probe.ToString());
        Benchmark.SavePlan(a.Folder,plan);
        r = Benchmark.Compute(a.Folder);
        Need(r.Zones[1].DriverCores.HasValue && Math.Abs(r.Zones[1].DriverCores.Value - 1.0) < 1e-9 && Math.Abs(r.Zones[1].BackgroundCpu.Value - 20) < 1e-9 && Benchmark.Quiet(r.Overall) == false,"probe");

        string runs = Path.Combine(root,"benchmarks");
        Func<string,DateTime,double,string,string> make = (name,at,fps,console) => {
            string f = Path.Combine(runs,name); Directory.CreateDirectory(f);
            File.WriteAllText(Path.Combine(f,Benchmark.SettingsFile),Files.Json.Serialize(new Dictionary<string,object> { {"started_utc",at.ToString("o",CultureInfo.InvariantCulture)}, {"console",console},
                {"upscaler","dlss"}, {"upscaler_mode","performance"}, {"frame_generation","off"}, {"pure",false}, {"save","bundled"}, {"gpu","Card A"}, {"gpu_driver","1.2"} }));
            var s = new Benchmark.Result { Status = "complete", Warm = true, Overall = new Benchmark.Stats { Samples = 100, Fps = fps, P50 = 25, P95 = 30, P99 = 35, Worst = 120, Over100 = 1 } };
            for (int i = 0; i < 5; i++) s.Zones.Add(new Benchmark.Stats { Samples = 20, Fps = fps, P50 = 25, P95 = 30, P99 = 35, Worst = 50 });
            Benchmark.Save(f,s);
            return f;
        };
        var t0 = new DateTime(2026,12,7,8,0,0,DateTimeKind.Utc);
        make("20261207-080000",t0,40.0,"series-x"); make("20261207-090000",t0.AddHours(1),41.0,"series-s"); string last = make("20261207-100000",t0.AddHours(2),41.6,"series-x");
        var all = BenchHistory.Load(runs);
        var current = all.First(h => h.Folder == last);
        var comparable = BenchHistory.Comparable(all,current);
        Need(all.Count == 3 && comparable.Count == 1 && Math.Abs(comparable[0].Fps.Value - 40) < 1e-9,"comparable runs");
        Need(Math.Abs(BenchHistory.Change(comparable[0].Fps.Value,current.Fps.Value) - 4.0) < 1e-9,"+4 %");
        var lastRun = BenchHistory.LastComplete(all,current);
        Need(lastRun.Setting("console") == "series-s" && BenchHistory.Differences(current,lastRun).SequenceEqual(new[]{"console"}),"what differs");
        Need(BenchHistory.Spread(new[]{ current }.Concat(comparable)).HasValue && BenchHistory.Csv(all).Split('\n').Length == 5,"spread and export");
        Need(BenchHistory.Timing(all).Runs == 0 && BenchHistory.Timing(all).Load == Benchmark.LoadSeconds,"no times: ours");
        all[0].Load = 70; all[1].Load = 60; all[2].Load = 95; all[0].PassTime = 19; all[0].Exit = 3;
        var mine = BenchHistory.Timing(all);
        Need(mine.Runs == 3 && mine.Load == 70 && mine.Pass == 19 && mine.Exit == 3 && Benchmark.Estimate(Benchmark.Plan(false),mine) < whole,"this PC's times");
        Need(Benchmark.StopKind("player_or_scene_unavailable",false) == "start" && Benchmark.StopKind("actor_camera_or_route_unverified",true) == "flight"
            && Benchmark.StopKind("camera_not_following_player",false) == "start" && Benchmark.StopKind("SET_CLOCK_TIME",false) == "setup"
            && Benchmark.StopKind("invalid_pass_count",false) == "setup" && Benchmark.StopKind("something_new",true) == "unknown"
            && Benchmark.StopKind("actor_in_vehicle_or_unavailable",true) == "flight" && Benchmark.StopKind("actor_telemetry_unavailable",false) == "setup","stop codes");
        Func<string,bool,string> said = (code,aloft) => string.Join("|",Benchmark.StopText(code,aloft));
        Need(said("flight_position_mismatch",true) == "benchStop_flight_position_mismatch|benchAdvice_slow"
            && said("actor_camera_or_route_unverified",true) == "benchStop_actor_camera_or_route_unverified|benchAdvice_slow"
            && said("post_physics_move_not_scheduled",true) == "benchStop_post_physics_move_not_scheduled|benchAdvice_slow"
            && said("camera_not_following_player",false) == "benchStop_camera_not_following_player|benchWhat_start"
            && said("camera_screen_faded",true) == "benchStop_camera_screen_faded|benchAdvice_fade"
            && said("actor_in_vehicle_or_unavailable",false) == "benchStop_actor_in_vehicle_or_unavailable|benchAdvice_vehicle"
            && said("flight_clock_readback_mismatch",false) == "benchStop_flight_clock_readback_mismatch|benchAdvice_mission"
            && said("actor_telemetry_unavailable",false) == "benchStop_actor_telemetry_unavailable|benchAdvice_disk"
            && said("invalid_flight_route",false) == "benchStop_config|benchWhat_setup" && said("SET_CLOCK_TIME",false) == "benchStop_native|benchWhat_setup"
            && said("something_new",true) == "|benchWhat_plugin","stop texts");
        string[] flyover = { "player_or_scene_unavailable","player_unavailable","actor_start_teleport_unverified","actor_in_vehicle_or_unavailable",
            "flight_camera_initial_alignment_failed","flight_clock_readback_mismatch","input_route_departure_mismatch","actor_camera_or_route_unverified",
            "flight_position_mismatch","camera_screen_faded","camera_not_following_player","actor_altitude_outside_bounds",
            "player_or_camera_unavailable_at_checkpoint","post_physics_move_not_scheduled","input_route_player_did_not_move","invalid_pass_count",
            "pass_setting_too_long","invalid_flight_route","invalid_flight_waypoint","post_physics_callback_unavailable","actor_telemetry_unavailable" };
        Dictionary<string,string> english;
        using (var reader = new StreamReader(System.Reflection.Assembly.GetExecutingAssembly().GetManifestResourceStream("en.json")))
            english = Files.Json.Deserialize<Dictionary<string,string>>(reader.ReadToEnd());
        var missing = flyover.SelectMany(code => new[]{ true, false }.SelectMany(f => Benchmark.StopText(code,f))).Where(k => k != null && !english.ContainsKey(k)).Distinct().ToList();
        Need(missing.Count == 0,"stop texts in the locales: " + string.Join(", ",missing));
        Need(Benchmark.VirageCode(new Benchmark.Result { Status = "complete" }) == null
            && Benchmark.VirageCode(new Benchmark.Result { Failure = "stalled", FailureDetail = "pictures" }) == "frames_stalled"
            && Benchmark.VirageCode(new Benchmark.Result { Failure = "stalled", FailureDetail = "world" }) == "startup_timeout"
            && Benchmark.VirageCode(new Benchmark.Result { Failure = "stalled", FailureDetail = "flight" }) == "scenario_timeout"
            && Benchmark.VirageCode(new Benchmark.Result { Failure = "crashed" }) == "game_exited" && Benchmark.VirageCode(new Benchmark.Result { Failure = "save" }) == "save_failed"
            && Benchmark.VirageCode(new Benchmark.Result { Failure = "timing" }) == "scenario_mismatch","record.py codes");
        string save = Path.Combine(root,"save","7952987A","saves"); Directory.CreateDirectory(save);
        File.WriteAllText(Path.Combine(save,"SARC-1"),"one");
        string digest = BenchHistory.SaveDigest(Path.Combine(root,"save"));
        File.WriteAllText(Path.Combine(save,"SARC-1"),"two");
        Need(digest != null && digest.Length == 64 && digest != BenchHistory.SaveDigest(Path.Combine(root,"save")),"save digest");
        var low = Benchmark.Summarize(Enumerable.Repeat(10.0,99).Concat(new[]{ 100.0 }).ToList());
        Need(Math.Abs(low.Low1 - 10) < 1e-9 && Math.Abs(low.Fps - 1000.0 * 100 / 1090) < 1e-9,"1% low: " + low.Low1);
        string old = Path.Combine(root,"history-read");
        Func<string,string> folder = name => { string f = Path.Combine(old,name); Directory.CreateDirectory(f); return f; };
        File.WriteAllText(Path.Combine(folder("20261201-080000"),"results.json"),"{ broken");
        File.WriteAllText(Path.Combine(folder("20261201-090000"),"results.json"),"{\"format\":\"something-else\",\"status\":\"complete\"}");
        File.WriteAllText(Path.Combine(folder("20261201-100000"),"results.json"),
            "{\"format\":\"kelvaroq-virage-results\",\"status\":5,\"summary\":\"x\",\"zones\":{},\"settings\":[1],\"timing\":\"y\",\"failure\":3,\"warmup_pass\":\"yes\"}");
        folder("20261201-110000");
        File.WriteAllText(Path.Combine(folder("20261201-120000"),"results.json"),
            "{\"format\":\"kelvaroq-virage-results\",\"version\":2,\"status\":\"failed\",\"failure\":{\"kind\":\"crashed\",\"detail\":\"exit code 3\"},\"summary\":null,\"zones\":[]}");
        foreach (var name in new[]{ "20261201-130000", "20261201-140000" }) {
            string f = folder(name);
            File.Copy(Path.Combine(a.Folder,"scenario.jsonl"),Path.Combine(f,"scenario.jsonl"));
            File.Copy(Path.Combine(a.Folder,"presents.csv"),Path.Combine(f,"presents.csv"));
            Benchmark.SavePlan(f,plan);
        }
        string legacyFile = Path.Combine(old,"20261201-140000","results.json");
        Func<int,string> legacySummary = samples =>
            "{\"format\":\"kelvaroq-virage-results\",\"version\":1,\"launcher\":\"0.3.1-test.12\",\"status\":\"complete\",\"summary\":{\"samples\":"
            + samples.ToString(CultureInfo.InvariantCulture)
            + ",\"fps_mean\":40.5,\"frametime_p50_ms\":24,\"frametime_p95_ms\":30,\"frametime_p99_ms\":35},\"fps_mean_of_zones\":40.5,\"zones\":[]}";
        File.WriteAllText(legacyFile,legacySummary(100));
        var plain = BenchHistory.Load(old);
        Need(plain.Count == 3 && plain.Any(h => h.Status == null && h.Outcome == "interrupted" && h.Settings == null && !h.Warm)
            && plain.Any(h => h.Outcome == "crash") && plain.Any(h => h.Complete && !h.Low1.HasValue && Math.Abs(h.Fps.Value - 40.5) < 1e-9),"history as it is: " + plain.Count);
        var read = BenchHistory.Load(old,200,true);
        Need(read.Count == 4 && File.Exists(Path.Combine(old,"20261201-130000","results.json")),"history computed again: " + read.Count);
        Need(read.Count(h => h.Complete && h.Low1.HasValue) == 2,"history: missing 1% low at 100 intervals");
        Need(read.Where(h => h.Complete).All(h => h.Zones[1].HasValue && h.Outcome == "complete") && read.Count(h => h.Version == "0.3.1-test.12" && h.Low1.HasValue) == 1
            && read.Count(h => h.Complete && h.Version == Product.Version) == 1 && BenchHistory.Csv(read).Split('\n').Length == 6,"history's figures");
        Need(BenchHistory.AllDifferences(read[0],read[1]).Count >= 0 && BenchHistory.Comparable(read,read.First(h => h.Complete)).All(h => h.Complete),"comparison of complete runs only");
        if (RunMetrics.Enabled) {
            string below = legacySummary(99);
            File.WriteAllText(legacyFile,below);
            var limited = BenchHistory.Load(old,200,true).Single(h => h.Version == "0.3.1-test.12");
            Need(limited.Complete && limited.TooFewIntervals && !limited.Low1.HasValue && limited.Fps == 40.5
                && File.ReadAllText(legacyFile) == below,"history: short summary rewritten below 100 intervals");
        }
        string tester = Path.Combine(root,"history-tester","20261207-133555"); Directory.CreateDirectory(tester);
        File.WriteAllText(Path.Combine(tester,"results.json"),"{\"format\":\"kelvaroq-virage-results\",\"version\":1,\"frame_source\":\"engine presents (generated frames left out of frame times)\",\"track\":\"virage-reference\",\"virage_commit\":\"07d37b49f180ba9d74bdbab68c2291c10b0c410a\",\"launcher\":\"0.3.1-test.13\",\"status\":\"complete\",\"summary\":{\"samples\":8431,\"fps_mean\":28.973341330694883,\"frametime_p50_ms\":33.8288,\"frametime_p95_ms\":43.256,\"frametime_p99_ms\":46.6492,\"displayed_fps\":28.968785283268357},\"fps_mean_of_zones\":28.831466292917117,\"zones\":[{\"samples\":2095,\"fps_mean\":34.913069805838326,\"frametime_p50_ms\":28.3214,\"frametime_p95_ms\":33.5904,\"frametime_p99_ms\":36.3626,\"displayed_fps\":34.911484329980262},{\"samples\":1501,\"fps_mean\":25.017825784231626,\"frametime_p50_ms\":39.7836,\"frametime_p95_ms\":44.4246,\"frametime_p99_ms\":46.479,\"displayed_fps\":25.013034838677832},{\"samples\":1706,\"fps_mean\":28.450010634734035,\"frametime_p50_ms\":35.1961,\"frametime_p95_ms\":38.9081,\"frametime_p99_ms\":41.0878,\"displayed_fps\":28.441442112275624},{\"samples\":1237,\"fps_mean\":24.250250239743721,\"frametime_p50_ms\":40.4158,\"frametime_p95_ms\":46.7047,\"frametime_p99_ms\":53.3375,\"displayed_fps\":24.250123546838037},{\"samples\":1892,\"fps_mean\":31.526175000037853,\"frametime_p50_ms\":31.5794,\"frametime_p95_ms\":34.9964,\"frametime_p99_ms\":37.2688,\"displayed_fps\":31.52141013354456}]}");
        var testerRun = BenchHistory.Load(Path.Combine(root,"history-tester"),200,true).Single();
        Need(testerRun.Complete && testerRun.Outcome == "complete" && testerRun.Version == "0.3.1-test.13" && Math.Abs(testerRun.Fps.Value - 28.973341330694883) < 1e-9
            && Math.Abs(testerRun.Zones[3].Value - 24.250250239743721) < 1e-9 && testerRun.Settings == null && !testerRun.Low1.HasValue
            && testerRun.At == new DateTime(2026,12,7,13,35,55,DateTimeKind.Utc),"the tester's test.13 run");
        string gate = Path.Combine(root,"gate"); Directory.CreateDirectory(Path.Combine(gate,"shvi"));
        File.WriteAllText(Path.Combine(gate,"shvi","shvi.log"),"[14:36:00.986] ready: 1 plugin(s); scripts start after 30 offline ticks\r\n");
        Need(!Benchmark.HookGateOpen(gate),"gate closed");
        File.AppendAllText(Path.Combine(gate,"shvi","shvi.log"),"[14:36:51.677] game-ready gate open: plugins run\r\n");
        var opened = new DateTime(2026,12,7,14,36,52,DateTimeKind.Utc);
        Need(Benchmark.HookGateOpen(gate) && !Benchmark.CameraHint(false,opened,opened.AddSeconds(59)) && Benchmark.CameraHint(false,opened,opened.AddSeconds(60))
            && !Benchmark.CameraHint(true,opened,opened.AddSeconds(300)) && !Benchmark.CameraHint(false,null,opened.AddSeconds(300)),"camera hint");
        Saves(Path.Combine(root,"saves"));
        Series(Path.Combine(root,"series"));
        Configs(Path.Combine(root,"configs"));
        Pipes(Path.Combine(root,"pipes"));
        Interrupted(Path.Combine(root,"interrupted"));
        LaunchConsole(Path.Combine(root,"launch-console"));
        Console.WriteLine("benchmark: plan, duration, time left, real times, zones, warm-up pass, freeze, stall, quarters, generated pictures, probe, history and its reading, camera hint, stop codes, saves, series, comparison of settings, shaders and pipelines, interrupted runs: PASS");
    }
    internal static void GpuBusy(string root) {
        var before = Benchmark.RouteForTests;
        Benchmark.RouteForTests = Benchmark.Builtin;
        try { GpuBusyOnBuiltin(root); } finally { Benchmark.RouteForTests = before; }
    }
    static void GpuBusyOnBuiltin(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("benchGpuBusy: " + what); };
        Func<Dictionary<string,object>,string,double> number = (d,k) => d != null && d.Get(k) != null ? Convert.ToDouble(d[k],CultureInfo.InvariantCulture) : -1;
        var plan = new List<BenchPass> { new BenchPass { Zone = 2, Warmup = true }, new BenchPass { Zone = 2 }, new BenchPass { Zone = 4 } };
        var a = new StandIn(Path.Combine(root,"busy"));
        Benchmark.SavePlan(a.Folder,plan);
        bool warm = true;
        a.GpuBusy = k => warm ? 40 : k % 50 == 7 ? -1 : k % 50 == 17 ? 20000 : k % 10 == 0 ? 30 : 18;
        a.CpuBusy = k => warm ? 40 : k % 10 == 0 ? 12 : 9;
        a.Frames(30,40); a.Event("anchor","player");
        Pass(a,1,2,20);
        warm = false;
        Pass(a,2,2,25);
        Pass(a,3,4,30,generating: true);
        a.Event("finish","session"); a.Write();
        var r = Benchmark.Compute(a.Folder);
        need(r.Overall != null && r.Overall.GpuBusy != null && r.Overall.CpuBusy != null,"the run's times at work not read (" + r.Status + ")");
        var g = r.Overall.GpuBusy; var c = r.Overall.CpuBusy;
        need(g.P50 == 18 && g.P95 == 30 && g.P99 == 30,"the card's p50, p95, p99: " + g.P50 + ", " + g.P95 + ", " + g.P99 + " (a warm-up frame counted: 40)");
        need(c.P50 == 9 && c.P95 == 12 && c.P99 == 12,"the engine's p50, p95, p99: " + c.P50 + ", " + c.P95 + ", " + c.P99);
        need(c.Samples == r.Overall.Samples && g.Samples < c.Samples && g.Samples > 0,"the same frames as the frame times, the broken values left out (" + g.Samples + ", " + c.Samples + ", " + r.Overall.Samples + ")");
        need(r.Zones[1] != null && r.Zones[1].GpuBusy != null && r.Zones[1].GpuBusy.P50 == 18 && r.Zones[3] != null && r.Zones[3].CpuBusy != null && r.Zones[3].CpuBusy.P99 == 12
            && r.Zones[0] == null && r.Zones[2] == null,"each zone's times at work");
        Benchmark.Save(a.Folder,r);
        var saved = Benchmark.ReadJson(Path.Combine(a.Folder,"results.json"));
        var summary = saved.Get("summary") as Dictionary<string,object>;
        need(number(summary,"gpu_busy_p50_ms") == 18 && number(summary,"gpu_busy_p99_ms") == 30 && number(summary,"cpu_busy_p95_ms") == 12,"results.json's figures");
        var back = Benchmark.ResultOf(saved,0,0);
        need(back.Overall != null && back.Overall.GpuBusy != null && back.Overall.GpuBusy.P95 == 30 && back.Overall.CpuBusy.P50 == 9,"results.json read back");
        var b = new StandIn(Path.Combine(root,"busy-none"));
        Benchmark.SavePlan(b.Folder,plan);
        b.Frames(30,40); b.Event("anchor","player");
        Pass(b,1,2,20); Pass(b,2,2,25); Pass(b,3,4,30);
        b.Event("finish","session"); b.Write();
        var rb = Benchmark.Compute(b.Folder);
        need(rb.Overall != null && rb.Overall.GpuBusy == null && rb.Overall.CpuBusy == null && rb.Zones.All(z => z == null || z.GpuBusy == null),"times at work without the columns");
        Benchmark.Save(b.Folder,rb);
        var plain = Benchmark.ReadJson(Path.Combine(b.Folder,"results.json")).Get("summary") as Dictionary<string,object>;
        need(!plain.Keys.Any(k => k.Contains("busy")),"a run without them: results.json as before");
        Console.WriteLine("benchGpuBusy: the card's and the engine's time at work a frame (p50, p95, p99) from the engine's frame file, measured frames only, "
            + "in results.json; none without the columns");
    }
    static void LaunchConsole(string root) {
        Directory.CreateDirectory(root);
        File.WriteAllText(Path.Combine(root,Benchmark.SettingsFile),"{\"console\":\"series-s\",\"upscaler\":\"dlss\",\"upscaler_mode\":\"quality\"}");
        Need(Benchmark.RecordedConsole(root) == "series-s","launch console: as written before the launch");
        Benchmark.RecordConsole(root,"series-x");
        var after = Benchmark.ReadJson(Path.Combine(root,Benchmark.SettingsFile));
        Need(Benchmark.RecordedConsole(root) == "series-x" && after.Get("upscaler_mode") as string == "quality","launch console: the launch's, the rest kept");
        Need(Benchmark.RecordedConsole(Path.Combine(root,"none")) == null && Benchmark.RecordedConsole(null) == null,"launch console: none recorded");
    }
    static void Pipes(string root) {
        ConfigRun(root,1,2,25);
        var lines = new StringBuilder();
        long made = 100, compiled = 3, us = 9000, waits = 1, waitUs = 500;
        Action<string,string,int,long,long,int> line = (kind,name,zone,max,waitMax,render) => lines.Append("{\"event\":\"" + kind + "\",\"name\":\"" + name + "\",\"ns\":1,\"zone\":" + zone
            + ",\"made\":" + made + ",\"made_by_title_threads\":2,\"queued\":7,\"making\":1,\"loaded\":[[1, 10, 5], [" + (made - compiled) + ", 900, 40], [0, 0, 0]],\"compiled\":[[0, 0, 0], ["
            + compiled + ", " + us + ", " + max + "], [0, 0, 0]],\"no_blob\":" + compiled + ",\"damaged\":0,\"title_waits\":" + waits + ",\"title_wait_us\":" + waitUs + ",\"title_wait_max_us\":" + waitMax
            + ",\"cache_listed\":88610,\"cache_queued\":599,\"cache_quad_variants\":12242,\"cache_with_blob\":82530,\"cache_left_to_preparation\":2083,\"cache_without_shader\":2"
            + (render > 0 ? ",\"render\":[" + render + ",1088],\"output\":[3840,2160],\"render_moved\":false" : "") + "}\n");
        line("start","",0,0,0,0); line("anchor","player",0,0,0,0);
        line("pass","1",1,0,0,0); line("phase","flight",1,0,0,1920);
        made += 40; compiled += 12; us += 30000; waits += 3; waitUs += 2500;
        line("checkpoint","quarter",1,4100,900,1920); line("finish","flyover",1,8200,300,1920);
        line("pass","2",2,0,0,1920); line("phase","flight",2,0,0,1920);
        line("finish","flyover",2,0,0,1920); line("finish","session",2,0,0,1920);
        File.WriteAllText(Path.Combine(root,BenchPipelines.FileName),lines.ToString());
        var read = BenchPipelines.Read(root);
        Need(read.Count == 10,"pipelines: ten lines (" + read.Count + ")");
        var whole = BenchPipelines.Whole(read,Benchmark.ReadPlan(root));
        Need(whole != null && whole.Compiled == 12 && whole.QueuedAtEnd == 8 && BenchPipelines.CompiledDuringRun(root) == 12,"pipelines: the whole run");
        Need(BenchPipelines.CompiledDuringRun(Path.Combine(root,"none")) == null,"pipelines: none without the file");
    }
    static void ConfigRun(string folder,int k,int n,double ms,bool generating = false) {
        var r = new StandIn(folder);
        Benchmark.SavePlan(folder,BenchConfigs.Plan(BenchConfigs.ShortZones),k,n);
        r.Frames(30,40); r.Event("anchor","player");
        Pass(r,1,1,ms,generating: generating); Pass(r,2,2,ms,generating: generating);
        r.Event("finish","session"); r.Write();
    }
    static void Configs(string root) {
        var mine = GraphicsSettings.Defaults();
        mine.Upscaler = "dlss"; mine.DlssMode = "quality"; mine.Reflex = "off"; mine.RayTracingMode = "dxr"; mine.Resolution = "2560x1440"; mine.SetTitleChoice("motion_blur","off");
        var current = BenchConfig.Of(mine,true);
        var fast = new BenchConfig { Upscaler = "dlss", Mode = "performance", FrameGeneration = "2x", Generator = "dlss", RayTracing = "dxr", Resolution = "1920x1080" };
        var copy = GraphicsSettings.Defaults(); copy.Reflex = "off"; copy.SetTitleChoice("motion_blur","off");
        fast.ApplyTo(copy);
        Need(copy.DlssMode == "performance" && copy.FrameGeneration == "2x" && copy.FrameGenerator == "dlss" && copy.Resolution == "1920x1080" && copy.Reflex == "off"
            && copy.TitleChoice("motion_blur",new[]{"off","on"}) == "off","comparison: a configuration's keys only");
        var same = GraphicsSettings.Defaults(); same.DlssMode = "balanced"; current.ApplyTo(same);
        Need(same.DlssMode == "balanced" && current.Key != fast.Key && current.Key == BenchConfig.Of(mine).Key && fast.Copy().Key == fast.Key
            && BenchConfig.FromJson(Files.Json.Deserialize<Dictionary<string,object>>(Files.Json.Serialize(fast.ToJson()))).Key == fast.Key,"comparison: keys, copies, read back");
        var rt = fast.Copy(); rt.RayTracing = "console";
        Need(rt.Key == fast.Key,"comparison: ray tracing compared on or off");
        var plan = BenchConfigs.Plan(BenchConfigs.ShortZones);
        Need(plan.Count == 2 && plan.All(p => !p.Warmup && p.Round == 1) && plan.Select(p => p.Zone).SequenceEqual(new[]{1,2}) && BenchConfigs.Plan(new[]{5,2,2,9}).Select(p => p.Zone).SequenceEqual(new[]{2,5})
            && Benchmark.PassEnvironment(plan)["BENCHMARK_PASS_COUNT"] == "2","comparison: plan");
        var ours = new Benchmark.Timing();
        Need(Math.Abs(BenchConfigs.Estimate(3,BenchConfigs.ShortZones,ours) - 3 * (84 + 2 * ours.Pass + 120 + Benchmark.ExitGraceSeconds)) < 1e-9,"comparison: duration " + BenchConfigs.Estimate(3,BenchConfigs.ShortZones,ours));
        string planned = Path.Combine(root,"plan"); Directory.CreateDirectory(planned);
        Benchmark.SavePlan(planned,plan,2,3);
        var planDoc = Benchmark.ReadJson(Path.Combine(planned,Benchmark.PlanFile));
        Need((int)planDoc["config"] == 2 && (int)planDoc["configs"] == 3 && Benchmark.ReadPlan(planned).Count == 2,"comparison: the plan the engine's pill reads");
        Benchmark.SavePlan(planned,plan,4,3);
        Need(!Benchmark.ReadJson(Path.Combine(planned,Benchmark.PlanFile)).ContainsKey("config"),"comparison: no configuration out of range in the plan");
        Func<int,int,string> screen = (w,h) => BenchConfigs.ScreenSize(new List<Display> { new Display { Width = w, Height = h, Primary = true } });
        Need(screen(2560,1440) == "2560x1440" && screen(1920,1200) == "1920x1080" && screen(1366,768) == "1280x720" && screen(1024,768) == null && screen(5120,2880) == "3840x2160"
            && BenchConfigs.ScreenSize(new List<Display>()) == null,"comparison: the screen's size");
        var sizes = BenchConfigs.Sizes("1920x1080");
        Need(sizes[0] == "1920x1080" && sizes.Count == GraphicsSettings.Resolutions.Length && sizes.Last() == null && sizes.Count(x => x == "1920x1080") == 1 && BenchConfigs.Sizes(null)[0] == "3840x2160","comparison: sizes");

        string home = Path.Combine(root,"home"), history = Path.Combine(root,"history"), session = Path.Combine(history,"20261207-210000");
        Directory.CreateDirectory(home); Directory.CreateDirectory(session);
        mine.Save(home,"launcher");
        string before = File.ReadAllText(GraphicsSettings.PathIn(home));
        File.WriteAllText(Path.Combine(home,"notices-shown.json"),"{}");
        var perf = new BenchConfig { Upscaler = "dlss", Mode = "performance", RayTracing = "dxr", Resolution = "2560x1440" };
        var gen = new BenchConfig { Upscaler = "dlss", Mode = "performance", FrameGeneration = "2x", Generator = "dlss", RayTracing = "dxr", Resolution = "2560x1440" };
        var s = new BenchConfigs.Session { Folder = session, Zones = BenchConfigs.ShortZones, Started = new DateTime(2026,12,7,21,0,0,DateTimeKind.Utc) };
        s.Configs.Add(current); s.Configs.Add(perf); s.Configs.Add(gen);
        BenchConfigs.Save(s);
        var ms = new[]{ 25.0, 22.5, 24.6 };
        for (int k = 1; k <= 3; k++) {
            string folder = BenchConfigs.ConfigFolder(session,k);
            string written = BenchConfigs.WriteGraphics(GraphicsSettings.PathIn(home),folder,s.Configs[k - 1]);
            var back = GraphicsSettings.LoadFile(written);
            Need(back.DlssMode == (k == 1 ? "quality" : "performance") && back.Reflex == (k == 3 ? "on" : "off") && back.FrameGeneration == (k == 3 ? "2x" : "off") && back.Resolution == "2560x1440" && File.Exists(Path.Combine(folder,"notices-shown.json")),"comparison: configuration " + k + "'s copy");
            ConfigRun(folder,k,3,ms[k - 1],k == 3);
            s.Begun = k; BenchConfigs.Save(s);
            if (k < 3) Benchmark.Save(folder,Benchmark.Compute(folder),null,null,BenchConfigs.Block(s,k));
        }
        Need(File.ReadAllText(GraphicsSettings.PathIn(home)) == before,"comparison: the player's file untouched");
        int at;
        Need(BenchConfigs.IsSession(session) && BenchConfigs.SessionOf(BenchConfigs.ConfigFolder(session,2),out at) == session && at == 2 && BenchConfigs.SessionOf(session,out at) == null
            && BenchConfigs.SessionOf(Path.Combine(root,"config-2"),out at) == null,"comparison: its folders");
        var read = BenchConfigs.Read(session);
        Need(read != null && read.Configs.Count == 3 && read.Configs[0].Current && !read.Configs[1].Current && read.Configs[2].Key == gen.Key && read.Zones.SequenceEqual(new[]{1,2}) && read.Begun == 3
            && read.Started == s.Started && read.Ended == null,"comparison: compare.json read back");
        var past = BenchHistory.Load(history,200,true);
        Need(past.Count == 3 && past.All(r => r.Configs && r.Series == "20261207-210000" && r.Rounds == 3 && r.Complete) && past.Select(r => r.Round).OrderBy(n => n).SequenceEqual(new[]{1,2,3})
            && File.Exists(Path.Combine(BenchConfigs.ConfigFolder(session,3),"results.json")) && past.All(r => r.Setting("zones") == null || r.Setting("zones") == "1,2"),"comparison in the history: " + past.Count);
        var results = Enumerable.Range(1,3).Select(k => Benchmark.ResultOf(Benchmark.ReadJson(Path.Combine(BenchConfigs.ConfigFolder(session,k),"results.json")),0,0)).ToList();
        Need(results.All(r => r.Status == "complete" && r.Measured == 2 && r.Zones[0] != null && r.Zones[1] != null && r.Zones[2] == null),"comparison: each configuration's two zones");
        var rows = BenchConfigs.Table(read,results);
        Need(rows.Count == 3 && rows[1].Best && !rows[0].Best && !rows[2].Best && !rows[0].Change.HasValue && Math.Abs(rows[1].Change.Value - (25 / 22.5 - 1) * 100) < 0.05 && !rows[1].Even
            && rows[2].Even && Math.Abs(rows[2].Change.Value - (25 / 24.6 - 1) * 100) < 0.05 && rows[2].Result.Overall.Displayed.HasValue && rows[2].Result.Overall.Displayed.Value > 1.9 * rows[2].Result.Overall.Fps,
            "comparison: the table (" + String.Join(", ",rows.Select(r => r.Change.HasValue ? r.Change.Value.ToString("0.0",CultureInfo.InvariantCulture) : "-")) + ")");
        var partial = BenchConfigs.Table(read,new List<Benchmark.Result> { results[0] });
        Need(partial.Count == 3 && partial[1].Result == null && !partial[0].Best && !partial.Any(r => r.Change.HasValue),"comparison: stopped after its first configuration");

        string ended = Path.Combine(root,"ended");
        var e = new BenchConfigs.Session { Folder = ended, Zones = BenchConfigs.ShortZones, Started = s.Started, Begun = 2, Ended = "cancelled" };
        e.Configs.Add(current); e.Configs.Add(perf); e.Configs.Add(gen);
        Directory.CreateDirectory(ended); BenchConfigs.Save(e);
        string one = BenchConfigs.ConfigFolder(ended,1);
        BenchConfigs.WriteGraphics(GraphicsSettings.PathIn(home),one,current);
        ConfigRun(one,1,3,25);
        Benchmark.Save(one,Benchmark.Compute(one),null,null,BenchConfigs.Block(e,1));
        Need(BenchConfigs.Read(ended).Ended == "cancelled","comparison: ended in its second configuration");
    }
    static void OneZone(string folder,bool session,double cut = 0) {
        var r = new StandIn(folder);
        Benchmark.SavePlan(folder,new List<BenchPass> { new BenchPass { Zone = 4, Round = 1 } });
        r.Frames(30,40); r.Event("anchor","player");
        r.Event("pass","1"); r.Event("setup","teleport",Start(4)); r.Frames(14,25); r.Event("phase","warmup",Start(4)); r.Frames(14,25);
        r.Event("phase","flight",Start(4));
        double quarter = Benchmark.Builtin.Zones[3].Seconds / 4.0;
        string[] marks = { "quarter", "half", "three_quarters" };
        for (int q = 0; q < 4; q++) {
            if (q == 3 && cut > 0) { r.Frames(quarter - cut,25); r.Gap(cut * 1000); } else r.Frames(quarter,25);
            if (q < 3) r.Event("checkpoint",marks[q]); else r.Event("finish","flyover");
        }
        if (session) r.Event("finish","session");
        r.Write();
    }
    static void Interrupted(string root) {
        string runs = Path.Combine(root,"benchmarks");
        string whole = Path.Combine(runs,"20261207-210000");
        OneZone(whole,false);
        var again = Benchmark.Compute(whole);
        Need(again.Status == "incomplete" && again.Whole && again.Overall != null && Math.Abs(again.Overall.Fps - 40) < 0.05,"interrupted, whole (" + again.Status + ")");
        string crashed = Path.Combine(root,"crashed");
        OneZone(crashed,false);
        Benchmark.SaveEnding(crashed,new Benchmark.Ending { Kind = "crashed", Detail = "exit code 3" });
        again = Benchmark.Compute(crashed);
        Need(again.Status == "incomplete" && again.Failure == "crashed" && again.Whole,"a crash after the flights: interrupted, whole (" + again.Status + ")");
        string cut = Path.Combine(runs,"20261207-220000");
        OneZone(cut,false,5);
        again = Benchmark.Compute(cut);
        Need(!again.Whole && again.Status == "incomplete","frames cut in the flight");
    }
    static StandIn SeriesRun(string folder,int rounds,double[] ms,Action<StandIn> stop = null) {
        var r = new StandIn(folder);
        Benchmark.SavePlan(folder,Benchmark.Plan(true,rounds));
        File.WriteAllText(Path.Combine(folder,Benchmark.SettingsFile),"{\"started_utc\":\"2026-12-07T19:00:00.0000000Z\",\"launcher\":\"" + Product.Version + "\",\"console\":\"series-x\",\"frame_generation\":\"off\",\"warmup_pass\":true}");
        r.Frames(30,40); r.Event("anchor","player");
        int pass = 0;
        for (int z = 1; z <= 5; z++) Pass(r,++pass,z,20);
        for (int k = 0; k < ms.Length; k++) for (int z = 1; z <= 5; z++) Pass(r,++pass,z,ms[k]);
        if (stop != null) stop(r); else r.Event("finish","session");
        r.Write();
        Benchmark.SaveTime(folder,1000L * 1000000000L,new Benchmark.Timing(),r.Now * (1000000000L / Hz) + 5000000000L);
        return r;
    }
    static void Series(string root) {
        var plan = Benchmark.Plan(true,3);
        Need(plan.Count == 20 && Benchmark.Rounds(plan) == 3 && Benchmark.RoundOf(plan,5) == 0 && Benchmark.RoundOf(plan,6) == 1 && Benchmark.RoundOf(plan,15) == 2
            && Benchmark.RoundOf(plan,20) == 3 && Benchmark.RoundOf(plan,21) == 0 && plan.Skip(15).Select(p => p.Zone).SequenceEqual(new[]{1,2,3,4,5}),"series: plan");
        Need(Benchmark.Plan(true,19).Count == 5 + 5 * Benchmark.MostRuns && Benchmark.Plan(false,0).Count == 5 && Benchmark.Rounds(Benchmark.Plan(true)) == 1,"series: runs 1 to 10");
        Need(Benchmark.MostRuns == 10 && Benchmark.Plan(true,10).Count == 55 && Benchmark.Plan(true,10).Count <= 64 && Benchmark.Rounds(Benchmark.Plan(true,10)) == 10
            && Benchmark.RunChoices.SequenceEqual(new[]{1,2,3,4,5,10}),"series: 10 runs within the plugin's 64 passes");
        string ten = Path.Combine(root,"ten"); Directory.CreateDirectory(ten);
        Benchmark.SavePlan(ten,Benchmark.Plan(true,10));
        int atRound;
        Need(Benchmark.ReadPlan(ten).Count == 55 && Benchmark.Rounds(Benchmark.ReadPlan(ten)) == 10
            && Benchmark.SessionOf(Benchmark.RoundFolder(ten,10),out atRound) == ten && atRound == 10
            && Benchmark.SessionOf(Benchmark.RoundFolder(ten,1),out atRound) == ten && atRound == 1 && Benchmark.SessionOf(Path.Combine(ten,"run-11"),out atRound) == null
            && Benchmark.SessionOf(Path.Combine(ten,"run-0"),out atRound) == null && Benchmark.SessionOf(Path.Combine(ten,"run-01"),out atRound) == null
            && Benchmark.SessionOf(Path.Combine(ten,"run-1x"),out atRound) == null,"series: run-1 to run-10 read back");
        Need(Benchmark.PassEnvironment(plan)["BENCHMARK_PASS_COUNT"] == "20" && Benchmark.PassEnvironment(plan)["BENCHMARK_P20_SCENARIO_SECONDS"] == "60","series: the plugin's passes");
        var ours = new Benchmark.Timing();
        Need(Math.Abs(Benchmark.Estimate(plan,ours) - Benchmark.Estimate(Benchmark.Plan(true),ours) - 2 * (5 * ours.Pass + 291)) < 1e-9,"series: duration");
        string planned = Path.Combine(root,"plan"); Directory.CreateDirectory(planned);
        Benchmark.SavePlan(planned,plan);
        var back = Benchmark.ReadPlan(planned);
        Need(back.Count == 20 && back.Select(p => p.Round).SequenceEqual(plan.Select(p => p.Round)) && back.Take(5).All(p => p.Warmup && p.Round == 0) && Benchmark.IsSeries(planned),"series: plan read back");
        File.WriteAllText(Path.Combine(planned,Benchmark.PlanFile),"{\"format\":\"kelvaroq-virage-plan\",\"version\":1,\"passes\":[{\"zone\":1,\"warmup\":true},{\"zone\":1,\"warmup\":false},{\"zone\":2,\"warmup\":false}]}");
        Need(Benchmark.ReadPlan(planned).Select(p => p.Round).SequenceEqual(new[]{0,1,1}) && !Benchmark.IsSeries(planned),"series: a plan of test.17");

        string history = Path.Combine(root,"history"), session = Path.Combine(history,"20261207-190000");
        var ms = new[]{ 25.0, 26.0, 24.0 };
        SeriesRun(session,3,ms);
        var s = Benchmark.SaveSeries(session);
        Need(s != null && s.Rounds == 3 && s.Runs.Count == 3 && s.Done.Count == 3 && s.Runs.Select(r => r.Round).SequenceEqual(new[]{1,2,3}),"series of 3: " + (s == null ? "none" : s.Runs.Count + " runs"));
        for (int k = 0; k < 3; k++) {
            var r = s.Runs[k];
            Need(r.Status == "complete" && r.Measured == 5 && r.Zones.All(z => z != null) && Math.Abs(r.Overall.Fps - 1000 / ms[k]) < 0.01 && Math.Abs(r.Overall.P50 - ms[k]) < 0.01,
                "series run " + (k + 1) + ": its own flights only (" + r.Status + ", " + (r.Overall == null ? "-" : r.Overall.Fps.ToString(CultureInfo.InvariantCulture)) + ")");
        }
        var fps = ms.Select(m => 1000 / m).ToList();
        double mean = fps.Average(), sd = Math.Sqrt(fps.Sum(f => (f - mean) * (f - mean)) / 2);
        Need(Math.Abs(s.Mean(x => x.Fps).Value - mean) < 0.01 && Math.Abs(s.Spread(x => x.Fps).Value - sd) < 0.01,"series: mean " + s.Mean(x => x.Fps) + " ± " + s.Spread(x => x.Fps));
        Need(s.Runs[0].Load.HasValue && !s.Runs[1].Load.HasValue && !s.Runs[0].Exit.HasValue && s.Runs[2].Exit.HasValue && s.Runs.All(r => r.Duration.HasValue && r.Duration.Value > 291 && r.Duration.Value < 500)
            && s.Duration.HasValue && s.Duration.Value > 3 * 291,"series: each run's times");
        var lines = File.ReadAllLines(Path.Combine(Benchmark.RoundFolder(session,2),"frames.csv")).Skip(1).Select(l => Int32.Parse(l.Split(',')[5],CultureInfo.InvariantCulture)).Distinct().OrderBy(n => n).ToList();
        Need(lines.SequenceEqual(new[]{11,12,13,14,15}),"series: run 2's frames.csv holds its passes only: " + String.Join(",",lines));
        var two = Benchmark.ReadJson(Path.Combine(Benchmark.RoundFolder(session,2),"results.json"));
        var tag = two.Get("series") as Dictionary<string,object>;
        Need(tag != null && (string)tag["id"] == "20261207-190000" && (int)tag["round"] == 2 && (int)tag["rounds"] == 3 && two.Get("started_utc") is string,"series: run 2's results.json");
        var whole = Benchmark.ReadJson(Path.Combine(session,"results.json"));
        Need(whole.Get("format") as string == Benchmark.SeriesFormat && (int)whole["rounds"] == 3 && (int)whole["complete"] == 3 && Math.Abs(Convert.ToDouble(whole["fps_mean"],CultureInfo.InvariantCulture) - mean) < 0.01
            && Math.Abs(Convert.ToDouble(whole["fps_stdev"],CultureInfo.InvariantCulture) - sd) < 0.01,"series: the session's results.json");
        var again = Benchmark.Compute(Benchmark.RoundFolder(session,2));
        Need(again.Round == 2 && again.Series.Count == 5 && again.Series.All(c => c != null) && Math.Abs(again.Overall.Fps - s.Runs[1].Overall.Fps) < 1e-9,"series: run 2 computed again from its folder (the history's detail)");
        var read = Benchmark.ReadSeries(session);
        Need(read != null && read.Runs.Count == 3 && Math.Abs(read.Mean(x => x.Fps).Value - mean) < 1e-6 && Math.Abs(read.Spread(x => x.Low1).Value - s.Spread(x => x.Low1).Value) < 1e-6,"series read back");
        var past = BenchHistory.Load(history,200,true);
        Need(past.Count == 3 && past.All(r => r.Series == "20261207-190000" && r.Rounds == 3 && r.Complete && r.Settings != null) && past.Select(r => r.Round).SequenceEqual(new[]{3,2,1})
            && past[2].At == new DateTime(2026,12,7,19,0,0,DateTimeKind.Utc).AddSeconds((s.Runs[0].RoundStartNs - 1000L * 1000000000L) / 1e9) && past[0].At > past[1].At,"series in the history: " + String.Join(",",past.Select(r => r.Round)));
        var csv = BenchHistory.Csv(past).Split('\n');
        Need(csv[0].EndsWith(",folder,series,run,route") && csv[1].EndsWith(",20261207-190000/run-3,20261207-190000,3/3,virage-reference-1"),"series in history.csv: " + csv[1]);
        foreach (var k in new[]{ 1, 2, 3 }) Directory.Delete(Benchmark.RoundFolder(session,k),true);
        File.Delete(Path.Combine(session,"results.json"));
        past = BenchHistory.Load(history,200,true);
        Need(past.Count == 3 && past.All(r => r.Complete && r.Series != null) && File.Exists(Path.Combine(session,"results.json")),"series computed again by the history");
        string middle = Path.Combine(root,"middle");
        SeriesRun(middle,3,new[]{ 25.0 },r => {
            Pass(r,11,1,25); Pass(r,12,2,25);
            r.Event("pass","13"); r.Event("setup","teleport",Start(3)); r.Frames(14,25); r.Event("phase","warmup"); r.Frames(14,25);
            r.Event("phase","flight",Start(3)); r.Frames(10,25); r.Gap(1400); r.Frames(1,25); r.Event("error","flight_position_mismatch");
        });
        s = Benchmark.SaveSeries(middle);
        Need(s.Runs.Count == 2 && s.Runs[0].Status == "complete" && s.Runs[1].Status == "failed" && s.Runs[1].Failure == "plugin" && s.Runs[1].FailureCause == "flight_position_mismatch"
            && s.Runs[1].FailureZone == 3 && s.Runs[1].FailurePass == 13 && s.Runs[1].Zones[0] != null && s.Runs[1].Zones[1] != null && s.Runs[1].Zones[2] == null,"series stopped in run 2: " + s.Runs[1].Status);
        Need(s.Done.Count == 1 && Math.Abs(s.Mean(x => x.Fps).Value - 40) < 0.01 && !s.Spread(x => x.Fps).HasValue && !Directory.Exists(Benchmark.RoundFolder(middle,3))
            && (int)Benchmark.ReadJson(Path.Combine(middle,"results.json"))["begun"] == 2,"series stopped in run 2: run 1 kept, run 3 not run");

        string cancelled = Path.Combine(root,"cancelled");
        SeriesRun(cancelled,3,new[]{ 25.0 },r => { Pass(r,11,1,25); r.Event("pass","12"); r.Event("setup","teleport",Start(2)); r.Frames(14,25); r.Event("phase","flight",Start(2)); r.Frames(20,25); });
        var stop = new Benchmark.Ending { Kind = "cancelled" };
        Benchmark.SaveEnding(cancelled,stop);
        s = Benchmark.SaveSeries(cancelled,stop);
        Need(s.Runs.Count == 2 && s.Runs[0].Status == "complete" && s.Runs[1].Status == "incomplete" && s.Runs[1].Failure == "cancelled" && s.Runs[1].Zones[0] != null && s.Done.Count == 1,"series stopped by the player: "
            + String.Join(",",s.Runs.Select(r => r.Status + "/" + r.Failure)));
        string early = Path.Combine(root,"early");
        var warmOnly = new StandIn(early);
        Benchmark.SavePlan(early,Benchmark.Plan(true,3));
        warmOnly.Frames(30,40); warmOnly.Event("anchor","player");
        Pass(warmOnly,1,1,20); warmOnly.Event("pass","2"); warmOnly.Event("setup","teleport",Start(2)); warmOnly.Frames(5,20); warmOnly.Write();
        Benchmark.SaveEnding(early,stop);
        Need(Benchmark.SaveSeries(early,stop) == null,"series stopped before its first run: no run");
        var single = Benchmark.Compute(early,stop);
        Need(single.Status == "incomplete" && single.Failure == "cancelled" && single.Round == 0,"series stopped before its first run: a single run's results");
        Benchmark.Save(early,single);
        var mixed = BenchHistory.Load(root);
        Need(mixed.Any(r => r.Folder == early && r.Series == null) && mixed.Count(r => r.Series == "middle") == 2 && mixed.Count(r => r.Series == "cancelled") == 2,"series in the history beside a single run: " + mixed.Count);
    }
    static void Saves(string root) {
        string bundled = Path.Combine(root,"bundled"), imported = Path.Combine(root,"imported"), own = Path.Combine(root,"own");
        Need(!Benchmark.HasGameSave(bundled),"saves: no folder");
        string user = Path.Combine(bundled,"7952987A","saves","0009000000000001","00000000-0000-0000-0000-00007952987a");
        foreach (var c in new[]{ @"Player~333dc56ddffd8ea0\v44", @"SARC0000~f3a9b4e1a0576c96\v2", @"SARC0015~f3ad35e1a05a7da0\v51" }) {
            Directory.CreateDirectory(Path.Combine(user,c));
            foreach (var f in new[]{ "0", "1", "manifest" }) File.WriteAllText(Path.Combine(user,c,f),"x");
        }
        Need(Benchmark.HasGameSave(bundled),"saves: the package's save");
        Directory.CreateDirectory(Path.Combine(own,"7952987A","saves","0009000000000001",@"SettingsProfileSettings~0\v1"));
        Need(!Benchmark.HasGameSave(own),"saves: settings only");
        foreach (var choice in new[]{ null, "", "bundled", "own", "imported", "other" })
            Need(Benchmark.Source(choice,bundled,imported,own) == bundled,"saves: the benchmark's own under the choice " + (choice ?? "null"));
        Directory.CreateDirectory(Path.Combine(own,"7952987A","saves","0009000000000001",@"SARC0000~0\v1"));
        Need(Benchmark.Source("own",bundled,imported,own) == own && Benchmark.Source(null,bundled,imported,own) == bundled,"saves: own when chosen");
        Directory.CreateDirectory(Path.Combine(imported,"7952987A","saves",@"SARC0000~1\v1"));
        Need(Benchmark.Source("imported",bundled,imported,own) == imported && Benchmark.Source("own",bundled,imported,own) == own
            && Benchmark.Source(null,bundled,imported,own) == bundled,"saves: imported when chosen");
        Directory.Delete(bundled,true);
        Need(Benchmark.Source(null,bundled,imported,own) == imported && Benchmark.Source("own",bundled,imported,own) == own,"saves: without the benchmark's own");
        Directory.Delete(imported,true);
        Need(Benchmark.Source("imported",bundled,imported,own) == own,"saves: the player's own last");
        Directory.Delete(own,true);
        Need(!Benchmark.HasGameSave(Benchmark.Source(null,bundled,imported,own)),"saves: none anywhere");
    }

    internal const string CameraFixture = "case-1208-virage-tracks-67c564a.json";
    static string Fixture(string name) {
        using (var r = new StreamReader(System.Reflection.Assembly.GetExecutingAssembly().GetManifestResourceStream(name),Encoding.UTF8)) return r.ReadToEnd();
    }
    internal static void Camera(string root) {
        Directory.CreateDirectory(root);
        string text = Fixture(CameraFixture);
        var routes = Benchmark.ReadTracks(text);
        Need(routes.Count == 1 && routes[0].Name == "virage-reference" && routes[0].Track == "virage-reference" && !routes[0].Builtin && routes[0].Camera
            && routes[0].Commit == "67c564ae59797324b91905f79396ffd505b72144" && routes[0].NudgeSeconds == Benchmark.NudgeSeconds && routes[0].Sha256 != null,"camera: the route file read");
        var cam = routes[0];
        Need(cam.Zones.Select(z => z.Seconds).SequenceEqual(new[]{ 60, 60, 60, 51, 46, 172 }),"camera: six zones, each its seconds (" + String.Join(",",cam.Zones.Select(z => z.Seconds)) + ")");
        Need(cam.Zones.Select(z => z.Part).SequenceEqual(Benchmark.Builtin.Zones.Take(4).Select(z => z.Part).Concat(new[]{ "house", "fast-drive" }))
            && Enumerable.Range(0,4).All(i => cam.Zones[i].Start == Benchmark.Builtin.Zones[i].Start && cam.Zones[i].PathCsv == null)
            && cam.Zones.Skip(4).All(z => z.PathCsv != null && z.PathCsv.StartsWith(Benchmark.PathColumns + "\n",StringComparison.Ordinal)),"camera: the first four zones the built-in route's, paths for the walk and the drive");
        var drive = cam.Zones[5].Settings;
        Need(drive["FLIGHT_HOUR_CHANGES"] == "30000:22;60000:12;90000:22" && drive["FLIGHT_HOUR"] == "12" && drive["FLIGHT_HOUR_AFTER_HALF"] == "12"
            && drive["FLIGHT_CAMERA"] == "1" && drive["FLIGHT_ACTOR"] == "0" && drive["FLIGHT_SMOOTH"] == "1" && drive["SCENARIO_SECONDS"] == "172"
            && cam.Zones.Take(5).All(z => !z.Settings.ContainsKey("FLIGHT_HOUR_CHANGES") && z.Settings["FLIGHT_HOUR_AFTER_HALF"] == "22" && z.Settings["FLIGHT_CAMERA"] == "1"),
            "camera: the drive's hour changes, noon then 22:00 elsewhere");

        string run = Path.Combine(root,"camera-run"); Directory.CreateDirectory(run);
        var plan = Benchmark.Plan(false,1,cam);
        var env = Benchmark.PassEnvironment(plan,cam,run);
        Need(plan.Count == 6 && env["BENCHMARK_PASS_COUNT"] == "6" && env["BENCHMARK_P6_SCENARIO_SECONDS"] == "172" && env["BENCHMARK_P5_SCENARIO_SECONDS"] == "46"
            && env["BENCHMARK_P1_FLIGHT_CAMERA"] == "1" && env["BENCHMARK_P1_FLIGHT_ACTOR"] == "0" && env["BENCHMARK_P6_FLIGHT_HOUR_CHANGES"] == "30000:22;60000:12;90000:22"
            && env["BENCHMARK_P5_FLIGHT_PATH"] == Path.Combine(run,"p5-path.csv") && env["BENCHMARK_P6_FLIGHT_PATH"] == Path.Combine(run,"p6-path.csv")
            && !env.ContainsKey("BENCHMARK_P1_FLIGHT_PATH") && !env.ContainsKey("BENCHMARK_P7_SCENARIO_SECONDS"),"camera: the plugin's settings");
        Need(Benchmark.WritePaths(run,plan,cam) == 2 && !File.Exists(Benchmark.PathFile(run,1)),"camera: two path files");
        var doc = Files.Json.Deserialize<Dictionary<string,object>>(text);
        var zonesDoc = ((Dictionary<string,object>)((System.Collections.ArrayList)doc["routes"])[0])["zones"] as System.Collections.ArrayList;
        for (int pass = 5; pass <= 6; pass++) {
            byte[] bytes = File.ReadAllBytes(Benchmark.PathFile(run,pass));
            string digest, written = Encoding.ASCII.GetString(bytes);
            using (var sha = System.Security.Cryptography.SHA256.Create()) digest = String.Concat(sha.ComputeHash(bytes).Select(x => x.ToString("x2")));
            Need(digest == (string)((Dictionary<string,object>)zonesDoc[pass - 1])["path_sha256"] && bytes[0] == (byte)'s' && !written.Contains("\r")
                && written.Split('\n')[0] == "seconds,x,y,z,pitch_deg,yaw_deg" && written.EndsWith("\n",StringComparison.Ordinal),"camera: the path of pass " + pass);
        }
        Need(File.ReadAllText(Benchmark.PathFile(run,6)).Split('\n')[1] == "0.0,-2054.644,-5476.835,16.679,-6.0,-4.195","camera: the drive's first sample as VIrage's runner writes it");

        string scenario = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        var rule = new System.Text.RegularExpressions.Regex("^[a-z0-9][a-z0-9-]{0,63}$");
        var actor = new BenchRoute { Name = "virage-reference", Track = "virage-reference", Commit = cam.Commit, Zones = Benchmark.Builtin.Zones };
        Need(Benchmark.Label(cam,scenario) == "virage-cam-67c564a-ba7816bf" && Benchmark.Label(Benchmark.Builtin,scenario) == "virage-" + Benchmark.VirageCommit.Substring(0,7) + "-ba7816bf"
            && Benchmark.Label(actor,scenario) == "virage-67c564a-ba7816bf" && Benchmark.Label(cam,null) == "virage-cam-67c564a"
            && new[]{ cam, Benchmark.Builtin, actor }.All(r => rule.IsMatch(Benchmark.Label(r,scenario))),"camera: the labels");
        var ours = new Benchmark.Timing();
        Need(Math.Abs(Benchmark.Estimate(plan,ours,cam) - (84 + 6 * 20.6 + 449 + Benchmark.ExitGraceSeconds)) < 1e-9,"camera: duration " + Benchmark.Estimate(plan,ours,cam));
        Need(Benchmark.MostRunsOf(6,true) == 9 && Benchmark.Plan(true,10,cam).Count == 60 && Benchmark.Plan(false,10,cam).Count == 60
            && Benchmark.Plan(true,10,Benchmark.Builtin).Count == 55,"camera: a series within 64 passes");
        Need(Shell.FlightLimit(cam,6) == 184 && Shell.FlightLimit(cam,5) == 58 && Shell.FlightLimit(Benchmark.Builtin,4) == 63 && Shell.FlightLimit(cam,7) == 72,"camera: a flight's limit");
        var noneYet = new List<Benchmark.Event>();
        Need(Math.Abs(Benchmark.SecondsLeft(noneYet,1000000000000L,plan,ours,1000000000000L,cam).Value - (84 + 6 * 20.6 + 449)) < 1e-6,"camera: time left at the start");

        Benchmark.SavePlan(run,plan,0,0,cam);
        string planText = File.ReadAllText(Path.Combine(run,Benchmark.PlanFile));
        var back = Benchmark.RouteOf(run);
        Need(back.Name == "virage-reference" && !back.Builtin && back.Camera && back.Commit == cam.Commit && back.Zones.Select(z => z.Seconds).SequenceEqual(cam.Zones.Select(z => z.Seconds))
            && Benchmark.ReadPlan(run).Count == 6 && System.Text.RegularExpressions.Regex.Matches(planText,"\"zone\"").Count == 6 && !planText.Contains("\"config"),"camera: the plan says its route");
        string plain = Path.Combine(root,"builtin-plan"); Directory.CreateDirectory(plain);
        Benchmark.SavePlan(plain,Benchmark.Plan(false,1,Benchmark.Builtin),0,0,Benchmark.Builtin);
        Need(Benchmark.RouteOf(plain).Builtin && Benchmark.RouteOf(Path.Combine(root,"no-plan-here")).Builtin,"camera: the built-in route read back, and for a plan of an earlier launcher");

        var whole = new StandIn(Path.Combine(root,"camera-whole"));
        Benchmark.SavePlan(whole.Folder,plan,0,0,cam);
        whole.Frames(20,40); whole.Event("anchor","player");
        for (int z = 1; z <= 6; z++) Pass(whole,z,z,25,0,0,false,cam);
        whole.Event("finish","session"); whole.Write();
        var result = Benchmark.Compute(whole.Folder);
        Need(result.Status == "complete" && result.Zones.Count == 6 && result.Zones.All(s => s != null) && result.Measured == 6 && result.FpsOfZones.HasValue,
            "camera: a whole run (" + result.Status + " " + result.Failure + " " + result.FailureCause + " " + result.FailureDetail + ")");
        Benchmark.Save(whole.Folder,result);
        var saved = Benchmark.ReadJson(Path.Combine(whole.Folder,"results.json"));
        Need((string)saved["track"] == "virage-reference" && (string)saved["route"] == "virage-reference" && (string)saved["virage_commit"] == cam.Commit
            && ((System.Collections.ArrayList)saved["zones"]).Count == 6 && File.ReadAllLines(Path.Combine(whole.Folder,"summary.csv")).Length == 8,"camera: results.json");
        var record = BenchHistory.Read(whole.Folder);
        Need(record != null && record.Zones.Length == 6 && record.Zones[5].HasValue && record.Route == "virage-reference"
            && BenchHistory.Csv(new List<BenchRecord> { record }).Split('\n')[0].Contains("zone6_fps"),"camera: the history reads its six zones");
        var one = new StandIn(Path.Combine(root,"builtin-one"));
        Benchmark.SavePlan(one.Folder,new List<BenchPass> { new BenchPass { Zone = 1, Round = 1 } },0,0,Benchmark.Builtin);
        one.Frames(20,40); one.Event("anchor","player"); Pass(one,1,1,25); one.Event("finish","session"); one.Write();
        Benchmark.Save(one.Folder,Benchmark.Compute(one.Folder));
        var builtin = Benchmark.ReadJson(Path.Combine(one.Folder,"results.json"));
        Need((string)builtin["track"] == "virage-reference" && (string)builtin["route"] == Benchmark.BuiltinRoute && (string)builtin["virage_commit"] == Benchmark.VirageCommit,
            "camera: the built-in route's results as before");

        string tracks = Path.Combine(root,Benchmark.TracksFile); File.WriteAllText(tracks,text);
        string tracksBefore = Benchmark.TracksForTests, variableBefore = Environment.GetEnvironmentVariable(Benchmark.RouteVariable);
        var routeBefore = Benchmark.RouteForTests;
        try {
            Benchmark.TracksForTests = tracks; Benchmark.RouteForTests = null;
            Environment.SetEnvironmentVariable(Benchmark.RouteVariable,null);
            Need(Benchmark.Routes().Select(r => r.Name).SequenceEqual(new[]{ Benchmark.BuiltinRoute, "virage-reference" }) && Benchmark.Current.Name == Benchmark.DefaultRoute,
                "camera: the routes offered, the default one");
            Environment.SetEnvironmentVariable(Benchmark.RouteVariable,"virage-reference");
            Need(Benchmark.Current.Camera && Benchmark.Current.Zones.Length == 6,"camera: chosen by " + Benchmark.RouteVariable);
            Environment.SetEnvironmentVariable(Benchmark.RouteVariable,"virage-nothing");
            Need(Benchmark.Current.Name == Benchmark.DefaultRoute,"camera: a route not offered is the default one");
            Benchmark.TracksForTests = Path.Combine(root,"no-tracks.json");
            Environment.SetEnvironmentVariable(Benchmark.RouteVariable,"virage-reference");
            Need(Benchmark.Current.Builtin && Benchmark.Routes().Count == 1,"camera: without tracks.json, the built-in route alone");
        } finally { Benchmark.TracksForTests = tracksBefore; Benchmark.RouteForTests = routeBefore; Environment.SetEnvironmentVariable(Benchmark.RouteVariable,variableBefore); }
        Need(Benchmark.ReadTracks("{}").Count == 0 && Benchmark.ReadTracks("not json").Count == 0
            && Benchmark.ReadTracks(text.Replace("\"FLIGHT_STEP_MS\"","\"FLIGHT_PATH\"")).Count == 0
            && Benchmark.ReadTracks(text.Replace("\"motion\": \"camera\"","\"motion\": \"actor\"")).Count == 0
            && Benchmark.ReadTracks(text.Replace("\"name\": \"virage-reference\"","\"name\": \"" + Benchmark.BuiltinRoute + "\"")).Count == 0
            && Benchmark.ReadTracks(text.Replace("\"version\": 1","\"version\": 2")).Count == 0,"camera: routes left out");

        string[] codes = { "flight_path_unreadable", "flight_path_invalid", "flight_path_needs_camera", "flight_path_start_mismatch", "script_camera_no_owner_tick_in_host",
            "script_camera_native_missing", "script_camera_no_owner_tick", "script_camera_not_created", "camera_telemetry_unavailable", "camera_not_on_route" };
        Func<string,bool,string> said = (code,aloft) => String.Join("|",Benchmark.StopText(code,aloft));
        Need(codes.Take(4).All(code => Benchmark.StopKind(code,false) == "setup" && said(code,false) == "benchStop_config|benchWhat_setup")
            && Benchmark.StopKind("script_camera_native_missing",false) == "setup" && said("script_camera_no_owner_tick_in_host",false) == "benchStop_hook|benchWhat_setup"
            && Benchmark.StopKind("script_camera_not_created",false) == "start" && said("script_camera_no_owner_tick",false) == "benchStop_script_camera|benchWhat_plugin"
            && Benchmark.StopKind("camera_telemetry_unavailable",true) == "setup" && said("camera_telemetry_unavailable",true) == "benchStop_actor_telemetry_unavailable|benchAdvice_disk"
            && Benchmark.StopKind("camera_not_on_route",true) == "flight" && Benchmark.StopKind("camera_not_on_route",false) == "start"
            && said("camera_not_on_route",true) == "benchStop_camera_not_on_route|benchAdvice_slow" && codes.All(code => Benchmark.StopKind(code,true) != "unknown"),
            "camera: VIrage's camera stop codes");

        var keys = codes.SelectMany(code => new[]{ true, false }.SelectMany(f => Benchmark.StopText(code,f))).Where(k => k != null)
            .Concat(cam.Zones.Concat(Benchmark.Builtin.Zones).Select(z => Shell.PlaceKey(z.Part)))
            .Concat(new[]{ "benchByCamera", "benchByRoute", "benchCfgZonesAll", "benchSet_route", "benchZoneName" }).Distinct().ToList();
        foreach (string language in Locale.Codes) {
            var l = new Locale(language);
            var missing = keys.Where(k => !l.Strings.ContainsKey(k) || l.Strings[k].Trim().Length == 0).ToList();
            Need(missing.Count == 0,"camera: " + language + " lacks " + String.Join(", ",missing));
            Need(l.T("benchByCamera",6).Contains("6") && l.T("benchByRoute",5).Contains("5") && l.T("benchCfgZonesAll",6).Contains("6"),"camera: " + language + ": the counts said");
            Need(cam.Zones.Select(z => l.T(Shell.PlaceKey(z.Part))).Distinct().Count() == 6 && Benchmark.Builtin.Zones.Select(z => l.T(Shell.PlaceKey(z.Part))).Distinct().Count() == 5,
                "camera: " + language + ": a name for each zone");
        }
        Console.WriteLine("benchCamera: VIrage 67c564a's camera reference read (6 zones, 60/60/60/51/46/172 s, two paths, the drive's hour changes), its settings and path files as VIrage's runner writes them, "
            + "labels virage-cam- and virage- (built in), plan and route read back, 184 s limit for the drive, a whole run computed, " + Benchmark.RouteVariable + ", camera stop codes, seven languages: PASS");
    }
    internal static void CameraDump(string root) {
        string dump = Environment.GetEnvironmentVariable("KELVAROQ_BENCH_DUMP");
        if (String.IsNullOrWhiteSpace(dump)) throw new InvalidOperationException("benchCameraDump: set KELVAROQ_BENCH_DUMP to the folder to write");
        dump = Path.GetFullPath(dump.Trim()).TrimEnd('\\','/');
        Directory.CreateDirectory(dump);
        string given = (Environment.GetEnvironmentVariable("KELVAROQ_BENCH_TRACKS") ?? "").Trim(), installed = Path.Combine(Benchmark.Folder,Benchmark.TracksFile), text, source;
        if (given.Length > 0) { text = File.ReadAllText(given,Encoding.UTF8); source = given; }
        else if (File.Exists(installed)) { text = File.ReadAllText(installed,Encoding.UTF8); source = installed; }
        else { text = Fixture(CameraFixture); source = "the tests' copy of VIrage 67c564a's tracks"; }
        string name = (Environment.GetEnvironmentVariable(Benchmark.RouteVariable) ?? "").Trim();
        if (name.Length == 0) name = "virage-reference";
        var route = Benchmark.ReadTracks(text).FirstOrDefault(r => r.Name == name);
        if (route == null) throw new InvalidOperationException("benchCameraDump: no route " + name + " in " + source);
        bool hook = Benchmark.Available;
        if (hook) Shell.PrepareHook(dump);
        Directory.CreateDirectory(Path.Combine(dump,"metrics"));
        Directory.CreateDirectory(Path.Combine(dump,"data"));
        File.WriteAllText(Path.Combine(dump,"flight-input.txt"),"");
        var plan = Benchmark.Plan(false,1,route);
        Benchmark.SavePlan(dump,plan,0,0,route);
        int paths = Benchmark.WritePaths(dump,plan,route);
        var env = Shell.BenchVariables(dump,plan,route,false,null);
        var lines = env.OrderBy(p => p.Key,StringComparer.Ordinal).Select(p => p.Key + "=" + p.Value.Replace(dump,"<run>")).ToList();
        File.WriteAllText(Path.Combine(dump,"env.txt"),String.Join("\n",lines) + "\n",new UTF8Encoding(false));
        Console.WriteLine("benchCameraDump: route " + route.Name + " (VIrage " + (route.Commit ?? Benchmark.VirageCommit).Substring(0,7) + ", " + route.Zones.Length + " zones, "
            + plan.Count + " passes, " + paths + " camera paths) from " + source + " in " + dump + ": bench-plan.json, env.txt (" + lines.Count + " variables), "
            + (hook ? "shvi\\ copied from " + Benchmark.Folder : "no shvi\\ (this installation has no benchmark mod: copy it as PrepareBench does)")
            + "; data\\ is empty: put the save and the title's settings there; label " + Benchmark.Label(route,null) + "-<scenario 8>");
    }
    internal static void PastRuns() {
        var t0 = new DateTime(2026,12,7,10,0,0,DateTimeKind.Utc);
        Func<int,string,double?,BenchRecord> old = (minutes,status,fps) => new BenchRecord { Folder = "r" + minutes, At = t0.AddMinutes(minutes), Launcher = "0.3.1-test.13",
            Status = status, Fps = fps, Low1 = fps.HasValue ? (double?)(fps.Value / 4) : null, Over100 = fps.HasValue ? (int?)7 : null };
        var runs = new List<BenchRecord> { old(0,"complete",28.8), old(10,"incomplete",null), old(20,"complete",30.1), old(30,"incomplete",null), old(40,"incomplete",null), old(50,"complete",23.5) };
        var crash = old(60,"failed",null); crash.Failure = "crashed"; runs.Add(crash);
        var listed = BenchHistory.Listed(runs,true);
        Need(listed.Count == 4 && listed.All(r => r.Outcome != "interrupted") && listed.Contains(crash) && BenchHistory.Listed(runs,false).Count == 7,"interrupted runs hidden, the crash kept");
        var columns = new[]{ "console", "settings", "card", "fps", "low1", "over", "duration" };
        Need(columns.Where(c => BenchHistory.Shows(listed,c)).SequenceEqual(new[]{ "fps", "low1", "over" }),"empty columns left out: "
            + String.Join(",",columns.Where(c => BenchHistory.Shows(listed,c))));
        Need(!BenchHistory.Shows(BenchHistory.Listed(runs,false).Where(r => !r.Complete).ToList(),"fps"),"no figure column for interrupted runs only");
        var now = old(70,"complete",31.0); now.Duration = 868;
        now.Settings = new Dictionary<string,object> { {"console","series-x"}, {"upscaler","dlss"}, {"frame_generation","off"}, {"gpu","NVIDIA GeForce RTX 5080"} };
        listed.Add(now);
        Need(columns.Where(c => BenchHistory.Shows(listed,c)).SequenceEqual(new[]{ "console", "settings", "fps", "low1", "over", "duration" }),"filled columns shown, one card not");
        var other = old(80,"complete",40.0);
        other.Settings = new Dictionary<string,object> { {"console","series-x"}, {"gpu","NVIDIA GeForce RTX 4070"} };
        listed.Add(other);
        Need(BenchHistory.Shows(listed,"card"),"the card when the runs had two");
        Func<double,double,string> scale = (lo,hi) => String.Join(",",BenchHistory.Ticks(lo,hi).Select(v => v.ToString(System.Globalization.CultureInfo.InvariantCulture)));
        Need(scale(4.6,32.3) == "0,10,20,30,40","scale 4.6 to 32.3: " + scale(4.6,32.3));
        Need(scale(24.1,41.6) == "20,25,30,35,40,45","scale 24.1 to 41.6: " + scale(24.1,41.6));
        Need(scale(59.2,61.0) == "59,60,61","scale 59.2 to 61: " + scale(59.2,61.0));
        Need(scale(30,30) == "30,31","scale of one value: " + scale(30,30));
        Need(scale(8,142) == "0,50,100,150","scale 8 to 142: " + scale(8,142));
        foreach (var pair in new[]{ new[]{ 0.4, 7.7 }, new[]{ 12.0, 95.0 }, new[]{ 3.0, 240.0 }, new[]{ 33.3, 33.9 } }) {
            var ticks = BenchHistory.Ticks(pair[0],pair[1]);
            double step = ticks[1] - ticks[0];
            Need(ticks.Length >= 2 && ticks.Length <= 6 && ticks[0] <= pair[0] && ticks[ticks.Length - 1] >= pair[1] && ticks.All(v => Math.Abs(v / step - Math.Round(v / step)) < 1e-6)
                && new[]{ 1.0, 2, 5, 10, 20, 50, 100 }.Contains(step),"round scale " + pair[0] + " to " + pair[1] + ": " + scale(pair[0],pair[1]));
        }
        Console.WriteLine("pastRuns: interrupted runs hidden, crash kept, empty columns left out, card column, round scale: PASS");
    }
}
}
