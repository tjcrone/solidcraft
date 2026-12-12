//! Slicing the design for 3D printing (`print.*`): the bodies go to the slicer in
//! `solidcraft-print` as welded meshes and come back as G-code. The session keeps the last
//! slice (`crate::held_slice`): `print.preview` reads its toolpaths for a layer preview and
//! `print.save` writes its G-code, so neither runs the engine again. There is no dialog; the Print
//! workspace, scripts, the CLI and the control channel all run these commands.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use solidcraft_doc::print_settings::{KINDS, PrintSettings, Profile};
use solidcraft_print::{Job, MAX_CONFIG_BYTES, Part, Slicer, Toolpaths};

use super::CommandSpec;
use crate::held_slice::HeldSlice;
use crate::params::{bad, bool_, string_list};
use crate::printer_host::gcode_file_name;
use crate::schema::print::{StartParams, StartResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const START_CONTRACT: TypedContract<StartParams> = TypedContract::new();

const SLICE: &str = "print.slice";
const PREVIEW: &str = "print.preview";
const SAVE: &str = "print.save";
const UPLOAD: &str = "print.upload";
const START: &str = "print.start";
const JOB: &str = "print.job";
const STATUS: &str = "print.status";
const CANCEL: &str = "print.cancel";
const PAUSE: &str = "print.pause";
const RESUME: &str = "print.resume";
const HEAT: &str = "print.heat";
const TIMELAPSE: &str = "print.timelapse";
const WEBCAMS: &str = "print.webcams";
const SETTINGS_GET: &str = "print.settings.get";
const SETTINGS_SET: &str = "print.settings.set";
const SETTINGS_CLEAR: &str = "print.settings.clear";
const PROFILES: &str = "print.profiles";
const PROFILE_USE: &str = "print.profile.use";
const PROFILE_SAVE: &str = "print.profile.save";
const PLACE: &str = "print.place";
const BED: &str = "print.bed";
const REFRESH: &str = "print.refresh";
/// Most degrees a nozzle or bed may be asked for.
const MAX_NOZZLE_C: f64 = 350.0;
const MAX_BED_C: f64 = 150.0;

/// Most points one `print.preview` answer carries for a layer, so a reply stays a reply.
const MAX_PREVIEW_POINTS: usize = 2_000_000;

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new(SLICE, "Slice", slice).noundo().at("PREPARE", "PRINT").icon("print_slice").params(
        "check?: true only answers whether the held slice already matches this request → current: bool; path?: a .gcode file to write as well; config?: path, or [paths], of JSON files of OrcaSlicer setting keys (printer, filament and process; no key may appear in two files; keys left out keep the slicer's defaults); settings?: {key: value} laid over the files' and the design's own overrides (print.settings.set); bodies?: [names] (default: all) → path?, bytes, layers, segments, time_s, filament_mm, filament_g, slicer, refused: [{key, value, reason}] (settings the slicer could not use and left at their defaults), ignored: [keys the slicer never reads], warnings: [settings lowered to the machine's limits, toolpath findings]. The session keeps the slice for print.preview and print.save; a print that would leave the printer's volume is refused and nothing is kept or written. A request the held slice already answers (same design, settings and bodies) is not sliced again: the held result comes back with reused: true",
    ),
    CommandSpec::new(PREVIEW, "Preview Toolpaths", preview).noundo().doc_only().icon("inspect").params(
        "layer?: index (0 = first) → stale (the design changed since the slice), slicer, layers, segments, time_s, filament_mm, filament_g, bed: [min_x, min_y, max_x, max_y], printable_height, offset: [x, y, z] (plate coordinates = design coordinates + offset; the toolpaths, bounds and bed are plate coordinates, as the G-code is), bounds: {min: [x, y, z], max: [x, y, z]}, file_beads: {count, length_mm} (beads the start and end templates lay on the bed), z: [top of each layer], features: [{feature, label, paths, length_mm}]; with layer: layer: {index, z, height, time_s, paths: [{feature, tool, width_mm, speed_mm_s, points: [[x, y], …]}]}. Needs a print.slice in this session",
    ),
    CommandSpec::new(SAVE, "Save G-code", save).noundo().doc_only().enabled(has_slice).at("PREVIEW", "OUTPUT").icon("print_save_gcode").params(
        "path: the .gcode file to write with the G-code of the session's last print.slice → path, bytes, stale (the design changed since the slice)",
    ),
    CommandSpec::new(UPLOAD, "Upload to Printer", upload).noundo().doc_only().enabled(can_send).at("PREVIEW", "OUTPUT").icon("print_upload").params(
        "name?: the file name on the printer (default: the design's name; always ends in .gcode); start?: bool (print it at once; default false) → job, name, bytes, start. Sends the session's last print.slice to the installed printer in the background; print.job reports progress. Refused while the design has changed since the slice, and without a printer",
    ),
    CommandSpec::new(START, "Print", crate::checked!("print.start", start))
        .noundo()
        .doc_only()
        .enabled(can_send)
        .at("PREVIEW", "PRINT")
        .icon("print_start")
        .contract(&START_CONTRACT)
        .output(output_schema_for::<StartResult>)
        .params("name?: the file name on the printer (default: the design's name; always ends in .gcode) → job, name, bytes, start: true. Uploads the session's last print.slice to the installed printer and starts printing it (print.upload with start: true); print.job reports progress. Refused while the design has changed since the slice, and without a printer"),
    CommandSpec::new(JOB, "Printer Job", job).noundo().doc_only().icon("list").params(
        "job: id from print.upload or print.cancel → job, state: queued | running (sent, total) | done (message, started) | failed (message)",
    ),
    CommandSpec::new(STATUS, "Printer Status", status).noundo().doc_only().icon("inspect").params(
        "No parameters → installed (a printer is set up), printer: {name, url}, reachable, age_s (since the last good answer), error?, state (standby | printing | paused | complete | cancelled | error), filename, progress (0..1), print_duration_s, extruder: {temperature, target}, bed: {temperature, target}, message, timelapse (bool; null without the printer's timelapse plugin). Never waits on the network: the host's latest answer",
    ),
    CommandSpec::new(CANCEL, "Cancel Print", cancel).noundo().doc_only().enabled(can_cancel).at("DEVICE", "JOB").icon("print_cancel").params(
        "No parameters → job. Asks the printer to cancel the running print; print.job reports the answer",
    ),
    CommandSpec::new(PAUSE, "Pause Print", pause).noundo().doc_only().enabled(can_pause).at("DEVICE", "JOB").icon("print_pause").params(
        "No parameters → job. Asks the printer to pause the running print (Klipper's PAUSE); print.job reports the answer",
    ),
    CommandSpec::new(RESUME, "Resume Print", resume).noundo().doc_only().enabled(can_resume).at("DEVICE", "JOB").icon("play").params(
        "No parameters → job. Asks the printer to resume a paused print (Klipper's RESUME); print.job reports the answer",
    ),
    CommandSpec::new(HEAT, "Set Temperatures", heat).noundo().doc_only().icon("settings").params(
        "nozzle?: °C (0 turns the heater off, at most 350); bed?: °C (at most 150); at least one → jobs: [ids]. Sends M104 and M140 to the printer; print.job reports each answer",
    ),
    CommandSpec::new(TIMELAPSE, "Printer Timelapse", timelapse).noundo().doc_only().icon("camera").params(
        "enabled: bool → job. Turns the printer's timelapse (Moonraker's timelapse plugin) on or off at once, during a print too; print.status reports it as timelapse; print.job reports the answer",
    ),
    CommandSpec::new(WEBCAMS, "Printer Cameras", webcams).noundo().doc_only().icon("list").params(
        "No parameters → webcams: [{name, stream_url, snapshot_url, enabled, rotation, flip_horizontal, flip_vertical}], as the printer lists them",
    ),
    CommandSpec::new(SETTINGS_GET, "Read Print Settings", settings_get).noundo().doc_only().icon("settings").params(
        "library?: the print library's folder, to compare the design's profiles with; config?: path, or [paths], of settings files read under the design's own; keys?: [names] (default: every key the design or the files hold) → settings: {key: {value, source: printer | nozzle | filament | process (the design's profile of that kind) | design (an older override) | file | default, file?, changed (it differs from the library's profile of the same name), library? (the library's value when it differs)}}, profiles: {kind: {name, keys, in_library (null without library), changed}}, overlay: {key: value} (older overrides no profile holds)",
    ),
    CommandSpec::new(SETTINGS_SET, "3D Print Settings", settings_set).doc_only().icon("settings").params(
        "set: {key: value} (OrcaSlicer key names); kind?: printer | nozzle | filament | process, the profile a key goes into when none holds it yet → overlay: {key: value}. A key is changed in the design's profile that holds it. A design without profiles keeps the keys as overrides, where a null value removes one. Saved in the design",
    ),
    CommandSpec::new(SETTINGS_CLEAR, "Reset Print Settings", settings_clear).doc_only().icon("delete").params(
        "keys?: [names] (default: all); library?: the print library's folder → overlay: {key: value}. An older override is removed; a key of a profile goes back to the value the library's profile of the same name holds, which needs library",
    ),
    CommandSpec::new(PROFILES, "Print Profiles", profiles).noundo().doc_only().icon("list").params(
        "library: the print library's folder (printers/, nozzles/, filaments/ and processes/ in it, one JSON file of slicer keys per profile, named as the profile) → library: {kind: [names]}, design: {kind: {name, keys, in_library, changed: [keys that differ from the library's profile]}}",
    ),
    CommandSpec::new(PROFILE_USE, "Use Print Profile", profile_use).doc_only().icon("settings").params(
        "library: the print library's folder; profiles: {kind: name} for printer, nozzle, filament and process, any of them → design: {kind: name}. Copies each named profile from the library into the design, replacing the whole profile of that kind; the design then slices with its own copy. Taking the name the design already has updates it from the library. Refused when a key would be in two profiles",
    ),
    CommandSpec::new(PROFILE_SAVE, "Save Print Profile", profile_save).doc_only().icon("save").params(
        "library: the print library's folder; kind: printer | nozzle | filament | process; name?: save it as this profile (the design's profile takes the name); overwrite?: bool, needed to replace another profile with name → path, name, keys. Writes the design's profile of that kind into the library",
    ),
    CommandSpec::new(PLACE, "Place on Bed", place).doc_only().at("PREPARE", "PLACE").icon("print_centre_on_bed").params(
        "x?: mm from the bed's centre; y?: mm; rotation?: degrees about Z, about the design's footprint centre; centre?: true puts it back in the middle, unturned → placement: {x, y, rotation}. Saved in the design; print.slice puts the design there",
    ),
    CommandSpec::new(BED, "Print Bed", bed).noundo().doc_only().icon("inspect").params(
        "config?: path, or [paths], of the settings files → bed: [min_x, min_y, max_x, max_y], printable_height, placement: {x, y, rotation}. What the settings describe, without slicing",
    ),
    CommandSpec::new(REFRESH, "Refresh Printer", refresh).noundo().doc_only().icon("inspect").params(
        "No parameters. Asks the installed printer host for its status and cameras now, without waiting for its next poll; print.status and print.webcams show what came back",
    ),
];

