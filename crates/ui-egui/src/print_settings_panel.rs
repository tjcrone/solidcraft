//! The Print workspace's Settings panel, in the shared host's left column on Prepare and Preview: the
//! design's setup (its printer, nozzle, filament and process profiles, each picked from the print
//! library and copied into the design), then the slicer's settings in the sections OrcaSlicer
//! users know (Printer, Filament, and Process as Quality, Strength, Speed, Support and Others),
//! each folded until opened, and an Advanced section for any key the catalogue leaves out. A
//! search above them shows the matching fields of every section. Every field shows the design's
//! own value and changes it at once through `print.settings.set`, which is undoable and saved in
//! the design; a value that differs from the library's profile of the same name is marked, and
//! goes to the library only when the profile is saved there.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::{SolveApp, ui_kit};
use solidcraft_theme::Tokens;

/// What a field edits.
#[derive(Clone, Copy)]
pub enum Kind {
    /// A number with a unit, written as the files write it (`"0.16"`).
    Number { min: f64, max: f64, step: f64, decimals: usize, unit: &'static str },
    /// A whole number.
    Int { min: i64, max: i64, unit: &'static str },
    /// A percentage written as `"15%"`.
    Percent,
    /// `"1"` or `"0"`.
    Bool,
    /// One of the engine's names; each with its label's message id.
    Choice(&'static [(&'static str, &'static str)]),
}

pub struct Field {
    pub key: &'static str,
    /// Message id of the label.
    pub label: &'static str,
    pub kind: Kind,
}

/// One section of the catalogue.
pub struct Section {
    /// Message id of the section's name.
    pub label: &'static str,
    pub fields: &'static [Field],
}

const fn num(key: &'static str, label: &'static str, min: f64, max: f64, step: f64, decimals: usize, unit: &'static str) -> Field {
    Field { key, label, kind: Kind::Number { min, max, step, decimals, unit } }
}
const fn mm(key: &'static str, label: &'static str, min: f64, max: f64) -> Field {
    num(key, label, min, max, 0.02, 2, "mm")
}
const fn speed(key: &'static str, label: &'static str) -> Field {
    num(key, label, 1.0, 1000.0, 5.0, 0, "mm/s")
}
const fn int(key: &'static str, label: &'static str, min: i64, max: i64, unit: &'static str) -> Field {
    Field { key, label, kind: Kind::Int { min, max, unit } }
}
const fn pct(key: &'static str, label: &'static str) -> Field {
    Field { key, label, kind: Kind::Percent }
}
const fn flag(key: &'static str, label: &'static str) -> Field {
    Field { key, label, kind: Kind::Bool }
}
const fn pick(key: &'static str, label: &'static str, options: &'static [(&'static str, &'static str)]) -> Field {
    Field { key, label, kind: Kind::Choice(options) }
}

const INFILL_PATTERNS: &[(&str, &str)] = &[
    ("gyroid", "print.opt.gyroid"),
    ("grid", "print.opt.grid"),
    ("cubic", "print.opt.cubic"),
    ("adaptivecubic", "print.opt.adaptivecubic"),
    ("crosshatch", "print.opt.crosshatch"),
    ("honeycomb", "print.opt.honeycomb"),
    ("lightning", "print.opt.lightning"),
    ("rectilinear", "print.opt.rectilinear"),
    ("triangles", "print.opt.triangles"),
    ("concentric", "print.opt.concentric"),
];
/// The line and curve fills the slicer draws solid layers with (top, bottom and internal solid).
const SOLID_PATTERNS: &[(&str, &str)] = &[
    ("monotonic", "print.opt.monotonic"),
    ("monotonicline", "print.opt.monotonicline"),
    ("rectilinear", "print.opt.rectilinear"),
    ("alignedrectilinear", "print.opt.alignedrectilinear"),
    ("concentric", "print.opt.concentric"),
    ("hilbertcurve", "print.opt.hilbertcurve"),
    ("archimedeanchords", "print.opt.archimedeanchords"),
    ("octagramspiral", "print.opt.octagramspiral"),
];
const SUPPORT_TYPES: &[(&str, &str)] = &[
    ("normal(auto)", "print.opt.normal_auto"),
    ("tree(auto)", "print.opt.tree_auto"),
    ("normal(manual)", "print.opt.normal_manual"),
    ("tree(manual)", "print.opt.tree_manual"),
];
const SUPPORT_STYLES: &[(&str, &str)] = &[
    ("default", "print.opt.default"),
    ("grid", "print.opt.grid"),
    ("snug", "print.opt.snug"),
    ("tree_slim", "print.opt.tree_slim"),
    ("tree_strong", "print.opt.tree_strong"),
    ("tree_hybrid", "print.opt.tree_hybrid"),
    ("organic", "print.opt.organic"),
];
const SUPPORT_BASE_PATTERNS: &[(&str, &str)] = &[
    ("default", "print.opt.default"),
    ("rectilinear", "print.opt.rectilinear"),
    ("rectilinear-grid", "print.opt.rectilinear_grid"),
    ("honeycomb", "print.opt.honeycomb"),
    ("lightning", "print.opt.lightning"),
    ("hollow", "print.opt.hollow"),
];
const INTERFACE_PATTERNS: &[(&str, &str)] = &[
    ("auto", "print.opt.auto"),
    ("rectilinear", "print.opt.rectilinear"),
    ("concentric", "print.opt.concentric"),
    ("rectilinear_interlaced", "print.opt.rectilinear_interlaced"),
    ("grid", "print.opt.grid"),
];
const BRIM_TYPES: &[(&str, &str)] = &[
    ("auto_brim", "print.opt.auto"),
    ("no_brim", "print.opt.none"),
    ("outer_only", "print.opt.outer_only"),
    ("inner_only", "print.opt.inner_only"),
    ("outer_and_inner", "print.opt.outer_and_inner"),
];
const SEAM_POSITIONS: &[(&str, &str)] =
    &[("aligned", "print.opt.aligned"), ("nearest", "print.opt.nearest"), ("back", "print.opt.back"), ("random", "print.opt.random")];
const WALL_SEQUENCES: &[(&str, &str)] = &[
    ("inner wall/outer wall", "print.opt.inner_outer"),
    ("outer wall/inner wall", "print.opt.outer_inner"),
    ("inner-outer-inner wall", "print.opt.inner_outer_inner"),
];
const SHELL_THICKNESS: &[(&str, &str)] = &[
    ("none", "print.opt.none"),
    ("ensure_critical_only", "print.opt.critical_only"),
    ("ensure_moderate", "print.opt.moderate"),
    ("ensure_all", "print.opt.all"),
];
const FUZZY_SKIN: &[(&str, &str)] =
    &[("none", "print.opt.none"), ("external", "print.opt.outer_walls"), ("all", "print.opt.all_walls"), ("allwalls", "print.opt.all_walls_contour")];
const Z_HOP_TYPES: &[(&str, &str)] = &[
    ("Normal Lift", "print.opt.lift_normal"),
    ("Slope Lift", "print.opt.lift_slope"),
    ("Spiral Lift", "print.opt.lift_spiral"),
    ("Auto Lift", "print.opt.lift_auto"),
];
const PRINT_SEQUENCES: &[(&str, &str)] = &[("by layer", "print.opt.by_layer"), ("by object", "print.opt.by_object")];
const GCODE_FLAVORS: &[(&str, &str)] = &[
    ("klipper", "print.opt.klipper"),
    ("marlin", "print.opt.marlin"),
    ("marlin2", "print.opt.marlin2"),
    ("reprapfirmware", "print.opt.reprapfirmware"),
];

/// The catalogue, one section per page, in the order the window lists them. Every key is one
/// the slicer reads (a test checks), named as OrcaSlicer files name it.
pub const SECTIONS: &[Section] = &[
    Section {
        label: "print.page_printer",
        fields: &[
            num("nozzle_diameter", "print.key.nozzle_diameter", 0.1, 2.0, 0.05, 2, "mm"),
            num("printable_height", "print.key.printable_height", 10.0, 2000.0, 5.0, 0, "mm"),
            pick("gcode_flavor", "print.key.gcode_flavor", GCODE_FLAVORS),
            mm("retraction_length", "print.key.retraction_length", 0.0, 20.0),
            speed("retraction_speed", "print.key.retraction_speed"),
            speed("deretraction_speed", "print.key.deretraction_speed"),
            mm("retraction_minimum_travel", "print.key.retraction_minimum_travel", 0.0, 50.0),
            flag("retract_when_changing_layer", "print.key.retract_when_changing_layer"),
            mm("z_hop", "print.key.z_hop", 0.0, 10.0),
            pick("z_hop_types", "print.key.z_hop_types", Z_HOP_TYPES),
            mm("retract_lift_above", "print.key.retract_lift_above", 0.0, 2000.0),
            mm("retract_lift_below", "print.key.retract_lift_below", 0.0, 2000.0),
            flag("wipe", "print.key.wipe"),
            mm("wipe_distance", "print.key.wipe_distance", 0.0, 20.0),
            num("extruder_clearance_radius", "print.key.extruder_clearance_radius", 1.0, 500.0, 1.0, 0, "mm"),
            num("extruder_clearance_height_to_rod", "print.key.extruder_clearance_height_to_rod", 1.0, 500.0, 1.0, 0, "mm"),
            num("extruder_clearance_height_to_lid", "print.key.extruder_clearance_height_to_lid", 1.0, 1000.0, 1.0, 0, "mm"),
        ],
    },
    Section {
        label: "print.page_filament",
        fields: &[
            num("filament_diameter", "print.key.filament_diameter", 1.0, 3.5, 0.01, 2, "mm"),
            num("filament_flow_ratio", "print.key.filament_flow_ratio", 0.5, 1.5, 0.01, 3, ""),
            num("filament_density", "print.key.filament_density", 0.5, 5.0, 0.01, 2, "g/cm³"),
            num("filament_cost", "print.key.filament_cost", 0.0, 1000.0, 1.0, 2, "/kg"),
            int("nozzle_temperature", "print.key.nozzle_temperature", 0, 350, "°C"),
            int("nozzle_temperature_initial_layer", "print.key.nozzle_temperature_initial_layer", 0, 350, "°C"),
            int("hot_plate_temp", "print.key.hot_plate_temp", 0, 150, "°C"),
            int("hot_plate_temp_initial_layer", "print.key.hot_plate_temp_initial_layer", 0, 150, "°C"),
            flag("enable_pressure_advance", "print.key.enable_pressure_advance"),
            num("pressure_advance", "print.key.pressure_advance", 0.0, 2.0, 0.005, 3, ""),
            int("fan_min_speed", "print.key.fan_min_speed", 0, 100, "%"),
            int("fan_max_speed", "print.key.fan_max_speed", 0, 100, "%"),
            int("fan_cooling_layer_time", "print.key.fan_cooling_layer_time", 0, 1000, "s"),
            int("close_fan_the_first_x_layers", "print.key.close_fan_the_first_x_layers", 0, 1000, ""),
            flag("slow_down_for_layer_cooling", "print.key.slow_down_for_layer_cooling"),
            int("slow_down_layer_time", "print.key.slow_down_layer_time", 0, 1000, "s"),
            speed("slow_down_min_speed", "print.key.slow_down_min_speed"),
            flag("enable_overhang_bridge_fan", "print.key.enable_overhang_bridge_fan"),
            int("overhang_fan_speed", "print.key.overhang_fan_speed", 0, 100, "%"),
        ],
    },
    Section {
        label: "print.page_quality",
        fields: &[
            mm("layer_height", "print.key.layer_height", 0.04, 1.0),
            mm("initial_layer_print_height", "print.key.initial_layer_print_height", 0.04, 1.0),
            mm("line_width", "print.key.line_width", 0.1, 2.0),
            pick("seam_position", "print.key.seam_position", SEAM_POSITIONS),
            pick("wall_sequence", "print.key.wall_sequence", WALL_SEQUENCES),
            flag("only_one_wall_first_layer", "print.key.only_one_wall_first_layer"),
            pick("ensure_vertical_shell_thickness", "print.key.ensure_vertical_shell_thickness", SHELL_THICKNESS),
            pick("fuzzy_skin", "print.key.fuzzy_skin", FUZZY_SKIN),
            mm("fuzzy_skin_thickness", "print.key.fuzzy_skin_thickness", 0.0, 2.0),
            mm("fuzzy_skin_point_distance", "print.key.fuzzy_skin_point_distance", 0.0, 2.0),
            pct("bridge_flow", "print.key.bridge_flow"),
            flag("thick_bridges", "print.key.thick_bridges"),
            flag("small_area_infill_flow_compensation", "print.key.small_area_infill_flow_compensation"),
        ],
    },
    Section {
        label: "print.page_strength",
        fields: &[
            int("wall_loops", "print.key.wall_loops", 0, 50, ""),
            int("top_shell_layers", "print.key.top_shell_layers", 0, 50, ""),
            mm("top_shell_thickness", "print.key.top_shell_thickness", 0.0, 10.0),
            int("bottom_shell_layers", "print.key.bottom_shell_layers", 0, 50, ""),
            mm("bottom_shell_thickness", "print.key.bottom_shell_thickness", 0.0, 10.0),
            pct("sparse_infill_density", "print.key.sparse_infill_density"),
            pick("sparse_infill_pattern", "print.key.sparse_infill_pattern", INFILL_PATTERNS),
            pick("internal_solid_infill_pattern", "print.key.internal_solid_infill_pattern", SOLID_PATTERNS),
            pick("top_surface_pattern", "print.key.top_surface_pattern", SOLID_PATTERNS),
            pick("bottom_surface_pattern", "print.key.bottom_surface_pattern", SOLID_PATTERNS),
            pct("infill_wall_overlap", "print.key.infill_wall_overlap"),
            pct("top_bottom_infill_wall_overlap", "print.key.top_bottom_infill_wall_overlap"),
            mm("sparse_infill_anchor", "print.key.sparse_infill_anchor", 0.0, 50.0),
            mm("sparse_infill_anchor_max", "print.key.sparse_infill_anchor_max", 0.0, 100.0),
            pct("top_surface_density", "print.key.top_surface_density"),
            pct("bottom_surface_density", "print.key.bottom_surface_density"),
            flag("interface_shells", "print.key.interface_shells"),
        ],
    },
    Section {
        label: "print.page_speed",
        fields: &[
            speed("initial_layer_speed", "print.key.initial_layer_speed"),
            speed("initial_layer_infill_speed", "print.key.initial_layer_infill_speed"),
            speed("outer_wall_speed", "print.key.outer_wall_speed"),
            speed("inner_wall_speed", "print.key.inner_wall_speed"),
            speed("sparse_infill_speed", "print.key.sparse_infill_speed"),
            speed("internal_solid_infill_speed", "print.key.internal_solid_infill_speed"),
            speed("top_surface_speed", "print.key.top_surface_speed"),
            speed("gap_infill_speed", "print.key.gap_infill_speed"),
            speed("bridge_speed", "print.key.bridge_speed"),
            speed("internal_bridge_speed", "print.key.internal_bridge_speed"),
            speed("support_speed", "print.key.support_speed"),
            speed("support_interface_speed", "print.key.support_interface_speed"),
            speed("travel_speed", "print.key.travel_speed"),
            flag("enable_overhang_speed", "print.key.enable_overhang_speed"),
            speed("overhang_1_4_speed", "print.key.overhang_1_4_speed"),
            speed("overhang_2_4_speed", "print.key.overhang_2_4_speed"),
            speed("overhang_3_4_speed", "print.key.overhang_3_4_speed"),
            speed("overhang_4_4_speed", "print.key.overhang_4_4_speed"),
        ],
    },
    Section {
        label: "print.page_support",
        fields: &[
            flag("enable_support", "print.key.enable_support"),
            pick("support_type", "print.key.support_type", SUPPORT_TYPES),
            pick("support_style", "print.key.support_style", SUPPORT_STYLES),
            int("support_threshold_angle", "print.key.support_threshold_angle", 0, 90, "°"),
            flag("support_on_build_plate_only", "print.key.support_on_build_plate_only"),
            flag("support_critical_regions_only", "print.key.support_critical_regions_only"),
            flag("support_remove_small_overhang", "print.key.support_remove_small_overhang"),
            mm("support_top_z_distance", "print.key.support_top_z_distance", 0.0, 2.0),
            mm("support_bottom_z_distance", "print.key.support_bottom_z_distance", 0.0, 2.0),
            mm("support_object_xy_distance", "print.key.support_object_xy_distance", 0.0, 10.0),
            pick("support_base_pattern", "print.key.support_base_pattern", SUPPORT_BASE_PATTERNS),
            mm("support_base_pattern_spacing", "print.key.support_base_pattern_spacing", 0.0, 20.0),
            int("support_interface_top_layers", "print.key.support_interface_top_layers", 0, 20, ""),
            int("support_interface_bottom_layers", "print.key.support_interface_bottom_layers", -1, 20, ""),
            mm("support_interface_spacing", "print.key.support_interface_spacing", 0.0, 10.0),
            pick("support_interface_pattern", "print.key.support_interface_pattern", INTERFACE_PATTERNS),
            mm("support_expansion", "print.key.support_expansion", -10.0, 10.0),
            mm("support_line_width", "print.key.support_line_width", 0.0, 2.0),
            int("tree_support_branch_angle", "print.key.tree_support_branch_angle", 0, 60, "°"),
            mm("tree_support_branch_distance", "print.key.tree_support_branch_distance", 0.5, 20.0),
            mm("tree_support_branch_diameter", "print.key.tree_support_branch_diameter", 0.5, 20.0),
            int("tree_support_wall_count", "print.key.tree_support_wall_count", 0, 10, ""),
            int("raft_layers", "print.key.raft_layers", 0, 100, ""),
            mm("raft_contact_distance", "print.key.raft_contact_distance", 0.0, 2.0),
        ],
    },
    Section {
        label: "print.page_others",
        fields: &[
            pick("brim_type", "print.key.brim_type", BRIM_TYPES),
            num("brim_width", "print.key.brim_width", 0.0, 50.0, 0.5, 1, "mm"),
            int("skirt_loops", "print.key.skirt_loops", 0, 20, ""),
            num("skirt_distance", "print.key.skirt_distance", 0.0, 50.0, 0.5, 1, "mm"),
            int("skirt_height", "print.key.skirt_height", 0, 1000, ""),
            pick("print_sequence", "print.key.print_sequence", PRINT_SEQUENCES),
            flag("bridge_no_support", "print.key.bridge_no_support"),
        ],
    },
];

/// Every catalogued field.
pub fn fields() -> impl Iterator<Item = &'static Field> {
    SECTIONS.iter().flat_map(|s| s.fields.iter())
}

/// The panel's default width: room for a label, the widest control (a choice) and its reset button.
pub(crate) const WIDTH: f32 = 340.0;

/// The label column of the card's rows: what the width leaves beside a choice and its reset button.
const LABEL_WIDTH: f32 = 136.0;

/// The card and what it keeps between frames.
#[derive(Default)]
pub struct PrintSettingsPanel {
    /// The search text; while it is not empty the card shows the matching fields instead.
    pub filter: String,
    cache: Cache,
    /// The Advanced section's key and value being typed, and the profile a new key goes into.
    custom_key: String,
    custom_value: String,
    custom_kind: usize,
    /// Counts this panel's own writes to the library, so the values are read again after one.
    epoch: u64,
    /// The kind whose profile is being saved under a new name, and the name typed so far.
    save_as: Option<(&'static str, String)>,
}

/// One setting as `print.settings.get` reported it.
#[derive(Clone, Default)]
struct Entry {
    value: Value,
    /// The kind of the design's profile that holds it, `design` for an older override, or `default`.
    source: String,
    /// It differs from the library's profile of the same name.
    changed: bool,
    /// The library's value, when it differs.
    library: Option<Value>,
}

/// One of the design's profiles against the library.
#[derive(Clone, Default)]
struct Held {
    name: String,
    in_library: bool,
    changed: usize,
}

/// The kinds of profile with the message ids of their names, in the order the setup lists them.
const KIND_LABELS: [(&str, &str); 4] =
    [("printer", "print.page_printer"), ("nozzle", "print.kind_nozzle"), ("filament", "print.page_filament"), ("process", "print.kind_process")];

/// The kind of profile a section's settings belong to when no profile holds one yet.
fn section_kind(label: &str) -> &'static str {
    match label {
        "print.page_printer" => "printer",
        "print.page_filament" => "filament",
        _ => "process",
    }
}

/// The values the card last read, and the drafts its fields edit.
#[derive(Default)]
struct Cache {
    /// The session revision and this panel's library writes the values were read for.
    key: Option<(u64, u64)>,
    values: BTreeMap<String, Entry>,
    /// The design's profile of each kind, and the library's profile names of each kind.
    held: BTreeMap<String, Held>,
    library: BTreeMap<String, Vec<String>>,
    numbers: BTreeMap<&'static str, f64>,
    ints: BTreeMap<&'static str, i64>,
}

/// How many settings differ from the library's profiles (or are older overrides).
fn changed_count(app: &SolveApp) -> usize {
    app.print_settings_panel.cache.held.values().map(|h| h.changed).sum::<usize>() + app.session.doc.print.overlay.len()
}

/// How many settings differ from the library, beside the panel's title.
pub(crate) fn shared_status(app: &SolveApp) -> Option<String> {
    let changed = changed_count(app);
    (changed > 0).then(|| solidcraft_ui_text::format("print.overrides_short", &[("n", &changed.to_string())]))
}

/// The panel's body in the shared host: the search, then the sections or the search's results.
pub(crate) fn shared_body(app: &mut SolveApp, ui: &mut egui::Ui) {
    crate::print_workspace::ensure_profiles(app);
    ui_kit::scope(ui, |ui| {
        search_row(app, ui);
        let top = ui.cursor().top();
        let body = egui::ScrollArea::vertical().id_salt("print_settings").min_scrolled_height(0.0).auto_shrink([false, true]).show(ui, |ui| {
            if app.print_settings_panel.filter.trim().is_empty() {
                sections(app, ui);
            } else {
                search_results(app, ui);
            }
        });
        crate::panel_runtime::report_content_extent(ui, top, body.content_size.y, false);
    });
}

/// Every section, folded until opened; the setup starts open.
fn sections(app: &mut SolveApp, ui: &mut egui::Ui) {
    refresh(app);
    let refused = refused(app);
    let setup = app.tr("print.page_setup").to_string();
    ui_kit::section(ui, "print_settings:setup", &setup, true, |ui| setup_section(app, ui));
    for section in SECTIONS {
        let title = app.tr(section.label).to_string();
        ui_kit::section(ui, ("print_settings", section.label), &title, false, |ui| {
            form(ui, |ui| {
                for field in section.fields {
                    field_row(app, ui, field, section_kind(section.label), &refused);
                }
            });
        });
    }
    let advanced = app.tr("print.page_advanced").to_string();
    ui_kit::section(ui, "print_settings:advanced", &advanced, false, |ui| advanced_section(app, ui));
    ui.separator();
    let changed = changed_count(app);
    let label = app.tr("print.reset_all_library").to_string();
    if ui_kit::button(ui, &label, ui_kit::Button::Enabled(changed > 0)).on_hover_text(app.tr("print.reset_all_library_hint")).clicked() {
        let mut params = json!({});
        if let Some(library) = crate::print_workspace::library_dir(app) {
            params["library"] = json!(library);
        }
        if let Err(e) = app.run("print.settings.clear", params) {
            app.set_status(e, true);
        }
    }
}

fn search_row(app: &mut SolveApp, ui: &mut egui::Ui) {
    let id = ui.make_persistent_id("print_settings_search");
    let hint = app.tr("print.search").to_string();
    ui_kit::search_field(ui, id, &mut app.print_settings_panel.filter, &hint);
}

/// A field matches when its key or its label holds every word of the search.
fn matches(filter: &str, field: &Field) -> bool {
    let label = solidcraft_ui_text::tr(field.label).to_lowercase();
    filter.split_whitespace().all(|word| {
        let word = word.to_lowercase();
        field.key.contains(&word) || label.contains(&word)
    })
}

fn search_results(app: &mut SolveApp, ui: &mut egui::Ui) {
    refresh(app);
    let filter = app.print_settings_panel.filter.trim().to_string();
    let refused = refused(app);
    let mut any = false;
    for section in SECTIONS {
        let hits: Vec<&Field> = section.fields.iter().filter(|f| matches(&filter, f)).collect();
        if hits.is_empty() {
            continue;
        }
        any = true;
        let title = app.tr(section.label).to_string();
        ui_kit::settings_section(ui, section.label, &title, |ui| {
            form(ui, |ui| {
                for field in hits.iter().copied() {
                    field_row(app, ui, field, section_kind(section.label), &refused);
                }
            });
        });
    }
    if !any {
        ui_kit::text(ui, app.tr("print.search_none"), ui_kit::Text::Hint("print_search"));
    }
}

fn form(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui_kit::settings_form(ui, LABEL_WIDTH, add);
}

/// What the slicer refused on the last slice, by key.
fn refused(app: &SolveApp) -> BTreeMap<String, String> {
    app.session.print_slice().map(|h| h.sliced.report.refused.iter().map(|r| (r.key.clone(), r.reason.clone())).collect()).unwrap_or_default()
}

/// The first scalar of a value: a per-filament list gives its first entry.
fn scalar(v: &Value) -> Option<&Value> {
    match v {
        Value::Array(items) => items.first(),
        v => Some(v),
    }
}

fn as_number(v: &Value) -> Option<f64> {
    match scalar(v)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_end_matches('%').trim().parse().ok(),
        _ => None,
    }
}

fn as_bool(v: &Value) -> bool {
    match scalar(v) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(s.trim(), "1" | "true" | "on"),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        _ => false,
    }
}

