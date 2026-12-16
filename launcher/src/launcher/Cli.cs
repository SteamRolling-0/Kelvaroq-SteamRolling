// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static partial class Cli {
    internal const int Ok = 0, Failed = 1, Usage = 2, NoGame = 3, Busy = 4, Interrupted = 5, Refused = 6, Consent = 7, Quota = 8;
    internal const int Schema = 1;
    internal const string SendRemoved = "Sending results was removed in test.46: results stay on this PC.";
    static readonly string[] AllCommands = {"list","prepare","warmup","launch","bench","settings","config","status","schema","profile","results","sessions","shots","stop","changelog","help"};
    internal static IEnumerable<string> Commands {
        get { return CliChangelog.Enabled ? AllCommands : AllCommands.Where(c => c != "changelog"); }
    }
    static readonly string[] WithGame = {"prepare","warmup","launch","bench"};
    internal static HashSet<string> Words { get { return new HashSet<string>(Commands.Concat(Subs.Values.SelectMany(v => v))); } }
    static readonly Dictionary<string,string[]> Subs = new Dictionary<string,string[]> {
        {"settings",new[]{"catalogue","get","validate","apply","restore"}}, {"profile",new[]{"list","show","save","delete"}},
        {"results",new[]{"list","show","compare","frames","csv"}}, {"sessions",new[]{"list","show"}}, {"shots",new[]{"list","get","pair"}} };
    internal static readonly string[] Reasons = {
        "agent_disabled","agent_unavailable",
        "consent_refused","consent_timeout",
        "on_battery","player_busy_fullscreen","session_locked","pc_busy",
        "window_busy","prep_running","engine_running","prep_incomplete","first_screens",
        "value_not_offered","forbidden_variable","heavy_instrumentation","budget_exceeded",
        "player_wants_to_play",
        "quota_local","quota_server","intake_refused","intake_not_ready",
        "not_found","bad_id","outside_root","too_large","not_comparable","no_job",
        "profile_changes_disabled","output_disabled","job_store_unavailable"};
    internal sealed class Request {
        internal string Command, Sub, Game, Level = "essential", Console, Lang, Profile, Sweep;
        internal bool Json, Help, Warm;
        internal bool PrepEssential;
        internal List<string> Words = new List<string>();
        internal int[] Zones;
        internal string[] Values;
        internal int ReferenceRuns = CliBench.ReferenceRuns;
        internal string Origin = "cli";
        internal string Job;
        internal bool Agent { get { return Origin == "agent"; } }
        internal string ApprovedSettings;
        internal string ApprovedChange;
        internal string Owner;
        internal int Cursor, Wait;
        internal bool Inline;
        internal string Input;
        internal string Scope = "all", Detail;
        internal int? Zone;
        internal int StepMs = 100, Offset, Limit = -1, MaxWidth = CliShots.DefaultWidth;
        internal int[] Crop;
        internal bool WaitPrep;
        internal int Timeout = 3600;
        internal string From, Backup;
        internal List<KeyValuePair<string,string>> Sets = new List<KeyValuePair<string,string>>();
        internal string Matrix, MatrixFile, Strategy = "oat", Order = "interleaved", Throwaway = "auto", Shots = "default", Resume;
        internal int? Seed, MaxGames;
        internal int Repeat = 1;
        internal bool DryRun, AllowIncompletePrep;
        internal bool Matrixed { get { return Sets.Count > 0 || Matrix != null || MatrixFile != null || Resume != null; } }
    }
    internal static bool ReadOnly(Request r) {
        return r != null && CliGate.RouteOf(r) == CliGate.Route.Info;
    }
    static readonly Regex OwnerWord = new Regex(@"^[0-9a-f]{32}$");
    internal static string Input(Request r) {
        if (r.Input == null) r.Input = Confined.ReadInput(Presets.MostBytes);
        return r.Input;
    }
    static readonly Regex SetWord = new Regex(@"^([a-z][a-z0-9_]{0,63})=(.{1,64})$");
    static bool Int(string value,int least,int most,out int n) {
        return Int32.TryParse(value ?? "",NumberStyles.None,CultureInfo.InvariantCulture,out n) && n >= least && n <= most;
    }
    internal static Request Parse(string[] args,out string error) {
        error = null;
        var r = new Request();
        if (args.Length == 0) { r.Command = "help"; return r; }
        r.Command = args[0].ToLowerInvariant();
        if (r.Command == "send") { r.Json = args.Contains("--json"); return r; }
        if (!Commands.Contains(r.Command)) { error = "unknown command: " + args[0]; return null; }
        bool levelSaid = false, runsSaid = false, scopeSaid = false, sawFrames = false, sawShots = false;
        var positional = new List<string>();
        for (int i = 1; i < args.Length; i++) {
            string a = args[i];
            string value = i + 1 < args.Length ? args[i + 1] : null;
            int n;
            if (r.Command == "changelog" && a.StartsWith("-",StringComparison.Ordinal) && !CliChangelog.Options.Contains(a)) {
                error = CliChangelog.Usage; return null;
            }
            switch (a) {
                case "--json": r.Json = true; break;
                case "--help": case "-h": r.Help = true; break;
                case "--warm": r.Warm = true; break;
                case "--prep-essential": r.PrepEssential = true; break;
                case "--lang":
                    if (r.Command == "changelog") {
                        if (!Locale.Codes.Contains(value)) { error = "--lang: " + String.Join(", ",Locale.Codes); return null; }
                    } else if (value != "en" && value != "fr") { error = "--lang: en or fr"; return null; }
                    r.Lang = value; i++; break;
                case "--job":
                    if (!AgentStore.IsJob(value)) { error = "--job: job:<yyyyMMdd>-<HHmmss>-<4 hex>"; return null; }
                    r.Job = value; i++; break;
                case "--owner":
                    if (!OwnerWord.IsMatch(value ?? "")) { error = "--owner: 32 hexadecimal digits"; return null; }
                    r.Owner = value; i++; break;
                case "--cursor":
                    if (!Int(value,0,10000000,out n)) { error = "--cursor: 0 or more"; return null; }
                    r.Cursor = n; i++; break;
                case "--wait":
                    if (!Int(value,1,50,out n)) { error = "--wait: 1 to 50 seconds"; return null; }
                    r.Wait = n; i++; break;
                case "--inline": r.Inline = true; break;
                case "--origin":
                    if (value != "agent" && value != "cli") { error = "--origin: agent or cli"; return null; }
                    r.Origin = value; i++; break;
                case "--level":
                    if (value != "essential" && value != "complete") { error = "--level: essential or complete"; return null; }
                    r.Level = value; levelSaid = true; i++; break;
                case "--console":
                    if (value != "series-x" && value != "series-s") { error = "--console: series-x or series-s"; return null; }
                    r.Console = value; i++; break;
                case "--profile":
                    if (String.IsNullOrWhiteSpace(value) || value.StartsWith("--",StringComparison.Ordinal) || value.IndexOfAny(new[]{'\\','/',':'}) >= 0 || value.Length > 64) {
                        error = "--profile: a preset's or a profile's name (a preset file goes in through Kelvaroq's Profiles, or profile save NAME --from - < file)"; return null;
                    }
                    r.Profile = value.Trim(); i++; break;
                case "--zones":
                    r.Zones = ParseZones(value,out error);
                    if (error != null) return null;
                    i++; break;
                case "--sweep":
                    if (value == null || GameMenu.Find(value) == null) { error = "--sweep: a setting's key (see \"kelvaroq-cli settings\")" + (value != null ? ", not " + value : ""); return null; }
                    r.Sweep = value; i++; break;
                case "--values":
                    if (String.IsNullOrWhiteSpace(value)) { error = "--values: the setting's values, separated by commas"; return null; }
                    r.Values = value.Split(',').Select(v => v.Trim()).Where(v => v.Length > 0).Distinct().ToArray(); i++; break;
                case "--reference-runs":
                    if (!Int(value,1,CliBench.MostReferenceRuns,out n)) { error = "--reference-runs: 1 to " + CliBench.MostReferenceRuns; return null; }
                    r.ReferenceRuns = n; runsSaid = true; i++; break;
                case "--scope":
                    if (!new[]{"graphics","title","overlay","all"}.Contains(value)) { error = "--scope: graphics, title, overlay or all"; return null; }
                    r.Scope = value; scopeSaid = true; i++; break;
                case "--detail":
                    if (value != "full" && value != "summary") { error = "--detail: full or summary"; return null; }
                    r.Detail = value; i++; break;
                case "--zone":
                    if (!Int(value,1,Benchmark.MostZones,out n)) { error = "--zone: 1 to " + Benchmark.MostZones; return null; }
                    r.Zone = n; sawFrames = true; i++; break;
                case "--step-ms":
                    if (!Int(value,10,10000,out n)) { error = "--step-ms: 10 to 10000"; return null; }
                    r.StepMs = n; sawFrames = true; i++; break;
                case "--offset":
                    if (!Int(value,0,100000000,out n)) { error = "--offset: a line number, 0 or more"; return null; }
                    r.Offset = n; i++; break;
                case "--limit":
                    if (!Int(value,1,100000,out n)) { error = "--limit: 1 to 100000"; return null; }
                    r.Limit = n; i++; break;
                case "--max-width":
                    if (!Int(value,CliShots.LeastWidth,CliShots.MostWidth,out n)) { error = "--max-width: " + CliShots.LeastWidth + " to " + CliShots.MostWidth; return null; }
                    r.MaxWidth = n; sawShots = true; i++; break;
                case "--crop": {
                    var parts = (value ?? "").Split(',');
                    var crop = new int[4];
                    if (parts.Length != 4 || !Int(parts[0],0,16384,out crop[0]) || !Int(parts[1],0,16384,out crop[1]) || !Int(parts[2],16,16384,out crop[2]) || !Int(parts[3],16,16384,out crop[3])) {
                        error = "--crop: x,y,w,h in the original's pixels (w and h 16 or more)"; return null;
                    }
                    r.Crop = crop; sawShots = true; i++; break;
                }
                case "--wait-prep": r.WaitPrep = true; break;
                case "--timeout":
                    if (!Int(value,1,86400,out n)) { error = "--timeout: 1 to 86400 seconds"; return null; }
                    r.Timeout = n; i++; break;
                case "--from":
                    if (value != "-") { error = "--from: - (the standard input: profile save NAME --from - < file.json)"; return null; }
                    r.From = value; i++; break;
                case "--backup":
                    if (String.IsNullOrWhiteSpace(value)) { error = "--backup: a backup's id (see \"settings restore --help\")"; return null; }
                    r.Backup = value; i++; break;
                case "--set": {
                    var m = SetWord.Match(value ?? "");
                    if (!m.Success) { error = "--set: key=value (a setting of \"kelvaroq-cli settings\")"; return null; }
                    r.Sets.Add(new KeyValuePair<string,string>(m.Groups[1].Value,m.Groups[2].Value.Trim())); i++; break;
                }
                case "--matrix":
                    if (String.IsNullOrWhiteSpace(value) || value.Length > 4096) { error = "--matrix: \"key=a,b;key2=c,d\" or a JSON object"; return null; }
                    r.Matrix = value; i++; break;
                case "--matrix-file":
                    if (value != "-") { error = "--matrix-file: - (the standard input: bench GAME --matrix-file - < matrix.json)"; return null; }
                    r.MatrixFile = value; i++; break;
                case "--strategy":
                    if (value != "oat" && value != "grid") { error = "--strategy: oat or grid"; return null; }
                    r.Strategy = value; i++; break;
                case "--order":
                    if (value != "interleaved" && value != "random") { error = "--order: interleaved or random"; return null; }
                    r.Order = value; i++; break;
                case "--seed":
                    if (!Int(value,0,Int32.MaxValue,out n)) { error = "--seed: a whole number, 0 or more"; return null; }
                    r.Seed = n; i++; break;
                case "--max-games":
                    if (!Int(value,1,AgentPolicy.MostGames,out n)) { error = "--max-games: 1 to " + AgentPolicy.MostGames; return null; }
                    r.MaxGames = n; i++; break;
                case "--throwaway":
                    if (value != "auto" && value != "on" && value != "off") { error = "--throwaway: auto, on or off"; return null; }
                    r.Throwaway = value; i++; break;
                case "--repeat":
                    if (!Int(value,1,5,out n)) { error = "--repeat: 1 to 5"; return null; }
                    r.Repeat = n; i++; break;
                case "--shots":
                    if (value != "default" && value != "all" && value != "off") { error = "--shots: default, all or off"; return null; }
                    r.Shots = value; i++; break;
                case "--dry-run": r.DryRun = true; break;
                case "--resume":
                    if (String.IsNullOrWhiteSpace(value)) { error = "--resume: a sweep's id (sweep:<folder>)"; return null; }
                    r.Resume = value; i++; break;
                case "--allow-incomplete-prep": r.AllowIncompletePrep = true; break;
                default:
                    if (a.StartsWith("-",StringComparison.Ordinal) && a != "-") { error = "unexpected argument: " + a; return null; }
                    positional.Add(a); break;
            }
        }
        if (r.Help || r.Command == "help") return r;
        string[] subs;
        if (Subs.TryGetValue(r.Command,out subs)) {
            if (positional.Count > 0 && subs.Contains(positional[0].ToLowerInvariant())) { r.Sub = positional[0].ToLowerInvariant(); positional.RemoveAt(0); }
            else if (r.Command == "settings" && positional.Count > 0) { error = "settings: get, validate, apply or restore, not " + positional[0]; return null; }
            else r.Sub = subs[0];
        }
        if (WithGame.Contains(r.Command)) {
            if (positional.Count > 1) { error = "unexpected argument: " + positional[1]; return null; }
            r.Game = positional.FirstOrDefault();
            if (String.IsNullOrWhiteSpace(r.Game) && r.Resume == null) { error = r.Command + ": which game? Its number in \"list\", its title or its path."; return null; }
        } else r.Words = positional;
        error = Check(r,levelSaid,runsSaid,scopeSaid,sawFrames,sawShots);
        if (error != null) return null;
        if (r.Command == "warmup") r.Level = "complete";
        return r;
    }
    static string Check(Request r,bool levelSaid,bool runsSaid,bool scopeSaid,bool sawFrames,bool sawShots) {
        Func<int,int,string> words = (least,most) => r.Words.Count < least ? (r.Command + (r.Sub != null ? " " + r.Sub : "") + ": " + (least == 1 ? "which one?" : least + " words expected"))
            : r.Words.Count > most ? "unexpected argument: " + r.Words[most] : null;
        string said;
        switch (r.Command) {
            case "changelog":
                if (r.Words.Count > 1 || (r.Words.Count == 1 && ReleaseNumber.Parse(r.Words[0]) == null)) return CliChangelog.Usage;
                break;
            case "list": case "config": case "schema": case "stop":
                if ((said = words(0,0)) != null) return said;
                break;
            case "status":
                if ((said = words(0,1)) != null) return said;
                if (r.Job != null && r.Words.Count > 0) return "status --job: the job only, no game";
                r.Game = r.Words.FirstOrDefault();
                if (r.WaitPrep && r.Game == null) return "--wait-prep: which game? (status <game> --wait-prep)";
                break;
            case "settings":
                if (r.Sub == "catalogue" && (said = words(0,0)) != null) return said;
                if ((r.Sub == "get" || r.Sub == "apply" || r.Sub == "restore") && (said = words(1,1)) != null) return said;
                if (r.Sub == "validate" && (said = words(1,1)) != null) return said;
                if (r.Sub == "validate" && r.Words[0] != "-") return "settings validate -: the settings on the standard input (settings validate - < file.json)";
                if (r.Sub == "get" || r.Sub == "apply" || r.Sub == "restore") r.Game = r.Words[0];
                if (r.Sub == "apply" && r.Profile == null) return "settings apply: --profile <name> (a profile of \"kelvaroq-cli profile list\", or a preset's name)";
                if (r.Sub != "catalogue" && scopeSaid) return "--scope: the catalogue only (kelvaroq-cli settings --scope ...)";
                if (r.Backup != null && r.Sub != "restore") return "--backup: settings restore only";
                break;
            case "profile":
                if (r.Sub == "list" && (said = words(0,0)) != null) return said;
                if (r.Sub != "list" && (said = words(1,1)) != null) return said;
                if (r.Sub == "save" && r.From == null && r.Sets.Count == 0) return "profile save: --from - (the standard input) or --set key=value";
                if (r.Sub != "save" && (r.From != null || r.Sets.Count > 0)) return "--from and --set: profile save only";
                break;
            case "results":
                if (r.Sub == "list" && (said = words(0,0)) != null) return said;
                if ((r.Sub == "show" || r.Sub == "frames" || r.Sub == "csv") && (said = words(1,1)) != null) return said;
                if (r.Sub == "compare" && (said = words(2,2)) != null) return said;
                if (sawFrames && r.Sub != "frames") return "--zone and --step-ms: results frames only";
                if (r.Detail != null && r.Sub != "show") return "--detail: results show only";
                break;
            case "sessions":
                if ((said = words(r.Sub == "list" ? 0 : 1,r.Sub == "list" ? 0 : 1)) != null) return said;
                break;
            case "shots":
                if ((r.Sub == "list") && (said = words(1,1)) != null) return said;
                if ((r.Sub == "get" || r.Sub == "pair") && (said = words(2,2)) != null) return said;
                if ((sawShots || r.Inline) && r.Sub != "get") return "--max-width, --crop and --inline: shots get only";
                break;
        }
        if (r.Command != "settings" && scopeSaid) return "--scope: settings only";
        if (r.Command != "results" && (sawFrames || r.Detail != null)) return "--zone, --step-ms and --detail: results only";
        if (r.Command != "shots" && sawShots) return "--max-width and --crop: shots get only";
        if (r.Offset > 0 && r.Command != "results") return "--offset: results only";
        if (r.Limit > 0 && r.Command != "results" && !(r.Command == "sessions" && r.Sub == "list")) return "--limit: results and sessions list only";
        if (r.WaitPrep && r.Command != "status") return "--wait-prep: status only";
        if (r.Backup != null && r.Command != "settings") return "--backup: settings restore only";
        if (r.From != null && r.Command != "profile") return "--from: profile save only";
        if ((r.Command == "list" || r.Command == "config" || r.Command == "schema" || r.Command == "stop") && r.Console != null) return r.Command + " takes no console";
        if (r.Command == "settings" && r.Console != null) return "settings takes no console";
        if (levelSaid && r.Command != "prepare") return r.Command + " takes no level (warmup is the complete preparation)";
        if (r.Profile != null && r.Command != "launch" && r.Command != "bench" && !(r.Command == "settings" && r.Sub == "apply")) return "--profile: launch, bench and settings apply only";
        if (r.Agent && r.Profile != null && (r.Profile.IndexOfAny(new[]{'\\','/',':'}) >= 0 || r.Profile.EndsWith(".json",StringComparison.OrdinalIgnoreCase))) return "--profile: an agent gives a profile's name, never a file";
        if (r.Zones != null && r.Command != "bench") return "--zones: bench only";
        if (r.PrepEssential && r.Command != "bench") return "--prep-essential: bench only";
        if (r.Warm && (r.Command != "bench" || r.Sweep != null || r.Matrixed)) return "--warm: bench without --sweep or a matrix only";
        if (r.Sweep != null && r.Command != "bench") return "--sweep: bench only";
        if ((r.Values != null || runsSaid) && r.Sweep == null) return (r.Values != null ? "--values" : "--reference-runs") + ": with --sweep only";
        if (r.Values != null) {
            var s = GameMenu.Find(r.Sweep);
            var wrong = r.Values.FirstOrDefault(v => v != "default" && !s.Choices.Contains(v));
            if (wrong != null) return "--values: " + wrong + " is not a value of " + s.Key + " (" + String.Join(", ",s.Choices) + ", or default)";
        }
        bool matrixWords = r.Matrix != null || r.MatrixFile != null || r.Strategy != "oat" || r.Order != "interleaved" || r.Seed.HasValue || r.MaxGames.HasValue
            || r.Throwaway != "auto" || r.Repeat != 1 || r.Shots != "default" || r.DryRun || r.Resume != null || r.AllowIncompletePrep;
        if (r.Sets.Count > 0 && r.Command != "bench" && r.Command != "profile") return "--set: bench and profile save only";
        if (matrixWords && r.Command != "bench") return "--matrix, --strategy, --order, --seed, --max-games, --throwaway, --repeat, --shots, --dry-run, --resume: bench only";
        if (r.Command == "bench" && r.Sweep != null && r.Matrixed) return "--sweep and a matrix (--set, --matrix, --resume): one or the other";
        if (r.Matrix != null && r.MatrixFile != null) return "--matrix and --matrix-file: one or the other";
        if (r.Seed.HasValue && r.Order != "random") return "--seed: with --order random only";
        if (r.Resume != null && (r.Matrix != null || r.MatrixFile != null || r.Sets.Count > 0)) return "--resume: the sweep's own plan, nothing else";
        if (r.Command == "bench" && r.Resume == null && r.Game == null) return "bench: which game?";
        if (r.Job != null && !r.Agent) return "--job: an agent's job only (--origin agent)";
        if (r.Job != null && r.Command != "bench" && r.Command != "prepare" && r.Command != "warmup" && r.Command != "settings" && r.Command != "status" && r.Command != "stop")
            return "--job: a job's command, status or stop only";
        if (r.Owner != null && !r.Agent) return "--owner: an agent's session only (--origin agent)";
        if ((r.Cursor > 0 || r.Wait > 0) && !(r.Command == "status" && r.Job != null)) return "--cursor and --wait: status --job only";
        if (r.Inline && r.Command != "shots") return "--inline: shots get only";
        return null;
    }
    static int[] ParseZones(string value,out string error) {
        error = null;
        if (value == "all") return null;
        var zones = new List<int>();
        foreach (var part in (value ?? "").Split(',')) {
            int z;
            if (!Int32.TryParse(part.Trim(),NumberStyles.None,CultureInfo.InvariantCulture,out z) || z < 1 || z > Benchmark.MostZones) {
                error = "--zones: zone numbers from 1 to " + Benchmark.MostZones + ", separated by commas (\"1,2\"), or all"; return null;
            }
            zones.Add(z);
        }
        return zones.Distinct().OrderBy(z => z).ToArray();
    }
    internal static string HelpLine() { return "kelvaroq-cli <command> --help [--lang en|fr]"; }
    internal static string Help(string lang) {
        if (lang == "fr") return String.Join(Environment.NewLine,
            "kelvaroq-cli : le lanceur Kelvaroq sans sa fenêtre, pour les scripts et les agents (docs/cli.md).",
            "",
            "  kelvaroq-cli list [--json]",
            "      Les jeux de la bibliothèque : numéro, titre, console, état des shaders.",
            "  kelvaroq-cli prepare <jeu> [--level essential|complete] [--console series-x|series-s] [--json]",
            "      Prépare les shaders du jeu. essential : ce qu'il faut pour jouer sans saccades ; complete : tous.",
            "  kelvaroq-cli warmup <jeu> [--console …] [--json]",
            "      La Préparation complète, comme le lanceur : la passe cachée d'abord sur une installation neuve.",
            "  kelvaroq-cli launch <jeu> [--profile <préréglage>] [--console …] [--json]",
            "      Lance le jeu et attend sa fin.",
            "  kelvaroq-cli bench <jeu> [--zones 1,2|all] [--warm] [--prep-essential] [--profile <préréglage>] [--console …] [--json]",
            "      Le banc intégré (toutes les zones, ou celles données) : par zone, fps, 1 % bas, images de plus de 100 ms.",
            "  kelvaroq-cli bench <jeu> --sweep <réglage> [--values a,b] [--zones 1,2] [--reference-runs 1-5] [--profile …] [--json]",
            "      Un passage court par valeur du réglage, comparé à la référence rejouée pour mesurer le bruit :",
            "      « sans effet mesurable » quand l'écart reste dans ce bruit.",
            "  kelvaroq-cli bench <jeu> [--set k=v]… [--matrix \"k=a,b;k2=c\"|--matrix-file -] [--strategy oat|grid]",
            "        [--order interleaved|random --seed n] [--max-games N] [--throwaway auto|on|off] [--repeat N]",
            "        [--shots default|all|off] [--dry-run] [--resume sweep:<dossier>] [--json]",
            "      Une matrice de réglages : contraintes respectées, références intercalées, bornes de 24 parties et 90 min.",
            "  kelvaroq-cli settings [--scope graphics|title|overlay|all] [--json]",
            "      Le catalogue des réglages : clés, valeurs, moment d'effet, variable qui s'impose.",
            "  kelvaroq-cli settings get <jeu> | validate - | apply <jeu> --profile P | restore <jeu> [--backup id]",
            "      Les valeurs effectives d'un jeu ; un fichier vérifié clé par clé ; un profil écrit après sauvegarde.",
            "  kelvaroq-cli config [--json]",
            "      Ce PC : cartes, processeur, mémoire, Windows, écrans, alimentation ; ce que le moteur a vu de chaque jeu.",
            "  kelvaroq-cli status [<jeu>] [--wait-prep [--timeout s]] [--json]",
            "      Ce qui tourne (moteur, fenêtre, tâche d'agent) et l'état des shaders ; --wait-prep attend la Préparation.",
            CliChangelog.Help("fr") + "  kelvaroq-cli schema [--json]",
            "      Les clés de chaque ligne JSON, les codes de retour et les reason_id.",
            "  kelvaroq-cli profile list | show <nom> | save <nom> (--from - | --set k=v…) | delete <nom>",
            "      Les profils d'agent (agent\\profiles), séparés des préréglages du joueur.",
            "  kelvaroq-cli results list | show <id> [--detail full] | compare <a> <b> | frames <id> [--zone z] [--step-ms 100]",
            "  kelvaroq-cli sessions list | show <id>",
            "      Les résultats des bancs et des séances mesurées ; frames : temps d'image par tranches, à-coups.",
            "  kelvaroq-cli shots list <id> | get <id> <nom> [--max-width 1280] [--crop x,y,w,h] | pair <a> <b>",
            "      Les captures d'un passage ; get en écrit une copie réduite dans agent\\view.",
            "  kelvaroq-cli stop [--json]",
            "      Arrête la tâche d'agent en cours (code 5 pour elle).",
            "  kelvaroq-cli send",
            "      Retiré en test.46 : les résultats restent sur ce PC.",
            "",
            "  <jeu> : son numéro dans « list », son titre ou le chemin de son exécutable.",
            "  <id> : run:<dossier>, sweep:<dossier>, sweep:<dossier>/step-<n> (results list les donne).",
            "  --profile : un préréglage enregistré dans le lanceur (son nom), un profil d'agent, ou un fichier de préréglage ;",
            "      appliqué à une copie des réglages du jeu, jamais aux siens (sauf settings apply).",
            "  --prep-essential : un jeu dont l'Essentiel est prêt est mesuré avant la fin de son Complet (de même avec",
            "      KELVAROQ_BENCH_ALLOW_ESSENTIAL=1) ; le passage est marqué préparation incomplète.",
            "  --json : un objet JSON par ligne (la progression, puis le résultat) ; sinon du texte.",
            "  --lang en|fr : la langue de cette aide.",
            "",
            "Codes de retour : 0 réussi, 1 échec, 2 arguments invalides, 3 jeu introuvable,",
            "4 occupé (la fenêtre du lanceur est occupée ou un moteur tourne : jamais deux sur la carte),",
            "5 interrompu, 6 refusé, 7 accord absent ou refusé, 8 quota atteint.");
        return String.Join(Environment.NewLine,
            "kelvaroq-cli: the Kelvaroq launcher without its window, for scripts and agents (docs/cli.md).",
            "",
            "  kelvaroq-cli list [--json]",
            "      The games of the library: number, title, console, shader state.",
            "  kelvaroq-cli prepare <game> [--level essential|complete] [--console series-x|series-s] [--json]",
            "      Prepares the game's shaders. essential: what it needs to run smoothly; complete: all of them.",
            "  kelvaroq-cli warmup <game> [--console ...] [--json]",
            "      The complete preparation, as the launcher does it: the hidden pass first on a new installation.",
            "  kelvaroq-cli launch <game> [--profile <preset>] [--console ...] [--json]",
            "      Starts the game and waits for its end.",
            "  kelvaroq-cli bench <game> [--zones 1,2|all] [--warm] [--prep-essential] [--profile <preset>] [--console ...] [--json]",
            "      The built-in benchmark (every zone, or those given): each zone's fps, 1% low, frames over 100 ms.",
            "  kelvaroq-cli bench <game> --sweep <setting> [--values a,b] [--zones 1,2] [--reference-runs 1-5] [--profile ...] [--json]",
            "      One short run a value of the setting, against the reference replayed to measure the noise:",
            "      \"no measurable effect\" when the change stays within that noise.",
            "  kelvaroq-cli bench <game> [--set k=v]... [--matrix \"k=a,b;k2=c\"|--matrix-file -] [--strategy oat|grid]",
            "        [--order interleaved|random --seed n] [--max-games N] [--throwaway auto|on|off] [--repeat N]",
            "        [--shots default|all|off] [--dry-run] [--resume sweep:<folder>] [--json]",
            "      A matrix of settings: its constraints kept, references interleaved, at most 24 games and 90 min.",
            "  kelvaroq-cli settings [--scope graphics|title|overlay|all] [--json]",
            "      The settings' catalogue: keys, values, when they apply, the variable that overrides them.",
            "  kelvaroq-cli settings get <game> | validate - | apply <game> --profile P | restore <game> [--backup id]",
            "      A game's values in effect; a file checked key by key; a profile written after a backup.",
            "  kelvaroq-cli config [--json]",
            "      This PC: cards, processor, memory, Windows, displays, power; what the engine saw of each game.",
            "  kelvaroq-cli status [<game>] [--wait-prep [--timeout s]] [--json]",
            "      What runs (an engine, the window, an agent's job) and the shaders' state; --wait-prep waits for the preparation.",
            CliChangelog.Help(lang) + "  kelvaroq-cli schema [--json]",
            "      The keys of each JSON line, the exit codes and the reason_id values.",
            "  kelvaroq-cli profile list | show <name> | save <name> (--from - | --set k=v...) | delete <name>",
            "      The agents' profiles (agent\\profiles), apart from the player's presets.",
            "  kelvaroq-cli results list | show <id> [--detail full] | compare <a> <b> | frames <id> [--zone z] [--step-ms 100]",
            "  kelvaroq-cli sessions list | show <id>",
            "      The benchmarks' and the measured sessions' results; frames: frame times by slices, stutters.",
            "  kelvaroq-cli shots list <id> | get <id> <name> [--max-width 1280] [--crop x,y,w,h] | pair <a> <b>",
            "      A run's captures; get writes a smaller copy into agent\\view.",
            "  kelvaroq-cli stop [--json]",
            "      Stops the agent's job under way (code 5 for it).",
            "  kelvaroq-cli send",
            "      Removed in test.46: results stay on this PC.",
            "",
            "  <game>: its number in \"list\", its title or the path of its executable.",
            "  <id>: run:<folder>, sweep:<folder>, sweep:<folder>/step-<n> (results list gives them).",
            "  --profile: a preset saved in the launcher (its name), an agent's profile, or an exported preset file;",
            "      applied to a copy of the game's settings, never to its own (but by settings apply).",
            "  --prep-essential: a game whose Essential is ready is measured before its Complete ends (likewise with",
            "      KELVAROQ_BENCH_ALLOW_ESSENTIAL=1); the run is marked as an incomplete preparation.",
            "  --json: one JSON object a line (progress, then the result); otherwise text.",
            "  --lang en|fr: the language of this help.",
            "",
            "Exit codes: 0 done, 1 failed, 2 wrong arguments, 3 game not found,",
            "4 busy (the launcher's window is busy or an engine runs: never two on the card),",
            "5 interrupted, 6 refused, 7 consent missing or refused, 8 quota reached.");
    }
    internal static int Settings(string scope = "all") {
        int n = 0;
        foreach (var s in GameMenu.Settings) {
            string kind = CliMatrix.ScopeOf(s);
            if (scope != "all" && scope != kind) continue;
            n++;
            string label = GameMenu.Label(s,"en",false);
            var d = SettingJson(s,label);
            Say("setting",d,s.Key + "  [" + String.Join(", ",s.Choices.Length > 12 ? s.Choices.Take(3).Concat(new[]{"…"}).Concat(s.Choices.Skip(s.Choices.Length - 1)) : s.Choices) + "]  " + label
                + (s.NoReader ? "  (no reader found in the game)" : ""));
        }
        Say("result",new Dictionary<string,object> { {"schema",Schema}, {"command","settings"}, {"scope",scope}, {"settings",n} },n + " setting(s).");
        return Ok;
    }
    internal static readonly string[] SettingKeys = {"event","key","label","applies","choices","no_reader","variable","scope","default","about","requires","agent"};
    internal static Dictionary<string,object> SettingJson(MenuSetting s,string label) {
        return new Dictionary<string,object> { {"event","setting"}, {"key",s.Key}, {"label",label}, {"applies",s.When}, {"choices",s.Choices.ToList()},
            {"no_reader",s.NoReader}, {"variable",s.Env}, {"scope",CliMatrix.ScopeOf(s)}, {"default",CliMatrix.DefaultOf(s)}, {"about",s.About},
            {"requires",CliMatrix.RulesOf(s.Key)}, {"agent",s.NoReader ? "no" : "bench"} };
    }

    internal static bool AsJson;
    internal static Action<string> Sink;
    internal static string JobHome, JobId;
    internal static void Say(string kind,Dictionary<string,object> fields,string text) {
        var d = new Dictionary<string,object> { {"event",kind} };
        if (fields != null) foreach (var p in fields) d[p.Key] = p.Value;
        if (JobId != null) AgentStore.JobEvent(JobHome,JobId,Files.Json.Serialize(d));
        if (AsJson) Out(Files.Json.Serialize(d));
        else if (text != null) Out(text);
    }
    internal static void Out(string line) {
        if (Sink != null) { Sink(line); return; }
        try { Console.Out.WriteLine(line); Console.Out.Flush(); } catch (IOException) {} catch (ObjectDisposedException) {}
    }
    internal static void Error(string message) { Error(message,null); }
    internal static string LastReason;
    internal static void Error(string message,string reason) {
        if (reason != null && !Reasons.Contains(reason)) throw new ArgumentException("reason_id not in the closed list: " + reason);
        LastReason = reason;
        var e = new Dictionary<string,object> { {"event","error"}, {"message",message} };
        if (reason != null) e["reason_id"] = reason;
        if (JobId != null) AgentStore.JobEvent(JobHome,JobId,Files.Json.Serialize(e));
        if (AsJson) { Out(Files.Json.Serialize(e)); return; }
        string line = "kelvaroq: " + message + (reason != null ? " [" + reason + "]" : "");
        if (Sink != null) { Sink(line); return; }
        try { Console.Error.WriteLine(line); Console.Error.Flush(); } catch (IOException) {} catch (ObjectDisposedException) {}
    }
    internal static int Sending() { return Fail(Usage,null,SendRemoved); }
    internal static int Fail(int code,string reason,string message) { Error(message,reason); return code; }
    [DllImport("kernel32.dll")] static extern bool AttachConsole(int processId);
    internal static void AttachParent() {
        try { if (!Console.IsOutputRedirected) AttachConsole(-1); } catch (Exception e) { if (!(e is IOException || e is EntryPointNotFoundException)) throw; }
    }
}
}