fn refresh(s: &mut Session, _p: &Value) -> Result<Value> {
    host(s, REFRESH)?.refresh();
    Ok(json!({}))
}

fn place(s: &mut Session, p: &Value) -> Result<Value> {
    let number = |key: &str| -> Result<Option<f64>> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_f64().filter(|x| x.is_finite()).map(Some).ok_or_else(|| bad(PLACE, format!("`{key}` must be a finite number"))),
        }
    };
    let mut settings = (*s.doc.print).clone();
    if p.get("centre").and_then(Value::as_bool) == Some(true) || p.get("center").and_then(Value::as_bool) == Some(true) {
        settings.placement = Default::default();
    }
    if let Some(x) = number("x")? {
        settings.placement.x = x;
    }
    if let Some(y) = number("y")? {
        settings.placement.y = y;
    }
    if let Some(r) = number("rotation")? {
        settings.placement.rotation = r;
    }
    settings.validate().map_err(|e| bad(PLACE, e.to_string()))?;
    if settings != *s.doc.print {
        s.doc_mut().print = std::sync::Arc::new(settings);
    }
    Ok(json!({"placement": s.doc.print.placement}))
}

fn bed(s: &mut Session, p: &Value) -> Result<Value> {
    let config = config_text(s, p)?;
    let (bed, printable_height) = solidcraft_print::bed_of(&config).map_err(|e| EngineError::Other(format!("{BED}: {e}")))?;
    Ok(json!({"bed": bed, "printable_height": printable_height, "placement": s.doc.print.placement}))
}