fn as_text(v: &Value) -> String {
    match scalar(v) {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// A value written the way the files write it; a key the file holds as a list is written as one.
fn write_back(current: Option<&Value>, text: String) -> Value {
    if matches!(current, Some(Value::Array(_))) { json!([text]) } else { Value::String(text) }
}

/// Read the values again when the design changed or this panel wrote to the library.
fn refresh(app: &mut SolveApp) {
    let key = (app.session.revision, app.print_settings_panel.epoch);
    if app.print_settings_panel.cache.key.as_ref() == Some(&key) {
        return;
    }
    let library = crate::print_workspace::library_dir(app);
    let keys: Vec<&str> = fields().map(|f| f.key).collect();
    let mut params = json!({"keys": keys});
    if let Some(library) = &library {
        params["library"] = json!(library);
    }
    let mut values = BTreeMap::new();
    let mut held = BTreeMap::new();
    if let Ok(v) = app.run("print.settings.get", params) {
        for (k, entry) in v["settings"].as_object().into_iter().flatten() {
            values.insert(
                k.clone(),
                Entry {
                    value: entry["value"].clone(),
                    source: entry["source"].as_str().unwrap_or("default").to_string(),
                    changed: entry["changed"].as_bool().unwrap_or(false),
                    library: entry.get("library").cloned(),
                },
            );
        }
        for (kind, profile) in v["profiles"].as_object().into_iter().flatten() {
            held.insert(
                kind.clone(),
                Held {
                    name: profile["name"].as_str().unwrap_or_default().to_string(),
                    in_library: profile["in_library"].as_bool().unwrap_or(false),
                    changed: profile["changed"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0),
                },
            );
        }
    }
    let mut names = BTreeMap::new();
    if let Some(library) = &library
        && let Ok(v) = app.run("print.profiles", json!({"library": library}))
    {
        for (kind, list) in v["library"].as_object().into_iter().flatten() {
            names.insert(kind.clone(), list.as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect()).unwrap_or_default());
        }
    }
    let cache = &mut app.print_settings_panel.cache;
    cache.key = Some(key);
    cache.held = held;
    cache.library = names;
    cache.numbers.clear();
    cache.ints.clear();
    for field in fields() {
        let value = values.get(field.key).and_then(|entry| as_number(&entry.value));
        match field.kind {
            Kind::Number { min, .. } => {
                cache.numbers.insert(field.key, value.unwrap_or(min));
            }
            Kind::Percent => {
                cache.numbers.insert(field.key, value.unwrap_or(0.0));
            }
            Kind::Int { min, .. } => {
                cache.ints.insert(field.key, value.map_or(min, |v| v.round() as i64));
            }
            _ => {}
        }
    }
    cache.values = values;
}

/// Change a setting in the design's profile that holds it; one no profile holds yet goes into
/// the profile of `kind`.
fn set(app: &mut SolveApp, key: &str, value: Value, kind: &str) {
    if let Err(e) = app.run("print.settings.set", json!({"set": {key: value}, "kind": kind})) {
        app.set_status(e, true);
    }
}

/// Set a setting back: to the library's value, or (an older override) remove it.
fn reset(app: &mut SolveApp, key: &str) {
    let mut params = json!({"keys": [key]});
    if let Some(library) = crate::print_workspace::library_dir(app) {
        params["library"] = json!(library);
    }
    if let Err(e) = app.run("print.settings.clear", params) {
        app.set_status(e, true);
    }
}

/// Where a value comes from, for the control's hover text: the design's profile, with the
/// library's value when it differs.
fn source_text(app: &SolveApp, entry: &Entry) -> String {
    let profile = app.print_settings_panel.cache.held.get(&entry.source).map(|h| h.name.as_str()).filter(|n| !n.is_empty());
    match (entry.source.as_str(), profile) {
        ("design", _) => app.tr("print.source_design").to_string(),
        (_, Some(name)) if entry.changed => {
            let library = entry.library.as_ref().filter(|v| !v.is_null()).map_or_else(|| app.tr("print.source_library_none").to_string(), as_text);
            solidcraft_ui_text::format("print.source_changed", &[("profile", name), ("value", &library)])
        }
        (_, Some(name)) => solidcraft_ui_text::format("print.source_profile", &[("profile", name)]),
        _ => app.tr("print.source_default").to_string(),
    }
}

/// One field: its label, the control, a button back to the library's value (enabled when the
/// design's value differs from it), and the slicer's complaint from the last slice when it had one.
fn field_row(app: &mut SolveApp, ui: &mut egui::Ui, field: &'static Field, kind: &'static str, refused: &BTreeMap<String, String>) {
    let t = Tokens::get();
    let entry = app.print_settings_panel.cache.values.get(field.key).cloned().unwrap_or_else(|| Entry { source: "default".into(), ..Entry::default() });
    let current = entry.value.clone();
    let overridden = entry.changed || entry.source == "design";
    // The row keeps its shape while a value is typed (the reset button is always there, enabled
    // only for a changed value): a row that changed under the field would take its focus.
    let label = app.tr(field.label).to_string();
    let hover = source_text(app, &entry);
    ui_kit::row(ui, &label, |ui| {
        let response = match field.kind {
            Kind::Number { min, max, step, decimals, unit } => {
                let mut draft = app.print_settings_panel.cache.numbers.get(field.key).copied().unwrap_or(min);
                let response = ui_kit::number_field_on_commit(ui, &mut draft, min..=max, step, unit);
                if response.changed() {
                    app.print_settings_panel.cache.numbers.insert(field.key, draft);
                    set(app, field.key, write_back(Some(&current), format!("{draft:.decimals$}")), kind);
                }
                response
            }
            Kind::Percent => {
                let mut draft = app.print_settings_panel.cache.numbers.get(field.key).copied().unwrap_or(0.0);
                let response = ui_kit::number_field_on_commit(ui, &mut draft, 0.0..=1000.0, 1.0, "%");
                if response.changed() {
                    app.print_settings_panel.cache.numbers.insert(field.key, draft);
                    set(app, field.key, write_back(Some(&current), format!("{draft:.0}%")), kind);
                }
                response
            }
            Kind::Int { min, max, unit } => {
                let mut draft = app.print_settings_panel.cache.ints.get(field.key).copied().unwrap_or(min);
                let response = ui_kit::number_field_on_commit(ui, &mut draft, min..=max, 1.0, unit);
                if response.changed() {
                    app.print_settings_panel.cache.ints.insert(field.key, draft);
                    set(app, field.key, write_back(Some(&current), draft.to_string()), kind);
                }
                response
            }
            Kind::Bool => {
                let mut on = as_bool(&current);
                let text = app.tr("print.enabled").to_string();
                let response = ui_kit::checkbox(ui, &text, &mut on);
                if response.changed() {
                    set(app, field.key, write_back(Some(&current), if on { "1".into() } else { "0".into() }), kind);
                }
                response
            }
            Kind::Choice(options) => {
                let value = as_text(&current);
                let shown = options.iter().find(|(v, _)| *v == value).map_or(value.clone(), |(_, l)| app.tr_by_id(l).to_string());
                let mut picked: Option<&'static str> = None;
                // A choice takes the width it is given: leave the reset button its room in the card.
                let width = (ui.available_width() - ui.spacing().interact_size.y - 2.0 * ui.spacing().item_spacing.x).max(t.control_height);
                let response = ui
                    .scope(|ui| {
                        ui.set_max_width(width);
                        ui_kit::dropdown_menu(ui, ("print_setting", field.key), &shown, |ui| {
                            for (option, label) in options {
                                if ui_kit::list_picker(ui, option, solidcraft_ui_text::tr_by_id(label), *option == value).clicked() {
                                    picked = Some(option);
                                    ui.close();
                                }
                            }
                        })
                    })
                    .inner;
                if let Some(option) = picked
                    && option != value
                {
                    set(app, field.key, write_back(Some(&current), option.to_string()), kind);
                }
                response
            }
        };
        response.on_hover_text(&hover);
        let reset = ui.add_enabled_ui(overridden, |ui| ui_kit::button(ui, "↺", ui_kit::Button::Small)).inner;
        if reset.on_hover_text(app.tr("print.reset_to_library")).clicked() {
            self::reset(app, field.key);
        }
    });
    if let Some(reason) = refused.get(field.key) {
        ui_kit::status_line(ui, reason, ui_kit::StatusTone::Warning);
    }
}

/// The design's setup: its printer, nozzle, filament and process, each picked from the print
/// library. Picking one copies it into the design in place of the profile of that kind. A profile
/// that differs from the library's, or is not in it, says so and offers to save it to the library,
/// to save it under a new name, or to take the library's again.
fn setup_section(app: &mut SolveApp, ui: &mut egui::Ui) {
    let Some(library) = crate::print_workspace::library_dir(app) else {
        ui_kit::text(ui, app.tr("print.setup_no_library"), ui_kit::Text::Hint("print_setup_no_library"));
        return;
    };
    ui_kit::text(ui, app.tr("print.setup_help"), ui_kit::Text::Hint("print_setup_help"));
    for (kind, label) in KIND_LABELS {
        let held = app.print_settings_panel.cache.held.get(kind).cloned().unwrap_or_default();
        let names = app.print_settings_panel.cache.library.get(kind).cloned().unwrap_or_default();
        let label = app.tr(label).to_string();
        let shown = if held.name.is_empty() { app.tr("print.profile_choose").to_string() } else { held.name.clone() };
        let mut picked: Option<String> = None;
        form(ui, |ui| {
            ui_kit::row(ui, &label, |ui| {
                ui_kit::dropdown_menu(ui, ("print_profile", kind), &shown, |ui| {
                    for name in &names {
                        if ui_kit::list_picker(ui, name, name, *name == held.name).clicked() {
                            picked = Some(name.clone());
                            ui.close();
                        }
                    }
                    if names.is_empty() {
                        ui_kit::text(ui, app.tr("print.profile_none"), ui_kit::Text::Hint("print_profile_none"));
                    }
                });
            });
        });
        if let Some(name) = picked {
            take_profile(app, &library, kind, &name);
        }
        if held.name.is_empty() {
            continue;
        }
        if !held.in_library {
            ui_kit::status_line(ui, app.tr("print.profile_not_in_library"), ui_kit::StatusTone::Warning);
        } else if held.changed > 0 {
            let text = solidcraft_ui_text::format("print.profile_changed", &[("n", &held.changed.to_string())]);
            ui_kit::status_line(ui, &text, ui_kit::StatusTone::Warning);
        }
        if held.in_library && held.changed == 0 {
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            if ui_kit::button(ui, app.tr("print.profile_save"), ui_kit::Button::Small).on_hover_text(app.tr("print.profile_save_hint")).clicked() {
                save_profile(app, &library, kind, None);
            }
            if ui_kit::button(ui, app.tr("print.profile_save_as"), ui_kit::Button::Small).clicked() {
                app.print_settings_panel.save_as = Some((kind, held.name.clone()));
            }
            if held.in_library && ui_kit::button(ui, app.tr("print.profile_update"), ui_kit::Button::Small).on_hover_text(app.tr("print.profile_update_hint")).clicked() {
                take_profile(app, &library, kind, &held.name);
            }
        });
        save_as_row(app, ui, &library, kind);
    }
}

