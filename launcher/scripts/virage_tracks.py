# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""VIrage's routes (its tracks/*.toml at the pinned commit) as one JSON file the launcher reads.

  python scripts/virage_tracks.py TRACKS_DIR [--route NAME ...] [--commit SHA] -o tracks.json
  python scripts/virage_tracks.py --git REPO --rev REV [--route NAME ...] -o tracks.json

The launcher is C# 5 and has no TOML reader: this script reads the tracks once, at packaging time, the way VIrage's
runner does (track_config.read_track at VIrage 67c564a: includes, [override], camera paths, hour changes), and writes
for each zone of a route the plugin's settings exactly as VIrage's runner gives them (record.py pass_environment:
BENCHMARK_P<i>_<NAME> without its prefix, the values as Python writes them), and its camera path as the runner writes
it for the plugin (camera_path_csv), so that the launcher only copies them. Nothing of VIrage is imported or run: its
files are read as data. A route that needs what the launcher does not do (a [start_state] check of where the save
loads, port [environment] variables) is refused.

{"format":"kelvaroq-virage-tracks","version":1,"virage_commit":SHA|null,"routes":[{"name":"virage-reference",
 "track_sha256":..., "camera_nudge_s":25, "zones":[{"part":"island-road","pass":"day-night","motion":"camera",
 "seconds":60,"settings":{"SCENARIO_SECONDS":"60",...},"path":null|CSV,"path_sha256":null|SHA}]}]}