/// The print library's folder a command names: an absolute path, without a trailing separator.
fn library_dir(p: &Value, cmd: &str) -> Result<Option<String>> {
    match p.get("library") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(x)) if !x.trim().is_empty() && x.len() < 4096 && std::path::Path::new(x.trim()).is_absolute() => {
            Ok(Some(x.trim().trim_end_matches(['/', '\\']).to_string()))
        }
        Some(_) => Err(bad(cmd, "`library` must be the absolute path of the print library's folder")),
    }
}

fn required_library(p: &Value, cmd: &str) -> Result<String> {
    library_dir(p, cmd)?.ok_or_else(|| bad(cmd, "`library` is required: the absolute path of the print library's folder"))
}

/// One of the four kinds of profile, as the document names them.
fn profile_kind(kind: &str, cmd: &str) -> Result<&'static str> {
    KINDS.iter().copied().find(|k| *k == kind).ok_or_else(|| bad(cmd, format!("`{kind}` is not a kind of profile (printer, nozzle, filament or process)")))
}

/// The library's folder of a kind of profile.
fn kind_folder(kind: &str) -> &'static str {
    match kind {
        "printer" => "printers",
        "nozzle" => "nozzles",
        "filament" => "filaments",
        _ => "processes",
    }
}

fn profile_file(library: &str, kind: &str, name: &str) -> String {
    format!("{library}/{}/{name}.json", kind_folder(kind))
}

/// The library's profile of this kind and name: its slicer keys, or `None` when the library has
/// no such file. A file that is not a flat JSON object of settings is an error.
fn read_profile(library: &str, kind: &str, name: &str, cmd: &str) -> Result<Option<BTreeMap<String, Value>>> {
    Profile::validate_name(name).map_err(|e| bad(cmd, e.to_string()))?;
    let path = profile_file(library, kind, name);
    if !solidcraft_io::vfs::is_file(&path) {
        return Ok(None);
    }
    let bytes = solidcraft_io::vfs::read(&path, MAX_CONFIG_BYTES).map_err(|e| EngineError::Other(format!("{path}: {e}")))?;
    let map = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(map)) => map,
        Ok(_) => return Err(bad(cmd, format!("{path}: a profile is a JSON object of setting keys"))),
        Err(e) => return Err(bad(cmd, format!("{path}: {e}"))),
    };
    for (key, value) in &map {
        PrintSettings::validate_key(key).map_err(|e| bad(cmd, format!("{path}: {e}")))?;
        PrintSettings::validate_value(key, value).map_err(|e| bad(cmd, format!("{path}: {e}")))?;
    }
    Ok(Some(map.into_iter().collect()))
}

/// The names of the library's profiles of a kind, sorted; none when the folder is not there.
fn library_names(library: &str, kind: &str) -> Vec<String> {
    let dir = format!("{library}/{}", kind_folder(kind));
    let mut names: Vec<String> = solidcraft_io::vfs::files_in(&dir, 1000)
        .unwrap_or_default()
        .iter()
        .filter_map(|path| {
            let path = std::path::Path::new(path);
            let json = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json"));
            path.file_stem().and_then(|s| s.to_str()).filter(|_| json).map(str::to_string)
        })
        .filter(|name| Profile::validate_name(name).is_ok())
        .collect();
    names.sort();
    names
}

/// The keys whose values differ between the design's profile and the library's, or that only
/// one of them holds.
fn changed_keys(design: &BTreeMap<String, Value>, library: &BTreeMap<String, Value>) -> Vec<String> {
    let mut keys: Vec<String> = design.iter().filter(|(k, v)| library.get(*k) != Some(v)).map(|(k, _)| k.clone()).collect();
    keys.extend(library.keys().filter(|k| !design.contains_key(*k)).cloned());
    keys.sort();
    keys
}

/// The library's copy of each profile the design holds, by kind; `None` where it has none (or no
/// library was named, or its file can't be read as a profile).
fn library_copies(s: &Session, library: Option<&str>, cmd: &str) -> BTreeMap<&'static str, Option<BTreeMap<String, Value>>> {
    s.doc
        .print
        .profiles()
        .map(|(kind, profile)| {
            let found = match library {
                Some(library) if !profile.is_empty() => read_profile(library, kind, &profile.name, cmd).ok().flatten(),
                _ => None,
            };
            (kind, found)
        })
        .collect()
}

