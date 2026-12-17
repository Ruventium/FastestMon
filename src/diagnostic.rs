#![windows_subsystem = "windows"]
mod checks;
mod console;
mod diagnostic_ui;
mod font;
mod frames;
mod intel;
mod memory;
mod metrics;
mod nvidia;
mod pawn;
#[path = "../examples/dxgi_probe.rs"]
mod probe;
mod report_zip;
mod service;
mod wddm;
fn main() {
    diagnostic_ui::dispatch(true);
}
