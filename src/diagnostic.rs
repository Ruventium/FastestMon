#![windows_subsystem = "windows"]
mod amd;
mod chains;
mod checks;
mod console;
mod diagnostic_ui;
mod font;
mod frames;
mod intel;
#[cfg_attr(not(test), allow(dead_code))]
mod locale;
mod memory;
mod metrics;
mod nvidia;
mod pawn;
#[path = "../examples/dxgi_probe.rs"]
mod probe;
mod report_zip;
mod service;
mod shape;
// The standalone dialog uses the same palette but has no profile editor.
#[cfg_attr(not(test), allow(dead_code))]
mod theme;
mod wddm;
fn main() {
    locale::Language::Auto.activate();
    diagnostic_ui::dispatch(true);
}