fn settings_get(s: &mut Session, p: &Value) -> Result<Value> {
    let (files, from) = config_files(p, SETTINGS_GET)?;
    let library = library_dir(p, SETTINGS_GET)?;
    let print = &s.doc.print;
    let copies = library_copies(s, library.as_deref(), SETTINGS_GET);
    let keys: Vec<String> = match p.get("keys") {
        None | Some(Value::Null) => files.keys().cloned().chain(print.merged().into_keys()).collect::<std::collections::BTreeSet<_>>().into_iter().collect(),
        Some(Value::Array(list)) => {
            list.iter().map(|k| k.as_str().map(str::to_string).ok_or_else(|| bad(SETTINGS_GET, "`keys` must be names"))).collect::<Result<_>>()?
        }
        Some(_) => return Err(bad(SETTINGS_GET, "`keys` must be a list of names")),
    };
    if keys.len() > 4000 {
        return Err(bad(SETTINGS_GET, "too many keys"));
    }
    let mut settings = Map::new();
    for key in keys {
        let entry = if let Some(v) = print.overlay.get(&key) {
            json!({"value": v, "source": "design", "changed": false})
        } else if let Some((kind, v)) = print.kind_of(&key).and_then(|kind| Some((kind, print.profile(kind)?.settings.get(&key)?))) {
            match copies.get(kind).and_then(Option::as_ref) {
                Some(library) if library.get(&key) != Some(v) => {
                    json!({"value": v, "source": kind, "changed": true, "library": library.get(&key)})
                }
                _ => json!({"value": v, "source": kind, "changed": false}),
            }
        } else if let Some(v) = files.get(&key) {
            json!({"value": v, "source": "file", "file": from.get(&key), "changed": false})
        } else {
            json!({"value": Value::Null, "source": "default", "changed": false})
        };
        settings.insert(key, entry);
    }
    let mut profiles = Map::new();
    for (kind, profile) in print.profiles() {
        let copy = copies.get(kind).and_then(Option::as_ref);
        profiles.insert(
            kind.to_string(),
            json!({
                "name": profile.name,
                "keys": profile.settings.len(),
                "in_library": library.as_ref().map(|_| copy.is_some()),
                "changed": copy.map_or(0, |library| changed_keys(&profile.settings, library).len()),
            }),
        );
    }
    Ok(json!({"settings": settings, "profiles": profiles, "overlay": print.overlay}))
}

fn settings_set(s: &mut Session, p: &Value) -> Result<Value> {
    let set = p.get("set").and_then(Value::as_object).ok_or_else(|| bad(SETTINGS_SET, "`set` must be an object of settings"))?;
    if set.is_empty() {
        return Err(bad(SETTINGS_SET, "`set` is empty"));
    }
    let fallback = match p.get("kind") {
        None | Some(Value::Null) => None,
        Some(Value::String(kind)) => Some(profile_kind(kind, SETTINGS_SET)?),
        Some(_) => return Err(bad(SETTINGS_SET, "`kind` must be printer, nozzle, filament or process")),
    };
    let mut settings = (*s.doc.print).clone();
    // A design without profiles (an older one, or a script's) keeps its keys as overrides.
    let profiled = settings.profiles().any(|(_, profile)| !profile.is_empty());
    for (key, value) in set {
        PrintSettings::validate_key(key).map_err(|e| bad(SETTINGS_SET, e.to_string()))?;
        let held = settings.kind_of(key);
        if value.is_null() {
            if held.is_some() {
                return Err(bad(SETTINGS_SET, format!("`{key}` is a setting of the design's {} profile and can't be removed; print.settings.clear sets it back to the library's value", held.unwrap_or_default())));
            }
            settings.overlay.remove(key);
            continue;
        }
        PrintSettings::validate_value(key, value).map_err(|e| bad(SETTINGS_SET, e.to_string()))?;
        let overridden = settings.overlay.contains_key(key);
        let kind = held.or(if overridden { None } else { fallback.filter(|kind| settings.profile(kind).is_some_and(|p| !p.is_empty())) });
        if let Some(profile) = kind.and_then(|kind| settings.profile_mut(kind)) {
            profile.settings.insert(key.clone(), value.clone());
        } else if !profiled || overridden {
            settings.overlay.insert(key.clone(), value.clone());
        } else {
            return Err(bad(SETTINGS_SET, format!("none of the design's profiles holds `{key}`: name the one it belongs to with `kind`")));
        }
    }
    settings.validate().map_err(|e| bad(SETTINGS_SET, e.to_string()))?;
    if settings != *s.doc.print {
        s.doc_mut().print = std::sync::Arc::new(settings);
    }
    Ok(json!({"overlay": s.doc.print.overlay}))
}

fn settings_clear(s: &mut Session, p: &Value) -> Result<Value> {
    let keys = string_list(SETTINGS_CLEAR, p, "keys")?;
    let library = library_dir(p, SETTINGS_CLEAR)?;
    let copies = library_copies(s, library.as_deref(), SETTINGS_CLEAR);
    let mut settings = (*s.doc.print).clone();
    if keys.is_empty() {
        settings.overlay.clear();
        // With a library, every profile goes back to the library's copy of the same name.
        for (kind, copy) in &copies {
            if let (Some(copy), Some(profile)) = (copy, settings.profile_mut(kind)) {
                profile.settings = copy.clone();
            }
        }
    }
    for key in &keys {
        if settings.overlay.remove(key).is_some() {
            continue;
        }
        let Some(kind) = settings.kind_of(key) else { continue };
        let Some(copy) = copies.get(kind).and_then(Option::as_ref) else {
            let name = settings.profile(kind).map(|p| p.name.clone()).unwrap_or_default();
            return Err(bad(
                SETTINGS_CLEAR,
                if library.is_some() {
                    format!("the library has no {kind} profile `{name}` to take `{key}` from")
                } else {
                    format!("`{key}` is a setting of the design's {kind} profile: name the print library with `library` to set it back")
                },
            ));
        };
        if let Some(profile) = settings.profile_mut(kind) {
            match copy.get(key) {
                Some(value) => profile.settings.insert(key.clone(), value.clone()),
                None => profile.settings.remove(key),
            };
        }
    }
    settings.validate().map_err(|e| bad(SETTINGS_CLEAR, e.to_string()))?;
    if settings != *s.doc.print {
        s.doc_mut().print = std::sync::Arc::new(settings);
    }
    Ok(json!({"overlay": s.doc.print.overlay}))
}