"""
import argparse
import hashlib
import json
import math
import re
import subprocess
import sys
import tomllib
from itertools import pairwise
from pathlib import Path, PurePosixPath

FORMAT = "kelvaroq-virage-tracks"
VERSION = 1
DEFAULT_ROUTES = ("virage-reference",)
WEATHER = {"sunny": 0x614A1F91, "overcast": 0xBB898D2D, "fog": 0xD61BDE01}
PASS_KEYS = set(
    "name seconds speed_mps hour hour_after_half weather weather_after_half hour_changes "
    "pedestrian_density vehicle_density trace camera_nudge_s".split()
)
OVERRIDE_KEYS = set("camera_nudge_s pedestrian_density vehicle_density trace motion".split())
PATH_COLUMNS = "seconds,x,y,z,pitch_deg,yaw_deg"
NAME = re.compile(r"[a-z0-9][a-z0-9-]{0,47}")
SETTINGS = (
    "SCENARIO_SECONDS FLIGHT_START FLIGHT_END FLIGHT_VIA FLIGHT_TRACE FLIGHT_STATIONARY FLIGHT_FROM_SPAWN FLIGHT_INPUT "
    "FLIGHT_INPUT_REPOSITION FLIGHT_SMOOTH FLIGHT_ACTOR FLIGHT_CAMERA FLIGHT_HOUR FLIGHT_HOUR_AFTER_HALF FLIGHT_WEATHER "
    "FLIGHT_WEATHER_AFTER_HALF FLIGHT_STEP_MS FLIGHT_PEDESTRIAN_DENSITY FLIGHT_VEHICLE_DENSITY FLIGHT_HOUR_CHANGES"
).split()


class Folder:
    """Track files read from a folder (VIrage's tracks/)."""

    def __init__(self, root):
        self.root = Path(root)

    def read(self, name):
        return (self.root / name).read_bytes()

    def exists(self, name):
        return (self.root / name).is_file()


class Git:
    """Track files read from a VIrage clone at a commit (git show), nothing checked out."""

    def __init__(self, repo, rev):
        self.repo, self.rev = repo, rev

    def read(self, name):
        out = subprocess.run(["git", "-C", str(self.repo), "show", f"{self.rev}:tracks/{name}"], capture_output=True, check=False)
        if out.returncode != 0:
            raise ValueError(f"File not found: tracks/{name} at {self.rev}")
        return out.stdout

    def exists(self, name):
        out = subprocess.run(["git", "-C", str(self.repo), "cat-file", "-e", f"{self.rev}:tracks/{name}"], capture_output=True, check=False)
        return out.returncode == 0


def table(value, keys, label):
    if not isinstance(value, dict):
        raise ValueError(f"{label} must be a table")
    if extra := value.keys() - set(keys.split()):
        raise ValueError(f"Unknown {label} setting: {', '.join(sorted(extra))}")
    return value


def number(value, lower, upper, label, integer=False):
    types = (int,) if integer else (int, float)
    if type(value) not in types or not lower <= value <= upper:
        raise ValueError(f"{label} must be in [{lower}, {upper}]")
    return value


def point(value, label):
    if (
        not isinstance(value, list)
        or len(value) != 3
        or not any(value)
        or not all(type(v) in (int, float) and math.isfinite(v) for v in value)
    ):
        raise ValueError(f"{label} must contain three finite world coordinates")
    return value


def camera_samples(rows, label):
    samples = []
    for index, row in enumerate(rows, 1):
        sample = tuple(row) if isinstance(row, list | tuple) else ()
        if (
            len(sample) != 6
            or not all(type(v) in (int, float) and math.isfinite(v) for v in sample)
            or (samples and sample[0] <= samples[-1][0])
        ):
            raise ValueError(f"{label}: sample {index} is not a later sample of six numbers")
        samples.append(tuple(float(v) for v in sample))
    if not 2 <= len(samples) <= 36000:
        raise ValueError(f"{label}: a path needs 2 to 36000 samples")
    return samples


def camera_path_csv(samples):
    """The path as VIrage's runner writes it for the plugin (BENCHMARK_FLIGHT_PATH), byte for byte."""
    rows = [PATH_COLUMNS, *(",".join(map(repr, sample)) for sample in samples)]
    return "\n".join(rows) + "\n"


def hour_schedule(value, seconds, name):
    label = f"{name}.hour_changes"
    if not isinstance(value, list) or len(value) > 8:
        raise ValueError(f"{label} must list up to 8 [seconds, hour] pairs")
    changes = []
    for change in value:
        if not isinstance(change, list) or len(change) != 2:
            raise ValueError(f"{label} must list [seconds, hour] pairs")
        at = number(change[0], 1, seconds - 1, f"{label} time")
        hour = number(change[1], 0, 23, f"{label} hour", integer=True)
        if changes and at <= changes[-1][0]:
            raise ValueError(f"{label} times must increase")
        changes.append((at, hour))
    return changes


def child(parent, name):
    """An included track's name relative to the including one, extension optional (VIrage's include_path)."""
    if not isinstance(name, str) or not name or "\\" in name:
        raise ValueError("Paths in a track must be relative, with forward slashes")
    target = PurePosixPath(parent).parent / name
    parts = []
    for part in target.parts:
        if part == "..":
            if not parts:
                raise ValueError(f"Track outside tracks/: {name}")
            parts.pop()
        elif part != ".":
            parts.append(part)
    return str(PurePosixPath(*parts).with_suffix(".toml"))


def read_track(source, name, override=None, stack=()):
    """The passes of track `name` (relative to tracks/), in order: VIrage's read_track, for what the launcher flies."""
    if name in stack:
        raise ValueError(f"Track includes itself: {name}")
    if not source.exists(name):
        raise ValueError(f"File not found: tracks/{name}")
    raw = source.read(name).replace(b"\r\n", b"\n")
    doc = tomllib.loads(raw.decode("utf-8"))
    stem = PurePosixPath(name).stem
    if "include" in doc:
        return read_composite(source, name, stem, raw, doc, override or {}, (*stack, name))
    if "start_state" in doc or doc.get("environment"):
        raise ValueError(f"{stem}: [start_state] and [environment] are the runner's own; the launcher does not mirror them")
    doc = table(doc, "route start_state passes environment path", "track")
    route = table(doc.get("route"), "motion start waypoints end step_ms", "route")
    override = dict(override or {})
    motion = override.pop("motion", route.get("motion", "actor"))
    flight_path = path_seconds = None
    if "path" in doc:
        if motion != "camera" or {"start", "waypoints", "end"} & route.keys():
            raise ValueError("[path] needs motion = camera and no start, waypoints or end")
        rows = table(doc["path"], "samples", "path").get("samples", [])
        flight_path = samples = camera_samples(rows, f"{stem} [path]")
        path_seconds = samples[-1][0] - samples[0][0]
        start, end, vias = list(samples[0][1:4]), list(samples[-1][1:4]), []
        length = sum(math.dist(a[1:4], b[1:4]) for a, b in pairwise(samples))
    else:
        start = point(route.get("start"), "route.start")
        end = point(route.get("end"), "route.end")
        vias = route.get("waypoints", [])
        if not isinstance(vias, list) or len(vias) > 14:
            raise ValueError("route.waypoints must contain up to 14 points")
        points = [start, *(point(v, "route waypoint") for v in vias), end]
        legs = [math.dist(a, b) for a, b in pairwise(points)]
        if any(not 2 < leg < math.inf for leg in legs):
            raise ValueError("Consecutive route points must be more than 2 m apart")
        length = sum(legs)
    if motion not in ("actor", "camera", "position", "smooth"):
        raise ValueError("route.motion must be actor, camera, position or smooth")
    step = route.get("step_ms", {"actor": 500, "camera": 500, "position": 400, "smooth": 250}[motion])
    if not (motion == "smooth" and type(step) is int and step == 0):
        number(step, 50 if motion in ("actor", "camera") else 100, 1000, "route.step_ms", integer=True)
    passes = doc.get("passes")
    if not isinstance(passes, list) or not passes:
        raise ValueError("A track must contain at least one [[passes]] entry")
    out, names = [], set()
    for entry in passes:
        entry = table(entry, " ".join(sorted(PASS_KEYS)), "pass") | (override or {})
        pass_name = entry.get("name")
        if not isinstance(pass_name, str) or not re.fullmatch(r"[a-z0-9][a-z0-9-]*", pass_name) or pass_name in names:
            raise ValueError("Pass names must be distinct lowercase identifiers")
        names.add(pass_name)
        for key in ("hour", "hour_after_half"):
            if key in entry:
                number(entry[key], 0, 23, key, integer=True)
        for key in ("weather", "weather_after_half"):
            if key in entry and entry[key] not in WEATHER:
                raise ValueError(f"{key} must be one of {', '.join(WEATHER)}")
        if flight_path is not None:
            if "seconds" in entry or "speed_mps" in entry:
                raise ValueError(f"{pass_name}: a recorded path sets its own duration")
            seconds = number(round(path_seconds), 8, 3600, "[path] duration")
        elif "speed_mps" in entry:
            if "seconds" in entry:
                raise ValueError(f"{pass_name}: choose either seconds or speed_mps")
            speed = number(entry["speed_mps"], length / 3600, length / 8, f"{pass_name}.speed_mps")
            seconds = round(length / speed)
        else:
            seconds = number(entry.get("seconds", 300), 8, 3600, "seconds", integer=True)
        changes = hour_schedule(entry.get("hour_changes", []), seconds, pass_name)
        if changes and "hour_after_half" in entry:
            raise ValueError(f"{pass_name}: choose either hour_after_half or hour_changes")
        nudge = entry.get("camera_nudge_s")
        if nudge is not None:
            nudge = number(nudge, 5, 600, f"{pass_name}.camera_nudge_s")
        trace = entry.get("trace", False)
        if type(trace) is not bool:
            raise ValueError("trace must be a boolean")
        densities = {k: number(entry[k], 0, 1, k) for k in ("pedestrian_density", "vehicle_density") if k in entry}
        out.append({
            "part": part_id(raw), "stem": stem, "part_sha256": hashlib.sha256(raw).hexdigest(), "pass": pass_name, "motion": motion,
            "seconds": seconds, "start": start, "end": end, "vias": vias, "step": step, "path": flight_path,
            "hour": entry.get("hour", 22), "hour_after_half": entry.get("hour_after_half"),
            "weather": entry.get("weather"), "weather_after_half": entry.get("weather_after_half"),
            "hour_changes": changes, "nudge": nudge, "trace": trace, "densities": densities,
        })
    return out


PART_IDS = {
    "29acd913e95417a970691f7dcf025bed1f1ec50eff81cdbf42896ecb2672bbd2": "island-road",
    "03d5bcfa74f676be5eec11c37a2630d56249d3331020cfa10785e8890a4bafa2": "downtown",
    "31b683d8ea8afb2f1df7ae4ae89439ea0c1805d4baee4d5e4a14216fb7d8d62d": "coast",
    "a6febc8bfa4f2c6d64e376b5e01eff2294e462bfcdc25ccd8882787cb86c60d0": "port-road",
    "c0115a439daf30dfbe6ffaa6abc6a3ec9d4c5be27cc808e7fcac56c7722152de": "hillside",
    "45dd403550e1e24c12b4b2466358a3dc40fc8b0e20568bb4bf22f30b395c67fa": "house",
    "126c20ebe6871e66eebaac5c8042ee76e2023e636a2e8bba0ca957d44698e958": "fast-drive",
}


def part_id(raw):
    digest = hashlib.sha256(raw).hexdigest()
    return PART_IDS.get(digest, "zone-" + digest[:8])


def read_composite(source, name, stem, raw, doc, override, stack):
    doc = table(doc, "include override environment", "track")
    if doc.get("environment"):
        raise ValueError(f"{stem}: [environment] is the runner's own; the launcher does not mirror it")
    own = table(doc.get("override", {}), " ".join(sorted(OVERRIDE_KEYS)), "override")
    override = own | override
    includes = doc["include"]
    if not isinstance(includes, list) or not includes:
        raise ValueError("include must be a list of [[include]] tables")
    passes = []
    for entry in includes:
        entry = table(entry, "track passes", "include")
        found = read_track(source, child(name, entry.get("track")), override, stack)
        wanted = entry.get("passes")
        if wanted is not None:
            if not isinstance(wanted, list) or not wanted:
                raise ValueError("include.passes must be a non-empty list")
            if unknown := set(wanted) - {p["pass"] for p in found}:
                raise ValueError(f"no pass {', '.join(sorted(unknown))}")
            found = [p for p in found if p["pass"] in wanted]
        passes += found
    seen = set()
    for p in passes:
        key = (p["part"], p["pass"])
        if key in seen:
            raise ValueError(f"Pass {p['part']}/{p['pass']} is included twice")
        seen.add(key)
    tree = hashlib.sha256(raw)
    for p in passes:
        tree.update(f"\n{p['stem']}:{p['part_sha256']}".encode())
    for p in passes:
        p["tree_sha256"] = tree.hexdigest()
    return passes


def settings(p):
    """The plugin's settings for one pass, as record.py's pass_environment writes them (without FLIGHT_PATH)."""
    values = {
        "SCENARIO_SECONDS": p["seconds"],
        "FLIGHT_START": " ".join(map(str, p["start"])),
        "FLIGHT_END": " ".join(map(str, p["end"])),
        "FLIGHT_TRACE": int(bool(p["trace"])),
        "FLIGHT_STATIONARY": 0,
        "FLIGHT_FROM_SPAWN": 0,
        "FLIGHT_INPUT": 0,
        "FLIGHT_INPUT_REPOSITION": 0,
        "FLIGHT_SMOOTH": int(p["motion"] in {"smooth", "actor", "camera"}),
        "FLIGHT_ACTOR": int(p["motion"] == "actor"),
        "FLIGHT_CAMERA": int(p["motion"] == "camera"),
        "FLIGHT_HOUR": p["hour"],
        "FLIGHT_HOUR_AFTER_HALF": p["hour"] if p["hour_after_half"] is None else p["hour_after_half"],
        "FLIGHT_WEATHER": WEATHER.get(p["weather"], 0),
        "FLIGHT_WEATHER_AFTER_HALF": WEATHER.get(p["weather_after_half"], 0),
        "FLIGHT_STEP_MS": p["step"],
    }
    if p["hour_changes"]:
        values["FLIGHT_HOUR_CHANGES"] = ";".join(f"{round(at * 1000)}:{hour}" for at, hour in p["hour_changes"])
    if p["vias"]:
        values["FLIGHT_VIA"] = ";".join(" ".join(map(str, v)) for v in p["vias"])
    for key in ("pedestrian_density", "vehicle_density"):
        if key in p["densities"]:
            values[f"FLIGHT_{key.upper()}"] = round(p["densities"][key] * 1000)
    out = {key: str(value) for key, value in values.items()}
    assert set(out) <= set(SETTINGS), set(out) - set(SETTINGS)
    return out


def route(source, name):
    if not NAME.fullmatch(name):
        raise ValueError(f"Route names are lowercase identifiers: {name}")
    passes = read_track(source, name + ".toml")
    if not 1 <= len(passes) <= 16:
        raise ValueError(f"{name}: the launcher flies 1 to 16 zones, not {len(passes)}")
    nudges = [p["nudge"] for p in passes if p["nudge"]]
    zones = []
    for p in passes:
        csv = camera_path_csv(p["path"]) if p["path"] is not None else None
        zones.append({
            "part": p["part"], "pass": p["pass"], "motion": p["motion"], "seconds": p["seconds"], "settings": settings(p),
            "path": csv, "path_sha256": hashlib.sha256(csv.encode("utf-8")).hexdigest() if csv is not None else None,
        })
    return {
        "name": name,
        "track_sha256": passes[0].get("tree_sha256") or passes[0]["part_sha256"],
        "camera_nudge_s": min(nudges) if nudges else None,
        "zones": zones,
    }


def convert(source, names=DEFAULT_ROUTES, commit=None):
    """The tracks file's document for the routes named."""
    if commit is not None and not re.fullmatch(r"[0-9a-f]{7,40}", commit):
        raise ValueError(f"Not a commit: {commit}")
    return {"format": FORMAT, "version": VERSION, "virage_commit": commit, "routes": [route(source, n) for n in names]}


def dumps(document):
    return json.dumps(document, ensure_ascii=True, indent=1) + "\n"


def bundle_commit(folder):
    """The VIrage commit a bundle was built from, as its BUILDINFO.txt says it ("source virage .../<sha>"), or None."""
    info = Path(folder) / "BUILDINFO.txt"
    if not info.is_file():
        return None
    match = re.search(r"^source virage \S*?/([0-9a-f]{40})\b", info.read_text(encoding="utf-8", errors="replace"), re.M)
    return match.group(1) if match else None


def from_bundle(folder):
    """tracks.json's bytes from a VIrage bundle's tracks/ (packaging), or None when the bundle has no tracks/: the
    launcher then flies its built-in route."""
    tracks = Path(folder) / "tracks"
    if not tracks.is_dir():
        return None
    return dumps(convert(Folder(tracks), DEFAULT_ROUTES, bundle_commit(folder))).encode("ascii")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("tracks", nargs="?", type=Path, help="VIrage's tracks/ folder")
    parser.add_argument("--git", type=Path, help="a VIrage clone, read at --rev (git show) instead of a folder")
    parser.add_argument("--rev", help="the commit to read with --git")
    parser.add_argument("--route", action="append", help="a route to convert (default: virage-reference)")
    parser.add_argument("--commit", help="the VIrage commit the tracks come from (default: --rev when it is a SHA)")
    parser.add_argument("-o", "--output", type=Path, required=True)
    args = parser.parse_args(argv)
    if (args.git is None) == (args.tracks is None):
        parser.error("give a tracks folder or --git with --rev")
    if args.git is not None:
        if not args.rev:
            parser.error("--git needs --rev")
        source = Git(args.git, args.rev)
        commit = args.commit
        if commit is None:
            out = subprocess.run(["git", "-C", str(args.git), "rev-parse", f"{args.rev}^{{commit}}"], capture_output=True, text=True, check=False)
            commit = out.stdout.strip() if out.returncode == 0 else None
    else:
        source, commit = Folder(args.tracks), args.commit
    try:
        document = convert(source, tuple(args.route or DEFAULT_ROUTES), commit)
    except (ValueError, OSError, tomllib.TOMLDecodeError) as error:
        parser.exit(2, f"virage_tracks: {error}\n")
    args.output.write_bytes(dumps(document).encode("ascii"))
    for r in document["routes"]:
        print(f"{r['name']}: {len(r['zones'])} zones, {sum(z['seconds'] for z in r['zones'])} s, "
              f"{sum(1 for z in r['zones'] if z['path'])} camera path(s), nudge {r['camera_nudge_s']} s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
