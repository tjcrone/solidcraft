//! Saves the design's own copy of the four print profiles it is sliced with: `print.printer`,
//! `print.nozzle`, `print.filament` and `print.process`, each a `name` and its `settings` (every
//! slicer key of that kind, OrcaSlicer names), taken from the user's print library
//! (`crate::print_settings`). A design then slices the same wherever it is opened, and a profile
//! changed in the library later reaches it only when it is taken again. An older design has no
//! profiles: it takes them the first time it is printed, and the overrides it saved in
//! `print.overlay` are laid into them then, so no step rewrites it. The last release refuses the
//! newer format number.