fn profiles(s: &mut Session, p: &Value) -> Result<Value> {
    let library = required_library(p, PROFILES)?;
    let copies = library_copies(s, Some(&library), PROFILES);
    let mut listed = Map::new();
    let mut design = Map::new();
    for (kind, profile) in s.doc.print.profiles() {
        listed.insert(kind.to_string(), json!(library_names(&library, kind)));
        let copy = copies.get(kind).and_then(Option::as_ref);
        design.insert(
            kind.to_string(),
            json!({
                "name": profile.name,
                "keys": profile.settings.len(),
                "in_library": copy.is_some(),
                "changed": copy.map(|library| changed_keys(&profile.settings, library)).unwrap_or_default(),
            }),
        );
    }
    Ok(json!({"library": listed, "design": design}))
}

fn profile_use(s: &mut Session, p: &Value) -> Result<Value> {
    let library = required_library(p, PROFILE_USE)?;
    let wanted = p
        .get("profiles")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| bad(PROFILE_USE, "`profiles` must be an object of kind to profile name, such as {\"filament\": \"PLA\"}"))?;
    let mut settings = (*s.doc.print).clone();
    for (kind, name) in wanted {
        let kind = profile_kind(kind, PROFILE_USE)?;
        let name = name.as_str().ok_or_else(|| bad(PROFILE_USE, format!("the {kind} profile's name must be text")))?;
        let found = read_profile(&library, kind, name, PROFILE_USE)?.ok_or_else(|| bad(PROFILE_USE, format!("the library has no {kind} profile `{name}`")))?;
        if let Some(profile) = settings.profile_mut(kind) {
            *profile = Profile { name: name.to_string(), settings: found };
        }
    }
    // Overrides an older build saved go into the profiles that hold their keys.
    settings.fold_overlay();
    settings.validate().map_err(|e| bad(PROFILE_USE, e.to_string()))?;
    if settings != *s.doc.print {
        s.doc_mut().print = std::sync::Arc::new(settings);
    }
    let names: Map<String, Value> = s.doc.print.profiles().map(|(kind, profile)| (kind.to_string(), json!(profile.name))).collect();
    Ok(json!({"design": names}))
}

fn profile_save(s: &mut Session, p: &Value) -> Result<Value> {
    let library = required_library(p, PROFILE_SAVE)?;
    let kind = profile_kind(p.get("kind").and_then(Value::as_str).unwrap_or_default(), PROFILE_SAVE)?;
    let profile = s.doc.print.profile(kind).filter(|profile| !profile.is_empty()).cloned().ok_or_else(|| bad(PROFILE_SAVE, format!("the design has no {kind} profile to save")))?;
    let name = match p.get("name") {
        None | Some(Value::Null) => profile.name.clone(),
        Some(Value::String(name)) => name.trim().to_string(),
        Some(_) => return Err(bad(PROFILE_SAVE, "`name` must be text")),
    };
    Profile::validate_name(&name).map_err(|e| bad(PROFILE_SAVE, e.to_string()))?;
    let path = profile_file(&library, kind, &name);
    if name != profile.name && solidcraft_io::vfs::exists(&path) && !bool_(p, "overwrite").unwrap_or(false) {
        return Err(bad(PROFILE_SAVE, format!("the library already has a {kind} profile `{name}`: pass overwrite to replace it")));
    }
    let text = serde_json::to_string_pretty(&profile.settings).map_err(|e| EngineError::Other(format!("{PROFILE_SAVE}: {e}")))? + "\n";
    solidcraft_io::vfs::create_dir_all(&format!("{library}/{}", kind_folder(kind))).map_err(|e| EngineError::Other(format!("{library}: {e}")))?;
    solidcraft_io::vfs::write(&path, text.as_bytes()).map_err(|e| EngineError::Other(format!("{path}: {e}")))?;
    if name != profile.name {
        let mut settings = (*s.doc.print).clone();
        if let Some(profile) = settings.profile_mut(kind) {
            profile.name.clone_from(&name);
        }
        s.doc_mut().print = std::sync::Arc::new(settings);
    }
    Ok(json!({"path": path, "name": name, "keys": profile.settings.len()}))
}

fn pause(s: &mut Session, _p: &Value) -> Result<Value> {
    let job = host(s, PAUSE)?.script("PAUSE").map_err(|e| EngineError::Other(format!("{PAUSE}: {e}")))?;
    Ok(json!({"job": job}))
}

fn resume(s: &mut Session, _p: &Value) -> Result<Value> {
    let job = host(s, RESUME)?.script("RESUME").map_err(|e| EngineError::Other(format!("{RESUME}: {e}")))?;
    Ok(json!({"job": job}))
}

