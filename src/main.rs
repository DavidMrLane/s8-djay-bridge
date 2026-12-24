mod controller;
mod mapping;
mod midi;
mod performer;
mod skia_screen;
mod telemetry;
mod track_comments;
mod bridge;

fn main() -> anyhow::Result<()> {
    bridge::run()
}