/// The name field of a profile being saved under a new name, with its Save and Cancel.
fn save_as_row(app: &mut SolveApp, ui: &mut egui::Ui, library: &str, kind: &'static str) {
    let Some((of, mut name)) = app.print_settings_panel.save_as.clone() else { return };
    if of != kind {
        return;
    }
    let (mut save, mut cancel) = (false, false);
    ui.horizontal(|ui| {
        let id = ui.make_persistent_id(("print_profile_name", kind));
        let hint = app.tr("print.profile_name").to_string();
        ui_kit::bounded_cell_editor(ui, id, &mut name, &hint, false, 128);
        save = ui_kit::button(ui, app.tr("print.profile_save_named"), ui_kit::Button::Enabled(!name.trim().is_empty())).clicked();
        cancel = ui_kit::button(ui, app.tr("print.profile_cancel"), ui_kit::Button::Small).clicked();
    });
    if cancel {
        app.print_settings_panel.save_as = None;
    } else if save {
        if save_profile(app, library, kind, Some(name.trim())) {
            app.print_settings_panel.save_as = None;
        }
    } else {
        app.print_settings_panel.save_as = Some((kind, name));
    }
}

/// Copy the library's profile into the design and remember it as the one used last.
fn take_profile(app: &mut SolveApp, library: &str, kind: &str, name: &str) {
    match app.run("print.profile.use", json!({"library": library, "profiles": {kind: name}})) {
        Ok(_) => {
            app.print_workspace.settings.last_used.insert(kind.to_string(), name.to_string());
            crate::print_workspace::save_settings(app);
        }
        Err(e) => app.set_status(e, true),
    }
}

