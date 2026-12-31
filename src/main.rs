mod beatgrid;
mod controller;
mod cover_art;
mod deck_history;
mod djay_lcd;
mod file_waveform;
mod looper_pack;
mod mapping;
mod midi;
mod performer;
mod settings;
mod skia_screen;
mod telemetry;
mod track_comments;
mod bridge;

fn main() -> anyhow::Result<()> {
    bridge::run()
}