fn heat(s: &mut Session, p: &Value) -> Result<Value> {
    let degrees = |key: &str, most: f64| -> Result<Option<f64>> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => {
                let t = v.as_f64().filter(|t| t.is_finite()).ok_or_else(|| bad(HEAT, format!("`{key}` must be a number of degrees")))?;
                if !(0.0..=most).contains(&t) {
                    return Err(bad(HEAT, format!("`{key}` must be between 0 and {most} °C")));
                }
                Ok(Some(t))
            }
        }
    };
    let nozzle = degrees("nozzle", MAX_NOZZLE_C)?;
    let bed = degrees("bed", MAX_BED_C)?;
    if nozzle.is_none() && bed.is_none() {
        return Err(bad(HEAT, "give `nozzle` and/or `bed` in °C"));
    }
    let host = host(s, HEAT)?;
    let mut jobs = Vec::new();
    if let Some(t) = nozzle {
        jobs.push(host.script(&format!("M104 S{t:.0}")).map_err(|e| EngineError::Other(format!("{HEAT}: {e}")))?);
    }
    if let Some(t) = bed {
        jobs.push(host.script(&format!("M140 S{t:.0}")).map_err(|e| EngineError::Other(format!("{HEAT}: {e}")))?);
    }
    Ok(json!({"jobs": jobs}))
}

fn timelapse(s: &mut Session, p: &Value) -> Result<Value> {
    let enabled = bool_(p, "enabled").ok_or_else(|| bad(TIMELAPSE, "give `enabled`: true or false"))?;
    let job = host(s, TIMELAPSE)?.set_timelapse(enabled).map_err(|e| EngineError::Other(format!("{TIMELAPSE}: {e}")))?;
    Ok(json!({"job": job}))
}

fn webcams(s: &mut Session, _p: &Value) -> Result<Value> {
    let list = host(s, WEBCAMS)?.webcams();
    Ok(json!({"webcams": list}))
}

fn host<'a>(s: &'a Session, cmd: &str) -> Result<&'a std::sync::Arc<dyn crate::printer_host::PrinterHost>> {
    s.printer_host().ok_or_else(|| bad(cmd, "no printer is set up"))
}

fn upload(s: &mut Session, p: &Value) -> Result<Value> {
    let start = bool_(p, "start").unwrap_or(false);
    let (job, name, bytes) = send(s, p, start, UPLOAD)?;
    Ok(json!({"job": job, "name": name, "bytes": bytes, "start": start}))
}

/// Save G-code: a slice is held.
fn has_slice(s: &Session) -> std::result::Result<(), String> {
    if s.print_slice().is_some() { Ok(()) } else { Err("nothing is sliced yet: slice the design first".into()) }
}

/// Upload and Print: a slice of the design as it is now, and a printer to send it to.
fn can_send(s: &Session) -> std::result::Result<(), String> {
    match s.print_slice() {
        None => return Err("nothing is sliced yet: slice the design first".into()),
        Some(held) if held.stale(&s.doc) => return Err("the design changed since the last slice: slice it again".into()),
        Some(_) => {}
    }
    if s.printer_host().is_none() {
        return Err("no printer is set up: add its Moonraker address in the Device tab".into());
    }
    Ok(())
}

/// What the printer says it is doing (`printing`, `paused`, `standby`…), from its last status;
/// an error when there is no printer or it cannot be reached.
fn printer_state(s: &Session) -> std::result::Result<String, String> {
    let host = s.printer_host().ok_or("no printer is set up: add its Moonraker address in the Device tab")?;
    let status = host.status();
    if !status.reachable {
        return Err("the printer cannot be reached".into());
    }
    Ok(status.state)
}

/// Pause Print: the printer is printing.
fn can_pause(s: &Session) -> std::result::Result<(), String> {
    match printer_state(s)?.as_str() {
        "printing" => Ok(()),
        other => Err(format!("the printer is not printing ({other})")),
    }
}

/// Resume Print: the printer is paused.
fn can_resume(s: &Session) -> std::result::Result<(), String> {
    match printer_state(s)?.as_str() {
        "paused" => Ok(()),
        other => Err(format!("the printer is not paused ({other})")),
    }
}

/// Cancel Print: the printer is printing or paused.
fn can_cancel(s: &Session) -> std::result::Result<(), String> {
    match printer_state(s)?.as_str() {
        "printing" | "paused" => Ok(()),
        other => Err(format!("the printer has no print to cancel ({other})")),
    }
}

/// Print: the upload with `start` always true, its reply built from [`StartResult`].
fn start(s: &mut Session, p: &Value) -> Result<Value> {
    let (job, name, bytes) = send(s, p, true, START)?;
    serde_json::to_value(StartResult { job, name, bytes: bytes as u64, start: true, param_warnings: Vec::new() })
        .map_err(|e| EngineError::Other(format!("{START}: {e}")))
}

/// Sends the held slice's G-code to the printer under `name` (default: the design's name):
/// the upload job, the file name and its size in bytes.
fn send(s: &mut Session, p: &Value, start: bool, cmd: &str) -> Result<(u64, String, usize)> {
    let held = held(s, cmd)?;
    if held.stale(&s.doc) {
        return Err(bad(cmd, "the design changed since the last slice; slice it again before uploading"));
    }
    let name = match p.get("name") {
        None | Some(Value::Null) => gcode_file_name(&s.doc.name),
        Some(Value::String(n)) => gcode_file_name(n),
        Some(_) => return Err(bad(cmd, "`name` must be a file name")),
    };
    let bytes = held.sliced.gcode.len();
    let gcode = held.sliced.gcode.clone();
    let job = host(s, cmd)?.upload(&name, gcode, start).map_err(|e| EngineError::Other(format!("{cmd}: {e}")))?;
    Ok((job, name, bytes))
}

fn job(s: &mut Session, p: &Value) -> Result<Value> {
    let id = p.get("job").and_then(Value::as_u64).ok_or_else(|| bad(JOB, "`job` is required"))?;
    let state = host(s, JOB)?.job(id).ok_or_else(|| bad(JOB, format!("no job {id}")))?;
    let mut out = serde_json::to_value(&state).unwrap_or(Value::Null);
    if let Value::Object(map) = &mut out {
        map.insert("job".into(), json!(id));
        map.insert("finished".into(), json!(state.finished()));
    }
    Ok(out)
}

