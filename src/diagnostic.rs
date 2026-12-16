#![windows_subsystem = "windows"]
mod checks;
mod diagnostic_ui;
mod frames;
mod intel;
mod memory;
mod metrics;
#[path = "../examples/dxgi_probe.rs"]
mod probe;
mod report_zip;
mod service;
mod wddm;
fn main() {
    diagnostic_ui::dispatch(true);
}