/// Write the design's profile into the library, under `name` when one is given. Whether it was saved.
fn save_profile(app: &mut SolveApp, library: &str, kind: &str, name: Option<&str>) -> bool {
    let mut params = json!({"library": library, "kind": kind});
    if let Some(name) = name {
        params["name"] = json!(name);
    }
    match app.run("print.profile.save", params) {
        Ok(v) => {
            app.print_settings_panel.epoch = app.print_settings_panel.epoch.wrapping_add(1);
            if let Some(saved) = v["name"].as_str() {
                app.print_workspace.settings.last_used.insert(kind.to_string(), saved.to_string());
                crate::print_workspace::save_settings(app);
                app.set_status(solidcraft_ui_text::format("print.profile_saved", &[("name", saved)]), false);
            }
            true
        }
        Err(e) => {
            app.set_status(e, true);
            false
        }
    }
}

/// The overrides an older build saved that no profile holds, each with its way out, and a row
/// to set any key.
fn advanced_section(app: &mut SolveApp, ui: &mut egui::Ui) {
    let t = Tokens::get();
    ui_kit::text(ui, app.tr("print.advanced_hint"), ui_kit::Text::Hint("print_advanced_help"));
    let overlay = app.session.doc.print.overlay.clone();
    form(ui, |ui| {
        for (key, value) in &overlay {
            let shown = match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            ui_kit::row(ui, key, |ui| {
                ui.label(egui::RichText::new(shown).monospace());
                if ui_kit::button(ui, "↺", ui_kit::Button::Small).on_hover_text(app.tr("print.reset_to_library")).clicked() {
                    reset(app, key);
                }
            });
        }
    });
    ui.add_space(t.space_8);
    let key_label = app.tr("print.advanced_key").to_string();
    let value_label = app.tr("print.advanced_value").to_string();
    let kind_label = app.tr("print.advanced_kind").to_string();
    let chosen = KIND_LABELS.get(app.print_settings_panel.custom_kind).copied().unwrap_or(KIND_LABELS[3]);
    form(ui, |ui| {
        ui_kit::row(ui, &key_label, |ui| {
            let id = ui.make_persistent_id("print_custom_key");
            let hint = app.tr("print.key_example").to_string();
            ui_kit::bounded_cell_editor(ui, id, &mut app.print_settings_panel.custom_key, &hint, false, 64);
        });
        ui_kit::row(ui, &value_label, |ui| {
            let id = ui.make_persistent_id("print_custom_value");
            let hint = app.tr("print.value_example").to_string();
            ui_kit::bounded_cell_editor(ui, id, &mut app.print_settings_panel.custom_value, &hint, false, 256);
        });
        ui_kit::row(ui, &kind_label, |ui| {
            let shown = app.tr(chosen.1).to_string();
            let mut picked = None;
            ui_kit::dropdown_menu(ui, "print_custom_kind", &shown, |ui| {
                for (i, (kind, label)) in KIND_LABELS.iter().enumerate() {
                    if ui_kit::list_picker(ui, kind, solidcraft_ui_text::tr_by_id(label), i == app.print_settings_panel.custom_kind).clicked() {
                        picked = Some(i);
                        ui.close();
                    }
                }
            });
            if let Some(i) = picked {
                app.print_settings_panel.custom_kind = i;
            }
        });
    });
    let key = app.print_settings_panel.custom_key.trim().to_string();
    let value = app.print_settings_panel.custom_value.trim().to_string();
    let known = solidcraft_engine::print::engine_reads(&key);
    if !key.is_empty() && !known {
        ui_kit::status_line(ui, app.tr("print.advanced_unknown"), ui_kit::StatusTone::Warning);
    }
    if ui_kit::button(ui, app.tr("print.advanced_set"), ui_kit::Button::Enabled(!key.is_empty() && !value.is_empty())).clicked() {
        set(app, &key, Value::String(value), chosen.0);
        app.print_settings_panel.custom_key.clear();
        app.print_settings_panel.custom_value.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalogued_key_is_one_the_slicer_reads() {
        let mut seen = std::collections::BTreeSet::new();
        for field in fields() {
            assert!(solidcraft_engine::print::engine_reads(field.key), "the slicer never reads `{}`", field.key);
            assert!(seen.insert(field.key), "`{}` is catalogued twice", field.key);
            assert!(solidcraft_engine::doc::print_settings::PrintSettings::validate_key(field.key).is_ok(), "{}", field.key);
        }
        assert!(seen.len() >= 100, "{} keys", seen.len());
    }

    #[test]
    fn every_label_and_option_is_translated() {
        crate::i18n::install();
        let mut ids: Vec<&str> = fields().map(|f| f.label).collect();
        ids.extend(SECTIONS.iter().map(|s| s.label));
        ids.extend(["print.settings_title", "print.overrides_short", "print.page_setup", "print.page_advanced"]);
        ids.extend(KIND_LABELS.iter().map(|(_, label)| *label));
        ids.extend([
            "print.setup_help",
            "print.setup_no_library",
            "print.profile_choose",
            "print.profile_none",
            "print.profile_not_in_library",
            "print.profile_changed",
            "print.profile_save",
            "print.profile_save_hint",
            "print.profile_save_as",
            "print.profile_save_named",
            "print.profile_cancel",
            "print.profile_name",
            "print.profile_update",
            "print.profile_update_hint",
            "print.profile_saved",
            "print.source_changed",
            "print.source_library_none",
            "print.advanced_kind",
        ]);
        for field in fields() {
            if let Kind::Choice(options) = field.kind {
                ids.extend(options.iter().map(|(_, l)| *l));
            }
        }
        for id in ids {
            assert_ne!(solidcraft_ui_text::tr(id), id, "no English text for `{id}`");
        }
    }

    #[test]
    fn choices_name_the_slicers_values() {
        for field in fields() {
            if let Kind::Choice(options) = field.kind {
                let mut values = std::collections::BTreeSet::new();
                for (value, _) in options {
                    assert!(!value.is_empty() && values.insert(*value), "{}: `{value}`", field.key);
                }
            }
        }
    }

    #[test]
    fn search_matches_key_and_label_words() {
        let field = fields().find(|f| f.key == "sparse_infill_density").unwrap_or_else(|| panic!("catalogued"));
        assert!(matches("infill", field));
        assert!(matches("sparse density", field));
        assert!(!matches("support", field));
    }
}