fn status(s: &mut Session, _p: &Value) -> Result<Value> {
    let Some(host) = s.printer_host() else {
        return Ok(json!({"installed": false, "reachable": false, "state": "", "error": "no printer is set up"}));
    };
    let mut out = serde_json::to_value(host.status()).unwrap_or(Value::Null);
    if let Value::Object(map) = &mut out {
        map.insert("installed".into(), json!(true));
        map.insert("printer".into(), serde_json::to_value(host.info()).unwrap_or(Value::Null));
    }
    Ok(out)
}

fn cancel(s: &mut Session, _p: &Value) -> Result<Value> {
    let job = host(s, CANCEL)?.cancel_print().map_err(|e| EngineError::Other(format!("{CANCEL}: {e}")))?;
    Ok(json!({"job": job}))
}

/// The file a command writes its G-code to: an absolute path, so a relative one (a script's
/// mistake, a hostile value) never lands in whatever folder the process happens to run in.
fn output_path<'a>(p: &'a Value, cmd: &str) -> Result<Option<&'a str>> {
    match p.get("path") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(x)) if !x.trim().is_empty() && x.len() < 4096 => {
            if std::path::Path::new(x.trim()).is_absolute() {
                Ok(Some(x.as_str()))
            } else {
                Err(bad(cmd, "`path` must be an absolute file path"))
            }
        }
        Some(_) => Err(bad(cmd, "`path` must be a file path")),
    }
}

fn slice(s: &mut Session, p: &Value) -> Result<Value> {
    let path = output_path(p, SLICE)?;
    let config = config_text(s, p)?;
    let bodies = string_list(SLICE, p, "bodies")?;
    // The held slice already answers this request: the same design (placement and overrides
    // included), the same settings text (a profile file edited on disk reads differently) and
    // the same bodies.
    let current = s.print_slice().filter(|h| !h.stale(&s.doc) && h.config == config && h.bodies == bodies).cloned();
    if bool_(p, "check").unwrap_or(false) {
        return Ok(json!({"current": current.is_some()}));
    }
    if let Some(held) = current {
        if let Some(path) = path {
            solidcraft_io::vfs::write(path, &held.sliced.gcode).map_err(|e| EngineError::Other(format!("{path}: {e}")))?;
        }
        let mut out = slice_result(&held.sliced, &held.slicer, path);
        if let Value::Object(map) = &mut out {
            map.insert("reused".into(), Value::Bool(true));
        }
        return Ok(out);
    }
    let parts = parts(s, &bodies)?;
    let slicer = solidcraft_print::default_slicer();
    let pl = s.doc.print.placement;
    let placement = solidcraft_print::Placement { x: pl.x as f32, y: pl.y as f32, rotation_deg: pl.rotation as f32 };
    let sliced = slicer
        .slice(&Job { parts: &parts, config: &config, placement, now: slicing_time() })
        .map_err(|e| EngineError::Other(format!("{SLICE}: {e}")))?;
    if let Some(path) = path {
        solidcraft_io::vfs::write(path, &sliced.gcode).map_err(|e| EngineError::Other(format!("{path}: {e}")))?;
    }
    let out = slice_result(&sliced, &slicer.name(), path);
    s.set_print_slice(Some(HeldSlice { sliced, doc: s.doc.clone(), bodies, config, slicer: slicer.name() }));
    Ok(out)
}

/// The moment of slicing for the G-code header: Unix seconds, in UTC (offset 0), from the clock
/// the browser build has too; None if the clock reads before 1970.
fn slicing_time() -> Option<(i64, i32)> {
    let secs = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).ok()?.as_secs();
    Some((i64::try_from(secs).ok()?, 0))
}

/// What print.slice reports about a slice.
fn slice_result(sliced: &solidcraft_print::Sliced, slicer: &str, path: Option<&str>) -> Value {
    let mut out = json!({
        "bytes": sliced.gcode.len(),
        "layers": sliced.layers,
        "segments": sliced.toolpaths.segments(),
        "time_s": sliced.time_s,
        "filament_mm": sliced.filament_mm,
        "filament_g": sliced.filament_g,
        "slicer": slicer,
        "refused": sliced.report.refused.iter().map(|r| json!({"key": r.key, "value": r.value, "reason": r.reason})).collect::<Vec<_>>(),
        "ignored": sliced.report.ignored,
        "warnings": sliced.report.warnings,
    });
    if let (Some(path), Value::Object(map)) = (path, &mut out) {
        map.insert("path".into(), Value::String(path.to_string()));
    }
    out
}

fn held<'a>(s: &'a Session, cmd: &str) -> Result<&'a HeldSlice> {
    s.print_slice().map(|h| &**h).ok_or_else(|| bad(cmd, "nothing sliced yet: run print.slice first"))
}

fn preview(s: &mut Session, p: &Value) -> Result<Value> {
    let held = held(s, PREVIEW)?;
    let paths: &Toolpaths = &held.sliced.toolpaths;
    let bounds = paths.bounds().map(|b| json!({"min": b.min, "max": b.max}));
    let features: Vec<Value> = paths
        .by_feature()
        .iter()
        .map(|t| {
            json!({
                "feature": t.feature.map_or("unknown", |f| f.id()),
                "label": t.feature.map_or("Unknown", |f| f.label()),
                "paths": t.paths,
                "length_mm": t.length_mm,
            })
        })
        .collect();
    let mut out = json!({
        "stale": held.stale(&s.doc),
        "slicer": held.slicer,
        "layers": paths.layers.len(),
        "segments": paths.segments(),
        "time_s": held.sliced.time_s,
        "filament_mm": held.sliced.filament_mm,
        "filament_g": held.sliced.filament_g,
        "bed": held.sliced.bed,
        "printable_height": held.sliced.printable_height,
        "offset": held.sliced.offset,
        "placement": held.doc.print.placement,
        "file_beads": {"count": paths.file_beads.len(), "length_mm": paths.file_beads.iter().map(|b| b.length_mm()).sum::<f64>()},
        "bounds": bounds,
        "z": paths.layers.iter().map(|l| l.z).collect::<Vec<_>>(),
        "features": features,
    });
    match p.get("layer") {
        None | Some(Value::Null) => {}
        Some(v) => {
            let index = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| bad(PREVIEW, "`layer` must be a layer index"))?;
            let layer = paths.layers.get(index).ok_or_else(|| bad(PREVIEW, format!("no layer {index}: the slice has {}", paths.layers.len())))?;
            let points: usize = layer.paths.iter().map(|p| p.points.len()).sum();
            if points > MAX_PREVIEW_POINTS {
                return Err(bad(
                    PREVIEW,
                    format!(
                        "layer {index} has {points} points, more than the {MAX_PREVIEW_POINTS} one answer carries; read the toolpaths from the session instead"
                    ),
                ));
            }
            let layer = json!({
                "index": index,
                "z": layer.z,
                "height": layer.height,
                "time_s": layer.time_s,
                "paths": layer.paths.iter().map(|p| json!({
                    "feature": p.feature.map_or("unknown", |f| f.id()),
                    "tool": p.tool,
                    "width_mm": p.width_mm,
                    "speed_mm_s": p.speed_mm_s,
                    "points": p.points,
                })).collect::<Vec<_>>(),
            });
            if let Value::Object(map) = &mut out {
                map.insert("layer".into(), layer);
            }
        }
    }
    Ok(out)
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let path = output_path(p, SAVE)?.ok_or_else(|| bad(SAVE, "`path` is required"))?;
    let held = held(s, SAVE)?;
    solidcraft_io::vfs::write(path, &held.sliced.gcode).map_err(|e| EngineError::Other(format!("{path}: {e}")))?;
    Ok(json!({"path": path, "bytes": held.sliced.gcode.len(), "stale": held.stale(&s.doc)}))
}

/// The settings files `config` names, read as one map that may not define a key twice, and
/// which file each key came from.
fn config_files(p: &Value, cmd: &str) -> Result<(Map<String, Value>, Map<String, Value>)> {
    let paths: Vec<&str> = match p.get("config") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(list)) => {
            list.iter().map(|v| v.as_str().ok_or_else(|| bad(cmd, "`config` must be a path or a list of paths"))).collect::<Result<_>>()?
        }
        Some(_) => return Err(bad(cmd, "`config` must be a path or a list of paths")),
    };
    let mut config: Map<String, Value> = Map::new();
    let mut from: Map<String, Value> = Map::new();
    for path in paths {
        if path.trim().is_empty() || path.len() >= 4096 {
            return Err(bad(cmd, "`config` paths must not be empty"));
        }
        let bytes = solidcraft_io::vfs::read(path, MAX_CONFIG_BYTES).map_err(|e| EngineError::Other(format!("{path}: {e}")))?;
        let map = match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(map)) => map,
            Ok(_) => return Err(bad(cmd, format!("{path}: the settings file must hold a JSON object of setting keys"))),
            Err(e) => return Err(bad(cmd, format!("{path}: {e}"))),
        };
        for (k, v) in map {
            if let Some(Value::String(earlier)) = from.get(&k) {
                return Err(bad(cmd, format!("setting `{k}` is in both {earlier} and {path}; a key belongs to one file")));
            }
            from.insert(k.clone(), Value::String(path.to_string()));
            config.insert(k, v);
        }
    }
    Ok((config, from))
}

/// The settings as one JSON object text: the files `config` names, the design's own profiles
/// (and any older overrides) over them, and `settings` over both.
fn config_text(s: &Session, p: &Value) -> Result<String> {
    let (mut config, _) = config_files(p, SLICE)?;
    config.extend(s.doc.print.merged());
    match p.get("settings") {
        None | Some(Value::Null) => {}
        Some(Value::Object(over)) => config.extend(over.iter().map(|(k, v)| (k.clone(), v.clone()))),
        Some(_) => return Err(bad(SLICE, "`settings` must be an object of setting keys")),
    }
    Ok(Value::Object(config).to_string())
}

/// The chord tolerance the bodies are meshed at for slicing, in millimetres: fixed, not a share of
/// the body's size, so a part slices the same whatever else is in the design. Fine enough that the
/// mesh's facets don't show in the toolpaths. To become a setting.
const SLICE_CHORD_MM: f64 = 0.002;

/// The bodies to print, tessellated at [`SLICE_CHORD_MM`] and welded the way the mesh export does,
/// so each is closed where its faces meet.
fn parts(s: &Session, bodies: &[String]) -> Result<Vec<Part>> {
    let state = s.world_state()?;
    for name in bodies {
        if !state.bodies.iter().any(|b| b.name == *name) {
            return Err(bad(SLICE, format!("unknown body name `{name}`")));
        }
    }
    let mut parts = Vec::new();
    for b in state.bodies.iter().filter(|b| bodies.is_empty() || bodies.contains(&b.name)) {
        let mesh = b.body.mesh(&solidcraft_kernel::MeshTolerance::chord(SLICE_CHORD_MM))?;
        let eps = (b.body.size() * 1e-6).max(1e-7);
        let (positions, triangles) = solidcraft_io::weld(&mesh.positions, &mesh.triangles, eps);
        let positions = positions.iter().map(|p| [p.x as f32, p.y as f32, p.z as f32]).collect();
        parts.push(Part { name: b.name.clone(), positions, triangles });
    }
    if parts.is_empty() {
        return Err(bad(SLICE, "nothing to print: the design has no bodies"));
    }
    Ok(parts)
}
